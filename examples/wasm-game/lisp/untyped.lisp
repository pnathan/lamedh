;;; untyped.lisp -- the typed kernels of game.lisp as untyped functions with
;;; identical bodies, pinned to the interpreter (#620). Benchmark only: it
;;; measures what the typed tier buys over the interpreter on each build.

(defun particles-step-untyped! (px py vx vy dt)
  (declare (no-compile))   ; pin to the interpreter: plain defun would
                           ; auto-compile whatever it can infer
  ;; Gravity, integrate, bounce off the floor at y = 0. Returns the count.
  (let ((n (array-length* px)))
    (dotimes (i n)
      (let ((v (- (aref vy i) (* 9.8f0 dt))))
        (aset vy i v)
        (aset px i (+ (aref px i) (* (aref vx i) dt)))
        (let ((y (+ (aref py i) (* v dt))))
          (if (< y 0f0)
              (progn (aset py i (- 0f0 y))
                     (aset vy i (* -0.8f0 v)))
              (aset py i y)))))
    n))

(defun pose-skeleton-untyped! (angles lens parents local world)
  (declare (no-compile))   ; pin to the interpreter: plain defun would
                           ; auto-compile whatever it can infer
  (let ((n (array-length* angles)))
    (dotimes (b n)
      (let ((c (float32 (cos (float (aref angles b)))))
            (s (float32 (sin (float (aref angles b)))))
            (p (aref parents b))
            (o (* b 16)))
        ;; local = T(len,0,0) * Rz(angle), column-major.
        (aset local 0 c)    (aset local 1 s)   (aset local 2 0f0)  (aset local 3 0f0)
        (aset local 4 (- 0f0 s)) (aset local 5 c) (aset local 6 0f0) (aset local 7 0f0)
        (aset local 8 0f0)  (aset local 9 0f0) (aset local 10 1f0) (aset local 11 0f0)
        (aset local 12 (aref lens b)) (aset local 13 0f0) (aset local 14 0f0) (aset local 15 1f0)
        (if (< p 0)
            (dotimes (k 16) (aset world (+ o k) (aref local k)))
            ;; world[b] = world[p] * local
            (let ((q (* p 16)))
              (dotimes (col 4)
                (dotimes (row 4)
                  (let ((acc 0f0))
                    (dotimes (k 4)
                      (setq acc (+ acc (* (aref world (+ q (+ (* k 4) row)))
                                          (aref local (+ (* col 4) k))))))
                    (aset world (+ o (+ (* col 4) row)) acc))))))))
    n))
