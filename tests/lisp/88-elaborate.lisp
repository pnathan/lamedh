;; Lisp-level coverage for the elaborator scaffold (lib/48-elaborate.lisp,
;; #893): CORE-TERM-P, the well-formedness predicate over the D4 Core term
;; syntax read by lean/Lamedh/Term.lean `Term.ofDatum`, and ELABORATE (E1).

(defun $core-all-accepted (terms)
  (let ((bad nil))
    (dolist (tm terms) (if (core-term-p tm) nil (setq bad (cons tm bad))))
    bad))

(defun $core-all-rejected (terms)
  (let ((bad nil))
    (dolist (tm terms) (if (core-term-p tm) (setq bad (cons tm bad)) nil))
    bad))

(deftest core-term-p-accepts-well-formed-terms
  (assert-nil ($core-all-accepted
    '((quote 1)
      (quote nil)
      (quote (a "s" (1 . 2)))
      (lex 0 0)
      (lex 3 12)
      (global car)
      (dyn *x*)
      (lambda () (quote 1))
      (lambda (x y) (lex 0 1))
      (lambda (x . rest) (lex 0 0))
      (lambda (x y) (app (global +) (lex 0 0) (lex 0 1)))
      (vau (o e) (lex 0 0))
      (vau (args env) (quote 1))
      (lambda x (lex 0 0))
      (lambda nil (quote 1))
      (app (global car) (quote (1 2)))
      (app (lex 0 0))
      (opapp (global quote-like) a (b c) 1)
      (opapp (lex 0 0))
      (dispatch (global f) x "y")
      (if (quote 1) (quote 2) (quote 3))
      (let () (quote 1))
      (let ((x (quote 1)) (y (lex 0 0))) (lex 0 1))
      (letrec ((f (lambda (n) (app (lex 1 0) (lex 0 0))))) (lex 0 0))
      (set! (lex 0 0) (quote 5))
      (set! (global g) (quote 5))
      (set! (dyn *d*) (quote 5))
      (seq (quote 1))
      (seq (quote 1) (quote 2) (lex 0 0))
      (dynbind (((dyn *x*) (quote 1))) (dyn *x*))
      (dynbind (((dyn *a*) (quote 1)) ((dyn *b*) (lex 0 0))) (quote 1))
      (dynbind () (quote 1))
      (catch (quote tag) (quote 1))
      (throw (quote tag) (quote 1))
      (unwind-protect (quote 1) (quote 2))
      (handle (quote 1) ((error e (lex 0 0))))
      (handle (quote 1) ())
      (fence (read-fs shell) (quote 1))
      (fence () (quote 1))
      (prim + (quote 1) (quote 2))
      (prim error)))))

(deftest core-term-p-rejects-ill-formed-terms
  (assert-nil ($core-all-rejected
    '(1
      "s"
      x
      nil
      ()
      (quote)
      (quote 1 2)
      (quote . 1)
      (lex 0)
      (lex 0 0 0)
      (lex -1 0)
      (lex a 0)
      (lex 1.5 0)
      (global)
      (global 1)
      (global nil)
      (global a b)
      (dyn (x))
      (lambda (x))
      (lambda (1) (quote 1))
      (lambda (x . 1) (quote 1))
      (lambda (x) (quote 1) (quote 2))
      (vau (args) (quote 1))
      (vau (args env extra) (quote 1))
      (vau (args 1) (quote 1))
      (vau ((args) env) (lex 0 0))
      (vau ((a . rest) env) (lex 0 1))
      (vau (() env) (quote 1))
      (vau (o o) (quote 1))
      (lambda 1 (quote 1))
      (lambda "s" (quote 1))
      (dynbind (((lex 0 0) (quote 1))) (quote 1))
      (dynbind (((global g) (quote 2))) (quote 1))
      (dynbind (((dyn) (quote 1))) (quote 1))
      (dynbind (((dyn a b) (quote 1))) (quote 1))
      (app)
      (app (lex 0 0) . 1)
      (app 1)
      (opapp)
      (opapp (lex 0 0) . 1)
      (opapp 1 2)
      (dispatch (global f) 1.5)
      (if (quote 1) (quote 2))
      (if (quote 1) (quote 2) (quote 3) (quote 4))
      (let ((x 1)) (quote 1))
      (let ((x)) (quote 1))
      (let ((1 (quote 1))) (quote 1))
      (let ((x (quote 1))))
      (let (x) (quote 1))
      (letrec x (quote 1))
      (set! x (quote 1))
      (set! (quote 1) (quote 2))
      (set! (lex 0 0))
      (seq)
      (seq 1)
      (dynbind (((quote 1) (quote 1))) (quote 1))
      (dynbind ((x (quote 1))) (quote 1))
      (catch (quote 1))
      (throw (quote 1) (quote 2) (quote 3))
      (unwind-protect (quote 1))
      (handle (quote 1))
      (handle (quote 1) ((error e)))
      (handle (quote 1) ((error (lex 0 0))))
      (handle (quote 1) (error e (quote 1)))
      (fence (read-fs . shell) (quote 1))
      (fence (1) (quote 1))
      (fence read-fs (quote 1))
      (fence () )
      (prim)
      (prim 1)
      (prim + 1)
      (prim (a) (quote 1))
      (cond ((quote 1) (quote 2)))
      (progn (quote 1))
      (defun f () 1)
      ((lex 0 0))
      ((quote 1) (quote 2))
      (lambda (x) 1)
      (quote . 1)))))

