;;;; printer.lisp -- render Lamedh values back to readable text.

(in-package #:lamedh-rt)

(defun float-repr (f)
  ;; Non-finite values -- from IEEE float arithmetic (#534) or the
  ;; trap-masked ARRAY-SUM/ARRAY-DOT reductions -- print as the reference
  ;; does (Rust's f64 Display): inf, -inf, NaN.
  (cond ((sb-ext:float-nan-p f) (return-from float-repr "NaN"))
        ((sb-ext:float-infinity-p f) (return-from float-repr (if (plusp f) "inf" "-inf"))))
  (let ((s (let ((*read-default-float-format* 'double-float)) (prin1-to-string f))))
    ;; CL prints 3.0d0 / 1.0d5; Lamedh wants 3.0 / 100000.0 (no exponent
    ;; marker for plain doubles, matching the reference reader/printer,
    ;; which has no separate single/double float syntax).
    (let ((pos (position #\d s)))
      (if pos (concatenate 'string (subseq s 0 pos) (subseq s (1+ pos))) s))))

;;; Arrays (KERNEL Part III): `#(e1 ... en)`, abridged after +ARRAY-PRINT-LIMIT+
;;; elements with the unreadable marker `#<...N more>`; a back-reference to an
;;; array already being printed is `#<circular-array>`. Typed arrays print
;;; `#<typed-array:TYPE e1 ... en>`. Mirrors printer::print_elements (src/printer.rs).
(defconstant +array-print-limit+ 100)
(defvar *array-print-limit* +array-print-limit+
  "Elements shown before abridging; NIL means print every element.")
(defvar *arrays-in-progress* nil
  "Arrays currently being printed on this thread (by identity), for cycle detection.")

(declaim (ftype function lprint-1))
(defun print-array-elements (arr stream open close)
  (when (member arr *arrays-in-progress* :test #'eq)
    (write-string "#<circular-array>" stream)
    (return-from print-array-elements))
  (let* ((len (length arr))
         (shown (if *array-print-limit* (min *array-print-limit* len) len))
         (*arrays-in-progress* (cons arr *arrays-in-progress*)))
    (write-string open stream)
    (dotimes (i shown)
      (when (> i 0) (write-char #\Space stream))
      ;; Elements always print readably, even under PRINC (printer::print_elements
      ;; calls print() per element).
      (lprint-1 (aref arr i) stream t))
    (when (< shown len)
      (when (> shown 0) (write-char #\Space stream))
      (format stream "#<...~D more>" (- len shown)))
    (write-char close stream)))

(defun lprint-1 (v stream readably)
  (cond
    ;; The empty list prints as () everywhere, never NIL (KERNEL Part III).
    ((null v) (write-string "()" stream))
    ((eq v *t-sym*) (write-string "T" stream))
    ((symbolp v) (write-string (symbol-name v) stream))
    ((integerp v) (princ v stream))
    ((floatp v) (write-string (float-repr v) stream))
    ((characterp v)
     (if readably
         (format stream "'~A'" v)
         (write-char v stream)))
    ((stringp v)
     (if readably
         (progn (write-char #\" stream)
                (loop for c across v do
                  (case c
                    (#\" (write-string "\\\"" stream))
                    (#\\ (write-string "\\\\" stream))
                    (#\Newline (write-string "\\n" stream))
                    (#\Tab (write-string "\\t" stream))
                    (#\Return (write-string "\\r" stream))
                    (t (write-char c stream))))
                (write-char #\" stream))
         (write-string v stream)))
    ((consp v)
     (write-char #\( stream)
     (lprint-1 (car v) stream readably)
     (let ((rest (cdr v)))
       (loop
         (cond
           ((null rest) (return))
           ((consp rest) (write-char #\Space stream) (lprint-1 (car rest) stream readably) (setf rest (cdr rest)))
           (t (write-string " . " stream) (lprint-1 rest stream readably) (return)))))
     (write-char #\) stream))
    ((lamedh-struct-p v)
     (write-string "#S(" stream)
     (lprint-1 (lamedh-struct-type-name v) stream readably)
     (loop for f across (lamedh-struct-values v) do (write-char #\Space stream) (lprint-1 f stream readably))
     (write-char #\) stream))
    ;; Opaque tags match the reference printer (src/printer.rs).
    ((hash-table-p v) (write-string "<hash-table>" stream))
    ((simple-vector-p v) (print-array-elements v stream "#(" #\)))
    ((typed-array-p v)
     (print-array-elements v stream
                           (format nil "#<typed-array:~A~:[ ~;~]" (typed-array-elem-name v) (zerop (length v)))
                           #\>))
    ((lambda-obj-p v) (format stream "#<LAMBDA~@[ ~A~]>" (lambda-obj-name v)))
    ((macro-obj-p v) (write-string "#<MACRO>" stream))
    ((fexpr-obj-p v) (write-string "#<FEXPR>" stream))
    ((vau-obj-p v) (write-string "#<VAU>" stream))
    ((lenv-p v) (write-string "#<ENVIRONMENT>" stream))
    ((lamedh-error-obj-p v) (format stream "#<ERROR ~A>" (lamedh-error-obj-message v)))
    ((functionp v) (format stream "#<BUILTIN ~A>" (or (nth-value 2 (function-lambda-expression v)) "?")))
    (t (princ v stream))))

(defun lprint-to-string (v &optional (readably t))
  (with-output-to-string (s) (lprint-1 v s readably)))

;;; Values inside error messages. The program pays for the message only if it
;;; prints it, so making one must not take work in proportion to the value.

(defun abridge (v)
  "A copy of V that keeps enough for the first 60 characters of its printed form."
  (let ((left 60) (ellipsis (intern-lamedh "...")) (open nil))
    (labels ((copy (v)
               (cond ((not (plusp left)) ellipsis)
                     ((consp v)
                      (decf left)
                      (let* ((head (list (copy (car v)))) (last head))
                        (loop
                          (setf v (cdr v))
                          (cond ((atom v) (setf (cdr last) (copy v)) (return head))
                                ((not (plusp left)) (setf (cdr last) (list ellipsis)) (return head))
                                (t (decf left)
                                   (setf last (setf (cdr last) (list (copy (car v))))))))))
                     ((stringp v)
                      (decf left)
                      (if (> (length v) 60) (subseq v 0 61) v))
                     ((and (integerp v) (> (integer-length v) 1000))
                      (intern-lamedh (format nil "<integer of ~D bits>" (integer-length v))))
                     ((lamedh-struct-p v)
                      (decf left)
                      (make-lamedh-struct
                       :type-name (lamedh-struct-type-name v)
                       :values (coerce (loop for field across (lamedh-struct-values v)
                                             while (plusp left) collect (copy field))
                                       'simple-vector)))
                     ((lamedh-error-obj-p v)
                      (decf left)
                      (make-lamedh-error-obj :message (copy (lamedh-error-obj-message v))))
                     ((and (simple-vector-p v) (member v open :test #'eq))
                      (decf left)
                      (intern-lamedh "#<circular-array>"))
                     ((simple-vector-p v)
                      (decf left)
                      (push v open)
                      (prog1 (coerce (loop for item across v while (plusp left)
                                           collect (copy item))
                                     'simple-vector)
                        (pop open)))
                     (t (decf left) v))))
      (copy v))))

(defun err-val (v)
  "V for an error message: at most 60 characters, as the reference has it."
  (let ((text (lprint-to-string (abridge v))))
    (if (> (length text) 60)
        (concatenate 'string (subseq text 0 57) "...")
        text)))

(defun plain-datum-p (v)
  "Is V small, and made only of conses and atoms that CL prints in a few characters?"
  (let ((left 60))
    (labels ((plain (v)
               (and (plusp (decf left))
                    (typecase v
                      (cons (and (plain (car v)) (plain (cdr v))))
                      (string (<= (length v) 60))
                      (integer (<= (integer-length v) 200))
                      ((or symbol number character) t)))))
      (plain v))))

(defun condition-text (c)
  "The report of a CL condition. It can print any value that a primitive got, so a
large one is abridged."
  (if (and (typep c 'type-error) (not (plain-datum-p (type-error-datum c))))
      (format nil "The value~%  ~A~%is not of type~%  ~A"
              (err-val (type-error-datum c)) (type-error-expected-type c))
      (princ-to-string c)))

(defun lprint (v)
  "PRINT semantics: the READABLE representation, then a newline (matches
the reference implementation, not CL's leading-newline/trailing-space
framing); used by the (print ...) builtin."
  (format t "~A~%" (lprint-to-string v t))
  v)

(defun lprinc (v) (format t "~A" (lprint-to-string v nil)) v)
(defun lprin1 (v) (format t "~A" (lprint-to-string v t)) v)
