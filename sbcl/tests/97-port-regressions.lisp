;; Port-only regressions: behaviour pinned for this port that has no
;; byte-for-byte counterpart under the reference implementation's
;; tests/lisp/ (every other fixture here is a verbatim copy of one).

(deftest port-funcall-symbol-designator
  ;; #533: a symbol in function position names its binding
  (assert-equal (funcall 'car '(1 2)) 1)
  (assert-equal (apply '+ '(1 2)) 3)
  (assert-equal (apply '+ 1 '(2)) 3)
  (assert-equal (mapcar 'car '((1))) '(1))
  (assert-equal (sort '(3 1 2) '<) '(1 2 3))
  ;; resolved in the calling environment, so a lexical binding is seen
  (assert-equal (let ((g (lambda (x) (* x 10)))) (funcall 'g 5)) 50))

(deftest port-funcall-symbol-designator-errors
  ;; #533: unbound names fail the way the reference FUNCALL/APPLY do
  (assert-equal (handler-case (funcall 'no-such-fn-533 1) (error (e) (error-message e)))
                "Function not found: NO-SUCH-FN-533")
  (assert-equal (handler-case (apply 'no-such-fn-533 '(1)) (error (e) (error-message e)))
                "Function not found: NO-SUCH-FN-533")
  ;; T names itself, which is not a function
  (assert-true (handler-case (progn (funcall 't 1) nil) (error (e) t))))

(deftest port-spawn-thread-keeps-the-callers-fences
  ;; #781, #783: the builtin itself clamps, not only the SPAWN operative
  (assert-equal (channel-recv (with-capabilities '()
                                (spawn-thread "(capability-mask-allows-p 'shell)" '(SHELL) nil)))
                '(:ok ()))
  (assert-equal (car (channel-recv (with-fuel 102000
                                     (spawn-thread "(let ((i 0)) (while (< i 100000) (setq i (+ i 1))) i)"
                                                   () 100000000))))
                ':error)
  (assert-equal (car (channel-recv (spawn-thread "(kernel-fuel-set! nil)" () 1000)))
                ':error))

(deftest port-big-integers-cost-their-size
  ;; Integers have no upper bound here (docs/fuel.md: one unit, 32 bytes).
  (assert-equal
   (mapcar (lambda (f) (handler-case (with-fuel 5000 (funcall f) 'ran) (error (e) 'stopped)))
           (list (lambda () (let ((x 3)) (for (i 1 40) (setq x (* x x)))))
                 (lambda () (ash 1 1000000000))
                 (lambda () (expt 3 1000000000))
                 (lambda () (let ((v 1)) (while t (setq v (+ v v)))))
                 (lambda () (let ((l nil)) (for (i 1 400) (setq l (cons 2000000000 l))) (apply * l)))
                 (lambda () (expt 2 70))))
   '(stopped stopped stopped stopped stopped ran)))

(deftest port-error-messages-abridge-values
  ;; A program can make the message without paying for it, so it has a bound.
  (let* ((text "0123456789") (deep '(1)) (inner ($list->array '(1 ()))) (loop ($list->array '(1)))
         (message (lambda (f) (handler-case (funcall f) (error (e) (error-message e))))))
    (dotimes (i 10) (setq text (concat text text)))
    (dotimes (i 60) (setq deep (cons deep deep)))
    (store loop 0 loop)
    (assert-true (< (string-length* (funcall message (lambda () (+ text 1)))) 100))
    (assert-true (< (string-length* (funcall message (lambda () (+ deep 1)))) 100))
    (assert-true (< (string-length* (funcall message (lambda () (car text)))) 100))
    (assert-equal (funcall message (lambda () (car ($list->array (list inner 3)))))
                  "CAR: not a list: #(#(1 ()) 3)")
    (assert-equal (funcall message (lambda () (car loop)))
                  "CAR: not a list: #(#<circular-array>)")))
