;; From ../../tri-impl/kernels/tailsum.lisp (algorithm and size unchanged).
(defun tsum (n acc) (if (= n 0) acc (tsum (- n 1) (+ acc n))))
($bench "tailsum" '(tsum) (lambda () nil) (lambda () (tsum 10000000 0)))
