;;; SBCL edition prelude: shims that let ../lisp/consing.lisp run unchanged
;;; as Common Lisp (run.sh concatenates this file with it, rewriting `(def `
;;; to `(defparameter ` and DROP-BIG to add a full GC). No type declarations,
;;; default optimization policy: idiomatic untyped Common Lisp.
(defpackage :consing (:use :cl) (:shadow #:reduce #:sort #:member #:gethash))
(in-package :consing)
(setf *print-pretty* nil)
(defmacro while (c &body b) `(loop while ,c do (progn ,@b)))
(defun os-monotonic-nanos* ()
  (* (get-internal-real-time) (floor 1000000000 internal-time-units-per-second)))
(defun os-env-get* (n) (sb-ext:posix-getenv n))
(defparameter *argv* (cdr sb-ext:*posix-argv*))
(defun filter (p l) (remove-if-not p l))
(defun reduce (f l init) (cl:reduce f l :initial-value init))
(defun sort (l p) (cl:sort (copy-list l) p))   ; Lamedh's SORT is non-destructive
(defun member (x l) (cl:member x l :test #'equal))
(defun gethash (h k) (values (cl:gethash k h)))
(defun sethash (h k v) (setf (cl:gethash k h) v))
(defun concat (a b) (concatenate 'string a b))
(defun number->string (n) (princ-to-string n))
(defun make-lht () (make-hash-table))   ; LHT rows are Lamedh-only; filtered out
(defun lht-put! (h k v) (sethash h k v))
(defun lht-get (h k) (gethash h k))
(defun os-sleep* (ms) (declare (ignore ms)) nil)
