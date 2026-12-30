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
;;; ELABORATE (E1, #894 and later tasks of #889; #811)
;;; handles atoms, QUOTE, QUASIQUOTE, IF, PROGN, SETQ, LAMBDA, FUNCTION, LET, LET*,
;;; COND, AND, OR, WHILE, FOR, the exit and binding forms, the definition forms
;;; (DEFMACRO, DEFEXPR, FEXPR included), WITH-CAPABILITIES and macro calls
;;; (expanded, then elaborated).  MACRO, WITH-FUEL and the typed-registry
;;; forms signal `elaborate: unsupported form`.  ELABORATE is
;;; `($elab form nil)'; $ELAB threads a SCOPE (a list of frames, innermost first,
;;; each the names one lambda or let binds) through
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
;;;   * Binding a dynamic symbol (lambda parameter, let/let* name) is `dynbind`
;;;     (E8, #901), never a lexical binding.  Dynamic status is that of
;;;     elaboration time, fixed once per binder list before any init is
;;;     elaborated.  The reference also fixes it at elaboration (#1010), so a
;;;     closure built before a later `defdynamic` stays lexical in both.
;;;       - `let`, every binder dynamic: `(dynbind (((dyn S) INIT)...) BODY)`,
;;;         inits elaborated in SCOPE, no frame pushed.  Core's dynbind evaluates
;;;         every init, in order, before installing any binding (Eval.lean), which
;;;         is the parallel `let` semantics, and restores on every exit.
;;;       - `let`, mixed lexical and dynamic: ONE Core let whose frame has a slot
;;;         per binder, in order, the dynamic ones under a fresh uninterned name
;;;         (so the dynamic symbol is never visible lexically), holding the init;
;;;         its body is `(dynbind (((dyn S) (lex 0 I))...) BODY)`.  All inits run
;;;         first, in order, before any binding is installed.
;;;       - `let*`: one binding at a time; a lexical one is a single-binding let,
;;;         a dynamic one is a single-binder dynbind (no frame).  Each init sees
;;;         the bindings above it.
;;;       - `lambda` parameter (fixed or rest): the parameter slot is a fresh
;;;         lexical name and the body is wrapped in `(dynbind (((dyn S) (lex 0 I))
;;;         ...) BODY)`, as the reference binds the parameter dynamically for the
;;;         call (closures called inside see it; restored on exit).
;;;     Binder positions other than lambda/let/let* (prog variables, label names,
;;;     vau/fexpr operand and environment names) that are dynamic are still
;;;     refused: `unsupported form`.
;;;     A binder whose status CHANGES while its own binding form is elaborated
;;;     (`(let ((*z* (progn (defdynamic *z* 1) 7))) ..)`, or an earlier let* init
;;;     marking a later binder) is refused too: the reference decides at bind
;;;     time, which a status fixed beforehand cannot follow.
;;;   * `$ELAB-FRESH` makes the fresh variables E4 (#897) needs: uninterned
;;;     (`gensym`), so by-identity resolution means no user symbol can capture them.
;;;   * `(quote d)` is kept as `(quote d)`; d must be a Core datum.
;;;   * `(if a b c)` needs exactly three operands in every position.
;;;   * `(progn)` is `(quote nil)`, `(progn e)` is E (a one-term SEQ is E),
;;;     `(progn e1 e2 ...)` is `(seq E1 E2 ...)`.
;;;   * `(setq)` is `(quote nil)`; `(setq v e ...)` is `(set! V E)` per pair,
;;;     joined by SEQ when there are several (value: the last assignment's).
;;;     The target is resolved like a variable (`(lex ..)`, `(dyn V)` or `(global V)`).
;;;     SETQ OF AN UNBOUND NAME (E6, #899): the reference creates the binding in
;;;     the frame where the SETQ runs (KERNEL.md Part VI, SETQ rule 3).  At the
;;;     root frame that is the global cell, which is exactly `(set! (global X) ..)`
;;;     (`(setq x 5)` at top level leaves X bound to 5), so the root case matches.
;;;     In a non-root frame the reference binds X in that frame, where it dies
;;;     with the frame (`(let ((x 1)) (setq y 2) y)` is 2 and Y is unbound
;;;     afterwards), whereas Core writes the global cell.  Whether X is bound
;;;     is a run-time fact (it may be defined later in the program), so the
;;;     elaborator cannot tell the cases apart and does NOT reject them.  The
;;;     Core subset is defined by D5 (#889): a program whose elaborated term
;;;     references a global cell outside D3 is already excluded, and a nested SETQ
;;;     of an unbound global is such a reference.  Only the after-state differs
;;;     (the value of the form is the same); unmodelled by design.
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
;;;   * COND, AND, OR (E4, #897) are derived to IF and LET; there is no Core
;;;     COND, AND or OR term.  (and) is T, (and E) is E, (and E1 E2 ...) is
;;;     (if E1 (and E2 ...) NIL); the value of a falsy operand is NIL, the only
;;;     false value.  (or) is NIL, (or E) is E, (or E1 E2 ...) is (let ((T E1))
;;;     (if T T (or E2 ...))), where T is a fresh uninterned name, so the first
;;;     operand is tested and returned from one evaluation.  (cond) is NIL; a
;;;     clause (TEST BODY...) is (if TEST BODY REST), its body a sequence; a
;;;     clause (TEST) is (let ((T TEST)) (if T T REST)), REST elaborated with T's
;;;     frame pushed.  Each test is elaborated once, so evaluated at most once.
;;;     Two deliberate departures from the reference, both on the operand list:
;;;       - Tail position.  The derivation puts the last operand of AND and OR,
;;;         and the last form of a cond body, in the tail position of IF.
;;;         KERNEL.md states that no AND/OR position is tail and that a cond
;;;         body's last form is.  The values agree; only stack depth can differ.
;;;         Core's tail-position rules are C1's (docs/core.md) and D13's split,
;;;         so this stays open for the maintainer rather than settled here.
;;;       - Eager shape errors.  A cond operand list that is not proper, or a
;;;         malformed clause anywhere in the list, is an error here.  The
;;;         reference reaches a clause only when the earlier tests fall through,
;;;         and it accepts an improper tail after a clause it never needs:
;;;         `(cond (1) . 2)` is 1 there.  AND and OR check their operand lists
;;;         eagerly, as the reference does.
;;;   * (E6, #899) `(label f (lambda ..))` is `(letrec ((f LAMBDA)) (lex 0 0))`:
;;;     the lambda and its body see F as one frame out.  The second operand must
;;;     syntactically be a `(lambda ..)` form, as in the reference.
;;;     The elaborator must be unwound cleanly: ELABORATE saves, clears and restores
;;;     $ELAB-PENDING around the call (unwind-protect), so a failed or re-entrant
;;;     call neither leaks nor loses the marks of an outer call.
;;;   * `def`, `define`: Core has no definition term, and the reference binds in
;;;     the CURRENT frame.  At the root (SCOPE is NIL) that is the global cell, so
;;;     `(def x v)` is `(seq (set! (global X) V) (quote X))` (the target is
;;;     `(dyn X)` when X is dynamic) and `(define ((a v)...))` is the same per
;;;     pair, in order, ending in `(quote (A ...))` (`(quote nil)` for none).  The
;;;     operand of `define` may be written `(quote PAIRS)`.  The docstring of
;;;     `def` and the EXPR property `define` writes are side effects with no Core
;;;     counterpart and are dropped (the docstring must still be a string).  In a
;;;     non-root frame `set!` would walk outward and `letrec` would introduce a
;;;     frame, so neither is "bind in the current frame": a non-root `def`/`define`
;;;     is OUTSIDE the Core subset and signals `elaborate: unsupported form`.
;;;     Root means SCOPE is NIL: the form is assumed to run in the root frame.
;;;   * (E10, #903) `(with-capabilities CAPS body...)` is `(fence (S...) BODY)`.
;;;     The reference EVALUATES CAPS, but `fence` holds a literal list, so CAPS
;;;     must be `(quote (S...))` or NIL (empty); a computed list (`(list 'shell)`)
;;;     signals `elaborate: unsupported form` (outside the Core subset).  Every
;;;     element must be a symbol (the reference's error, raised eagerly).  Nested
;;;     forms give nested fences; inner ones attenuate at run time.  `with-fuel`
;;;     signals `elaborate: unsupported form`: fence carries capabilities only (D11).
;;;   * (E10, #903, maintainer decision) A surface call never becomes `(prim ..)`,
;;;     even to a D3 name (`car`, `+`, ...): the program may redefine the name
;;;     (`(def car ..)`, `setq`) between elaboration and the call, which a static
;;;     `prim` could not see, while the call classes of E12 (#905: app, opapp,
;;;     dispatch) read the operator's cell when the call runs, and Lean's root
;;;     binds every D3 name to its primitive.  `prim` is reserved for terms the
;;;     elaborator generates itself (the PROG/GO machinery, for example).
;;;   * `(defdynamic S init [doc])` (also `defvar`) is `(seq (set! (dyn S) INIT)
;;;     (quote S))`, at any depth: it writes the global cell and never a frame
;;;     slot.  It marks S dynamic BEFORE INIT is elaborated, as the reference does
;;;     (`(defdynamic *q* *q*)` reads `(dyn *Q*)`, unbound at run time).  Core has
;;;     no marker, and the probe sees only what has RUN, so the elaborator keeps
;;;     the symbols marked by `defdynamic` forms of the current `elaborate` call
;;;     in $ELAB-PENDING; $ELAB-DYNAMIC-P consults it.  Later references in the
;;;     same call resolve to `(dyn S)` (and binding S is refused, as for any
;;;     dynamic symbol); EARLIER references were already resolved `(global S)`
;;;     (the reference decides per reference at run time; cross-cutting 1).  The
;;;     mark is made when the `defdynamic` is elaborated, whether or not it runs.
;;;     A `defdynamic` of a name bound lexically in the current SCOPE is outside the
;;;     Core subset (the reference gives 2 for `(let ((*q* 1)) (defdynamic *q* 2)
;;;     *q*)`, a lexical slot would give 1) and signals `elaborate: unsupported
;;;     form`.  The stderr warning for a name that is not `*earmuffed*` is not
;;;     reproduced.
;;;     A fresh frame from COND, AND or OR (E4: the temporary of a body-less COND
;;;     clause or an OR operand is bound by a LET) makes SCOPE non-NIL for what it
;;;     encloses, so a `def`/`define` as a later OR operand or as a clause after a
;;;     body-less COND clause is non-root and is REJECTED, while one that follows
;;;     the whole form (`(progn (or a b) (def x 1))`) or sits in an AND operand is
;;;     at the root and fine.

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
  (and (eq (integer-type x) 's64) (>= x 0)))

;; The datum type of D4: integers, symbols, strings, NIL and conses of datums.
(defun core-datum-p (x)
  "True iff X is a Core datum: an integer, symbol, string, NIL, or a cons of datums."
  (cond ((consp x) (and (core-datum-p (car x)) (core-datum-p (cdr x))))
        ((null x) t)
        ((symbolp x) (> (length (princ-to-string x)) 0))
        ((stringp x) t)
        (t (eq (integer-type x) 's64))))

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
                            (or (not (eq (car pe) (cadr pe)))
                                (eq (cadr pe) '#ignore))))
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

;; The global dynamic registry has no Lisp-level predicate, so it is
;; probed by behaviour: a closure made in a child of the load-time global
;; environment reads SYM; if SYM is dynamic, a LET of SYM around the call is a
;; shallow binding of the one global cell and the closure sees it; if it is not,
;; the closure reads the global cell (or fails, unbound) and never the marker.
;; Evaluating in a fresh child of the global environment keeps the probe's own
;; locals out of the symbol's way; the probe has no side effect.
(def $elab-genv (the-environment))

;; Symbols marked dynamic by `defdynamic` forms elaborated in the current
;; `elaborate` call (E6, #899); those forms have not run, so the probe cannot
;; see them.  Reset by ELABORATE.
(def $elab-pending nil)

;; Hazards noted during the current `elaborate` call (X1, #920): facts about the
;; SURFACE program that its Core term does not show but that make the host and
;; Core disagree, so the Core-subset selector excludes the case.  Each is a
;; symbol; ELABORATE leaves the final list in $ELAB-LAST-HAZARDS.  Noting one
;; changes no elaborated term.
(def $elab-hazards nil)
(def $elab-last-hazards nil)

(defun $elab-note (h)
  (unless (member h $elab-hazards)
    (setq $elab-hazards (cons h $elab-hazards))))

;; True iff the tree X contains a symbol of SYMS (by identity), anywhere,
;; datums and quote bodies included.
(defun $elab-mentions-p (x syms)
  (cond ((consp x) (or ($elab-mentions-p (car x) syms) ($elab-mentions-p (cdr x) syms)))
        ((and x (symbolp x)) (if (member x syms) t nil))
        (t nil)))

(defun $elab-dynamic-p ($sym)
  "True iff SYM is currently marked dynamic (defdynamic/defvar) in the registry,
or by a defdynamic form already elaborated in this call."
  (or (member $sym $elab-pending) ($elab-probe-dynamic-p $sym)))

(defun $elab-probe-dynamic-p ($sym)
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
;; of ELABORATION time (#819: the Common Lisp rule), as in the reference since
;; #1010: a closure built before a later `defdynamic` stays lexical.  A dynamic symbol
;; is never lexically bound: lambda/let/let* bind it with dynbind (E8, #901);
;; $ELAB-BINDER (prog, label) refuses to.
(defun $elab-var (sym scope)
  (unless ($elab-sym-p sym)
    (error "elaborate: symbol with an empty name is not a Core symbol"))
  ($elab-reserved-check sym)
  (let ((lex ($elab-lex sym scope)))
    (cond (lex lex)
          (($elab-dynamic-p sym) (list 'dyn sym))
          (t (list 'global sym)))))

;; Every name a lambda or let binds passes through $ELAB-BINDER-NAME, which only
;; validates it; the caller decides lexical vs dynbind (E8, #901).
(defun $elab-binder-name (name)
  (unless ($elab-sym-p name)
    (error "elaborate: symbol with an empty name is not a Core symbol"))
  ($elab-reserved-check name)
  name)

;; prog variables, label names, vau/fexpr names: a dynamic one is refused rather than
;; silently made lexical (a lexical frame would shadow the `(dyn SYM)`
;; references the body must have).
(defun $elab-binder (name)
  ($elab-binder-name name)
  (when ($elab-dynamic-p name)
    (error "elaborate: unsupported form (binding a dynamic variable in this binder position)"))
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
        (t ($elab-binder-name x))))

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
                    (names (if rest (append fixed (list rest)) fixed))
                    (dyns (mapcar (lambda (n) (if ($elab-dynamic-p n) t nil)) names))
                    (frame ($elab-frame-names names dyns))
                    (nfixed (length fixed))
                    (fframe (let ((acc nil) (i 0) (f frame))
                              (while (< i nfixed)
                                (setq acc (cons (car f) acc) f (cdr f) i (+ i 1)))
                              (reverse acc)))
                    (rframe (if rest (nth nfixed frame) nil))
                    (body ($elab-body (cddr form) (cons frame scope)))
                    (dynbinds ($elab-dynbinds names dyns 0)))
               (list 'lambda ($elab-core-params fframe rframe)
                     (if dynbinds (list 'dynbind dynbinds body) body)))))))

;; The frame names for NAMES: a dynamic one is replaced by a fresh uninterned
;; symbol, so the dynamic symbol is never visible as a lexical variable (E8, #901).
(defun $elab-frame-names (names dyns)
  (let ((acc nil))
    (while names
      (setq acc (cons (if (car dyns) ($elab-fresh) (car names)) acc))
      (setq names (cdr names) dyns (cdr dyns)))
    (reverse acc)))

;; ((dyn S) (lex 0 I)) for each dynamic NAME at frame position I.
(defun $elab-dynbinds (names dyns i)
  (cond ((null names) nil)
        ((car dyns)
         (cons (list (list 'dyn (car names)) (list 'lex 0 i))
               ($elab-dynbinds (cdr names) (cdr dyns) (+ i 1))))
        (t ($elab-dynbinds (cdr names) (cdr dyns) (+ i 1)))))

;; ---- LET and LET* (E3, #896) ----
;; The shape shared by both: a proper operand list, a proper binding list of
;; (NAME INIT) pairs, and at least one body form.  Returns the bindings as
;; (NAME INIT) pairs, in order.  Shape errors come before any init is elaborated.

(defun $elab-let-name (x)
  (cond ((not (and x (symbolp x))) (error "elaborate: let/let* binding name must be a symbol"))
        ((eq x t) (error "elaborate: let/let* cannot rebind the constant T"))
        (($elab-keyword-p x) (error "elaborate: let/let* cannot bind a keyword"))
        (t ($elab-binder-name x))))

(defun $elab-let-bindings (binds)
  (let ((out nil))
    (dolist (b binds)
      (if (= ($elab-proper-length b) 2)
          (setq out (cons (list ($elab-let-name (car b)) (cadr b)) out))
          (error "elaborate: let/let* binding must be (NAME INIT)")))
    ;; dynamic status is fixed here, before any init is elaborated (a defdynamic
    ;; inside an init does not change how this binder list binds)
    (mapcar (lambda (b) (list (car b) (cadr b) (if ($elab-dynamic-p (car b)) t nil)))
            (reverse out))))

(defun $elab-let-parts (form)
  (let ((n ($elab-proper-length form)))
    (cond ((< n 0) (error "elaborate: let/let* operands must be a proper list"))
          ((< n 3) (error "elaborate: let/let* requires a binding list and at least one body form"))
          ((< ($elab-proper-length (cadr form)) 0)
           (error "elaborate: let/let* binding list must be a proper list"))
          (t ($elab-let-bindings (cadr form))))))

;; Re-check the dynamic status of every binder of BINDS (NAME INIT DYNP) after the
;; inits were elaborated: an init that marks a binder dynamic (defdynamic) would
;; make the status fixed beforehand wrong (the reference decides at bind time).
(defun $elab-recheck-binders (binds)
  (dolist (b binds)
    (unless (eq (caddr b) (if ($elab-dynamic-p (car b)) t nil))
      (error "elaborate: unsupported form (a binder became dynamic while its binding form was elaborated)"))))

;; The Core let of BINDS (NAME INIT DYNP), whose inits are the Core terms INITS,
;; around the surface forms BODY.
(defun $elab-let-term (binds inits body scope)
  (let ((dyns (mapcar #'caddr binds)) (names (mapcar #'car binds)))
    (cond ((null (member t dyns))
           (list 'let (mapcar #'list names inits)
                 ($elab-body body (cons names scope))))
          ((null (member nil dyns))
           (list 'dynbind (mapcar (lambda (n i) (list (list 'dyn n) i)) names inits)
                 ($elab-body body scope)))
          (t (let ((frame ($elab-frame-names names dyns)))
               (list 'let (mapcar #'list frame inits)
                     (list 'dynbind ($elab-dynbinds names dyns 0)
                           ($elab-body body (cons frame scope)))))))))

;; LET: one Core let.  Inits see SCOPE; the body sees the names pushed.
(defun $elab-let (form scope)
  (let* ((binds ($elab-let-parts form))
         (inits (mapcar (lambda (b) ($elab (cadr b) scope)) binds)))
    ($elab-recheck-binders binds)
    ($elab-let-term binds inits (cddr form) scope)))

;; LET* over BINDS (non-empty): one single-binding let per binding.  The init
;; of each binding is elaborated in the scope of the bindings above it.  DONE is
;; the names bound above this binding (X1, #920: the host runs a let* in ONE
;; shared frame, Core nests lets, so a closure or environment made in an init
;; that a LATER binding rebinds a name of DONE sees the rebinding in the host
;; and the older value in Core; that program is noted as a hazard).
(defun $elab-let-star-chain (binds body scope done)
  (let* ((b (car binds))
         (init ($elab (cadr b) scope))
         (dynp (caddr b))
         (inner (if dynp scope (cons (list (car b)) scope)))
         (below (if (cdr binds)
                    ($elab-let-star-chain (cdr binds) body inner (cons (car b) done))
                    ($elab-body body inner))))
    (when (and ($elab-mentions-p init '(lambda vau $vau the-environment))
               (let ((rebound (if (member (car b) done) t nil)) (outer nil))
                 (dolist (fr scope) (setq outer (append fr outer)))
                 (dolist (later (cdr binds))
                   ;; a later binding of a name that init J can see: bound above,
                   ;; its own name, bound outside the let*, or read free (a global)
                   (when (or (member (car later) done) (eq (car later) (car b))
                             (member (car later) outer)
                             ($elab-mentions-p init (list (car later))))
                     (setq rebound t)))
                 rebound))
      ($elab-note 'let*-repeated-name-captured))
    (if dynp
        (list 'dynbind (list (list (list 'dyn (car b)) init)) below)
        (list 'let (list (list (car b) init)) below))))

(defun $elab-let-star (form scope)
  (let ((binds ($elab-let-parts form)))
    (if (null binds)
        (list 'let nil ($elab-body (cddr form) (cons nil scope)))
        (let ((out ($elab-let-star-chain binds (cddr form) scope nil)))
          ($elab-recheck-binders binds)
          ;; the nested lets are frames the host does not push (X1, #920)
          (when (cdr binds) ($elab-note 'multi-let*))
          (when (and (cdr binds)
                     ($elab-mentions-p out '(the-environment eval vau $vau)))
            ($elab-note 'env-under-let*))
          out))))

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
;; ---- LABEL, DEF, DEFINE, DEFDYNAMIC (E6, #899) ----

;; A definable name: a non-NIL symbol, not T, not a keyword.  WHO names the form.
(defun $elab-def-name (x who)
  (cond ((not (and x (symbolp x)))
         (error (string-concat "elaborate: " who " requires a symbol name")))
        ((eq x t) (error (string-concat "elaborate: " who " cannot rebind the constant T")))
        (($elab-keyword-p x)
         (error (string-concat "elaborate: " who " cannot bind a keyword")))
        (($elab-sym-p x) x)
        (t (error "elaborate: symbol with an empty name is not a Core symbol"))))

;; def/define bind in the current frame, which Core cannot say off the root.
(defun $elab-root-only (who scope)
  (when scope
    (error (string-concat "elaborate: unsupported form (" who
                        " binds in the current frame; only the root frame is Core, #899)"))))

(defun $elab-label (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((/= n 3) (error "elaborate: label takes a name and a lambda expression"))
          ((not (and (consp (caddr form)) (eq (car (caddr form)) 'lambda)))
           (error "elaborate: label expression must be a lambda expression"))
          (t (let* ((name ($elab-def-name (cadr form) "label"))
                    (inner (cons (list ($elab-binder name)) scope)))
               (list 'letrec (list (list name ($elab-lambda (caddr form) inner)))
                     ($elab-var name inner)))))))

;; (def name value [doc])
(defun $elab-def (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((or (< n 3) (> n 4)) (error "elaborate: def takes two or three operands"))
          (t (let ((name ($elab-def-name (cadr form) "def")))
               (when (and (= n 4) (not (stringp (cadddr form))))
                 (error "elaborate: def docstring must be a string"))
               ($elab-root-only "def" scope)
               (list 'seq
                     (list 'set! ($elab-var name nil) ($elab (caddr form) nil))
                     (list 'quote name)))))))

;; (define PAIRS) or (define (quote PAIRS)); PAIRS is ((name value)*).
(defun $elab-define (form scope)
  (let* ((n ($elab-proper-length form))
         (arg (if (= n 2) (cadr form) nil))
         (pairs (if (and (consp arg) (eq (car arg) 'quote) (= ($elab-proper-length arg) 2))
                    (cadr arg)
                    arg))
         (names nil)
         (sets nil))
    (unless (= n 2) (error "elaborate: define takes one list of definitions"))
    (when (< ($elab-proper-length pairs) 0)
      (error "elaborate: define takes a proper list of (name value) pairs"))
    (dolist (p pairs)
      (unless (= ($elab-proper-length p) 2)
        (error "elaborate: each definition must be a (name value) pair"))
      ($elab-def-name (car p) "define"))
    (when pairs ($elab-root-only "define" scope))
    (dolist (p pairs)
      (setq sets (cons (list 'set! ($elab-var (car p) nil) ($elab (cadr p) nil)) sets))
      (setq names (cons (car p) names)))
    (if (null pairs)
        (list 'quote nil)
        (cons 'seq (append (reverse sets) (list (list 'quote (reverse names))))))))

;; (defdynamic name init [doc]) / (defvar ...)
(defun $elab-defdynamic (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((or (< n 3) (> n 4)) (error "elaborate: defdynamic takes two or three operands"))
          (t (let ((name ($elab-def-name (cadr form) "defdynamic")))
               (when (and (= n 4) (not (stringp (cadddr form))))
                 (error "elaborate: defdynamic docstring must be a string"))
               (when ($elab-lex name scope)
                 (error "elaborate: unsupported form (defdynamic of a name bound lexically in scope, #901)"))
               (unless (member name $elab-pending)
                 (setq $elab-pending (cons name $elab-pending)))
               (list 'seq
                     (list 'set! (list 'dyn name) ($elab (caddr form) scope))
                     (list 'quote name)))))))

;; ---- COND, AND, OR (E4, #897) ----
;; Derived to IF and LET, with no Core term of their own.  A value that must be
;; both tested and returned (the test of a body-less COND clause, an OR operand)
;; is bound once by a LET over a fresh variable ($ELAB-FRESH), so no user name
;; can capture it and each test is elaborated, and so evaluated, exactly once.

;; AND over OPERANDS (a proper list): (and) is T; one operand is itself; several
;; are (if A REST NIL), so the first NIL stops the chain and the last value is
;; REST's.
(defun $elab-and-operands (operands scope)
  (cond ((null operands) (list 'quote t))
        ((null (cdr operands)) ($elab (car operands) scope))
        (t (list 'if ($elab (car operands) scope)
                 ($elab-and-operands (cdr operands) scope)
                 (list 'quote nil)))))

;; OR over OPERANDS: (or) is NIL; one operand is itself; several are
;; (let ((TMP A)) (if TMP TMP REST)), where REST is elaborated with TMP's frame
;; pushed, so its lex depths count that frame.
(defun $elab-or-operands (operands scope)
  (cond ((null operands) (list 'quote nil))
        ((null (cdr operands)) ($elab (car operands) scope))
        (t (let ((tmp ($elab-fresh)))
             (list 'let (list (list tmp ($elab (car operands) scope)))
                   (list 'if '(lex 0 0) '(lex 0 0)
                         ($elab-or-operands (cdr operands) (cons (list tmp) scope))))))))

(defun $elab-and (form scope)
  (if (< ($elab-proper-length (cdr form)) 0)
      (error "elaborate: and operands must be a proper list")
      ($elab-and-operands (cdr form) scope)))

(defun $elab-or (form scope)
  (if (< ($elab-proper-length (cdr form)) 0)
      (error "elaborate: or operands must be a proper list")
      ($elab-or-operands (cdr form) scope)))

;; COND over CLAUSES (a proper list, checked by the caller).  Each clause is a
;; non-empty proper list.  (TEST) is TEST's value when truthy, else the rest, so
;; it is LET-bound to a fresh variable; (TEST BODY...) is (if TEST BODY REST),
;; its body a BODY-style sequence.  No clause left is NIL.
(defun $elab-cond-clauses (clauses scope)
  (if (null clauses)
      (list 'quote nil)
      (let* ((c (car clauses))
             (n ($elab-proper-length c)))
        (cond ((< n 1) (error "elaborate: cond clause must be a non-empty proper list"))
              ((= n 1)
               (let ((tmp ($elab-fresh)))
                 (list 'let (list (list tmp ($elab (car c) scope)))
                       (list 'if '(lex 0 0) '(lex 0 0)
                             ($elab-cond-clauses (cdr clauses) (cons (list tmp) scope))))))
              (t (list 'if ($elab (car c) scope)
                       ($elab-body (cdr c) scope)
                       ($elab-cond-clauses (cdr clauses) scope)))))))

(defun $elab-cond (form scope)
  (if (< ($elab-proper-length (cdr form)) 0)
      (error "elaborate: cond operands must be a proper list")
      ($elab-cond-clauses (cdr form) scope)))

;; ---- E10 (#903): with-capabilities -> fence --------------------------------

;; WITH-CAPABILITIES evaluates its first operand, so only a LITERAL capability
;; list can be a Core `fence` (which holds symbols, not a term): `(quote (S..))`
;; or NIL.  Anything computed is outside the Core subset.  Every element must be
;; a symbol, as the reference demands.  Body: none is NIL, one is itself, several
;; a SEQ.  Nested forms are nested fences (the inner one attenuates at run time).
(defun $elab-with-capabilities (form scope)
  (let ((n ($elab-proper-length form)))
    (when (< n 2)
      (error "elaborate: with-capabilities takes a capability list and a proper body"))
    (let* ((c (cadr form))
           (caps (cond ((null c) nil)
                       ((and (consp c) (eq (car c) 'quote)
                             (= ($elab-proper-length c) 2)
                             (listp (cadr c)))
                        (cadr c))
                       (t (error "elaborate: unsupported form (with-capabilities needs a literal quoted list of symbols, #903)")))))
      (unless (and (>= ($elab-proper-length caps) 0)
                   ($elab-all-p #'$elab-sym-p caps))
        (error "elaborate: with-capabilities capabilities must be symbols"))
      (list 'fence caps ($elab-body (cddr form) scope)))))

;; ---- E13 (#906): typed definition forms elaborate to untyped Core ----------
;; The typed forms add ANNOTATIONS, not terms (#889, #811).  DEFUN-TYPED and
;; DEFUN* elaborate as the untyped DEFUN they name: the annotations are dropped
;; and the body is wrapped in a PROGN, so a string that is a body form is never
;; read as a docstring.  The reference's docstring, parameter and return-type
;; reading is mirrored from eval_defun_star and parse_star_params
;; (src/evaluator/special_forms.rs).  The untyped DEFUN also performs its own
;; plist side effects ($keep-typed-edition, the auto-compile hook), which the
;; reference's defun-typed does not; the elaborated term includes them.
;; DECLARE-TYPED, CHECK-TYPE, JIT-OPTIMIZE and DEFSTRUCT-TYPED have no Core term:
;; each is a checker-registry or static-query effect (see their errors below).
;;
;; NOT reproduced: the reference checks every annotation, so an ill-typed
;; definition is rejected at definition time, and a call whose argument does not
;; match a declared parameter type signals at the typed membrane.  The
;; annotations are dropped unchecked, so the Core term agrees with the reference
;; only on the programs the checker accepts.

;; A simple type keyword, as try_parse_ty_simple accepts it: one of the scalar
;; names of Ty::parse (the declared widths s8..u64 included, s64 = int64, and
;; u8 the 8-bit integer type, #821), or (array T) with T simple.  Other names
;; are not types here (`integer` is not one), so `(x integer)` is not a typed
;; parameter.
(defun $elab-simple-ty-p (x)
  (cond ((and x (symbolp x))
         (if (member x '(int64 s64 float64 float32 bool char byte u8 s8 s16 u16 s32 u32 u64 boxed)) t nil))
        ((and (consp x) (eq (car x) 'array) (= ($elab-proper-length x) 2))
         ($elab-simple-ty-p (cadr x)))
        (t nil)))

;; (NAME RET): the name a typed definition binds.  RET is not checked here.
(defun $elab-typed-name (sig who)
  (unless (and (consp sig) (= ($elab-proper-length sig) 2))
    (error (string-concat "elaborate: " who ": typed signature must be (name return-type)")))
  ($elab-def-name (car sig) who))

;; ((NAME TYPE)*): the names, in order.  Each entry must be a pair.
(defun $elab-typed-params (params who)
  (when (< ($elab-proper-length params) 0)
    (error (string-concat "elaborate: " who ": parameters must be a proper list")))
  (let ((names nil))
    (dolist (p params)
      (unless (and (consp p) (= ($elab-proper-length p) 2) (car p) (symbolp (car p)))
        (error (string-concat "elaborate: " who ": each parameter must be (name type)")))
      (setq names (cons (car p) names)))
    (reverse names)))

;; Lambda-list markers are not reproduced: the reference reads `&rest` as an
;; ordinary parameter name here, while the defun macro reads it as a marker.
(defun $elab-no-amp (names who)
  (dolist (n names)
    (when ($elab-amp-p n)
      (error (string-concat "elaborate: unsupported form (" who
                            ": lambda-list markers are not reproduced)")))))

;; (defun-typed (NAME RET) ((ARG TY)*) BODY+)  ->  (defun NAME (ARG*) (progn BODY+))
(defun $elab-strip-defun-typed (form)
  (when (< ($elab-proper-length form) 3)
    (error "elaborate: defun-typed takes a typed signature, a parameter list and a body"))
  (let* ((name ($elab-typed-name (cadr form) "defun-typed"))
         (names ($elab-typed-params (caddr form) "defun-typed"))
         (body (cdddr form)))
    ($elab-no-amp names "defun-typed")
    (when (null body) (error "elaborate: defun-typed: no body forms"))
    (list 'defun name names (cons 'progn body))))

;; Is X a flat single parameter, (SYM) or (SYM TY) with TY simple?  Mirrors
;; is_single_flat_param in parse_star_params.
(defun $elab-star-flat-single-p (x)
  (and (car x) (symbolp (car x))
       (let ((tl (cdr x)))
         (or (null tl)
             (and (consp tl) (null (cdr tl)) ($elab-simple-ty-p (car tl)))))))

;; A classic arglist: each element is a symbol or a list headed by a symbol; the
;; type after a name is ignored, as classic_arglist_param ignores it.
(defun $elab-classic-names (l)
  (when (< ($elab-proper-length l) 0)
    (error "elaborate: defun* arglist must be a proper list"))
  (let ((out nil))
    (dolist (e l)
      (cond ((and e (symbolp e)) (setq out (cons e out)))
            ((and (consp e) (car e) (symbolp (car e))) (setq out (cons (car e) out)))
            (t (error "elaborate: defun*: malformed parameter"))))
    (reverse out)))

;; The flat style: consecutive NAME / (NAME) / (NAME TY) items, stopping at a
;; simple type keyword (the return type) or at any other item (the body).
;; Returns (NAMES . REST), REST starting at the first unconsumed item.
(defun $elab-star-flat (items)
  (let ((names nil) (l items) (more t))
    (while (and more l)
      (let ((x (car l)))
        (cond ((and x (symbolp x))
               (if ($elab-simple-ty-p x)
                   (setq more nil)
                   (progn (setq names (cons x names)) (setq l (cdr l)))))
              ((and (consp x) (car x) (symbolp (car x))
                    (or (null (cdr x))
                        (and (consp (cdr x)) (null (cddr x))
                             ($elab-simple-ty-p (cadr x)))))
               (setq names (cons (car x) names))
               (setq l (cdr l)))
              (t (setq more nil)))))
    (cons (reverse names) l)))

;; (NAMES . REST) for the parameter section of a defun*, as parse_star_params:
;; an empty arglist, a classic arglist (one list of every parameter), or flat.
(defun $elab-star-params (items)
  (when (< ($elab-proper-length items) 0)
    (error "elaborate: defun* operands must be a proper list"))
  (let ((first (car items)))
    (cond ((null items) (cons nil nil))
          ((null first) (cons nil (cdr items)))
          ((and (consp first) (not ($elab-star-flat-single-p first)))
           (cons ($elab-classic-names first) (cdr items)))
          (t ($elab-star-flat items)))))

;; (defun* NAME [DOC] PARAMS [RET] BODY+)  ->  (defun NAME (ARG*) [DOC] (progn BODY+)).
;; The docstring is taken only directly after the name, as eval_defun_star does.
(defun $elab-strip-defun-star (form)
  (when (< ($elab-proper-length form) 2)
    (error "elaborate: defun*: missing name"))
  (let ((name ($elab-def-name (cadr form) "defun*"))
        (items (cddr form))
        (doc nil))
    (when (stringp (car items))
      (setq doc (list (car items)))
      (setq items (cdr items)))
    (let* ((pr ($elab-star-params items))
           (names (car pr))
           (after (cdr pr)))
      (when (and after ($elab-simple-ty-p (car after)))
        (setq after (cdr after)))
      ($elab-no-amp names "defun*")
      (when (null after)
        (error (string-concat "elaborate: defun*: " (princ-to-string name) " has no body forms")))
      (append (list 'defun name names) doc (list (cons 'progn after))))))


;; Macro expansion (E11, #904).  A form whose head is a symbol naming a macro
;; visible in the global environment, and not lexically bound in SCOPE, is
;; expanded (one step per visit, so the expansion is itself dispatched again:
;; repeated expansion) and the expansion is elaborated in the same SCOPE.  This
;; is expansion at ELABORATION time with the macros of the given environment;
;; it is not #814's definition-time semantics.  A lexically bound name is a
;; variable, not a macro (`(let ((m 1)) (m))` never expands M).  The macro is
;; looked up and run in $ELAB-GENV, the same environment the reference's
;; `macroexpand` uses when called at top level.  A macro body may call ELABORATE
;; re-entrantly: ELABORATE saves, clears and restores $ELAB-PENDING (#899), so
;; the dynamic marks of the outer call survive the inner one.  An error from the
;; macro itself (arity, `error` in its body) passes through unwrapped, as in the
;; reference, and a macro that expands to itself does not terminate, in both.
(defun $elab-macro-head-p ($h scope)
  (and $h (symbolp $h)
       (null ($elab-lex $h scope))
       (handler-case (eval (list 'macrop $h) $elab-genv)
         (error (c) nil))))

;; Set by CORE-EVAL while it elaborates a form for run-time `eval` in a world
;; of its own (a made environment): that world has no host macros, in Lean
;; (`formTerm` expands none) and in the host (`WHEN` is unbound there).
(def $elab-no-macros nil)

(defun $elab-macro-expand ($form)
  (when $elab-no-macros
    (error "core-eval: unsupported term (a host macro in a form evaluated in a made environment)"))
  (eval (list 'macroexpand (list 'quote $form)) $elab-genv))

;; ---- E12 (#905): vau, and the application classes app / opapp / dispatch ------

;; (vau (O E) body...) is (vau (O E) BODY): exactly two distinct binder names
;; (operands, caller's environment), the body elaborated with the frame (O E)
;; pushed, so O is (lex 0 0) and E is (lex 0 1).  Zero body forms is NIL, one is
;; itself, several a SEQ.  `&rest` is rejected as the reference rejects it.
;; E may be the marker #ignore (#776): the frame keeps its second slot, under a
;; name that no form can write, so the body cannot reach the environment.
(def $core-ignored (gensym))
(defun $core-vau-names (o e)
  "The names of the frame of (vau (O E) ..)."
  (list o (if (eq e '#ignore) $core-ignored e)))

(defun $elab-vau (form scope)
  (let ((n ($elab-proper-length form)))
    (when (< n 2)
      (error "elaborate: vau requires a parameter list and a proper body"))
    (let ((ps (cadr form)))
      ;; An operands parameter tree (a list, or `()`, in place of the symbol) is
      ;; outside Core: Core `vau` takes two symbols.
      (when (and (= ($elab-proper-length ps) 2) (or (null (car ps)) (consp (car ps))))
        (error "elaborate: unsupported form (a vau operands parameter tree: Core vau takes two symbols)"))
      (unless (and (= ($elab-proper-length ps) 2) (car ps) (cadr ps)
                   (symbolp (car ps)) (symbolp (cadr ps)))
        (error "elaborate: vau parameter list must have exactly two symbols (operands env)"))
      (let ((o (car ps)) (e (cadr ps)))
        (when (or (eq o t) (eq e t) ($elab-keyword-p o) ($elab-keyword-p e)
                  (eq o '&rest) (eq e '&rest))
          (error "elaborate: vau cannot bind T, a keyword or &rest"))
        (when (and (eq o e) (not (eq e '#ignore)))
          (error "elaborate: duplicate parameter in vau parameter list"))
        ($elab-binder o)
        ($elab-binder e)
        (list 'vau (list o e)
              ($elab-body (cddr form) (cons ($core-vau-names o e) scope)))))))

;; ---- fexpr and defexpr (#811) ------

;; A fexpr parameter list: a proper list of distinct binder symbols, no rest
;; parameter (a dotted tail, `&rest` or a bare symbol is an error, as in the
;; reference).  Returns the names in order.
(defun $elab-fexpr-params (params)
  (cond ((and params (not (consp params)))
         (if (symbolp params)
             (error "elaborate: fexpr takes no rest parameter")
             (error "elaborate: fexpr parameter list must be a proper list")))
        (t (let ((names nil) (x params))
             (while (consp x)
               (let ((p (car x)))
                 (cond ((not (and p (symbolp p)))
                        (error "elaborate: fexpr parameters must be symbols"))
                       ((eq p t) (error "elaborate: fexpr cannot rebind the constant T"))
                       (($elab-keyword-p p) (error "elaborate: fexpr cannot bind a keyword"))
                       (($elab-amp-p p) (error "elaborate: fexpr takes no rest parameter"))
                       (t (setq names (cons ($elab-binder-name p) names)))))
               (setq x (cdr x)))
             (when x
               (error "elaborate: fexpr takes no rest parameter"))
             (when ($elab-dup names)
               (error "elaborate: duplicate parameter in fexpr parameter list"))
             (reverse names)))))

;; The Core term (car (cdr ... O)) that takes the I-th (0-based) operand of the
;; list bound by the enclosing vau.  CAR and CDR are primitives here, not names
;; that the program may have rebound.
(defun $elab-fexpr-ref (i)
  (let ((term '(lex 0 0)))
    (while (> i 0)
      (setq term (list 'prim 'cdr term))
      (setq i (- i 1)))
    (list 'prim 'car term)))

;; (fexpr (P...) body...) is derived as a vau whose environment parameter is
;; #ignore: the body runs in a fresh child of the definition environment and
;; cannot reach the caller's (KERNEL.md Part VI).  The vau binds one FRESH
;; uninterned operand symbol O to the whole unevaluated operand list, so no
;; name in the body can capture it.  One parameter P binds O itself; n != 1
;; parameters require exactly n operands, checked before anything is bound,
;; with the reference's own error, and bind P_i to (car (cdr... O)).
;;   (fexpr (P) b...)   => (vau (O #IGNORE) (let ((P O)) b...))
;;   (fexpr (P Q) b...) => (vau (O #IGNORE) (if (= (length O) 2)
;;                                        (let ((P (car O)) (Q (car (cdr O)))) b...)
;;                                        (error "fexpr: expected 2 arguments, got <n>")))
;; The arity message is built with the host's concat/prin1-to-string/length,
;; so a fexpr of other than one parameter is outside the D3 subset (the
;; one-parameter fexpr is not).
(defun $elab-fexpr (form scope)
  (let ((n ($elab-proper-length form)))
    (when (< n 2)
      (error "elaborate: fexpr requires a parameter list"))
    (let* ((params ($elab-fexpr-params (cadr form)))
           (np (length params))
           (ops ($elab-fresh))
           (vscope (cons ($core-vau-names ops '#ignore) scope))
           (binds (mapcar (lambda (p) (list p nil (if ($elab-dynamic-p p) t nil))) params))
           (inits nil)
           (i 0))
      (while (< i np)
        (setq inits (cons (if (= np 1) '(lex 0 0) ($elab-fexpr-ref i)) inits))
        (setq i (+ i 1)))
      (let ((let-term ($elab-let-term binds (reverse inits) (cddr form) vscope)))
        (list 'vau (list ops '#ignore)
              (if (= np 1)
                  let-term
                  (list 'if
                        (list 'prim '= (list 'prim 'length '(lex 0 0)) (list 'quote np))
                        let-term
                        (list 'prim 'error
                              (list 'prim 'concat
                                    (list 'quote (string-concat "fexpr: expected "
                                                               (prin1-to-string np)
                                                               " arguments, got "))
                                    (list 'prim 'prin1-to-string
                                          (list 'prim 'length '(lex 0 0))))))))))))

;; (defexpr NAME (P...) [docstring] body) at the root frame, as def and
;; defmacro handle a root-frame definition and its docstring: the name is
;; validated, a docstring must be a string and is dropped, the fexpr is
;; elaborated at the root, and the symbol is returned.  Not at the root the
;; reference binds in the current frame, which Core cannot say: unsupported,
;; as def.  The body is a single form (three or four operands).
(defun $elab-defexpr (form scope)
  (let ((n ($elab-proper-length form)))
    (cond ((or (< n 4) (> n 5)) (error "elaborate: DEFEXPR takes three or four arguments"))
          (t (let ((name ($elab-def-name (cadr form) "defexpr")))
               (when (and (= n 5) (not (stringp (cadddr form))))
                 (error "elaborate: defexpr docstring must be a string"))
               ($elab-root-only "defexpr" scope)
               (list 'seq
                     (list 'set! ($elab-var name nil)
                           ($elab-fexpr (cons 'fexpr (if (= n 5)
                                                        (cons (caddr form) (cddddr form))
                                                        (cddr form)))
                                       nil))
                     (list 'quote name)))))))

;; The kind of a call's operator that is KNOWN AT ELABORATION TIME (E12, #905):
;;   APP      the operator form is a literal (lambda ...): a fresh closure, an
;;            applicative whatever the environment holds;
;;   OPAPP    the operator form is a literal (vau ...) / ($vau ...): a fresh
;;            operative;
;;   DISPATCH anything else.
;; A symbol is never "known", lexical or global, whatever it names at
;; elaboration time: a global can be redefined (`defun`, `setq`, `defmacro`)
;; between elaboration and the call, from an applicative to an operative or
;; macro, and the reference decides by the value the operator has WHEN the
;; call runs; a lexical variable can be `set!` or rebound through
;; `the-environment`/`eval`.  So `(let ((o (vau (a e) a))) (o x))` is a
;; DISPATCH, not an OPAPP, as are a global fexpr and `funcall`'s callee.  D1
;; (#889) keeps `dispatch` for exactly this case.  The one other static class,
;; (D3 primitives included: a surface call never becomes PRIM, #903.)
;; The surface special forms of lean/Lamedh/Eval.lean `surfaceSpecialForms`.  A
;; call headed by one that this file does not elaborate (yet) must NOT become a
;; dispatch of `(global WHILE)`: the reference has no such function, so that
;; would be silently wrong, not unsupported.  Lexical shadowing does NOT exempt
;; a name: the reference and Lean (`formTerm`/`specialTerm`) recognise special
;; forms by name, so `(lambda (while) (while a b))` is still the special form.
;;
;; Operands of OPAPP/DISPATCH are data, so a macro call inside one is not
;; expanded here; the Lean model has no macros and signals an explicit error
;; at run time (R3, #909).  Also, D1's rationale (no symbol is classified by
;; what it names now) is in tension with #903/#972's static PRIM class for
;; global D3 names; whichever lands second must reconcile them or the
;; maintainer must confirm D3 names are not redefinable.
(def $elab-special-form-names
  '(quote quasiquote cond if and or unwind-protect catch throw block return-from
    handler-case def defdynamic defvar lambda function label define defexpr
    defmacro defun-typed with-fuel with-capabilities defun* jit-optimize
    check-type defstruct-typed declare-typed progn setq prog return go for while
    let let* macro fexpr vau $vau))

(defun $elab-op-kind (h)
  (cond ((and (consp h) (eq (car h) 'lambda)) 'app)
        ((and (consp h) (or (eq (car h) 'vau) (eq (car h) '$vau))) 'opapp)
        (t 'dispatch)))

;; The operands of OPAPP / DISPATCH are DATA (D4): the surface forms themselves,
;; unelaborated.  An operative receives them unevaluated; an applicative reached
;; by `dispatch` has each evaluated at run time, in order, as the form it is
;; (Eval.lean `formTerm`).  They must be Core datums and must not contain the
;; reserved exit mark.
(defun $elab-datum-operands (operands)
  (let ((all operands))
    (while (consp operands)
      (unless (core-datum-p (car operands))
        (error "elaborate: operand is not a Core datum"))
      ($elab-reserved-check (car operands))
      (setq operands (cdr operands)))
    ;; the form's own operand list, not a copy: an operative receives the very
    ;; list the reference gives it (R3, #909: `(eq ops (cdr form))`)
    all))

;; Classify the call FORM = (OP operand...) that is not a special form and not a
;; visible macro.  The operator term is elaborated first, then, for APP, the
;; operands left to right.
(defun $elab-app-class (form scope)
  (let ((h (car form)) (ops (cdr form)))
    (when (< ($elab-proper-length form) 0)
      (error "elaborate: call operands must be a proper list"))
    (when (and h (symbolp h) (member h $elab-special-form-names))
      (error "elaborate: unsupported form"))
    (let ((kind ($elab-op-kind h)))
      (cond ((eq kind 'app)
             (cons 'app (cons ($elab h scope) ($elab-each ops scope))))
            ((eq kind 'opapp)
             (cons 'opapp (cons ($elab h scope) ($elab-datum-operands ops))))
            (t (cons 'dispatch (cons ($elab h scope) ($elab-datum-operands ops))))))))

;; The one place a call form is classified (E12, #905).  No surface call is a
;; `prim`, whatever its operator (#903 decision).
(defun $elab-call (form scope)
  ($elab-app-class form scope))

;; ---- while, for, function, quasiquote, defmacro (#811) ----------------------

;; (while test body...) =>
;;   (letrec ((loop (lambda () (if TEST (seq BODY... (app loop)) (quote nil)))))
;;     (app loop))
;; The recursive call is in tail position, so the loop runs in constant stack.
;; The reference runs the body in the enclosing frame; the two frames pushed
;; here are invisible except to the environment constructs, which the Core
;; subset excludes under an elaborator frame (rule 4).
(defun $elab-while (form scope)
  (let ((n ($elab-proper-length form)))
    (when (< n 2) (error "elaborate: while requires a condition and a body"))
    (let* ((name ($elab-fresh))
           (inner (cons nil (cons (list name) scope)))
           (test ($elab (cadr form) inner))
           (body ($elab-each (cddr form) inner))
           (again '(app (lex 1 0))))
      (list 'letrec
            (list (list name
                        (list 'lambda nil
                              (list 'if test
                                    (if body (cons 'seq (append body (list again))) again)
                                    '(quote nil)))))
            '(app (lex 0 0))))))

;; Signal unless the value of TERM is an integer, using D3 only: `*` rejects a
;; non-number, and x*0 is the fixnum 0 only when x is a fixnum (never wraps).
(defun $elab-for-check (var who)
  (list 'if (list 'prim 'eq (list 'prim '* var '(quote 0)) '(quote 0))
        '(quote nil)
        (list 'prim 'error
              (list 'quote (string-concat "for " who " must be an integer")))))

;; (for (v start end [step]) body...) =>
;;   (let ((s START)) (seq CHECK
;;    (let ((e END)) (seq CHECK
;;     (let ((st STEP)) (seq CHECK CHECK-NONZERO
;;      (let ((v s))                      ; ONE frame, shared by every pass
;;        (letrec ((loop (lambda (i)
;;                   (if PAST-THE-END (quote nil)
;;                       (seq (set! v i) BODY...
;;                            (if AT-LAST-STEP (quote nil) (app loop (+ i st))))))))
;;          (app loop s)))))))))
;; The counter I is separate from V, so a body that assigns V does not change
;; the iteration, as in the reference.  AT-LAST-STEP tests i > MAX - st (or
;; i < MIN - st) before adding, so the addition never wraps and never sets
;; OVERFLOW.  A dynamic V is bound by `dynbind` around the loop and assigned
;; through `(dyn V)`.
(defun $elab-for (form scope)
  (let ((n ($elab-proper-length form)))
    (when (< n 2)
      (error "elaborate: for requires a spec list (var start end [step]) and a body"))
    (let* ((spec (cadr form))
           (k ($elab-proper-length spec)))
      (unless (or (= k 3) (= k 4))
        (error "elaborate: for spec must be (var start end [step])"))
      (let ((v (car spec)))
        (unless (and v (symbolp v)) (error "elaborate: for loop variable must be a symbol"))
        (when (eq v t) (error "elaborate: for cannot rebind the constant T"))
        (when ($elab-keyword-p v) (error "elaborate: for cannot bind a keyword"))
        (unless ($elab-sym-p v)
          (error "elaborate: symbol with an empty name is not a Core symbol"))
        (let* ((dynp ($elab-dynamic-p v))
               (s ($elab-fresh)) (e ($elab-fresh)) (st ($elab-fresh))
               (i ($elab-fresh)) (loop ($elab-fresh))
               (frame-v (if dynp ($elab-fresh) v))
               (scope-s (cons (list s) scope))
               (scope-e (cons (list e) scope-s))
               (scope-v (cons (list frame-v) (cons (list st) scope-e)))
               (inner (cons (list i) (cons (list loop) scope-v)))
               (start ($elab (cadr spec) scope))
               (end ($elab (car (cddr spec)) scope-s))
               (step (if (= k 4) ($elab (cadr (cddr spec)) scope-e) '(quote 1)))
               (body ($elab-each (cddr form) inner)))
          (unless (eq dynp ($elab-dynamic-p v))
            (error "elaborate: unsupported form (a binder became dynamic while its binding form was elaborated)"))
          ;; depths inside LOOP: i 0, loop 1, v 2, st 3, e 4, s 5
          (let* ((target (if dynp (list 'dyn v) '(lex 2 0)))
                 (up '(prim < (quote 0) (lex 3 0)))
                 (past (list 'if up
                             '(prim < (lex 4 0) (lex 0 0))
                             '(prim < (lex 0 0) (lex 4 0))))
                 (last-step
                  (list 'if up
                        '(prim < (prim - (quote 9223372036854775807) (lex 3 0)) (lex 0 0))
                        '(prim < (lex 0 0) (prim - (quote -9223372036854775808) (lex 3 0)))))
                 (next (list 'if last-step '(quote nil)
                             '(app (lex 1 0) (prim + (lex 0 0) (lex 3 0)))))
                 (pass (cons 'seq (cons (list 'set! target '(lex 0 0))
                                        (append body (list next)))))
                 (run (list 'letrec
                            (list (list loop (list 'lambda (list i)
                                                   (list 'if past '(quote nil) pass))))
                            ;; from the letrec frame: loop 0, v 1, st 2, e 3, s 4
                            '(app (lex 0 0) (lex 4 0))))
                 (bound (if dynp
                            (list 'dynbind (list (list (list 'dyn v) '(lex 0 0))) run)
                            run)))
            (list 'let (list (list s start))
                  (list 'seq ($elab-for-check '(lex 0 0) "start")
                        (list 'let (list (list e end))
                              (list 'seq ($elab-for-check '(lex 0 0) "end")
                                    (list 'let (list (list st step))
                                          (list 'seq
                                                ($elab-for-check '(lex 0 0) "step")
                                                '(if (prim = (lex 0 0) (quote 0))
                                                     (prim error (quote "for step must be non-zero"))
                                                     (quote nil))
                                                (list 'let (list (list frame-v '(lex 2 0)))
                                                      bound)))))))))))))

;; (function (lambda params body...)) is that lambda.  (function SYM) is the
;; variable plus the reference's run-time callable test; D3 has no such
;; predicate, so the term calls the host helper $ELAB-FUNCTION-VALUE and is
;; outside the Core subset.
(defun $elab-function-value ($name $value)
  "VALUE if the reference's (function NAME) accepts it under NAME; else its error."
  (eval (list 'let (list (list $name (list 'quote $value))) (list 'function $name))
        $elab-genv))

(defun $elab-function (form scope)
  (unless (= ($elab-proper-length form) 2)
    (error "elaborate: FUNCTION takes exactly one argument"))
  (let ((x (cadr form)))
    (cond ((and (consp x) (symbolp (car x)) (car x)
                (equal (princ-to-string (car x)) "LAMBDA") (consp (cdr x)))
           ($elab-lambda x scope))
          ((and x (symbolp x))
           (list 'app '(global $elab-function-value)
                 (list 'quote ($elab-reserved-check x))
                 ($elab-var x scope)))
          (t (error "elaborate: FUNCTION requires a symbol or lambda expression")))))

;; Quasiquote is rebuilt with `cons`, one fresh pair per template pair, so the
;; result is never `eq` to the template.  There is no nesting level: an inner
;; quasiquote is data and its unquotes run at this level, as in the reference.
;; A splice is the reference's append (the front is copied and must be a proper
;; list), written as a closed Core lambda so that it adds no frame around the
;; unquoted expressions.  Both loops are tail calls.
(def $elab-splice-term
  '(lambda (front tail)
     (letrec ((rev (lambda (l acc)
                     (if (prim null (lex 0 0))
                         (lex 0 1)
                         (if (prim atom (lex 0 0))
                             (prim error (quote "UNQUOTE-SPLICING: expected a list argument"))
                             (app (lex 1 0) (prim cdr (lex 0 0))
                                  (prim cons (prim car (lex 0 0)) (lex 0 1)))))))
              (back (lambda (l acc)
                      (if (prim null (lex 0 0))
                          (lex 0 1)
                          (app (lex 1 1) (prim cdr (lex 0 0))
                               (prim cons (prim car (lex 0 0)) (lex 0 1)))))))
       (app (lex 0 1) (app (lex 0 0) (lex 1 0) (quote nil)) (lex 1 1)))))

;; True iff X is (HEAD E), HEAD by print name as in the reference.
(defun $elab-unary-p (x head)
  (and (consp x) (car x) (symbolp (car x))
       (equal (princ-to-string (car x)) head)
       (consp (cdr x)) (null (cddr x))))

(defun $elab-template (x scope)
  (cond ((not (consp x))
         (unless (core-datum-p x)
           (error "elaborate: quasiquote template holds a value that is not a Core datum"))
         (list 'quote ($elab-reserved-check x)))
        ((and (car x) (symbolp (car x)) (equal (princ-to-string (car x)) "UNQUOTE"))
         (unless ($elab-unary-p x "UNQUOTE")
           (error "elaborate: unquote takes exactly one argument"))
         ($elab (cadr x) scope))
        (($elab-unary-p (car x) "UNQUOTE-SPLICING")
         (let ((front ($elab (cadr (car x)) scope)))
           (list 'app $elab-splice-term front ($elab-template (cdr x) scope))))
        (t (let ((a ($elab-template (car x) scope)))
             (list 'prim 'cons a ($elab-template (cdr x) scope))))))

(defun $elab-quasiquote (form scope)
  (unless (= ($elab-proper-length form) 2)
    (error "elaborate: quasiquote takes exactly one argument"))
  ($elab-template (cadr form) scope))

;; Core has no macro value, so `defmacro` elaborates to a call that makes the
;; host macro when the term RUNS.  A later `elaborate` call then expands it.  A
;; use inside the same call would be elaborated before the macro exists, so it
;; is refused ($ELAB-PENDING-MACROS).  Root frame only, as `def`.
(def $elab-pending-macros nil)

(defun $elab-define-macro ($form)
  "Run the root DEFMACRO form $FORM in the global environment."
  (eval $form $elab-genv))

(defun $elab-defmacro (form scope)
  (let ((n ($elab-proper-length form)))
    (when (or (< n 4) (> n 5))
      (error "elaborate: DEFMACRO takes three or four arguments"))
    (let ((name ($elab-def-name (cadr form) "defmacro")))
      (when (and (= n 5) (not (stringp (cadddr form))))
        (error "elaborate: docstring must be a string"))
      ($elab-root-only "defmacro" scope)
      (when $elab-no-macros
        (error "core-eval: unsupported term (defmacro in a form evaluated in a made environment)"))
      (unless (core-datum-p form)
        (error "elaborate: defmacro holds a value that is not a Core datum"))
      (unless (member name $elab-pending-macros)
        (setq $elab-pending-macros (cons name $elab-pending-macros)))
      (list 'app '(global $elab-define-macro) (list 'quote ($elab-reserved-check form))))))

(defun $elab-pending-macro-check (h scope)
  (when (and h (symbolp h) (member h $elab-pending-macros) (null ($elab-lex h scope)))
    (error "elaborate: unsupported form (a macro used in the same form that defines it)")))

(defun $elab (form scope)
  (cond ((null form) (list 'quote nil))
        ((eq form t) (list 'quote t))
        ((symbolp form) (if ($elab-keyword-p form)
                            ($elab-quoted form)
                            ($elab-var form scope)))
        ((stringp form) ($elab-quoted form))
        ((numberp form)
         (cond ((floatp form) (error "elaborate: float is not a Core datum"))
               (($sized-p form)
                (error "elaborate: an integer of a declared width is not a Core datum"))
               (t ($elab-quoted form))))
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
                 ((eq h 'label) ($elab-label form scope))
                 ((eq h 'def) ($elab-def form scope))
                 ((eq h 'define) ($elab-define form scope))
                 ((or (eq h 'defdynamic) (eq h 'defvar)) ($elab-defdynamic form scope))

                 ((eq h 'cond) ($elab-cond form scope))
                 ((eq h 'and) ($elab-and form scope))
                 ((eq h 'or) ($elab-or form scope))
                 ((eq h 'with-capabilities) ($elab-with-capabilities form scope))
                 ((eq h 'while) ($elab-while form scope))
                 ((eq h 'for) ($elab-for form scope))
                 ((eq h 'function) ($elab-function form scope))
                 ((eq h 'quasiquote) ($elab-quasiquote form scope))
                 ((eq h 'defmacro) ($elab-defmacro form scope))
                 ((eq h 'with-fuel) (error "elaborate: unsupported form"))
                 ((or (eq h 'vau) (eq h '$vau)) ($elab-vau form scope))
                 ((eq h 'fexpr) ($elab-fexpr form scope))
                 ((eq h 'defexpr) ($elab-defexpr form scope))
                 ((eq h 'defun-typed)
                  ($elab-note 'typed-registry)
                  ($elab ($elab-macro-expand ($elab-strip-defun-typed form)) scope))
                 ((eq h 'defun*)
                  ($elab-note 'typed-registry)
                  ($elab ($elab-macro-expand ($elab-strip-defun-star form)) scope))
                 ((eq h 'declare-typed)
                  (error "elaborate: unsupported form (declare-typed is a checker-registry effect: it keeps an existing typed body and binds a membrane only when none exists; not a Core term)"))
                 ((eq h 'check-type)
                  (error "elaborate: unsupported form (check-type is a static query: its operand is not evaluated and its result is a checker string, not a Core value, #791)"))
                 ((eq h 'jit-optimize)
                  (error "elaborate: unsupported form (jit-optimize rebinds a function to a typed membrane and returns a status string, not a Core term)"))
                 ((eq h 'defstruct-typed)
                  (error "elaborate: unsupported form (defstruct-typed registers a struct in the checker's registry, not a Core term)"))
                 ((eq h 'handler-case) ($elab-handler-case form scope))
                 (($elab-pending-macro-check h scope))
                 (($elab-macro-head-p h scope)
                  ($elab ($elab-macro-expand form) scope))
                 (t ($elab-call form scope)))))))

;; ---- handler-case (E9, #902, #815) ----
;; (handler-case EXPR (HEAD (VAR...) BODY...)) => (handle EXPR ((error NAME BODY)))
;;
;; Core `handle` matches class ERROR only (D8, settled for stage 2).  Exactly
;; one clause whose head is ERROR, CONDITION or T keeps today's term (the
;; surface heads CONDITION and T are match-all like ERROR); every other
;; handler-case — several clauses, or one clause with any other head — is
;; `elaborate: unsupported form` (#815).
;;
;; The clause variable is the FIRST element of VAR...; the reference binds only
;; that one (`(error (a b) a)` is the condition, and `b` is unbound).  The body
;; runs in a fresh one-slot frame whose parent is SCOPE (Eval.lean, `handle`),
;; so the body is elaborated with `(list NAME)` pushed.  The reference's frame
;; is fresh per clause, and so is this one.
;;
;; Binder policy (eager, as for lambda and let):
;;   - an empty VAR list, or a NIL first element, binds nothing in the reference.
;;     Here it gets a fresh uninterned name, which the body cannot name, so the
;;     frame still counts for depth.
;;   - any other first element must be a symbol, and not T or a keyword.  The
;;     reference accepts `(error (1) ..)`, `(error (:k) ..)` and `(error (t) ..)`
;;     (for T it binds the condition): these are REJECTED here, as lambda
;;     rejects non-symbol and T parameters.  A dynamic symbol is refused by
;;     $ELAB-BINDER, PERMANENTLY: the reference never makes the binding visible
;;     (`(progn (defdynamic *d* 0) (handler-case (error "x") (error (*d*) *d*)))`
;;     is 0), so there is no Core form for it to map onto.  Unlike let/lambda,
;;     which bind dynamic names with dynbind (E8, #901), this binder has no
;;     dynbind translation.
;;   - VAR... must be a proper list, and the clause must be a proper list of at
;;     least two elements (head and vars).  Extra vars are ignored, as in the
;;     reference.
;; Several clauses, or a clause whose head is not ERROR/CONDITION/T, are
;; `elaborate: unsupported form` (#815), reported eagerly at elaboration
;; time, as the other shape checks do (KERNEL.md Part VI permits this).

(defun $elab-handler-shape-error ()
  (error "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses"))

(defun $elab-handler-var (vars)
  (let ((v (car vars)))
    (cond ((or (null vars) (null v)) ($elab-fresh))
          ((not (symbolp v)) (error "elaborate: handler-case variable must be a symbol"))
          ((or (eq v t) ($elab-keyword-p v))
           (error "elaborate: handler-case variable cannot be T or a keyword"))
          (t ($elab-binder v)))))

(defun $elab-handler-case (form scope)
  (let ((n ($elab-proper-length form)))
    (when (< n 0) (error "elaborate: handler-case operands must be a proper list"))
    ;; Core `handle` knows only the class ERROR: one clause whose head is
    ;; ERROR, CONDITION or T keeps today's term; anything else is unsupported.
    (when (< n 3) ($elab-handler-shape-error))
    (when (> n 3) (error "elaborate: unsupported form"))
    (let ((clause (car (cddr form))))
      (when (< ($elab-proper-length clause) 2) ($elab-handler-shape-error))
      (let ((head (car clause)))
        (unless (and (symbolp head) (member head '(error condition t)))
          (error "elaborate: unsupported form")))
      (let* ((vars (cadr clause))
             (nv ($elab-proper-length vars)))
        (when (< nv 0) (error "elaborate: handler-case variables must be a proper list"))
        (let* ((name ($elab-handler-var vars))
               (body ($elab-body (cddr clause) (cons (list name) scope))))
          (list 'handle ($elab (cadr form) scope)
                (list (list 'error name body))))))))

(defun elaborate (form)
  "Elaborate surface FORM to Core (atoms, quote, if, progn, setq, lambda, let, let*, label, def, define, defdynamic, handler-case, and the macro and call forms of later tasks)."
  (let ((saved $elab-pending) (saved-hazards $elab-hazards)
        (saved-macros $elab-pending-macros))
    (setq $elab-pending nil)
    (setq $elab-pending-macros nil)
    (setq $elab-hazards nil)
    (unwind-protect (let ((tm ($elab form nil)))
                      (setq $elab-last-hazards $elab-hazards)
                      tm)
      (setq $elab-pending saved)
      (setq $elab-pending-macros saved-macros)
      (setq $elab-hazards saved-hazards))))

;;; ---------------------------------------------------------------------------
;;; CORE-EVAL (R1, #907; R2, #908; R3, #909): a reference interpreter for Core.
;;;
;;; `(core-eval TERM)` runs a Core term (the D4 syntax CORE-TERM-P accepts) so
;;; that `(core-eval (elaborate F))` agrees with `(eval F)`.  It runs terms in
;;; the pure fragment: quote, lex/global/dyn, lambda, app, dispatch of a
;;; function, prim, if, let, letrec, set!, seq.  Since E12 (#905) every surface
;;; call elaborates to `dispatch`; core-eval runs it when the operator's value
;;; is a function or a Core closure: it evaluates each operand FORM (data, D4)
;;; as `eval` would, in the current environment, left to right, and applies.
;;; R2 adds catch, throw, unwind-protect, dynbind, handle and fence, each as in
;;; Eval.lean: a throw whose tag is EQUAL to a catch's tag is that catch's value
;;; (an unmatched one is the host's `no catch` error here, a `.throw` outcome in
;;; Lean); the cleanup of an unwind-protect runs however the body exits and never
;;; replaces its outcome; `handle` takes an error, never a throw, through its
;;; first ERROR clause; `dynbind` evaluates every init, installs the cells in
;;; order and restores them last first; `fence` narrows capabilities
;;; (`with-capabilities`) and nothing else (D11).  The rest of the term language
;;; R3 (#909) adds the operatives, as in Eval.lean (L7):
;;;   * `(vau (O E) BODY)` makes an operative over the current env.  It is a HOST
;;;     vau value (so `eq`, the printer and the host's `Not a function: <vau>`
;;;     message treat it as any operative) registered in $CORE-OPERATIVES, the
;;;     way a closure is in $CORE-CLOSURES.  Its host body runs the Core body,
;;;     for a host function (`mapcar`, `funcall`) that calls it with values
;;;     (#776): the caller's environment is then that of the Core call of the
;;;     host function, held in *CORE-CALLER*.
;;;   * `(opapp F D...)` evaluates F, which must be a Core operative (anything
;;;     else is `core error: opapp operator is not an operative: V`), and calls
;;;     it; `(dispatch F D...)` tests the VALUE of F when the call runs: a Core
;;;     operative is called as by opapp, anything else is applied to the operand
;;;     forms evaluated left to right in the current env.
;;;   * a call pushes a frame (O E) on the operative's definition env: O is the
;;;     operand list (the term's own list, one per site, the same at every call,
;;;     as Lean's `opappV`/`dispatchV` after `Term.allocLits`), E the caller's
;;;     env, a full first-class environment (D9, attenuation is #777).
;;;   * environments are values.  The D3 environment primitives take the CALLER's
;;;     env: `(eval X [E])` evaluates the form X (as `formTerm` does: the
;;;     elaborator, against the names of E) in E; `(the-environment)` is the
;;;     caller's env itself (two calls in one frame are EQ); `(make-environment)`
;;;     is a fresh world holding only the D3 primitives and T, `(make-environment
;;;     E)` a fresh empty child of E; `ENVIRONMENT-LOOKUP SYM E` and
;;;     `ENVIRONMENT-DEFINE SYM V E` search and bind by name.  They are reached
;;;     as `(prim NAME ...)` and, for the three the host has, by applying the
;;;     host builtin (an `app` or `dispatch` whose operator VALUE is that builtin,
;;;     however it got there: an alias works, a rebinding of the name does not).
;;;     Reached through a HOST higher-order function (`funcall`, `apply`,
;;;     `mapcar` of `eval`) they see the host's environment, not the Core one.
;;;   * a host macro, fexpr or vau is still not run here: `core-eval: unsupported
;;;     term`.
;;;
;;; Semantics settled by lean/Lamedh/Eval.lean:
;;;   * `(lex D I)` is slot I of the frame D parents out.  A closure frame holds
;;;     the fixed parameters in order, then the rest parameter; a `let` pushes
;;;     one frame of its bindings in order; `letrec` allocates its frame first
;;;     (every slot NIL) and fills it in order, each initializer run in that
;;;     frame.  Frames are shared and mutable, so a `set!` is seen by every
;;;     closure over the frame.
;;;   * `let` is parallel: every initializer runs in the outer environment,
;;;     left to right, then the frame is allocated.
;;;   * `(global S)` and `(dyn S)` name the SAME cell in the ROOT of the
;;;     environment.  Reading an unbound one is an `unbound variable` error;
;;;     `set!` of an absent one creates it; `set!` returns the value assigned.
;;;   * `app` evaluates the operator, then the operands left to right, once each;
;;;     an operative receives the list of the values as its operands (#776); a
;;;     value that is not callable (a macro, a number) is `Not a function`.
;;;   * `(prim S t*)` applies the host function bound to S to the evaluated
;;;     operands, unchanged (operands are never wrapped, so `eq` sees the very
;;;     values).  S is resolved at call time in the host, whatever the root;
;;;     fixing the set of primitives is E10 (#903).
;;;
;;; ENVIRONMENTS (laid out for R3, #909: the-environment, environment-lookup /
;;; -define, run-time eval, vau's environment parameter, make-environment).
;;;   root   #(ROOT-TAG KIND TABLE): the global cells.  KIND HOST is the host's
;;;          own value cells (the default, so `car` and every `def`ined name
;;;          are visible and `eval` and core-eval agree); KIND OWN is a private
;;;          table, made by CORE-MAKE-ROOT, that shares nothing with the host.
;;;   frame  #(FRAME-TAG NAMES VALS): the binding names, in slot order, and a
;;;          value array.  Names are kept (Lean's frames keep them) so a frame
;;;          can be searched by name; it can GROW (CORE-FRAME-DEFINE!).
;;;   env    #(ENV-TAG FRAME PARENT ROOT): a frame, its parent env (NIL at the
;;;          outermost) and the root.  An env with no frame is the top of a
;;;          root: CORE-TOP-ENV.
;;; CORE-ENV-LOOKUP and CORE-ENV-DEFINE! search / bind by name, the frames
;;; innermost first and then the root.  CORE-EVAL-IN runs a term in an env.
;;;
;;; A Core closure is a HOST lambda (host code, MAPCAR and `eq` all treat it as
;;; any function; calling it is calling CORE-APPLY).  The data behind it, #(PARAMS
;;; BODY ENV), is kept in the eq-keyed table $CORE-CLOSURES, which is how
;;; CORE-CLOSURE-P tells a Core closure from any other host lambda.  The table
;;; keeps every closure ever made alive for the life of the process (a reference
;;; interpreter, not a production one).  Closures are circular through their
;;; frames when a `letrec` binds them, so do not print one.
;;;
;;; Errors are the host's, with the reference's wording where the reference
;;; errors: arity (`lambda: expected N arguments, got M`, `at least N` with a
;;; rest parameter), `unbound variable: X`, `Not a function: V`.

(def $core-genv $elab-genv)
(def $core-root-tag (gensym))
(def $core-frame-tag (gensym))
(def $core-env-tag (gensym))
(def $core-closures (make-hash-table))
(def $core-closure-count 0)

(defun $core-tagged-p (x tag)
  (and (arrayp x) (> (array-length* x) 0) (eq (aref x 0) tag)))

;; ---- roots -----------------------------------------------------------------

(def $core-host-root
  (let ((r (make-array 3)))
    (aset r 0 $core-root-tag)
    (aset r 1 'host)
    r))

(defun core-make-root ()
  "A fresh root with its own global cells, sharing nothing with the host."
  (let ((r (make-array 3)))
    (aset r 0 $core-root-tag)
    (aset r 1 'own)
    (aset r 2 (make-hash-table))
    r))

(defun $core-unbound (sym)
  (error (string-concat "unbound variable: " (princ-to-string sym))))

(defun $core-root-ref (root sym)
  (if (eq (aref root 1) 'host)
      (eval sym $core-genv)
      (let ((cell (gethash (aref root 2) sym)))
        (if cell (car cell) ($core-unbound sym)))))

(defun $core-root-set (root sym v)
  (if (eq (aref root 1) 'host)
      (set sym v)
      (sethash (aref root 2) sym (list v)))
  v)

(defun $core-root-bound-p (root sym)
  (if (eq (aref root 1) 'host)
      (boundp sym)
      (if (gethash (aref root 2) sym) t nil)))

;; ---- frames ----------------------------------------------------------------

(defun $core-make-frame (names vals)
  "A frame binding NAMES (a list) to the array VALS."
  (let ((f (make-array 3)))
    (aset f 0 $core-frame-tag)
    (aset f 1 names)
    (aset f 2 vals)
    f))

(defun $core-frame-index (frame name)
  "The LAST slot of FRAME named NAME, or NIL."
  (let ((i 0) (found nil) (ns (aref frame 1)))
    (while (consp ns)
      (if (eq (car ns) name) (setq found i) nil)
      (setq i (+ i 1))
      (setq ns (cdr ns)))
    found))

(defun core-frame-define! (frame name v)
  "Bind NAME to V in FRAME: assign the existing slot, else grow the frame by one."
  (let ((i ($core-frame-index frame name)))
    (if i
        (aset (aref frame 2) i v)
        (let* ((old (aref frame 2))
               (n (array-length* old))
               (new (make-array (+ n 1)))
               (k 0))
          (while (< k n)
            (aset new k (aref old k))
            (setq k (+ k 1)))
          (aset new n v)
          (aset frame 1 (append (aref frame 1) (list name)))
          (aset frame 2 new)))
    v))

;; ---- environments ----------------------------------------------------------

(defun $core-make-env (frame parent root)
  (let ((e (make-array 4)))
    (aset e 0 $core-env-tag)
    (aset e 1 frame)
    (aset e 2 parent)
    (aset e 3 root)
    e))

(defun core-top-env (root)
  "The env at the top of ROOT: no frame, so name lookup and definition reach the root."
  ($core-make-env nil nil root))

(defun core-env-root (env) (aref env 3))

(defun $core-push (env names vals)
  ($core-make-env ($core-make-frame names vals) env (aref env 3)))

(defun $core-env-up (env depth)
  (let ((e env))
    (while (> depth 0)
      (setq e (aref e 2))
      (setq depth (- depth 1)))
    e))

(defun core-env-lookup (env name)
  "The value of NAME: the innermost frame binding it, else the root's global cell."
  (let ((e env) (found nil) (v nil))
    (while (and e (not found))
      (let ((i (if (aref e 1) ($core-frame-index (aref e 1) name) nil)))
        (if i
            (progn (setq found t) (setq v (aref (aref (aref e 1) 2) i)))
            (setq e (aref e 2)))))
    (if found v ($core-root-ref (aref env 3) name))))

(defun core-env-define! (env name v)
  "Bind NAME in the innermost frame of ENV (growing it); at the top of a root, the global cell."
  (if (aref env 1)
      (core-frame-define! (aref env 1) name v)
      ($core-root-set (aref env 3) name v)))

;; ---- closures --------------------------------------------------------------

(defun $core-params-shape (params)
  "(NFIXED . RESTP) of a Core parameter list."
  (let ((n 0))
    (while (consp params)
      (setq n (+ n 1))
      (setq params (cdr params)))
    (cons n (if params t nil))))

(defun $core-param-names (params)
  "The frame names of a Core parameter list: fixed parameters, then the rest."
  (let ((out nil))
    (while (consp params)
      (setq out (cons (car params) out))
      (setq params (cdr params)))
    (reverse (if params (cons params out) out))))

(defun $core-arity-error (nfixed restp got)
  (error (string-concat "lambda: expected "
                        (if restp "at least " "")
                        (princ-to-string nfixed)
                        (if (= nfixed 1) " argument, got " " arguments, got ")
                        (princ-to-string got))))

(defun $core-bind-args (params args)
  "The frame values a call with ARGS makes: fixed parameters, then the rest list."
  (let* ((shape ($core-params-shape params))
         (nfixed (car shape))
         (restp (cdr shape))
         (got (length args))
         (vals (make-array (if restp (+ nfixed 1) nfixed)))
         (i 0))
    (if (or (< got nfixed) (and (not restp) (> got nfixed)))
        ($core-arity-error nfixed restp got)
        nil)
    (while (< i nfixed)
      (aset vals i (car args))
      (setq args (cdr args))
      (setq i (+ i 1)))
    (if restp (aset vals nfixed args) nil)
    vals))

(defun $core-call-closure (data args)
  (let ((params (aref data 0)))
    ($core-ev (aref data 1)
              ($core-push (aref data 2) ($core-param-names params)
                          ($core-bind-args params args)))))

(defun $core-make-closure (params body env)
  "A host lambda that runs the Core closure (PARAMS BODY ENV), registered in $CORE-CLOSURES."
  (let ((data (make-array 3)))
    (aset data 0 params)
    (aset data 1 body)
    (aset data 2 env)
    (setq $core-closure-count (+ $core-closure-count 1))
    (let* ((id $core-closure-count)
           (f (lambda (&rest args) id ($core-call-closure data args))))
      (sethash $core-closures f data)
      f)))

(defun core-closure-p (x)
  "True iff X is a Core closure made by CORE-EVAL (not any other host lambda)."
  (if (and x (functionp x) (gethash $core-closures x)) t nil))

(defun core-closure-function (c)
  "C itself: a Core closure already is a host function (kept for callers of the old bridge)."
  c)

(defun $core-unwrapped-p (v)
  "True iff V is an unwrapped applicative."
  (and v (functionp v) (starts-with-p (prin1-to-string v) "<unwrapped ")))

(defun $core-operative-p (v)
  "True iff V is an operative: a macro, a fexpr or a vau value (they print as
<macro>, <fexpr>, <vau>).  The host has no predicate for the last two."
  (and v
       (or (macrop v)
           (and (functionp v)
                (let ((p (prin1-to-string v)))
                  (or (equal p "<fexpr>") (equal p "<vau>")))))))

;; ---- operatives (R3, #909) --------------------------------------------------

(def $core-operatives (make-hash-table))
(def $core-operative-count 0)
;; the environment of the Core call that is running a host function, for a Core
;; operative that the host function calls; nil when no such call is running
(defdynamic *core-caller* nil)

(defun $core-make-operative (o e body env)
  "A host vau value standing for the Core operative (vau (O E) BODY) over ENV."
  (setq $core-operative-count (+ $core-operative-count 1))
  (let* ((data (make-array 4))
         ;; the id makes each host vau distinct: host values compare structurally
         (v (eval (list '$vau (list '$o (if (eq e '#ignore) e '$e)) (list 'quote $core-operative-count)
                        (list '$core-host-call-operative $core-operative-count '$o))
                  $core-genv)))
    (aset data 0 o)
    (aset data 1 e)
    (aset data 2 body)
    (aset data 3 env)
    (sethash $core-operatives v data)
    ;; by its id too, for the host body: an id is no function, so it is never
    ;; taken for an operative
    (sethash $core-operatives $core-operative-count data)
    v))

(defun $core-host-call-operative (id ops)
  "A host function calls the Core operative numbered ID with the values OPS."
  (if *core-caller*
      ($core-call-operative (gethash $core-operatives id) ops *core-caller*)
      (error "core-eval: unsupported term (a Core operative called by host code)")))

(defun core-operative-p (x)
  "True iff X is an operative made by CORE-EVAL's `vau` (not a host macro, fexpr or vau)."
  (if (and x (functionp x) (gethash $core-operatives x)) t nil))

(defun $core-call-operative (data ops env)
  (let ((vals (make-array 2)))
    (aset vals 0 ops)
    (aset vals 1 (if (eq (aref data 1) '#ignore) nil env))
    ($core-ev (aref data 2)
              ($core-push (aref data 3) ($core-vau-names (aref data 0) (aref data 1)) vals))))

;; ---- the environment primitives (R3, #909) ----------------------------------

(defun core-env-p (x) ($core-tagged-p x $core-env-tag))

(def $core-fn-eq (eval 'eq $core-genv))
(def $core-fn-atom (eval 'atom $core-genv))
(def $core-fn-null (eval 'null $core-genv))
(def $core-fn-cons (eval 'cons $core-genv))
(def $core-fn-list (eval 'list $core-genv))
(def $core-fn-eval (eval 'eval $core-genv))
(def $core-fn-the-environment (eval 'the-environment $core-genv))
(def $core-fn-make-environment (eval 'make-environment $core-genv))
;; the host has no environment-lookup / environment-define: these two stand for
;; the primitives in the cells of a world, and are recognised, never called
(def $core-fn-environment-lookup
  (lambda (&rest args) args (error "core-eval: environment-lookup is a Core primitive")))
(def $core-fn-environment-define
  (lambda (&rest args) args args (error "core-eval: environment-define is a Core primitive")))

(defun $core-env-prim-kind (f)
  (and f (functionp f)
       (cond ((eq f $core-fn-eval) 'eval)
             ((eq f $core-fn-the-environment) 'the-environment)
             ((eq f $core-fn-make-environment) 'make-environment)
             ((eq f $core-fn-environment-lookup) 'environment-lookup)
             ((eq f $core-fn-environment-define) 'environment-define)
             (t nil))))

;; the D3 primitives and T: what a world made by `(make-environment)` holds
(def $core-world-prims
  (mapcar (lambda (s) (cons s (eval s $core-genv)))
          '(cons car cdr eq atom null + - * < = error eval the-environment make-environment
            set-flag clear-flag flag-set-p clear-all-flags)))

(defun $core-make-world ()
  "A fresh root holding the D3 primitives and T and nothing of the host's world."
  (let ((r (core-make-root)))
    (dolist (b $core-world-prims)
      (sethash (aref r 2) (car b) (list (cdr b))))
    (sethash (aref r 2) 'environment-lookup (list $core-fn-environment-lookup))
    (sethash (aref r 2) 'environment-define (list $core-fn-environment-define))
    (sethash (aref r 2) 't (list t))
    r))

(defun $core-err-val (v)
  (let ((p (prin1-to-string v)))
    (if (> (length p) 60) (string-concat (substring p 0 57) "...") p)))

(defun $core-env-prim (kind args env)
  "Apply the environment primitive KIND to the evaluated ARGS, called from ENV."
  (let ((n (length args)))
    (cond ((eq kind 'eval)
           (cond ((= n 1) ($core-eval-form (car args) env))
                 ((= n 2)
                  (unless (core-env-p (cadr args))
                    (error (string-concat "EVAL: second argument must be an environment, got "
                                          ($core-err-val (cadr args)))))
                  ($core-eval-form (car args) (cadr args)))
                 (t (error "eval takes 1 or 2 arguments"))))
          ((eq kind 'the-environment)
           (if (= n 0) env (error "the-environment takes no arguments")))
          ((eq kind 'make-environment)
           (cond ((= n 0) (core-top-env ($core-make-world)))
                 ((= n 1)
                  (unless (core-env-p (car args))
                    (error (string-concat "MAKE-ENVIRONMENT: argument must be an environment, got "
                                          ($core-err-val (car args)))))
                  ($core-push (car args) nil (make-array 0)))
                 (t (error "make-environment takes 0 or 1 arguments"))))
          ((eq kind 'environment-lookup)
           (cond ((not (= n 2)) (error "environment-lookup requires exactly 2 arguments"))
                 ((not (and (car args) (symbolp (car args))))
                  (error (string-concat "ENVIRONMENT-LOOKUP: expected a symbol, got "
                                        ($core-err-val (car args)))))
                 ((not (core-env-p (cadr args)))
                  (error (string-concat "ENVIRONMENT-LOOKUP: expected an environment, got "
                                        ($core-err-val (cadr args)))))
                 (t (core-env-lookup (cadr args) (car args)))))
          (t ; environment-define
           (cond ((not (= n 3)) (error "environment-define requires exactly 3 arguments"))
                 ((not (and (car args) (symbolp (car args))))
                  (error (string-concat "ENVIRONMENT-DEFINE: expected a symbol, got "
                                        ($core-err-val (car args)))))
                 ((not (core-env-p (car (cddr args))))
                  (error (string-concat "ENVIRONMENT-DEFINE: expected an environment, got "
                                        ($core-err-val (car (cddr args))))))
                 (t (core-env-define! (car (cddr args)) (car args) (cadr args))
                    (car args)))))))

(defun $core-apply-in (f args env)
  "Apply F to ARGS called from ENV: the environment primitives see ENV, a
Core operative receives the values as its operands and ENV as its environment
(#776), anything else is CORE-APPLY."
  (let ((k ($core-env-prim-kind f)))
    (cond (k ($core-env-prim k args env))
          ((core-operative-p f)
           ($core-call-operative (gethash $core-operatives f) args env))
          ((core-closure-p f) (core-apply f args))
          (t (let ((*core-caller* env)) (core-apply f args))))))

;; A host function must not see what is not a host value: an environment is a
;; tagged host array (`arrayp`, `length` and the printer would answer for the
;; array), and an environment primitive handed to a host higher-order function
;; (`funcall`, `mapcar`) would run in the host's environment.  Both are refused
;; explicitly.  Core closures and the functions that neither call nor inspect
;; what they are given (eq atom null cons list) and the environment primitives
;; pass unchecked.  `car` and `cdr` only select a component: they get the SHALLOW check (an environment as the argument itself),
;; so a loop over a long list stays linear (arithmetic prints a non-number in its
;; error, so it gets the deep scan, which is O(1) on a number); what they return is checked at its
;; next host call.  Every other host function gets the DEEP scan.
(defun $core-host-fn-ok-p (f)
  (or (core-closure-p f)
      (and ($core-env-prim-kind f) t)
      (eq f $core-fn-eq) (eq f $core-fn-atom) (eq f $core-fn-null) (eq f $core-fn-cons) (eq f $core-fn-list)))

;; The host higher-order functions that call a function designator: a symbol
;; naming an environment primitive given to one of them runs the primitive in the
;; host's environment.
(def $core-hof-names
  '(funcall apply mapcar mapc mapcan maplist mapl mapcon reduce filter remove-if
    remove-if-not find-if position-if some every sort member-if count-if))
(def $core-hofs
  (let ((out nil))
    (dolist (n $core-hof-names)
      (if (and (boundp n) (functionp (eval n $core-genv)))
          (setq out (cons (eval n $core-genv) out))
          nil))
    out))

(defun $core-hof-p (f)
  (let ((found nil))
    (dolist (h $core-hofs) (if (eq h f) (setq found t) nil))
    found))

(defun $core-env-prim-symbol-p (x)
  (or (eq x 'eval) (eq x 'the-environment) (eq x 'make-environment)))

(def $core-scan-budget 200000)

(def $core-shallow-names '(car cdr))
(def $core-shallow-fns
  (let ((out nil))
    (dolist (n $core-shallow-names)
      (if (and (boundp n) (functionp (eval n $core-genv)))
          (setq out (cons (eval n $core-genv) out))
          nil))
    out))

(defun $core-shallow-fn-p (f)
  (let ((found nil))
    (dolist (h $core-shallow-fns) (if (eq h f) (setq found t) nil))
    found))

(defun $core-leaks-p (x hof)
  "True iff the value X is, or holds in a car or cdr, an environment or an
environment primitive, or (HOF true: F calls function designators) one of the
symbols EVAL, THE-ENVIRONMENT, MAKE-ENVIRONMENT.  A walk of at most
$CORE-SCAN-BUDGET cells: cyclic or huge data that exhausts it counts as a leak
(an explicit refusal, never a wrong answer)."
  (let ((stack (list x)) (budget $core-scan-budget) (leak nil))
    (while (and stack (not leak))
      (let ((v (car stack)))
        (setq stack (cdr stack))
        (setq budget (- budget 1))
        (cond ((< budget 0) (setq leak t))
              ((or (core-env-p v) ($core-env-prim-kind v)) (setq leak t))
              ((and hof ($core-env-prim-symbol-p v)) (setq leak t))
              ((consp v) (setq stack (cons (car v) (cons (cdr v) stack)))))))
    leak))

(defun $core-check-host-args (f args)
  (unless ($core-host-fn-ok-p f)
    (let ((shallow ($core-shallow-fn-p f))
          (hof ($core-hof-p f)))
      (dolist (a args)
        (when (if shallow
                  (or (core-env-p a) ($core-env-prim-kind a))
                  ($core-leaks-p a hof))
          (error (string-concat "core-eval: unsupported term (an environment or an environment "
                                "primitive passed to a host function)")))))))

(defun core-apply (f args)
  "Apply F, a function (a Core closure is one), to the list ARGS.  A macro or
a value that is no function is `Not a function`, with the host's own message;
a host fexpr or vau is outside the Core subset."
  (cond ((macrop f) (funcall f))
        (($core-operative-p f)
         (error "core-eval: unsupported term (application of a host fexpr or vau)"))
        ((functionp f) ($core-check-host-args f args) (apply f args))
        ((and f (symbolp f))
         (error (string-concat "Not a function: the symbol " (prin1-to-string f)
                               (if (boundp f)
                                   (string-concat " (pass the function it names with #'"
                                                  (prin1-to-string f) ")")
                                   ""))))
        (t (error (string-concat "Not a function: " (prin1-to-string f))))))

;; ---- the evaluator ---------------------------------------------------------

(defun $core-ev-list (terms env)
  "The values of TERMS, evaluated left to right in ENV."
  (let ((out nil))
    (while (consp terms)
      (setq out (cons ($core-ev (car terms) env) out))
      (setq terms (cdr terms)))
    (reverse out)))

(defun $core-ev-seq (terms env)
  ;; the last term is in tail position: a host tail call
  (while (consp (cdr terms))
    ($core-ev (car terms) env)
    (setq terms (cdr terms)))
  (if (consp terms) ($core-ev (car terms) env) nil))

(defun $core-ev-set (var v env)
  (if (eq (car var) 'lex)
      (aset (aref (aref ($core-env-up env (cadr var)) 1) 2) (car (cddr var)) v)
      ($core-root-set (aref env 3) (cadr var) v))
  v)

;; The names a frame chain binds, innermost first: the SCOPE the elaborator
;; resolves against, so a surface form can be elaborated "in" a run-time env.
(defun $core-env-scope (env)
  (let ((scope nil) (e env))
    (while e
      (if (aref e 1) (setq scope (cons (aref (aref e 1) 1) scope)) nil)
      (setq e (aref e 2)))
    (reverse scope)))

(defun $core-eval-form (form env)
  "Evaluate the surface FORM, given as data, in ENV (Eval.lean `formTerm`):
elaborate it against the names ENV binds, then run the Core term in ENV."
  (let ((saved $elab-pending) (saved-nm $elab-no-macros)
        (saved-macros $elab-pending-macros) (tm nil))
    (setq $elab-pending nil)
    (setq $elab-pending-macros nil)
    (setq $elab-no-macros (eq (aref (aref env 3) 1) 'own))
    (unwind-protect (setq tm ($elab form ($core-env-scope env)))
      (setq $elab-pending saved)
      (setq $elab-pending-macros saved-macros)
      (setq $elab-no-macros saved-nm))
    ($core-ev tm env)))

(defun $core-eval-forms (forms env)
  (let ((out nil))
    (while (consp forms)
      (setq out (cons ($core-eval-form (car forms) env) out))
      (setq forms (cdr forms)))
    (reverse out)))

(defun $core-ev (tm env)
  (let ((h (car tm)))
    (cond ((eq h 'quote) (cadr tm))
          ((eq h 'lex)
           (aref (aref (aref ($core-env-up env (cadr tm)) 1) 2) (car (cddr tm))))
          ((or (eq h 'global) (eq h 'dyn)) ($core-root-ref (aref env 3) (cadr tm)))
          ((eq h 'if)
           (if ($core-ev (cadr tm) env)
               ($core-ev (car (cddr tm)) env)
               ($core-ev (cadr (cddr tm)) env)))
          ((eq h 'seq) ($core-ev-seq (cdr tm) env))
          ((eq h 'set!) ($core-ev-set (cadr tm) ($core-ev (car (cddr tm)) env) env))
          ((eq h 'lambda) ($core-make-closure (cadr tm) (car (cddr tm)) env))
          ((eq h 'app)
           (let* ((f ($core-ev (cadr tm) env))
                  (args ($core-ev-list (cddr tm) env)))
             ;; a Core closure is entered directly, so that a call in tail
             ;; position is a host tail call and a loop runs in constant stack
             (if (core-closure-p f)
                 ($core-call-closure (gethash $core-closures f) args)
                 ($core-apply-in f args env))))
          ((eq h 'vau)
           ($core-make-operative (car (cadr tm)) (cadr (cadr tm)) (car (cddr tm)) env))
          ((eq h 'opapp)
           (let ((f ($core-ev (cadr tm) env)))
             (if (core-operative-p f)
                 ($core-call-operative (gethash $core-operatives f) (cddr tm) env)
                 (error (string-concat "core error: opapp operator is not an operative: "
                                       ($core-err-val f))))))
          ((eq h 'dispatch)
           ;; the operator's value decides, as at run time in the reference: a
           ;; Core operative gets the operand data (the site's own list), anything
           ;; else is applied to the operands, each evaluated as the form it is,
           ;; left to right
           (let ((f ($core-ev (cadr tm) env)))
             (cond ((core-operative-p f)
                    ($core-call-operative (gethash $core-operatives f) (cddr tm) env))
                   ;; (unwrap G): G applied to the operands as they are (#776)
                   (($core-unwrapped-p f) ($core-apply-in (wrap f) (cddr tm) env))
                   (($core-operative-p f)
                    (error "core-eval: unsupported term (dispatch of a host macro, fexpr or vau)"))
                   ((core-closure-p f)
                    ($core-call-closure (gethash $core-closures f)
                                        ($core-eval-forms (cddr tm) env)))
                   (t ($core-apply-in f ($core-eval-forms (cddr tm) env) env)))))
          ((eq h 'prim)
           (let ((args ($core-ev-list (cddr tm) env)))
             (if (member (cadr tm) '(eval the-environment make-environment
                                     environment-lookup environment-define))
                 ($core-env-prim (cadr tm) args env)
                 (let ((f (eval (cadr tm) $core-genv)))
                   ($core-check-host-args f args)
                   (apply f args)))))
          ((eq h 'let)
           (let* ((binds (cadr tm))
                  (vals (make-array (length binds)))
                  (i 0))
             (dolist (b binds)
               (aset vals i ($core-ev (cadr b) env))
               (setq i (+ i 1)))
             ($core-ev (car (cddr tm)) ($core-push env (mapcar #'car binds) vals))))
          ((eq h 'letrec)
           (let* ((binds (cadr tm))
                  (env2 ($core-push env (mapcar #'car binds) (make-array (length binds))))
                  (i 0))
             (dolist (b binds)
               ;; re-read the array: a frame that grows swaps it
               (let ((v ($core-ev (cadr b) env2)))
                 (aset (aref (aref env2 1) 2) i v))
               (setq i (+ i 1)))
             ($core-ev (car (cddr tm)) env2)))
          ;; R2 (#908): non-local exits, dynamic binding, handlers, fences
          ((eq h 'catch)
           (let ((tag ($core-ev (cadr tm) env)))
             (catch tag ($core-ev (car (cddr tm)) env))))
          ((eq h 'throw)
           (let* ((tag ($core-ev (cadr tm) env))
                  (v ($core-ev (car (cddr tm)) env)))
             (throw tag v)))
          ((eq h 'unwind-protect)
           ;; the cleanup's value, error or throw never replaces the body's outcome
           (unwind-protect ($core-ev (cadr tm) env)
             ($core-ev (car (cddr tm)) env)))
          ((eq h 'dynbind) ($core-ev-dynbind (cadr tm) (car (cddr tm)) env))
          ((eq h 'handle) ($core-ev-handle (cadr tm) (car (cddr tm)) env))
          ((eq h 'fence)
           (let ((caps (cadr tm)))
             (with-capabilities caps ($core-ev (car (cddr tm)) env))))
          (t (error "core-eval: unsupported term")))))

;; (handle BODY ((CLASS X H)...)): an error out of BODY is handled by the FIRST
;; clause of class ERROR (D8; a clause of another class never matches): H runs,
;; non-tail, in a fresh frame (X = the condition) whose parent is ENV.  A throw
;; is not a condition and passes through; with no ERROR clause so does an error.
(defun $core-handler-for (clauses)
  (let ((found nil))
    (while (and (consp clauses) (null found))
      (if (eq (car (car clauses)) 'error) (setq found (car clauses)) nil)
      (setq clauses (cdr clauses)))
    found))

(defun $core-ev-handle (body clauses env)
  (let ((clause ($core-handler-for clauses)))
    (if clause
        (handler-case ($core-ev body env)
          (error (c)
            ;; core-eval's own refusals are not conditions of the program run:
            ;; they pass every handle, never become the handler's value
            (if (or (starts-with-p (error-message c) "core-eval: unsupported term")
                    (starts-with-p (error-message c) "elaborate:"))
                (error (error-message c))
                nil)
            (let ((vals (make-array 1)))
              (aset vals 0 c)
              ($core-ev (car (cddr clause))
                        ($core-push env (list (cadr clause)) vals)))))
        ($core-ev body env))))

;; (dynbind (((dyn S) INIT)...) BODY): every INIT runs first, in order, in ENV;
;; then the cells are written in order, BODY runs, and each cell gets its saved
;; contents back (a cell with none has none again) however BODY exits, last
;; binding first; an assignment to the cell inside BODY is undone too.
;; In the host root a symbol the host knows as dynamic gets the host's own
;; shallow binding; any other bound cell is saved, written and restored; an
;; unbound one cannot be made unbound again, so it is unsupported, never a
;; silent lexical binding.
(defun $core-ev-dynbind (binds body env)
  (let ((syms (mapcar (lambda (b) (cadr (car b))) binds))
        (vals ($core-ev-list (mapcar #'cadr binds) env))
        (root (aref env 3)))
    (if (eq (aref root 1) 'host)
        ($core-dynbind-host syms vals (lambda () ($core-ev body env)))
        ($core-dynbind-own root syms vals (lambda () ($core-ev body env))))))

(defun $core-dynbind-host (syms vals thunk)
  (cond ((null syms) (funcall thunk))
        (($elab-probe-dynamic-p (car syms))
         (eval (list 'let (list (list (car syms) (list 'quote (car vals))))
                     (list 'funcall (list 'quote
                                          (lambda ()
                                            ($core-dynbind-host (cdr syms) (cdr vals) thunk)))))
               $core-genv))
        ;; not (yet) dynamic in the host, e.g. made by a `set!` of (dyn S) in
        ;; this very run: Eval.lean's save, write, restore on the one cell
        ((boundp (car syms))
         (let ((old (eval (car syms) $core-genv)))
           (set (car syms) (car vals))
           (unwind-protect ($core-dynbind-host (cdr syms) (cdr vals) thunk)
             (set (car syms) old))))
        (t (error (string-concat "core-eval: unsupported term (dynbind of "
                                 (princ-to-string (car syms))
                                 ", unbound and not known to the host as dynamic)")))))

(defun $core-dynbind-own (root syms vals thunk)
  (if (null syms)
      (funcall thunk)
      (let* ((tab (aref root 2))
             (sym (car syms))
             (old (gethash tab sym)))
        (sethash tab sym (list (car vals)))
        (unwind-protect ($core-dynbind-own root (cdr syms) (cdr vals) thunk)
          (if old (sethash tab sym old) (remhash tab sym))))))

(defun core-eval-in (term env)
  "Evaluate the Core TERM (the pure fragment) in the Core environment ENV."
  (if (core-term-p term)
      ($core-ev term env)
      (error "core-eval: not a Core term")))

(defun core-eval (term)
  "Evaluate the Core TERM (the pure fragment) at the top of the host's global cells."
  (core-eval-in term (core-top-env $core-host-root)))

;;; ---------------------------------------------------------------------------
;;; THE CORE SUBSET (X1, #920; D5 of #889).
;;;
;;; D5: a conformance case is in the Core subset iff its ELABORATED TERM
;;; references no global cell outside D3.  The decision is machine-made.
;;; `(core-subset-reason FORM)` is NIL for a member and otherwise a list naming
;;; why not; `(core-subset-p FORM)` is its boolean.  FORM is a SURFACE form (a
;;; case source is made one by CORE-CASE-FORM).  `(core-term-subset-reason TERM)`
;;; is the term-only half.  A case is excluded when:
;;;
;;;   1. elaboration signals (`elaborate: unsupported form ...`).  That covers
;;;      the computed capability list of `with-capabilities` and the typed
;;;      registry forms `declare-typed`, `defstruct-typed`, `check-type`,
;;;      `jit-optimize`; `defun-typed` and `defun*` elaborate but are noted as
;;;      registry effects and excluded too;
;;;   2. the term has `(global S)`, `(dyn S)` or `(prim S ...)` with S outside D3
;;;      (reads, `set!` targets and binders of `dynbind` alike);
;;;   3. the DATUM RULE.  The operands of `dispatch`/`opapp` and the bodies of
;;;      `quote` are data that run time may read as forms (`eval`; an applicative
;;;      reached by `dispatch` evaluates each operand), and D5 does not look
;;;      inside them.  When the term has `dispatch` or EVAL, every symbol of such
;;;      a datum is a global reference, unless an enclosing lexical binder names
;;;      it (a frame of the term, or a binder inside the datum), and a datum read
;;;      as a form may use only the special forms Lean's `specialTerm`
;;;      translates (quote if progn lambda vau let let* catch throw
;;;      unwind-protect and or cond), and may not let/let*/lambda/vau-bind a
;;;      DYNAMIC symbol (Lean binds lexically).  A macro head is a symbol outside
;;;      D3, so it is caught by the symbol rule.  The blanket reading ("every
;;;      datum symbol is global") would exclude `((lambda (f x) (f x)) car '(1))`;
;;;   4. `the-environment`, `eval` or `vau` lies under a frame the elaborator
;;;      pushes and the host does not: `or`, `cond` with a test-only clause,
;;;      prog, a mixed let (uninterned frame names), or a let* of two bindings or
;;;      more.  `(eq (the-environment) (or nil (the-environment)))` is T in the
;;;      host and NIL in Core.  The same test is applied inside datums;
;;;   5. a let* captures an environment or closure in an init and a LATER binding
;;;      rebinds a name bound before that init (narrow rule; the host shares one
;;;      frame, Core nests).  `(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))`
;;;      is 2 in the host and 1 in Core, Lean and every other Lisp; the benign
;;;      `(let* ((x 1) (x (+ x 10))) x)` stays;
;;;   6. one frame repeats a name and the term can look names up (`eval`,
;;;      `the-environment`, `environment-lookup`, `environment-define`): the host
;;;      takes the last slot, Lean the first;
;;;   7. `(make-environment)` with no argument occurs: Lean and core-eval give a
;;;      world of D3 only, the host every builtin (reason MAKE-ENVIRONMENT-EMPTY).

(def $sub-d3
  '(cons car cdr eq atom null + - * < = eval the-environment make-environment
    environment-lookup environment-define error
    set-flag clear-flag flag-set-p clear-all-flags))

(def $sub-datum-forms
  '(quote if progn lambda vau let let* catch throw unwind-protect and or cond))

(def $sub-env-syms '(the-environment eval vau $vau))
(def $sub-lookup-syms '(eval the-environment environment-lookup environment-define))

;; true while a term holding `dispatch` or EVAL is being walked
(def $sub-datum-mode nil)

(defun $sub-first (fn xs)
  "The first non-NIL value of FN over the proper list XS, else NIL."
  (let ((r nil))
    (while (and (consp xs) (null r))
      (setq r (funcall fn (car xs)))
      (setq xs (cdr xs)))
    r))

;; the binder names of a parameter list: proper, dotted or a bare symbol
(defun $sub-names (p)
  (cond ((null p) nil)
        ((symbolp p) (if ($elab-amp-p p) nil (list p)))
        ((consp p) (append ($sub-names (car p)) ($sub-names (cdr p))))
        (t nil)))

(defun $sub-dup-p (names)
  (if ($elab-dup names) t nil))

;; a global reference S: fine iff D3 names it
(defun $sub-cell (s kind)
  (if (member s $sub-d3) nil (list kind s)))

;; a symbol inside a datum: lexically bound, or a global reference.  A quote
;; body is read as a form too, because EVAL may run it (`(eval '(car x) e)`).
(defun $sub-sym (s bound)
  (cond ((or (null s) (eq s t) ($elab-keyword-p s)) nil)
        ((member s bound) nil)
        ((member s $sub-d3) nil)
        (t (list 'datum-global s))))

(defun $sub-dynamic-binder (names)
  (let ((r nil))
    (dolist (n names)
      (when (and (null r) ($elab-dynamic-p n))
        (setq r (list 'datum-dynamic-binder n))))
    r))

(defun $sub-forms (fs bound under)
  "The datums FS, a list that may be dotted, each read as a form."
  (let ((r nil))
    (while (and (consp fs) (null r))
      (setq r ($sub-form (car fs) bound under))
      (setq fs (cdr fs)))
    (or r (and fs ($sub-form fs bound under)))))

;; The binding list of a datum let/let*: ((NAME INIT)...) or bare NAMEs.
(defun $sub-bind-name (b) (if (consp b) (car b) b))
(defun $sub-bind-init (b) (if (and (consp b) (consp (cdr b))) (cadr b) nil))

(defun $sub-captures-p (f) ($elab-mentions-p f '(lambda vau $vau the-environment)))

;; the datum twin of the let* rule: an init that makes a closure or environment
;; while a later binding rebinds a name that init can see
(defun $sub-star-capture-p (binds bound)
  (let ((r nil) (seen nil) (rest binds))
    (while (consp rest)
      (let* ((b (car rest)) (init ($sub-bind-init b)))
        (when ($sub-captures-p init)
          (dolist (later (cdr rest))
            (let ((n ($sub-bind-name later)))
              (when (or (member n seen) (eq n ($sub-bind-name b)) (member n bound)
                        ($elab-mentions-p init (list n)))
                (setq r t)))))
        (setq seen (cons ($sub-bind-name b) seen))
        (setq rest (cdr rest))))
    r))

(defun $sub-let-form (star args bound under)
  (let* ((binds (car args))
         (names (mapcar #'$sub-bind-name binds))
         (under2 (or under (and star (consp (cdr binds))))))
    (cond (($sub-dynamic-binder names))
          ;; Lean reads a datum name by the FIRST slot of a frame
          ((and (not star) ($sub-dup-p names)) (list 'datum-repeated-name ($elab-dup names)))
          ((and star ($sub-star-capture-p binds bound)) (list 'datum-let*-repeated-name-captured))
          (star
           (let ((b2 bound) (r nil))
             (dolist (b binds)
               (when (null r)
                 (setq r ($sub-form ($sub-bind-init b) b2 under2))
                 (setq b2 (cons ($sub-bind-name b) b2))))
             (or r ($sub-forms (cdr args) b2 under2))))
          (t (or ($sub-first (lambda (b) ($sub-form ($sub-bind-init b) bound under)) binds)
                 ($sub-forms (cdr args) (append names bound) under))))))

(def $sub-has-vau nil)

;; (eval 'D ENV) with ENV syntactically the site's own environment: D is read
;; where its binders are in scope (H2 of the final review of #920).
(defun $sub-own-env-p (e)
  (or (equal e '(the-environment))
      (equal e '(make-environment (the-environment)))))

(defun $sub-eval-here-p (args)
  (and (consp args) (consp (car args)) (eq (car (car args)) 'quote)
       (consp (cdr (car args))) (null (cdr (cdr (car args))))
       (consp (cdr args)) ($sub-own-env-p (cadr args))))

(defun $sub-form (f bound under)
  "A datum F read as a form, in the lexical names BOUND; UNDER when it lies under an elaborator frame."
  (cond ((and under (and f (symbolp f)) (member f $sub-env-syms))
         (list 'env-under-frame f))
        ((and f (symbolp f)) ($sub-sym f bound))
        ((not (consp f)) nil)
        ((and under ($elab-mentions-p f $sub-env-syms))
         (list 'env-under-frame (car f)))
        (t (let ((h (car f)) (args (cdr f)))
             (cond ((not (symbolp h)) ($sub-forms f bound under))
                   ((null h) nil)
                   ((eq h 'quote) ($sub-forms args nil under))
                   ((and (eq h 'eval) ($sub-eval-here-p args))
                    (or ($sub-form (cadr (car args)) bound under)
                        ($sub-forms (cdr args) bound under)))
                   ((member h '(if progn and throw catch unwind-protect))
                    ($sub-forms args bound under))
                   ((eq h 'or) ($sub-forms args bound (or under (consp (cdr args)))))
                   ((eq h 'cond)
                    (let ((under2 (or under
                                      ($sub-first (lambda (c) (and (consp c) (null (cdr c)))) args))))
                      ($sub-first (lambda (c) ($sub-forms c bound under2)) args)))
                   ((eq h 'lambda)
                    (or ($sub-dynamic-binder ($sub-names (car args)))
                        (and ($sub-dup-p ($sub-names (car args)))
                             (list 'datum-repeated-name ($elab-dup ($sub-names (car args)))))
                        ($sub-forms (cdr args) (append ($sub-names (car args)) bound) under)))
                   ((eq h 'vau)
                    (or ($sub-dynamic-binder ($sub-names (car args)))
                        ($sub-forms (cdr args) (append ($sub-names (car args)) bound) t)))
                   ((eq h 'let) ($sub-let-form nil args bound under))
                   ((eq h 'let*) ($sub-let-form t args bound under))
                   ((member h $elab-special-form-names) (list 'datum-special-form h))
                   (t ($sub-forms f bound under)))))))

;; Walk the Core TERM TM; BOUND is the names of its enclosing frames.
(defun $sub-terms (tms bound)
  ($sub-first (lambda (x) ($sub-term x bound)) tms))

(defun $sub-term (tm bound)
  (if (not (consp tm))
      nil
      (let ((h (car tm)))
        (cond ((eq h 'lex) nil)
              ((eq h 'global) ($sub-cell (cadr tm) 'global))
              ((eq h 'dyn) ($sub-cell (cadr tm) 'dyn))
              ((eq h 'quote)
               ;; the derived exit tags ($ELAB-EXIT-MARK KIND [NAME]) are the
               ;; elaborator's own, reserved: no program can read one as a form
               (if (and $sub-datum-mode (not (and (consp (cadr tm))
                                                  (eq (car (cadr tm)) $elab-tag-mark))))
                   ($sub-form (cadr tm) nil nil)
                   nil))
              ((eq h 'lambda)
               ($sub-term (caddr tm) (append ($sub-names (cadr tm)) bound)))
              ((eq h 'vau) ($sub-term (caddr tm) (append (cadr tm) bound)))
              ((eq h 'let)
               (or ($sub-first (lambda (b) ($sub-term (cadr b) bound)) (cadr tm))
                   ($sub-term (caddr tm) (append (mapcar #'car (cadr tm)) bound))))
              ((eq h 'letrec)
               (let ((b2 (append (mapcar #'car (cadr tm)) bound)))
                 (or ($sub-first (lambda (b) ($sub-term (cadr b) b2)) (cadr tm))
                     ($sub-term (caddr tm) b2))))
              ((or (eq h 'dispatch) (eq h 'opapp))
               ;; operand datums keep the binders only when no operative can carry
               ;; them to another scope; (eval 'D (the-environment)) reads D here
               (let ((b (if $sub-has-vau nil bound))
                     (ops (cddr tm)))
                 (or ($sub-term (cadr tm) bound)
                     (if (and (equal (cadr tm) '(global eval)) ($sub-eval-here-p ops))
                         (or ($sub-form (cadr (car ops)) bound nil)
                             ($sub-forms (cdr ops) b nil))
                         ($sub-forms ops b nil)))))
              ((eq h 'dynbind)
               (or ($sub-first (lambda (b) (or ($sub-term (car b) bound)
                                               ($sub-term (cadr b) bound)))
                               (cadr tm))
                   ($sub-term (caddr tm) bound)))
              ((eq h 'handle)
               (or ($sub-term (cadr tm) bound)
                   ($sub-first (lambda (c) ($sub-term (caddr c) (cons (cadr c) bound)))
                               (caddr tm))))
              ((eq h 'fence) ($sub-term (caddr tm) bound))
              ((eq h 'prim)
               (or (if (member (cadr tm) $sub-d3) nil (list 'prim (cadr tm)))
                   ($sub-terms (cddr tm) bound)))
              ;; app if set! seq catch throw unwind-protect: every operand a term
              (t ($sub-terms (cdr tm) bound))))))

;; Frames the elaborator pushes for itself carry an UNINTERNED name.
(defun $sub-uninterned-p (n)
  (and n (symbolp n) (not (eq (intern (princ-to-string n)) n))))

;; The frame checks 4 (uninterned frame) and 6 (repeated name) over a whole term,
;; quote bodies included (over-exclusion is safe).
(defun $sub-frames (tm)
  (cond ((not (consp tm)) nil)
        (t (let* ((h (car tm))
                  (names (cond ((and (member h '(let letrec)) (consp (cdr tm)) (listp (cadr tm)))
                                (mapcar (lambda (b) (if (consp b) (car b) nil)) (cadr tm)))
                               ((and (eq h 'lambda) (consp (cdr tm))) ($sub-names (cadr tm)))
                               ((and (eq h 'vau) (consp (cdr tm)) (listp (cadr tm))) (cadr tm))
                               (t nil))))
             (cond ((and names
                         (member h '(let letrec))
                         (let ((u nil)) (dolist (n names) (when ($sub-uninterned-p n) (setq u t))) u)
                         ($elab-mentions-p tm $sub-env-syms))
                    (list 'env-under-frame h))
                   ((and names ($sub-dup-p names)
                         (or $sub-datum-mode ($elab-mentions-p tm $sub-lookup-syms)))
                    (list 'repeated-name-lookup ($elab-dup names)))
                   (t (or ($sub-frames (car tm)) ($sub-frames (cdr tm)))))))))

;; `(make-environment)` with no argument: Lean and core-eval give a world of D3
;; only, the host every builtin (R3 finding 2, #920).
(defun $sub-empty-world-p (x)
  (cond ((consp x) (or (and (eq (car x) 'make-environment) (null (cdr x)))
                       ($sub-empty-world-p (car x)) ($sub-empty-world-p (cdr x))))
        (t nil)))

(defun core-term-subset-reason (tm)
  "NIL iff the Core term TM is in the Core subset (D5 and the datum rule), else a list naming why not."
  (setq $sub-datum-mode (if ($elab-mentions-p tm '(dispatch eval)) t nil))
  (setq $sub-has-vau (if ($elab-mentions-p tm '(vau $vau)) t nil))
  (or ($sub-term tm nil) ($sub-frames tm)
      (and ($sub-empty-world-p tm) (list 'make-environment-empty))))

;; H1 of the final review: an operative hands out its caller's environment, so
;; a term with any environment construct and any elaborator frame is excluded
;; wherever they lie.
(defun $sub-uninterned-frame-p (x)
  (cond ((not (consp x)) nil)
        ((and (member (car x) '(let letrec)) (consp (cdr x)) (listp (cadr x))
              (let ((u nil))
                (dolist (b (cadr x)) (when (and (consp b) ($sub-uninterned-p (car b))) (setq u t)))
                u))
         t)
        (t (or ($sub-uninterned-frame-p (car x)) ($sub-uninterned-frame-p (cdr x))))))

(defun core-subset-reason (form)
  "NIL iff the surface FORM is in the Core subset, else a list naming why not."
  (handler-case
      (let* ((tm (elaborate form))
             (hz $elab-last-hazards)
             (hard (let ((r nil))
                     (dolist (h hz) (unless (eq h 'multi-let*) (setq r h)))
                     r)))
        (or (and hard (list 'hazard hard))
            (core-term-subset-reason tm)
            (and ($elab-mentions-p tm '(vau $vau the-environment eval))
                 (or (member 'multi-let* hz) ($sub-uninterned-frame-p tm))
                 (list 'env-construct-with-frame))))
    (error (c) (list 'elaborate (error-message c)))))

(defun core-subset-p (form)
  "True iff the surface FORM is in the Core subset (see CORE-SUBSET-REASON)."
  (null (core-subset-reason form)))

(defun core-case-form (source)
  "The one surface form a conformance case SOURCE (all its top-level forms, in order) stands for."
  (cons 'progn (read-string source)))

;; ---- the corpus emitter ------------------------------------------------------

;; Uninterned names make the printed term depend on the gensym counter.  The
;; emitted text renames each to $T1, $T2, ... in order of first appearance, so it
;; is the same on every run.  (The table is a global, which keeps the walk simple.)
(def $sub-renames nil)
(def $sub-rename-root nil)

(defun $sub-rename (x)
  (cond ((consp x) (cons ($sub-rename (car x)) ($sub-rename (cdr x))))
        (($sub-uninterned-p x)
         (let ((hit (assoc x $sub-renames)))
           (if hit
               (cdr hit)
               (let* ((n (princ-to-string (+ 1 (length $sub-renames))))
                      (suffix "")
                      (new (intern (concat "$T" n))))
                 ;; never take a name the term already uses
                 (while ($elab-mentions-p $sub-rename-root (list new))
                   (setq suffix (concat suffix "_"))
                   (setq new (intern (concat "$T" n suffix))))
                 (setq $sub-renames (append $sub-renames (list (cons x new))))
                 new))))
        (t x)))

(defun core-normalize-term (tm)
  "TM with its uninterned symbols renamed deterministically."
  (setq $sub-renames nil)
  (setq $sub-rename-root tm)
  ($sub-rename tm))

(defun $sub-file-stem (id)
  (string-replace id "/" "__"))

(defun core-corpus-cases (dir)
  "The (ID SOURCE EXPECT) of every runnable case under DIR, in file then case order; 99-* files are skipped."
  (let ((out nil))
    (dolist (f (sort (directory-files dir) #'string<))
      (when (and (ends-with-p f ".lisp") (not (starts-with-p f "99-")))
        (dolist (c (read-string (read-file (concat dir "/" f))))
          (setq out (cons (list (cadr c) (cadddr c) (car (cddddr c))) out)))))
    (reverse out)))

(defun core-corpus-select (dir)
  "((ID TERM EXPECT)...) for the cases of DIR in the Core subset, and the list of (ID REASON) of the others."
  (let ((in nil) (out nil))
    (dolist (c (core-corpus-cases dir))
      (let* ((form (handler-case (core-case-form (cadr c)) (error (e) nil)))
             (why (if form (core-subset-reason form) (list 'reader "unreadable source"))))
        (if why
            (setq out (cons (list (car c) why) out))
            (setq in (cons (list (car c)
                                 (core-normalize-term (elaborate form))
                                 (caddr c))
                           in)))))
    (list (reverse in) (reverse out))))

(defun core-corpus-emit (dir out)
  "Write each Core-subset case of DIR to OUT as STEM.core (the term) and STEM.expect, plus MANIFEST (ID TAB STEM) and EXCLUDED (ID TAB reason). Returns (SUBSET . TOTAL)."
  (let* ((sel (core-corpus-select dir))
         (in (car sel))
         (ex (cadr sel))
         (manifest "") (excluded "") (seen nil))
    (unless (directory-p out) (create-directory out))
    ;; drop the output of an earlier run
    (dolist (f (directory-files out))
      (when (or (ends-with-p f ".core") (ends-with-p f ".expect"))
        (delete-file (concat out "/" f))))
    (dolist (c in)
      (let ((stem ($sub-file-stem (car c))))
        (when (member stem seen)
          (error (concat "core-corpus-emit: two case ids share the file stem " stem)))
        (setq seen (cons stem seen))
        (write-file (concat out "/" stem ".core") (concat (prin1-to-string (cadr c)) "\n"))
        (write-file (concat out "/" stem ".expect") (concat (caddr c) "\n"))
        (setq manifest (concat manifest (car c) "\t" stem "\n"))))
    (dolist (c ex)
      (setq excluded (concat excluded (car c) "\t" (prin1-to-string (cadr c)) "\n")))
    (write-file (concat out "/MANIFEST") manifest)
    (write-file (concat out "/EXCLUDED") excluded)
    (cons (length in) (+ (length in) (length ex)))))

(provide 'elaborate)
