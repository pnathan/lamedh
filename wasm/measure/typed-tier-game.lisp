;;; #672 design study: the wasm-game kernels (examples/wasm-game/lisp/game.lisp)
;;; with a deterministic setup, for typed-tier.mjs and the native comparison.
;;; Load game.lisp first.

(defvar *px* nil) (defvar *py* nil) (defvar *vx* nil) (defvar *vy* nil)
(defvar *ang* nil) (defvar *len* nil) (defvar *par* nil) (defvar *loc* nil) (defvar *wld* nil)

(defun game-reset ()
  (setq *px* (typed-array 10000 'float32)) (setq *py* (typed-array 10000 'float32))
  (setq *vx* (typed-array 10000 'float32)) (setq *vy* (typed-array 10000 'float32))
  (dotimes (i 10000)
    (aset *px* i (float32 (* i 0.01)))
    (aset *py* i (float32 (+ 1.0 (* i 0.001))))
    (aset *vx* i 1f0))
  (setq *ang* (typed-array 64 'float32)) (setq *len* (typed-array 64 'float32))
  (setq *par* (typed-array 64 'int64))
  (setq *loc* (typed-array 16 'float32)) (setq *wld* (typed-array 1024 'float32))
  (dotimes (b 64)
    (aset *ang* b (float32 (* 0.3 (sin (* b 0.5)))))
    (aset *len* b 1f0)
    (aset *par* b (- b 1)))
  t)

(defun game-particles (k)
  (dotimes (j k) (particles-step! *px* *py* *vx* *vy* 0.016f0)) k)
(defun game-skeleton (k)
  (dotimes (j k) (pose-skeleton! *ang* *len* *par* *loc* *wld*)) k)

;; The whole state, printed (float32 prints round-trip exactly).
(defun game-state () (list *px* *py* *vy* *wld*))
