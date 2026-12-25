;;; Lisp-to-Lisp optimizer passes.
;;;
;;; Runs its own analysis (use counting, liveness, dead binding removal,
;;; constant propagation), then hands the result to the builtin (OPTIMIZE ...)
;;; for constant folding and algebraic simplification.
;;;
;;; Entry points:
;;;   (optimize-form form)         -- pure transform, returns optimized S-expr
;;;   $opt                         -- vau: evaluates its argument with optimization applied
;;;   defun-typed-opt              -- vau: optimize source, then hand DEFUN-TYPED to compiler
;;;   (pure-p name)                -- lazy, memoized purity query for a named function
;;;   (defun-check-purity! n body) -- force-annotate N's plist; also sets cache flag

;;; ─── Purity checker pass ──────────────────────────────────────────────────
;;;
;;; Conservative leaf-level purity certificate for DEFUN bodies.
;;; A body is considered pure when it contains:
;;;   - no SETQ or SET forms (no mutation of shared state)
;;;   - no calls to known IO builtins (listed in *io-builtin-set*)
;;;
;;; Purity is now computed LAZILY on first query via (pure-p name).  The DEFUN
;;; macro clears the "pure-checked" cache flag on every redefinition so stale
;;; results cannot accumulate.  Calling (defun-check-purity! name body) still
;;; works for eager / forced annotation.
;;;
;;; This is a conservative leaf-level certificate.  Interprocedural
;;; propagation (e.g. inferring that a caller of only pure functions is itself
;;; pure) is deferred to a follow-up issue.

;;; Editable list of IO builtins that disqualify a function from purity.
;;; Add or remove names here to tune the conservativeness of the check.
(def *io-builtin-set*
  '(read print prin1 princ terpri
    shell write-file read-file
    load load-file
    open-file close-file
    format))

