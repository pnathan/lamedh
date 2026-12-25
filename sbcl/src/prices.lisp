;;;; prices.lisp -- what a primitive costs beyond the step of its call, while a
;;;; fuel budget is armed: the size prices of docs/fuel.md (#809).
;;;;
;;;; Mirrors src/evaluator/prices.rs. A price has a part that the arguments
;;;; determine, charged before the primitive runs, and a part charged on its
;;;; result. A primitive whose price depends on how far a pure search goes is
;;;; charged by running the search here first. Every charge is made as the walk
;;;; that it pays for goes, so a value whose shared parts make it exponentially
;;;; large as a tree is safe to measure.

(in-package #:lamedh-rt)

(defconstant +system-call+ 100 "A call into the operating system.")
(defconstant +interpreter+ 100000 "A new interpreter.")

;;; ---- sizes ------------------------------------------------------------------

(defun utf8-length (s)
  (declare (type string s))
  (if (typep s 'base-string)
      (length s)
      (let ((n 0))
        (declare (type fixnum n))
        (loop for c across s
              do (incf n (let ((code (char-code c)))
                           (cond ((< code #x80) 1) ((< code #x800) 2) ((< code #x10000) 3) (t 4)))))
        n)))

(defun blocks (bytes)
  "B of this many bytes."
  (ceiling bytes 32))

(defun integer-blocks (x)
  "B of an integer that takes more than 64 bits, else 0. The reference has none."
  (if (and (integerp x) (> (integer-length x) 64)) (ceiling (integer-length x) 256) 0))

(defun charge-text (s) (charge-kernel-fuel-n (blocks (utf8-length s))))

(defun long-name (sym)
  "What a symbol costs for its name: nothing, unless it takes more than one block."
  (max 0 (1- (blocks (utf8-length (symbol-name sym))))))

(defun text-bytes (v)
  "The bytes of the text that V names or holds, 0 for anything else."
  (cond ((stringp v) (utf8-length v))
        ((and v (symbolp v)) (utf8-length (symbol-name v)))
        (t 0)))

(defun charge-list (list)
  "L(LIST): its conses. The tail of an improper list is not counted."
  (loop while (consp list) do (charge-kernel-fuel) (setf list (cdr list))))

(defstruct array-exit "Everything inside ARRAY has been visited." array)
(defstruct field-pair "The fields of two records of one type, from I on." a b (i 0))

(defun charge-value (value measure)
  "T(VALUE) for the measure :TREE. H(VALUE) for :HASH, which leaves out the
contents of what EQUAL compares by identity."
  (let ((pending (list value))
        ;; The arrays that the part being visited is inside of.
        (open nil))
    (loop
      (when (null pending) (return))
      (let ((v (pop pending)))
        (typecase v
          (null)
          (cons
           (charge-kernel-fuel)
           (push (cdr v) pending)
           (push (car v) pending))
          (symbol (when (eq measure :tree) (charge-kernel-fuel-n (long-name v))))
          (string (charge-text v))
          (lamedh-struct
           (let ((fields (lamedh-struct-values v)))
             (charge-kernel-fuel-n (length fields))
             (loop for field across fields do (push field pending))))
          (lamedh-error-obj
           (charge-kernel-fuel-n 2)
           (push (lamedh-error-obj-message v) pending)
           (push (lamedh-error-obj-data v) pending))
          (array-exit (remhash (array-exit-array v) open))
          (simple-vector
           (when (eq measure :tree)
             (unless open (setf open (make-hash-table :test 'eq)))
             (unless (gethash v open)
               (setf (gethash v open) t)
               (charge-kernel-fuel-n (length v))
               (push (make-array-exit :array v) pending)
               (loop for item across v do (push item pending)))))
          (vector (when (eq measure :tree) (charge-kernel-fuel-n (length v))))
          (integer (charge-kernel-fuel-n (integer-blocks v))))))))

(defun charge-tree (value)
  "T(VALUE): new code (F9), or a value that is copied or sent."
  (when *kernel-fuel* (charge-value value :tree)))

(defun paid-equal (a b)
  "Whether A equals B, at C(A, B)."
  (let ((pending (list (cons a b))))
    (loop
      (when (null pending) (return t))
      (destructuring-bind (a . b) (pop pending)
        (cond
          ((and (stringp a) (stringp b))
           (let ((bytes (utf8-length a)))
             (unless (= bytes (utf8-length b)) (return nil))
             (charge-kernel-fuel-n (blocks bytes))
             (unless (string= a b) (return nil))))
          ((and (consp a) (consp b))
           (unless (eq a b)
             (charge-kernel-fuel)
             (push (cons (cdr a) (cdr b)) pending)
             (push (cons (car a) (car b)) pending)))
          ((or (consp a) (consp b)) (return nil))
          ((and (lamedh-struct-p a) (lamedh-struct-p b))
           (unless (eq a b)
             (unless (eq (lamedh-struct-type-name a) (lamedh-struct-type-name b)) (return nil))
             (charge-kernel-fuel)
             (let ((x (lamedh-struct-values a)) (y (lamedh-struct-values b)))
               (unless (= (length x) (length y)) (return nil))
               (when (plusp (length x)) (push (cons (make-field-pair :a x :b y) nil) pending)))))
          ((field-pair-p a)
           (let ((x (field-pair-a a)) (y (field-pair-b a)) (i (field-pair-i a)))
             (charge-kernel-fuel)
             (when (< (1+ i) (length x))
               (push (cons (make-field-pair :a x :b y :i (1+ i)) nil) pending))
             (push (cons (svref x i) (svref y i)) pending)))
          ((and (lamedh-error-obj-p a) (lamedh-error-obj-p b))
           (unless (eq a b)
             (charge-kernel-fuel)
             (push (cons (lamedh-error-obj-data a) (lamedh-error-obj-data b)) pending)
             (push (cons (lamedh-error-obj-message a) (lamedh-error-obj-message b)) pending)))
          (t
           (multiple-value-bind (alike params body-a body-b) (compare-callables a b)
             (cond
               (alike
                (charge-kernel-fuel-n (1+ params))
                ;; This host compares callables by identity.
                (unless (eq a b) (paid-equal body-a body-b) (return nil))
                (push (cons body-a body-b) pending))
               ((not (lamedh-eq a b)) (return nil))
               (t (charge-kernel-fuel-n (integer-blocks a)))))))))))

(defun compare-callables (a b)
  "For two closures, macros or operatives of one kind that were made in one
environment with the same parameters: T, the number of parameters and the two
bodies. Else NIL."
  (macrolet ((same (kind params rest)
               (flet ((slot (name) (intern (format nil "~A-~A" kind name) '#:lamedh-rt)))
                 `(when (and (,(slot "P") a) (,(slot "P") b)
                             (eq (,(slot "ENV") a) (,(slot "ENV") b))
                             (equal (,(slot params) a) (,(slot params) b))
                             ,@(when rest `((eq (,(slot rest) a) (,(slot rest) b)))))
                    (return-from compare-callables
                      (values t ,(if (string= params "PARAMS") `(length (,(slot params) a)) 0)
                              (,(slot "BODY") a) (,(slot "BODY") b)))))))
    (same lambda-obj "PARAMS" "REST")
    (same macro-obj "PARAMS" "REST")
    (same fexpr-obj "PARAMS" nil)
    (same vau-obj "OPERANDS-SYM" "ENV-SYM")
    nil))

(defun charge-lookup (key alist)
  "1 plus C(KEY, its car) for each element of ALIST up to the one that KEY finds."
  (loop while (consp alist) do
    (charge-kernel-fuel)
    (let ((pair (pop alist)))
      (when (and (consp pair) (paid-equal key (car pair))) (return)))))

(defun charge-printed (value escape)
  "T(VALUE) plus B of its printed text."
  (charge-value value :tree)
  (charge-text (lprint-to-string value escape)))

(defun charge-count (n)
  "1 unit for each of N, if N is a count at all."
  (when (and (integerp n) (plusp n)) (charge-kernel-fuel-n n)))

(defun charge-source (name)
  "T of the source of the function NAME, 0 if it has none."
  (when (and name (symbolp name))
    (let ((env (or *current-env* *global-env*)))
      (when (env-boundp env name)
        (let ((f (env-resolve env name)))
          (when (lambda-obj-p f)
            ;; (LAMBDA params body), as SEE-SOURCE builds it.
            (charge-kernel-fuel-n 3)
            (charge-list (lambda-obj-params f))
            (when (lambda-obj-rest f) (charge-kernel-fuel-n 2))
            (charge-value (lambda-obj-body f) :tree)))))))

;;; ---- the keys of hash tables ---------------------------------------------------
;;;
;;; C(key, stored key) needs the stored key, which CL does not give back. Only
;;; conses are compared to a cost that depends on it: for any other key, comparing
;;; it with itself costs the same. *STORED-KEYS* maps a table to a table of its
;;; cons keys, made at the first priced lookup of one.

(defvar *stored-keys* (make-hash-table :test 'eq :weakness :key :synchronized t))
(defvar *stored-keys-used* nil "True once *STORED-KEYS* has had an entry.")

(defun stored-key (key table)
  (if (atom key)
      key
      (let ((keys (gethash table *stored-keys*)))
        (unless keys
          (setf keys (make-hash-table :test 'equal))
          (loop for k being the hash-keys of table
                when (consp k) do (setf (gethash k keys) k))
          (setf (gethash table *stored-keys*) keys *stored-keys-used* t))
        (gethash key keys))))

(defun note-stored-key (key table)
  "KEY is about to be stored in TABLE. A key that is there already stays."
  (when (and *stored-keys-used* (consp key))
    (let ((keys (gethash table *stored-keys*)))
      (when (and keys (not (nth-value 1 (gethash key keys)))) (setf (gethash key keys) key)))))

(defun forget-stored-key (key table)
  (when (and *stored-keys-used* (consp key))
    (let ((keys (gethash table *stored-keys*))) (when keys (remhash key keys)))))

(defun charge-key (table key)
  "H(KEY), plus C(KEY, stored key) if it is there."
  (when (hash-table-p table)
    (charge-value key :hash)
    (when (nth-value 1 (gethash key table)) (paid-equal key (stored-key key table)))))

;;; ---- the table -------------------------------------------------------------------

(defstruct price
  "BEFORE is a function of the arguments, charging what they determine. AFTER
says what is charged on the result: NIL for nothing, :SIZE for T of it,
:ELEMENTS for 1 per element, :ARRAY for T of it if it is an array, :REQUESTED for the data that arrived. BEFORE has
charged for the data requested then, and returned the units."
  (before nil :type (or null function))
  (after nil :type symbol))

(defvar *prices* (make-hash-table :test 'eq :synchronized t :weakness :key)
  "From a native function to its PRICE. The functions cost the same under any
name, so the function is the key.")

(defun set-price (names after before)
  "Price the functions that NAMES are bound to. A name that this host does not
define is skipped: the lists follow docs/fuel.md."
  (dolist (name names)
    (let ((sym (lsym name)))
      (when (env-boundp *global-env* sym)
        (let ((fn (env-resolve *global-env* sym)))
          (when (functionp fn)
            (setf (gethash fn *prices*) (make-price :before before :after after))))))))

(defmacro defprice (names (&rest lambda-list) after &body before)
  "Price NAMES. BEFORE sees the arguments under LAMBDA-LIST, with NIL for each one
that is missing; a wrong number or type is priced at 0 here and reported by the
primitive."
  `(set-price ',names ,after
              ,(when before
                 `(lambda (args)
                    (declare (ignorable args))
                    (destructuring-bind (&optional ,@lambda-list &rest %more) args
                      (declare (ignore %more))
                      ,@before)))))

(defun apply-native (fn args)
  "Call the native function FN with ARGS, at its price."
  (if (null *kernel-fuel*)
      (apply fn args)
      (let* ((price (gethash fn *prices*))
             (before (and price (price-before price)))
             (after (and price (price-after price))))
        ;; Many primitives look a symbol up by its name, and may copy it.
        (dolist (arg args)
          (when (and arg (symbolp arg)) (charge-kernel-fuel-n (long-name arg))))
        (let ((paid (and before (funcall before args))))
          (cond
            ((null after) (apply fn args))
            ((eq after :requested)
             (let ((arrived nil))
               ;; What did not arrive is given back.
               (unwind-protect
                    (let ((result (apply fn args)))
                      (setf arrived (tree-size result))
                      result)
                 (unless (fuel-exhausted-p)
                   (let ((extra (- (or arrived 0) paid)))
                     (if (plusp extra)
                         (charge-kernel-fuel-n extra)
                         (when *kernel-fuel* (decf *kernel-fuel* extra))))))))
            (t
             (let ((result (apply fn args)))
               (ecase after
                 (:size (charge-tree result))
                 (:elements (charge-list result))
                 (:array (when (lamedh-array-p result) (charge-tree result))))
               result)))))))

(defun tree-size (value)
  "T(VALUE), charging nothing. For data already in memory."
  (let ((*kernel-fuel* most-positive-fixnum))
    (charge-value value :tree)
    (- most-positive-fixnum *kernel-fuel*)))

;;; Integers have no upper bound here, and the reference has only 64 bits. A small
;;; one is free, as there.
(defun product-bits (a)
  "A lower bound of what the factor A adds to the size of a product. A product of
63 of these bits does not fit in 64 bits with a sign."
  (if (integerp a) (max 0 (1- (integer-length a))) 0))
(defun charge-product (args)
  "For each step of a product that grows past 64 bits, the product of the two
sizes, for the work, and the size of the result."
  (let ((bits 0))
    (dolist (a args)
      (let ((n (product-bits a)))
        (when (>= (+ bits n) 63)
          (charge-kernel-fuel-n (* (1+ (floor bits 256)) (1+ (floor n 256)))))
        (incf bits n)))
    (when (>= bits 63) (charge-kernel-fuel-n (1+ (floor bits 256))))))
(defun charge-quotient (args)
  "The product of the sizes of each two operands, if one takes more than 64 bits."
  (when (some (lambda (a) (plusp (integer-blocks a))) args)
    (loop for (a b) on args
          do (charge-kernel-fuel-n (* (max 1 (integer-blocks a)) (max 1 (integer-blocks b)))))))
(defprice ("PLUS" "+" "DIFFERENCE" "-" "ADD1" "1+" "SUB1" "1-" "=" "<" "LESSP" ">" "GREATERP"
           "MAX" "MIN" "ZEROP" "PLUSP" "EVENP" "ODDP" "FLOAT" "FLOOR" "CEILING" "ROUND" "TRUNCATE"
           "SQRT" "SIN" "COS" "TAN" "LOG" "EXP" "SIGNUM" "RANDOM" "RANDOM-SEED!"
           "LOGIOR" "LOGAND" "LOGXOR" "LOGNOT")
    () nil
  (dolist (a args) (when (integerp a) (charge-kernel-fuel-n (integer-blocks a)))))
(defprice ("TIMES" "*") () nil (charge-product args))
;; The least common multiple of small integers can be as large as their product.
(defprice ("LCM") () nil (charge-quotient args) (charge-product args))
(defprice ("QUOTIENT" "/" "REMAINDER" "MOD" "GCD") () nil (charge-quotient args))
(defprice ("ISQRT") (n) nil (charge-kernel-fuel-n (expt (integer-blocks n) 2)))
(defprice ("EXPT") (a b) nil
  (when (and (integerp a) (integerp b) (plusp b) (> (abs a) 1))
    (let ((bits (* b (product-bits a))))
      (when (>= bits 63) (charge-kernel-fuel-n (expt (1+ (floor bits 256)) 2))))))
(defprice ("ASH" "LEFTSHIFT") (n count) nil
  (when (and (integerp n) (integerp count) (/= n 0))
    (let ((bits (+ (integer-length n) (max count 0))))
      (when (> bits 64) (charge-kernel-fuel-n (ceiling bits 256))))))

;;; No size price. Listed, so that a primitive without a price is a mistake that
;;; a test can find.
(defprice ("CONS" "CAR" "CDR" "ATOM" "NOT" "LIST" "FUNCALL"
           "STRINGP" "NUMBERP" "FIXP" "FLOATP" "CHARP" "SYMBOLP" "BOUNDP" "FUNCTIONP" "MACROP"
           "HASH-TABLE-P" "ARRAYP" "TYPED-ARRAY-P" "EXTENSION-P" "ERROR-P" "ENVIRONMENT-P"
           "CHAR-CODE" "CODE-CHAR" "MAKE-CHAR"
           "CHAR-ALPHABETIC-P*" "CHAR-NUMERIC-P*" "CHAR-UPPERCASE-P*" "CHAR-LOWERCASE-P*"
           "FETCH" "AREF" "STORE" "ASET" "ARRAY-LENGTH*" "MAKE-HASH-TABLE"
           "SET" "GENSYM" "SET-FLAG" "CLEAR-FLAG" "FLAG-SET-P" "PROVIDE" "REQUIRE"
           "RECORD-REF" "RECORD-SET!" "RECORD-BRAND" "RECORD-COMPILED-P" "ERROR-DATA"
           "THE-ENVIRONMENT" "CAPABILITY-MASK-ALLOWS-P" "FEATURE-ENABLED-P"
           "KERNEL-FUEL-SET!" "KERNEL-FUEL-REMAINING" "TERPRI" "MONOTONIC-MICROS" "COMPILED-P"
           "PORT-P*" "PORT-KIND*" "PORT-OPEN-P*" "PORT-INPUT-P*" "PORT-OUTPUT-P*"
           "PORT-SEEKABLE-P*" "PORT-POSITION*" "PORT-STDIN*" "PORT-STDOUT*" "PORT-STDERR*"
           "PORT-OPEN-OUTPUT-BYTES*"
           "NET-HANDLE-P*" "NET-HANDLE-KIND*" "NET-HANDLE-OPEN-P*"
           "OS-PROCESS-P*" "OS-PROCESS-OPEN-P*" "OS-PROCESS-ID*" "REGEX-P*" "OS-PRNG-STEP*"
           "TLS-AVAILABLE-P*"
           ;; Priced where their parts run.
           "EVAL" "ERRORSET" "EVLIS" "MACROEXPAND")
    () nil)

;;; Lists and arrays.
(defprice ("$LENGTH") (x) nil (if (stringp x) (charge-text x) (charge-list x)))
(defprice ("EQ") (a b) nil (unless (and (consp a) (consp b)) (paid-equal a b)))
(defprice ("LAST" "$LIST->ARRAY") (list) nil (charge-list list))
(defprice ("NTH" "NTHCDR") (n list) nil
  (when (integerp n)
    (loop while (and (plusp n) (consp list)) do (charge-kernel-fuel) (pop list) (decf n))))
(defprice ("APPEND") () nil (loop for (list . more) on args while more do (charge-list list)))
(defprice ("ASSOC") (key alist) nil (charge-lookup key alist))
(defprice ("SUBST") (new old form) nil
  new
  (let ((pending (list form)))
    (loop while pending do
      (let ((part (pop pending)))
        (charge-kernel-fuel)
        (when (and (not (paid-equal old part)) (consp part))
          (charge-kernel-fuel)
          (push (cdr part) pending)
          (push (car part) pending))))))
(defprice ("SUBLIS") (alist form) nil
  (let ((pending (list form)))
    (loop while pending do
      (let ((part (pop pending)))
        (charge-kernel-fuel)
        (cond ((consp part)
               (charge-kernel-fuel)
               (push (cdr part) pending)
               (push (car part) pending))
              (t (charge-lookup part alist)))))))
(defprice ("GETHASH" "SETHASH" "SET-BANG" "REMHASH") (table key) nil (charge-key table key))
(defprice ("KEYS") (table) nil
  (when (hash-table-p table) (charge-kernel-fuel-n (hash-table-count table))))
(defprice ("ARRAY" "MAKE-ARRAY") (n) nil (charge-count n))
(defprice ("TYPED-ARRAY") (n) nil (when (integerp n) (charge-count (blocks (* 8 n)))))
(defprice ("$ARRAY->LIST") (array) nil
  (when (vectorp array) (charge-kernel-fuel-n (length array))))
(defprice ("ARRAY-SUM" "ARRAY-DOT") () nil
  (dolist (a args) (when (lamedh-array-p a) (charge-kernel-fuel-n (blocks (* 8 (length a)))))))
(defprice ("RECORD-NEW") () nil (charge-kernel-fuel-n (max 0 (1- (length args)))))
(defprice ("RECORD-WITH" "RECORD-FIELDS") (record) nil
  (when (lamedh-struct-p record)
    (charge-kernel-fuel-n (length (lamedh-struct-values record)))))
(defprice ("PLIST" "FEATURES") () :elements)
;; The variables of this host's environments are not listed.
(defprice ("CURRENT-ENVIRONMENT") () nil)
(defprice ("GETP" "PUTP" "REMPROP") (sym indicator) nil
  sym (charge-kernel-fuel-n (blocks (text-bytes indicator))))

;;; Text.
(defprice ("CONCAT") () nil
  (charge-kernel-fuel-n (blocks (loop for a in args sum (text-bytes a)))))
(defprice ("SUBSTRING" "INDEX" "STRING-LENGTH*" "STRING->NUMBER" "INTERN") (text) nil
  (charge-kernel-fuel-n (blocks (text-bytes text))))
(defprice ("ERROR-MESSAGE") (x) :size (unless (lamedh-error-obj-p x) (charge-tree x)))
(defprice ("NUMBER->STRING" "PORT-NAME*" "NET-HANDLE-NAME*" "REGEX-PATTERN*"
           "PORT-OUTPUT-CONTENTS*" "$MODULE-SOURCE-LOOKUP" "$MODULE-SEARCH-PATHS"
           "$AVAILABLE-MODULE-NAMES" "CHANNEL-RECV")
    () :size)
(defun pieces-bytes (pieces)
  "The bytes of the text in the list PIECES, and how many pieces there are."
  (loop while (consp pieces)
        for piece = (pop pieces)
        sum (text-bytes piece) into bytes
        count t into n
        finally (return (values bytes n))))
(defprice ("IMPLODE" "MAKNAM") (pieces) nil
  (charge-kernel-fuel-n (blocks (pieces-bytes pieces))))
(defprice ("STRING-JOIN*") (pieces separator) nil
  (multiple-value-bind (bytes n) (pieces-bytes pieces)
    ;; The text read, then the text built, which is as long.
    (charge-kernel-fuel-n (* 2 (blocks (+ bytes (* (text-bytes separator) (max 0 (1- n)))))))))
(defprice ("MAKE-ERROR") (message) nil
  (unless (or (null args) (stringp message)) (charge-printed message t)))
(defprice ("ERROR") (message) nil
  (unless (or (null args) (stringp message) (lamedh-error-obj-p message))
    (charge-printed message t)))
(defprice ("STRING->UTF8*") (text) nil (charge-kernel-fuel-n (text-bytes text)))
(defprice ("UTF8->STRING*" "UTF8->STRING-LOSSY*" "PORT-OPEN-INPUT-BYTES*") (bytes) nil
  (when (simple-vector-p bytes) (charge-kernel-fuel-n (length bytes))))
(defprice ("STRING-CASEFOLD*" "STRING-UPCASE*" "STRING-DOWNCASE*" "REGEX-ESCAPE*"
           "STRING->LIST*" "STRING-SPLIT*" "EXPLODE"
           "READ-STRING" "READ-FROM-STRING" "READ-ALL-POSITIONED")
    (text) :size
  (charge-kernel-fuel-n (blocks (text-bytes text))))
(defprice ("READ") () :size)
(defprice ("PRINT") (x) nil
  (charge-value x :tree)
  (charge-kernel-fuel-n (blocks (1+ (utf8-length (lprint-to-string x t))))))
(defprice ("PRIN1" "PRIN1-TO-STRING") (x) nil (when args (charge-printed x t)))
(defprice ("PRINC" "PRINC-TO-STRING") (x) nil (when args (charge-printed x nil)))
(defprice ("REGEX-COMPILE*") (pattern) nil (charge-kernel-fuel-n (text-bytes pattern)))
(defprice ("REGEX-IS-MATCH*" "REGEX-FIND*" "REGEX-FIND-ALL*" "REGEX-CAPTURES*"
           "REGEX-CAPTURES-NAMED*" "REGEX-REPLACE*" "REGEX-REPLACE-ALL*" "REGEX-SPLIT*")
    (regex text) :size
  (let ((pattern (max 1 (text-bytes (if (lregex-p regex) (lregex-pattern regex) regex)))))
    (unless (lregex-p regex) (charge-kernel-fuel-n pattern))
    (charge-kernel-fuel-n (* pattern (blocks (text-bytes text))))))

;;; Callbacks. The list is known, so all of it is paid for at the start.
(defprice ("APPLY") () nil (charge-list (car (last args))))
(defprice ("MAPCAR" "MAPLIST") (fn list) nil fn (charge-list list))
(defprice ("SORT") (list) nil (charge-list list))

;;; Definitions and reflection.
(defprice ("OPTIMIZE" "SEXPR-RENAME") (form) :size (charge-value form :tree))
(defprice ("SEE-SOURCE" "SEE-TYPE") (name) nil (charge-source name))
(defprice ("RECORD-DECLARE" "VARIANT-DECLARE" "DECLARE-TYPE!" "DECLARE-INSTANCE!"
           "DECLARE-PROTOCOL-DISPATCH!")
    () nil
  (dolist (arg args) (charge-value arg :tree)))
;; Their text is charged when it has been read.
(defprice ("LOAD-FILE") (path) nil
  (charge-kernel-fuel-n +system-call+)
  (charge-kernel-fuel-n (blocks (text-bytes path))))
(defprice ("$EVAL-MODULE-SOURCE") (name source) nil
  name (charge-kernel-fuel-n (blocks (text-bytes source))))

;;; Ports, the system and new interpreters.
(defprice ("PORT-READ-BYTE*" "PORT-WRITE-BYTE*") () nil (charge-kernel-fuel))
(defprice ("PORT-WRITE-BYTES*") (port bytes) nil port (charge-value bytes :tree))
(defprice ("PORT-READ-BYTES*") (port n) :requested
  port (charge-count n) (if (and (integerp n) (plusp n)) n 0))
(defun charge-system-call (args)
  (charge-kernel-fuel-n +system-call+)
  (dolist (arg args) (charge-value arg :tree)))
(defprice ("UDP-RECEIVE-FROM*") (handle n) :requested
  handle (charge-system-call args) (charge-count n) (if (and (integerp n) (plusp n)) n 0))
(defprice ("OS-RANDOM-BYTES*") (n) :requested
  (charge-system-call args) (charge-count n) (if (and (integerp n) (plusp n)) n 0))
(defprice ("READ-FILE" "WRITE-FILE" "FILE-EXISTS-P" "DIRECTORY-P" "FILE-P" "FILE-READABLE-P"
           "FILE-WRITABLE-P" "FILE-EXECUTABLE-P" "FILE-SIZE" "DIRECTORY-FILES" "FILE-NEWER-P"
           "CHMOD" "CREATE-DIRECTORY" "DELETE-FILE" "RENAME-FILE" "MAKE-TEMP-FILE"
           "MAKE-TEMP-DIRECTORY" "OS-LINUX-STAT" "OS-LINUX-READLINK"
           "PORT-OPEN-INPUT-FILE*" "PORT-OPEN-OUTPUT-FILE*" "PORT-OPEN-APPEND-FILE*"
           "PORT-FLUSH*" "PORT-CLOSE*" "PORT-SEEK*"
           "NET-RESOLVE*" "NET-LOCAL-ADDR*" "NET-PEER-ADDR*" "NET-HANDLE-CLOSE*"
           "TCP-CONNECT*" "TCP-LISTEN*" "TCP-ACCEPT*" "TCP-SHUTDOWN*" "TCP-SET-READ-TIMEOUT*"
           "TCP-SET-WRITE-TIMEOUT*" "UDP-BIND*" "UDP-CONNECT*" "UDP-SEND-TO*" "UDP-SEND*"
           "UDP-SET-TIMEOUT*"
           "OS-ARGS*" "OS-EXECUTABLE-PATH*" "OS-CWD*" "OS-CHDIR*" "OS-ENV-GET*" "OS-ENV-LIST*"
           "OS-ENV-SET*" "OS-ENV-UNSET*" "OS-PID*" "OS-PPID*" "OS-HOSTNAME*" "OS-NOW*"
           "OS-MONOTONIC-NANOS*" "OS-SLEEP*" "OS-SIGNAL*"
           "TLS-WRAP-CLIENT*" "TLS-WRAP-CLIENT-INSECURE*" "TLS-WRAP-SERVER*" "TLS-ALPN-PROTOCOL*"
           "TLS-PEER-CERTIFICATES*" "TLS-PEER-CERTIFICATE-SUMMARY*" "TLS-SNI-HOSTNAME*"
           "SHELL" "OS-SPAWN*" "OS-PROCESS-WAIT*" "OS-PROCESS-TRY-WAIT*" "OS-PROCESS-KILL*"
           "OS-PROCESS-TERMINATE*")
    () :size
  (charge-system-call args))
(defprice ("SPAWN-THREAD") () nil (charge-kernel-fuel-n +interpreter+))
(defprice ("MAKE-ENVIRONMENT") () nil (unless args (charge-kernel-fuel-n +interpreter+)))

;;; ---- records with native accessors ----------------------------------------------

(defun priced-constructor (fn)
  "FN, at the price of the body (RECORD-NEW 'name field...)."
  (setf (gethash fn *prices*)
        (make-price :before (lambda (args)
                              (charge-kernel-fuel-n (+ 3 (* 2 (length args))))
                              (dolist (arg args) (when (lamedh-array-p arg) (charge-value arg :tree))))))
  fn)

(defun priced-accessor (fn units)
  "FN, at the UNITS of its body: 4 for (RECORD-REF self 'field), 5 for
(RECORD-SET! self 'field value). An array put in or taken out costs its size."
  (setf (gethash fn *prices*)
        (make-price :before (lambda (args)
                              (charge-kernel-fuel-n units)
                              (dolist (arg args) (when (lamedh-array-p arg) (charge-tree arg))))
                    :after :array))
  fn)

;;; ---- definitions (docs/fuel.md F8) -----------------------------------------------

(defvar *definition-macro* nil "The library's DEFUN.")
(defvar *definition-kernel* nil
  "Alist of (symbol . value) for every global that the library's DEFUN uses,
directly or through what it calls, captured once the library is loaded. The
fixed price holds while each is still bound to that object.")

(defun capture-definition-kernel ()
  (let ((defun-sym (lsym "DEFUN")) (seen (make-hash-table :test 'eq)) (kernel nil))
    (labels ((visit-code (code)
               (cond ((consp code) (visit-code (car code)) (visit-code (cdr code)))
                     ((and code (symbolp code) (not (gethash code seen)))
                      (setf (gethash code seen) t)
                      (unless (or (self-evaluating-symbol-p code) (dynamic-sym-p code)
                                  (not (env-boundp *global-env* code)))
                        (let ((v (env-resolve *global-env* code)))
                          (when (callable-p v)
                            (push (cons code v) kernel)
                            (cond ((lambda-obj-p v) (visit-code (lambda-obj-body v)))
                                  ((macro-obj-p v) (visit-code (macro-obj-body v)))
                                  ((vau-obj-p v) (visit-code (vau-obj-body v)))
                                  ((fexpr-obj-p v) (visit-code (fexpr-obj-body v))))))))))) 
      (visit-code defun-sym))
    (setf *definition-macro* (env-resolve *global-env* defun-sym)
          *definition-kernel* kernel)))

(defun priced-definition-p (m env)
  "Is this, under a budget, a call of the library's DEFUN that runs only the
library's own code?"
  (and *kernel-fuel* (same-library-code-p m *definition-macro* env)
       (progn
         (charge-kernel-fuel-n (lenv-made env))
         (every (lambda (cell)
                  (and (env-boundp env (car cell))
                       (same-library-code-p (env-resolve env (car cell)) (cdr cell) env)))
                *definition-kernel*))))

(defun same-library-code-p (now own env)
  "Is NOW the library's OWN operator, or the copy of it that another world has?"
  (or (eq now own)
      (flet ((root-p (e) (eq e (env-root env))))
        (cond ((and (lambda-obj-p now) (lambda-obj-p own))
               (and (eq (lambda-obj-body now) (lambda-obj-body own))
                    (eq (lambda-obj-params now) (lambda-obj-params own))
                    (root-p (lambda-obj-env now))))
              ((and (macro-obj-p now) (macro-obj-p own))
               (and (eq (macro-obj-body now) (macro-obj-body own))
                    (eq (macro-obj-params now) (macro-obj-params own))
                    (root-p (macro-obj-env now))))))))

(defun run-definition (m form env)
  "Evaluate the DEFUN FORM at its fixed price. The library's work is part of it."
  (charge-kernel-fuel-n +definition-price+)
  (charge-kernel-fuel-n (lenv-made env))
  (when (consp (cdr form)) (charge-names (bound-names (caddr form))))
  (let ((*kernel-fuel* nil) (*fuel-budget* nil)
        ;; Code compiled here could not run under the budget.
        (*lambda-compile-hook* nil))
    (leval (expand-macro-call m (cdr form)) env)))

(defun bound-names (params)
  "The length of the parameter list of the lambda that DEFUN makes from PARAMS.
After &OPTIONAL or &KEY, that is one &REST parameter."
  (let ((n 0))
    (loop while (consp params) do
      (when (member (pop params) (list (lsym "&OPTIONAL") (lsym "&KEY"))) (return-from bound-names (+ n 2)))
      (incf n))
    n))
