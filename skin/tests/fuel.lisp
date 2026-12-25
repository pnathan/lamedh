;; The step budget (docs/fuel.md, #809). `run-skin.py` runs this file on Lean and
;; on the Rust reference and compares the output. Forms whose price depends on a
;; size, and code given to EVAL, are left out: Lean charges only the steps.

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
