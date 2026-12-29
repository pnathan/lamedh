;; Shared timing driver for the lamedh side of benchmarks/reference-c-fortran.
;; ($bench NAME FNS SETUP THUNK): runs SETUP (untimed) then THUNK (timed)
;; REPS times, REPS = first script argument, and prints
;;   NAME RESULT MEDIAN_NS MIN_NS TIER...
;; A second argument "setup-only" skips THUNK (instruction-count baseline).
;; TIER is (compiled-p f) for every kernel function named in FNS.
(require 'os)  ; os:monotonic-nanos; the default boot no longer loads OS
(defun $bench (name fns setup thunk)
  (let ((reps (parse-integer (car *argv*))) (ts '()) (res nil) (r 0) (prev nil)
        (skip (equal (cadr *argv*) "setup-only")))
    (while (< r reps)
      (funcall setup)
      (let ((t0 (os:monotonic-nanos)))
        (setq res (if skip 'skip (funcall thunk)))
        (setq ts (cons (- (os:monotonic-nanos) t0) ts)))
      (if (and prev (not (equal prev res))) (error "result changed between reps") nil)
      (setq prev res)
      (setq r (+ r 1)))
    (let ((s (sort ts (function <))))
      (format t "~a ~a ~a ~a~{ ~a~}~%" name res (nth (quotient reps 2) s) (car s)
              (mapcar (function compiled-p) fns)))))

;; Vector data shared by dot/saxpy: a[k] = k mod 3, b[k] = k mod 2 (see c/kernels.c).
(defvar *vec-n* 65536)
(defvar *vec-reps* 100)
(defun $vec-fill (a b ty)
  (let ((k 0))
    (while (< k *vec-n*)
      (if (eq ty 'float32)
          (progn (aset a k (float32 (mod k 3))) (aset b k (float32 (mod k 2))))
          (progn (aset a k (float (mod k 3))) (aset b k (float (mod k 2)))))
      (setq k (+ k 1)))))
