; Recursion that does not end is an error that a program can catch (#820); a
; tail call takes no room. The bound itself is not tested here: Lean's is
; 50,000 pending calls (`LamedhTest/Skin.lean`), and Rust's is not that yet.
(defun forever (n) (+ 1 (forever (+ n 1))))
(defun class-of-error (thunk)
  (handler-case (funcall thunk) (error (c) (error-class c))))
(print (class-of-error (lambda () (forever 0))))
(print (class-of-error (lambda () (funcall 'forever 0))))
(defun by-mapcar (n) (car (mapcar (lambda (x) (+ 1 (by-mapcar x))) (list n))))
(print (class-of-error (lambda () (by-mapcar 0))))
(defun by-let (n) (let ((x (by-let (+ n 1)))) (cond (x x) (t n))))
(print (class-of-error (lambda () (by-let 0))))

; A library function written in Lamedh.
(print (class-of-error (lambda () (hm-iota 100000000))))

; Cleanup runs, and there is room again afterwards.
(def cleaned ())
(defun with-cleanup () (unwind-protect (forever 0) (setq cleaned (cons 'yes cleaned))))
(print (list (class-of-error with-cleanup) (class-of-error with-cleanup) cleaned))
(defun depth (n) (if (= n 0) 0 (+ 1 (depth (- n 1)))))
(print (list (depth 5000) (class-of-error (lambda () (forever 0))) (depth 5000)))

; Tail calls.
(defun count-down (n) (if (= n 0) 'done (count-down (- n 1))))
(print (count-down 100000))
(defun even-steps (n) (cond ((= n 0) t) (t (odd-steps (- n 1)))))
(defun odd-steps (n) (if (= n 0) () (even-steps (- n 1))))
(print (even-steps 60000))
