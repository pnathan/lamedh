;; `defun` defines a function and then — the one-door policy (2026-07) —
;; quietly attempts typed compilation via `jit-optimize`: HM inference fires
;; under the hood, and on success the name is rebound to a native membrane
;; that fast-paths typed calls and falls back to the original closure for
;; anything else. Functions that are not a fully-inferable typed island are
;; left exactly as-is, silently. Types are weather, not architecture.
;;
;; This reverses the old deliberate default ("auto-optimizing every defun is
;; not the default") because both recorded objections have since been
;; retired: numeric edge semantics now match across every tier (the #210
;; parity audit, Euclidean MOD #280, and the flag-differential suites), and
;; the membrane keeps the original closure so introspection and fallback
;; behavior are preserved. Opt out per function with a leading
;; `(declare (no-compile))` in the body, or globally with
;; `(declaim (no-compile name...))` — both also disable a later explicit
;; `(jit-optimize name)` (issue #168).
;;
;; Purity and call-graph analyses are computed LAZILY on first query (via
;; `pure-p` and `call-graph-callees`/`call-graph-callers`) rather than eagerly
;; at definition time.  This avoids multi-second startup costs during stdlib
;; loading.  The purity cache is invalidated on every redefinition so queries
;; always reflect the current body.  The call-graph pending list ($cg-pending)
;; accumulates names for `call-graph-callers` to flush on demand.

;; The quiet compile attempt behind one-door `defun`. Defined before `defun`
;; itself because every subsequent stdlib definition routes through it.
;;
;; Two things happen here, and they are independent:
;;
;;   1. the host's native compile attempt (`jit-optimize`), when the host has
;;      one -- unchanged;
;;   2. `$HM-ON-DEFUN`, the PORTABLE type checker's definition hook
;;      (lib/46-hm-check.lisp, issue #451). Every `defun` in the language
;;      routes through here, so this is the one door the portable checker
;;      needs: under `(hm-check-policy! 'eager)` it checks the new definition
;;      on the spot and records the verdict, which is what a host with no
;;      native checker wants. Lazy is the default for exactly the reason the
;;      purity and call-graph analyses below are lazy: a tree-walked HM check
;;      is a per-query cost, not a per-definition one, and paying it eagerly
;;      for every stdlib definition would add seconds to startup.
;;
;;      Note the checker deliberately keeps NO cache keyed on this hook. Not
;;      every definition path can reach it -- `defun*`, `defun-typed`, `def`,
;;      `setq` and `set` are host special forms and builtins that never do --
;;      so a cache invalidated here would be stale by construction. Verdicts
;;      are recomputed instead; see that file's "why there is no verdict
;;      cache" note.
;;
;; Guarded by BOUNDP because 46-hm-check.lisp loads long after this file --
;; the same pattern `$CG-PENDING`/`$CALL-GRAPH` already use below.
(def $defun-auto-compile
  (lambda (name)
    (progn
      (if (boundp '$hm-on-defun) ($hm-on-defun name) nil)
      (if (getp name "no-compile")
          name
          ;; JIT-OPTIMIZE is a special form taking its symbol UNevaluated, so
          ;; build the call with the target name spliced in and eval it.
          (progn (eval (list 'jit-optimize name)) name)))))


;; --- &OPTIONAL / &KEY parameter lists (0.3 regularity) ----------------------
;;
;; (defun f (a &optional b (c 10) &key (d 2) e &rest r) ...) expands to a
;; variadic lambda plus a LET* prologue that peels optionals positionally
;; (later defaults may reference earlier parameters), binds &REST to what
;; remains, and reads keys from that remainder as a :keyword plist. Extended
;; lists are DEFUN-level sugar (a bare LAMBDA keeps only &REST) and are
;; variadic, so they stay on the dynamic tier. Kernel-only helpers ($-названия
;; via DEF, not DEFUN) because DEFUN itself expands through them before the
;; list library exists.

(def $params-extended-p
  (lambda (ps)
    (if (atom ps)
        ()
        (if (eq (car ps) '&optional)
            t
            (if (eq (car ps) '&key) t ($params-extended-p (cdr ps)))))))

(def $key-lookup
  (lambda (plist key default)
    (if (atom plist)
        default
        (if (eq (car plist) key)
            (car (cdr plist))
            ($key-lookup (cdr (cdr plist)) key default)))))

(def $param-keyword
  (lambda (sym) (intern (concat ":" (princ-to-string sym)))))

(def $rev
  (lambda (l out) (if (atom l) out ($rev (cdr l) (cons (car l) out)))))

(def $split-params
  ;; -> (fixed optionals rest-sym keys), each spec normalized to (sym default).
  ;; The lists are built in reverse, so the work grows with the parameters.
  (lambda (ps mode fixed opts rest keys)
    (if (atom ps)
        (cons ($rev fixed ()) (cons ($rev opts ()) (cons rest (cons ($rev keys ()) ()))))
        (if (eq (car ps) '&optional)
            ($split-params (cdr ps) 'opt fixed opts rest keys)
            (if (eq (car ps) '&key)
                ($split-params (cdr ps) 'key fixed opts rest keys)
                (if (eq (car ps) '&rest)
                    ($split-params (cdr (cdr ps)) mode fixed opts
                                   (car (cdr ps)) keys)
                    (if (eq mode 'fix)
                        ($split-params (cdr ps) mode
                                       (cons (car ps) fixed) opts rest keys)
                        (if (eq mode 'opt)
                            ($split-params (cdr ps) mode fixed
                                           (cons (if (atom (car ps))
                                                     (cons (car ps) (cons () ()))
                                                     (car ps))
                                                 opts)
                                           rest keys)
                            ($split-params (cdr ps) mode fixed opts rest
                                           (cons (if (atom (car ps))
                                                     (cons (car ps) (cons () ()))
                                                     (car ps))
                                                 keys)))))))))) 

(def $opt-bindings
  (lambda (opts g)
    (if (atom opts)
        ()
        (cons (cons (car (car opts))
                    (cons (cons 'if (cons (cons 'consp (cons g ()))
                                          (cons (cons 'car (cons g ()))
                                              (cons (car (cdr (car opts))) ()))))
                          ()))
              (cons (cons g (cons (cons 'if (cons (cons 'consp (cons g ()))
                                                  (cons (cons 'cdr (cons g ()))
                                                        (cons () ()))))
                            ()))
                    ($opt-bindings (cdr opts) g))))))

(def $key-bindings
  (lambda (keys g)
    (if (atom keys)
        ()
        (cons (cons (car (car keys))
                    (cons (cons '$key-lookup
                                (cons g
                                      (cons (cons 'quote (cons ($param-keyword (car (car keys))) ()))
                                            (cons (car (cdr (car keys))) ()))))
                          ()))
              ($key-bindings (cdr keys) g)))))

(def $extended-lambda
  (lambda (params body)
    (let* ((g (gensym))
           (split ($split-params params 'fix () () () ()))
           (fixed (car split))
           (opts (car (cdr split)))
           (rest-sym (car (cdr (cdr split))))
           (keys (car (cdr (cdr (cdr split)))))
           (bindings (append ($opt-bindings opts g)
                             (append (if rest-sym
                                         (cons (cons rest-sym (cons g ())) ())
                                         ())
                                     ($key-bindings keys g)))))
      (cons 'lambda
            (cons (append fixed (cons '&rest (cons g ())))
                  (cons (cons 'let* (cons bindings body)) ()))))))

(defmacro defun (name params &rest body)
  ;; Split off an optional leading docstring, and an optional leading
  ;; `(declare (no-compile))` (issue #168) which pins the function to the
  ;; tree-walker: it is stripped from the body and recorded on the plist.
  (let* ((has-doc     (stringp (car body)))
         (doc         (if has-doc (car body) nil))
         (body-1      (if has-doc (cdr body) body))
         ;; Kernel-only structural test: EQUAL is not yet defined when
         ;; 00-core's own first defun expands.
         (first-form  (car body-1))
         (has-nc      (if (atom first-form)
                          nil
                          (if (eq (car first-form) 'declare)
                              (if (atom (car (cdr first-form)))
                                  nil
                                  (eq (car (car (cdr first-form))) 'no-compile))
                              nil)))
         (body-forms  (if has-nc (cdr body-1) body-1))
         ;; A `(declare (no-compile))` definition is pinned away from the
         ;; COMPILER, not from the CHECKER: it still routes through the
         ;; portable checker's hook, so `(hm-check-policy! 'eager)` sees every
         ;; definition the language makes and not merely the compilable ones.
         ;; One-door defun's own `def` leaves a typed edition of NAME for the
         ;; `jit-optimize` behind AUTO to swap or retire (#673); a bare `def`
         ;; or `setq` over a typed name retires it on the spot.
         (mark        (if has-nc
                          nil
                          `(putp ',name "$keep-typed-edition" 'defun)))
         (auto        (if has-nc
                          `(progn (putp ',name "no-compile" t)
                                  (if (boundp '$hm-on-defun)
                                      ($hm-on-defun ',name)
                                      nil))
                          `($defun-auto-compile ',name)))
         (lambda-expr (if ($params-extended-p params)
                          ($extended-lambda params body-forms)
                          (cons 'lambda (cons params body-forms)))))
    (if has-doc
      `(progn
         ,mark
         (def ,name ,lambda-expr ,doc)
         (remprop ',name "pure-checked")
         (remprop ',name "source-form")
         (if (boundp '$cg-pending)
             (setq $cg-pending (cons ',name $cg-pending))
             nil)
         (if (boundp '$call-graph)
             (remhash $call-graph ',name)
             nil)
         ,auto
         ',name)
      `(progn
         ,mark
         (def ,name ,lambda-expr)
         (remprop ',name "pure-checked")
         (remprop ',name "source-form")
         (if (boundp '$cg-pending)
             (setq $cg-pending (cons ',name $cg-pending))
             nil)
         (if (boundp '$call-graph)
             (remhash $call-graph ',name)
             nil)
         ,auto
         ',name))))

;; Global compile policy (issue #168): pin named functions to the
;; tree-walker. Takes effect for definitions made AFTER the declaim, and
;; disables any later explicit (jit-optimize name).
(defmacro declaim (spec)
  (if (eq (car spec) 'no-compile)
      (cons 'progn
            (mapcar (lambda (n) (list 'putp (list 'quote n) "no-compile" t))
                    (cdr spec)))
      (list 'error "declaim: only (no-compile name...) is supported")))

;; Host-vocabulary manifest (issue #426). `(declare-host name [arity])` records
;; that the embedding host registers a native called NAME, so `lamedh --check`
;; treats it as bound (and, when ARITY is given, arity-checks calls). ARITY is
;; an integer N (exactly N arguments) or (MIN MAX) with MAX = nil for "any
;; number above MIN". Inert at run time: it never touches the host binding.
(defmacro declare-host (name &rest arity)
  nil)

;; Named vau operative with optional docstring as first body form.
;; (defvau name (operands-param env-param) ["docstring"] body...)
;; Expands to (def name ($vau (operands-param env-param) body...) "docstring").
(defmacro defvau (name params &rest body)
  (if (stringp (car body))
    (let ((vau-expr (cons '$vau (cons params (cdr body)))))
      `(def ,name ,vau-expr ,(car body)))
    (let ((vau-expr (cons '$vau (cons params body))))
      `(def ,name ,vau-expr))))

(defun prog2 (first second &rest rest)
  "Evaluate all forms; return the value of the second."
  second)

(defmacro cset (sym val)
  "Set the global value of symbol SYM to VAL (Lisp 1.5 CSET). SYM may be
written bare or quoted -- (cset x 5) and (cset 'x 5) both set the global
X, bypassing any lexical binding of the same name (issue #797). Expands
to value-level SET, which writes the global binding; SETQ would assign
the innermost lexical binding instead."
  (let ((name (if (and (consp sym) (eq (car sym) 'quote)) (cadr sym) sym)))
    `(set ',name ,val)))

(defmacro csetq (sym val)
  "Alias for CSET; set the global value of SYM to VAL."
  `(cset ,sym ,val))

(defdynamic *variable-lock* t
  "While this is not (), a program cannot redefine a Core function: a global
DEF, DEFUN, DEFMACRO, SET or SETQ of its name is an error. Parameters and LET
may still use the name. See WITHOUT-VARIABLE-LOCK.")
