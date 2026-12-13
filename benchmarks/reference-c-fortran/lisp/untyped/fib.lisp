;; From ../../tri-impl/kernels/fib.lisp (algorithm and size unchanged).
(defun fib (n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))
($bench "fib" '(fib) (lambda () nil) (lambda () (fib 32)))
