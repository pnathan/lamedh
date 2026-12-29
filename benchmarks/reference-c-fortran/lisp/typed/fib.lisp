;; From ../../tri-impl/kernels-typed/fib.lisp (algorithm and size unchanged).
(defun-typed (fib int64) ((n int64)) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))
(if (eq (compiled-p 'fib) 'native) nil (error "fib: not NATIVE"))
($bench "fib" '(fib) (lambda () nil) (lambda () (fib 32)))