(deftest core-term-p-quote-takes-plain-data-only
  ;; Floats, characters and arrays are not datums (D4: plain reader syntax of
  ;; integers, symbols, strings, conses and NIL).
  (assert-true (core-term-p '(quote (1 (2 . 3) "s" sym nil))))
  (assert-nil (core-term-p (list 'quote 1.5)))
  (assert-nil (core-term-p (list 'quote (list 1 2.5)))))

(deftest core-datum-p-accepts-reader-data
  (assert-true (core-datum-p nil))
  (assert-true (core-datum-p 7))
  (assert-true (core-datum-p 'a))
  (assert-true (core-datum-p "s"))
  (assert-true (core-datum-p '(1 . 2)))
  (assert-nil (core-datum-p 1.5))
  (assert-nil (core-datum-p (list 1 (list 2 1.5)))))

(deftest core-term-p-is-a-total-predicate
  (assert-eq (core-term-p '(quote 1)) t)
  (assert-eq (core-term-p 5) nil)
  (assert-eq (core-term-p '(lex 0 0)) t))

;; ---- ELABORATE, E1 (#894): atoms, quote, if, progn, setq ----

(defun $elab-err (form)
  (handler-case (progn (elaborate form) "no error") (error (e) (error-message e))))

;; Every pair is (SURFACE . CORE): ELABORATE gives CORE, which CORE-TERM-P accepts.
(defun $elab-check (pairs)
  (let ((bad nil))
    (dolist (p pairs)
      (let ((got (elaborate (car p))))
        (if (and (equal got (cdr p)) (core-term-p got))
            nil
            (setq bad (cons (list (car p) got) bad)))))
    bad))

(deftest elaborate-atoms
  (assert-equal (elaborate 1) '(quote 1))
  (assert-equal (elaborate -7) '(quote -7))
  (assert-equal (elaborate "s") '(quote "s"))
  (assert-equal (elaborate nil) '(quote nil))
  (assert-equal (elaborate t) '(quote t))
  (assert-equal (elaborate :k) '(quote :k))
  (assert-nil ($elab-check '((1 . (quote 1)) ("s" . (quote "s")) (nil . (quote nil))
                             (t . (quote t)) (:k . (quote :k))))))

(deftest elaborate-bare-symbol-is-global
  (assert-equal (elaborate 'x) '(global x))
  (assert-equal (elaborate 'car) '(global car))
  ;; special-form names are not reserved as variables
  (assert-equal (elaborate 'if) '(global if))
  (assert-true (core-term-p (elaborate 'x))))

(deftest elaborate-rejects-non-datum-atoms
  (assert-equal ($elab-err 1.5) "elaborate: float is not a Core datum")
  (assert-equal ($elab-err (make-array 2)) "elaborate: atom is not a Core datum"))

(deftest elaborate-quote
  (assert-nil ($elab-check
    '(((quote x) . (quote x))
      ((quote 1) . (quote 1))
      ((quote nil) . (quote nil))
      ((quote (a "s" (1 . 2))) . (quote (a "s" (1 . 2))))
      ((quote (if x)) . (quote (if x))))))
  (assert-equal ($elab-err '(quote)) "elaborate: quote takes exactly one datum operand")
  (assert-equal ($elab-err '(quote 1 2)) "elaborate: quote takes exactly one datum operand")
  (assert-equal ($elab-err '(quote . 1)) "elaborate: quote takes exactly one datum operand")
  (assert-equal ($elab-err (list 'quote 1.5)) "elaborate: quote takes exactly one datum operand")
  (assert-equal ($elab-err (list 'quote (list 1 2.5))) "elaborate: quote takes exactly one datum operand"))

(deftest elaborate-if
  (assert-nil ($elab-check
    '(((if 1 2 3) . (if (quote 1) (quote 2) (quote 3)))
      ((if x y z) . (if (global x) (global y) (global z)))
      ((if nil (quote a) t) . (if (quote nil) (quote a) (quote t)))
      ((if (if 1 2 3) 4 5) . (if (if (quote 1) (quote 2) (quote 3)) (quote 4) (quote 5))))))
  (assert-equal ($elab-err '(if)) "elaborate: if takes exactly three operands")
  (assert-equal ($elab-err '(if 1)) "elaborate: if takes exactly three operands")
  (assert-equal ($elab-err '(if 1 2)) "elaborate: if takes exactly three operands")
  (assert-equal ($elab-err '(if 1 2 3 4)) "elaborate: if takes exactly three operands")
  (assert-equal ($elab-err '(if . 1)) "elaborate: if takes exactly three operands")
  (assert-equal ($elab-err '(if 1 2 . 3)) "elaborate: if takes exactly three operands")
  ;; the arity rule holds in every position
  (assert-equal ($elab-err '(if 1 (if 2 3) 4)) "elaborate: if takes exactly three operands")
  (assert-equal ($elab-err '(progn (if 1 2))) "elaborate: if takes exactly three operands"))

(deftest elaborate-progn
  (assert-nil ($elab-check
    '(((progn) . (quote nil))
      ((progn 1) . (quote 1))
      ((progn x) . (global x))
      ((progn 1 2) . (seq (quote 1) (quote 2)))
      ((progn 1 2 3) . (seq (quote 1) (quote 2) (quote 3)))
      ((progn (progn) (progn 1 2)) . (seq (quote nil) (seq (quote 1) (quote 2)))))))
  (assert-equal ($elab-err '(progn . 1)) "elaborate: progn operands must be a proper list")
  (assert-equal ($elab-err '(progn 1 . 2)) "elaborate: progn operands must be a proper list"))

(deftest elaborate-setq
  (assert-nil ($elab-check
    '(((setq) . (quote nil))
      ((setq x 1) . (set! (global x) (quote 1)))
      ((setq x y) . (set! (global x) (global y)))
      ((setq x 1 y 2) . (seq (set! (global x) (quote 1)) (set! (global y) (quote 2))))
      ((setq x (setq y 1)) . (set! (global x) (set! (global y) (quote 1)))))))
  (assert-equal ($elab-err '(setq x)) "elaborate: setq requires an even number of operands")
  (assert-equal ($elab-err '(setq x 1 y)) "elaborate: setq requires an even number of operands")
  (assert-equal ($elab-err '(setq . x)) "elaborate: setq operands must be a proper list")
  (dolist (v (list 1 "s" :k t nil '(a)))
    (assert-equal ($elab-err (list 'setq v 1))
                  "elaborate: setq variable must be a non-keyword symbol other than T")))

(deftest elaborate-unsupported-forms-still-signal
  ;; special forms this file does not elaborate yet are NOT dispatched (#905)
  (assert-equal ($elab-err '(macro (a) a)) "elaborate: unsupported form")
  (assert-equal ($elab-err '(if 1 (macro (a) a) 3)) "elaborate: unsupported form"))

(defun $elab-lam-err (params)
  ($elab-err (list 'lambda params 1)))

(deftest elaborate-lambda-proper
  (assert-nil ($elab-check
    '(((lambda () 1) . (lambda nil (quote 1)))
      ((lambda nil 1) . (lambda nil (quote 1)))
      ((lambda (a) a) . (lambda (a) (lex 0 0)))
      ((lambda (a b) a b) . (lambda (a b) (seq (lex 0 0) (lex 0 1))))
      ((lambda (a b) (if a b 1)) . (lambda (a b) (if (lex 0 0) (lex 0 1) (quote 1))))
      ((lambda (a) (lambda (b) a)) . (lambda (a) (lambda (b) (lex 1 0)))))))
  (assert-true (core-term-p (elaborate '(lambda (a b) a)))))

(deftest elaborate-lambda-dotted-and-rest
  (assert-nil ($elab-check
    '(((lambda (a . r) r) . (lambda (a . r) (lex 0 1)))
      ((lambda (a b . r) a) . (lambda (a b . r) (lex 0 0)))
      ((lambda (a &rest r) r) . (lambda (a . r) (lex 0 1)))
      ((lambda (&rest r) r) . (lambda r (lex 0 0)))
      ((lambda r r) . (lambda r (lex 0 0)))
      ((lambda r) . (lambda r (quote nil)))))))

(deftest elaborate-lambda-bodies
  (assert-nil ($elab-check
    '(((lambda (a)) . (lambda (a) (quote nil)))
      ((lambda ()) . (lambda nil (quote nil)))
      ((lambda (a) 1 2 3) . (lambda (a) (seq (quote 1) (quote 2) (quote 3))))
      ((lambda (a) (progn 1 2)) . (lambda (a) (seq (quote 1) (quote 2))))))))

(deftest elaborate-setq-through-closure-frame
  (assert-nil ($elab-check
    '(((lambda (x) (lambda (y) (setq x y)))
       . (lambda (x) (lambda (y) (set! (lex 1 0) (lex 0 0)))))))))

(deftest elaborate-lambda-errors
  (assert-equal ($elab-err '(lambda)) "elaborate: lambda requires a parameter list")
  (assert-equal ($elab-err '(lambda . 1)) "elaborate: lambda operands must be a proper list")
  (assert-equal ($elab-err '(lambda (a) . 1)) "elaborate: lambda operands must be a proper list")
  (dolist (ps '((a a) (a b a) (a . a) (a &rest a) (a b &rest b)))
    (assert-equal ($elab-lam-err ps) "elaborate: duplicate parameter in lambda parameter list"))
  (assert-equal ($elab-lam-err '(1)) "elaborate: lambda parameters must be symbols")
  (assert-equal ($elab-lam-err '("s")) "elaborate: lambda parameters must be symbols")
  (assert-equal ($elab-lam-err '((a))) "elaborate: lambda parameters must be symbols")
  (assert-equal ($elab-lam-err '(nil)) "elaborate: lambda parameters must be symbols")
  (assert-equal ($elab-lam-err '(t)) "elaborate: lambda cannot rebind the constant T")
  (assert-equal ($elab-lam-err t) "elaborate: lambda cannot rebind the constant T")
  (assert-equal ($elab-lam-err :k) "elaborate: lambda cannot bind a keyword")
  (assert-equal ($elab-lam-err '(a . :k)) "elaborate: lambda cannot bind a keyword")
  (assert-equal ($elab-lam-err 5)
                "elaborate: lambda parameter list must be a proper list or end in a rest symbol")
  (assert-equal ($elab-lam-err '(a . 5))
                "elaborate: lambda parameter list must be a proper list or end in a rest symbol")
  (dolist (ps '((&optional a) (a &key b) &optional (a . &foo)))
    (assert-equal ($elab-lam-err ps)
                  "elaborate: only &REST is supported in lambda parameter lists"))
  (assert-equal ($elab-lam-err '(a &rest)) "elaborate: &rest must be followed by a symbol")
  (assert-equal ($elab-lam-err '(a &rest nil)) "elaborate: &rest must be followed by a symbol")
  (assert-equal ($elab-lam-err '(a &rest b c)) "elaborate: only one symbol can follow &rest")
  (assert-equal ($elab-lam-err '(a &rest r . q))
                "elaborate: parameter list has both &rest and a dotted tail")
  (assert-equal ($elab-lam-err '&rest) "elaborate: &rest must follow a parameter list")
  ;; errors are eager and reach nested lambdas
  (assert-equal ($elab-err '(if 1 2 (lambda (a a) 1)))
                "elaborate: duplicate parameter in lambda parameter list")
  (assert-equal ($elab-err '(lambda (a) (if 1)))
                "elaborate: if takes exactly three operands"))

;; ---- LET and LET*, E3 (#896) ----

(deftest elaborate-let-is-one-parallel-let
  (assert-nil ($elab-check
    '(((let ((x 1)) x) . (let ((x (quote 1))) (lex 0 0)))
      ((let ((x 1) (y 2)) x y)
       . (let ((x (quote 1)) (y (quote 2))) (seq (lex 0 0) (lex 0 1))))
      ((let () 5) . (let nil (quote 5)))
      ((let nil 5) . (let nil (quote 5)))
      ((let ((x 1)) 1 2 3) . (let ((x (quote 1))) (seq (quote 1) (quote 2) (quote 3))))
      ((let ((x 1) (x 2)) x) . (let ((x (quote 1)) (x (quote 2))) (lex 0 1)))
      ((let ((x (let ((y 1)) y))) x)
       . (let ((x (let ((y (quote 1))) (lex 0 0)))) (lex 0 0)))
      ((let ((x 1)) (let ((y x)) y))
       . (let ((x (quote 1))) (let ((y (lex 0 0))) (lex 0 0))))
      ((let ((&rest 1)) &rest) . (let ((&rest (quote 1))) (lex 0 0))))))
  ;; a let is a single Core let, whatever the number of bindings
  (assert-eq (car (elaborate '(let ((a 1) (b 2) (c 3)) a))) 'let)
  (assert-equal (length (cadr (elaborate '(let ((a 1) (b 2) (c 3)) a)))) 3))

(deftest elaborate-let-star-is-nested-lets
  (assert-nil ($elab-check
    '(((let* () 5) . (let nil (quote 5)))
      ((let* ((x 1)) x) . (let ((x (quote 1))) (lex 0 0)))
      ((let* ((x 1) (y x)) y)
       . (let ((x (quote 1))) (let ((y (lex 0 0))) (lex 0 0))))
      ((let* ((x 1) (y 2)) x y)
       . (let ((x (quote 1))) (let ((y (quote 2))) (seq (lex 1 0) (lex 0 0)))))
      ((let* ((x 1) (x 2)) x)
       . (let ((x (quote 1))) (let ((x (quote 2))) (lex 0 0))))
      ((let* ((x 1)) 1 2) . (let ((x (quote 1))) (seq (quote 1) (quote 2)))))))
  ;; n bindings give n nested single-binding lets
  (let ((e (elaborate '(let* ((a 1) (b 2) (c 3)) a))) (depth 0))
    (while (and (consp e) (eq (car e) 'let))
      (assert-equal (length (cadr e)) 1)
      (setq depth (+ depth 1))
      (setq e (car (cddr e))))
    (assert-equal depth 3)))

(deftest elaborate-let-errors
  (let ((msg-shape "elaborate: let/let* requires a binding list and at least one body form")
        (msg-binding "elaborate: let/let* binding must be (NAME INIT)"))
    (assert-equal ($elab-err '(let)) msg-shape)
    (assert-equal ($elab-err '(let ())) msg-shape)
    (assert-equal ($elab-err '(let ((x 1)))) msg-shape)
    (assert-equal ($elab-err '(let . 1)) "elaborate: let/let* operands must be a proper list")
    (assert-equal ($elab-err '(let ((x 1)) . 3)) "elaborate: let/let* operands must be a proper list")
    (assert-equal ($elab-err '(let x 1)) "elaborate: let/let* binding list must be a proper list")
    (assert-equal ($elab-err '(let ((x 1) . 2) x))
                  "elaborate: let/let* binding list must be a proper list")
    (dolist (b '(x (x) (x 1 2) (x . 1) 1 (nil)))
      (assert-equal ($elab-err (list 'let (list b) 1)) msg-binding))
    (assert-equal ($elab-err '(let ((x 1) y) x)) msg-binding)
    (assert-equal ($elab-err '(let ((1 2)) 1)) "elaborate: let/let* binding name must be a symbol")
    (assert-equal ($elab-err '(let ((nil 1)) 1)) "elaborate: let/let* binding name must be a symbol")
    (assert-equal ($elab-err '(let ((t 1)) 1)) "elaborate: let/let* cannot rebind the constant T")
    (assert-equal ($elab-err '(let ((:k 1)) 1)) "elaborate: let/let* cannot bind a keyword")
    ;; the same rules for LET*, and the shape errors come before any init
    (assert-equal ($elab-err '(let* ())) msg-shape)
    (assert-equal ($elab-err '(let* ((x 1)))) msg-shape)
    (assert-equal ($elab-err '(let* . 1)) "elaborate: let/let* operands must be a proper list")
    (assert-equal ($elab-err '(let* x 1)) "elaborate: let/let* binding list must be a proper list")
    (dolist (b '(x (x) (x 1 2) (x . 1) 1))
      (assert-equal ($elab-err (list 'let* (list b) 1)) msg-binding))
    (assert-equal ($elab-err '(let* ((t 1)) 1)) "elaborate: let/let* cannot rebind the constant T")
    ;; errors inside an init or a body reach the caller, eagerly
    (assert-equal ($elab-err '(let ((x (if 1))) x)) "elaborate: if takes exactly three operands")
    (assert-equal ($elab-err '(let* ((x 1)) (lambda (a a) 1)))
                  "elaborate: duplicate parameter in lambda parameter list")))

;; The reference's `(let ((x 1) (x 2)) x)` is 2: a repeated name stays twice
;; in the Core frame, and E5 resolves it to the later position.
(deftest elaborate-let-repeated-name-kept
  (assert-equal (elaborate '(let ((x 1) (x 2)) x))
                '(let ((x (quote 1)) (x (quote 2))) (lex 0 1))))

;; A symbol whose print name is empty has no Core text form ((GLOBAL ) does not read
;; back), so it is rejected as a variable and as a binder, and is no Core symbol.
(deftest elaborate-empty-name-symbol
  (let ((e (intern ""))
        (msg "elaborate: symbol with an empty name is not a Core symbol"))
    (assert-equal ($elab-err e) msg)
    (assert-equal ($elab-err (list 'lambda (list e) 1)) msg)
    (assert-equal ($elab-err (list 'let (list (list e 1)) 1)) msg)
    (assert-equal ($elab-err (list 'setq e 1)) msg)
    (assert-nil ($core-all-rejected
      (list (list 'global e) (list 'dyn e) (list 'lambda (list e) '(quote 1))
            (list 'quote e) (list 'let (list (list e '(quote 1))) '(quote 1)))))))

;; ---- ELABORATE, E5 (#898): lex / global / dyn resolution ----

;; Inits are elaborated in the OUTER scope, so depth is counted correctly: the
;; `y` init is (lex 0 0) of the outer frame, while the body's x is the inner one.
(deftest elaborate-let-inits-resolve-in-outer-scope
  (assert-nil ($elab-check
    '(((let ((x 1)) (let ((x 2) (y x)) y))
       . (let ((x (quote 1))) (let ((x (quote 2)) (y (lex 0 0))) (lex 0 1))))
      ((let ((x 1)) (let ((x 2) (y x)) x))
       . (let ((x (quote 1))) (let ((x (quote 2)) (y (lex 0 0))) (lex 0 0))))
      ;; a lambda body one frame in: the outer x is one frame out
      ((let ((x 1)) (lambda (a) x))
       . (let ((x (quote 1))) (lambda (a) (lex 1 0))))
      ;; let* inits see the frames above them, one frame per binding
      ((let* ((x 1) (y x) (z y)) z)
       . (let ((x (quote 1))) (let ((y (lex 0 0))) (let ((z (lex 0 0))) (lex 0 0)))))
      ((let* ((x 1) (y 2)) x)
       . (let ((x (quote 1))) (let ((y (quote 2))) (lex 1 0)))))))
  ;; the zero-binding let* still pushes a frame
  (assert-nil ($elab-check
    '(((let ((x 1)) (let* () x)) . (let ((x (quote 1))) (let nil (lex 1 0))))))))

(deftest elaborate-shadowing
  (assert-nil ($elab-check
    '(((lambda (x) (lambda (x) x)) . (lambda (x) (lambda (x) (lex 0 0))))
      ((lambda (x) (lambda (y) (lambda (z) (if x y z))))
       . (lambda (x) (lambda (y) (lambda (z) (if (lex 2 0) (lex 1 0) (lex 0 0))))))
      ;; the rest parameter follows the fixed ones
      ((lambda (a b . r) (lambda () (if a b r)))
       . (lambda (a b . r) (lambda nil (if (lex 1 0) (lex 1 1) (lex 1 2)))))
      ((lambda r (lambda (r) r)) . (lambda r (lambda (r) (lex 0 0))))
      ;; a free variable next to bound ones stays global
      ((lambda (x) (if x y x)) . (lambda (x) (if (lex 0 0) (global y) (lex 0 0))))
      ((let ((x 1)) (let ((y 2)) (setq x y)))
       . (let ((x (quote 1))) (let ((y (quote 2))) (set! (lex 1 0) (lex 0 0)))))
      ;; a repeated let name is the LATER position, as in the reference
      ((let ((x 1) (x 2)) (setq x 3))
       . (let ((x (quote 1)) (x (quote 2))) (set! (lex 0 1) (quote 3))))))))

;; KERNEL.md Part VI: special-form names are not reserved as variables.
(deftest elaborate-special-form-names-are-variables
  (assert-nil ($elab-check
    '(((let ((if 3)) if) . (let ((if (quote 3))) (lex 0 0)))
      ((lambda (quote) quote) . (lambda (quote) (lex 0 0)))
      ((lambda (let) (if let let let)) . (lambda (let) (if (lex 0 0) (lex 0 0) (lex 0 0))))
      ((let ((progn 1)) (progn progn)) . (let ((progn (quote 1))) (lex 0 0))))))
  ;; unbound, they are still globals
  (assert-equal (elaborate 'if) '(global if)))

;; Resolution is by identity (EQ), not by print name.
(deftest elaborate-resolves-by-identity-not-name
  (let* ((g (gensym))
         (same (intern (princ-to-string g))))   ; interned, same print name as G
    (assert-true (equal (princ-to-string g) (princ-to-string same)))
    (assert-nil (eq g same))
    ;; the gensym binds; the interned same-name symbol does not see it
    (assert-equal (elaborate (list 'lambda (list g) same)) (list 'lambda (list g) (list 'global same)))
    (assert-equal (elaborate (list 'lambda (list g) g)) (list 'lambda (list g) '(lex 0 0)))
    ;; and the other way round
    (assert-equal (elaborate (list 'lambda (list same) g)) (list 'lambda (list same) (list 'global g)))
    (assert-equal (elaborate (list 'let (list (list g 1) (list same 2)) g))
                  (list 'let (list (list g '(quote 1)) (list same '(quote 2))) '(lex 0 0)))
    (assert-equal (elaborate (list 'let (list (list g 1) (list same 2)) same))
                  (list 'let (list (list g '(quote 1)) (list same '(quote 2))) '(lex 0 1)))
    (assert-equal (elaborate (list 'setq same 1)) (list 'set! (list 'global same) '(quote 1)))))

;; E4 (#897) will introduce temporaries (cond/and/or): $ELAB-FRESH makes them.
;; They are uninterned, so no user symbol resolves to one and a temporary
;; cannot capture a user variable, even when the user's symbol is named alike.
(deftest elaborate-fresh-variables-cannot-capture
  (let* ((tmp ($elab-fresh))
         (tmp2 ($elab-fresh))
         (look-alike (intern (princ-to-string tmp))))
    (assert-nil (eq tmp tmp2))
    (assert-nil (eq tmp look-alike))
    ;; an `or`-style desugaring of (or E U): (let ((TMP E)) (if TMP TMP U)),
    ;; U a user form that mentions the look-alike: it stays global, never TMP.
    (assert-equal
      (elaborate (list 'let (list (list tmp 1)) (list 'if tmp tmp look-alike)))
      (list 'let (list (list tmp '(quote 1)))
            (list 'if '(lex 0 0) '(lex 0 0) (list 'global look-alike))))
    ;; the user binds the look-alike; the temporary inside still resolves to
    ;; its own frame, and the user's variable to the user's frame.
    (assert-equal
      (elaborate (list 'lambda (list look-alike)
                       (list 'let (list (list tmp look-alike)) (list 'if tmp tmp look-alike))))
      (list 'lambda (list look-alike)
            (list 'let (list (list tmp '(lex 0 0)))
                  (list 'if '(lex 0 0) '(lex 0 0) '(lex 1 0)))))
    ;; a user variable bound OUTSIDE a temporary, referenced inside it, is not
    ;; displaced by the temporary's frame position
    (assert-equal
      (elaborate (list 'lambda (list 'u) (list 'let (list (list tmp 'u)) (list 'if tmp 'u tmp))))
      (list 'lambda (list 'u)
            (list 'let (list (list tmp '(lex 0 0))) (list 'if '(lex 0 0) '(lex 1 0) '(lex 0 0)))))))

;; Dynamic variables (#819, the Common Lisp rule at elaboration time).  Names are
;; unique to this file: `defdynamic` is global and irreversible.
(defdynamic *e5-dyn* 10)
(defdynamic *e5-dyn2* 20)

(deftest elaborate-dynamic-variables
  (assert-nil ($elab-check
    '((*e5-dyn* . (dyn *e5-dyn*))
      ((setq *e5-dyn* 1) . (set! (dyn *e5-dyn*) (quote 1)))
      ((lambda (a) (setq *e5-dyn* a)) . (lambda (a) (set! (dyn *e5-dyn*) (lex 0 0))))
      ((if *e5-dyn* *e5-dyn2* x) . (if (dyn *e5-dyn*) (dyn *e5-dyn2*) (global x)))
      ((let ((a *e5-dyn*)) (lambda () *e5-dyn*))
       . (let ((a (dyn *e5-dyn*))) (lambda nil (dyn *e5-dyn*)))))))
  ;; the flag is read at elaboration time and is global: a
  ;; symbol is (global X) before `defdynamic`, and (dyn X) after.
  (assert-equal (elaborate '*e5-late*) '(global *e5-late*))
  (defdynamic *e5-late* 0)
  (assert-equal (elaborate '*e5-late*) '(dyn *e5-late*))
  ;; binding a dynamic symbol is dynbind (E8, #901), never a lexical slot
  (assert-nil ($elab-check
    '(((let ((*e5-dyn* 1)) *e5-dyn*) . (dynbind (((dyn *e5-dyn*) (quote 1))) (dyn *e5-dyn*)))
      ((let* ((a 1) (*e5-dyn* 2)) a)
       . (let ((a (quote 1))) (dynbind (((dyn *e5-dyn*) (quote 2))) (lex 0 0)))))))
  ;; the probe has no side effect on the symbol's value
  (assert-equal *e5-dyn* 10))

;; The probe's own locals must not make a symbol look dynamic or lexical.
(deftest elaborate-dynamic-probe-is-hygienic
  (assert-equal (elaborate '$m) '(global $m))
  (assert-equal (elaborate '$f) '(global $f))
  (assert-equal (elaborate '$e) '(global $e))
  (assert-equal (elaborate '$sym) '(global $sym))
  (assert-equal (elaborate 'funcall) '(global funcall)))

;; ---- catch/throw/unwind-protect, block/return-from, prog/go/return (E7, #900) ----
;; Fresh and mark symbols are uninterned, so their print names are unstable:
;; $E7-NORM renames each distinct uninterned symbol to $elab-exit-mark, $u1, ... in order of
;; first appearance (preorder); no gensym name is ever asserted.
(defun $e7-uninterned-p (x)
  (and x (symbolp x) (not (eq x (intern (princ-to-string x))))))

(defun $e7-norm (x)
  (let ((table nil))
    (labels ((walk (y)
               (cond ((consp y) (cons (walk (car y)) (walk (cdr y))))
                     (($e7-uninterned-p y)
                      (let ((hit (assoc y table)))
                        (if hit
                            (cdr hit)
                            (let ((new (intern (string-concat "$u" (princ-to-string (+ 1 (length table)))))))
                              (setq table (cons (cons y new) table))
                              new))))
                     (t y))))
      (walk x))))

;; `catch` terms in TREE whose tag is TAG.
(defun $e7-count-catch (tag tree)
  (cond ((and (consp tree) (eq (car tree) 'catch) (consp (cdr tree)) (equal (cadr tree) tag))
         (+ 1 ($e7-count-catch tag (cddr tree))))
        ((consp tree) (+ ($e7-count-catch tag (car tree)) ($e7-count-catch tag (cdr tree))))
        (t 0)))

;; Occurrences of the subtree PAT in TREE (EQUAL).
(defun $e7-count (pat tree)
  (cond ((equal pat tree) 1)
        ((consp tree) (+ ($e7-count pat (car tree)) ($e7-count pat (cdr tree))))
        (t 0)))

(defun $e7-check (pairs)
  (let ((bad nil))
    (dolist (p pairs)
      (let ((got (elaborate (car p))))
        (if (and (equal ($e7-norm got) (cdr p)) (core-term-p got))
            nil
            (setq bad (cons (list (car p) ($e7-norm got)) bad)))))
    bad))

(defun $e7-go-error () '(prim error (quote "GO: label not found in PROG")))

(deftest elaborate-catch-throw
  (assert-nil ($e7-check
    '(((catch 'x 1) . (catch (quote x) (quote 1)))
      ((catch 'x) . (catch (quote x) (quote nil)))
      ((catch 'x 1 2) . (catch (quote x) (seq (quote 1) (quote 2))))
      ((throw 'x 5) . (throw (quote x) (quote 5)))
      ((lambda (t1) (catch t1 t1)) . (lambda (t1) (catch (lex 0 0) (lex 0 0))))
      ((lambda (v) (throw 'x v)) . (lambda (v) (throw (quote x) (lex 0 0)))))))
  (assert-equal ($elab-err '(catch)) "elaborate: catch requires a tag")
  (assert-equal ($elab-err '(throw 'a)) "elaborate: throw takes exactly two operands: (throw tag value)")
  (assert-equal ($elab-err '(throw 'a 1 2)) "elaborate: throw takes exactly two operands: (throw tag value)")
  (assert-equal ($elab-err '(throw)) "elaborate: throw takes exactly two operands: (throw tag value)")
  (assert-equal ($elab-err '(catch 'a . 1)) "elaborate: catch operands must be a proper list")
  ;; shape errors are eager, even in a branch never reached
  (assert-equal ($elab-err '(if t 1 (throw 1))) "elaborate: throw takes exactly two operands: (throw tag value)"))

(deftest elaborate-unwind-protect
  (assert-nil ($e7-check
    '(((unwind-protect 1) . (quote 1))
      ((unwind-protect 1 2) . (unwind-protect (quote 1) (quote 2)))
      ;; every cleanup runs even if an earlier one fails: nested, first innermost
      ((unwind-protect 1 2 3) . (unwind-protect (unwind-protect (quote 1) (quote 2)) (quote 3)))
      ((unwind-protect 1 2 3 4)
       . (unwind-protect (unwind-protect (unwind-protect (quote 1) (quote 2)) (quote 3)) (quote 4)))
      ((lambda (a) (unwind-protect a (setq a 0)))
       . (lambda (a) (unwind-protect (lex 0 0) (set! (lex 0 0) (quote 0))))))))
  (assert-equal ($elab-err '(unwind-protect)) "elaborate: unwind-protect requires a body form")
  (assert-equal ($elab-err '(unwind-protect 1 . 2)) "elaborate: unwind-protect operands must be a proper list"))

(deftest elaborate-block-return-from
  (assert-nil ($e7-check
    '(((block b) . (catch (quote ($elab-exit-mark block b)) (quote nil)))
      ((block b 1 2) . (catch (quote ($elab-exit-mark block b)) (seq (quote 1) (quote 2))))
      ((block b (return-from b 7)) . (catch (quote ($elab-exit-mark block b)) (throw (quote ($elab-exit-mark block b)) (quote 7))))
      ((block b (return-from b)) . (catch (quote ($elab-exit-mark block b)) (throw (quote ($elab-exit-mark block b)) (quote nil))))
      ;; operands after the value are ignored, as in the reference
      ((block b (return-from b 1 (error "no")))
       . (catch (quote ($elab-exit-mark block b)) (throw (quote ($elab-exit-mark block b)) (quote 1))))
      ;; the value is elaborated in the enclosing scope (catch pushes no frame)
      ((lambda (v) (block b (return-from b v)))
       . (lambda (v) (catch (quote ($elab-exit-mark block b)) (throw (quote ($elab-exit-mark block b)) (lex 0 0)))))
      ;; T and keywords are legal names
      ((block t 1) . (catch (quote ($elab-exit-mark block t)) (quote 1)))
      ((block :k (return-from :k 2))
       . (catch (quote ($elab-exit-mark block :k)) (throw (quote ($elab-exit-mark block :k)) (quote 2)))))))
  (assert-equal ($elab-err '(block)) "elaborate: block requires a name")
  (assert-equal ($elab-err '(block nil 1)) "elaborate: block name must be a symbol")
  (assert-equal ($elab-err '(block 1 1)) "elaborate: block name must be a symbol")
  (assert-equal ($elab-err '(return-from)) "elaborate: return-from requires a block name")
  (assert-equal ($elab-err '(return-from 1 2)) "elaborate: return-from name must be a symbol"))

;; Nested blocks with the same name: both blocks and the return-from carry the
;; SAME tag (a tag per name), so Core `catch` makes the innermost dynamically
;; enclosing block win, as the reference does.  A different name differs.
(deftest elaborate-nested-blocks-same-name
  (let ((got (elaborate '(block b (block b (return-from b 1)) (return-from b 2)))))
    (assert-true (core-term-p got))
    (assert-equal ($e7-norm got)
      '(catch (quote ($elab-exit-mark block b))
         (seq (catch (quote ($elab-exit-mark block b)) (throw (quote ($elab-exit-mark block b)) (quote 1)))
              (throw (quote ($elab-exit-mark block b)) (quote 2))))))
  (let ((got (elaborate '(block a (block b (return-from a 1))))))
    (assert-true (core-term-p got))
    (assert-equal ($e7-norm got)
      '(catch (quote ($elab-exit-mark block a))
         (catch (quote ($elab-exit-mark block b)) (throw (quote ($elab-exit-mark block a)) (quote 1)))))))

;; The printed Core text is read BY NAME (D4), so the derived tags are separated
;; from user tags by a RESERVED name, $ELAB-EXIT-MARK, not by identity: the mark
;; is one fixed interned symbol (the same in every world) and `elaborate`
;; rejects any user datum or symbol that contains that name.
(deftest elaborate-exit-tags-cannot-collide-with-user-tags
  (let ((blk (cadr (elaborate '(block b 1))))        ; (quote (MARK block b))
        (rt (cadr (elaborate '(return 1))))
        (gt (cadr (elaborate '(go l))))
        (msg "elaborate: the symbol $ELAB-EXIT-MARK is reserved for derived exit tags"))
    ;; same name => same tag; the mark is the fixed reserved symbol, interned
    (assert-equal blk (cadr (elaborate '(block b 2))))
    (assert-false (equal blk (cadr (elaborate '(block c 2)))))
    (assert-eq (car (cadr blk)) '$elab-exit-mark)
    (assert-eq (car (cadr rt)) '$elab-exit-mark)
    (assert-eq (car (cadr gt)) '$elab-exit-mark)
    (assert-false (equal rt gt))
    (assert-false (equal rt blk))
    ;; the PRINTED text carries the fixed name, so it is world-independent
    (assert-equal (princ-to-string (elaborate '(block b 1)))
                  "(CATCH (QUOTE ($ELAB-EXIT-MARK BLOCK B)) (QUOTE 1))")
    (assert-equal (princ-to-string (elaborate '(go l)))
                  "(THROW (QUOTE ($ELAB-EXIT-MARK GO)) (QUOTE L))")
    ;; ordinary user tags are untouched
    (assert-equal (elaborate '(catch 'block 1)) '(catch (quote block) (quote 1)))
    (assert-equal (elaborate '(catch '(block b) 1)) '(catch (quote (block b)) (quote 1)))
    ;; the forgery: a user datum spelling a derived tag is rejected, wherever it is
    (assert-equal ($elab-err '(block b (throw '($elab-exit-mark block b) 5))) msg)
    (assert-equal ($elab-err '(catch '($elab-exit-mark return) 1)) msg)
    (assert-equal ($elab-err '(quote $elab-exit-mark)) msg)
    (assert-equal ($elab-err '(quote (a (b $elab-exit-mark)))) msg)
    (assert-equal ($elab-err '$elab-exit-mark) msg)
    (assert-equal ($elab-err '(lambda ($elab-exit-mark) 1)) msg)
    (assert-equal ($elab-err '(let (($elab-exit-mark 1)) 1)) msg)
    (assert-equal ($elab-err '(block $elab-exit-mark 1)) msg)
    (assert-equal ($elab-err '(return-from $elab-exit-mark 1)) msg)
    (assert-equal ($elab-err '(go $elab-exit-mark)) msg)
    (assert-equal ($elab-err '(prog ($elab-exit-mark) 1)) msg)
    (assert-equal ($elab-err '(prog () $elab-exit-mark)) msg)))

(deftest elaborate-return-and-go
  (assert-equal ($e7-norm (elaborate '(return 3))) '(throw (quote ($elab-exit-mark return)) (quote 3)))
  (assert-equal ($e7-norm (elaborate '(go l))) '(throw (quote ($elab-exit-mark go)) (quote l)))
  (assert-equal ($e7-norm (elaborate '(lambda (x) (return x))))
                '(lambda (x) (throw (quote ($elab-exit-mark return)) (lex 0 0))))
  (assert-equal ($elab-err '(return)) "elaborate: return takes exactly one operand")
  (assert-equal ($elab-err '(return 1 2)) "elaborate: return takes exactly one operand")
  (assert-equal ($elab-err '(go)) "elaborate: go takes exactly one symbol operand")
  (assert-equal ($elab-err '(go a b)) "elaborate: go takes exactly one symbol operand")
  (assert-equal ($elab-err '(go 1)) "elaborate: go takes exactly one symbol operand")
  (assert-equal ($elab-err '(go nil)) "elaborate: go takes exactly one symbol operand"))

(deftest elaborate-prog-shape
  ;; no labels, no vars: one entry segment and the driver
  (assert-equal ($e7-norm (elaborate '(prog ())))
    `(let ()
       (catch (quote ($elab-exit-mark return))
         (letrec (($u1 (lambda () (quote nil)))
                  ($u2 (lambda (k)
                        (let ((r (catch (quote ($elab-exit-mark go)) (seq (app (lex 0 0)) (quote nil)))))
                          (if (prim null (lex 0 0)) (quote nil) ,($e7-go-error))))))
           (app (lex 0 1) (lex 0 0))))))
  ;; vars are let-bound to NIL; items resolve through [segment lambda][letrec][vars]
  (assert-equal ($e7-norm (elaborate '(prog (a) (setq a 1) (return a))))
    `(let ((a (quote nil)))
       (catch (quote ($elab-exit-mark return))
         (letrec (($u1 (lambda ()
                        (seq (set! (lex 2 0) (quote 1))
                             (throw (quote ($elab-exit-mark return)) (lex 2 0))
                             (quote nil))))
                  ($u2 (lambda (k)
                        (let ((r (catch (quote ($elab-exit-mark go)) (seq (app (lex 0 0)) (quote nil)))))
                          (if (prim null (lex 0 0)) (quote nil) ,($e7-go-error))))))
           (app (lex 0 1) (lex 0 0))))))
  ;; labels: a segment per label, fall-through is a tail call, go dispatches by name
  (assert-equal ($e7-norm (elaborate '(prog () (setq x 0) top (setq x 1) (go top))))
    `(let ()
       (catch (quote ($elab-exit-mark return))
         (letrec (($u1 (lambda () (seq (set! (global x) (quote 0)) (app (lex 1 1)))))
                  ($u2 (lambda () (seq (set! (global x) (quote 1))
                                      (throw (quote ($elab-exit-mark go)) (quote top))
                                      (quote nil))))
                  ($u3 (lambda (k)
                        (let ((r (catch (quote ($elab-exit-mark go)) (seq (app (lex 0 0)) (quote nil)))))
                          (if (prim null (lex 0 0)) (quote nil)
                              (if (prim eq (lex 0 0) (quote top))
                                  (app (lex 2 2) (lex 2 1))
                                  ,($e7-go-error)))))))
           (app (lex 0 2) (lex 0 0)))))))

(deftest elaborate-prog-labels
  ;; adjacent labels: an empty segment that just falls through
  (assert-equal ($e7-count '(lambda () (app (lex 1 2))) ($e7-norm (elaborate '(prog () a b 1)))) 1)
  ;; duplicate labels: the LAST is the go target (reference: later wins).
  ;; segments: 0 entry, 1 first l, 2 second l; the dispatch jumps to segment 2.
  (let ((got (elaborate '(prog () l 1 l 2 (go l)))))
    (assert-true (core-term-p got))
    (assert-equal ($e7-count '(prim eq (lex 0 0) (quote l)) got) 1)
    (assert-equal ($e7-count '(app (lex 2 3) (lex 2 2)) ($e7-norm got)) 1)
    (assert-equal ($e7-count '(app (lex 2 3) (lex 2 1)) ($e7-norm got)) 0))
  ;; labels may be keywords or T; NIL and other non-symbols are forms
  (assert-true (core-term-p (elaborate '(prog () :k (go :k) t (go t)))))
  (assert-equal ($e7-count '(prim eq (lex 0 0) (quote t)) (elaborate '(prog () t (go t)))) 1)
  (assert-equal ($e7-norm (elaborate '(prog () nil)))
                ($e7-norm (elaborate '(prog () (quote nil)))))
  ;; variable list errors
  (assert-equal ($elab-err '(prog)) "elaborate: prog requires a variable list")
  (assert-equal ($elab-err '(prog x 1)) "elaborate: prog variable list must be a proper list")
  (assert-equal ($elab-err '(prog (a . b) 1)) "elaborate: prog variable list must be a proper list")
  (assert-equal ($elab-err '(prog (1) 1)) "elaborate: prog variable list must contain only symbols")
  (assert-equal ($elab-err '(prog (nil) 1)) "elaborate: prog variable list must contain only symbols")
  (assert-equal ($elab-err '(prog (t) 1)) "elaborate: prog cannot rebind the constant T")
  (assert-equal ($elab-err '(prog (:k) 1)) "elaborate: prog cannot bind a keyword")
  (assert-equal ($elab-err '(prog (*e5-dyn*) 1))
                "elaborate: unsupported form (binding a dynamic variable in this binder position)")
  ;; item errors are eager
  (assert-equal ($elab-err '(prog () (return))) "elaborate: return takes exactly one operand")
  (assert-equal ($elab-err '(prog () 1 (go))) "elaborate: go takes exactly one symbol operand"))

;; `go` is resolved by the innermost dynamically enclosing prog at run time,
;; never at elaboration: a label of an outer prog is invisible to an inner one,
;; as in the reference, where (prog (a) (prog () (go L)) L (return 5)) is an
;; error.  Each prog has its own driver; the inner one has no `l` arm, so its
;; dispatch is the error arm alone.  Both throw the same GO tag.
(deftest elaborate-prog-nested-go
  (let ((got (elaborate '(prog (a) (prog () (go l)) l (return 5)))))
    (assert-true (core-term-p got))
    (assert-equal ($e7-count ($e7-go-error) got) 2)                       ; both drivers end in the error
    (assert-equal ($e7-count '(prim eq (lex 0 0) (quote l)) got) 1)       ; only the outer has an l arm
    (assert-equal ($e7-count '(throw (quote ($elab-exit-mark go)) (quote l)) ($e7-norm got)) 1))
  ;; return in an inner prog leaves only the inner prog: each prog catches the
  ;; RETURN tag itself (two catches), and each return throws to its own
  (let ((got (elaborate '(prog () (prog () (return 1)) (return 2)))))
    (assert-equal ($e7-count-catch '(quote ($elab-exit-mark return)) got) 2)
    (assert-equal ($e7-count '(throw (quote ($elab-exit-mark return)) (quote 1)) got) 1)
    (assert-equal ($e7-count '(throw (quote ($elab-exit-mark return)) (quote 2)) got) 1)))

(deftest elaborate-e7-composes-with-earlier-forms
  ;; a block, a lambda and a let around each other keep lexical indices straight
  (assert-equal ($e7-norm (elaborate '(lambda (x) (block b (let ((y x)) (return-from b y))))))
    '(lambda (x)
       (catch (quote ($elab-exit-mark block b))
         (let ((y (lex 0 0))) (throw (quote ($elab-exit-mark block b)) (lex 0 0))))))
  (assert-true (core-term-p (elaborate '(lambda (x) (prog (a b) l (setq a x) (if a (return a) (go l))))))))
;; ---- LABEL, DEF, DEFINE, DEFDYNAMIC (E6, #899) ----

(deftest elaborate-label
  (assert-nil ($elab-check
    '(((label f (lambda (n) n)) . (letrec ((f (lambda (n) (lex 0 0)))) (lex 0 0)))
      ((label f (lambda () f)) . (letrec ((f (lambda nil (lex 1 0)))) (lex 0 0)))
      ((lambda (a) (label f (lambda (b) (if a b f))))
       . (lambda (a) (letrec ((f (lambda (b) (if (lex 2 0) (lex 0 0) (lex 1 0))))) (lex 0 0))))
      ((label a (lambda (a) a)) . (letrec ((a (lambda (a) (lex 0 0)))) (lex 0 0))))))
  (assert-equal ($elab-err '(label f 3)) "elaborate: label expression must be a lambda expression")
  (assert-equal ($elab-err '(label f)) "elaborate: label takes a name and a lambda expression")
  (assert-equal ($elab-err '(label f (lambda () 1) 2)) "elaborate: label takes a name and a lambda expression")
  (assert-equal ($elab-err '(label 5 (lambda ()))) "elaborate: label requires a symbol name")
  (assert-equal ($elab-err '(label t (lambda () 1))) "elaborate: label cannot rebind the constant T")
  (assert-equal ($elab-err '(label :k (lambda () 1))) "elaborate: label cannot bind a keyword")
  (assert-equal ($elab-err '(label f (lambda))) "elaborate: lambda requires a parameter list"))

(deftest elaborate-def-define-root
  (assert-nil ($elab-check
    '(((def e6a 1) . (seq (set! (global e6a) (quote 1)) (quote e6a)))
      ((def e6a 1 "doc") . (seq (set! (global e6a) (quote 1)) (quote e6a)))
      ((def e6a (if e6b 1 2))
       . (seq (set! (global e6a) (if (global e6b) (quote 1) (quote 2))) (quote e6a)))
      ((progn (def e6a 1) e6a) . (seq (seq (set! (global e6a) (quote 1)) (quote e6a)) (global e6a)))
      ((define ((e6a 1) (e6b e6a)))
       . (seq (set! (global e6a) (quote 1)) (set! (global e6b) (global e6a)) (quote (e6a e6b))))
      ((define (quote ((e6a 1)))) . (seq (set! (global e6a) (quote 1)) (quote (e6a))))
      ((define ()) . (quote nil))
      ((define (quote ())) . (quote nil))
      ((def e6a (lambda (x) x)) . (seq (set! (global e6a) (lambda (x) (lex 0 0))) (quote e6a))))))
  ;; a dynamic symbol is written through (dyn S): the same cell
  (defdynamic *e6-d* 0)
  (assert-nil ($elab-check
    '(((def *e6-d* 1) . (seq (set! (dyn *e6-d*) (quote 1)) (quote *e6-d*)))
      ((define ((*e6-d* 1))) . (seq (set! (dyn *e6-d*) (quote 1)) (quote (*e6-d*))))))))

(deftest elaborate-def-define-nested-unsupported
  (let ((msg (lambda (w) (string-concat "elaborate: unsupported form (" w
                                        " binds in the current frame; only the root frame is Core, #899)"))))
    (assert-equal ($elab-err '(let ((q 1)) (def e6a 2))) (funcall msg "def"))
    (assert-equal ($elab-err '(lambda () (def e6a 2))) (funcall msg "def"))
    (assert-equal ($elab-err '(let* ((q 1)) (define ((e6a 2))))) (funcall msg "define"))
    (assert-equal ($elab-err '(progn (def e6a 2) (lambda () (def e6b 3)))) (funcall msg "def"))
    ;; an empty define binds nothing, so it is fine anywhere
    (assert-equal (elaborate '(lambda () (define ()))) '(lambda nil (quote nil)))))

(deftest elaborate-def-define-errors
  (assert-equal ($elab-err '(def e6a)) "elaborate: def takes two or three operands")
  (assert-equal ($elab-err '(def e6a 1 2 3)) "elaborate: def takes two or three operands")
  (assert-equal ($elab-err '(def e6a 1 2)) "elaborate: def docstring must be a string")
  (assert-equal ($elab-err '(def 5 1)) "elaborate: def requires a symbol name")
  (assert-equal ($elab-err '(def nil 1)) "elaborate: def requires a symbol name")
  (assert-equal ($elab-err '(def t 1)) "elaborate: def cannot rebind the constant T")
  (assert-equal ($elab-err '(def :k 1)) "elaborate: def cannot bind a keyword")
  (assert-equal ($elab-err '(define)) "elaborate: define takes one list of definitions")
  (assert-equal ($elab-err '(define () ())) "elaborate: define takes one list of definitions")
  (assert-equal ($elab-err '(define e6a)) "elaborate: define takes a proper list of (name value) pairs")
  (assert-equal ($elab-err '(define ((e6a 1) . 3))) "elaborate: define takes a proper list of (name value) pairs")
  (assert-equal ($elab-err '(define ((e6a)))) "elaborate: each definition must be a (name value) pair")
  (assert-equal ($elab-err '(define ((e6a 1 2)))) "elaborate: each definition must be a (name value) pair")
  (assert-equal ($elab-err '(define (e6a 1))) "elaborate: each definition must be a (name value) pair")
  (assert-equal ($elab-err '(define ((5 1)))) "elaborate: define requires a symbol name")
  (assert-equal ($elab-err '(define ((t 1)))) "elaborate: define cannot rebind the constant T"))

(deftest elaborate-defdynamic
  (assert-nil ($elab-check
    '(((defdynamic *e6-a* 1) . (seq (set! (dyn *e6-a*) (quote 1)) (quote *e6-a*)))
      ((defvar *e6-a* 1 "doc") . (seq (set! (dyn *e6-a*) (quote 1)) (quote *e6-a*)))
      ;; the mark precedes the init: the init's own reference is already dynamic
      ((defdynamic *e6-b* *e6-b*) . (seq (set! (dyn *e6-b*) (dyn *e6-b*)) (quote *e6-b*)))
      ;; later references in the same call resolve to (dyn S); earlier ones stay global
      ((progn *e6-c* (defdynamic *e6-c* 1) *e6-c*)
       . (seq (global *e6-c*) (seq (set! (dyn *e6-c*) (quote 1)) (quote *e6-c*)) (dyn *e6-c*)))
      ((progn (defdynamic *e6-e* 1) (lambda () *e6-e*))
       . (seq (seq (set! (dyn *e6-e*) (quote 1)) (quote *e6-e*)) (lambda nil (dyn *e6-e*))))
      ;; any depth, and it writes the global cell even under a lexical binder of the same name
      ((lambda (a) (defdynamic *e6-f* a))
       . (lambda (a) (seq (set! (dyn *e6-f*) (lex 0 0)) (quote *e6-f*))))
      ((lambda (a) (defdynamic *e6-g* a))
       . (lambda (a) (seq (set! (dyn *e6-g*) (lex 0 0)) (quote *e6-g*)))))))
  ;; the pending mark lives for one ELABORATE call; the registry itself is untouched
  (assert-equal (elaborate '*e6-c*) '(global *e6-c*))
  (assert-equal (elaborate '(progn (defdynamic *e6-c* 1) *e6-c*))
                '(seq (seq (set! (dyn *e6-c*) (quote 1)) (quote *e6-c*)) (dyn *e6-c*)))
  ;; the mark does not outlive the call, even when it fails, and an inner call
  ;; restores an outer call's marks
  (elaborate '(defdynamic *e6-leak* 1))
  (assert-nil $elab-pending)
  ($elab-err '(progn (defdynamic *e6-leak2* 1) (lambda (x x) 1)))
  (assert-nil $elab-pending)
  (setq $elab-pending (list '*e6-outer*))
  (elaborate '(defdynamic *e6-inner* 1))
  (assert-equal $elab-pending (list '*e6-outer*))
  (setq $elab-pending nil)
  ;; a name bound lexically in scope is outside the subset
  (let ((msg "elaborate: unsupported form (defdynamic of a name bound lexically in scope, #901)"))
    (assert-equal ($elab-err '(let ((*e6-g* 1)) (defdynamic *e6-g* 2) *e6-g*)) msg)
    (assert-equal ($elab-err '(lambda (*e6-g*) (defdynamic *e6-g* 2))) msg))
  ;; once marked, binding the symbol is a dynbind (E8, #901)
  (assert-equal (elaborate '(progn (defdynamic *e6-h* 1) (let ((*e6-h* 2)) 3)))
                '(seq (seq (set! (dyn *e6-h*) (quote 1)) (quote *e6-h*))
                      (dynbind (((dyn *e6-h*) (quote 2))) (quote 3))))
  (assert-equal ($elab-err '(progn (defdynamic *e6-h2* 1) (label *e6-h2* (lambda () 1))))
                "elaborate: unsupported form (binding a dynamic variable in this binder position)")
  (assert-equal ($elab-err '(defdynamic *e6-a*)) "elaborate: defdynamic takes two or three operands")
  (assert-equal ($elab-err '(defdynamic *e6-a* 1 2)) "elaborate: defdynamic docstring must be a string")
  (assert-equal ($elab-err '(defdynamic 5 1)) "elaborate: defdynamic requires a symbol name")
  (assert-equal ($elab-err '(defdynamic t 1)) "elaborate: defdynamic cannot rebind the constant T"))

;; SETQ of an unbound name (E6): the root case equals the reference; the nested
;; case differs only in the after-state, which the elaborator cannot see.
(deftest elaborate-setq-unbound-global
  (assert-equal (elaborate '(setq e6-un 5)) '(set! (global e6-un) (quote 5)))
  (assert-equal (elaborate '(lambda () (setq e6-un 5)))
                '(lambda nil (set! (global e6-un) (quote 5)))))

;; ---- COND, AND, OR (E4, #897) ----
;; A temporary is a fresh (uninterned) name: the tests read it off the output
;; and check that it is a symbol, never assert a gensym's print name.

;; The name LET-bound by an elaborated temporary (the first binding of CORE).
(defun $e4-tmp (core)
  (let ((name (car (car (cadr core)))))
    (assert-equal (symbolp name) t)
    name))

;; How many subtrees of TREE are equal to X.
(defun $e4-count (x tree)
  (cond ((equal tree x) 1)
        ((consp tree) (+ ($e4-count x (car tree)) ($e4-count x (cdr tree))))
        (t 0)))

(deftest elaborate-cond-shapes
  (assert-nil ($elab-check
    '(((cond) . (quote nil))
      ((cond (nil 1)) . (if (quote nil) (quote 1) (quote nil)))
      ((cond (t 2)) . (if (quote t) (quote 2) (quote nil)))
      ((cond (1 2 3)) . (if (quote 1) (seq (quote 2) (quote 3)) (quote nil)))
      ((cond (nil 1) (2 3))
       . (if (quote nil) (quote 1) (if (quote 2) (quote 3) (quote nil))))
      ((cond (nil 1) (nil 2) (3 4))
       . (if (quote nil) (quote 1)
             (if (quote nil) (quote 2) (if (quote 3) (quote 4) (quote nil)))))
      ((cond (x y)) . (if (global x) (global y) (quote nil)))
      ((lambda (x) (cond (x x))) . (lambda (x) (if (lex 0 0) (lex 0 0) (quote nil))))))))

(deftest elaborate-cond-body-less-clause
  ;; (TEST) returns the test's value: the test is bound once, to a fresh name.
  (let* ((out (elaborate '(cond (x))))
         (tmp ($e4-tmp out)))
    (assert-equal out (list 'let (list (list tmp '(global x)))
                            (list 'if '(lex 0 0) '(lex 0 0) '(quote nil)))))
  ;; (cond (nil) (2 3)): a falsy body-less test falls through to the next clause.
  (let* ((out (elaborate '(cond (nil) (2 3))))
         (tmp ($e4-tmp out)))
    (assert-equal out (list 'let (list (list tmp '(quote nil)))
                            (list 'if '(lex 0 0) '(lex 0 0)
                                  '(if (quote 2) (quote 3) (quote nil))))))
  ;; (cond (x) (y)): the second temporary is one frame further in, inside the
  ;; else branch of the first.
  (let* ((out (elaborate '(cond (x) (y))))
         (t1 ($e4-tmp out))
         (else (car (cdr (cdr (cdr (caddr out))))))
         (t2 ($e4-tmp else)))
    (assert-equal out (list 'let (list (list t1 '(global x)))
                            (list 'if '(lex 0 0) '(lex 0 0)
                                  (list 'let (list (list t2 '(global y)))
                                        (list 'if '(lex 0 0) '(lex 0 0) '(quote nil))))))))

(deftest elaborate-and-shapes
  (assert-nil ($elab-check
    '(((and) . (quote t))
      ((and 1) . (quote 1))
      ((and nil) . (quote nil))
      ((and 1 2) . (if (quote 1) (quote 2) (quote nil)))
      ((and 1 2 3) . (if (quote 1) (if (quote 2) (quote 3) (quote nil)) (quote nil)))
      ((lambda (x) (and x x)) . (lambda (x) (if (lex 0 0) (lex 0 0) (quote nil)))))))
  ;; the operands after the first are reached only when it is truthy
  (assert-equal (elaborate '(and x y)) '(if (global x) (global y) (quote nil))))

(deftest elaborate-or-shapes
  (assert-nil ($elab-check '(((or) . (quote nil)) ((or 1) . (quote 1)))))
  ;; (or 1 2): the first operand is bound once and both tested and returned
  (let* ((out (elaborate '(or 1 2)))
         (tmp ($e4-tmp out)))
    (assert-equal out (list 'let (list (list tmp '(quote 1)))
                            (list 'if '(lex 0 0) '(lex 0 0) '(quote 2)))))
  ;; (or 1 2 3): the second temporary sits in the else branch of the first
  (let* ((out (elaborate '(or 1 2 3)))
         (t1 ($e4-tmp out))
         (else (car (cdr (cdr (cdr (caddr out))))))
         (t2 ($e4-tmp else)))
    (assert-equal out (list 'let (list (list t1 '(quote 1)))
                            (list 'if '(lex 0 0) '(lex 0 0)
                                  (list 'let (list (list t2 '(quote 2)))
                                        (list 'if '(lex 0 0) '(lex 0 0) '(quote 3)))))))
  ;; a user variable U, referenced inside the temporary's frame, is (lex 1 0)
  (let* ((out (elaborate '(lambda (u) (or nil u))))
         (tmp ($e4-tmp (caddr out))))
    (assert-equal out (list 'lambda '(u)
                            (list 'let (list (list tmp '(quote nil)))
                                  (list 'if '(lex 0 0) '(lex 0 0) '(lex 1 0)))))))

;; Each test (and each operand) appears exactly once in the output, so it is
;; evaluated exactly once: the count of (global S) equals S's count in the form.
(deftest elaborate-cond-and-or-evaluate-each-test-once
  (dolist (form '((cond (a)) (cond (a 1) (b)) (cond (nil) (a 1)) (cond (a b) (c))
                  (cond (a (or b c)) (c))
                  (and a b c) (or a b c) (or a (and b c)) (or (cond (a)) b)))
    (let ((out (elaborate form)))
      (dolist (s '(a b c))
        (assert-equal ($e4-count (list 'global s) out) ($e4-count s form))))))

(deftest elaborate-cond-and-or-errors
  (assert-equal ($elab-err '(and . 1)) "elaborate: and operands must be a proper list")
  (assert-equal ($elab-err '(or nil . 2)) "elaborate: or operands must be a proper list")
  (assert-equal ($elab-err '(cond . 1)) "elaborate: cond operands must be a proper list")
  (dolist (form '((cond nil) (cond ()) (cond (1 . 2)) (cond (nil 1) (2 . 3))))
    (assert-equal ($elab-err form) "elaborate: cond clause must be a non-empty proper list")))

;; COND, AND and OR are special forms by head only: their operand names are
;; ordinary variables, so (let ((or 1)) (or or)) is 1 in the reference.
(deftest elaborate-cond-and-or-names-are-variables
  (assert-nil ($elab-check
    '(((let ((or 1)) (or or)) . (let ((or (quote 1))) (lex 0 0)))
      ((let ((and 1)) (and and)) . (let ((and (quote 1))) (lex 0 0))))))
  (assert-nil ($elab-check '(((let ((cond 1)) cond) . (let ((cond (quote 1))) (lex 0 0)))))))

;; ---- E11 (#904): macros expand at elaboration time ----------------------
;; A form whose head names a macro visible in the global environment, and is
;; not lexically bound, is expanded (repeatedly) and the expansion elaborated.
;; Stdlib macros whose expansions use forms E6..E13 have not handled yet
;; (DEFUN expands to applications such as PUTP, DOLIST to WHILE) still signal
;; `unsupported form`: that error comes from the expansion, so it is checked
;; against the elaboration of the expansion.

(defmacro $e11-quote (x) (list 'quote x))
(defmacro $e11-when-one (c) (list 'when c 1))
(defmacro $e11-twice (c) (list '$e11-when-one (list '$e11-when-one c)))
(defmacro $e11-reenter (x) (list 'quote (elaborate x)))

(deftest elaborate-macro-when
  (assert-nil ($elab-check
    '(((when a b) . (if (global a) (global b) (quote nil)))
      ((when a b c) . (if (global a) (seq (global b) (global c)) (quote nil)))))))

(deftest elaborate-macro-user-defmacro
  (assert-nil ($elab-check
    '((($e11-quote (1 2)) . (quote (1 2)))
      (($e11-quote x) . (quote x))
      (($e11-when-one a) . (if (global a) (quote 1) (quote nil)))
      ;; repeated expansion: the expansion's head is itself a macro, twice
      (($e11-twice a) . (if (if (global a) (quote 1) (quote nil))
                            (quote 1)
                            (quote nil)))
      ((unless a b) . (if (global a) (quote nil) (global b)))))))

(deftest elaborate-macro-keeps-scope
  (assert-nil ($elab-check
    '(((lambda (x) (when x x)) . (lambda (x) (if (lex 0 0) (lex 0 0) (quote nil))))
      ((let ((y 1)) ($e11-when-one y)) . (let ((y (quote 1)))
                                             (if (lex 0 0) (quote 1) (quote nil))))))))

;; A lexically bound name is a variable, not a macro: the reference calls the
;; let-bound function, it does not expand.
(deftest elaborate-macro-shadowed-by-lexical-binding
  (assert-nil ($elab-check
    '(((let (($e11-quote (lambda (x) x))) $e11-quote)
       . (let (($e11-quote (lambda (x) (lex 0 0)))) (lex 0 0))))))
  ;; the head is a variable, so this is an application: a DISPATCH (#905)
  (assert-equal (elaborate '(let (($e11-quote 1)) ($e11-quote 5)))
                '(let (($e11-quote (quote 1))) (dispatch (lex 0 0) 5)))
  (assert-equal (elaborate '(lambda (when) (when a b)))
                '(lambda (when) (dispatch (lex 0 0) a b))))

;; The macro body may call ELABORATE: no state is shared across calls.
(deftest elaborate-macro-reentrant
  (assert-equal (elaborate '($e11-reenter (when a 1)))
                '(quote (if (global a) (quote 1) (quote nil))))
  (assert-nil ($elab-check
    '(((lambda (x) (when x ($e11-reenter (lambda (y) y))))
       . (lambda (x) (if (lex 0 0) (quote (lambda (y) (lex 0 0))) (quote nil))))))))

(defmacro $e11-def (n v) (list 'def n v))
(deftest elaborate-macro-expands-to-definitions
  ;; the DEF is reached only through expansion (E11 + E6)
  (assert-equal (elaborate '($e11-def e11g 1))
                '(seq (set! (global e11g) (quote 1)) (quote e11g))))

(deftest elaborate-macro-stdlib-expansions-are-observed
  ;; DEFUN: the whole form needs applications (PUTP, #905), but the DEF that the
  ;; expansion contains elaborates, and is exactly what expansion produced.
  (let ((exp (macroexpand '(defun e11f (x) x))))
    (assert-equal (car exp) 'progn)
    (assert-equal (elaborate (car (cddr exp)))
                  '(seq (set! (global e11f) (lambda (x) (lex 0 0))) (quote e11f)))
    ;; the whole DEFUN now elaborates: its applications are dispatches
    (assert-true (core-term-p (elaborate '(defun e11f (x) x)))))
  ;; DOLIST: expands to (LET ((G INIT)) (WHILE ...) ()); the LET frame is entered
  ;; (the bound init is elaborated in the outer scope) and the WHILE is a letrec.
  (let* ((exp (macroexpand '(dolist (e11x e11l) e11x)))
         (g (car (car (cadr exp)))))
    (assert-equal (car exp) 'let)
    (assert-equal (elaborate (list 'let (cadr exp) (list 'quote nil)))
                  (list 'let (list (list g '(global e11l))) '(quote nil)))
    ;; WHILE is derived, never a dispatch of a function named WHILE
    (assert-true (core-term-p (elaborate '(dolist (e11x e11l) e11x)))))
  (assert-equal (elaborate '(nosuchmacro 1)) '(dispatch (global nosuchmacro) 1)))

;; A macro body calls ELABORATE while the outer call holds a pending dynamic
;; mark: the outer (dyn *p*) survives (#967's save/restore).
(defmacro $e11-inner (x) (list 'quote (elaborate x)))
(deftest elaborate-macro-reentrant-keeps-pending-dynamic-marks
  (assert-equal (elaborate '(progn (defdynamic e11-p 1) ($e11-inner (defdynamic e11-q 2)) e11-p))
                '(seq (seq (set! (dyn e11-p) (quote 1)) (quote e11-p))
                      (quote (seq (set! (dyn e11-q) (quote 2)) (quote e11-q)))
                      (dyn e11-p)))
  ;; and the inner call's marks do not leak outward
  (assert-equal (elaborate '(progn ($e11-inner (defdynamic e11-q 2)) e11-q))
                '(seq (quote (seq (set! (dyn e11-q) (quote 2)) (quote e11-q))) (global e11-q))))
;; COND/AND/OR temporaries (E4) make SCOPE non-NIL for what they enclose.
(deftest elaborate-def-after-cond-or-frames
  (let ((msg "elaborate: unsupported form (def binds in the current frame; only the root frame is Core, #899)"))
    (assert-equal ($elab-err '(or e6a (def e6b 1))) msg)
    (assert-equal ($elab-err '(cond (e6a) ((def e6b 1)))) msg))
  ;; after the whole form, or in an AND operand, the root is intact
  (assert-equal (elaborate '(and e6a (def e6b 1)))
                '(if (global e6a) (seq (set! (global e6b) (quote 1)) (quote e6b)) (quote nil)))
  (assert-true (core-term-p (elaborate '(progn (or e6a e6c) (def e6b 1))))))

;; ---- HANDLER-CASE (E9, #902, #815) ----
;; (handler-case EXPR (HEAD (VAR) BODY...)) => (handle EXPR ((error VAR BODY)))
;; for ONE clause whose head is ERROR, CONDITION or T (Core `handle` knows
;; only the class ERROR, D8); every other handler-case is unsupported (#815).

(defun $hc-clause (r) (car (caddr r)))

(deftest elaborate-handler-case-one-clause
  (assert-nil ($elab-check
    '(((handler-case 1 (error (e) e)) . (handle (quote 1) ((error e (lex 0 0)))))
      ((handler-case x (error (e) e)) . (handle (global x) ((error e (lex 0 0)))))
      ;; the match-all heads CONDITION and T elaborate to the ERROR class too
      ((handler-case 1 (condition (e) e)) . (handle (quote 1) ((error e (lex 0 0)))))
      ((handler-case 1 (t (e) e)) . (handle (quote 1) ((error e (lex 0 0)))))
      ;; several body forms are a seq; the last is the value
      ((handler-case 1 (error (e) 2 e)) . (handle (quote 1) ((error e (seq (quote 2) (lex 0 0))))))
      ;; no body forms is NIL, as in the reference
      ((handler-case 1 (error (e))) . (handle (quote 1) ((error e (quote nil)))))
      ;; only the first variable is bound; extra variables are ignored
      ((handler-case 1 (error (e a) e)) . (handle (quote 1) ((error e (lex 0 0)))))
      ((handler-case 1 (error (e) (setq e 5) e))
       . (handle (quote 1) ((error e (seq (set! (lex 0 0) (quote 5)) (lex 0 0))))))
      ;; the body sees the handler frame one level out; the expression does not
      ((lambda (x) (handler-case x (error (e) x)))
       . (lambda (x) (handle (lex 0 0) ((error e (lex 1 0))))))
      ;; the handler variable shadows an outer lambda parameter inside the body
      ((lambda (e) (handler-case 1 (error (e) e)))
       . (lambda (e) (handle (quote 1) ((error e (lex 0 0))))))
      ((let ((x 1)) (handler-case x (error (e) x)))
       . (let ((x (quote 1))) (handle (lex 0 0) ((error e (lex 1 0))))))
      ;; a nested handler-case in the expression is elaborated in the outer scope
      ((handler-case (handler-case 1 (error (e) e)) (error (f) f))
       . (handle (handle (quote 1) ((error e (lex 0 0)))) ((error f (lex 0 0)))))
      ((handler-case 1 (error (e) (handler-case 2 (error (f) f))))
       . (handle (quote 1) ((error e (handle (quote 2) ((error f (lex 0 0))))))))
      ;; the inner handler's body sees E one frame further out
      ((handler-case 1 (error (e) (handler-case 2 (error (f) e))))
       . (handle (quote 1) ((error e (handle (quote 2) ((error f (lex 1 0)))))))))))
  (assert-true (core-term-p (elaborate '(handler-case 1 (error (e) (lambda () e)))))))

(deftest elaborate-handler-case-empty-vars-binds-nothing
  ;; an empty variable list, or a NIL first element, gets a fresh name the body
  ;; cannot name, but the frame still counts: X is one level out.
  (let* ((r (elaborate '(let ((x 1)) (handler-case 2 (error () x)))))
         (h (caddr r))
         (clause ($hc-clause h)))
    (assert-equal (car r) 'let)
    (assert-equal (cadr h) '(quote 2))
    (assert-eq (car clause) 'error)
    (assert-true (symbolp (cadr clause)))
    (assert-nil (member (cadr clause) '(x e)))
    (assert-equal (caddr clause) '(lex 1 0))
    (assert-true (core-term-p r)))
  (let* ((r (elaborate '(handler-case 1 (error (nil) 2))))
         (clause ($hc-clause r)))
    (assert-equal (caddr clause) '(quote 2))
    (assert-true (core-term-p r))))

(deftest elaborate-handler-case-rejects-several-clauses
  ;; several clauses are unsupported in Core (handle knows one error class)
  (assert-equal ($elab-err '(handler-case 1 (error (e) 2) (error (f) 3))) "elaborate: unsupported form")
  (assert-equal ($elab-err '(handler-case 1 (error (e) 2) 3)) "elaborate: unsupported form")
  (assert-equal ($elab-err '(handler-case 1 (error (e) 2) (foo (f) 3) (error (g) 4))) "elaborate: unsupported form")
  ;; one clause with a head other than ERROR/CONDITION/T is unsupported too
  (assert-equal ($elab-err '(handler-case 1 (foo (e) e))) "elaborate: unsupported form")
  (assert-equal ($elab-err '(handler-case 1 (1 (e) e))) "elaborate: unsupported form")
  (assert-equal ($elab-err '(handler-case 1)) "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses")
  (assert-equal ($elab-err '(handler-case)) "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses")
  (assert-equal ($elab-err '(handler-case 1 error)) "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses")
  (assert-equal ($elab-err '(handler-case 1 ())) "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses")
  (assert-equal ($elab-err '(handler-case 1 (error))) "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses")
  (assert-equal ($elab-err '(handler-case 1 . 2)) "elaborate: handler-case operands must be a proper list")
  (assert-equal ($elab-err '(handler-case 1 (error e 1))) "elaborate: handler-case variables must be a proper list")
  (assert-equal ($elab-err '(handler-case 1 (error (e) . 2))) "elaborate: handler-case takes an expression and one or more (head (var) ...) clauses"))

(deftest elaborate-handler-case-rejects-bad-binders
  (assert-equal ($elab-err '(handler-case 1 (error (1) 2))) "elaborate: handler-case variable must be a symbol")
  (assert-equal ($elab-err '(handler-case 1 (error ("s") 2))) "elaborate: handler-case variable must be a symbol")
  (assert-equal ($elab-err '(handler-case 1 (error (t) 2))) "elaborate: handler-case variable cannot be T or a keyword")
  (assert-equal ($elab-err '(handler-case 1 (error (:k) 2))) "elaborate: handler-case variable cannot be T or a keyword")
  ;; a dynamic symbol is refused permanently: the reference never makes it visible
  (assert-equal ($elab-err '(progn (defdynamic *hc-dyn* 1) (handler-case 1 (error (*hc-dyn*) 2))))
                "elaborate: unsupported form (binding a dynamic variable in this binder position)"))
;; ---- dynamic binding -> dynbind (E8, #901) ----
(defdynamic *e8-d* 1)
(defdynamic *e8-e* 2)

(deftest elaborate-let-dynamic-vs-lexical
  (assert-nil ($elab-check
    '(;; lexical let: a frame slot, body reads (lex ..)
      ((let ((e8-x 1)) e8-x) . (let ((e8-x (quote 1))) (lex 0 0)))
      ;; dynamic let: dynbind, no frame, body reads (dyn ..)
      ((let ((*e8-d* 1)) *e8-d*) . (dynbind (((dyn *e8-d*) (quote 1))) (dyn *e8-d*)))
      ;; several dynamic binders: parallel, inits in SCOPE (see the OUTER value)
      ((let ((*e8-d* 1) (*e8-e* *e8-d*)) *e8-e*)
       . (dynbind (((dyn *e8-d*) (quote 1)) ((dyn *e8-e*) (dyn *e8-d*))) (dyn *e8-e*)))
      ;; dynamic inits see the enclosing lexical frame, no new frame is pushed
      ((lambda (a) (let ((*e8-d* a)) a))
       . (lambda (a) (dynbind (((dyn *e8-d*) (lex 0 0))) (lex 0 0))))
      ;; a repeated dynamic name: sequential install, later wins, LIFO restore
      ((let ((*e8-d* 1) (*e8-d* 2)) *e8-d*)
       . (dynbind (((dyn *e8-d*) (quote 1)) ((dyn *e8-d*) (quote 2))) (dyn *e8-d*)))
      ;; empty body-less shapes are unchanged
      ((let () 1) . (let () (quote 1))))))
  ;; a closure made inside sees (dyn ..) (call-time value), not a captured slot
  (assert-equal (elaborate '(let ((*e8-d* 5)) (lambda () *e8-d*)))
                '(dynbind (((dyn *e8-d*) (quote 5))) (lambda nil (dyn *e8-d*)))))

(deftest elaborate-let-mixed-binders
  ;; ONE let, a slot per binder in order, the dynamic ones under a fresh name;
  ;; every init is evaluated (in order) before the dynbind installs anything.
  (let ((got (elaborate '(let ((a 1) (*e8-d* 2) (b a) (*e8-e* *e8-d*)) b))))
    (assert-true (core-term-p got))
    (assert-equal (car got) 'let)
    (assert-equal (length (cadr got)) 4)
    (assert-equal (mapcar #'cadr (cadr got))
                  '((quote 1) (quote 2) (global a) (dyn *e8-d*)))
    (assert-equal (car (car (cadr got))) 'a)
    (assert-equal (car (caddr (cadr got))) 'b)
    ;; the dynamic symbols never appear as lexical names
    (assert-nil (member '*e8-d* (mapcar #'car (cadr got))))
    (assert-nil (member '*e8-e* (mapcar #'car (cadr got))))
    (assert-equal (caddr got)
                  '(dynbind (((dyn *e8-d*) (lex 0 1)) ((dyn *e8-e*) (lex 0 3))) (lex 0 2)))))

(deftest elaborate-let-star-dynamic
  (assert-nil ($elab-check
    '(((let* ((*e8-d* 2) (a *e8-d*) (*e8-d* a)) a)
       . (dynbind (((dyn *e8-d*) (quote 2)))
           (let ((a (dyn *e8-d*)))
             (dynbind (((dyn *e8-d*) (lex 0 0))) (lex 0 0)))))
      ((let* ((a 1) (*e8-d* a) (b *e8-d*)) b)
       . (let ((a (quote 1)))
           (dynbind (((dyn *e8-d*) (lex 0 0)))
             (let ((b (dyn *e8-d*))) (lex 0 0))))))))
  (assert-equal (elaborate '(let* () *e8-d*))
                '(let () (dyn *e8-d*))))

(deftest elaborate-lambda-dynamic-params
  ;; the parameter slot is a fresh lexical name; the body rebinds the dynamic
  ;; symbol to it, so closures called in the body see it (reference: dynamic)
  (let ((got (elaborate '(lambda (a *e8-d* &rest r) *e8-d*))))
    (assert-true (core-term-p got))
    (assert-equal (car got) 'lambda)
    (assert-equal (car (cadr got)) 'a)
    (assert-true ($e7-uninterned-p (cadr (cadr got))))
    (assert-equal (cddr (cadr got)) 'r)
    (assert-equal (caddr got) '(dynbind (((dyn *e8-d*) (lex 0 1))) (dyn *e8-d*))))
  (let ((got (elaborate '(lambda (a &rest *e8-d*) a))))
    (assert-true (core-term-p got))
    (assert-true ($e7-uninterned-p (cdr (cadr got))))
    (assert-equal (caddr got) '(dynbind (((dyn *e8-d*) (lex 0 1))) (lex 0 0))))
  (let ((got (elaborate '(lambda *e8-d* *e8-d*))))
    (assert-true (core-term-p got))
    (assert-true ($e7-uninterned-p (cadr got)))
    (assert-equal (caddr got) '(dynbind (((dyn *e8-d*) (lex 0 0))) (dyn *e8-d*))))
  ;; lexical parameters are unchanged
  (assert-equal (elaborate '(lambda (a b) b)) '(lambda (a b) (lex 0 1)))
  (assert-equal ($elab-err '(lambda (*e8-d* *e8-d*) 1))
                "elaborate: duplicate parameter in lambda parameter list"))

;; binder status is fixed before the inits: a defdynamic in an init does not
;; change how THIS binder list binds, but later forms see it as dynamic.
(deftest elaborate-let-binder-status-changing-in-init-refused
  (let ((msg "elaborate: unsupported form (a binder became dynamic while its binding form was elaborated)"))
    ;; the reference decides at bind time: (let ((*z* (progn (defdynamic *z* 1) 7))) (rdz))
    ;; reads 7; a status fixed before the init would read 1.  Refused instead.
    (assert-equal ($elab-err '(let ((*e8-late* (progn (defdynamic *e8-late* 1) 7))) *e8-late*)) msg)
    (assert-equal ($elab-err '(let ((a 1) (*e8-late2* (defdynamic *e8-late2* 1))) a)) msg)
    ;; an init marking a LATER binder, and the let* forms
    (assert-equal ($elab-err '(let ((a (defdynamic *e8-late3* 1)) (*e8-late3* 2)) a)) msg)
    (assert-equal ($elab-err '(let* ((a (defdynamic *e8-late4* 1)) (*e8-late4* 2)) a)) msg)
    (assert-equal ($elab-err '(let* ((*e8-late5* (defdynamic *e8-late5* 1))) 1)) msg))
  ;; a defdynamic in an init of an unrelated name is fine
  (assert-true (core-term-p (elaborate '(let ((a (defdynamic *e8-other* 1))) a))))
  (setq $elab-pending nil))

;; A mixed let whose init CALLS a function that reads the dynamic variable: the
;; init runs before any binding is installed, the body after.  Reference result
;; first, then the shape that realises it.
(defdynamic *e8-rd* 1)
(defun $e8-rd () *e8-rd*)

(deftest elaborate-let-mixed-init-reads-dynamic-end-to-end
  (assert-equal (let ((a ($e8-rd)) (*e8-rd* 2) (b ($e8-rd))) (list a b ($e8-rd)))
                '(1 1 2))
  (let ((got (elaborate '(let ((a ($e8-rd)) (*e8-rd* 2) (b ($e8-rd))) (list a b ($e8-rd))))))
    (assert-true (core-term-p got))
    (assert-equal (car got) 'let)
    ;; the inits (slots 0 and 2) are calls evaluated by the let, outside the dynbind
    (assert-equal (car (cadr (car (cadr got)))) 'dispatch)
    (assert-equal (car (cadr (caddr (cadr got)))) 'dispatch)
    (assert-equal (car (caddr got)) 'dynbind)
    (assert-equal (cadr (caddr got)) '(((dyn *e8-rd*) (lex 0 1))))))

;; ---- E12 (#905): app / opapp / dispatch ------------------------------------

;; A literal (lambda ...) operator is statically an applicative: APP, operands
;; elaborated (left to right) like any other term.
(deftest elaborate-app-literal-lambda
  (assert-nil ($elab-check
    '((((lambda (x) x) 1) . (app (lambda (x) (lex 0 0)) (quote 1)))
      (((lambda (x y) y) 1 2) . (app (lambda (x y) (lex 0 1)) (quote 1) (quote 2)))
      (((lambda () 7)) . (app (lambda () (quote 7))))
      ;; operands are TERMS: variables resolve, nested calls classify
      ((lambda (z) ((lambda (x) x) z)) . (lambda (z) (app (lambda (x) (lex 0 0)) (lex 0 0))))
      (((lambda (x) x) ((lambda (y) y) 3))
       . (app (lambda (x) (lex 0 0)) (app (lambda (y) (lex 0 0)) (quote 3))))))))

;; A literal (vau ...) / ($vau ...) operator is statically an operative: OPAPP,
;; its operands plain data (D4), unelaborated.
(deftest elaborate-opapp-literal-vau
  (assert-nil ($elab-check
    '((((vau (a e) a) (+ 1 2)) . (opapp (vau (a e) (lex 0 0)) (+ 1 2)))
      ((($vau (a e) e) x "s" 4) . (opapp (vau (a e) (lex 0 1)) x "s" 4))
      (((vau (a e) a)) . (opapp (vau (a e) (lex 0 0))))
      ;; operands are data even when they are special forms or macro calls
      (((vau (a e) a) (when t 1) (if)) . (opapp (vau (a e) (lex 0 0)) (when t 1) (if)))))))

;; Anything else is unknown at elaboration time: DISPATCH, operands as data.
(deftest elaborate-dispatch-unknown-operator
  (assert-nil ($elab-check
    '(((e12g 1 (car x)) . (dispatch (global e12g) 1 (car x)))
      ((e12g) . (dispatch (global e12g)))
      ;; a lexical variable, whatever it is bound to
      ((lambda (f) (f 1 2)) . (lambda (f) (dispatch (lex 0 0) 1 2)))
      ;; an operative passed through a variable is a DISPATCH, not an OPAPP
      ((let ((o (vau (a e) a))) (o (+ 1 2)))
       . (let ((o (vau (a e) (lex 0 0)))) (dispatch (lex 0 0) (+ 1 2))))
      ;; an operator that is itself a call, or a non-symbol atom
      (((e12g 1) 2) . (dispatch (dispatch (global e12g) 1) 2))
      ((1 2) . (dispatch (quote 1) 2))
      ;; funcall is an ordinary global function
      ((funcall e12g 1) . (dispatch (global funcall) e12g 1))
      ;; a global fexpr/function known NOW is still DISPATCH: it can be redefined
      ((e12-known 5) . (dispatch (global e12-known) 5))))))

(defexpr e12-known (a) a)

;; A lexically shadowed non-special name is a variable; a special-form name is not.
(deftest elaborate-dispatch-shadowed-names
  (assert-equal (elaborate '(let ((car (lambda (x) 9))) (car 1)))
                '(let ((car (lambda (x) (quote 9)))) (dispatch (lex 0 0) 1)))
  ;; special forms are recognised by name even when shadowed (reference, Lean)
  (assert-equal ($elab-err '(lambda (macro) (macro (a) a))) "elaborate: unsupported form"))

;; Every elaborated application is a well-formed Core term.
(deftest elaborate-applications-are-core-terms
  (dolist (f '(((lambda (x) x) 1) ((vau (a e) a) q) (g 1 2) (let ((o (vau (a e) a))) (o 1))
               (lambda (f) (f (f 1))) ((lambda (x) (g x)) (h)) ((vau (a e) ((vau (b d) b) a)) z)))
    (assert-true (core-term-p (elaborate f)))))

(deftest elaborate-call-errors
  (assert-equal ($elab-err '(g 1 . 2)) "elaborate: call operands must be a proper list")
  (assert-equal ($elab-err '(g 1.5)) "elaborate: operand is not a Core datum")
  ;; the operator of an APP is elaborated: a bad lambda is an error
  (assert-equal ($elab-err '((lambda) 1)) "elaborate: lambda requires a parameter list")
  ;; vau shape errors
  (assert-equal ($elab-err '(vau (a) 1)) "elaborate: vau parameter list must have exactly two symbols (operands env)")
  (assert-equal ($elab-err '(vau (a a) 1)) "elaborate: duplicate parameter in vau parameter list")
  (assert-equal ($elab-err '(vau (a e))) "no error")
  ;; an operands parameter TREE is outside Core: unsupported, not a shape error
  (let ((msg "elaborate: unsupported form (a vau operands parameter tree: Core vau takes two symbols)"))
    (assert-equal ($elab-err '(vau ((a) e) a)) msg)
    (assert-equal ($elab-err '(vau ((a . b) e) a)) msg)
    (assert-equal ($elab-err '(vau (() e) 1)) msg)
    (assert-equal ($elab-err '(vau ((a (b &rest c)) e) a)) msg))
  ;; without two items the parameter list is malformed, tree or not
  (let ((msg "elaborate: vau parameter list must have exactly two symbols (operands env)"))
    (assert-equal ($elab-err '(vau ((a)) 1)) msg)
    (assert-equal ($elab-err '(vau ((a) e f) 1)) msg)
    (assert-equal ($elab-err '(vau (nil) 1)) msg))
  (assert-nil (core-subset-p '(vau ((a) e) a)))
  (assert-nil (core-subset-p '(progn (def f (vau ((a) e) a)) 1)))
  (assert-equal (core-subset-p '(vau (a e) a)) t))

;; ---- E13 (#906): typed definition forms elaborate to untyped Core ----------
;; The typed forms add annotations, not terms (#889).  DEFUN-TYPED and DEFUN*
;; elaborate as the untyped DEFUN they name, so the test that matters is the
;; equality of the two elaborations; the stripping is tested separately.

(deftest e13-strip-defun-typed-drops-annotations
  (assert-equal ($elab-strip-defun-typed '(defun-typed (f int64) ((x int64) (y int64)) (+ x y)))
                '(defun f (x y) (progn (+ x y))))
  (assert-equal ($elab-strip-defun-typed '(defun-typed (g int64) () (quote 1)))
                '(defun g () (progn (quote 1)))))

;; The reference's reading of a defun* head (eval_defun_star, parse_star_params):
;; a docstring only directly after the name; classic, flat and typed parameter
;; styles; a simple type keyword as the return type; `integer` is no type.
(deftest e13-strip-defun-star-reference-reading
  (dolist (p '(((defun* f (x) (+ x 1)) (defun f (x) (progn (+ x 1))))
               ((defun* f ((x int64)) (if x 1 2)) (defun f (x) (progn (if x 1 2))))
               ((defun* f ((x int64)) int64 (+ x 1)) (defun f (x) (progn (+ x 1))))
               ((defun* f x (y int64) (if x y x)) (defun f (x y) (progn (if x y x))))
               ((defun* f x int64 (+ x 1)) (defun f (x) (progn (+ x 1))))
               ((defun* f "doc" (x) (+ x 1)) (defun f (x) "doc" (progn (+ x 1))))
               ((defun* f () 1) (defun f () (progn 1)))
               ;; `integer` is not a type: the classic arglist (x integer) has two parameters
               ((defun* f (x integer) (if x 1 2)) (defun f (x integer) (progn (if x 1 2))))))
    (assert-equal ($elab-strip-defun-star (car p)) (cadr p))))

(deftest e13-defun-star-reference-errors
  ;; a single parameter followed by a bare symbol: the reference reads the symbol
  ;; as a second parameter and finds no body
  (assert-equal ($elab-err '(defun* f (x) x)) "elaborate: defun*: F has no body forms")
  (assert-equal ($elab-err '(defun* f (x) int64)) "elaborate: defun*: F has no body forms")
  (assert-equal ($elab-err '(defun* f (x &rest y) (+ x y)))
                "elaborate: unsupported form (defun*: lambda-list markers are not reproduced)")
  (assert-equal ($elab-err '(defun* 1 (x) (+ x 1))) "elaborate: defun* requires a symbol name"))

(deftest e13-typed-definitions-elaborate-as-untyped
  ;; same Core term as the untyped counterpart (both sides go through DEFUN)
  (dolist (p '(((defun-typed (f int64) ((x int64)) (if x 1 2)) (defun f (x) (if x 1 2)))
               ((defun-typed (g int64) ((x int64) (y int64)) (if x y x)) (defun g (x y) (if x y x)))
               ((defun* f (x) (if x 1 2)) (defun f (x) (if x 1 2)))
               ((defun* f ((x int64)) int64 (if x 1 2)) (defun f (x) (if x 1 2)))
               ((defun* f "doc" (x) (if x 1 2)) (defun f (x) "doc" (if x 1 2)))
               ((defun* f x (y int64) (if x y x)) (defun f (x y) (if x y x)))
               ((defun* f () 1) (defun f () 1))))
    (assert-equal (elaborate (car p)) (elaborate (cadr p)))
    (assert-true (core-term-p (elaborate (car p))))))

(deftest e13-typed-definition-nested-matches-untyped
  ;; below the root frame DEFUN is unsupported for the same reason in both
  (assert-equal ($elab-err '(lambda (z) (defun-typed (f int64) ((x int64)) (if x 1 2))))
                ($elab-err '(lambda (z) (defun f (x) (if x 1 2)))))
  (assert-equal ($elab-err '(lambda (z) (defun* f (x) (if x 1 2))))
                ($elab-err '(lambda (z) (defun f (x) (if x 1 2))))))

(deftest e13-typed-definition-errors
  (assert-equal ($elab-err '(defun-typed f ((x int64)) x))
                "elaborate: defun-typed: typed signature must be (name return-type)")
  (assert-equal ($elab-err '(defun-typed (f int64) (x) x))
                "elaborate: defun-typed: each parameter must be (name type)")
  (assert-equal ($elab-err '(defun-typed (f int64) ((x int64))))
                "elaborate: defun-typed: no body forms")
  (assert-equal ($elab-err '(defun-typed (f int64)))
                "elaborate: defun-typed takes a typed signature, a parameter list and a body"))

(deftest e13-declare-typed-unsupported
  ;; The reference's declare-typed is a checker-registry effect: it keeps an
  ;; existing typed body (`(defun-typed (f int64) ((x int64)) x)`, then
  ;; `(declare-typed (f int64) ((x int64)))`, then `(f 1)` is 1) and binds a
  ;; membrane only when none exists.  No Core term reproduces both.
  (assert-equal ($elab-err '(declare-typed (f int64) ((x int64))))
                "elaborate: unsupported form (declare-typed is a checker-registry effect: it keeps an existing typed body and binds a membrane only when none exists; not a Core term)")
  (assert-equal ($elab-err '(lambda (z) (declare-typed (f int64) ((x int64)))))
                "elaborate: unsupported form (declare-typed is a checker-registry effect: it keeps an existing typed body and binds a membrane only when none exists; not a Core term)"))

;; Forms that have no Core term signal, with the reason.
(deftest e13-check-type-jit-optimize-defstruct-typed-unsupported
  (assert-equal ($elab-err '(check-type f int64))
                "elaborate: unsupported form (check-type is a static query: its operand is not evaluated and its result is a checker string, not a Core value, #791)")
  (assert-equal ($elab-err '(jit-optimize f))
                "elaborate: unsupported form (jit-optimize rebinds a function to a typed membrane and returns a status string, not a Core term)")
  (assert-equal ($elab-err '(declare-typed (f int64) ((x int64))))
                "elaborate: unsupported form (declare-typed is a checker-registry effect: it keeps an existing typed body and binds a membrane only when none exists; not a Core term)")
  (assert-equal ($elab-err '(defstruct-typed s (x int64)))
                "elaborate: unsupported form (defstruct-typed registers a struct in the checker's registry, not a Core term)"))

;; ---- E10 (#903): with-capabilities -> fence ----

(deftest elaborate-with-capabilities-literal
  (assert-nil ($elab-check
    '(((with-capabilities '(shell read-fs) 1) . (fence (shell read-fs) (quote 1)))
      ((with-capabilities '(shell)) . (fence (shell) (quote nil)))
      ((with-capabilities '() 1 2) . (fence () (seq (quote 1) (quote 2))))
      ((with-capabilities nil 1) . (fence () (quote 1)))
      ((with-capabilities '(shell) (car x)) . (fence (shell) (dispatch (global car) x)))))))

(deftest elaborate-with-capabilities-nested
  (assert-nil ($elab-check
    '(((with-capabilities '(shell read-fs) (with-capabilities '(read-fs) 1))
       . (fence (shell read-fs) (fence (read-fs) (quote 1))))
      ((with-capabilities '(a) 1 (with-capabilities '(b) 2))
       . (fence (a) (seq (quote 1) (fence (b) (quote 2)))))))))

(deftest elaborate-with-capabilities-rejections
  ;; computed list: outside the Core subset
  (let ((msg "elaborate: unsupported form (with-capabilities needs a literal quoted list of symbols, #903)"))
    (assert-equal ($elab-err '(with-capabilities (list 'shell) 1)) msg)
    (assert-equal ($elab-err '(with-capabilities caps 1)) msg)
    (assert-equal ($elab-err '(with-capabilities 'shell 1)) msg))
  ;; non-symbol elements, as the reference
  (assert-equal ($elab-err '(with-capabilities '("SHELL") 1))
                "elaborate: with-capabilities capabilities must be symbols")
  (assert-equal ($elab-err '(with-capabilities '(a . b) 1))
                "elaborate: with-capabilities capabilities must be symbols")
  (assert-equal ($elab-err '(with-capabilities))
                "elaborate: with-capabilities takes a capability list and a proper body")
  (assert-equal ($elab-err '(with-capabilities '(a) . 1))
                "elaborate: with-capabilities takes a capability list and a proper body"))

(deftest elaborate-with-fuel-rejected
  (assert-equal ($elab-err '(with-fuel 100 1)) "elaborate: unsupported form")
  (assert-equal ($elab-err '(with-capabilities '(a) (with-fuel 1 2))) "elaborate: unsupported form"))

;; Maintainer decision (#903): a surface call never becomes PRIM, so a program
;; that redefines a D3 name still gets the redefinition.  Each D3 name is
;; classified by #905's rule (a global operator is a DISPATCH of its cell).
(defun $e10-has-prim (x)
  (cond ((atom x) nil)
        ((eq (car x) 'prim) t)
        ((eq (car x) 'quote) nil)
        (t (or ($e10-has-prim (car x)) ($e10-has-prim (cdr x))))))

(deftest elaborate-surface-d3-calls-are-never-prim
  (let ((bad nil))
    (dolist (nm '(cons car cdr eq atom null + - * < = eval the-environment
                  make-environment environment-lookup environment-define error))
      (let ((got (elaborate (list nm 1 (list 'quote 'q)))))
        (unless (and (equal got (list 'dispatch (list 'global nm) 1 '(quote q)))
                     (core-term-p got) (not ($e10-has-prim got)))
          (setq bad (cons (list nm got) bad)))))
    (assert-nil bad)))

(deftest elaborate-redefined-d3-name-is-not-prim
  (let ((got (elaborate '(progn (def car (lambda (x) 'mine)) (car '(1 2))))))
    (assert-nil ($e10-has-prim got))
    (assert-true (core-term-p got))
    (assert-equal (car (cdr (cdr got)))
                  '(dispatch (global car) (quote (1 2)))))
  (let ((got (elaborate '(progn (setq car cdr) (car '(1 2))))))
    (assert-nil ($e10-has-prim got))))

(deftest elaborate-d3-call-in-fence-and-shadowing
  (assert-equal (elaborate '(with-capabilities '(read-fs) (car a)))
                '(fence (read-fs) (dispatch (global car) a)))
  ;; a lexically shadowed D3 name is a variable call, never a prim
  (assert-nil ($e10-has-prim (elaborate '(let ((car (lambda (x) x))) (car 2))))))

;; ---------------------------------------------------------------------------
;; CORE-EVAL (R1, #907): (core-eval (elaborate F)) agrees with (eval F).

;; The forms that touch a global are run twice (reference, then Core); each
;; run starts from a reset cell, so the two see the same state.
(def $ce-cells '($ce-g $ce-h $ce-d1 $ce-d2 $ce-d3 $ce-d4 $ce-d5
                 *ce-dyn1* *ce-dyn2* *ce-dyn3*))

(defun $ce-reset ()
  (dolist (c $ce-cells) (set c 'unset))
  (set '$ce-g 10)
  (set '$ce-h 20))

(defun $ce-snapshot ()
  (mapcar (lambda (c) (eval c)) $ce-cells))

(defun $ce-outcome (thunk)
  "The value of THUNK, or (ERROR MESSAGE) when it signals."
  (handler-case (funcall thunk) (error (e) (list 'error (error-message e)))))

(defun $ce-both (form)
  "(REFERENCE-VALUE CORE-VALUE CELLS-AFTER-REFERENCE CELLS-AFTER-CORE); an error is (ERROR MESSAGE)."
  ($ce-reset)
  (let* ((r ($ce-outcome (lambda () (eval form $core-genv)))) (rc ($ce-snapshot)))
    ($ce-reset)
    (let* ((c ($ce-outcome (lambda () (core-eval (elaborate form))))) (cc ($ce-snapshot)))
      (list r c rc cc))))

(defun $ce-agree-p (form)
  (let ((v ($ce-both form)))
    (and (equal (car v) (cadr v))
         (equal (car (cddr v)) (cadr (cddr v))))))

(defun $ce-disagreeing (forms)
  (let ((bad nil))
    (dolist (f forms) (if ($ce-agree-p f) nil (setq bad (cons f bad))))
    (reverse bad)))

(deftest core-eval-agrees-with-eval-on-elaborated-forms
  (assert-nil ($ce-disagreeing
    '(;; E1 atoms, E1 quote
      1 -7 "str" nil t :kw (quote nil) (quote x) (quote (a "b" (1 . 2)))
      ;; if, progn
      (if 1 2 3) (if nil 2 3) (if t (if nil 1 2) 3) (if "" 1 2) (if (quote ()) 1 2)
      (progn) (progn 1) (progn 1 2 3)
      ;; setq: globals, returning the last value, several pairs
      (setq) (setq $ce-g 5) (progn (setq $ce-g 1 $ce-h 2) $ce-g) (setq $ce-g (setq $ce-h 7))
      $ce-g (progn (setq $ce-g 3) $ce-g)
      ;; let: parallel, nested, shadowing, repeated name, names that are special forms
      (let ((x 1) (y 2)) x) (let ((x 1) (y 2)) y) (let () 5)
      (let ((x 1)) (let ((x 2) (y x)) y))
      (let ((x 1)) (let ((y x)) (let ((x 9)) y)))
      (let ((x 1) (x 2)) x)
      (let ((if 3)) if)
      (let ((x 1)) (setq x 2) x)
      (let ((x 1)) (let ((y 2)) (setq x 3) (setq y x) y))
      (let ((x 1) (y 2)) (setq x y y 7) x)
      (let ((x $ce-g)) (setq $ce-g 99) x)
      ;; let*
      (let* () 4) (let* ((x 1) (y x)) y) (let* ((x 1) (x (if x 5 6))) x)
      (let* ((a 1) (b a) (c b)) (progn (setq a 9) c))
      ;; cond, and, or
      (cond) (cond (1)) (cond (nil) (2)) (cond (nil 1) (t 2 3)) (cond (nil 1) (nil 2))
      (cond (5 1 2)) (cond ((setq $ce-g 4)) (t 9))
      (and) (and 1) (and 1 2 3) (and 1 nil 3) (and nil (setq $ce-g 0))
      (or) (or 1) (or nil nil) (or nil 2 3) (or 1 (setq $ce-g 0)) (or (cond (nil)) 7)
      (let ((x nil)) (or x (and 1 2)))
      ;; label, def, define, defdynamic: the form's value, then the cell
      (def $ce-d1 3) (progn (def $ce-d2 4) $ce-d2)
      (define (($ce-d3 1) ($ce-d4 2))) (progn (define (($ce-d5 6))) $ce-d5)
      (defdynamic *ce-dyn1* 8) (progn (defdynamic *ce-dyn2* 9) *ce-dyn2*)
      (let ((x 1)) (defdynamic *ce-dyn3* x) *ce-dyn3*))))
  ;; the definitions took effect in the global cells, in both runs
  (assert-equal (progn (eval '(progn (def $ce-d2 4) $ce-d2)) $ce-d2) 4))

;; A closure compares by what it does: apply the reference lambda and the Core
;; closure to the same arguments.
(defun $ce-lambda-agrees (form argss)
  (let ((f (eval form))
        (c (core-eval (elaborate form)))
        (ok t))
    (assert-true (core-closure-p c))
    (assert-nil (core-closure-p f))
    (dolist (args argss)
      (if (equal (apply f args) (core-apply c args)) nil (setq ok nil)))
    ok))

(deftest core-eval-lambda-closures-agree-with-eval
  (assert-true ($ce-lambda-agrees '(lambda () 5) '(nil)))
  (assert-true ($ce-lambda-agrees '(lambda (x) x) '((1) ("s") (nil))))
  (assert-true ($ce-lambda-agrees '(lambda (x y) y) '((1 2))))
  (assert-true ($ce-lambda-agrees '(lambda (x . r) r) '((1) (1 2 3))))
  (assert-true ($ce-lambda-agrees '(lambda (x &rest r) (if r r x)) '((1) (1 2 3))))
  (assert-true ($ce-lambda-agrees '(lambda r r) '(nil (1) (1 2))))
  (assert-true ($ce-lambda-agrees '(lambda (a b . r) (let ((a b) (b a)) b)) '((1 2) (1 2 3))))
  ;; a closure over a parameter: the inner closure sees the outer frame
  (assert-equal (core-apply (core-apply (core-eval (elaborate '(lambda (x) (lambda (y) x)))) '(1)) '(2)) 1)
  (assert-equal (core-apply (core-apply (core-eval (elaborate '(lambda (x) (lambda (y) (setq x y))))) '(1)) '(2)) 2)
  (assert-true ($ce-lambda-agrees '(lambda (x) (setq x 5) x) '((1))))
  (assert-true ($ce-lambda-agrees '(lambda (x) (let ((x 2)) x)) '((1))))
  (assert-true ($ce-lambda-agrees '(lambda (x) (cond ((if x nil 5)) (x 7))) '((1) (nil))))
  (assert-true ($ce-lambda-agrees '(lambda (x y) (or x y)) '((1 2) (nil 2) (nil nil))))
  (assert-true ($ce-lambda-agrees '(lambda (x y) (and x y)) '((1 2) (nil 2) (3 nil))))
  (assert-true ($ce-lambda-agrees '(label f (lambda (x) x)) '((4))))
  ;; the label closure sees itself one frame out
  (assert-equal (elaborate '(label f (lambda (n) f)))
                '(letrec ((f (lambda (n) (lex 1 0)))) (lex 0 0)))
  (let ((c (core-eval (elaborate '(label f (lambda (n) f))))))
    (assert-true (core-closure-p c))
    (assert-true (eq c (core-apply c '(1))))))

;; Applications are not elaborated yet (E12, #905): these are hand-written.
(deftest core-eval-app-and-closures
  ;; app: operator then operands; a closure called with fresh frames each time
  (assert-equal (core-eval '(app (lambda (x y) (lex 0 1)) (quote 1) (quote 2))) 2)
  (assert-equal (core-eval '(app (lambda (x . r) (lex 0 1)) (quote 1) (quote 2) (quote 3))) '(2 3))
  (assert-equal (core-eval '(app (lambda r (lex 0 0)))) nil)
  ;; a closure captures its frame and set! on it is seen by every closure sharing it
  (let ((counter (core-eval '(let ((n (quote 0)))
                               (lambda () (set! (lex 1 0) (prim + (lex 1 0) (quote 1))))))))
    (assert-equal (core-apply counter nil) 1)
    (assert-equal (core-apply counter nil) 2)
    (assert-equal (core-apply counter nil) 3))
  (let ((pair (core-eval '(let ((n (quote 0)))
                            (prim list
                                  (lambda () (set! (lex 1 0) (prim + (lex 1 0) (quote 10))))
                                  (lambda () (lex 1 0)))))))
    (core-apply (car pair) nil)
    (core-apply (car pair) nil)
    (assert-equal (core-apply (cadr pair) nil) 20))
  ;; separate calls get separate frames
  (let ((mk (core-eval '(lambda (n) (lambda () (set! (lex 1 0) (prim + (lex 1 0) (quote 1))))))))
    (let ((a (core-apply mk '(0))) (b (core-apply mk '(100))))
      (core-apply a nil)
      (assert-equal (core-apply a nil) 2)
      (assert-equal (core-apply b nil) 101)))
  ;; letrec recursion through a hand-written app
  (let ((fact '(letrec ((f (lambda (n)
                             (if (prim = (lex 0 0) (quote 0))
                                 (quote 1)
                                 (prim * (lex 0 0)
                                       (app (lex 1 0) (prim - (lex 0 0) (quote 1))))))))
                 (app (lex 0 0) (quote 10)))))
    (assert-equal (core-eval fact) 3628800))
  ;; mutual recursion: the frame is filled in order, all names visible to every initializer
  (assert-equal
    (core-eval '(letrec ((ev (lambda (n) (if (prim = (lex 0 0) (quote 0)) (quote t)
                                              (app (lex 1 1) (prim - (lex 0 0) (quote 1))))))
                         (od (lambda (n) (if (prim = (lex 0 0) (quote 0)) (quote nil)
                                              (app (lex 1 0) (prim - (lex 0 0) (quote 1)))))))
                  (app (lex 0 0) (quote 7))))
    nil)
  ;; a letrec name read before its initializer has run is NIL
  (assert-equal (core-eval '(letrec ((a (quote 1)) (b (lex 0 0))) (lex 0 1))) 1)
  (assert-equal (core-eval '(letrec ((b (lex 0 1)) (a (quote 1))) (lex 0 0))) nil)
  ;; the closure that escapes still sees its letrec frame
  (let ((g (core-eval '(letrec ((f (lambda (n) (if (prim = (lex 0 0) (quote 0)) (quote done)
                                                  (app (lex 1 0) (prim - (lex 0 0) (quote 1)))))))
                         (lex 0 0)))))
    (assert-equal (core-apply g '(5)) 'done))
  ;; prim hands a closure to a host higher-order builtin
  (assert-equal (core-eval '(prim mapcar (lambda (x) (prim * (lex 0 0) (lex 0 0))) (quote (1 2 3))))
                '(1 4 9))
  ;; app of a host function value
  (assert-equal (core-eval '(app (global car) (quote (7 8)))) 7))

(deftest core-eval-globals
  (set '$ce-g 1)
  (assert-equal (core-eval '(global $ce-g)) 1)
  (assert-equal (core-eval '(dyn $ce-g)) 1)
  ;; set! returns the value assigned; (dyn X) and (global X) are the same cell
  (assert-equal (core-eval '(set! (global $ce-g) (quote 2))) 2)
  (assert-equal (core-eval '(dyn $ce-g)) 2)
  (assert-equal (core-eval '(seq (set! (dyn $ce-g) (quote 3)) (global $ce-g))) 3)
  ;; set! of an absent global creates it
  (assert-nil (boundp '$ce-fresh))
  (assert-equal (core-eval '(set! (global $ce-fresh) (quote 8))) 8)
  (assert-equal $ce-fresh 8)
  ;; seq evaluates in order and yields the last value
  (assert-equal (core-eval '(seq (set! (global $ce-g) (quote 1)) (set! (global $ce-g) (quote 2)) (global $ce-g))) 2)
  ;; operand order is left to right, once each
  (set '$ce-g 0)
  (assert-equal (core-eval '(prim list (set! (global $ce-g) (prim + (global $ce-g) (quote 1)))
                                       (set! (global $ce-g) (prim * (global $ce-g) (quote 10)))))
                '(1 10)))

(deftest core-eval-closure-identity-and-host-calls
  ;; a Core closure is a host function: eq sees one value, host code can call it
  (assert-true (core-eval '(let ((f (lambda (x) (lex 0 0)))) (prim eq (lex 0 0) (lex 0 0)))))
  (assert-nil (core-eval '(prim eq (lambda (x) (lex 0 0)) (lambda (x) (lex 0 0)))))
  (let ((c (core-eval '(lambda (x) (prim + (lex 0 0) (quote 1))))))
    (assert-true (functionp c))
    (assert-true (core-closure-p c))
    (assert-equal (funcall c 4) 5)
    (assert-equal (mapcar c '(1 2)) '(2 3))
    (assert-true (eq c (core-closure-function c))))
  (assert-nil (core-closure-p (lambda (x) x)))
  (assert-nil (core-closure-p car))
  (assert-nil (core-closure-p 3))
  (assert-nil (core-closure-p nil))
  ;; two closures with the same code are different closures
  (let ((a (core-eval '(lambda () (quote 1)))) (b (core-eval '(lambda () (quote 1)))))
    (assert-nil (eq a b))
    (assert-true (core-closure-p a))
    (assert-true (core-closure-p b))))

(deftest core-eval-app-rejects-non-functions
  (let ((msg (lambda (tm) (handler-case (core-eval tm) (error (e) (error-message e))))))
    (assert-true (starts-with-p (funcall msg '(app (global when) (quote t) (quote 5)))
                                "Not a function: <macro>"))
    (assert-equal (funcall msg '(app (quote car) (quote (1))))
                  "Not a function: the symbol CAR (pass the function it names with #'CAR)")))

;; Environments carry names, can grow, and have an explicit root (R3, #909).
(deftest core-eval-environments
  (let* ((root (core-make-root))
         (top (core-top-env root)))
    ;; a private root shares nothing with the host
    (assert-nil (boundp '$ce-private))
    (assert-equal (core-eval-in '(set! (global $ce-private) (quote 4)) top) 4)
    (assert-equal (core-eval-in '(dyn $ce-private) top) 4)
    (assert-nil (boundp '$ce-private))
    (assert-equal (core-env-lookup top '$ce-private) 4)
    (assert-equal (handler-case (core-eval-in '(global $ce-other) top) (error (e) (error-message e)))
                  "unbound variable: $CE-OTHER")
    ;; primitives are still the host's
    (assert-equal (core-eval-in '(prim + (quote 1) (quote 2)) top) 3)
    ;; define at the top of a root writes its cell; lookup finds frames by name first
    (core-env-define! top '$ce-d 9)
    (assert-equal (core-eval-in '(global $ce-d) top) 9)
    (assert-nil (boundp '$ce-d))
    ;; a closure made in one root sees that root
    (let ((f (core-eval-in '(lambda () (global $ce-private)) top)))
      (assert-equal (funcall f) 4)
      (core-eval-in '(set! (global $ce-private) (quote 5)) top)
      (assert-equal (funcall f) 5))
    ;; a frame keeps its names and grows
    (let ((frame ($core-make-frame '(a b) (make-array 2))))
      (aset (aref frame 2) 0 1)
      (aset (aref frame 2) 1 2)
      (let ((env ($core-make-env frame nil root)))
        (assert-equal (core-env-lookup env 'a) 1)
        (assert-equal (core-env-lookup env 'b) 2)
        (assert-equal (core-env-lookup env '$ce-private) 5)
        (core-env-define! env 'c 3)
        (assert-equal (core-env-lookup env 'c) 3)
        (assert-equal (core-eval-in '(lex 0 2) env) 3)
        (core-env-define! env 'a 10)
        (assert-equal (core-eval-in '(lex 0 0) env) 10)
        (assert-equal (aref frame 1) '(a b c))))
    ;; lookup is innermost-first across frames
    (let* ((outer ($core-push top '(x) (make-array 1)))
           (inner ($core-push outer '(x) (make-array 1))))
      (aset (aref (aref outer 1) 2) 0 'outer)
      (aset (aref (aref inner 1) 2) 0 'inner)
      (assert-equal (core-env-lookup inner 'x) 'inner)
      (assert-equal (core-eval-in '(lex 1 0) inner) 'outer))))

(defun $ce-fn (x) (* x 10))

;; Since E12 (#905) every surface call elaborates to `dispatch`: the operator's
;; value decides, the operands are forms evaluated in order.  Calls agree with eval.
(deftest core-eval-calls-agree-with-eval
  (assert-nil ($ce-disagreeing
    '((+ 1 2) (car (quote (1 2))) (cons 1 2) (list 1 2 3) (list) (+ (* 2 3) 4)
      (length (quote (1 2 3))) (reverse (quote (1 2 3))) (append (quote (1)) (quote (2)))
      ($ce-fn 3) (+ ($ce-fn 1) ($ce-fn 2))
      (apply + (quote (1 2 3))) (funcall (lambda (x) x) 9)
      (let ((x 3)) (+ x 1))
      (let ((x 1) (y 2)) (list x y (+ x y)))
      (let* ((a 2) (b (* a 3))) (list a b))
      (let ((f (lambda (n) (+ n 1)))) (f 4))
      ((lambda (x y) (list y x)) 1 2)
      ((lambda (x &rest r) r) 1 2 3)
      ((lambda (x) (setq x (+ x 1)) x) 5)
      (let ((x 1)) ((lambda (y) (+ x y)) 2))
      (let ((car cdr)) (car (quote (1 2))))
      (let ((acc 0)) (let ((add (lambda (n) (setq acc (+ acc n))))) (add 1) (add 2) acc))
      ((label f (lambda (n) (if (= n 0) 1 (* n (f (- n 1)))))) 6)
      (let ((compose (lambda (f g) (lambda (x) (f (g x))))))
        ((compose (lambda (x) (* x 2)) (lambda (x) (+ x 1))) 5))
      (mapcar (lambda (x) (* x x)) (quote (1 2 3)))
      (let ((k 10)) (mapcar (lambda (x) (+ x k)) (quote (1 2))))
      (setq $ce-g (+ $ce-g 5))
      (progn (setq $ce-g 1) (+ $ce-g $ce-g))
      (let ((x 5)) (if (> x 3) (quote big) (quote small)))
      (cond ((car (quote (nil))) 1) ((cons 1 2)) (t 3))
      (and (car (quote (1))) (cdr (quote (1 2))))
      (or (car nil) (+ 1 1))
      (let ((n 0)) (list (setq n (+ n 1)) (setq n (* n 10)) n))
      (progn (def $ce-d1 (+ 1 2)) $ce-d1)
      ;; a dispatch inside a lambda body sees the lambda's own frame by name
      (funcall (lambda (a b) (list b a (+ a b))) 1 2)
      ;; errors are the same errors
      (car 1) ((lambda (x) x)) ((lambda (x) x) 1 2) (3 4) (nil 1) (zzq-undefined 1)
      zzq-unbound ((quote car) (quote (1))) ((quote nosuchfn) 1) (when t 5) (funcall when t 5)))))

(defexpr $ce-fx (args) args)
(defmacro $ce-mac (x) x)

(deftest core-eval-dispatch-of-an-operative-is-unsupported
  (assert-true (starts-with-p (handler-case (core-eval (elaborate '($ce-fx a b))) (error (e) (error-message e)))
                              "core-eval: unsupported term"))
  ;; a macro is expanded by the elaborator, so only an fexpr reaches dispatch
  (assert-equal (core-eval (elaborate '($ce-mac 7))) 7))

(deftest core-eval-errors
  (assert-equal (handler-case (core-eval '(global $ce-never-bound)) (error (e) (error-message e)))
                "unbound variable: $CE-NEVER-BOUND")
  (assert-equal (handler-case (core-eval '(app (lambda (x) (lex 0 0)))) (error (e) (error-message e)))
                "lambda: expected 1 argument, got 0")
  (assert-equal (handler-case (core-eval '(app (lambda (x) (lex 0 0)) (quote 1) (quote 2))) (error (e) (error-message e)))
                "lambda: expected 1 argument, got 2")
  (assert-equal (handler-case (core-eval '(app (lambda (x . r) (lex 0 0)))) (error (e) (error-message e)))
                "lambda: expected at least 1 argument, got 0")
  (assert-equal (handler-case (core-eval '(app (quote 3) (quote 1))) (error (e) (error-message e)))
                (handler-case (funcall 3 1) (error (e) (error-message e))))
  (assert-equal (handler-case (core-eval '(app (quote nil))) (error (e) (error-message e)))
                (handler-case (funcall nil 1) (error (e) (error-message e))))
  (assert-equal (handler-case (core-eval '(prim car (quote 1))) (error (e) (error-message e)))
                (handler-case (car 1) (error (e) (error-message e))))
  (assert-equal (handler-case (core-eval '(quote 1 2)) (error (e) (error-message e)))
                "core-eval: not a Core term")
  (assert-equal (handler-case (core-eval 1) (error (e) (error-message e)))
                "core-eval: not a Core term"))
;; ---------------------------------------------------------------------------
;; CORE-EVAL (R2, #908): catch, throw, unwind-protect, dynbind, handle, fence.

(defdynamic *ce2-d* 1)
(defdynamic *ce2-e* 2)
(def $ce2-log nil)
(defun $ce2-note (x) (setq $ce2-log (cons x $ce2-log)) x)

(defun $ce2-err (tm)
  (handler-case (core-eval tm) (error (e) (error-message e))))

;; Hand-written Core: each assertion fails if its clause of $CORE-EV is removed.
(deftest core-eval-catch-throw
  (assert-equal (core-eval '(catch (quote a) (throw (quote a) (quote 5)))) 5)
  ;; no throw: the body's value
  (assert-equal (core-eval '(catch (quote a) (quote 7))) 7)
  ;; the throw leaves the pending computation: the + never runs
  (assert-equal (core-eval '(catch (quote a) (prim + (quote 1) (throw (quote a) (quote 5))))) 5)
  ;; the innermost matching catch takes it; a non-matching one lets it pass
  (assert-equal (core-eval '(catch (quote a) (prim + (quote 10) (catch (quote b) (throw (quote a) (quote 1)))))) 1)
  (assert-equal (core-eval '(catch (quote a) (prim + (quote 10) (catch (quote a) (throw (quote a) (quote 1)))))) 11)
  ;; tags are compared with EQUAL, not EQ
  (assert-equal (core-eval '(catch (quote "s") (throw (quote "s") (quote 3)))) 3)
  (assert-equal (core-eval '(catch (quote (1 2)) (throw (quote (1 2)) (quote 4)))) 4)
  ;; tag and value are evaluated, the tag first, once each
  (set '$ce2-log nil)
  (assert-equal (core-eval '(catch (prim $ce2-note (quote a))
                              (throw (prim $ce2-note (quote a)) (prim $ce2-note (quote v)))))
                'v)
  (assert-equal (reverse $ce2-log) '(a a v))
  ;; a throw out of a closure called inside the catch
  (assert-equal (core-eval '(catch (quote k)
                              (app (lambda (f) (app (lex 0 0) (quote 9)))
                                   (lambda (x) (throw (quote k) (prim list (lex 0 0)))))))
                '(9))
  ;; an error in the tag form passes on and the body is not run
  (set '$ce2-log nil)
  (assert-equal ($ce2-err '(catch (prim car (quote 1)) (prim $ce2-note (quote ran))))
                (handler-case (car 1) (error (e) (error-message e))))
  (assert-nil $ce2-log)
  ;; an error in the body passes through a catch
  (assert-equal ($ce2-err '(catch (quote a) (global $ce2-never-bound)))
                "unbound variable: $CE2-NEVER-BOUND"))

(deftest core-eval-unwind-protect
  (set '$ce2-log nil)
  (assert-equal (core-eval '(unwind-protect (prim $ce2-note (quote body)) (prim $ce2-note (quote clean)))) 'body)
  (assert-equal (reverse $ce2-log) '(body clean))
  ;; the cleanup runs on a throw, and the throw is still delivered
  (set '$ce2-log nil)
  (assert-equal (core-eval '(catch (quote a)
                              (unwind-protect (throw (quote a) (quote 1)) (prim $ce2-note (quote clean)))))
                1)
  (assert-equal $ce2-log '(clean))
  ;; ... and on an error, which is still signalled
  (set '$ce2-log nil)
  (assert-equal ($ce2-err '(unwind-protect (prim car (quote 1)) (prim $ce2-note (quote clean))))
                (handler-case (car 1) (error (e) (error-message e))))
  (assert-equal $ce2-log '(clean))
  ;; the cleanup's own value, error or throw never replaces the body's outcome
  (assert-equal (core-eval '(unwind-protect (quote 1) (quote 2))) 1)
  (assert-equal ($ce2-err '(unwind-protect (prim error (quote "a")) (prim error (quote "b")))) "a")
  (assert-equal (core-eval '(catch (quote a) (unwind-protect (throw (quote a) (quote 1)) (throw (quote a) (quote 2))))) 1)
  ;; the cleanup's store effects stay
  (assert-equal (core-eval '(let ((n (quote 0)))
                              (seq (unwind-protect (quote 1) (set! (lex 0 0) (quote 5))) (lex 0 0))))
                5)
  ;; the cleanup does not run when the body is never started: an error in the
  ;; enclosing tag form precedes the whole term
  (set '$ce2-log nil)
  ($ce2-err '(catch (prim car (quote 1)) (unwind-protect (quote 1) (prim $ce2-note (quote clean)))))
  (assert-nil $ce2-log))

(deftest core-eval-handle
  (assert-equal (core-eval '(handle (quote 1) ((error e (quote 2))))) 1)
  ;; the handler body sees the condition in a fresh frame over the env
  (assert-equal (core-eval '(handle (prim car (quote 1)) ((error e (prim error-message (lex 0 0))))))
                (handler-case (car 1) (error (e) (error-message e))))
  (assert-equal (core-eval '(let ((z (quote 8)))
                              (handle (prim error (quote "boom")) ((error e (prim list (prim error-message (lex 0 0)) (lex 1 0)))))))
                '("boom" 8))
  ;; the handler runs after the body's effects
  (assert-equal (core-eval '(let ((n (quote 0)))
                              (handle (seq (set! (lex 0 0) (quote 1)) (prim error (quote "x")))
                                      ((error e (lex 1 0))))))
                1)
  ;; a throw is not a condition: it passes through handle
  (assert-equal (core-eval '(catch (quote a) (handle (throw (quote a) (quote 3)) ((error e (quote 4)))))) 3)
  ;; the first clause of class ERROR; a clause of another class never matches
  (assert-equal (core-eval '(handle (prim error (quote "x")) ((error e (quote 1)) (error e (quote 2))))) 1)
  (assert-equal (core-eval '(handle (prim error (quote "x")) ((warning e (quote 1)) (error e (quote 2))))) 2)
  (assert-equal ($ce2-err '(handle (prim error (quote "x")) ((warning e (quote 1)))))  "x")
  (assert-equal ($ce2-err '(handle (prim error (quote "x")) ())) "x")
  ;; an error inside the handler is not handled by the same handle
  (assert-equal ($ce2-err '(handle (prim error (quote "x")) ((error e (prim error (quote "y")))))) "y")
  ;; an error from a nested closure
  (assert-equal (core-eval '(handle (app (lambda (x) (prim car (lex 0 0))) (quote 1)) ((error e (quote caught)))))
                'caught))

(deftest core-eval-dynbind-host
  (set '*ce2-d* 1)
  (assert-equal (core-eval '(dynbind (((dyn *ce2-d*) (quote 2))) (dyn *ce2-d*))) 2)
  (assert-equal *ce2-d* 1)
  ;; global and dyn name the same cell, so (global S) sees the binding too
  (assert-equal (core-eval '(dynbind (((dyn *ce2-d*) (quote 2))) (global *ce2-d*))) 2)
  ;; a closure called inside sees it, and one called outside does not
  (assert-equal (core-eval '(let ((f (lambda () (dyn *ce2-d*))))
                              (prim list (dynbind (((dyn *ce2-d*) (quote 2))) (app (lex 0 0))) (app (lex 0 0)))))
                '(2 1))
  ;; every init runs first, in order, in the OUTER binding
  (assert-equal (core-eval '(dynbind (((dyn *ce2-d*) (quote 5)) ((dyn *ce2-e*) (dyn *ce2-d*))) (prim list (dyn *ce2-d*) (dyn *ce2-e*))))
                '(5 1))
  ;; nested, the inner shadows and is undone first
  (assert-equal (core-eval '(dynbind (((dyn *ce2-d*) (quote 2)))
                              (prim list (dynbind (((dyn *ce2-d*) (quote 3))) (dyn *ce2-d*)) (dyn *ce2-d*))))
                '(3 2))
  ;; an assignment inside is undone on exit
  (assert-equal (core-eval '(seq (dynbind (((dyn *ce2-d*) (quote 2))) (set! (dyn *ce2-d*) (quote 9))) (dyn *ce2-d*))) 1)
  (assert-equal (core-eval '(dynbind () (quote 6))) 6)
  ;; restored on an error and on a throw
  (assert-equal ($ce2-err '(dynbind (((dyn *ce2-d*) (quote 2))) (prim error (quote "x")))) "x")
  (assert-equal *ce2-d* 1)
  (assert-equal (core-eval '(catch (quote a) (dynbind (((dyn *ce2-d*) (quote 2))) (throw (quote a) (quote 0))))) 0)
  (assert-equal *ce2-d* 1)
  ;; an error in an init installs nothing, and the later inits do not run
  (set '$ce2-log nil)
  ($ce2-err '(dynbind (((dyn *ce2-d*) (prim car (quote 1))) ((dyn *ce2-e*) (prim $ce2-note (quote ran)))) (quote 1)))
  (assert-nil $ce2-log)
  (assert-equal *ce2-d* 1)
  ;; a repeated symbol: the last binding wins, both are undone
  (assert-equal (core-eval '(dynbind (((dyn *ce2-d*) (quote 2)) ((dyn *ce2-d*) (quote 3))) (dyn *ce2-d*))) 3)
  (assert-equal *ce2-d* 1)
  ;; a bound symbol the host does not know as dynamic: saved, written, restored
  (set '$ce2-plain 1)
  (assert-equal (core-eval '(dynbind (((dyn $ce2-plain) (quote 2))) (prim list (dyn $ce2-plain) (prim eval (quote $ce2-plain)))))
                '(2 2))
  (assert-equal $ce2-plain 1)
  (assert-equal ($ce2-err '(catch (quote a) (dynbind (((dyn $ce2-plain) (quote 2))) (prim error (quote "x"))))) "x")
  (assert-equal $ce2-plain 1)
  ;; an unbound one is refused, never bound lexically
  (assert-true (starts-with-p ($ce2-err '(dynbind (((dyn $ce2-unbound-plain) (quote 2))) (quote 1)))
                              "core-eval: unsupported term (dynbind of $CE2-UNBOUND-PLAIN")))

;; core-eval's own refusal is not a program error: no handle takes it
(deftest core-eval-handle-passes-unsupported
  (assert-true (starts-with-p
                ($ce2-err '(handle (dynbind (((dyn $ce2-unbound-plain) (quote 2))) (quote 1))
                                   ((error e (quote caught)))))
                "core-eval: unsupported term"))
  (assert-true (starts-with-p
                ($ce2-err '(handle (handle (dynbind (((dyn $ce2-unbound-plain) (quote 2))) (quote 1))
                                           ((error e (quote a))))
                                   ((error e (quote b)))))
                "core-eval: unsupported term")))

;; defdynamic then a binding in ONE run, core-eval FIRST (the host has never
;; seen the symbol as dynamic)
(deftest core-eval-defdynamic-then-dynbind
  (assert-equal (core-eval (elaborate '(progn (defdynamic *ce2-fresh1* 1) (let ((*ce2-fresh1* 2)) *ce2-fresh1*)))) 2)
  (assert-equal (core-eval (elaborate '(progn (defdynamic *ce2-fresh2* 1)
                                              (list (let ((*ce2-fresh2* 2)) *ce2-fresh2*) *ce2-fresh2*))))
                '(2 1)))

(deftest core-eval-dynbind-own-root
  (let ((top (core-top-env (core-make-root))))
    (core-eval-in '(set! (dyn $ce2-o) (quote 1)) top)
    (assert-equal (core-eval-in '(dynbind (((dyn $ce2-o) (quote 2))) (dyn $ce2-o)) top) 2)
    (assert-equal (core-eval-in '(dyn $ce2-o) top) 1)
    (assert-equal (core-eval-in '(seq (dynbind (((dyn $ce2-o) (quote 2))) (set! (dyn $ce2-o) (quote 9))) (dyn $ce2-o)) top) 1)
    ;; a cell with no contents has none again
    (assert-equal (handler-case (core-eval-in '(seq (dynbind (((dyn $ce2-fresh) (quote 2))) (dyn $ce2-fresh))
                                                    (dyn $ce2-fresh))
                                              top)
                    (error (e) (error-message e)))
                  "unbound variable: $CE2-FRESH")
    (assert-equal (core-eval-in '(catch (quote a) (dynbind (((dyn $ce2-o) (quote 3))) (throw (quote a) (dyn $ce2-o)))) top) 3)
    (assert-equal (core-eval-in '(dyn $ce2-o) top) 1)
    ;; the host's cell is untouched
    (assert-equal (core-eval-in '(dynbind (((dyn $ce2-o) (quote 4))) (prim boundp (quote $ce2-o))) top) nil)))

;; The suite's host grants no capability, so a fence cannot be told from the
;; host's own denial here; tests/test_core_eval_fence.rs runs these terms with
;; READ-FS granted.  Each expectation is the reference's own outcome
;; (`with-capabilities`), with the unfenced outcome as the baseline.
(defun $ce2-ref (form)
  (handler-case (eval form $core-genv) (error (e) (error-message e))))

(deftest core-eval-fence
  (let ((base ($ce2-ref '(file-exists-p "/")))
        (fenced ($ce2-ref '(with-capabilities '() (file-exists-p "/")))))
    (assert-equal (core-eval '(fence () (quote 1))) 1)
    ;; the fence denies, and with the reference's wording
    (assert-equal ($ce2-err '(fence () (prim file-exists-p (quote "/")))) fenced)
    (assert-true (stringp fenced))
    ;; granting what the host grants is transparent
    (assert-equal ($ce2-err '(fence (read-fs) (prim file-exists-p (quote "/"))))
                  ($ce2-ref '(with-capabilities '(read-fs) (file-exists-p "/"))))
    ;; the mask is back after the fence, on a value, an error and a throw
    (assert-equal ($ce2-err '(seq (fence () (quote 1)) (prim file-exists-p (quote "/")))) base)
    (assert-equal ($ce2-err '(seq (handle (fence () (prim file-exists-p (quote "/"))) ((error e (quote 1))))
                                  (prim file-exists-p (quote "/"))))
                  base)
    (assert-equal ($ce2-err '(seq (catch (quote a) (fence () (throw (quote a) (quote 1))))
                                  (prim file-exists-p (quote "/"))))
                  base)
    ;; a fence only narrows
    (assert-equal ($ce2-err '(fence () (fence (read-fs) (prim file-exists-p (quote "/"))))) fenced)
    ;; the denial is an ordinary error, handled by handle
    (assert-equal (core-eval '(handle (fence () (prim file-exists-p (quote "/"))) ((error e (quote denied))))) 'denied)))

;; Surface forms: (core-eval (elaborate F)) agrees with (eval F), values and cells.
(deftest core-eval-effects-agree-with-eval
  (assert-nil ($ce-disagreeing
    '((catch 'a (throw 'a 1)) (catch 'a 5) (catch 'a (+ 1 (throw 'a 2)))
      (catch 'a (catch 'b (throw 'a 1)))
      (catch 'a (+ 10 (catch 'a (throw 'a 1))))
      (catch "s" (throw "s" 3)) (catch '(1 2) (throw '(1 2) 4))
      (catch 'a (unwind-protect (throw 'a 1) (setq $ce-g 77)))
      (unwind-protect 1 2) (unwind-protect 1 (setq $ce-g 5) (setq $ce-h 6))
      (unwind-protect (setq $ce-g 2) (setq $ce-g 3))
      (unwind-protect (car 1) (setq $ce-g 4))
      (unwind-protect (error "a") (error "b"))
      (catch 'a (unwind-protect (throw 'a 1) (throw 'a 2)))
      (catch (car 1) 2) (catch 'a (car 1)) (catch 'a (throw (car 1) 2))
      (block b 1) (block b (return-from b 3) 4) (block b (block c (return-from b 5)) 6)
      (let ((f (lambda (x) (return-from-nowhere x)))) 1)
      (block b ((lambda (x) (return-from b x)) 7) 8)
      (prog (x) (setq x 1) loop (setq x (+ x 1)) (if (< x 5) (go loop) nil) (return x))
      (prog () (return 3))
      (handler-case (car 1) (error (e) 1))
      (handler-case 5 (error (e) 1))
      (handler-case (error "boom") (error (e) (error-message e)))
      (handler-case (error "boom") (error () 7))
      (handler-case (handler-case (car 1) (error (e) (cdr 1))) (error (e2) 'outer))
      (handler-case (catch 'a (throw 'a 1)) (error (e) 2))
      (catch 'a (handler-case (throw 'a 3) (error (e) 4)))
      (let ((x 1)) (handler-case (error "q") (error (e) (list x (error-message e)))))
      (let ((n 0)) (handler-case (progn (setq n 1) (error "q")) (error (e) n)))
      (let ((*ce-dyn1* 2)) *ce-dyn1*)
      (progn (defdynamic *ce-dyn1* 1) (let ((*ce-dyn1* 2)) (list *ce-dyn1* (setq *ce-dyn1* 3) *ce-dyn1*)))
      (progn (defdynamic *ce-dyn1* 1) (let ((*ce-dyn1* 2)) (setq *ce-dyn1* 7)) *ce-dyn1*)
      (progn (defdynamic *ce-dyn1* 1) (let ((f (lambda () *ce-dyn1*))) (list (let ((*ce-dyn1* 2)) (f)) (f))))
      (progn (defdynamic *ce-dyn1* 1) (defdynamic *ce-dyn2* 2)
             (let ((*ce-dyn1* 10) (*ce-dyn2* *ce-dyn1*)) (list *ce-dyn1* *ce-dyn2*)))
      (progn (defdynamic *ce-dyn1* 1) (let* ((*ce-dyn1* 10) (*ce-dyn2* *ce-dyn1*)) (list *ce-dyn1* *ce-dyn2*)))
      (progn (defdynamic *ce-dyn1* 1) (handler-case (let ((*ce-dyn1* 2)) (error "x")) (error (e) *ce-dyn1*)))
      (progn (defdynamic *ce-dyn1* 1) (catch 'a (let ((*ce-dyn1* 2)) (throw 'a 0))) *ce-dyn1*)
      (progn (defdynamic *ce-dyn1* 1) ((lambda (*ce-dyn1*) *ce-dyn1*) 5))
      (progn (defdynamic *ce-dyn1* 1) (unwind-protect (let ((*ce-dyn1* 2)) *ce-dyn1*) (setq $ce-g *ce-dyn1*)))
      (with-capabilities '() 1)
      (with-capabilities '(read-fs) (file-exists-p "/"))
      (with-capabilities '() (file-exists-p "/"))
      (with-capabilities '() (with-capabilities '(read-fs) (file-exists-p "/")))
      (progn (with-capabilities '() 1) (file-exists-p "/"))
      (handler-case (with-capabilities '() (file-exists-p "/")) (error (e) (error-message e)))
      (handler-case (progn (handler-case (with-capabilities '() (file-exists-p "/")) (error (e) 1))
                           (file-exists-p "/"))
                    (error (e) 'no))
      (catch 'a (with-capabilities '() (throw 'a 1)))))))

;; ---------------------------------------------------------------------------
;; CORE-EVAL (R3, #909): vau, opapp, dispatch of an operative, eval and
;; first-class environments.  Each assertion fails if its clause of $CORE-EV or
;; of $CORE-ENV-PRIM is removed: without it core-eval signals `unsupported term`.

(defun $ce3-err (tm)
  (handler-case (core-eval tm) (error (e) (error-message e))))

(defun $ce3-form-err (form)
  (handler-case (core-eval (elaborate form)) (error (e) (error-message e))))

;; Agreement with the reference, forms that return plain data.
(deftest core-eval-operatives-agree-with-eval
  (assert-nil ($ce-disagreeing
    '(;; opapp: the operands arrive as data, unevaluated
      ((vau (o e) o) a b c) ((vau (o e) (car o)) x y) ((vau (o e) (length o)) (car 1) (zzz) 3)
      ((vau (o e) o)) ((vau (o e) (quote k)) (car 1))
      ;; the body is a sequence, in its own frame (o e)
      ((vau (o e) (setq o 5) o) 1)
      ;; the operative's body sees its definition env, not the caller's
      (let ((x 1)) (let ((f (vau (o e) x))) (let ((x 2)) (f))))
      (let ((x 1)) ((vau (o e) (setq x 2)) ) x)
      (let ((x 1)) ((vau (o e) (setq x (+ x 10)) x)))
      ;; the environment parameter is the caller's env
      (let ((x 5)) ((vau (o e) (eval (car o) e)) x))
      (let ((x 5) (y 6)) ((vau (o e) (eval (list (quote +) (car o) (cadr o)) e)) x y))
      (let ((x 1)) ((vau (o e) (eval (quote (setq x 9)) e))) x)
      (let ((x 3)) (eval (quote x) ((vau (o e) e))))
      ;; through a variable, a parameter, a returned value, an argument
      (let ((op (vau (o e) (cdr o)))) (op 1 2 3))
      (let ((op (vau (o e) (eval (car o) e))) (x 7)) (op x))
      ((lambda (op) (op 4 5)) (vau (o e) (car (cdr o))))
      (let ((mk (lambda (n) (vau (o e) (cons n o))))) ((mk 1) a b))
      (let ((op (vau (o e) (car o)))) (let ((op2 op)) (op2 z)))
      ;; a user `if` that evaluates only the arm it needs
      (let ((my-if (vau (o e) (if (eval (car o) e) (eval (cadr o) e) (eval (car (cddr o)) e)))))
        (my-if (car (quote (1))) 10 (car 5)))
      (let ((my-if (vau (o e) (if (eval (car o) e) (eval (cadr o) e) (eval (car (cddr o)) e)))))
        (my-if nil (car 5) 20))
      ;; an operative calling an operative
      (let ((a (vau (o e) (car o))))
        (let ((b (vau (o e) (cons (quote b) (cdr o))))) (b 1 2)))
      ((vau (o e) ((vau (o2 e2) (list (car o) (car o2))) inner)) outer)
      ;; an operative applied to values receives them as its operands (#776)
      (let ((op (vau (o e) o))) (funcall op 1))
      (let ((op (vau (o e) o))) (funcall op (+ 1 2) (quote a)))
      (let ((op (vau (o e) o))) (apply op 1 (quote (2 3))))
      (let ((op (vau (o e) o))) (mapcar op (quote (1))))
      ;; wrap, unwrap and the marker #ignore (#776)
      ((wrap (vau (x #ignore) x)) (+ 1 2) 4)
      (let ((w (wrap (vau (x #ignore) x)))) (list (funcall w 1 2) (mapcar w (quote (1)))))
      (let ((y 5)) ((wrap (vau (x e) (+ (car x) (eval (quote y) e))) :read) 1))
      (wrap (vau (x e) x))
      ((vau (x #ignore) #ignore) 1) ((vau (#ignore #ignore) 1) 2)
      ((unwrap (lambda (a) a)) (+ 1 2)) ((unwrap car) (1 2))
      (let ((v (vau (x #ignore) x))) (eq (unwrap (wrap v)) v))
      (let ((f (lambda (a) a))) (eq (wrap (unwrap f)) f))
      (let ((x 1)) (let ((op (vau (o e) (+ (car o) (eval (quote x) e)))))
                     (let ((x 10)) (list (funcall op 1) (mapcar op (quote (1 2)))))))
      ;; eval: forms as data, in the current env, in a given env
      (eval (quote (+ 1 2))) (eval (list (quote +) 1 2)) (eval 5) (eval "s") (eval :k)
      (eval (quote (quote a))) (eval nil) (eval (quote nil))
      (let ((x 4)) (eval (quote x)))
      (let ((x 4)) (eval (quote (let ((y 1)) (+ x y)))))
      (let ((f (lambda (n) (* n 2)))) (eval (quote (f 21))))
      (let ((x 4)) (eval (quote (setq x 5))) x)
      (let ((x 1)) (let ((e (the-environment))) (let ((x 2)) (eval (quote x) e))))
      (let ((x 1)) (eval (quote x) (the-environment)))
      (let ((x 1)) (eval (quote ((lambda (y) (+ x y)) 2))))
      (let ((x 1)) (eval (quote (lambda (y) (+ x y)))) 0)
      (eval (quote (eval (quote (+ 1 2)))))
      (let ((x 1)) (eval (quote (eval (quote x)))))
      ;; the-environment: one frame, one env
      (let ((x 1)) (eq (the-environment) (the-environment)))
      (let ((x 1)) (eq (the-environment) (let ((y 2)) (the-environment))))
      ;; make-environment: a child sees its parent, a fresh world sees only the primitives
      (let ((x 1)) (let ((e (make-environment (the-environment)))) (eval (quote x) e)))
      (let ((e (make-environment))) (eval (quote (cons 1 2)) e))
      (let ((e (make-environment))) (eval (quote (car (quote (1 2)))) e))
      (let ((e (make-environment))) (eval (quote (eq 1 2)) e))
      (let ((e (make-environment))) (eval (quote x) e))
      (let ((e (make-environment))) (eval (quote $ce-g) e))
      (let ((x 1)) (eq (make-environment (the-environment)) (make-environment (the-environment))))
      ;; errors are the reference's
      (eval 1 2) (eval) (eval 1 2 3) (make-environment 1) (make-environment 1 2)
      (the-environment 1) (eval (quote (car 1)))
      (eval (quote zzq-unbound)) (eval (quote (zzq-undefined 1)))))))

;; Hand-written Core, so the test does not depend on the elaborator.
(deftest core-eval-vau-and-opapp
  (assert-equal (core-eval '(opapp (vau (o e) (lex 0 0)) a b)) '(a b))
  (assert-equal (core-eval '(opapp (vau (o e) (lex 0 0)))) nil)
  ;; the operands are data: a form that would fail is never run
  (assert-equal (core-eval '(opapp (vau (o e) (quote ok)) (prim car (quote 1)))) 'ok)
  (assert-equal (core-eval '(opapp (vau (o e) (lex 0 0)) (prim car (quote 1)))) '((prim car (quote 1))))
  ;; E is the caller's env, a first-class value
  (assert-true (core-env-p (core-eval '(opapp (vau (o e) (lex 0 1)) x))))
  ;; the caller's env is the frame the call runs in: (lex 0 0) there is X
  (assert-equal (core-eval '(let ((x (quote 5)))
                              (prim environment-lookup (quote x) (opapp (vau (o e) (lex 0 1))))))
                5)
  ;; the body's frame parents the DEFINITION env, not the caller's
  (assert-equal (core-eval '(let ((x (quote 1)))
                              (let ((f (vau (o e) (lex 1 0))))
                                (let ((x (quote 2))) (dispatch (lex 1 0))))))
                1)
  ;; the operative is a value of its own kind
  (let ((op (core-eval '(vau (o e) (quote 1))))
        (op2 (core-eval '(vau (o e) (quote 1)))))
    (assert-true (core-operative-p op))
    (assert-nil (core-closure-p op))
    (assert-nil (core-operative-p (core-eval '(lambda () (quote 1)))))
    (assert-nil (core-operative-p car))
    (assert-nil (core-operative-p nil))
    (assert-nil (eq op op2))
    (assert-nil (equal op op2))
    (assert-true (eq op op)))
  ;; applied to values, it receives them as its operands (#776)
  (assert-equal (core-eval '(app (vau (o e) (lex 0 0)) (prim + (quote 1) (quote 2)) (quote b)))
                '(3 b))
  (assert-equal (core-eval '(app (vau (o e) (lex 0 0)))) nil)
  ;; host code that calls one outside a Core call has no Core environment to give it
  (assert-true (starts-with-p (handler-case (funcall (core-eval '(vau (o e) (quote 1))))
                                (error (e) (error-message e)))
                              "core-eval: unsupported term"))
  ;; opapp wants an operative
  (assert-equal ($ce3-err '(opapp (quote 5) x)) "core error: opapp operator is not an operative: 5")
  (assert-equal ($ce3-err '(opapp (lambda () (quote 1)) x))
                (string-concat "core error: opapp operator is not an operative: "
                               (prin1-to-string (core-eval '(lambda () (quote 1))))))
  ;; a host fexpr is not run here
  (assert-true (starts-with-p ($ce3-err '(opapp (global $ce-fx) a)) "core error: opapp operator is not an operative")))

(deftest core-eval-operand-list-is-the-sites-own
  ;; the same list at every call of one site (Lean `opappV`/`dispatchV`), a
  ;; different one at another site
  (assert-true (core-eval '(let ((op (vau (o e) (lex 0 0))))
                             (let ((site (lambda () (dispatch (lex 1 0) x y))))
                               (prim eq (app (lex 0 0)) (app (lex 0 0)))))))
  (assert-nil (core-eval '(let ((op (vau (o e) (lex 0 0))))
                            (prim eq (dispatch (lex 0 0) x y) (dispatch (lex 0 0) x y)))))
  (assert-true (core-eval '(let ((op (vau (o e) (lex 0 0))))
                             (let ((site (lambda () (opapp (lex 1 0) x y))))
                               (prim eq (app (lex 0 0)) (app (lex 0 0)))))))
  ;; as in the reference, an operative gets the form's own operand list
  (let* ((form '(op a b))
         (tm (elaborate form)))
    (assert-true (eq (cddr tm) (cdr form)))))

(deftest core-eval-dispatch-decides-by-the-value
  ;; one site, an applicative and then an operative, as the reference does at run time
  (assert-equal (core-eval '(let ((f (lambda (a) (lex 0 0))))
                              (seq (set! (lex 0 0) (vau (o e) (lex 0 0)))
                                   (dispatch (lex 0 0) (car 1)))))
                '((car 1)))
  (assert-equal (core-eval '(let ((f (lambda (a) (lex 0 0))))
                              (dispatch (lex 0 0) (quote 7))))
                7)
  (assert-equal (core-eval '(dispatch (vau (o e) (lex 0 0)) a b)) '(a b))
  ;; an applicative's operands are forms, evaluated left to right in the caller's env
  (assert-equal (core-eval '(let ((x (quote 3))) (dispatch (global list) x (quote x) (+ x 1))))
                '(3 x 4)))

(deftest core-eval-environment-primitives
  ;; Core: a made world holds the primitives and nothing of the host
  (assert-equal (core-eval '(let ((e (prim make-environment)))
                              (prim eval (quote (car (quote (1 2)))) (lex 0 0))))
                1)
  (assert-equal ($ce3-err '(prim eval (quote $ce-g) (prim make-environment))) "unbound variable: $CE-G")
  (assert-true (core-eval '(let ((e (prim make-environment)))
                             (prim eq (prim environment-lookup (quote car) (lex 0 0)) (global car)))))
  (assert-true (core-eval '(let ((e (prim make-environment)))
                             (prim eq (prim environment-lookup (quote t) (lex 0 0)) (quote t)))))
  ;; define in a world, read it back, evaluate in it
  (assert-equal (core-eval '(let ((e (prim make-environment)))
                              (seq (prim environment-define (quote x) (quote 5) (lex 0 0))
                                   (prim list (prim environment-lookup (quote x) (lex 0 0))
                                         (prim eval (quote x) (lex 0 0))
                                         (prim eval (quote (+ x 1)) (lex 0 0))))))
                '(5 5 6))
  (assert-equal (core-eval '(let ((e (prim make-environment)))
                              (prim environment-define (quote x) (quote 5) (lex 0 0))))
                'x)
  ;; the world's environment-lookup is reachable by name, from a form
  (assert-equal (core-eval '(let ((e (prim make-environment)))
                              (seq (prim environment-define (quote x) (quote 5) (lex 0 0))
                                   (prim eval (quote (environment-lookup (quote x) (the-environment))) (lex 0 0)))))
                5)
  ;; worlds do not share
  (assert-equal ($ce3-err '(let ((a (prim make-environment)) (b (prim make-environment)))
                             (seq (prim environment-define (quote x) (quote 5) (lex 0 0))
                                  (prim environment-lookup (quote x) (lex 0 1)))))
                "unbound variable: X")
  ;; define in a frame grows it after the existing slots; lexical positions do not move
  (assert-equal (core-eval '(let ((x (quote 1)))
                              (seq (prim environment-define (quote y) (quote 2) (prim the-environment))
                                   (prim list (lex 0 0) (lex 0 1)))))
                '(1 2))
  (assert-equal (core-eval '(let ((x (quote 1)))
                              (seq (prim environment-define (quote x) (quote 9) (prim the-environment))
                                   (lex 0 0))))
                9)
  ;; a child env: reads its parent, defines in its own frame only
  (assert-equal (core-eval '(let ((x (quote 1)))
                              (let ((c (prim make-environment (prim the-environment))))
                                (seq (prim environment-define (quote y) (quote 2) (lex 0 0))
                                     (prim list (prim environment-lookup (quote x) (lex 0 0))
                                           (prim eval (quote (list x y)) (lex 0 0))
                                           (prim eval (quote (quote y)) (lex 0 0)))))))
                '(1 (1 2) y))
  (assert-equal ($ce3-err '(let ((x (quote 1)))
                             (seq (prim environment-define (quote y) (quote 2)
                                        (prim make-environment (prim the-environment)))
                                  (prim environment-lookup (quote y) (prim the-environment)))))
                "unbound variable: Y")
  ;; one frame, one env
  (assert-true (core-eval '(prim eq (prim the-environment) (prim the-environment))))
  (assert-nil (core-eval '(let ((x (quote 1))) (prim eq (prim the-environment) (app (lambda () (prim the-environment)))))))
  ;; errors
  (assert-equal ($ce3-err '(prim eval (quote 1) (quote 2))) "EVAL: second argument must be an environment, got 2")
  (assert-equal ($ce3-err '(prim eval)) "eval takes 1 or 2 arguments")
  (assert-equal ($ce3-err '(prim the-environment (quote 1))) "the-environment takes no arguments")
  (assert-equal ($ce3-err '(prim make-environment (quote 1)))
                "MAKE-ENVIRONMENT: argument must be an environment, got 1")
  (assert-equal ($ce3-err '(prim make-environment (quote 1) (quote 2))) "make-environment takes 0 or 1 arguments")
  (assert-equal ($ce3-err '(prim environment-lookup (quote x))) "environment-lookup requires exactly 2 arguments")
  (assert-equal ($ce3-err '(prim environment-lookup (quote 1) (prim the-environment)))
                "ENVIRONMENT-LOOKUP: expected a symbol, got 1")
  (assert-equal ($ce3-err '(prim environment-lookup (quote x) (quote 3)))
                "ENVIRONMENT-LOOKUP: expected an environment, got 3")
  (assert-equal ($ce3-err '(prim environment-lookup (quote zzq-nope) (prim the-environment)))
                "unbound variable: ZZQ-NOPE")
  (assert-equal ($ce3-err '(prim environment-define (quote x) (quote 1)))
                "environment-define requires exactly 3 arguments")
  (assert-equal ($ce3-err '(prim environment-define (quote 1) (quote 1) (prim the-environment)))
                "ENVIRONMENT-DEFINE: expected a symbol, got 1")
  (assert-equal ($ce3-err '(prim environment-define (quote x) (quote 1) (quote 3)))
                "ENVIRONMENT-DEFINE: expected an environment, got 3")
  ;; an environment value that is not a Core env is refused, not misread
  (assert-equal ($ce3-form-err '(eval (quote 1) (quote (a b))))
                "EVAL: second argument must be an environment, got (A B)"))

(def $ce3-alias-cell nil)

(deftest core-eval-environment-primitives-by-value
  ;; a host builtin applied from Core sees the Core caller's env, aliased or not
  (assert-equal (core-eval (elaborate '(let ((x 1) (ev eval)) (ev (quote x))))) 1)
  (assert-equal (core-eval (elaborate '(let ((x 2) (te the-environment)) (eval (quote x) (te))))) 2)
  (assert-equal (core-eval (elaborate '(let ((x 3) (mk make-environment))
                                         (eval (quote x) (mk (the-environment))))))
                3)
  ;; late binding: a rebound name is the new value, not the primitive
  (assert-equal (core-eval (elaborate '(let ((eval car)) (eval (quote (7 8)))))) 7)
  ;; in a made world the names are bound to the very primitives
  (assert-equal ($ce3-form-err '(let ((e (make-environment)))
                                  (eval (quote (let ((f eval)) (f (quote (list 1))))) e)))
                "unbound variable: LIST")
  ;; a form given to eval can define and use operatives
  (assert-equal (core-eval (elaborate '(let ((e (make-environment)))
                                         (eval (quote (let ((q (vau (o e) (car o)))) (q zz))) e))))
                'zz)
  ;; a form with a macro the elaborator expands: beyond Lean's subset, still the reference's value
  (assert-equal (core-eval (elaborate '(eval (quote (when t 5))))) 5))

(deftest core-eval-operative-environment-writes
  ;; (environment-define) through an operative's caller env changes the caller
  (assert-equal (core-eval '(let ((x (quote 1)))
                              (seq (opapp (vau (o e) (prim environment-define (quote x) (quote 8) (lex 0 1))) q)
                                   (lex 0 0))))
                8)
  ;; the operative sees the caller's later growth
  (assert-equal (core-eval '(let ((x (quote 1)))
                              (let ((op (vau (o e) (prim environment-lookup (quote y) (lex 0 1)))))
                                (seq (prim environment-define (quote y) (quote 6) (prim the-environment))
                                     (dispatch (lex 0 0))))))
                6)
  ;; a closure made by eval in an env keeps that env
  (assert-equal (core-eval (elaborate '(let ((x 5))
                                         (let ((f (eval (quote (lambda (y) (+ x y))))))
                                           (setq x 100)
                                           (f 1)))))
                101))

(deftest core-eval-r3-review-fixes
  ;; an elaborator refusal inside an evaluated form is not a program error
  (assert-true (starts-with-p ($ce3-form-err '(handler-case (eval '(macro () 1)) (error (c) 'caught)))
                              "elaborate:"))
  ;; a frame that grows while letrec fills it keeps later writes
  (assert-equal (core-eval '(letrec ((a (seq (prim environment-define (quote z) (quote 1) (prim the-environment))
                                             (quote 5))))
                              (lex 0 0)))
                5))

;; Final review of #989: what the host would answer differently is refused.
(def $ce4-x 9)

(defun $ce4-refused-p (form)
  (starts-with-p ($ce3-form-err form) "core-eval: unsupported term"))

(deftest core-eval-refuses-environment-leaks
  ;; B1, B2: an environment primitive handed to a host higher-order function
  (assert-true ($ce4-refused-p '(let ((x 1)) (funcall eval 'x))))
  (assert-true ($ce4-refused-p '(let ((x 1)) (car (mapcar eval '(x))))))
  (assert-true ($ce4-refused-p '(apply the-environment nil)))
  (assert-true ($ce4-refused-p '(funcall make-environment)))
  ;; B5-B8: an environment handed to a host function that would read the array
  (assert-true ($ce4-refused-p '(arrayp (the-environment))))
  (assert-true ($ce4-refused-p '(type-of (the-environment))))
  (assert-true ($ce4-refused-p '(let ((e (the-environment))) (length e))))
  (assert-true ($ce4-refused-p '(prin1-to-string (the-environment))))
  ;; list neither calls nor inspects: allowed; the printer still refuses what it holds
  (assert-true ($ce4-refused-p '(prin1-to-string (list (the-environment)))))
  ;; hand-written Core goes through the same check
  (assert-true (starts-with-p ($ce3-err '(prim arrayp (prim the-environment))) "core-eval: unsupported term"))
  ;; what stays allowed: identity and structure tests, closures, the primitives
  (assert-true (core-eval (elaborate '(let ((e (the-environment))) (eq e e)))))
  (assert-nil (core-eval (elaborate '(let ((e (the-environment))) (null e)))))
  (assert-true (core-eval (elaborate '(let ((e (the-environment))) (atom e)))))
  (assert-equal (core-eval (elaborate '(let ((e (the-environment)) (f (lambda (z) 4))) (f e)))) 4)
  (assert-equal (core-eval (elaborate '(let ((x 3) (ev eval)) (ev 'x)))) 3))

(deftest core-eval-refuses-macros-in-a-made-environment
  ;; B3, B4: the host and Lean expand none there (WHEN is unbound)
  (assert-true ($ce4-refused-p '(eval '(when t 5) (make-environment))))
  (assert-true ($ce4-refused-p '(let ((v (vau (o e) (eval (car o) (make-environment))))) (v (when t 3)))))
  ;; no macro, no refusal: the world answers as the reference does
  (assert-equal ($ce3-form-err '(eval '(car '(7 8)) (make-environment))) 7)
  ;; the host's own environment still expands macros
  (assert-equal (core-eval (elaborate '(eval '(when t 5)))) 5)
  ;; and the flag is restored after a refusal
  (assert-equal (core-eval (elaborate '(eval '(when t 6)))) 6))

;; Second review of #989: leaks through data and through function designators.
(deftest core-eval-refuses-environment-leaks-in-data
  ;; C1: a primitive inside a list given to a host higher-order function
  (assert-true ($ce4-refused-p '(let ((x 1)) (car (mapcar funcall (cons eval nil) '(x))))))
  ;; C2: an environment inside a cons given to the printer
  (assert-true ($ce4-refused-p '(prin1-to-string (cons (the-environment) nil))))
  ;; C3: an environment in a &rest list
  (assert-true ($ce4-refused-p '((lambda (&rest a) (prin1-to-string a)) (the-environment))))
  ;; C4, C5, C6: a symbol naming a primitive as a function designator
  (assert-true ($ce4-refused-p '(let ((x 1)) (funcall 'eval 'x))))
  (assert-true ($ce4-refused-p '(let ((x 1)) (apply 'eval '(x)))))
  (assert-true ($ce4-refused-p '(let ((x 1)) (eq (funcall 'the-environment) (the-environment)))))
  ;; the same symbols as plain data are not refused
  (assert-equal (core-eval (elaborate '(list 'eval 'the-environment))) '(eval the-environment))
  (assert-equal (core-eval (elaborate '(length (list 'eval)))) 1)
  ;; the walk is bounded: data that exhausts the budget (a cycle would) is refused
  (let ((saved $core-scan-budget))
    (setq $core-scan-budget 5)
    (let ((r ($ce4-refused-p '(length (list 1 2 3 4 5 6)))))
      (setq $core-scan-budget saved)
      (assert-true r)))
  ;; ordinary lists pass
  (assert-equal (core-eval (elaborate '(reverse (list 1 2 3)))) '(3 2 1)))

;; Third review of #989.
(deftest core-eval-refuses-nested-designators
  ;; D1: apply spreads a list that holds the designator
  (assert-true ($ce4-refused-p '(let ((x 1)) (apply 'funcall '(eval x)))))
  (assert-true ($ce4-refused-p '(let ((x 1)) (apply 'apply (list 'eval '(x))))))
  ;; quoted data to a function that calls nothing stays legal
  (assert-equal (core-eval (elaborate '(car (list 'eval 'x)))) 'eval)
  (assert-equal (core-eval (elaborate '(length '(eval the-environment)))) 2))

(defun $ce4-sum-loop (n)
  "Sum the numbers of an N-element list with car/cdr/+ in a Core closure."
  (core-eval (elaborate
    (list 'let (list (list 'f nil) (list 'big (list 'quote (let ((l nil) (i n))
                                                              (while (> i 0) (setq l (cons i l)) (setq i (- i 1)))
                                                              l))))
          '(progn (setq f (lambda (l s) (if (null l) s (f (cdr l) (+ s (car l))))))
                  (f big 0))))))

(deftest core-eval-host-call-check-is-linear-for-car-cdr-arithmetic
  ;; the deep scan on car/cdr made this loop quadratic (47 s for 4000 elements)
  (let ((t0 (monotonic-micros)))
    (assert-equal ($ce4-sum-loop 4000) 8002000)
    (assert-true (< (- (monotonic-micros) t0) 10000000))))

(deftest core-eval-deep-scan-still-covers-other-host-functions
  (assert-true ($ce4-refused-p '(equal (the-environment) 1)))
  (assert-true ($ce4-refused-p '(length (list (the-environment)))))
  (assert-true ($ce4-refused-p '(error (the-environment))))
  ;; car and cdr take the environment itself shallowly
  (assert-true ($ce4-refused-p '(car (the-environment)))))

;; Fourth review of #989: arithmetic prints a bad operand in its error.
(deftest core-eval-arithmetic-does-not-leak-environments
  (assert-true ($ce4-refused-p '(+ 1 (list (the-environment)))))
  (assert-true ($ce4-refused-p '(* 2 (cons (the-environment) nil))))
  (assert-true ($ce4-refused-p '(< 1 (list (the-environment)))))
  ;; a handler does not see the array: the refusal passes it
  (let ((m ($ce3-form-err '(handler-case (+ 1 (list (the-environment)))
                             (error (c) (prin1-to-string c))))))
    (assert-true (starts-with-p m "core-eval: unsupported term"))
    (assert-nil (string-index-of m "#("))
    (assert-nil (string-index-of m "HOST")))
  ;; numbers stay fast and correct
  (assert-equal (core-eval (elaborate '(+ 1 2 3))) 6))

;; ---------------------------------------------------------------------------
;; X1 (#920): the Core-subset selector.  Each exclusion has an include twin that
;; differs in the one feature, so a rule that is deleted or over-widened fails.

(defdynamic *x1-dyn* 0)

(defun $x1-in (form) (core-subset-p form))
(defun $x1-why (form) (car (core-subset-reason form)))

(deftest subset-d3-only-terms-are-members
  (assert-true ($x1-in '(car (quote (1 2)))))
  (assert-true ($x1-in '(+ 1 2)))
  (assert-true ($x1-in '(quote (a b))))
  (assert-true ($x1-in '(with-capabilities (quote ()) 1))))

(deftest subset-flag-primitives-are-members
  ;; #1001: the flag primitives are in D3
  (assert-true ($x1-in '(flag-set-p "OVERFLOW")))
  (assert-true ($x1-in '(progn (set-flag "X") (clear-flag "X") (clear-all-flags))))
  (assert-true ($x1-in '(progn (+ 9223372036854775807 1) (flag-set-p "OVERFLOW"))))
  ;; the datum rule still reads a quoted symbol under DISPATCH as a global
  (assert-equal (core-subset-reason '(flag-set-p 'overflow)) '(datum-global overflow)))

(deftest core-eval-flags-agree-with-eval
  ;; core-eval runs the host's flag builtins, so the flags are the host's
  (clear-all-flags)
  (assert-equal (core-eval (elaborate '(progn (+ 9223372036854775807 1) (flag-set-p "OVERFLOW"))))
                t)
  (clear-all-flags)
  (assert-nil (core-eval (elaborate '(progn (+ 1 2) (flag-set-p "OVERFLOW")))))
  (clear-all-flags))

(deftest subset-global-outside-d3-is-excluded
  (assert-equal (core-subset-reason '(list 1 2)) '(global list))
  (assert-equal (core-subset-reason '(setq zz 1)) '(global zz))
  (assert-equal (core-subset-reason '(funcall car 1)) '(global funcall))
  ;; a term-level helper agrees on a hand-written term
  (assert-nil (core-term-subset-reason '(dispatch (global car) (quote (1)))))
  (assert-equal (core-term-subset-reason '(app (global list) (quote 1))) '(global list))
  (assert-equal (core-term-subset-reason '(prim file-exists-p (quote "/"))) '(prim file-exists-p))
  (assert-nil (core-term-subset-reason '(prim car (quote (1))))))

;; datum rule, worked examples of the decisions comment on #920
(deftest subset-datum-rule-eval-of-a-global-symbol
  (assert-equal (core-subset-reason '(eval (quote list) (the-environment)))
                '(datum-global list))
  (assert-true ($x1-in '(eval (quote (car (quote (1 2)))) (the-environment)))))

(deftest subset-datum-rule-is-scope-aware
  ;; X is a lexical variable: the blanket rule would exclude this
  (assert-true ($x1-in '((lambda (f x) (f x)) car (quote (1)))))
  ;; Y is global
  (assert-equal (core-subset-reason '((lambda (f) (f y)) car)) '(datum-global y))
  ;; a binder inside the datum names it
  (assert-true ($x1-in '((lambda (f) (f ((lambda (y) y) 1))) car)))
  (assert-true ($x1-in '((lambda (f) (f (let ((y 1)) y))) (lambda (x) x))))
  (assert-true ($x1-in '((lambda (f) (f (let* ((y 1) (z y)) z))) (lambda (x) x)))))

(deftest subset-datum-rule-macro-and-special-form-heads
  (assert-equal (core-subset-reason '((lambda (f) (f (when t 1))) (lambda (x) x)))
                '(datum-global when))
  (assert-true ($x1-in '((lambda (f) (f (if t 1 2))) (lambda (x) x))))
  (assert-true ($x1-in '((lambda (f) (f (cond (t 1)))) (lambda (x) x))))
  (assert-true ($x1-in '((lambda (f) (f (and t 1) (or nil 2) (progn 3))) (lambda (x y z) z))))
  ;; a special form outside Lean's specialTerm set
  (assert-equal (core-subset-reason '((lambda (f) (f (setq q 1))) (lambda (x) x)))
                '(datum-special-form setq))
  (assert-equal (core-subset-reason '((lambda (f) (f (block b 1))) (lambda (x) x)))
                '(datum-special-form block)))

(deftest subset-datum-rule-dynamic-binder
  ;; *x1-dyn* is dynamic: Lean's formTerm binds it lexically, the host dynamically
  (assert-equal (core-subset-reason
                 '((lambda (g f) (f (let ((*x1-dyn* 2)) (g)))) (lambda () 1) (lambda (x) x)))
                '(datum-dynamic-binder *x1-dyn*))
  (assert-equal (core-subset-reason
                 '((lambda (g f) (f (let* ((*x1-dyn* 2)) (g)))) (lambda () 1) (lambda (x) x)))
                '(datum-dynamic-binder *x1-dyn*))
  (assert-equal (core-subset-reason
                 '((lambda (f) (f ((lambda (*x1-dyn*) 1) 2))) (lambda (x) x)))
                '(datum-dynamic-binder *x1-dyn*))
  ;; the same shape with an ordinary name stays in
  (assert-true ($x1-in
                '((lambda (g f) (f (let ((x1-plain 2)) (g)))) (lambda () 1) (lambda (x) x)))))

(deftest subset-datum-rule-only-applies-with-dispatch-or-eval
  ;; no dispatch, no EVAL: a quoted symbol is inert data
  (assert-true ($x1-in '(quote (list when))))
  (assert-true ($x1-in '((lambda (x) x) (quote when))))
  ;; with a dispatch present the same quote counts
  (assert-equal (core-subset-reason '(car (quote (list when)))) '(datum-global list)))

;; let* with a repeated name (decision 2, narrow predicate)
(deftest subset-let-star-repeat-captured-by-a-closure
  (let ((captured '(let* ((x 1) (f (lambda () x)) (x 2)) ((lambda (h) (h)) f))))
    ;; the program differs: host shared frame 2, Core nested lets 1
    (assert-equal (eval captured) 2)
    (assert-equal (core-eval (elaborate captured)) 1)
    (assert-equal (core-subset-reason captured) '(hazard let*-repeated-name-captured)))
  ;; the environment is captured the same way
  (assert-equal ($x1-why '(let* ((x 1) (e (the-environment)) (x 2)) 3)) 'hazard)
  ;; a vau, too
  (assert-equal ($x1-why '(let* ((x 1) (o (vau (a b) x)) (x 2)) 3)) 'hazard))

(deftest subset-let-star-benign-repeats-stay-in
  ;; no closure: host and Core agree (11)
  (let ((f '(let* ((x 1) (x (+ x 10))) x)))
    (assert-equal (eval f) 11)
    (assert-equal (core-eval (elaborate f)) 11)
    (assert-true ($x1-in f)))
  ;; a closure in the BODY, after the last binding, sees the same frame
  (assert-true ($x1-in '(let* ((x 1) (x 2)) ((lambda () x)))))
  ;; a closure, but no rebinding
  (assert-true ($x1-in '(let* ((x 1) (f (lambda () x)) (y 2)) ((lambda (h) (h)) f))))
  ;; a rebinding of a name that is NOT in scope at the closure: the closure
  ;; init names y, which is bound only later (a global reference, D5's business)
  (assert-true ($x1-in '(let* ((x 1) (y 2) (g (lambda () x)) (z 3)) ((lambda (h) (h)) g)))))

;; the-environment under a frame the elaborator pushes
(deftest subset-environment-under-elaborator-frames
  (let ((f '(eq (the-environment) (or nil (the-environment)))))
    (assert-equal (eval f) t)
    (assert-nil (core-eval (elaborate f)))
    (assert-equal (core-subset-reason f) '(env-under-frame the-environment)))
  (assert-true ($x1-in '(eq (the-environment) (the-environment)))))

(deftest subset-environment-under-frames-at-term-level
  ;; or, test-only cond: a frame with an uninterned name, which the host lacks
  (assert-equal (core-subset-reason '(or nil (the-environment))) '(env-under-frame let))
  (assert-equal (core-subset-reason '(cond (nil) (t (the-environment)))) '(env-under-frame let))
  (assert-equal (core-subset-reason '(or nil (eval 1 (the-environment)))) '(env-under-frame let))
  (assert-equal (core-subset-reason '(or nil (vau (a e) a))) '(env-under-frame let))
  ;; the frame rule on a hand-written term: an uninterned name is the elaborator's
  (assert-equal (core-term-subset-reason
                 (list 'let (list (list (gensym) '(quote 1))) '(dispatch (global the-environment))))
                '(env-under-frame let))
  (assert-nil (core-term-subset-reason
               '(let ((x (quote 1))) (dispatch (global the-environment)))))
  ;; the same bodies without the frame stay in
  (assert-true ($x1-in '(the-environment)))
  (assert-true ($x1-in '(if nil 1 (the-environment))))
  (assert-true ($x1-in '(and nil (the-environment))))
  ;; an or that never mentions the environment stays in
  (assert-true ($x1-in '(or nil (car (quote (1))))))
  ;; let*: two bindings are two nested frames, one is the host's single frame
  (assert-equal (core-subset-reason '(let* ((a 1) (b 2)) (the-environment))) '(hazard env-under-let*))
  (assert-true ($x1-in '(let* ((a 1)) (the-environment))))
  (assert-true ($x1-in '(let ((a 1) (b 2)) (the-environment))))
  ;; a mixed let binds a dynamic symbol, a cell outside D3 (D5 excludes it first)
  (assert-equal (core-subset-reason '(let ((a 1) (*x1-dyn* 2)) (the-environment)))
                '(dyn *x1-dyn*)))

(deftest subset-environment-under-frames-inside-datums
  (assert-equal ($x1-why '((lambda (f) (f (or nil (the-environment)))) (lambda (x) x))) 'env-under-frame)
  (assert-equal ($x1-why '((lambda (f) (f (let* ((a 1) (b 2)) (the-environment)))) (lambda (x) x)))
                'env-under-frame)
  (assert-equal ($x1-why '((lambda (f) (f (cond (nil) (t (the-environment))))) (lambda (x) x)))
                'env-under-frame)
  (assert-true ($x1-in '((lambda (f) (f (let* ((a 1)) (the-environment)))) (lambda (x) x))))
  (assert-true ($x1-in '((lambda (f) (f (or nil 1))) (lambda (x) x)))))

(deftest subset-repeated-frame-name-with-lookup
  ;; host and Core take the last slot, Lean the first
  (assert-equal (core-subset-reason '(let ((x 1) (x 2)) (eval (quote x) (the-environment))))
                '(repeated-name-lookup x))
  (assert-true ($x1-in '(let ((x 1) (x 2)) x)))
  (assert-true ($x1-in '(let ((x 1) (y 2)) (eval (quote x) (the-environment))))))

(deftest subset-registry-effects-and-capability-lists
  (assert-equal ($x1-why '(declare-typed f (int64) int64)) 'elaborate)
  (assert-equal ($x1-why '(defstruct-typed pt (x int64))) 'elaborate)
  (assert-equal ($x1-why '(check-type 1 int64)) 'elaborate)
  (assert-equal ($x1-why '(jit-optimize f)) 'elaborate)
  (assert-equal (core-subset-reason '(defun-typed (f int64) ((x int64)) x)) '(hazard typed-registry))
  (assert-equal (core-subset-reason '(defun* f ((x int64)) x)) '(hazard typed-registry))
  ;; a computed capability list is not a Core fence
  (assert-equal ($x1-why '(with-capabilities (list 1) 1)) 'elaborate)
  (assert-true ($x1-in '(with-capabilities (quote (read-fs)) (quote 1)))))

(defmacro $x1-m () (progn (elaborate '(let* ((x 1) (f (lambda () x)) (x 2)) f)) 1))

(deftest subset-hazards-do-not-leak-between-elaborations
  (assert-equal ($x1-why '(or nil (the-environment))) 'env-under-frame)
  (assert-nil (core-subset-reason '(+ 1 2)))
  (assert-nil $elab-last-hazards)
  ;; a macro that elaborates re-entrantly does not clear or leak the outer notes
  (assert-nil (core-subset-reason '($x1-m)))
  (assert-equal ($x1-why '(let* ((x 1) (f (lambda () x)) (x 2)) (progn ($x1-m) 1))) 'hazard))

(deftest subset-case-forms-and-normalised-terms
  (assert-equal (core-case-form "1 2") '(progn 1 2))
  (assert-equal (core-case-form "") '(progn))
  (let ((tm (core-normalize-term (elaborate '(or nil (or nil 0))))))
    (assert-equal tm
                  '(let (($t1 (quote nil)))
                     (if (lex 0 0) (lex 0 0)
                         (let (($t2 (quote nil))) (if (lex 0 0) (lex 0 0) (quote 0)))))))
  ;; normalising is repeatable
  (assert-equal (core-normalize-term (elaborate '(or 1 2))) (core-normalize-term (elaborate '(or 1 2)))))

(deftest subset-derived-exit-tags-are-not-datum-globals
  ;; the block's catch tag is the elaborator's own quote body
  (assert-true ($x1-in '(block b (car (quote (1))))))
  (assert-true ($x1-in '(block b (return-from b (car (quote (1)))))))
  ;; user data beside it still counts
  (assert-equal (core-subset-reason '(block b (car (quote (zz)))))  '(datum-global zz)))

;; ---- review findings on PR 991 ---------------------------------------------

(deftest subset-let-star-rebinding-of-visible-names
  ;; an outer lexical name, a D3 global, the binding's own name
  (let ((f '((lambda (f) (let* ((g (lambda () f)) (f 2)) (g))) 1)))
    (assert-equal (eval f) 2)
    (assert-equal (core-eval (elaborate f)) 1)
    (assert-equal ($x1-why f) 'hazard))
  (assert-equal ($x1-why '(let* ((g (lambda () car)) (car 2)) (g))) 'hazard)
  (assert-equal ($x1-why '(let* ((x 1) (x (lambda () x))) (x))) 'hazard)
  ;; a rebinding of a name nobody sees stays in
  (assert-true ($x1-in '(let* ((g (lambda () 1)) (zz 2)) (g)))))

(deftest subset-datum-let-star-capture-and-repeated-names
  (assert-equal ($x1-why '((lambda (g) (g (let* ((x 1) (f (lambda () x)) (x 2)) (f)))) (lambda (y) y)))
                'datum-let*-repeated-name-captured)
  (assert-true ($x1-in '((lambda (g) (g (let* ((x 1) (f (lambda () x))) (f)))) (lambda (y) y))))
  (assert-equal ($x1-why '((lambda (f) (f (let ((x 1) (x 2)) x))) (lambda (y) y))) 'datum-repeated-name)
  (assert-equal ($x1-why '((lambda (f) (let ((x 1) (x 2)) (f x))) (lambda (y) y))) 'repeated-name-lookup)
  (assert-true ($x1-in '((lambda (f) (let ((x 1) (y 2)) (f x))) (lambda (y) y)))))

(deftest subset-empty-make-environment
  (assert-equal ($x1-why '(eval (quote (car (quote (1)))) (make-environment))) 'make-environment-empty)
  (assert-true ($x1-in '((lambda (x) (eval (quote x) (make-environment (the-environment)))) 1))))

(deftest subset-datum-mode-gate-and-vau-body
  ;; only the term-level quote check excludes this
  (assert-equal ($x1-why '((lambda (x) (eval x (the-environment))) (quote list))) 'datum-global)
  ;; a datum vau body is under an environment frame
  (assert-equal ($x1-why '((lambda (f) (f (vau (a e) (eval a e)))) (lambda (x) x))) 'env-under-frame))

(deftest subset-normalised-names-avoid-user-symbols
  (let ((tm (core-normalize-term (elaborate '((lambda ($t1 f) (or nil (f $t1))) 5 (lambda (y) y))))))
    ;; the or-frame gets a name distinct from the user's $T1
    (assert-true ($elab-mentions-p tm '($t1_)))))

;; ---- final review of PR 991: H1 and H2 -------------------------------------

(deftest subset-h1-operative-environment-with-elaborator-frame
  (let ((a '(let ((getenv (vau (a e) e))) (eq (the-environment) (or nil (getenv)))))
        (b '((lambda (f) (eq (the-environment) (or nil (f)))) (vau (a e) e))))
    (assert-equal (eval b) t)
    (assert-nil (core-eval (elaborate b)))
    (assert-true (core-subset-reason a))
    (assert-true (core-subset-reason b)))
  ;; datum-free forms of the same hazard isolate the H1 clause
  (assert-equal (core-subset-reason '((lambda (f) (or nil (f))) (vau (a e) e)))
                '(env-construct-with-frame))
  (assert-equal (core-subset-reason '(let ((g (vau (a e) e))) (cond (nil) (t (g)))))
                '(env-construct-with-frame))
  ;; a let* of two bindings is a frame the term does not show
  (assert-equal ($x1-why '((lambda (ge) (let* ((a 1) (b (ge))) (ge))) (vau (o e) e)))
                'env-construct-with-frame)
  ;; twins: the construct without a frame, and the frame without a construct
  (assert-true ($x1-in '((lambda (f) (f)) (vau (a e) e))))
  (assert-true ($x1-in '((lambda (f) (or nil (f))) (lambda () 1))))
  (assert-true ($x1-in '((lambda (f) (let* ((a 1) (b 2)) (f))) (lambda () 1))))
  ;; a one-binding let* is no frame
  (assert-true ($x1-in '(let* ((a 1)) ((lambda (f) (f)) (vau (a e) e))))))

(deftest subset-h2-quoted-symbols-ignore-binders-elsewhere
  ;; each flows to another scope: the host finds the builtin LIST, Lean's D3 world does not
  (assert-equal ($x1-why '(let ((e (the-environment))) (let ((list 1)) (eval (quote list) e))))
                'datum-global)
  (assert-equal ($x1-why '((lambda (f) ((lambda (list) (f (quote list))) 1))
                           (lambda (d) (eval d (the-environment)))))
                'datum-global)
  (assert-equal ($x1-why '(let ((op (vau (a e) (eval (car a) (the-environment)))))
                            ((lambda (list) (op list)) 1)))
                'datum-global)
  ;; twins kept by the review: the decision-1 case and a direct own-site eval
  (assert-true ($x1-in '((lambda (f x) (f x)) car (quote (1)))))
  (assert-true ($x1-in '((lambda (x) (eval (quote x) (the-environment))) 5)))
  (assert-true ($x1-in '((lambda (x) (eval (quote x) (make-environment (the-environment)))) 5)))
  ;; an operand datum keeps its binder when the program has no vau, loses it with one
  (assert-true ($x1-in '((lambda (g) ((lambda (list) (g list)) 1)) (lambda (x) x))))
  (assert-equal ($x1-why '((lambda (g) ((lambda (list) (g list)) 1)) (vau (a e) 1)))
                'datum-global))
