;;; 48-elaborate.lisp -- the elaborator to Lamedh Core (#889, task E0 = #893).
;;;
;;; An OPT-IN library (`--library elaborate`, `(require 'elaborate)`): it never
;;; autoloads (D12).  It is the scaffold of the elaborator that will rewrite
;;; surface Lamedh into the Core term language of #811, settled by D1 and D4
;;; of the #889 decision table:
;;;
;;;   term    ::= (lex Nat Nat) | (global SYM) | (dyn SYM)
;;;             | (quote datum)
;;;             | (lambda params body) | (vau (SYM SYM) body)
;;;             | (app term term*) | (opapp term datum*) | (dispatch term datum*)
;;;             | (if term term term)
;;;             | (let binds body) | (letrec binds body)
;;;             | (set! var term) | (seq term term*)
;;;             | (dynbind varbinds body)
;;;             | (catch term term) | (throw term term)
;;;             | (unwind-protect term term)
;;;             | (handle term clauses)
;;;             | (fence (SYM*) body)
;;;             | (prim SYM term*)
;;;   params    ::= (SYM* [. SYM]) | SYM   (a bare SYM is the rest-only list)
;;;   binds     ::= ((SYM term)*)
;;;   varbinds  ::= (((dyn SYM) term)*)
;;;   var       ::= (lex Nat Nat) | (global SYM) | (dyn SYM)   (set! targets)
;;;   clauses   ::= ((SYM SYM term)*)
;;;   datum     ::= integer | SYM | string | NIL | (datum . datum)
;;;
;;; The Lean side reads the same text with `Term.ofDatum`
;;; (lean/Lamedh/Term.lean); CORE-TERM-P accepts exactly what it accepts, so
;;; a bare atom is NOT a term (`1` is `(quote 1)`), `vau` takes exactly two
;;; distinct symbols (operands, environment; KERNEL.md Part VI), `dynbind`
;;; binders are `(dyn SYM)` only, `seq` needs at least one term, every list position is a proper list, and the operands of `opapp`
;;; and `dispatch` and the body of `quote` are plain datums (unchecked beyond
;;; being data).  `fence` carries capabilities only; fuel is out of scope
;;; (D11).
;;;
;;; ELABORATE (E1, #894; E2, #895; E3, #896; E5, #898) handles atoms, QUOTE, IF, PROGN,
;;; SETQ, LAMBDA, LET and LET*; every other form signals `elaborate:
;;; unsupported form` until E4..E13 land.  ELABORATE is `($elab form nil)'; $ELAB threads a SCOPE (a
;;; list of frames, innermost first, each the names one lambda or let binds) through
;;; every recursive call, and $ELAB-VAR is the one function that turns a bare
;;; symbol into a variable (E5, #898).
;;;
;;; Arity and shape errors (if, quote, lambda parameter lists, ...) are raised
;;; at ELABORATION time, whereas the tree-walker raises them lazily, when the
;;; offending form is reached (`(if t 1 (if 2 3))` is 1 there and an error
;;; here).  KERNEL.md Part VI permits the eager behaviour.  Decisions:
;;;
;;;   * Self-evaluating atoms (KERNEL.md Part VI): an integer, a string, NIL,
;;;     T and a keyword each elaborate to `(quote ATOM)`.  T is a constant
;;;     (`(setq t 1)` is an error), so it is never a variable.  Floats, chars
;;;     and every opaque value are self-evaluating in the reference but are
;;;     not Core datums (D4), so they signal.
;;;   * A bare symbol is resolved by $ELAB-VAR (E5, #898), by identity (`eq`),
;;;     never by name, searching SCOPE innermost frame first: `(lex depth
;;;     index)`, depth = frames out, index = position in that frame (fixed
;;;     parameters in order, then the rest parameter, as Eval.lean:47; a let
;;;     frame's bindings in order; a repeated let name is its LATER position).
;;;     Not found: `(dyn SYM)` if SYM is currently dynamic (#819, the Common Lisp
;;;     rule applied at elaboration time), else `(global SYM)`.  Special-form
;;;     names are not reserved (`(let ((if 3)) if)` is 3).  A symbol with an empty
;;;     print name has no Core text form and is rejected, as variable or binder.
;;;   * Binding a dynamic symbol (lambda parameter, let/let* name) needs `dynbind`,
;;;     which is #901 (E8): until then it signals `elaborate: unsupported form`,
;;;     never a lexical binding.  Dynamic status is that of elaboration time; the
;;;     reference decides per reference at run time, so a closure built before a
;;;     later `defdynamic` differs (docs/core-inventory.md, cross-cutting 1).
;;;   * `$ELAB-FRESH` makes the fresh variables E4 (#897) needs: uninterned
;;;     (`gensym`), so by-identity resolution means no user symbol can capture them.
;;;   * `(quote d)` is kept as `(quote d)`; d must be a Core datum.
;;;   * `(if a b c)` needs exactly three operands in every position.
;;;   * `(progn)` is `(quote nil)`, `(progn e)` is E (a one-term SEQ is E),
;;;     `(progn e1 e2 ...)` is `(seq E1 E2 ...)`.
;;;   * `(setq)` is `(quote nil)`; `(setq v e ...)` is `(set! V E)` per pair,
;;;     joined by SEQ when there are several (value: the last assignment's).
;;;     The target is resolved like a variable (`(lex ..)`, `(dyn V)` or `(global V)`).
;;;     The reference creates a binding when none exists (KERNEL.md Part VI); that
;;;     run-time rule is E6's.
;;;   * `(lambda PARAMS body...)` is `(lambda CPARAMS BODY)`: zero body forms
;;;     give `(quote nil)`, one is itself, several a SEQ (KERNEL.md Part VI;
;;;     the operand list must be proper and PARAMS present).  PARAMS is a
;;;     proper list, a dotted list, a bare symbol (rest-only), or has a
;;;     trailing `&rest r' (never both `&rest' and a dotted tail); `&rest r'
;;;     and `. r' elaborate to the same D4 rest tail, and `(&rest r)` to the
;;;     bare symbol `r`.  Any other &-name (`&optional`, ...), a non-symbol,
;;;     NIL, a keyword, T, or a duplicate name is an error, as in the reference.
;;;   * `(let ((x e)...) body...)` is one Core `let`.  Every init is elaborated
;;;     in the outer SCOPE; the body runs in SCOPE with the names pushed, in
;;;     order.  A binding is exactly `(NAME INIT)`: a bare NAME, `(NAME)`, a
;;;     dotted pair or a longer list is an error, as in the reference.  The
;;;     binding list must be proper, the body must be proper and non-empty
;;;     (`(let ((x 1)))` is an error there too).  A NAME is a non-NIL symbol,
;;;     not T, not a keyword; a `&`-name is allowed (`(let ((&rest 1)) 1)` is 1).
;;;     A repeated name is kept twice: the reference resolves `(let ((x 1)
;;;     (x 2)) x)` to 2, so a repeated name resolves to the later position.
;;;   * `(let* ...)` is nested single-binding Core `let`s, one per binding, each
;;;     init elaborated in the scope of the bindings above it.  With no bindings
;;;     it is `(let () body)`, so the frame count matches `let`.  KNOWN DIVERGENCE:
;;;     the reference's `let*` is one shared frame, so a closure made before a
;;;     repeated name is rebound keeps the earlier value:
;;;     `(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))` is 2 there and 1 as
;;;     nested lets (see the LET* row of docs/core-inventory.md).  Not resolved
;;;     here; the nested derivation is the one the #889 decision table settles.

;; Length of a proper list, or -1 when X is not one.
(defun $elab-proper-length (x)
  (let ((n 0))
    (while (consp x)
      (setq n (+ n 1))
      (setq x (cdr x)))
    (if (null x) n -1)))

(defun $elab-sym-p (x)
  "A Core symbol: a non-NIL symbol with a non-empty print name (the empty
name prints as nothing, so `(GLOBAL )` would not read back)."
  (and x (symbolp x) (> (length (princ-to-string x)) 0)))