;;; Return T if FORM structurally contains no SETQ/SET and no calls to any
;;; symbol in *io-builtin-set*. Stops at QUOTE to avoid walking data literals.
;;; Walks the full cons structure so nested calls are caught.
(defun body-check-pure-p (form)
  "Return T if FORM contains no SETQ/SET or IO builtin calls."
  (cond
    ((null form) t)
    ((atom form) t)
    ((eq (car form) 'quote) t)
    ((or (eq (car form) 'setq) (eq (car form) 'set)) nil)
    ((member (car form) *io-builtin-set*) nil)
    (t (and (body-check-pure-p (car form))
            (body-check-pure-p (cdr form))))))

(defun body-all-pure-p (forms)
  "Return T if every form in the list is pure per body-check-pure-p."
  (cond
    ((null forms) t)
    ((not (body-check-pure-p (car forms))) nil)
    (t (body-all-pure-p (cdr forms)))))

;;; Annotate NAME's plist with property \"pure\" = :PURE when all BODY-FORMS
;;; pass the purity check, or remove the property when they do not.
;;; Returns :PURE when pure, NIL when impure.
;;; No longer called automatically from DEFUN (purity is now lazy, see pure-p).
;;; Can still be called directly to force an immediate purity annotation.
(defun defun-check-purity! (name body-forms)
  "Purity-annotate NAME: set plist \"pure\"=:PURE if BODY-FORMS are pure."
  (if (body-all-pure-p body-forms)
      (progn (putp name "pure" :pure)
             (putp name "pure-checked" t)
             :pure)
      (progn (remprop name "pure")
             (putp name "pure-checked" t)
             nil)))

;;; Lazy, memoized purity query.
;;;
;;; Returns :PURE if NAME's current body is pure, NIL if impure.  The result
;;; is cached on the symbol's plist under "pure-checked" / "pure" so repeated
;;; calls are O(1).  The DEFUN macro clears "pure-checked" on each redefinition
;;; so the cache is always fresh for the current body.
;;;
;;; If NAME is not an inspectable user-defined function (e.g. a builtin), the
;;; call returns NIL without caching anything useful.
(defun pure-p (name)
  "Return :PURE if NAME is a pure function, NIL if impure or not inspectable.
Lazily computes and caches the purity verdict using the current function body."
  (if (getp name "pure-checked")
      ;; Cache hit: return the stored verdict (:PURE or NIL).
      (getp name "pure")
      ;; Cache miss: retrieve the body via see-source and analyse it.
      (let ((src (errorset (list 'see-source (list 'quote name)))))
        (if (null src)
            ;; Not an inspectable user function — leave cache unpopulated.
            nil
            (let* ((lam  (car src))
                   (body (cddr lam)))
              (defun-check-purity! name body))))))

;;; ─── Helpers ──────────────────────────────────────────────────────────────

(defun opt-sum-list (lst)
  "Sum a list of integers."
  (cond ((null lst) 0)
        (t (+ (car lst) (opt-sum-list (cdr lst))))))

;;; Is FORM side-effect free? Conservative: only known pure primitives.
;;; BOUND is a list of locally-bound names that shadow global definitions;
;;; a call through a shadowed name is not certifiably pure (#225).
;;; Pure is not enough to DELETE a form, which may still signal: see
;;; OPT-TOTAL-P.
(defun opt-pure-p (form &rest bound-arg)
  "Return T if FORM has no observable side effects."
  (let ((bound (car bound-arg)))
    (cond
      ((null form) t)
      ((atom form) t)
      ((eq (car form) 'quote) t)
      ((eq (car form) 'lambda) t)
      ((eq (car form) 'function) t)
      ((and (not (member (car form) bound))
            (member (car form)
                    '(+ - * / car cdr cons list not null atom
                      numberp floatp symbolp consp listp = < > <= >=
                      eq equal zerop onep minusp plusp fixp)))
       (opt-all-pure-p (cdr form) bound))
      (t nil))))

(defun opt-all-pure-p (forms &rest bound-arg)
  (let ((bound (car bound-arg)))
    (cond ((null forms) t)
          ((not (opt-pure-p (car forms) bound)) nil)
          (t (opt-all-pure-p (cdr forms) bound)))))

;;; ─── Evaluation positions (#786) ──────────────────────────────────────────
;;;
;;; A sub-form is code only if a special form evaluates that position, or its
;;; operator is an applicative. Everything else (operands of macros, fexprs,
;;; vau operatives and unknown or locally-bound operators, quoted data,
;;; quasiquote templates, clause data, parameter lists) is left exactly alone.

(def $opt-special-heads
  '(quote quasiquote cond if and or unwind-protect catch throw block
    return-from handler-case def defdynamic defvar lambda function label
    define defexpr defmacro defun-typed with-fuel with-capabilities defun*
    jit-optimize check-type defstruct-typed declare-typed progn setq prog
    return go for while let let* macro fexpr vau $vau))

;; Lexically bound names at the node a rule guard is looking at (lib/24).
(def $opt-bound nil)

;; The parameter names are deliberately odd: BOUNDP and EVAL see them.
(defun opt-global-p ($opt-name)
  "Return T if $OPT-NAME has a value where the optimizer runs."
  (boundp $opt-name))

(defun opt-applicative-head-p ($opt-head)
  "Return T if $OPT-HEAD names a function, which evaluates all its operands."
  (and (boundp $opt-head)
       (let (($opt-value (eval $opt-head)))
         (and (functionp $opt-value)
              ;; Fexprs and vau operatives are FUNCTIONP too; only the
              ;; printed tag tells them apart.
              (not (null (member (substring (prin1-to-string $opt-value) 0 3)
                                 '("<bu" "<la" "<na" "#<B" "#<L"))))))))

(defun opt-proper-list-p (x)
  "Return T if X is a proper list."
  (cond ((null x) t)
        ((atom x) nil)
        (t (opt-proper-list-p (cdr x)))))

(defun opt-symbols (tree)
  "Every symbol in TREE: the names a parameter list may bind."
  (cond ((null tree) nil)
        ((atom tree) (if (symbolp tree) (list tree) nil))
        (t (append (opt-symbols (car tree)) (opt-symbols (cdr tree))))))

(defun opt-bindings-p (bindings)
  "Return T if BINDINGS is a list of (NAME INIT) pairs."
  (cond ((null bindings) t)
        ((atom bindings) nil)
        (t (let ((b (car bindings)))
             (and (consp b) (symbolp (car b)) (consp (cdr b)) (null (cddr b))
                  (opt-bindings-p (cdr bindings)))))))

(defun opt-walk (form bound hook)
  "Rebuild FORM bottom-up, calling (HOOK node bound) on each form in an
evaluation position. BOUND lists the lexically bound names at FORM."
  (funcall hook
           (if (and (consp form) (opt-proper-list-p form))
               (opt-walk-parts form bound hook)
               form)
           bound))

(defun opt-walk-list (forms bound hook)
  (mapcar (lambda (f) (opt-walk f bound hook)) forms))

(defun opt-walk-let* (bindings bound hook)
  "Return (NEW-BINDINGS . BOUND-AFTER) for sequential LET* bindings."
  (if (null bindings)
      (cons nil bound)
      (let* ((b (car bindings))
             (new (list (car b) (opt-walk (cadr b) bound hook)))
             (rest (opt-walk-let* (cdr bindings) (cons (car b) bound) hook)))
        (cons (cons new (car rest)) (cdr rest)))))

(defun opt-walk-setq (args bound hook)
  (cond ((null args) nil)
        ((null (cdr args)) args)
        (t (cons (car args)
                 (cons (opt-walk (cadr args) bound hook)
                       (opt-walk-setq (cddr args) bound hook))))))

(defun opt-walk-parts (form bound hook)
  "FORM, a proper non-empty list, with its evaluated sub-forms walked."
  (let ((head (car form))
        (args (cdr form)))
    (cond
      ((consp head)
       (if (eq (car head) 'lambda)
           (opt-walk-list form bound hook)
           form))
      ((member head bound)
       ;; A locally bound operator may be an operative. Special forms cannot
       ;; be shadowed.
       (if (member head $opt-special-heads)
           (opt-walk-special form bound hook)
           form))
      ((member head $opt-special-heads) (opt-walk-special form bound hook))
      ((and (symbolp head) (opt-applicative-head-p head))
       (cons head (opt-walk-list args bound hook)))
      (t form))))

(defun opt-walk-special (form bound hook)
  (let ((head (car form))
        (args (cdr form)))
    (cond
      ;; Only the three-operand IF is rewritten; any other arity is an error
      ;; the evaluator must still raise (#506).
      ((eq head 'if)
       (if (= (length form) 4)
           (cons head (opt-walk-list args bound hook))
           form))
      ((member head '(progn and or catch throw unwind-protect while))
       (cons head (opt-walk-list args bound hook)))
      ((and (member head '(block return-from)) (consp args))
       (cons head (cons (car args) (opt-walk-list (cdr args) bound hook))))
      ((eq head 'cond)
       (if (opt-all-clauses-p args)
           (cons head (mapcar (lambda (c) (opt-walk-list c bound hook)) args))
           form))
      ((eq head 'setq) (cons head (opt-walk-setq args bound hook)))
      ;; A LET with no body is an evaluator error; leave it to raise (#784).
      ((and (eq head 'let) (consp (cdr args)) (opt-bindings-p (car args)))
       (let ((vars (mapcar (lambda (b) (car b)) (car args))))
         (cons head
               (cons (mapcar (lambda (b)
                               (list (car b) (opt-walk (cadr b) bound hook)))
                             (car args))
                     (opt-walk-list (cdr args) (append vars bound) hook)))))
      ((and (eq head 'let*) (consp (cdr args)) (opt-bindings-p (car args)))
       (let ((walked (opt-walk-let* (car args) bound hook)))
         (cons head
               (cons (car walked)
                     (opt-walk-list (cdr args) (cdr walked) hook)))))
      ((and (eq head 'lambda) (consp args))
       (cons head
             (cons (car args)
                   (opt-walk-list (cdr args)
                                  (append (opt-symbols (car args)) bound)
                                  hook))))
      ((and (eq head 'for) (consp args) (consp (car args))
            (opt-proper-list-p (car args)))
       (let ((spec (car args)))
         (cons head
               (cons (cons (car spec) (opt-walk-list (cdr spec) bound hook))
                     (opt-walk-list (cdr args) (cons (car spec) bound) hook)))))
      ((and (eq head 'defun-typed) (consp args) (consp (cdr args)))
       (let ((inner (append (opt-param-names (cadr args)) bound)))
         (cons head
               (cons (car args)
                     (cons (cadr args)
                           (opt-walk-list (cddr args) inner hook))))))
      (t form))))

;;; The names a DEFUN-TYPED parameter list ((NAME TYPE) ...) binds.
(defun opt-param-names (params)
  (cond ((atom params) nil)
        ((consp (car params))
         (cons (car (car params)) (opt-param-names (cdr params))))
        (t (cons (car params) (opt-param-names (cdr params))))))

(defun opt-all-clauses-p (clauses)
  (cond ((null clauses) t)
        (t (and (consp (car clauses))
                (opt-proper-list-p (car clauses))
                (opt-all-clauses-p (cdr clauses))))))

;;; ─── Quiet and total forms (#787, #788) ───────────────────────────────────

;; The library functions the optimizer may reason about, with the values they
;; had when it loaded: a redefinition is an unknown function.
(def $opt-std-ops
  (mapcar (lambda (name) (cons name (eval name)))
          '(+ - * / car cdr cons list not null atom numberp floatp symbolp
            consp listp = < > <= >= eq equal zerop onep minusp plusp fixp)))

(defun opt-std-op-p (head &rest bound-arg)
  "Return T if HEAD is an unshadowed, unredefined side-effect free primitive."
  (let ((bound (if bound-arg (car bound-arg) $opt-bound)))
    (and (symbolp head)
         (not (member head bound))
         (let ((entry (assoc head $opt-std-ops)))
           (and entry
                (opt-global-p head)
                (eq (opt-global-value head) (cdr entry)))))))

(defun opt-global-value ($opt-name)
  (eval $opt-name))

(defun opt-keyword-p (sym)
  (equal (substring (prin1-to-string sym) 0 1) ":"))

(defun opt-literal-p (form)
  "Return T if FORM evaluates to the same value anywhere, with no effect."
  (cond ((null form) t)
        ((eq form t) t)
        ((atom form) (or (not (symbolp form)) (opt-keyword-p form)))
        (t (and (eq (car form) 'quote)
                (consp (cdr form))
                (null (cddr form))
                (atom (cadr form))))))

;;; A quiet form assigns nothing, calls nothing but the primitives above,
;;; makes no closure and cannot look at the environment. A binding can only be
;;; removed around a quiet body: any other body may observe it (a dynamic
;;; variable, EVAL, THE-ENVIRONMENT, an operative) or change what its
;;; initializer reads.
(defun opt-quiet-p (form bound)
  (cond
    ((atom form) t)
    ((not (opt-proper-list-p form)) nil)
    ((eq (car form) 'quote) t)
    ((eq (car form) 'if) (and (= (length form) 4) (opt-all-quiet-p (cdr form) bound)))
    ((member (car form) '(progn and or)) (opt-all-quiet-p (cdr form) bound))
    ((eq (car form) 'cond)
     (and (opt-all-clauses-p (cdr form))
          (opt-all-quiet-clauses-p (cdr form) bound)))
    ((eq (car form) 'let)
     (and (consp (cdr form))
          (consp (cddr form))
          (opt-bindings-p (cadr form))
          (opt-all-quiet-p (mapcar (lambda (b) (cadr b)) (cadr form)) bound)
          (opt-all-quiet-p (cddr form)
                           (append (mapcar (lambda (b) (car b)) (cadr form))
                                   bound))))
    ((opt-std-op-p (car form) bound) (opt-all-quiet-p (cdr form) bound))
    (t nil)))

(defun opt-all-quiet-p (forms bound)
  (cond ((null forms) t)
        (t (and (opt-quiet-p (car forms) bound)
                (opt-all-quiet-p (cdr forms) bound)))))

(defun opt-all-quiet-clauses-p (clauses bound)
  (cond ((null clauses) t)
        (t (and (opt-all-quiet-p (car clauses) bound)
                (opt-all-quiet-clauses-p (cdr clauses) bound)))))

;;; A parameter list LAMBDA cannot reject: distinct names, no &-keywords.
(defun opt-plain-params-p (params)
  (and (opt-proper-list-p params)
       (opt-all-bindable-p params)
       (opt-distinct-p params)
       (not (member '&rest params))
       (not (member '&optional params))
       (not (member '&key params))))

;;; A total form is quiet and cannot signal, so it may be deleted outright.
(defun opt-total-p (form &rest bound-arg)
  "Return T if evaluating FORM has no effect and cannot signal an error."
  (let ((bound (if bound-arg (car bound-arg) $opt-bound)))
    (cond
      ((opt-literal-p form) t)
      ((atom form) (or (not (null (member form bound))) (opt-global-p form)))
      ((not (opt-proper-list-p form)) nil)
      ((eq (car form) 'quote) (= (length form) 2))
      ((eq (car form) 'lambda)
       (and (consp (cdr form))
            (consp (cddr form))
            (opt-plain-params-p (cadr form))))
      ((not (opt-std-op-p (car form) bound)) nil)
      ((or (eq (car form) 'list)
           (and (member (car form) '(cons eq)) (= (length form) 3))
           (and (member (car form) '(not null atom)) (= (length form) 2)))
       (opt-all-total-p (cdr form) bound))
      (t nil))))

(defun opt-all-total-p (forms bound)
  (cond ((null forms) t)
        (t (and (opt-total-p (car forms) bound)
                (opt-all-total-p (cdr forms) bound)))))

;;; ─── Scope-aware references and substitution (quiet forms only) ───────────

(defun opt-count-refs (sym form)
  "Count free references to SYM in the quiet form FORM."
  (cond
    ((atom form) (if (eq form sym) 1 0))
    ((eq (car form) 'quote) 0)
    ((eq (car form) 'let)
     (+ (opt-sum-list
         (mapcar (lambda (b) (opt-count-refs sym (cadr b))) (cadr form)))
        (if (assoc sym (cadr form))
            0
            (opt-sum-list
             (mapcar (lambda (f) (opt-count-refs sym f)) (cddr form))))))
    (t (+ (opt-count-refs sym (car form))
          (opt-count-refs sym (cdr form))))))

(defun opt-binds-p (sym form)
  "Return T if a LET inside the quiet form FORM rebinds SYM."
  (cond
    ((atom form) nil)
    ((eq (car form) 'quote) nil)
    ((and (eq (car form) 'let) (assoc sym (cadr form))) t)
    (t (or (opt-binds-p sym (car form))
           (opt-binds-p sym (cdr form))))))

(defun opt-subst-all (new sym forms)
  (mapcar (lambda (f) (opt-subst new sym f)) forms))

(defun opt-subst (new sym form)
  "Replace free references to SYM by NEW in the quiet form FORM."
  (cond
    ((eq form sym) new)
    ((atom form) form)
    ((eq (car form) 'quote) form)
    ((eq (car form) 'cond)
     (cons 'cond (mapcar (lambda (c) (opt-subst-all new sym c)) (cdr form))))
    ((eq (car form) 'let)
     (cons 'let
           (cons (mapcar (lambda (b) (list (car b) (opt-subst new sym (cadr b))))
                         (cadr form))
                 (if (assoc sym (cadr form))
                     (cddr form)
                     (opt-subst-all new sym (cddr form))))))
    (t (cons (car form) (opt-subst-all new sym (cdr form))))))

;;; Is the reference to SYM the first thing evaluating FORM does, ignoring
;;; literals? Only then may an arbitrary initializer move to it: same number
;;; of evaluations, same order, same scope.
(defun opt-first-use-p (sym form)
  (cond
    ((eq form sym) t)
    ((atom form) nil)
    ((eq (car form) 'quote) nil)
    ((eq (car form) 'cond)
     (and (consp (cdr form)) (opt-first-use-p sym (car (cadr form)))))
    ((eq (car form) 'let)
     (and (consp (cadr form)) (opt-first-use-p sym (cadr (car (cadr form))))))
    ((member (car form) '(if progn and or))
     (and (consp (cdr form)) (opt-first-use-p sym (cadr form))))
    (t (opt-first-operand-p sym (cdr form)))))

(defun opt-first-operand-p (sym operands)
  (cond ((null operands) nil)
        ((opt-literal-p (car operands))
         (opt-first-operand-p sym (cdr operands)))
        (t (opt-first-use-p sym (car operands)))))

;;; ── LET pass ──────────────────────────────────────────────────────────────

(defun opt-let-body (form)
  "Return the LET body as a single form: an implicit PROGN when the body
has more than one form (#784)."
  (let ((forms (cddr form)))
    (if (null (cdr forms))
        (car forms)
        (cons 'progn forms))))

(defun opt-bindable-p (var)
  (and (symbolp var)
       (not (null var))
       (not (eq var t))
       (not (opt-keyword-p var))
       (not (member var $opt-special-heads))))

(defun opt-distinct-p (names)
  (cond ((null names) t)
        ((member (car names) (cdr names)) nil)
        (t (opt-distinct-p (cdr names)))))

;;; The body of the LET FORM if its bindings may be rewritten, else NIL.
(defun opt-reducible-body (form bound)
  (if (and (consp form)
           (eq (car form) 'let)
           (consp (cdr form))
           (consp (cddr form))
           (opt-bindings-p (cadr form)))
      (let* ((vars (mapcar (lambda (b) (car b)) (cadr form)))
             (body (opt-let-body form)))
        (if (and (opt-distinct-p vars)
                 (opt-all-bindable-p vars)
                 (opt-quiet-p body (append vars bound)))
            (list body)
            nil))
      nil))

(defun opt-all-bindable-p (vars)
  (cond ((null vars) t)
        (t (and (opt-bindable-p (car vars)) (opt-all-bindable-p (cdr vars))))))

;;; Return (KEPT-BINDINGS . NEW-BODY). VARS are all the names this LET binds;
;;; OTHERS-QUIET says no initializer can assign the variable another one reads.
(defun opt-reduce-bindings (bindings body vars others-quiet bound)
  (if (null bindings)
      (cons nil body)
      (let* ((b (car bindings))
             (var (car b))
             (init (cadr b))
             (rest (cdr bindings)))
        (cond
          ((opt-literal-p init)
           (opt-reduce-bindings rest (opt-subst init var body)
                                vars others-quiet bound))
          ;; A variable copy: the source must not be captured on the way.
          ((and (symbolp init)
                others-quiet
                (opt-total-p init bound)
                (not (member init vars))
                (not (opt-binds-p init body)))
           (opt-reduce-bindings rest (opt-subst init var body)
                                vars others-quiet bound))
          ;; Unused, and dropping the initializer loses nothing.
          ((and (= (opt-count-refs var body) 0)
                (opt-total-p init bound))
           (opt-reduce-bindings rest body vars others-quiet bound))
          (t
           (let ((tail (opt-reduce-bindings rest body vars others-quiet bound)))
             (cons (cons b (car tail)) (cdr tail))))))))

(defun opt-simplify-let (form bound)
  "Drop or inline the bindings of the LET FORM where that changes nothing."
  (let ((body (opt-reducible-body form bound)))
    (if (null body)
        form
        (let* ((bindings (cadr form))
               (vars (mapcar (lambda (b) (car b)) bindings))
               (others-quiet
                (opt-all-quiet-p (mapcar (lambda (b) (cadr b)) bindings) bound))
               (reduced (opt-reduce-bindings bindings (car body)
                                             vars others-quiet bound)))
          (if (null (car reduced))
              (cdr reduced)
              (list 'let (car reduced) (cdr reduced)))))))

;;; ── PROGN pass ────────────────────────────────────────────────────────────

(defun opt-flatten-progn (forms)
  "Flatten (progn (progn a b) c) -> (a b c)."
  (cond
    ((null forms) nil)
    ((and (consp (car forms))
          (eq (caar forms) 'progn)
          (consp (cdar forms))
          (opt-proper-list-p (car forms)))
     (append (cdar forms) (opt-flatten-progn (cdr forms))))
    (t (cons (car forms) (opt-flatten-progn (cdr forms))))))

(defun opt-progn-prune (forms bound)
  "Remove non-tail forms that cannot have any effect."
  (cond
    ((null (cdr forms)) forms)
    ((opt-total-p (car forms) bound) (opt-progn-prune (cdr forms) bound))
    (t (cons (car forms) (opt-progn-prune (cdr forms) bound)))))

(defun opt-simplify-progn (form bound)
  (let ((flat (opt-flatten-progn (cdr form))))
    (if (null flat)
        nil
        (let ((kept (opt-progn-prune flat bound)))
          (if (null (cdr kept))
              (car kept)
              (cons 'progn kept))))))

(defun opt-pass-node (form bound)
  (cond
    ((atom form) form)
    ((eq (car form) 'progn)
     (if (opt-proper-list-p form) (opt-simplify-progn form bound) form))
    ((eq (car form) 'let) (opt-simplify-let form bound))
    (t form)))

;;; ── Typed identities ──────────────────────────────────────────────────────
;;;
;;; (+ x 0) is X only if X is a number: it is an error for a string, and it
;;; turns -0.0 into 0.0. A DEFUN-TYPED parameter declared INT64 is the one
;;; place the source says enough.

(defun opt-int-identity (form bound vars)
  (if (and (consp form)
           (opt-proper-list-p form)
           (= (length form) 3)
           (opt-std-op-p (car form) bound))
      (let* ((op (car form))
             (a (cadr form))
             (b (caddr form))
             (va (and (symbolp a) (member a vars)))
             (vb (and (symbolp b) (member b vars))))
        (cond
          ((and va (equal b 0) (member op '(+ -))) a)
          ((and vb (equal a 0) (eq op '+)) b)
          ((and va (equal b 1) (member op '(* /))) a)
          ((and vb (equal a 1) (eq op '*)) b)
          ((and va (equal b 0) (eq op '*)) 0)
          ((and vb (equal a 0) (eq op '*)) 0)
          (t form)))
      form))

(defun opt-int64-params (params)
  (cond ((atom params) nil)
        ((and (consp (car params))
              (consp (cdr (car params)))
              (eq (cadr (car params)) 'int64))
         (cons (car (car params)) (opt-int64-params (cdr params))))
        (t (opt-int64-params (cdr params)))))

(defun opt-rebound-p (sym form)
  "Return T if FORM may bind SYM again (conservative: any LET-like binder)."
  (cond
    ((atom form) nil)
    ((eq (car form) 'quote) nil)
    ((and (member (car form) '(let let* lambda for prog)) (consp (cdr form)))
     (or (not (null (member sym (opt-symbols (cadr form)))))
         (opt-rebound-p sym (car (cdr form)))
         (opt-rebound-p sym (cdr (cdr form)))))
    (t (or (opt-rebound-p sym (car form))
           (opt-rebound-p sym (cdr form))))))

(defun opt-typed-identities (form)
  "Apply INT64 identities to the body of a DEFUN-TYPED form."
  (if (and (consp form)
           (eq (car form) 'defun-typed)
           (opt-proper-list-p form)
           (> (length form) 3))
      (let* ((params (caddr form))
             (vars (filter (lambda (v) (not (opt-rebound-p v (cdddr form))))
                           (opt-int64-params params)))
             (hook (lambda (node bound) (opt-int-identity node bound vars))))
        (cons 'defun-typed
              (cons (cadr form)
                    (cons params
                          (opt-walk-list (cdddr form)
                                         (opt-param-names params)
                                         hook)))))
      form))

;;; ─── Main pass ────────────────────────────────────────────────────────────

(defun opt-pass (form &rest bound-arg)
  "Recursively apply Lisp-level optimization passes to FORM.
BOUND is an optional list of locally-bound names that shadow globals."
  (opt-typed-identities
   (opt-walk form (car bound-arg) #'opt-pass-node)))

;;; ── COLLAPSE-FRAMES pass ──────────────────────────────────────────────────
;;;
;;; 1. (let ((x e)) x) → e, and (let ((x e)) body) → body[x←e] when e and the
;;;    body are quiet and x is referred to once, before anything else is
;;;    evaluated.
;;; 2. (let outer (let inner body)) → (let merged body) when the names are
;;;    disjoint, and the inner inits are quiet and use no outer name.

(defun opt-collapse-single (form bound)
  (let ((body (opt-reducible-body form bound)))
    (if (and body (consp (cadr form)) (null (cdr (cadr form))))
        (let ((var (car (car (cadr form))))
              (init (cadr (car (cadr form)))))
          ;; The body's operator is looked up before its operands are
          ;; evaluated, so only a quiet initializer, which cannot redefine
          ;; it, may move into an operand position.
          (if (or (eq (car body) var)
                  (and (opt-quiet-p init bound)
                       (= (opt-count-refs var (car body)) 1)
                       (opt-first-use-p var (car body))))
              (opt-subst init var (car body))
              form))
        form)))

(defun opt-uses-any-p (vars forms)
  "Return T if any of the quiet FORMS refers to any of VARS."
  (cond ((null vars) nil)
        ((> (opt-count-refs (car vars) forms) 0) t)
        (t (opt-uses-any-p (cdr vars) forms))))

(defun opt-merge-lets (form bound)
  (if (and (consp form)
           (eq (car form) 'let)
           (consp (cdr form))
           (consp (cddr form))
           (null (cdddr form))
           (opt-bindings-p (cadr form))
           (consp (caddr form))
           (eq (car (caddr form)) 'let)
           (consp (cdr (caddr form)))
           (consp (cddr (caddr form)))
           (opt-bindings-p (cadr (caddr form))))
      (let* ((outer (cadr form))
             (inner (cadr (caddr form)))
             (outer-vars (mapcar (lambda (b) (car b)) outer))
             (inits (mapcar (lambda (b) (cadr b)) inner))
             (names (append outer-vars (mapcar (lambda (b) (car b)) inner))))
        (if (and (opt-distinct-p names)
                 (opt-all-bindable-p names)
                 (opt-all-quiet-p inits (append outer-vars bound))
                 (not (opt-uses-any-p outer-vars inits)))
            (cons 'let (cons (append outer inner) (cddr (caddr form))))
            form))
      form))

(defun opt-collapse-node (form bound)
  (cond
    ((atom form) form)
    ((eq (car form) 'let)
     (let ((simple (opt-simplify-let form bound)))
       (opt-merge-lets (opt-collapse-single simple bound) bound)))
    (t form)))

(defun opt-collapse-frames (form &rest bound-arg)
  "Recursively apply collapse-frames passes to FORM."
  (opt-walk form (car bound-arg) #'opt-collapse-node))

;;; ─── Top-level entry point ────────────────────────────────────────────────

;;; The functions FORM itself redefines. Its calls to them mean something else
;;; than they do now, so the passes treat those names as locally bound.
(defun opt-redefined (form)
  (cond
    ((atom form) nil)
    ((eq (car form) 'quote) nil)
    (t (let ((rest (append (opt-redefined (car form))
                           (opt-redefined (cdr form)))))
         (if (and (member (car form) '(def define defun defun* defmacro defexpr setq))
                  (consp (cdr form))
                  (symbolp (cadr form))
                  (not (null (cadr form)))
                  (opt-global-p (cadr form))
                  (functionp (opt-global-value (cadr form))))
             (cons (cadr form) rest)
             rest)))))

(defun optimize-form (form)
  "Run Lisp-level passes, frame-collapse, then the builtin constant-folder on FORM."
  (let ((bound (opt-redefined form)))
    (optimize (opt-collapse-frames (opt-pass form bound) bound))))

;;; ─── $opt vau ────────────────────────────────────────────────────────────
;;;
;;; Usage: ($opt expr)
;;; Evaluates EXPR with optimization applied before execution.
;;; Memoized: the same unevaluated form (by eq identity) is optimized once (#234).
(def $opt-cache (make-hash-table))
(def $opt
  ($vau (x e)
    (let ((form (car x)))
      (if (has-key-p $opt-cache form)
          (eval (gethash $opt-cache form) e)
          (let ((opt (optimize-form form)))
            (set-bang $opt-cache form opt)
            (eval opt e))))))

;;; ─── Optimizer → typed compiler bridge ───────────────────────────────────
;;;
;;; Usage:
;;;   (defun-typed-opt (name ret) ((arg ty) ...) body...)
;;;
;;; Reconstructs the ordinary DEFUN-TYPED form, runs the Lisp optimizer passes
;;; over that source, and evaluates the optimized definition in the caller's
;;; environment. The evaluator's existing DEFUN-TYPED path then performs HM
;;; checking and native compilation as usual.
(defvau defun-typed-opt (x e)
  "Optimize a DEFUN-TYPED definition before HM checking and native compilation."
  (eval (optimize-form (cons 'defun-typed x)) e))

;;; REQUIRE-ABLE (issue #256): `(require 'optimizer-vau)` on a with_prelude()
;;; environment loads exactly this file. with_stdlib() still loads it
;;; unconditionally, unchanged.
;;; Registered as a module for introspection (issue #56). The optimizer
;;; entry points stay FLAT (`optimize-form` is the compiler pipeline hook,
;;; shared with lib/24-rules.lisp); this DEFMODULE only records metadata.
(require 'modules)
(defmodule optimizer-vau
  (:export opt-pure-p opt-all-pure-p opt-total-p opt-pass opt-collapse-frames
           optimize-form defun-typed-opt))
(provide 'optimizer-vau)

