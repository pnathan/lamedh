;; From ../../tri-impl/kernels/ack.lisp (algorithm and size unchanged).
(defun ack (m n)
  (if (= m 0) (+ n 1)
      (if (= n 0) (ack (- m 1) 1)
          (ack (- m 1) (ack m (- n 1))))))
($bench "ack" '(ack) (lambda () nil) (lambda () (ack 3 8)))
