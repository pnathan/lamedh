;; The step budget (docs/fuel.md, #809). `run-skin.py` runs this file on Lean and
;; on the Rust reference and compares the output.

(setq *variable-lock* ()) ; this file redefines Core functions
(defmacro $t (form)
  (list 'print (list 'list (list 'quote form) :read
    (list 'handler-case form (list 'error '(e) (list 'list ''error '(error-message e)))))))

;; What a call of F costs.
(def cost (lambda (f)
  (with-fuel 100000
    (let ((a (kernel-fuel-remaining))) (f) (- a (kernel-fuel-remaining))))))

($t (cost (lambda () 1)))
($t (cost (lambda () (+ 1 2))))
($t (cost (lambda () (if 1 (car nil) (cdr nil)))))
($t (cost (lambda () (if nil 1 2 3))))
($t (cost (lambda () (cond (nil 1) (t 2)))))
($t (cost (lambda () (cond (nil 1) (5)))))
($t (cost (lambda () (and 1 2 nil 3))))
($t (cost (lambda () (or nil nil 3 4))))
($t (cost (lambda () (progn 1 2 3))))
($t (cost (lambda () (let ((x 1) (y 2)) (+ x y)))))
($t (cost (lambda () (let* ((x 1) (y x)) y))))
($t (cost (lambda () (let ((x 0)) (while (< x 10) (setq x (+ x 1)))))))
($t (cost (lambda () (for (i 0 9) i))))
($t (cost (lambda () (for (i 0 9)))))
($t (cost (lambda () (block b (return-from b 1)))))
($t (cost (lambda () (catch 'a (throw 'a 1)))))
($t (cost (lambda () (unwind-protect 1 2))))
($t (cost (lambda () (handler-case (car 5) (error (e) 1)))))
($t (cost (lambda () ((lambda (x) x) 1))))
($t (cost (lambda () (prog (x) (setq x 1) (return x)))))
(defun fact (n) (if (< n 2) 1 (* n (fact (- n 1)))))
($t (cost (lambda () (fact 10))))
(defmacro twice (x) (list '+ x x))
($t (cost (lambda () (twice (car nil)))))
(def op (vau (o e) (eval (car o) e)))
(def con (vau (o e) 1))
($t (cost (lambda () (con (car nil)))))
(defmacro five () 5)
($t (cost (lambda () (list (five) (five)))))

($t (cost (lambda () #'car)))
($t (cost (lambda () (with-capabilities '(shell) 1 2))))
($t (cost (lambda () (with-capabilities (list) 1 2))))
;; Eight names cost a unit.
($t (cost (lambda () (lambda (a b c d e f g) 1))))
($t (cost (lambda () (lambda (a b c d e f g &rest h) 1))))
($t (cost (lambda () (fexpr (a b c d e f g h) 1))))
($t (cost (lambda () (prog (a b c d e f g h) (return 1)))))

;; F2: what does not fit does not run.
(def seen nil)
($t (with-fuel 4 (setq seen 'in) (setq seen 'out)))
($t seen)
($t (with-fuel 1 7))
($t (with-fuel 1))
($t (with-fuel))
($t (with-fuel 0 7))
($t (with-fuel -1 7))
($t (with-fuel 'a 7))

;; F3: the code inside cannot take the exhaustion.
($t (with-fuel 50 (handler-case (while t 1) (error (e) 'taken))))
($t (with-fuel 50 (catch 'a (while t 1))))
($t (with-fuel 50 (block b (while t 1))))
($t (handler-case (with-fuel 50 (while t 1)) (error (e) 'outside)))

;; F5: a nested fence, and what its caller keeps.
(defun spin () (while t 1))
($t (with-fuel 6400
      (handler-case (with-fuel 1000000 (spin)) (error (e) nil))
      (kernel-fuel-remaining)))
($t (with-fuel 6400
      (handler-case (with-fuel 100 (spin)) (error (e) nil))
      (kernel-fuel-remaining)))
($t (with-fuel 6400 (with-fuel 100 (+ 1 2)) (kernel-fuel-remaining)))
($t (with-fuel 6400 (catch 'a (with-fuel 100 (throw 'a 1))) (kernel-fuel-remaining)))

;; F6: cleanup forms have an allowance.
($t (with-fuel 50 (unwind-protect (spin) (print 'cleanup))))
($t (with-fuel 50 (unwind-protect (spin) (spin))))
($t (with-fuel 50 (unwind-protect (spin) (print (kernel-fuel-remaining)))))
($t (with-fuel 6400
      (handler-case (with-fuel 50 (unwind-protect (spin) (spin))) (error (e) nil))
      (kernel-fuel-remaining)))

;; F4: arming a budget.
($t (kernel-fuel-remaining))
($t (with-fuel 50 (kernel-fuel-set! 20) (kernel-fuel-remaining)))
($t (with-fuel 50 (kernel-fuel-set! 200)))
($t (with-fuel 50 (kernel-fuel-set! nil)))
($t (kernel-fuel-set! 'a))
($t (kernel-fuel-set! -1))
($t (let ((a (kernel-fuel-set! 100)) (b (kernel-fuel-set! 200)) (c (kernel-fuel-set! nil)))
      (list a b c)))
($t (kernel-fuel-remaining))

;; A fence hides the capabilities it masks from CAPABILITY-MASK-ALLOWS-P.
($t (capability-mask-allows-p 'shell))
($t (with-capabilities '(read-fs) (capability-mask-allows-p 'shell)))
($t (with-capabilities '(read-fs) (capability-mask-allows-p 'read-fs)))
($t (capability-mask-allows-p 3))
($t (capability-mask-allows-p "shell"))
($t (capability-mask-allows-p))

;; The checker's work is the host's (F10).
($t (cost (lambda () (check-type (+ 1 2)))))

;; Redefining a function that the Skin has too does not make a program pay for
;; the work of the Skin.
(def before (cost (lambda () (list 1 (car nil)))))
(def null (lambda (x) (eq x nil)))
(def consp (lambda (x) (not (atom x))))
($t (eq before (cost (lambda () (list 1 (car nil))))))

;; No tag of a program equals the one that exhaustion is thrown to.
($t (with-fuel 50 (catch (list nil) (while t 1)) 'escaped))
($t (with-fuel 50 (catch (array 1) (while t 1)) 'escaped))

;; A dotted rest name is not among the names that cost.
($t (cost (lambda () (lambda (a b c d e f g . h) 1))))
($t (cost (lambda () (lambda (a b c d e f &rest h) 1))))

;; An error in a cleanup form does not stop the next one.
(def seen nil)
($t (progn (unwind-protect 1 (car 1) (setq seen 'second)) seen))
($t (with-fuel 50 (unwind-protect (spin) (car 1) (setq seen 'third))))
($t seen)
($t (cost (lambda () (unwind-protect 1 2 3 4))))
($t (catch 'a (unwind-protect 1 (throw 'a 2) (setq seen 'fourth))))
($t seen)
;; Prices that depend on a size. $c prints what the evaluation of a form costs.
(defmacro $c (form)
  (list 'print (list 'list (list 'quote form) :read
    (list 'handler-case (list 'cost (list 'lambda () form))
          (list 'error '(e) (list 'list ''error '(error-message e)))))))
(def s33 "012345678901234567890123456789012")
(def l4 '(a b c d))
(def nested '((a . 1) ("bc" . 2) (c d)))
(def al '((a . 1) ("xx" . 2) ("yy" . 3)))
(def arr (list->array '(1 (2 3) "x")))
(def f64s (typed-array 100 'float64))
(def tab (let ((h (make-hash-table))) (sethash h 'a 1) (sethash h '(1 2) 2) h))

($c (length l4))
($c (length s33))
($c (equal nested '((a . 1) ("bc" . 2) (c d))))
($c (equal nested '((a . 1) ("bd" . 2) (c d))))
($c (equal s33 s33))
($c (last l4))
($c (nth 2 l4))
($c (nth 9 l4))
($c (nthcdr 3 l4))
($c (append l4 l4 l4))
($c (append))
($c (reverse l4))
($c (member 'c l4))
($c (assoc "yy" al))
($c (assoc 'z al))
($c (efface 'c l4))
($c (subst 1 'c nested))
($c (sublis '((a . 5) (c . 6)) nested))
($c (hash-code nested))
($c (gethash tab '(1 2)))
($c (sethash tab s33 nested))
($c (remhash tab s33))
($c (keys tab))
($c (array 10))
($c (typed-array 10 'int64))
($c (list->array l4))
($c (array->list arr))
($c (array-sum f64s))
($c (putp 'zz "k" 1))
($c (getp 'zz "k"))
($c (plist 'zz))
($c (remprop 'zz "k"))
($c (concat s33 "ab" s33))
($c (substring s33 1 2))
($c (index s33 1))
($c (string-upcase s33))
($c (string->number "12"))
($c (number->string 12345))
($c (string-join (list s33 "ab" s33) ","))
($c (string-split "a,b,c" ","))
($c (explode s33))
($c (implode '(a b)))
($c (princ-to-string nested))
($c (prin1-to-string nested))
($c (prin1-to-string s33))
($c (read-from-string "(a (b c) 1)"))
($c (string->utf8* s33))
($c (error-message (make-error "a" '(1 2))))
($c (handler-case (error '(1 2 3)) (error (e) 1)))
($c (regex-find* "[a-c]+" "xxabc" 0))
($c (optimize '(+ 1 (* 2 3))))
($c (list 1 2 3 4))
($c ((lambda (&rest r) r) 1 2 3 4))
($c `(1 ,(+ 1 1) ,@l4 (2 3)))

;; A macro call among the operands of an operative is expanded, and paid for,
;; whether the operative evaluates it or not.
($c (con (twice 1)))
($c (op (twice 1)))

;; Builtins that call back.
($c (mapcar car nested))
($c (mapcar (lambda (x) x) l4))
($c (mapcar length (list l4 l4)))
($c (maplist length l4))
($c (sort '(3 1 2 5 4) <))
($c (sort '(3 1 2 5 4) (lambda (a b) (< b a))))
($c (funcall length l4))
($c (funcall 'length l4))
($c (apply + '(1 2 3)))
($c (apply length (list l4)))
($c (reduce + '(1 2 3)))
($c (filter consp nested))

;; F9: new code pays for its size, and F8: a definition has a fixed price.
($c (eval '(+ 1 2)))
($c (eval '(progn (+ 1 2) (list 'a '(b c)))))
($c (eval '(twice (car nil))))
($c (eval '(lambda (x) (+ x 1))))
($c (macroexpand '(twice (car nil))))
($c (eval '(defun f1 (x) (+ x 1))))
($c (eval '(defun f8 (a b c d e f g h) (twice a))))
($c (eval '(defmacro m1 (x) "doc" (list '+ x 1))))
($c (eval '(defmacro m2 (&rest x) (cons '+ x))))
($c (eval '(progn (defmacro m3 (x) (list 'm4 x)) (macroexpand '(m3 1)))))
($c (when t 1 2))
($c (eval '(when t 1 2)))
($c (eval '(def g1 (lambda (x) x))))
;; Records and variants are libraries.
(require 'condensation)
(require 'variants)
($c (eval '(defrecord pt (x any) (y any))))
(defrecord pt (x int64) (y int64))
(def p (make-pt 1 2))
($c (make-pt 1 2))
($c (pt-x p))
($c (pt-p p))
($c (record-ref p 'y))
($c (record-with p 'x 9))
($c (equal p (make-pt 1 2)))
($c (eval '(defvariant shape (dot) (ring (r int64)))))
($c (nosuch (nosuch 1)))

;; The environment and the names that a builtin sees are the caller's.
($t (with-fuel 100000 (gethash (let ((zz 1)) (current-environment)) 'zz)))
($c ($eval-module-source "x" "(def a1 1)\n(def a2 (list 2 3))\n"))
($c (describe nested))
($t (with-fuel 1000 (regex-find* 5 "a")))
($c (defun-typed (ty int64) ((a int64) (b int64)) (+ a b)))
($c (defun-typed (ty int64) ((a int64) (b int64) (c int64) (d int64) (e int64)
                             (f int64) (g int64) (h int64)) (+ a b)))

($c (define '((da 5) (db (lambda (x) (twice x))))))
($c (define ((da 5) (db 6))))

;; F10 is for the library's own work: a program that has replaced a part of the
;; library's DEFUN pays for what runs, at a definition made before that too.
(defun define-later () (defun later (a) a))
(def auto $defun-auto-compile)
(def rounds 0)
(def $defun-auto-compile (lambda args (while t (setq rounds (+ rounds 1)))))
($t (with-fuel 300 (defun later (a) a)))
($t (with-fuel 300 (define-later)))
(def $defun-auto-compile auto)
($c (eval '(defun later (a) a)))

;; A definition that the program makes of a priced name has the price of its own
;; body, and the library's use of the old one is not affected.
(def length (lambda (x) 1))
($c (length l4))

;; A size that does not fit does not run.
($t (with-fuel 20 (array 1000)))
($t (with-fuel 20 (setq seen 'sized) (setq seen (array 1000))))
($t seen)

;; Cleanup forms (F4, F6): exhaustion in one ends the fence, whatever the body did,
;; and the forms after it run on the allowance. Other errors in one are discarded.
(def ran ())
(def outcomes (lambda (f n last)
  (if (< last n) ()
    (progn
      (setq ran ())
      (let ((o (handler-case (progn (with-fuel n (f)) 'done) (error (e) 'out))))
        (cons (cons o ran) (outcomes f (+ n 1) last)))))))
(def ran! (lambda (x) (setq ran (cons x ran))))
(print (outcomes (lambda () (unwind-protect 1 (ran! 1) (ran! 2) (ran! 3))) 0 40))
(print (outcomes (lambda () (unwind-protect 1 (while t 1) (ran! 2) (while t 1) (ran! 3))) 0 40))
(print (outcomes (lambda () (catch 'a (unwind-protect (throw 'a 1) (while t 1) (ran! 2)))) 0 40))
(print (outcomes (lambda () (handler-case (unwind-protect (car 5) (while t 1) (ran! 2)) (error (e) (ran! 'seen)))) 0 40))
(print (outcomes (lambda () (unwind-protect 1 (car 5) (ran! 2))) 0 40))
(print (outcomes (lambda () (unwind-protect (unwind-protect 1 (while t 1)) (ran! 2))) 0 40))
(print (outcomes (lambda () (eval '(unwind-protect 1 (while t 1) (ran! 2)))) 0 40))
(print (outcomes (lambda () (progn (with-fuel 8 (unwind-protect 1 (ran! 2) (ran! 3))) (ran! 'beyond))) 0 40))

;; An unwind-protect inside a cleanup form that runs on the allowance ends normally.
(def ran ())
(def inner (lambda () (handler-case (with-fuel 1000 (unwind-protect (while t 1)
  (progn (unwind-protect 1 (ran! 1)) (ran! 2)) (ran! 3))) (error (e) 'out))))
(print (inner))
(print ran)
;; A cleanup form sees what the one before it did to a local variable.
(print ((lambda (x) (unwind-protect x (setq x 5) (ran! x))) 1))
(print ran)
