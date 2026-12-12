;;; Structural pattern language: one matcher, three surfaces.
;;;
;;;   MATCH               — pattern-matching control form with guards
;;;   EMATCH              — strict MATCH: no matching clause is an error
;;;   DESTRUCTURING-BIND  — single-pattern binding form
;;;   SGREP               — structural search over code-as-data (issue #171)
;;;   REWRITE             — structural transformation with templates
;;;
;;; Everything is built on PAT-MATCH, a classic s-expression matcher.
;;; Patterns are ordinary data:
;;;
;;;   ?X          pattern variable — binds the datum; a repeated occurrence
;;;               must be EQUAL to its first binding (unification-lite)
;;;   ?_          wildcard — matches anything, binds nothing
;;;   ??XS        segment variable — inside a list pattern, matches zero or
;;;               more consecutive elements (shortest match first, with
;;;               backtracking); binds the matched sublist. ??_ is the
;;;               non-binding segment wildcard.
;;;   (?IS ?X P)  predicate pattern — matches when (P datum) is truthy; P is
;;;               a globally-resolvable function name or a (LAMBDA ...) form.
;;;               ?X may be ?_ to test without binding.
;;;   (?AND P...) all subpatterns must match (bindings accumulate)
;;;   (?OR P...)  first matching subpattern wins
;;;   (?NOT P)    matches when P does not (no bindings escape)
;;;   (QUOTE X)   literal escape — matches a datum EQUAL to X, so '?X
;;;               matches the symbol ?X itself
;;;   any atom    literal — matches by EQUAL
;;;   (P . PS)    cons pattern — matches cons structure, including dotted
;;;               tails: (?H . ?T) is CAR/CDR destructuring
;;;
;;; PAT-MATCH returns an alist of (VAR . VALUE) bindings — NIL for a match
;;; that bound nothing — or the sentinel $MATCH-FAIL. Test with MATCH-FAIL-P.

;;; ------------------------------------------------------------------
;;; Variable taxonomy.

(defun $match-name-prefix-p (sym prefix)
  "T when SYM's print name starts with PREFIX."
  (let* ((s (princ-to-string sym))
         (n (string-length* prefix)))
    (and (>= (string-length* s) n)
         (equal (substring s 0 n) prefix))))

(defun $match-var-p (p)
  "An element pattern variable: a symbol starting with ? (but not ??)."
  (and (symbolp p)
       ($match-name-prefix-p p "?")
       (not ($match-name-prefix-p p "??"))))

(defun $match-segment-var-p (p)
  "A segment pattern variable: a symbol starting with ??."
  (and (symbolp p) ($match-name-prefix-p p "??")))

(defun $match-wildcard-p (p)
  (and (symbolp p) (or (eq p '?_) (eq p '??_))))

(defun match-fail-p (x)
  "T when X is the PAT-MATCH failure sentinel."
  (eq x '$match-fail))

;;; ------------------------------------------------------------------
;;; The matcher core. BINDINGS is an alist; $MATCH-FAIL propagates.

(defun $match-extend (var datum bindings)
  "Bind VAR to DATUM, or check consistency against an existing binding."
  (if ($match-wildcard-p var)
      bindings
      (let ((existing (assoc var bindings)))
        (cond ((null existing) (cons (cons var datum) bindings))
              ((equal (cdr existing) datum) bindings)
              (t '$match-fail)))))

(defun $match-record-fields (pats vals bindings)
  "Fold PAT-MATCH over record field patterns and values pairwise."
  (cond
    ((match-fail-p bindings) '$match-fail)
    ((and (null pats) (null vals)) bindings)
    ((or (null pats) (null vals)) '$match-fail)
    (t ($match-record-fields (cdr pats) (cdr vals)
                             ($match-run (car pats) (car vals) bindings)))))

(defun $match-apply-pred (pred datum)
  "Apply predicate designator PRED (global function name or LAMBDA form)."
  (ignore-errors (funcall (eval pred) datum)))

(defun pat-match (pattern datum &rest opt)
  "Match PATTERN against DATUM. Returns a bindings alist (NIL when nothing
was bound) or the sentinel $MATCH-FAIL — test with MATCH-FAIL-P. An
optional third argument supplies initial bindings."
  (let ((bindings (if opt (car opt) nil)))
    ($match-run pattern datum bindings)))

(defun $match-run (pattern datum bindings)
  (cond
    ((match-fail-p bindings) '$match-fail)
    ;; Element variable / wildcard.
    (($match-var-p pattern) ($match-extend pattern datum bindings))
    ;; Bare segment variable outside list context: match whole datum.
    (($match-segment-var-p pattern)
     (if (listp datum)
         ($match-extend pattern datum bindings)
         '$match-fail))
    ;; Record pattern: #S(BRAND pat...) matches a record of the same brand,
    ;; each field pattern against the corresponding field value (#312 sums —
    ;; this is how MATCH destructures variant constructors).
    ((not (null (record-brand pattern)))
     (if (eq (record-brand pattern) (record-brand datum))
         ($match-record-fields (record-fields pattern) (record-fields datum) bindings)
         '$match-fail))
    ;; Atomic literal.
    ((not (consp pattern))
     (if (equal pattern datum) bindings '$match-fail))
    ;; Special pattern operators.
    ((eq (car pattern) 'quote)
     (if (equal (car (cdr pattern)) datum) bindings '$match-fail))
    ((eq (car pattern) '?is)
     (let ((var (car (cdr pattern)))
           (pred (car (cdr (cdr pattern)))))
       (if ($match-apply-pred pred datum)
           ($match-extend var datum bindings)
           '$match-fail)))
    ((eq (car pattern) '?and)
     ($match-and (cdr pattern) datum bindings))
    ((eq (car pattern) '?or)
     ($match-or (cdr pattern) datum bindings))
    ((eq (car pattern) '?not)
     (if (match-fail-p ($match-run (car (cdr pattern)) datum bindings))
         bindings
         '$match-fail))
    ;; Segment variable heading a list pattern.
    (($match-segment-var-p (car pattern))
     ($match-segment (car pattern) (cdr pattern) datum bindings))
    ;; Ordinary cons pattern (covers dotted tails).
    ((consp datum)
     ($match-run (cdr pattern) (cdr datum)
                 ($match-run (car pattern) (car datum) bindings)))
    (t '$match-fail)))

(defun $match-and (patterns datum bindings)
  (cond ((match-fail-p bindings) '$match-fail)
        ((null patterns) bindings)
        (t ($match-and (cdr patterns) datum
                       ($match-run (car patterns) datum bindings)))))

(defun $match-or (patterns datum bindings)
  (cond ((null patterns) '$match-fail)
        (t (let ((r ($match-run (car patterns) datum bindings)))
             (if (match-fail-p r)
                 ($match-or (cdr patterns) datum bindings)
                 r)))))

(defun $match-take (n lst)
  (if (or (< n 1) (null lst))
      nil
      (cons (car lst) ($match-take (- n 1) (cdr lst)))))

(defun $match-segment (var rest-pattern datum bindings)
  "Match segment VAR followed by REST-PATTERN against list DATUM: try spans
of increasing length until the remainder matches (backtracking)."
  (let ((existing (and (not ($match-wildcard-p var)) (assoc var bindings))))
    (if existing
        ;; Pre-bound segment: the datum must start with exactly that span.
        (let* ((span (cdr existing))
               (n (length span)))
          (if (equal span ($match-take n datum))
              ($match-run rest-pattern (nthcdr n datum) bindings)
              '$match-fail))
        ($match-segment-try var rest-pattern datum bindings 0))))

(defun $match-segment-try (var rest-pattern datum bindings n)
  (let ((tail (nthcdr n datum)))
    (let ((r ($match-run rest-pattern tail
                         ($match-extend var ($match-take n datum) bindings))))
      (cond ((not (match-fail-p r)) r)
            ;; No longer span available to try.
            ((null tail) '$match-fail)
            (t ($match-segment-try var rest-pattern datum bindings (+ n 1)))))))

;;; ------------------------------------------------------------------
;;; Binding collection and body sealing: an immediately-applied lambda whose
;;; parameters are the pattern variables. ($GUARD-SEAL in lib/22-guard.lisp
;;; is the same construction; this library keeps its own copy so it does not
;;; need the guard library loaded.)

(defun $match-seal (forms bindings)
  "Build ((LAMBDA (names...) forms...) 'v1 'v2 ...) from BINDINGS, an alist
of (NAME . VALUE): evaluating it runs FORMS with each NAME lexically bound to
its VALUE (quoted, so closures survive the trip through EVAL)."
  (cons (cons 'lambda
              (cons (mapcar (lambda (b) (car b)) bindings) forms))
        (mapcar (lambda (b) (list 'quote (cdr b))) bindings)))

(defun $match-body-env-form (body bindings)
  "Body FORMS sealed so each bound pattern variable is a lexical binding."
  (if (null bindings)
      (cons 'progn body)
      ($match-seal body bindings)))

;;; ------------------------------------------------------------------
;;; MATCH — the control form.
;;;
;;;   (match EXPR
;;;     (PATTERN body...)
;;;     (PATTERN :when GUARD body...)
;;;     (?_ default...))
;;;
;;; EXPR is evaluated once in the caller's environment; clauses are tried
;;; in order. Pattern variables are lexically bound in the guard and body.
;;; Only ?-prefixed symbols are variables: a bare symbol is a literal, so
;;; (FOO X) matches exactly the list (FOO X), unlike CL/Racket/Clojure.
;;; With no matching clause, MATCH returns NIL (existing callers rely on
;;; this fall-through); EMATCH is the strict variant and signals a
;;; MATCH-FAILURE condition instead (issue #529).

(defvau $match-dynamic (x e)
  "(MATCH expr (pattern [:when guard] body...)...) — evaluate EXPR, try each
clause's PATTERN in order, and evaluate the first matching clause's body
with the pattern's variables lexically bound.
PATTERN VARIABLES MUST START WITH ?: ?X binds, ??XS binds a segment, ?_ is
a wildcard. A bare symbol is a LITERAL — (add x y) matches only the list
(ADD X Y); write (add ?x ?y) to bind. A clause may carry a :WHEN guard,
evaluated under the same bindings; a falsy guard moves on to the next
clause. Use ?_ as the final pattern for a default clause. Returns NIL when
no clause matches; use EMATCH to signal a MATCH-FAILURE condition instead."
  (let ((datum (eval (car x) e)))
    ($match-clauses (cdr x) datum e nil)))

(defvau $ematch-dynamic (x e)
  "(EMATCH expr (pattern [:when guard] body...)...) — strict MATCH: same
clauses, same ?-prefixed pattern variables (a bare symbol is a literal),
but when no clause matches it signals an error whose ERROR-DATA is
(MATCH-FAILURE datum) instead of returning NIL. Test a caught condition
with MATCH-FAILURE-P."
  (let ((datum (eval (car x) e)))
    ($match-clauses (cdr x) datum e t)))

(defun match-failure-p (c)
  "T when C is the MATCH-FAILURE condition EMATCH signals."
  (and (error-p c)
       (consp (error-data c))
       (eq (car (error-data c)) 'match-failure)))

(defun $match-clauses (clauses datum e strict)
  (cond
    ((null clauses)
     (if strict
         (error (concat "ematch: no clause matches "
                        (prin1-to-string datum))
                (list 'match-failure datum))
         nil))
    (t (let* ((clause (car clauses))
              (bindings (pat-match (car clause) datum)))
         (if (match-fail-p bindings)
             ($match-clauses (cdr clauses) datum e strict)
             (let* ((guardedp (eq (car (cdr clause)) ':when))
                    (guard (and guardedp (car (cdr (cdr clause)))))
                    (body (if guardedp
                              (cdr (cdr (cdr clause)))
                              (cdr clause))))
               (if (and guardedp
                        (null (eval ($match-body-env-form (list guard) bindings) e)))
                   ($match-clauses (cdr clauses) datum e strict)
                   (eval ($match-body-env-form body bindings) e))))))))

(defvau $destructuring-bind-dynamic (x e)
  "(DESTRUCTURING-BIND pattern expr body...) — match PATTERN against the
value of EXPR and evaluate BODY with the pattern's variables bound.
Signals an error when the pattern does not match."
  (let* ((pattern (car x))
         (datum (eval (car (cdr x)) e))
         (body (cdr (cdr x)))
         (bindings (pat-match pattern datum)))
    (if (match-fail-p bindings)
        (error (concat "destructuring-bind: "
                       (prin1-to-string datum)
                       " does not match pattern "
                       (prin1-to-string pattern)))
        (eval ($match-body-env-form body bindings) e))))

;;; ------------------------------------------------------------------
;;; Compiled surfaces (#688). MATCH, EMATCH and DESTRUCTURING-BIND are
;;; macros: each call site expands once (cached by #460) into straight-line
;;; tests -- CONSP/EQUAL/CAR/CDR and RECORD-BRAND -- with pattern variables
;;; captured in gensym temporaries, and bodies under a LET of the variables.
;;; Only patterns whose set of bound variables is fixed are compiled: ?OR
;;; (alternatives may bind different variables) and segment variables
;;; (backtracking) make the whole form expand to the operative above
;;; ($MATCH-DYNAMIC and friends), which is also the reference semantics
;;; the differential tests check against. Order of tests, short-circuiting,
;;; repeated-variable EQUAL checks, ?IS predicate calls ($MATCH-APPLY-PRED,
;;; the same function) and error data are those of PAT-MATCH.

;; The expansions name no public function: Lamedh is a Lisp-1, so a call
;; site that binds CAR, LIST, ERROR ... (a parameter, a LET, an FLET) would
;; otherwise hijack them. $HYG-CONSP/$HYG-NULL/$HYG-EQUAL come from
;; lib/04-predicates.lisp (they keep the native twins); the rest hold the
;; kernel functions (a host that compiles ERROR or RECORD-BRAND as a form
;; gets a wrapper).
(def $hyg-car car)
(def $hyg-cdr cdr)
(def $hyg-eq eq)
(def $hyg-not not)
(def $hyg-list list)
(def $hyg-concat concat)
(def $hyg-prin1-to-string prin1-to-string)
(def $hyg-error (if (boundp 'error)
                    error
                    (lambda (msg &rest data)
                      (if data (error msg (car data)) (error msg)))))
(def $hyg-record-brand (if (boundp 'record-brand) record-brand (lambda (x) (record-brand x))))
(def $hyg-record-fields (if (boundp 'record-fields) record-fields (lambda (x) (record-fields x))))

(def $mc-temps nil)

(defun $mc-temp ()
  (let ((g (gensym)))
    (setq $mc-temps (cons g $mc-temps))
    g))

(defun $mc-give-up ()
  (throw '$mc-give-up '$mc-give-up))

(defun $mc-bind (var d env)
  "Test binding VAR (a ?-variable or wildcard) to datum expression D.
Returns (test . env)."
  (cond
    (($match-wildcard-p var) (cons t env))
    ((assoc var env) (cons `($hyg-equal ,(cdr (assoc var env)) ,d) env))
    (t (let ((g ($mc-temp)))
         (cons `(progn (setq ,g ,d) t) (cons (cons var g) env))))))

(defun $mc-seq (pats d env)
  "Patterns PATS all against datum expression D, in order (?AND)."
  (if (null pats)
      (cons t env)
      (let* ((a ($mc-pattern (car pats) d env))
             (b ($mc-seq (cdr pats) d (cdr a))))
        (cons `(and ,(car a) ,(car b)) (cdr b)))))

(defun $mc-elems (pats v env)
  "Record field patterns PATS, pairwise against the list expression V."
  (cond
    ((null pats) (cons `($hyg-null ,v) env))
    ((not (consp pats)) ($mc-give-up))
    (t (let* ((a ($mc-pattern (car pats) `($hyg-car ,v) env))
              (b ($mc-elems (cdr pats) `($hyg-cdr ,v) (cdr a))))
         (cons `(and ($hyg-consp ,v) ,(car a) ,(car b)) (cdr b))))))

(defun $mc-pattern (pat d env)
  "Compile PAT against datum expression D under ENV, an alist of variables
already bound (VAR . TEMP). Returns (test . env), or throws $MC-GIVE-UP.
Clause order mirrors $MATCH-RUN."
  (cond
    (($match-var-p pat) ($mc-bind pat d env))
    (($match-segment-var-p pat) ($mc-give-up))
    ((not (null (record-brand pat)))
     (let* ((fs ($mc-temp))
            (r ($mc-elems (record-fields pat) fs env)))
       (cons `(and ($hyg-eq ($hyg-record-brand ,d) ',(record-brand pat))
                   (progn (setq ,fs ($hyg-record-fields ,d)) t)
                   ,(car r))
             (cdr r))))
    ((not (consp pat)) (cons `($hyg-equal ',pat ,d) env))
    ((eq (car pat) 'quote) (cons `($hyg-equal ',(car (cdr pat)) ,d) env))
    ((eq (car pat) '?is)
     (let ((var (car (cdr pat)))
           (pred (car (cdr (cdr pat)))))
       (if (not ($match-var-p var))
           ($mc-give-up)
           (let ((b ($mc-bind var d env)))
             (cons `(and ($match-apply-pred ',pred ,d) ,(car b)) (cdr b))))))
    ((eq (car pat) '?and) ($mc-seq (cdr pat) d env))
    ((eq (car pat) '?or) ($mc-give-up))
    ((eq (car pat) '?not)
     ;; Bindings made inside ?NOT never escape: keep the outer ENV.
     (cons `($hyg-not ,(car ($mc-pattern (car (cdr pat)) d env))) env))
    (($match-segment-var-p (car pat)) ($mc-give-up))
    (t (let* ((a ($mc-pattern (car pat) `($hyg-car ,d) env))
              (b ($mc-pattern (cdr pat) `($hyg-cdr ,d) (cdr a))))
         (cons `(and ($hyg-consp ,d) ,(car a) ,(car b)) (cdr b))))))

(defun $mc-seal (forms env)
  "FORMS under the pattern variables of ENV, as $MATCH-BODY-ENV-FORM seals
them: a LET of each variable to its temp (a lambda application when FORMS
is empty, so a malformed clause errors as before), or PROGN for none."
  (cond
    ((null env) (cons 'progn forms))
    ((null forms)
     (cons (cons 'lambda (cons (mapcar #'car env) forms)) (mapcar #'cdr env)))
    (t `(let ,(mapcar (lambda (b) (list (car b) (cdr b))) env) ,@forms))))

(defun $mc-proper-list-p (x)
  (cond ((null x) t) ((consp x) ($mc-proper-list-p (cdr x))) (t nil)))

(defun $mc-clause (clause d)
  "One MATCH clause as a COND clause."
  (if (not (and (consp clause) ($mc-proper-list-p clause)))
      ($mc-give-up)
      (let* ((r ($mc-pattern (car clause) d nil))
             (env (cdr r))
             (guardedp (eq (car (cdr clause)) ':when))
             (guard (and guardedp (car (cdr (cdr clause)))))
             (body (if guardedp (cdr (cdr (cdr clause))) (cdr clause))))
        (list (if guardedp
                  `(and ,(car r) ,($mc-seal (list guard) env))
                  (car r))
              ($mc-seal body env)))))

(defun $mc-with-temps (d expr inner)
  `(let ((,d ,expr) ,@(mapcar (lambda (g) (list g nil)) $mc-temps))
     ,inner))

(defun $mc-expand-match (expr clauses strict fallback)
  (setq $mc-temps nil)
  (let* ((d (gensym))
         (compiled
          (catch '$mc-give-up
            (if (not ($mc-proper-list-p clauses))
                ($mc-give-up)
                (mapcar (lambda (c) ($mc-clause c d)) clauses)))))
    (if (eq compiled '$mc-give-up)
        `(,fallback ,expr ,@clauses)
        ($mc-with-temps
         d expr
         `(cond ,@compiled
                ,@(if strict
                      `((t ($hyg-error ($hyg-concat "ematch: no clause matches "
                                                    ($hyg-prin1-to-string ,d))
                                       ($hyg-list 'match-failure ,d))))
                      nil))))))

(defmacro match (expr &rest clauses)
  "(MATCH expr (pattern [:when guard] body...)...) — evaluate EXPR, try each
clause's PATTERN in order, and evaluate the first matching clause's body
with the pattern's variables lexically bound.
PATTERN VARIABLES MUST START WITH ?: ?X binds, ??XS binds a segment, ?_ is
a wildcard. A bare symbol is a LITERAL — (add x y) matches only the list
(ADD X Y); write (add ?x ?y) to bind. A clause may carry a :WHEN guard,
evaluated under the same bindings; a falsy guard moves on to the next
clause. Use ?_ as the final pattern for a default clause. Returns NIL when
no clause matches; use EMATCH to signal a MATCH-FAILURE condition instead."
  ($mc-expand-match expr clauses nil '$match-dynamic))

(defmacro ematch (expr &rest clauses)
  "(EMATCH expr (pattern [:when guard] body...)...) — strict MATCH: same
clauses, same ?-prefixed pattern variables (a bare symbol is a literal),
but when no clause matches it signals an error whose ERROR-DATA is
(MATCH-FAILURE datum) instead of returning NIL. Test a caught condition
with MATCH-FAILURE-P."
  ($mc-expand-match expr clauses t '$ematch-dynamic))

(defmacro destructuring-bind (&rest x)
  "(DESTRUCTURING-BIND pattern expr body...) — match PATTERN against the
value of EXPR and evaluate BODY with the pattern's variables bound.
Signals an error when the pattern does not match."
  (let* ((reset (setq $mc-temps nil))
         (pattern (car x))
         (expr (car (cdr x)))
         (body (cdr (cdr x)))
         (d (gensym))
         (r (catch '$mc-give-up
              (if ($mc-proper-list-p x)
                  ($mc-pattern pattern d nil)
                  ($mc-give-up)))))
    (if (eq r '$mc-give-up)
        (cons '$destructuring-bind-dynamic x)
        ($mc-with-temps
         d expr
         `(if ,(car r)
              ,($mc-seal body (cdr r))
              ($hyg-error ($hyg-concat "destructuring-bind: "
                                       ($hyg-prin1-to-string ,d)
                                       " does not match pattern "
                                       ($hyg-prin1-to-string ',pattern))))))))

;;; ------------------------------------------------------------------
;;; SGREP — structural search over any s-expression (code is data).
;;;
;;; Returns a list of matches, each (SUBFORM . BINDINGS), visiting the form
;;; itself and, recursively, every element of every proper-or-dotted list
;;; (elements, not tails — code subforms).

;;; ------------------------------------------------------------------
;;; INSTANTIATE — the reconstruct half of the matcher engine, the
;;; counterpart to PAT-MATCH. Stays FLAT (like PAT-MATCH): other libraries
;;; build on it directly (e.g. lib/24-rules.lisp instantiates rule
;;; templates), and REWRITE below uses it too.

(defun instantiate (template bindings)
  "TEMPLATE with every bound pattern variable replaced by its binding;
segment variables (??XS) splice their sublists into the enclosing list."
  (cond
    ((and ($match-var-p template) (assoc template bindings))
     (cdr (assoc template bindings)))
    ((not (consp template)) template)
    ((eq (car template) 'quote) template)
    (t ($match-instantiate-list template bindings))))

(defun $match-instantiate-list (template bindings)
  (cond
    ((null template) nil)
    ((not (consp template)) (instantiate template bindings))
    (($match-segment-var-p (car template))
     (let ((b (assoc (car template) bindings)))
       (append (if b (cdr b) nil)
               ($match-instantiate-list (cdr template) bindings))))
    (t (cons (instantiate (car template) bindings)
             ($match-instantiate-list (cdr template) bindings)))))

;;; ------------------------------------------------------------------
;;; The tool surfaces — SGREP (structural search, #171) and REWRITE
;;; (structural transformation) — are namespaced under the MATCH module
;;; (issue #56): call them MATCH:SGREP, MATCH:SGREP-FN, MATCH:SGREP-SOURCE,
;;; MATCH:SGREP-FILE, MATCH:REWRITE. The matcher ENGINE above (PAT-MATCH,
;;; MATCH, EMATCH, DESTRUCTURING-BIND, INSTANTIATE, MATCH-FAIL-P) stays flat — MATCH,
;;; EMATCH and DESTRUCTURING-BIND are language forms, and the rest are engine
;;; primitives other code builds on directly. Those flat names are not
;;; module-local, so WITH-MODULE leaves the calls to them below untouched.

(require 'modules)
(defmodule match
  (:export sgrep sgrep-fn sgrep-source sgrep-file rewrite))

(with-module match

  (defun sgrep (pattern form)
    "All subforms of FORM matching PATTERN, as a list of (subform . bindings)
pairs, in depth-first source order. See PAT-MATCH for pattern syntax."
    (reverse ($sgrep-walk pattern form nil)))

  (defun $sgrep-walk (pattern form acc)
    (let* ((r (pat-match pattern form))
           (acc2 (if (match-fail-p r) acc (cons (cons form r) acc))))
      ($sgrep-descend pattern form acc2)))

  (defun $sgrep-descend (pattern form acc)
    (cond ((not (consp form)) acc)
          (t (let ((acc2 ($sgrep-walk pattern (car form) acc))
                   (tail (cdr form)))
               (cond ((consp tail) ($sgrep-descend pattern tail acc2))
                     ((null tail) acc2)
                     ;; Dotted tail: visit the atom.
                     (t ($sgrep-walk pattern tail acc2)))))))

  (defun sgrep-fn (pattern name)
    "SGREP over the source of the function bound to symbol NAME (via
SEE-SOURCE) — search a definition the way you would grep a file."
    (sgrep pattern (see-source name)))

  ;; REWRITE — structural transformation. (rewrite PATTERN TEMPLATE FORM):
  ;; every subform matching PATTERN is replaced by TEMPLATE instantiated
  ;; with the match's bindings (?X inserts the binding; ??XS splices it).
  (defun rewrite (pattern template form)
    "FORM with every PATTERN-matching subform replaced by TEMPLATE
instantiated with that match's bindings. Bottom-up (innermost-first),
single pass: children are rewritten before their parent is matched, so
nested matches inside a binding are already transformed when they are
carried into the template — but an instantiated replacement is not
re-searched at its own node, so a template may mention the pattern's own
shape without looping."
    (let* ((rebuilt (if (consp form)
                        (cons (rewrite pattern template (car form))
                              ($rewrite-cdr pattern template (cdr form)))
                        form))
           (r (pat-match pattern rebuilt)))
      (if (match-fail-p r)
          rebuilt
          (instantiate template r))))

  (defun $rewrite-cdr (pattern template tail)
    ;; Rewrite the elements of a list tail without matching the tail itself
    ;; as a whole (subFORMS are elements, matching SGREP's notion).
    (cond ((null tail) nil)
          ((consp tail)
           (cons (rewrite pattern template (car tail))
                 ($rewrite-cdr pattern template (cdr tail))))
          (t (rewrite pattern template tail))))

  ;; Positioned structural search (issue #171 phase 2a): SGREP over whole
  ;; source texts and files, each hit carrying the 1-based line/column of
  ;; its top-level form. Hit shape: (LINE COL SUBFORM BINDINGS).
  (defun sgrep-source (pattern src)
    "All PATTERN matches in the source text SRC, as (line col subform
bindings) hits in file order. Line/column anchor the enclosing top-level
form (1-based)."
    ($sgrep-positioned pattern (read-all-positioned src)))

  (defun $sgrep-positioned (pattern triples)
    (cond ((null triples) nil)
          (t (let* ((triple (car triples))
                    (form (car triple))
                    (line (car (cdr triple)))
                    (col (car (cdr (cdr triple)))))
               (append
                (mapcar (lambda (hit)
                          (list line col (car hit) (cdr hit)))
                        (sgrep pattern form))
                ($sgrep-positioned pattern (cdr triples)))))))

  (defun sgrep-file (pattern path)
    "SGREP-SOURCE over the file at PATH (requires the READ-FS capability),
returning (line col subform bindings) hits."
    (sgrep-source pattern (read-file path))))

;;; REQUIRE-ABLE (issue #256): `(require 'match)` on a with_prelude()
;;; environment loads exactly this file. with_stdlib() still loads it
;;; unconditionally, unchanged.
(provide 'match '(match:sgrep match:sgrep-fn match:sgrep-source
                  match:sgrep-file match:rewrite))
