;;; game.lisp -- the Lisp half of the wasm-game example (#620).
;;;
;;; Three game-shaped workloads, each called by the host once per frame:
;;;   particles-step!  typed, structure-of-arrays over packed float32 arrays
;;;   pose-skeleton!   typed, a chain of 4x4 float32 bone matrices
;;;   think            untyped game logic over records, calling a host builtin
;;; The host owns the arrays: it builds them once, hands them to Lisp every
;;; frame, and reads the results back in place, with no per-element copy.

;; ---- particles ------------------------------------------------------------

(defun-typed (particles-step! int64)
    ((px (array float32)) (py (array float32))
     (vx (array float32)) (vy (array float32)) (dt float32))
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

;; ---- skeleton -------------------------------------------------------------
;; Bone i rotates by angles[i] about z, then translates by lens[i] along x,
;; relative to its parent. world holds one column-major 4x4 per bone.

(defun-typed (pose-skeleton! int64)
    ((angles (array float32)) (lens (array float32)) (parents (array int64))
     (local (array float32)) (world (array float32)))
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

;; ---- game logic over records ----------------------------------------------

(defrecord Npc (x float64) (y float64) (hp int64) (mood symbol))

(defun spawn-npcs (n)
  (let ((out nil))
    (dotimes (i n) (setq out (cons (make-Npc (float i) 0.0 100 'calm) out)))
    out))

(defun think (npc frame)
  ;; host-noise is a host builtin the embedder registers (see src/game.rs).
  (let* ((dx (host-noise (+ (Npc-x npc) (float frame))))
         (x (+ (Npc-x npc) dx))
         (hp (if (< dx 0.0) (- (Npc-hp npc) 1) (Npc-hp npc))))
    (record-with (record-with (record-with npc 'x x) 'hp hp)
                 'mood (if (< hp 50) 'angry 'calm))))

(defun think-all (npcs frame)
  (mapcar (lambda (n) (think n frame)) npcs))

(defun npc-checksum (npcs)
  (let ((s 0.0)) (dolist (n npcs) (setq s (+ s (Npc-x n) (float (Npc-hp n))))) s))

;; ---- the per-frame entry point --------------------------------------------

(defvar *npcs* nil)

(defun tick (frame)
  (setq *npcs* (think-all *npcs* frame))
  frame)

;; A trivial function, for measuring the bare host->Lisp call cost.
(defun nop (x) x)