(defun $elab-nat-p (x)
  (and (numberp x) (not (floatp x)) (>= x 0)))

;; The datum type of D4: integers, symbols, strings, NIL and conses of datums.
(defun core-datum-p (x)
  "True iff X is a Core datum: an integer, symbol, string, NIL, or a cons of datums."
  (cond ((consp x) (and (core-datum-p (car x)) (core-datum-p (cdr x))))
        ((null x) t)
        ((symbolp x) (> (length (princ-to-string x)) 0))
        ((stringp x) t)
        ((numberp x) (not (floatp x)))
        (t nil)))

;; All of LIST are Core datums; LIST is a proper list.
(defun $elab-datums-p (list)
  (and (>= ($elab-proper-length list) 0)
       (let ((ok t))
         (while (and ok (consp list))
           (setq ok (core-datum-p (car list)))
           (setq list (cdr list)))
         ok)))

;; All of LIST satisfy PRED; LIST is a proper list.
(defun $elab-all-p (pred list)
  (and (>= ($elab-proper-length list) 0)
       (let ((ok t))
         (while (and ok (consp list))
           (setq ok (funcall pred (car list)))
           (setq list (cdr list)))
         ok)))

(defun $elab-var-p (x)
  "A resolved variable: (lex Nat Nat), (global SYM) or (dyn SYM)."
  (and (consp x)
       (let ((n ($elab-proper-length x)))
         (cond ((eq (car x) 'lex)
                (and (= n 3) ($elab-nat-p (cadr x)) ($elab-nat-p (car (cddr x)))))
               ((or (eq (car x) 'global) (eq (car x) 'dyn))
                (and (= n 2) ($elab-sym-p (cadr x))))
               (t nil)))))

;; (SYM* [. SYM]) or a bare non-NIL SYM (rest-only); NIL is the empty list.
(defun $elab-params-p (x)
  (if (consp x)
      (progn
        (while (consp x)
          (if ($elab-sym-p (car x))
              (setq x (cdr x))
              (setq x 0)))
        (or (null x) ($elab-sym-p x)))
      (or (null x) ($elab-sym-p x))))

(defun $elab-term-list-p (list)
  (and (>= ($elab-proper-length list) 0)
       ($elab-all-p #'core-term-p list)))

;; ((SYM term)*)
(defun $elab-binding-p (b)
  (and (= ($elab-proper-length b) 2)
       ($elab-sym-p (car b))
       (core-term-p (cadr b))))

;; (((dyn SYM) term)*)
(defun $elab-dynbinding-p (b)
  (and (= ($elab-proper-length b) 2)
       (= ($elab-proper-length (car b)) 2)
       (eq (car (car b)) 'dyn)
       ($elab-sym-p (cadr (car b)))
       (core-term-p (cadr b))))

;; ((SYM SYM term)*)
(defun $elab-clause-p (c)
  (and (= ($elab-proper-length c) 3)
       ($elab-sym-p (car c))
       ($elab-sym-p (cadr c))
       (core-term-p (car (cddr c)))))

(defun core-term-p (x)
  "True iff X is a well-formed Lamedh Core term in the D4 concrete syntax.
Accepts exactly what lean/Lamedh/Term.lean `Term.ofDatum` accepts."
  (and (consp x)
       (symbolp (car x))
       (car x)
       (let ((h (car x)) (n ($elab-proper-length x)))
         (cond ((or (eq h 'lex) (eq h 'global) (eq h 'dyn)) ($elab-var-p x))
               ((eq h 'quote) (and (= n 2) (core-datum-p (cadr x))))
               ((eq h 'lambda)
                (and (= n 3) ($elab-params-p (cadr x)) (core-term-p (car (cddr x)))))
               ((eq h 'vau)
                (and (= n 3)
                     (let ((pe (cadr x)))
                       (and (= ($elab-proper-length pe) 2)
                            ($elab-sym-p (car pe))
                            ($elab-sym-p (cadr pe))
                            (not (eq (car pe) (cadr pe)))))
                     (core-term-p (car (cddr x)))))
               ((eq h 'app)
                (and (>= n 2) (core-term-p (cadr x)) ($elab-term-list-p (cddr x))))
               ((or (eq h 'opapp) (eq h 'dispatch))
                (and (>= n 2) (core-term-p (cadr x)) ($elab-datums-p (cddr x))))
               ((eq h 'if)
                (and (= n 4) (core-term-p (cadr x)) (core-term-p (car (cddr x)))
                     (core-term-p (cadr (cddr x)))))
               ((or (eq h 'let) (eq h 'letrec))
                (and (= n 3) ($elab-all-p #'$elab-binding-p (cadr x))
                     (core-term-p (car (cddr x)))))
               ((eq h 'set!)
                (and (= n 3) ($elab-var-p (cadr x)) (core-term-p (car (cddr x)))))
               ((eq h 'seq) (and (>= n 2) ($elab-term-list-p (cdr x))))
               ((eq h 'dynbind)
                (and (= n 3) ($elab-all-p #'$elab-dynbinding-p (cadr x))
                     (core-term-p (car (cddr x)))))
               ((or (eq h 'catch) (eq h 'throw) (eq h 'unwind-protect))
                (and (= n 3) (core-term-p (cadr x)) (core-term-p (car (cddr x)))))
               ((eq h 'handle)
                (and (= n 3) (core-term-p (cadr x))
                     ($elab-all-p #'$elab-clause-p (car (cddr x)))))
               ((eq h 'fence)
                (and (= n 3) ($elab-all-p #'$elab-sym-p (cadr x))
                     (core-term-p (car (cddr x)))))
               ((eq h 'prim)
                (and (>= n 2) ($elab-sym-p (cadr x)) ($elab-term-list-p (cddr x))))
               (t nil)))))

;; X is a symbol whose print name starts with the character CH.  The empty
;; name starts with nothing, so the guard on LENGTH comes first.
(defun $elab-first-char-p (x ch)
  (and (symbolp x) x
       (let ((s (princ-to-string x)))
         (and (> (length s) 0) (equal (char-at s 0) ch)))))

(defun $elab-keyword-p (x) ($elab-first-char-p x ":"))

(defun $elab-quoted (x) (list 'quote x))

;; The scope is a list of frames, innermost first; a frame is the list of the
;; names a lambda or let binds (lambda: fixed parameters in order, then the
;; rest parameter, as Eval.lean:47; let: the bindings in order).

;; The global, retroactive dynamic registry has no Lisp-level predicate, so it is
;; probed by behaviour: a closure made in a child of the load-time global
;; environment reads SYM; if SYM is dynamic, a LET of SYM around the call is a
;; shallow binding of the one global cell and the closure sees it; if it is not,
;; the closure reads the global cell (or fails, unbound) and never the marker.
;; Evaluating in a fresh child of the global environment keeps the probe's own
;; locals out of the symbol's way; the probe has no side effect.
(def $elab-genv (the-environment))

(defun $elab-dynamic-p ($sym)
  "True iff SYM is currently marked dynamic (defdynamic/defvar) in the registry."
  (let* (($m (cons nil nil))
         ($e (make-environment $elab-genv))
         ($f (eval (list 'lambda nil $sym) $e))
         ($r (handler-case
               (eval (list 'let (list (list $sym (list 'quote $m)))
                           (list (list 'quote $f)))
                     $e)
               (error (c) nil))))
    (eq $r $m)))

;; The frame position of SYM in FRAME, by identity (EQ), or NIL.  A repeated
;; name resolves to its LAST position, as `(let ((x 1) (x 2)) x)` is 2 in the
;; reference.
(defun $elab-frame-index (sym frame)
  (let ((i 0) (found nil))
    (while (consp frame)
      (when (eq (car frame) sym) (setq found i))
      (setq i (+ i 1))
      (setq frame (cdr frame)))
    found))

;; (lex depth index) for SYM in SCOPE, innermost frame first, or NIL.
(defun $elab-lex (sym scope)
  (let ((depth 0) (out nil))
    (while (and (consp scope) (null out))
      (let ((i ($elab-frame-index sym (car scope))))
        (when i (setq out (list 'lex depth i))))
      (setq depth (+ depth 1))
      (setq scope (cdr scope)))
    out))

;; The ONE place a bare symbol becomes a Core variable (E5, #898): resolve by
;; identity (EQ), never by name, since distinct symbols can share a print name
;; and the reference keeps them apart.  A lexical frame wins; otherwise a symbol
;; marked dynamic is (dyn SYM); otherwise (global SYM).  Dynamic status is that
;; of ELABORATION time (#819: the Common Lisp rule); the reference decides it
;; per reference at run time, so a closure built before a later `defdynamic`
;; differs (docs/core-inventory.md, cross-cutting question 1).  A dynamic symbol
;; is never lexically bound: $ELAB-BINDER refuses to bind one.
(defun $elab-var (sym scope)
  (unless ($elab-sym-p sym)
    (error "elaborate: symbol with an empty name is not a Core symbol"))
  ($elab-reserved-check sym)
  (let ((lex ($elab-lex sym scope)))
    (cond (lex lex)
          (($elab-dynamic-p sym) (list 'dyn sym))
          (t (list 'global sym)))))

;; Every name a lambda or let binds passes through here.  A dynamic symbol is
;; bound with `dynbind`, which is #901's (E8) job; until it lands, binding one
;; is refused rather than silently made lexical (a lexical frame would shadow
;; the `(dyn SYM)` references the body must have).
(defun $elab-binder (name)
  (unless ($elab-sym-p name)
    (error "elaborate: symbol with an empty name is not a Core symbol"))
  ($elab-reserved-check name)
  (when ($elab-dynamic-p name)
    (error "elaborate: unsupported form (binding a dynamic variable needs dynbind, #901)"))
  name)

;; FRESH VARIABLES (for E4, #897, and later passes).  A desugaring that needs a
;; temporary must not capture a user variable.  Because resolution is by
;; identity, an UNINTERNED symbol (`gensym`) cannot be referred to by any
;; user-written symbol, even one with the same print name.  $ELAB-FRESH makes
;; one; bind it with a `let`/`lambda` and refer to it by that same object.
(defun $elab-fresh ()
  (gensym))

;; Elaborate each form of the proper list FORMS.
(defun $elab-each (forms scope)
  (let ((out nil))
    (while (consp forms)
      (setq out (cons ($elab (car forms) scope) out))
      (setq forms (cdr forms)))
    (reverse out)))

;; A body: zero forms is NIL, one form is itself, several are a SEQ.
(defun $elab-body (forms scope)
  (let ((n ($elab-proper-length forms)))
    (cond ((= n 0) (list 'quote nil))
          ((= n 1) ($elab (car forms) scope))
          (t (cons 'seq ($elab-each forms scope))))))

(defun $elab-setq-target (v scope)
  (if (and v (symbolp v) (not ($elab-keyword-p v)) (not (eq v t)))
      ($elab-var v scope)
      (error "elaborate: setq variable must be a non-keyword symbol other than T")))

(defun $elab-setq (pairs scope)
  (let ((out nil))
    (while (consp pairs)
      (if (consp (cdr pairs))
          (setq out (cons (list 'set! ($elab-setq-target (car pairs) scope)
                                ($elab (cadr pairs) scope))
                          out))
          (error "elaborate: setq requires an even number of operands"))
      (setq pairs (cddr pairs)))
    (cond ((null out) (list 'quote nil))
          ((null (cdr out)) (car out))
          (t (cons 'seq (reverse out))))))

(defun $elab-amp-p (x) ($elab-first-char-p x "&"))

;; A binder name: a non-NIL, non-keyword symbol other than T, not &-prefixed.
(defun $elab-param-name (x)
  (cond ((not (and x (symbolp x))) (error "elaborate: lambda parameters must be symbols"))
        ((eq x t) (error "elaborate: lambda cannot rebind the constant T"))
        (($elab-keyword-p x) (error "elaborate: lambda cannot bind a keyword"))
        (($elab-amp-p x)
         (error "elaborate: only &REST is supported in lambda parameter lists"))
        (t ($elab-binder x))))

(defun $elab-dup (names)
  (let ((dup nil))
    (while (and (consp names) (null dup))
      (when (member (car names) (cdr names)) (setq dup (car names)))
      (setq names (cdr names)))
    dup))

;; Parse a surface parameter list: proper, dotted, `&rest r' or a bare
;; symbol.  Returns (FIXED REST): FIXED the fixed names in order, REST the
;; rest name or NIL.  Rejects what the reference rejects at definition time.
(defun $elab-parse-params (params)
  (let ((fixed nil) (rest nil) (x params) (done nil))
    (when (and (not (consp x)) x)
      (cond ((eq x '&rest) (error "elaborate: &rest must follow a parameter list"))
            ((symbolp x) (setq rest ($elab-param-name x) x nil))
            (t (error "elaborate: lambda parameter list must be a proper list or end in a rest symbol"))))
    (while (and (consp x) (not done))
      (if (eq (car x) '&rest)
          (progn
            (if (and (consp (cdr x)) (null (cddr x)) (symbolp (cadr x)) (cadr x))
                (setq rest ($elab-param-name (cadr x)))
                (if (and (consp (cdr x)) (consp (cddr x)))
                    (error "elaborate: only one symbol can follow &rest")
                    (if (and (consp (cdr x)) (null (cddr x)))
                        (error "elaborate: &rest must be followed by a symbol")
                        (if (null (cdr x))
                            (error "elaborate: &rest must be followed by a symbol")
                            (error "elaborate: parameter list has both &rest and a dotted tail")))))
            (setq done t x nil))
          (progn
            (setq fixed (cons ($elab-param-name (car x)) fixed))
            (setq x (cdr x)))))
    (when x
      (if (and (symbolp x) (null rest))
          (setq rest ($elab-param-name x))
          (error "elaborate: lambda parameter list must be a proper list or end in a rest symbol")))
    (setq fixed (reverse fixed))
    (let ((dup ($elab-dup (if rest (append fixed (list rest)) fixed))))
      (when dup (error "elaborate: duplicate parameter in lambda parameter list")))
    (list fixed rest)))

;; (FIXED REST) to the D4 params: (SYM* [. SYM]) | SYM.
(defun $elab-core-params (fixed rest)
  (let ((acc rest))
    (dolist (p (reverse fixed)) (setq acc (cons p acc)))
    acc))

(defun $elab-lambda (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: lambda operands must be a proper list"))
          ((< n 2) (error "elaborate: lambda requires a parameter list"))
          (t (let* ((parsed ($elab-parse-params (cadr form)))
                    (fixed (car parsed))
                    (rest (cadr parsed))
                    (frame (if rest (append fixed (list rest)) fixed)))
               (list 'lambda ($elab-core-params fixed rest)
                     ($elab-body (cddr form) (cons frame scope))))))))

;; ---- LET and LET* (E3, #896) ----
;; The shape shared by both: a proper operand list, a proper binding list of
;; (NAME INIT) pairs, and at least one body form.  Returns the bindings as
;; (NAME INIT) pairs, in order.  Shape errors come before any init is elaborated.

(defun $elab-let-name (x)
  (cond ((not (and x (symbolp x))) (error "elaborate: let/let* binding name must be a symbol"))
        ((eq x t) (error "elaborate: let/let* cannot rebind the constant T"))
        (($elab-keyword-p x) (error "elaborate: let/let* cannot bind a keyword"))
        (t ($elab-binder x))))

(defun $elab-let-bindings (binds)
  (let ((out nil))
    (dolist (b binds)
      (if (= ($elab-proper-length b) 2)
          (setq out (cons (list ($elab-let-name (car b)) (cadr b)) out))
          (error "elaborate: let/let* binding must be (NAME INIT)")))
    (reverse out)))

(defun $elab-let-parts (form)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: let/let* operands must be a proper list"))
          ((< n 3) (error "elaborate: let/let* requires a binding list and at least one body form"))
          ((< ($elab-proper-length (cadr form)) 0)
           (error "elaborate: let/let* binding list must be a proper list"))
          (t ($elab-let-bindings (cadr form))))))

;; LET: one Core let.  Inits see SCOPE; the body sees the names pushed.
(defun $elab-let (form scope)
  (let* ((binds ($elab-let-parts form))
         (core-binds nil)
         (names nil))
    (dolist (b binds)
      (setq core-binds (cons (list (car b) ($elab (cadr b) scope)) core-binds))
      (setq names (cons (car b) names)))
    (list 'let (reverse core-binds)
          ($elab-body (cddr form) (cons (reverse names) scope)))))

;; LET* over BINDS (non-empty): one single-binding let per binding.  The init
;; of each binding is elaborated in the scope of the bindings above it.
(defun $elab-let-star-chain (binds body scope)
  (let* ((b (car binds))
         (init ($elab (cadr b) scope))
         (inner (cons (list (car b)) scope))
         (below (if (cdr binds)
                    ($elab-let-star-chain (cdr binds) body inner)
                    ($elab-body body inner))))
    (list 'let (list (list (car b) init)) below)))

(defun $elab-let-star (form scope)
  (let ((binds ($elab-let-parts form)))
    (if (null binds)
        (list 'let nil ($elab-body (cddr form) (cons nil scope)))
        ($elab-let-star-chain binds (cddr form) scope))))

;; ---- catch/throw/unwind-protect, block/return-from, prog/go/return (E7, #900) ----
;; catch, throw and unwind-protect are Core terms.  block, return-from, prog,
;; go and return are DERIVED from them (D2: no Core labels).
;;
;; Exit tags.  A derived exit is a `throw` whose tag is a quoted list
;; (MARK KIND [NAME]), where MARK is the ONE fixed, interned symbol
;; $ELAB-EXIT-MARK.  Core `catch` compares tags with EQUAL, and the printed
;; Core text is read BY NAME (D4), so the separation from user tags cannot rest
;; on symbol identity: it rests on that name being RESERVED.  `elaborate`
;; rejects any user datum or symbol containing a symbol of that print name
;; ($ELAB-RESERVED-CHECK), so no elaborated program can build or throw a
;; derived tag.  The name is the same in every world, so elaboration is
;; reproducible.  (Reserving a name is a convention the elaborator enforces;
;; a hand-written Core term could still use it.)  Block tags are per NAME, not
;; per block instance: `return-from` reaches its block through function calls
;; (dynamic extent, innermost block of that name), so it cannot see an instance
;; tag.  All progs share one RETURN tag and one GO tag; the innermost
;; dynamically enclosing prog catches, as in the reference.
(def $elab-tag-mark '$elab-exit-mark)

;; True iff X, a datum, contains a symbol whose print name is the mark's
;; (compared by name, so an uninterned look-alike is caught too).
(defun $elab-mark-in-p (x)
  (cond ((consp x) (or ($elab-mark-in-p (car x)) ($elab-mark-in-p (cdr x))))
        ((and x (symbolp x)) (equal (princ-to-string x) (princ-to-string $elab-tag-mark)))
        (t nil)))

(defun $elab-reserved-check (x)
  (when ($elab-mark-in-p x)
    (error "elaborate: the symbol $ELAB-EXIT-MARK is reserved for derived exit tags"))
  x)

(defun $elab-tag (kind name)
  (list 'quote (if name (list $elab-tag-mark kind name) (list $elab-tag-mark kind))))

(defun $elab-exit-name (x what)
  (unless (and x (symbolp x) ($elab-sym-p x))
    (error (string-concat "elaborate: " what " must be a symbol")))
  ($elab-reserved-check x))

;; (catch tag body...) => (catch TAG BODY); the tag is evaluated first.
(defun $elab-catch (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: catch operands must be a proper list"))
          ((< n 2) (error "elaborate: catch requires a tag"))
          (t (list 'catch ($elab (cadr form) scope) ($elab-body (cddr form) scope))))))

(defun $elab-throw (form scope)
  (if (= ($elab-proper-length form) 3)
      (list 'throw ($elab (cadr form) scope) ($elab (car (cddr form)) scope))
      (error "elaborate: throw takes exactly two operands: (throw tag value)")))

;; (unwind-protect body cleanup...).  Core takes ONE cleanup term, and the
;; reference runs EVERY cleanup form even if an earlier one fails.  So the
;; cleanups nest, the first innermost: each is its own Core unwind-protect,
;; whose discarded outcome is what lets the next one run.
(defun $elab-unwind-protect (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: unwind-protect operands must be a proper list"))
          ((< n 2) (error "elaborate: unwind-protect requires a body form"))
          (t (let ((out ($elab (cadr form) scope)))
               (dolist (c (cddr form))
                 (setq out (list 'unwind-protect out ($elab c scope))))
               out)))))

;; (block name body...) => (catch (quote TAG_name) BODY).  The body is
;; elaborated in the same scope (catch pushes no frame).
(defun $elab-block (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: block operands must be a proper list"))
          ((< n 2) (error "elaborate: block requires a name"))
          (t (let ((name ($elab-exit-name (cadr form) "block name")))
               (list 'catch ($elab-tag 'block name) ($elab-body (cddr form) scope)))))))

;; (return-from name [value]) => (throw (quote TAG_name) VALUE).  Value
;; defaults to NIL; like the reference, operands after the value are ignored
;; (and not elaborated, as they are never evaluated there).
(defun $elab-return-from (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: return-from operands must be a proper list"))
          ((< n 2) (error "elaborate: return-from requires a block name"))
          (t (let ((name ($elab-exit-name (cadr form) "return-from name")))
               (list 'throw ($elab-tag 'block name)
                     (if (>= n 3) ($elab (car (cddr form)) scope) (list 'quote nil))))))))

(defun $elab-return (form scope)
  (if (= ($elab-proper-length form) 2)
      (list 'throw ($elab-tag 'return nil) ($elab (cadr form) scope))
      (error "elaborate: return takes exactly one operand")))

(defun $elab-go (form)
  (if (and (= ($elab-proper-length form) 2) (cadr form) (symbolp (cadr form))
           ($elab-sym-p (cadr form)))
      (list 'throw ($elab-tag 'go nil) (list 'quote ($elab-reserved-check (cadr form))))
      (error "elaborate: go takes exactly one symbol operand")))

;; A prog item that is a non-NIL symbol is a label (T and keywords included, as
;; in the reference); anything else, NIL included, is a form.
(defun $elab-label-p (x) (and x (symbolp x)))

;; Split ITEMS into segments: the list of (LABEL . FORMS), the first segment
;; having LABEL NIL (the entry code before any label).
(defun $elab-prog-segments (items)
  (let ((segs nil) (label nil) (forms nil))
    (dolist (it items)
      (if ($elab-label-p it)
          (progn ($elab-reserved-check it)
                 (setq segs (cons (cons label (reverse forms)) segs))
                 (setq label it forms nil))
          (setq forms (cons it forms))))
    (reverse (cons (cons label (reverse forms)) segs))))

;; The DISPATCH chain over the label NAMES (symbol per distinct label; the
;; reference matches labels by name and the LAST duplicate wins).  R is the
;; `(lex 0 0)` of the let around it; segment/driver references are at depth 2
;; (let frame, driver lambda frame, then the letrec frame).
(defun $elab-prog-dispatch (segs drive-idx)
  (let ((out (list 'prim 'error (list 'quote "GO: label not found in PROG")))
        (i 0)
        (seen nil)
        (clauses nil))
    ;; last occurrence of each label wins: collect from the end
    (dolist (s (reverse segs))
      (let ((idx (- (length segs) 1 i)))
        (when (and (car s) (not (member (car s) seen)))
          (setq seen (cons (car s) seen))
          (setq clauses (cons (cons (car s) idx) clauses))))
      (setq i (+ i 1)))
    (dolist (c clauses)
      (setq out (list 'if (list 'prim 'eq '(lex 0 0) (list 'quote (car c)))
                      (list 'app (list 'lex 2 drive-idx) (list 'lex 2 (cdr c)))
                      out)))
    out))

;; (prog (var...) item...)  =>
;;   (let ((var nil)...)
;;     (catch RETURN-TAG
;;       (letrec ((s0 (lambda () FORMS0... (app s1)))
;;                (s1 (lambda () FORMS1... (app s2)))     ; one per label
;;                ...
;;                (drive (lambda (k)
;;                  (let ((r (catch GO-TAG (seq (app k) (quote nil)))))
;;                    (if (prim null r) (quote nil)       ; fell off the end
;;                        <if (prim eq r 'L) (app drive sL) ... else error>)))))
;;         (app drive s0))))
;; Labels are local functions; falling through to the next label is a tail
;; call, and `go L` throws the quoted label to the innermost enclosing prog's
;; driver, which re-enters at L in tail position.  A thrown label that the
;; innermost prog lacks is an error there, never passed outward, as in the
;; reference.  The error text lacks the label name: Core has no string
;; concatenation (D3), so "GO: label not found in PROG: L" cannot be built.
;; Duplicate labels: the last wins; the reference's stderr warning is an
;; effect with no Core counterpart.
(defun $elab-prog-var (v)
  (cond ((not (and v (symbolp v))) (error "elaborate: prog variable list must contain only symbols"))
        ((eq v t) (error "elaborate: prog cannot rebind the constant T"))
        (($elab-keyword-p v) (error "elaborate: prog cannot bind a keyword"))
        (t ($elab-binder v))))

(defun $elab-prog (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: prog operands must be a proper list"))
          ((< n 2) (error "elaborate: prog requires a variable list"))
          ((< ($elab-proper-length (cadr form)) 0)
           (error "elaborate: prog variable list must be a proper list"))
          (t
           (let* ((vars (mapcar #'$elab-prog-var (cadr form)))
                  (segs ($elab-prog-segments (cddr form)))
                  (nseg (length segs))
                  (names (let ((acc nil) (j 0))
                           (while (<= j nseg) (setq acc (cons ($elab-fresh) acc)) (setq j (+ j 1)))
                           (reverse acc)))   ; s0..s(n-1), drive
                  (drive-idx nseg)
                  (inner (cons nil (cons names (cons vars scope))))
                  (bindings nil)
                  (j 0))
             (dolist (s segs)
               (let ((forms ($elab-each (cdr s) inner))
                     (next (if (< (+ j 1) nseg)
                               (list 'app (list 'lex 1 (+ j 1)))
                               (list 'quote nil))))
                 (setq bindings
                       (cons (list (nth j names)
                                   (list 'lambda nil
                                         (if forms (cons 'seq (append forms (list next))) next)))
                             bindings)))
               (setq j (+ j 1)))
             (setq bindings
                   (cons (list (nth drive-idx names)
                               (list 'lambda '(k)
                                     (list 'let
                                           (list (list 'r (list 'catch ($elab-tag 'go nil)
                                                                (list 'seq '(app (lex 0 0))
                                                                      '(quote nil)))))
                                           (list 'if '(prim null (lex 0 0)) '(quote nil)
                                                 ($elab-prog-dispatch segs drive-idx)))))
                         bindings))
             (list 'let (mapcar (lambda (v) (list v '(quote nil))) vars)
                   (list 'catch ($elab-tag 'return nil)
                         (list 'letrec (reverse bindings)
                               (list 'app (list 'lex 0 drive-idx) (list 'lex 0 0))))))))))

(defun $elab (form scope)
  (cond ((null form) (list 'quote nil))
        ((eq form t) (list 'quote t))
        ((symbolp form) (if ($elab-keyword-p form)
                            ($elab-quoted form)
                            ($elab-var form scope)))
        ((stringp form) ($elab-quoted form))
        ((numberp form)
         (if (floatp form)
             (error "elaborate: float is not a Core datum")
             ($elab-quoted form)))
        ((not (consp form)) (error "elaborate: atom is not a Core datum"))
        (t
         (let ((h (car form)) (n ($elab-proper-length form)))
           (cond ((eq h 'quote)
                  (if (and (= n 2) (core-datum-p (cadr form)))
                      ($elab-quoted ($elab-reserved-check (cadr form)))
                      (error "elaborate: quote takes exactly one datum operand")))
                 ((eq h 'if)
                  (if (= n 4)
                      (list 'if ($elab (cadr form) scope)
                            ($elab (car (cddr form)) scope)
                            ($elab (cadr (cddr form)) scope))
                      (error "elaborate: if takes exactly three operands")))
                 ((eq h 'progn)
                  (if (< n 0)
                      (error "elaborate: progn operands must be a proper list")
                      ($elab-body (cdr form) scope)))
                 ((eq h 'setq)
                  (if (>= n 0)
                      ($elab-setq (cdr form) scope)
                      (error "elaborate: setq operands must be a proper list")))
                 ((eq h 'lambda) ($elab-lambda form scope))
                 ((eq h 'let) ($elab-let form scope))
                 ((eq h 'let*) ($elab-let-star form scope))
                 ((eq h 'catch) ($elab-catch form scope))
                 ((eq h 'throw) ($elab-throw form scope))
                 ((eq h 'unwind-protect) ($elab-unwind-protect form scope))
                 ((eq h 'block) ($elab-block form scope))
                 ((eq h 'return-from) ($elab-return-from form scope))
                 ((eq h 'prog) ($elab-prog form scope))
                 ((eq h 'return) ($elab-return form scope))
                 ((eq h 'go) ($elab-go form))
                 (t (error "elaborate: unsupported form")))))))

(defun elaborate (form)
  "Elaborate surface FORM to Core (E3: atoms, quote, if, progn, setq, lambda, let, let*)."
  ($elab form nil))

(provide 'elaborate)
