;;;; host-regressions.lisp -- host-level (Common Lisp) regression checks for
;;;; the port's embedding entry points, which the Lamedh-level fixtures
;;;; cannot reach. Loaded by run-tests.lisp; RUN-HOST-REGRESSIONS returns
;;;; true when every check passes.

(in-package #:lamedh-rt)

(defparameter *late-parse-error-script*
  (format nil "(def $late-a 1)~%(princ \"one\") (terpri)~%(princ (+ 1 2)) (terpri)~%(princ (+ 3~%")
  "Two well-formed forms' worth of output, then a truncated third form.")

(defun capture-run (thunk)
  "Returns (VALUES STDOUT READER-ERROR-P) for THUNK."
  (let ((errored nil))
    (values (with-output-to-string (*standard-output*)
              (handler-case (funcall thunk)
                (lamedh-reader-error () (setf errored t))))
            errored)))

(defun host-check (name ok)
  (format t "~&; host ~:[FAIL~;ok  ~] ~A~%" ok name)
  ok)

;;; ---- fuel prices (docs/fuel.md, #809) -------------------------------------------

(defun unpriced-natives ()
  "The names of the native functions that the price table leaves out."
  (let ((names nil))
    (maphash (lambda (sym v)
               (when (and (functionp v) (null (gethash v *prices*))) (push sym names)))
             (lenv-table *global-env*))
    (when names (format t "~&; no price: ~{~A~^ ~}~%" names))
    names))

(defun price-list-examples ()
  "The rows (FORM UNITS) of the table of step prices in docs/fuel.md."
  (let ((rows nil) (in-table nil))
    (dolist (line (uiop:read-file-lines
                   (asdf:system-relative-pathname :lamedh "../docs/fuel.md")))
      (cond ((search "<!-- fuel-examples -->" line) (setf in-table t))
            ((search "<!-- /fuel-examples -->" line) (setf in-table nil))
            ((and in-table (uiop:string-prefix-p "| `" line))
             (let ((end (position #\` line :start 3)))
               (push (list (lread (subseq line 3 end))
                           (parse-integer line :start (1+ (position #\| line :start end))
                                               :junk-allowed t))
                     rows)))))
    (nreverse rows)))

(defun wrong-step-prices ()
  "The examples of docs/fuel.md whose cost here is another. The table leaves out
the entry price, which RUN-STRING, not LEVAL, charges."
  (let ((rows (price-list-examples)))
    (if (null rows)
        '(:no-examples)
        (loop for (form units) in rows
              for spent = (let ((*kernel-fuel* 1000000)
                                (*fuel-budget* (make-fuel-budget :armed :program)))
                            (leval form *global-env*)
                            (- 1000000 *kernel-fuel*))
              unless (eql spent units)
                collect form
                and do (format t "~&; ~A costs ~D, not ~D~%" (lprint-to-string form t) spent units)))))

(defun run-host-regressions ()
  (let ((expected (format nil "one~%3~%")) (results nil))
    ;; #541: forms before a late parse error run (and print) before it is signalled.
    (multiple-value-bind (out errored)
        (capture-run (lambda () (run-string *late-parse-error-script*)))
      (push (host-check "run-string: late parse error still signalled" errored) results)
      (push (host-check "run-string: earlier forms' output precedes the parse error"
                        (string= out expected))
            results)
      (push (host-check "run-string: earlier forms' effects persist"
                        (eql (leval (lread "$late-a") *global-env*) 1))
            results))
    (uiop:with-temporary-file (:stream s :pathname path :type "lisp")
      (write-string *late-parse-error-script* s)
      :close-stream
      (multiple-value-bind (out errored) (capture-run (lambda () (run-file path)))
        (push (host-check "run-file: late parse error still signalled" errored) results)
        (push (host-check "run-file: earlier forms' output precedes the parse error"
                          (string= out expected))
              results)))
    (push (host-check "run-string: returns the last form's value"
                      (eql (run-string "(+ 1 1) (+ 2 3)") 5))
          results)
    (push (host-check "run-string: empty source returns NIL" (null (run-string "  ; nothing"))) results)
    (push (host-check "fuel: every native primitive has a price" (null (unpriced-natives)))
          results)
    (push (host-check "fuel: the step prices of docs/fuel.md" (null (wrong-step-prices))) results)
    (every #'identity results)))
