;;; HANDLER-CASE with several clauses (#815, KERNEL.md Part VIII): the first clause
;;; whose head matches the condition runs. run-skin.py runs this file on both
;;; implementations: they must print the same.
(defmacro show (form)
  `(progn (princ (prin1-to-string ',form)) (princ " => ")
          (print (handler-case ,form (t (c) (list 'error (error-message c)))))))

;; Before the library: no protocol, and only the heads that match everything.
(show (handler-case (error "m") (error (e) 'error)))
(show (handler-case (error "m") (condition (e) 'condition)))
(show (handler-case (error "m") (t (e) 't)))
(show (handler-case (error "m" 5) (foo (e) 'foo) (error (e) (list (error-message e) (error-data e)))))
(show (handler-case (error "m") (foo (e) 'foo)))
(show (handler-case (error "m") (foo (e) 'foo) (bar () 'bar)))

(require 'condensation)
(defrecord point (x int64) (y int64))
(defrecord condish (message string) (data string))
(defrecord bare (v any))

;; Order
(show (handler-case (error "boom") (point (p) 'point) (error (e) 'error) (t (e) 't)))
(show (handler-case (error "boom") (t (e) 't) (error (e) 'error)))
(show (handler-case (error "boom") (point (p) 'point) (t () 't) (error (e) 'error)))
(show (handler-case 'fine (point (p) 'point) (error (e) 'error)))

;; Records are signalled as they are, and matched by type
(show (handler-case (error (make-point 1 2)) (point (p) (record-ref p 'x))))
(show (handler-case (error (make-point 1 2)) (condish (c) 'condish) (point (p) p) (error (e) 'error)))
(show (handler-case (error (make-point 1 2)) (condish (c) 'condish)))
(show (handler-case (error (make-point 1 2)) (error (p) (list (error-p p) (error-message p) (error-data p)))))
(show (handler-case (error (make-condish "m" "d")) (condish (c) (list (error-message c) (condish-data c)))))
(show (handler-case (error (make-bare 1)) (bare () 'bare)))
(show (let ((p (make-point 1 2))) (handler-case (error p) (point (q) (eq p q)))))
(show (let ((p (make-point 1 2))) (handler-case (error p "more") (point (q) (eq p q)))))
(show (let ((p (make-point 1 2)))
  (handler-case (handler-case (error p) (condish (c) 'condish)) (point (q) (eq p q)))))
(show (let ((c (make-error "m" '(1))))
  (handler-case (handler-case (error c) (condish (c) 'condish)) (error (d) (eq c d)))))
(show (errorset '(error (make-point 1 2))))
(show (errorset '(handler-case (error "x") (point (p) 'p) (error (e) 'caught))))
(show (errorset '(handler-case (error "x") (point (p) 'p))))

;; Protocols
(defprotocol show-it "doc")
(definstance show-it ((p point)) string "pt")
(show (handler-case (error (make-point 7 8)) (show-it (c) 'show-it) (error (e) 'error)))
(show (handler-case (error (make-condish "a" "b")) (show-it (c) 'show-it) (error (e) 'error)))
(show (handler-case (error "plain") (show-it (c) 'show-it) (error (e) 'error)))
(show (handler-case (car 5) (show-it (c) 'show-it)))
(defun late-probe (c) (handler-case (error c) (show-it (x) 'late) (error (e) 'error)))
(show (late-probe (make-condish "a" "b")))
(definstance show-it ((c condish)) string "condish")
(show (late-probe (make-condish "a" "b")))
(defprotocol of-errors "doc")
(definstance of-errors ((c error)) string "any error")
(show (handler-case (error "plain") (of-errors (c) (of-errors c))))
(show (handler-case (car 5) (of-errors (c) (of-errors c))))
(show (handler-case (error (make-point 1 2)) (of-errors (c) 'of-errors) (point (p) 'point)))
(show (let ((show-it 5) ($condition-implements-p 6)) (handler-case (error (make-point 7 8)) (show-it (c) 'show-it))))

;; Types with the names that match everything
(defrecord condition (msg string))
(show (handler-case (error "plain") (condition (e) 'condition)))

;; Other heads match nothing
(show (handler-case (error "m") (5 (e) 5) ("s" (e) 's) (() (e) 'nil) ((a b) (e) 'list) (error (e) 'error)))
(show (handler-case (error "m") (:key (e) 'key) (car (e) 'car) (show (e) 'macro) (error (e) 'error)))

;; Shapes are checked when a clause is reached
(show (handler-case 1 (bad)))
(show (handler-case (error "x") (bad)))
(show (handler-case (error "x") (error (e) 'first) (bad)))
(show (handler-case (error "x") (point) (error (e) 'e)))
(show (handler-case 1))
(show (handler-case))
(show (handler-case (error "x") (error (e))))
(show (handler-case (error "x") (foo (e)) (error (e f) (error-message e))))

;; Nesting, exits, and errors in a handler
(show (handler-case (handler-case (error (make-point 1 2)) (error (e) 'inner)) (point (p) 'outer)))
(show (handler-case (handler-case (error (make-point 1 2)) (condish (c) 'inner)) (point (p) (list 'outer (record-ref p 'y)))))
(show (handler-case (handler-case (error "one") (error (e) (error "two"))) (point (p) 'p) (error (e) (error-message e))))
(show (handler-case (error "one") (foo (e) 1) (error (e) (error "two")) (error (e) 'again)))
(show (catch 'tag (handler-case (throw 'tag 'thrown) (point (p) 'point) (error (e) 'error) (t (x) 't))))
(show (block out (handler-case (return-from out 'returned) (point (p) 'point) (error (e) 'error))))
(show (let ((log nil))
  (handler-case (unwind-protect (error (make-point 3 4)) (setq log (cons 'cleaned log)))
    (point (p) (cons (record-ref p 'x) log)) (error (e) 'error))))
(show (let ((n 0)) (handler-case (error "x") (foo (e) (setq n 1)) (error (e) (setq n (+ n 10)))) n))
(show (let ((e 'outer)) (handler-case (error "x") (foo (e) e) (error () e))))
(show (let ((x 5)) (handler-case (error "x") (foo (x) x) (error (y) (when x (list x (error-message y)))))))
(show (restart-case (handler-case (error "boom") (point (p) 'point) (error (e) (invoke-restart 'use-value 'recovered)))
  (use-value (v) v)))
(show (handler-case (handler-bind ((error (lambda (e) nil))) (error "still"))
  (point (p) 'point) (error (e) (list 'saw (error-message e)))))
(show (handler-case (eval '(car 5)) (point (p) 'point) (t (e) (error-message e))))
(defun many (n) (handler-case (error "x") (a (e) 1) (b (e) 2) (c (e) 3) (error (e) (* n 2))))
(show (list (many 1) (many 2)))

;; The protocols of conditions
(show (list (condition-message (make-error "m" 3)) (condition-data (make-error "m" 3)) (condition-report (make-error "m" 3))))
(show (list (condition-message (make-point 1 2)) (condition-data (make-point 1 2)) (condition-report (make-point 1 2))))
(definstance condition-message ((p point)) string (concat "point at " (princ-to-string (point-x p))))
(show (list (condition-message (make-point 1 2)) (condition-report (make-point 1 2)) (error-message (make-point 1 2))))
(show (error-message 5))
(show (error-data "s"))
(show (error-p (make-point 1 2)))

;; Fuel
(defmacro cost (form)
  `(with-fuel 100000 (let ((n (kernel-fuel-remaining))) ,form (- n (kernel-fuel-remaining)))))
(show (list (cost (handler-case 1 (error (e) 2))) (cost (handler-case 1 (point (e) 2) (error (e) 2)))
            (cost (handler-case (error "x") (error (e) 2))) (cost (handler-case (error "x") (foo (e) 2) (error (e) 2)))
            (cost (handler-case (error "x") (foo (e) 2) (bar (e) 2) (error (e) 2)))
            (cost (handler-case (error (make-point 1 2)) (point (e) 2)))))
(show (handler-case (with-fuel 50 (handler-case (while t 1) (point (p) 'point) (error (e) 'inside))) (error (e) 'outside)))
