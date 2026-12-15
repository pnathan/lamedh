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
  (assert-equal ($elab-err '(f 1)) "elaborate: unsupported form")
  (assert-equal ($elab-err '(if 1 (f) 3)) "elaborate: unsupported form")
  (assert-equal ($elab-err '((a) 1)) "elaborate: unsupported form"))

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
;; unique to this file: `defdynamic` is global, retroactive and irreversible.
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
  ;; the flag is read at elaboration time and is global and retroactive: a
  ;; symbol is (global X) before `defdynamic`, and (dyn X) after.
  (assert-equal (elaborate '*e5-late*) '(global *e5-late*))
  (defdynamic *e5-late* 0)
  (assert-equal (elaborate '*e5-late*) '(dyn *e5-late*))
  ;; binding a dynamic symbol is #901's (dynbind): refused for now, never made lexical
  (let ((msg "elaborate: unsupported form (binding a dynamic variable needs dynbind, #901)"))
    (assert-equal ($elab-err '(let ((*e5-dyn* 1)) *e5-dyn*)) msg)
    (assert-equal ($elab-err '(let* ((a 1) (*e5-dyn* 2)) a)) msg)
    (assert-equal ($elab-err '(lambda (*e5-dyn*) 1)) msg)
    (assert-equal ($elab-err '(lambda (a . *e5-dyn*) 1)) msg)
    (assert-equal ($elab-err '(lambda (a &rest *e5-dyn*) 1)) msg))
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
                "elaborate: unsupported form (binding a dynamic variable needs dynbind, #901)")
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
  ;; once marked, binding the symbol is refused (dynbind is #901)
  (assert-equal ($elab-err '(progn (defdynamic *e6-h* 1) (let ((*e6-h* 2)) 3)))
                "elaborate: unsupported form (binding a dynamic variable needs dynbind, #901)")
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

;; COND/AND/OR temporaries (E4) make SCOPE non-NIL for what they enclose.
(deftest elaborate-def-after-cond-or-frames
  (let ((msg "elaborate: unsupported form (def binds in the current frame; only the root frame is Core, #899)"))
    (assert-equal ($elab-err '(or e6a (def e6b 1))) msg)
    (assert-equal ($elab-err '(cond (e6a) ((def e6b 1)))) msg))
  ;; after the whole form, or in an AND operand, the root is intact
  (assert-equal (elaborate '(and e6a (def e6b 1)))
                '(if (global e6a) (seq (set! (global e6b) (quote 1)) (quote e6b)) (quote nil)))
  (assert-true (core-term-p (elaborate '(progn (or e6a e6c) (def e6b 1))))))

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

(defun $ce-both (form)
  "(REFERENCE-VALUE CORE-VALUE CELLS-AFTER-REFERENCE CELLS-AFTER-CORE)."
  ($ce-reset)
  (let* ((r (eval form $core-genv)) (rc ($ce-snapshot)))
    ($ce-reset)
    (let* ((c (core-eval (elaborate form))) (cc ($ce-snapshot)))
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
    (assert-equal (funcall msg '(app (quote car) (quote (1)))) "Not a function: CAR")))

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
                  "Unbound variable: $CE-OTHER")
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

(deftest core-eval-errors
  (assert-equal (handler-case (core-eval '(global $ce-never-bound)) (error (e) (error-message e)))
                "Unbound variable: $CE-NEVER-BOUND")
  (assert-equal (handler-case (core-eval '(app (lambda (x) (lex 0 0)))) (error (e) (error-message e)))
                "lambda expected 1 arguments, got 0")
  (assert-equal (handler-case (core-eval '(app (lambda (x) (lex 0 0)) (quote 1) (quote 2))) (error (e) (error-message e)))
                "lambda expected 1 arguments, got 2")
  (assert-equal (handler-case (core-eval '(app (lambda (x . r) (lex 0 0)))) (error (e) (error-message e)))
                "lambda expected at least 1 arguments, got 0")
  (assert-equal (handler-case (core-eval '(app (quote 3) (quote 1))) (error (e) (error-message e)))
                (handler-case (funcall 3 1) (error (e) (error-message e))))
  (assert-equal (handler-case (core-eval '(app (quote nil))) (error (e) (error-message e)))
                (handler-case (funcall nil 1) (error (e) (error-message e))))
  (assert-equal (handler-case (core-eval '(prim car (quote 1))) (error (e) (error-message e)))
                (handler-case (car 1) (error (e) (error-message e))))
  (assert-equal (handler-case (core-eval '(quote 1 2)) (error (e) (error-message e)))
                "core-eval: not a Core term")
  (assert-equal (handler-case (core-eval 1) (error (e) (error-message e)))
                "core-eval: not a Core term")
  ;; the terms of #908 and #909 are not in this fragment yet
  (dolist (tm '((catch (quote a) (quote 1)) (throw (quote a) (quote 1))
                (unwind-protect (quote 1) (quote 2)) (dynbind () (quote 1))
                (handle (quote 1) ()) (fence () (quote 1))
                (vau (o e) (quote 1)) (opapp (quote 1)) (dispatch (quote 1))))
    (assert-true (starts-with-p (handler-case (core-eval tm) (error (e) (error-message e)))
                                "core-eval: unsupported term"))))
