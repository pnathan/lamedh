;; From ../../tri-impl/kernels-typed/msort.lisp (algorithm and size unchanged):
;; typed cons lists (#731), cells bump-allocated in the call arena.
(defun-typed (gen (list int64)) ((n int64) (x int64) (acc (list int64)))
  (if (= n 0) acc
      (gen (- n 1) (mod (+ (* x 1664525) 1013904223) 4294967296) (cons x acc))))
(defun-typed (rev (list int64)) ((l (list int64)) (acc (list int64)))
  (if (null l) acc (rev (cdr l) (cons (car l) acc))))
(defun-typed (split (pair (list int64) (list int64)))
    ((l (list int64)) (a (list int64)) (b (list int64)))
  (if (null l) (cons a b)
      (split (cdr l) (cons (car l) b) a)))
(defun-typed (merge (list int64)) ((a (list int64)) (b (list int64)) (acc (list int64)))
  (if (null a) (rev acc b)
      (if (null b) (rev acc a)
          (if (< (car b) (car a))
              (merge a (cdr b) (cons (car b) acc))
              (merge (cdr a) b (cons (car a) acc))))))
(defun-typed (msort (list int64)) ((l (list int64)))
  (if (null l) l
      (if (null (cdr l)) l
          (let ((halves (split l '() '())))
            (merge (msort (car halves)) (msort (cdr halves)) '())))))
(defun-typed (check int64) ((l (list int64)) (prev int64) (acc int64))
  (if (null l) acc
      (if (< (car l) prev) (- 0 1)
          (check (cdr l) (car l) (mod (+ (* acc 31) (car l)) 1000000007)))))
(defun-typed (run int64) ((reps int64))
  (let ((r 0) (tot 0))
    (while (< r reps)
      (setq tot (+ tot (check (msort (gen 100000 (+ r 42) '())) 0 0)))
      (setq r (+ r 1)))
    tot))
(if (eq (compiled-p 'run) 'native) nil (error "run: not NATIVE"))
($bench "msort" '(gen rev split merge msort check run) (lambda () nil) (lambda () (run 1)))
