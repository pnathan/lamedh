;; WITH-FUEL fence accounting and KERNEL-FUEL-SET! fence guard (#455).
;; Mirrors the reference implementation's tests/test_guard_fences.rs: spend
;; inside a fence is debited from the enclosing budget on every exit path, and
;; KERNEL-FUEL-SET! is narrow-only while inside a fence.
;; Port-specific: not a copy of a reference tests/lisp file.

(defun ff-n (n) (if (< n 1) 'd (ff-n (- n 1))))
(defun ff-spin (n) (ff-spin (+ n 1)))
(def *ff-log* nil)

(deftest ff-normal-exit-debits-enclosing-budget
  ;; 100 recursive calls cost >= 100 trampoline steps; before the fix the
  ;; outer budget was restored to its pre-fence value, so r0 - r1 was ~0.
  (assert-true
    (with-fuel 100000
      (let ((r0 (fuel-remaining)))
        (with-fuel 50000 (ff-n 100))
        (< (fuel-remaining) (- r0 100))))))

(deftest ff-error-exit-debits-enclosing-budget
  ;; An exhausted inner fence spends everything armed to it (50).
  (assert-true
    (with-fuel 100000
      (let ((r0 (fuel-remaining)))
        (handler-case (with-fuel 50 (ff-spin 0)) (error (e) nil))
        (<= (fuel-remaining) (- r0 50))))))

(deftest ff-nonlocal-exit-debits-enclosing-budget
  (assert-true
    (with-fuel 100000
      (let ((r0 (fuel-remaining)))
        (catch 'ff-tag (with-fuel 50000 (ff-n 100) (throw 'ff-tag 1)))
        (< (fuel-remaining) (- r0 100))))))

(deftest ff-unarmed-outer-stays-unarmed
  (assert-equal (progn (with-fuel 1000 (ff-n 10)) (fuel-remaining)) nil))

(deftest ff-fuel-set-cannot-widen-inside-fence
  (assert-true
    (string-index-of
      (handler-case (with-fuel 1000 (kernel-fuel-set! 1000000) 'widened)
        (error (e) (error-message e)))
      "cannot widen or disarm inside a fuel fence")))

(deftest ff-fuel-set-cannot-disarm-inside-fence
  (assert-true
    (string-index-of
      (handler-case (with-fuel 1000 (kernel-fuel-set! nil) 'disarmed)
        (error (e) (error-message e)))
      "cannot widen or disarm inside a fuel fence")))

(deftest ff-fuel-set-may-narrow-inside-fence
  (assert-equal (with-fuel 1000 (kernel-fuel-set! 10) 'ok) 'ok))

(deftest ff-fuel-set-unrestricted-outside-fence
  (assert-equal (progn (kernel-fuel-set! nil) 'ok) 'ok))

(deftest ff-fuel-set-guard-ends-with-fence
  (assert-equal (progn (handler-case (with-fuel 1000 (kernel-fuel-set! nil)) (error (e) nil))
                       (kernel-fuel-set! nil)
                       'ok)
                'ok))

(deftest ff-fuel-set-cannot-widen-after-exhaustion
  ;; Cleanup forms run after exhaustion. They must not re-arm the fence.
  (setq *ff-log* nil)
  (handler-case
      (with-fuel 5000
        (unwind-protect (ff-spin 0)
          (setq *ff-log*
                (handler-case (progn (kernel-fuel-set! 1000000) 'widened)
                  (error (e) (error-message e))))))
    (error (e) nil))
  (assert-equal *ff-log* "kernel-fuel-set!: cannot widen or disarm inside a fuel fence"))

;; docs/fuel.md F4 to F7. The tests of this file also pass on the reference.

(defun ff-message (e) (error-message e))

(deftest ff-exhaustion-is-not-caught-inside-its-fence
  (assert-equal
    (handler-case (with-fuel 5000 (handler-case (ff-spin 0) (error (e) 'inside)))
      (error (e) (ff-message e)))
    "fuel exhausted (kernel step budget)")
  (assert-equal
    (handler-case (with-fuel 5000 (errorset '(ff-spin 0)) 'inside)
      (error (e) (ff-message e)))
    "fuel exhausted (kernel step budget)"))

(deftest ff-cleanup-cannot-stop-exhaustion
  (assert-equal
    (handler-case
        (with-fuel 5000 (handler-case (unwind-protect (ff-spin 0) (car 5)) (error (e) 'inside)))
      (error (e) (ff-message e)))
    "fuel exhausted (kernel step budget)")
  (assert-equal
    (handler-case
        (with-fuel 5000 (catch 'ff-tag (unwind-protect (ff-spin 0) (throw 'ff-tag 'inside))))
      (error (e) (ff-message e)))
    "fuel exhausted (kernel step budget)"))

(deftest ff-cleanup-runs-on-an-allowance
  (setq *ff-log* nil)
  (handler-case
      (with-fuel 5000
        (unwind-protect
            (unwind-protect (ff-spin 0)
              (setq *ff-log* (kernel-fuel-remaining))
              (ff-spin 0))
          (setq *ff-log* 'not-reached)))
    (error (e) nil))
  (assert-true (and (numberp *ff-log*) (> *ff-log* 200) (< *ff-log* 257))))

(deftest ff-caller-keeps-a-64th
  (assert-true
    (with-fuel 6400
      (handler-case (with-fuel 100000 (ff-spin 0)) (error (e) nil))
      (let ((left (kernel-fuel-remaining))) (and (> left 40) (< left 100))))))

(deftest ff-a-program-may-lift-its-own-budget
  (assert-equal
    (progn (kernel-fuel-set! 5000)
           (kernel-fuel-set! 9000)
           (let ((left (kernel-fuel-remaining)))
             (kernel-fuel-set! nil)
             (list (> left 5000) (kernel-fuel-remaining))))
    '(t nil)))

(deftest ff-budgets-are-checked
  (assert-equal
    (handler-case (with-fuel -1 1) (error (e) (ff-message e)))
    "with-fuel: budget must be a non-negative integer, got -1")
  (assert-equal
    (handler-case (kernel-fuel-set! 'a) (error (e) (ff-message e)))
    "KERNEL-FUEL-SET!: expected a non-negative integer or nil, got A"))

(deftest ff-a-childs-fuel-comes-from-its-parent
  (assert-true
    (with-fuel 100000000
      (let ((before (kernel-fuel-remaining)))
        (let ((child (spawn (:fuel 50000000) (+ 1 2))))
          (let ((during (kernel-fuel-remaining)))
            (and (< during (- before 49999999))
                 (equal (await child) 3)
                 (> (kernel-fuel-remaining) (+ during 30000000)))))))))

(deftest ff-a-childs-exhaustion-reaches-await
  (assert-true
    (string-index-of
      (handler-case (await (spawn (:fuel 500) (while t nil))) (error (e) (ff-message e)))
      "fuel exhausted")))

(defdynamic *ff-k* 0)
(deftest ff-an-empty-loop-is-not-free
  (assert-equal
    (handler-case (with-fuel 200 (for (*ff-k* 0 1000)) 'finished) (error (e) 'stopped))
    'stopped)
  (assert-equal
    (handler-case (with-fuel 200 (for (k 0 1000)) 'finished) (error (e) 'stopped))
    'stopped)
  (assert-equal
    (handler-case (with-fuel 200 (dotimes (k 1000)) 'finished) (error (e) 'stopped))
    'stopped))

(def ff-ran ())
(defun ff-cleanup (f)
  (setq ff-ran ())
  (let* ((o (handler-case (progn (with-fuel 100 (f)) 'done) (error (e) 'out))))
    (list o ff-ran)))
(deftest ff-exhaustion-in-a-cleanup-form-ends-the-fence
  (assert-equal (ff-cleanup (lambda () (unwind-protect 1 (while t 1) (setq ff-ran 2)))) '(out 2))
  (assert-equal (ff-cleanup (lambda () (unwind-protect (car 5) (while t 1) (setq ff-ran 2)))) '(out 2)))
(deftest ff-an-error-in-a-cleanup-form-is-discarded
  (assert-equal (ff-cleanup (lambda () (unwind-protect 1 (car 5) (setq ff-ran 2)))) '(done 2))
  (assert-equal
    (handler-case (unwind-protect (error "body") (error "cleanup")) (error (e) (ff-message e)))
    "body"))
(deftest ff-unwind-protect-in-a-cleanup-form-ends-normally
  (assert-equal
    (ff-cleanup (lambda ()
      (unwind-protect (while t 1) (progn (unwind-protect 1 2) (setq ff-ran 'after)))))
    '(out after)))
