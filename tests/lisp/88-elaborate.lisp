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
      ((lambda (a) a) . (lambda (a) (global a)))
      ((lambda (a b) a b) . (lambda (a b) (seq (global a) (global b))))
      ((lambda (a b) (if a b 1)) . (lambda (a b) (if (global a) (global b) (quote 1))))
      ((lambda (a) (lambda (b) a)) . (lambda (a) (lambda (b) (global a)))))))
  (assert-true (core-term-p (elaborate '(lambda (a b) a)))))

(deftest elaborate-lambda-dotted-and-rest
  (assert-nil ($elab-check
    '(((lambda (a . r) r) . (lambda (a . r) (global r)))
      ((lambda (a b . r) a) . (lambda (a b . r) (global a)))
      ((lambda (a &rest r) r) . (lambda (a . r) (global r)))
      ((lambda (&rest r) r) . (lambda r (global r)))
      ((lambda r r) . (lambda r (global r)))
      ((lambda r) . (lambda r (quote nil)))))))

(deftest elaborate-lambda-bodies
  (assert-nil ($elab-check
    '(((lambda (a)) . (lambda (a) (quote nil)))
      ((lambda ()) . (lambda nil (quote nil)))
      ((lambda (a) 1 2 3) . (lambda (a) (seq (quote 1) (quote 2) (quote 3))))
      ((lambda (a) (progn 1 2)) . (lambda (a) (seq (quote 1) (quote 2))))))))

(deftest elaborate-lambda-scope-is-pushed-not-resolved
  ;; E2 resolves nothing: parameters are still (global SYM) until E5.
  (assert-nil ($elab-check
    '(((lambda (x) (lambda (y) (setq x y)))
       . (lambda (x) (lambda (y) (set! (global x) (global y)))))))))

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
    '(((let ((x 1)) x) . (let ((x (quote 1))) (global x)))
      ((let ((x 1) (y 2)) x y)
       . (let ((x (quote 1)) (y (quote 2))) (seq (global x) (global y))))
      ((let () 5) . (let nil (quote 5)))
      ((let nil 5) . (let nil (quote 5)))
      ((let ((x 1)) 1 2 3) . (let ((x (quote 1))) (seq (quote 1) (quote 2) (quote 3))))
      ((let ((x 1) (x 2)) x) . (let ((x (quote 1)) (x (quote 2))) (global x)))
      ((let ((x (let ((y 1)) y))) x)
       . (let ((x (let ((y (quote 1))) (global y)))) (global x)))
      ((let ((x 1)) (let ((y x)) y))
       . (let ((x (quote 1))) (let ((y (global x))) (global y))))
      ((let ((&rest 1)) &rest) . (let ((&rest (quote 1))) (global &rest))))))
  ;; a let is a single Core let, whatever the number of bindings
  (assert-eq (car (elaborate '(let ((a 1) (b 2) (c 3)) a))) 'let)
  (assert-equal (length (cadr (elaborate '(let ((a 1) (b 2) (c 3)) a)))) 3))

(deftest elaborate-let-star-is-nested-lets
  (assert-nil ($elab-check
    '(((let* () 5) . (let nil (quote 5)))
      ((let* ((x 1)) x) . (let ((x (quote 1))) (global x)))
      ((let* ((x 1) (y x)) y)
       . (let ((x (quote 1))) (let ((y (global x))) (global y))))
      ((let* ((x 1) (y 2)) x y)
       . (let ((x (quote 1))) (let ((y (quote 2))) (seq (global x) (global y)))))
      ((let* ((x 1) (x 2)) x)
       . (let ((x (quote 1))) (let ((x (quote 2))) (global x))))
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
;; in the Core frame, for E5 to resolve to the later position.
(deftest elaborate-let-repeated-name-kept
  (assert-equal (elaborate '(let ((x 1) (x 2)) x))
                '(let ((x (quote 1)) (x (quote 2))) (global x))))

;; A symbol whose print name is empty must not crash the keyword or & guards.
(deftest elaborate-empty-name-symbol
  (let ((e (intern "")))
    (assert-equal (elaborate e) (list 'global e))
    (assert-equal (elaborate (list 'lambda (list e) e)) (list 'lambda (list e) (list 'global e)))
    (assert-equal (elaborate (list 'let (list (list e 1)) e))
                  (list 'let (list (list e (list 'quote 1))) (list 'global e)))
    (assert-nil ($elab-check
      (list (cons e (list 'global e)))))))
