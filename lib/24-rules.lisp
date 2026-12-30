;;; The rulebook optimizer (build-order #4): optimization passes as DATA.
;;;
;;;   (defrule name pattern template)
;;;   (defrule name pattern template :when guard)
;;;
;;; A rule is a PAT-MATCH pattern (lib/23-match.lisp — ?x variables, ??xs
;;; segments, ?is/?and/?or/?not) plus an INSTANTIATE template, optionally
;;; guarded by a form evaluated with the pattern's variables bound. Rules
;;; live in *OPTIMIZER-RULES*, are applied bottom-up by APPLY-RULES, and —
;;; because this file loads after the pattern language — OPTIMIZE-FORM is
;;; redefined here to run the rulebook between the Lisp passes and the
;;; builtin constant folder.
;;;
;;; The point: an optimization becomes an inspectable, testable, *addable*
;;; datum. (LIST-RULES) shows the book; an agent — human or LLM — extends
;;; the compiler by stating an equation, not by editing an evaluator:
;;;
;;;   (defrule car-of-cons (car (cons ?a ?b)) ?a
;;;     :when (opt-total-p ?b))          ; drop ?b only if it cannot matter
;;;
;;; Guards run at rewrite time with each pattern variable bound to its
;;; matched form as data — a guard reasons ABOUT code, so evaluating ?b
;;; inside a guard yields the matched subFORM itself (see the default
;;; rules: (opt-total-p ?b) asks whether the code bound to ?b can be dropped).
;;; Termination: rules are retried at a node until none fires, with a
;;; per-node fire cap ($RULES-NODE-CAP) so a cyclic rulebook degrades to
;;; a no-op instead of hanging. QUOTE and QUASIQUOTE subtrees are data and
;;; are never rewritten.

;; Rules are PAT-MATCH patterns and INSTANTIATE templates whose guards run
;; under the matcher's sealing ($MATCH-SEAL), and OPTIMIZE-FORM below wraps
;; the optimizer-vau pipeline (the starter rules' guards call OPT-TOTAL-P).
(require 'match)
(require 'optimizer-vau)

;; The rulebook: a list of (name pattern template guard-form-or-nil defining-env),
;; applied in order by APPLY-RULES. Managed with DEFRULE / UNDEFRULE.
(def *optimizer-rules* nil)

(setq $rules-node-cap 64)

(defvau defrule (x e)
  "(DEFRULE name pattern template [:when guard]) — register (or replace)
an optimizer rewrite rule. PATTERN is a PAT-MATCH pattern; TEMPLATE is an
INSTANTIATE template over the same variables; GUARD, if given, is a form
evaluated (in the defining environment) with the pattern's variables
bound to the matched subforms — the rule fires only when it is truthy.
Returns the rule name."
  (let* ((name (car x))
         (pattern (car (cdr x)))
         (template (car (cdr (cdr x))))
         (rest (cdr (cdr (cdr x))))
         (guard (if (eq (car rest) ':when) (car (cdr rest)) nil)))
    (setq *optimizer-rules*
          (cons (list name pattern template guard e)
                ($rules-remove name *optimizer-rules*)))
    name))

(defun undefrule (name)
  "Remove the rule named NAME from the rulebook. Returns NAME."
  (setq *optimizer-rules* ($rules-remove name *optimizer-rules*))
  name)

(defun $rules-remove (name rules)
  (cond ((null rules) nil)
        ((equal (car (car rules)) name) ($rules-remove name (cdr rules)))
        (t (cons (car rules) ($rules-remove name (cdr rules))))))

(defun list-rules ()
  "The rulebook as (name pattern template) triples, application order."
  (mapcar (lambda (r) (list (car r) (car (cdr r)) (car (cdr (cdr r)))))
          *optimizer-rules*))

(defun $rules-guard-ok (guard bindings env)
  "Evaluate GUARD with each pattern variable bound to its matched form
(as data: bindings are quoted into the sealing lambda). NIL guard passes."
  (if (null guard)
      t
      (not (null (ignore-errors (eval ($match-seal (list guard) bindings) env))))))

(defun $rules-fire (form)
  "Try each rule at FORM, first match wins; NIL when no rule fires."
  ($rules-fire-scan *optimizer-rules* form))

(defun $rules-fire-scan (rules form)
  (cond ((null rules) nil)
        (t (let* ((r (car rules))
                  (bindings (pat-match (car (cdr r)) form)))
             (cond ((match-fail-p bindings) ($rules-fire-scan (cdr rules) form))
                   (($rules-guard-ok (car (cdr (cdr (cdr r)))) bindings
                                     (car (cdr (cdr (cdr (cdr r))))))
                    (list (instantiate (car (cdr (cdr r))) bindings)))
                   (t ($rules-fire-scan (cdr rules) form)))))))

(defun $rules-settle (form fuel)
  "Re-fire rules at FORM until none applies or the per-node cap is hit."
  (if (< fuel 1)
      form
      (let ((fired ($rules-fire form)))
        (if (null fired)
            form
            ($rules-settle (car fired) (- fuel 1))))))

;; Does FORM use any of the lexically BOUND names as an operator? A rule
;; matches by operator name, and a local binding changes what the name means.
(defun $rules-shadowed-p (form bound)
  (cond ((not (consp form)) nil)
        ((eq (car form) 'quote) nil)
        ((member (car form) bound) t)
        (t (or ($rules-shadowed-p (car form) bound)
               ($rules-shadowed-p-list (cdr form) bound)))))

(defun $rules-shadowed-p-list (tail bound)
  (cond ((not (consp tail)) nil)
        (t (or ($rules-shadowed-p (car tail) bound)
               ($rules-shadowed-p-list (cdr tail) bound)))))

(defun $rules-node (form bound)
  (cond
    ((and (consp form)
          (or (eq (car form) 'quote) (eq (car form) 'quasiquote)))
     form)
    (($rules-shadowed-p form bound) form)
    (t (let ((outer $opt-bound))
         (setq $opt-bound bound)
         (let ((result (unwind-protect
                           ($rules-settle form $rules-node-cap)
                         (setq $opt-bound outer))))
           (if ($rules-shadowed-p result bound) form result))))))

(defun apply-rules (form &rest bound-arg)
  "FORM rewritten bottom-up by the rulebook: children first, then rules
retried at each node to a bounded fixpoint. Only forms in evaluation
positions are visited (OPT-WALK): QUOTE/QUASIQUOTE subtrees and the operands
of macros, fexprs, operatives and unknown operators pass through untouched."
  (opt-walk form (car bound-arg) #'$rules-node))

;;; ------------------------------------------------------------------
;;; Hook into the optimizer pipeline: this redefinition upgrades
;;; lib/11-optimizer-vau.lisp's entry point now that the pattern language
;;; is loaded. Stage order: Lisp passes -> rulebook -> frame collapse ->
;;; builtin constant folder.

(defun optimize-form (form)
  "Run Lisp-level passes, the rulebook (APPLY-RULES), frame-collapse, then
the builtin constant-folder on FORM."
  (let ((bound (opt-redefined form)))
    (optimize (opt-collapse-frames (apply-rules (opt-pass form bound) bound)
                                   bound))))

;;; ------------------------------------------------------------------
;;; The starter rulebook: small, safe, and each one a worked example of
;;; the idiom (structural identity + purity guard where dropping a form).
;;; OPT-PURE-P is lib/11's conservative form-purity check; guards receive
;;; matched FORMS, so they quote the variable to talk about the code.

(defrule car-of-cons (car (cons ?a ?b)) ?a
  :when (and (opt-std-op-p 'car) (opt-std-op-p 'cons) (opt-total-p ?b)))

(defrule cdr-of-cons (cdr (cons ?a ?b)) ?b
  :when (and (opt-std-op-p 'cdr) (opt-std-op-p 'cons) (opt-total-p ?a)))

;;; REQUIRE-ABLE (issue #256): `(require 'rules)` on a with_prelude()
;;; environment loads exactly this file. with_stdlib() still loads it
;;; unconditionally, unchanged.
;;; Registered as a module for introspection (issue #56). The rulebook API
;;; stays FLAT: `optimize-form` is the shared compiler pipeline hook this
;;; file redefines (see lib/11-optimizer-vau.lisp), so the surface is pinned
;;; flat. This DEFMODULE only records metadata.
(require 'modules)
(defmodule rules
  (:export defrule undefrule list-rules apply-rules optimize-form))
(provide 'rules)
