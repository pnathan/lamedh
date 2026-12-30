;;; Common Lisp compatibility layer (issue #245).
;;;
;;; Closes the "CL by reflex" gap: the staples that fingers (and LLMs) type
;;; without thinking. Everything here is expressible over existing primitives,
;;; per the project's prefer-the-Lisp-layer philosophy.
;;;
;;; SETF places supported:
;;;   (setf sym v)                  -> (setq sym v)
;;;   (setf (gethash table k) v)    -> hash write   (collection first, as GETHASH)
;;;   (setf (fetch a i) v)          -> (store a i v)      (also aref)
;;;   (setf (elt seq i) v)          -> array/hash-aware store
;;;   (setf (name obj) v)           -> (set-name! obj v)  (struct accessors)
;;;
;;; CAVEAT: like the rest of the layer this is a *practical* subset — PLACE
;;; subforms are evaluated once per mention (PUSH/POP/INCF mention the place
;;; twice), so keep places side-effect-free. CAR/CDR are not places because
;;; cons cells are immutable in Lamedh (issue #114).

;; --- setf and places --------------------------------------------------------

;; Hygiene (#794): see lib/12-control.lisp.
(def $hyg-store store)

(defun setf-hash-store (table key value)
  "Write VALUE under KEY for a (gethash table key) place — collection
first, one order, like GETHASH itself (0.3 regularity). The Common Lisp
order (gethash key table) is not guessed at here either: a place that
GETHASH cannot read is not one SETF should write (issue #797)."
  (set-bang table key value)
  value)

(def $hyg-setf-hash-store setf-hash-store)

(defun setf-expand-1 (place value)
  "Expand one SETF pair into an assignment form."
  (cond
    ((symbolp place) (list 'setq place value))
    ((consp place)
     (let ((head (car place)))
       (cond
         ((eq head 'gethash)
          (list '$hyg-setf-hash-store (cadr place) (caddr place) value))
         ((or (eq head 'fetch) (eq head 'aref))
          (list '$hyg-store (cadr place) (caddr place) value))
         ((eq head 'elt)
          (list '$hyg-store (cadr place) (caddr place) value))
         ;; Accessor convention: (setf (point-x p) v) -> (set-point-x! p v).
         ;; Matches the mutators defstruct generates; an unknown accessor
         ;; surfaces as an unbound SET-...! error at the call site.
         (t (cons (intern (concat "SET-" (prin1-to-string head) "!"))
                  (list (cadr place) value))))))
    (t (error "setf: unsupported place"))))

(defun setf-expand (pairs)
  (cond ((null pairs) nil)
        ((null (cdr pairs)) (error "setf: odd number of arguments"))
        ((null (cddr pairs)) (setf-expand-1 (car pairs) (cadr pairs)))
        (t (cons 'progn
                 (cons (setf-expand-1 (car pairs) (cadr pairs))
                       (list (setf-expand (cddr pairs))))))))

(defmacro setf (&rest pairs)
  "CL-style SETF over the places listed in lib/21-cl-compat.lisp."
  (setf-expand pairs))

(defmacro push (item place)
  "Prepend ITEM to the list stored in PLACE; returns the new list."
  (setf-expand-1 place (list '$hyg-cons item place)))

(defmacro pop (place)
  "Remove and return the head of the list stored in PLACE."
  (let ((head (gensym)))
    (list 'let (list (list head (list '$hyg-car place)))
          (setf-expand-1 place (list '$hyg-cdr place))
          head)))

(defmacro incf (place &rest delta)
  "Increment PLACE by DELTA (default 1); returns the new value."
  (setf-expand-1 place (list '$hyg-+ place (if delta (car delta) 1))))

(defmacro decf (place &rest delta)
  "Decrement PLACE by DELTA (default 1); returns the new value."
  (setf-expand-1 place (list '$hyg-- place (if delta (car delta) 1))))

;; --- variable definition -----------------------------------------------------

(defmacro defparameter (name value &rest doc)
  "Define NAME as a dynamic variable and assign VALUE (CL DEFPARAMETER)."
  (cons 'defdynamic (cons name (cons value doc))))

;; --- sequence staples ---------------------------------------------------------

(defun remove (item lst)
  "Return LST without the elements EQUAL to ITEM (non-destructive)."
  (filter (lambda (x) (not (equal x item))) lst))

(defun count (item lst)
  "Number of elements of LST that are EQUAL to ITEM."
  (length (filter (lambda (x) (equal x item)) lst)))

(defun count-if (pred lst)
  "Number of elements of LST satisfying PRED."
  (length (filter pred lst)))

(defun $copy-list*-aux (lst acc)
  (if (consp lst)
      ($copy-list*-aux (cdr lst) (cons (car lst) acc))
      (reverse-aux acc lst)))

(defun copy-list* (lst)
  "Return a fresh copy of the spine of LST."
  ($copy-list*-aux lst nil))

(defun list-length* (lst)
  "CL alias for LENGTH on lists."
  (length lst))

(defun cl-reverse-aux (lst acc)
  (if (null lst) acc (cl-reverse-aux (cdr lst) (cons (car lst) acc))))

(defun reverse (seq)
  "Reverse a list or a string (extends the list-only REVERSE from lib/01)."
  (if (stringp seq)
      (list->string (cl-reverse-aux (string->list seq) nil))
      (cl-reverse-aux seq nil)))

(defun subseq (seq start &rest maybe-end)
  "Subsequence of a list or string from START (inclusive) to END (exclusive,
default: end of SEQ)."
  (if (stringp seq)
      (substring seq start
                 (if maybe-end (car maybe-end) (string-length* seq)))
      (let ((end (if maybe-end (car maybe-end) (length seq))))
        (take (drop seq start)
              (- ($refuse-sized end "SUBSEQ") ($refuse-sized start "SUBSEQ"))))))

(defun elt (seq n)
  "Element N of a list, string (as a one-character string), or array."
  (cond ((stringp seq) (substring seq n (+ n 1)))
        ((arrayp seq) (fetch seq n))
        (t (nth n seq))))

;; --- accessors ----------------------------------------------------------------

(defun first (lst) "CL alias for CAR." (car lst))
(defun rest (lst) "CL alias for CDR." (cdr lst))
(defun second (lst) "CL alias for CADR." (cadr lst))
(defun third (lst) "CL alias for CADDR." (caddr lst))

;; --- construction ----------------------------------------------------------------

(defun $make-list-aux (n x acc)
  (if (<= n 0) acc ($make-list-aux (- n 1) x (cons x acc))))

(defun make-list (n &key initial-element)
  "CL MAKE-LIST: a fresh list of N elements, each INITIAL-ELEMENT (default
NIL). (make-list 3 :initial-element 0) is (0 0 0)."
  ($make-list-aux n initial-element nil))

;; --- identity and types --------------------------------------------------------

(defun eql (a b)
  "CL EQL. Lamedh's EQ is identity: heap values compare by pointer, and
immediates (numbers, floats, chars, symbols, NIL, builtins) by value, so
(eq 1 1) is T and (eq 1 1.0) is NIL -- exactly what EQL adds over CL's
EQ -- making EQL the same relation as EQ (issue #816)."
  (eq a b))

(defun $equalp-ascii-fold (code)
  "ASCII-only case fold of char CODE: 65-90 (A-Z) fold to 97-122 (a-z);
every other code is unchanged, so #\\É and #\\é stay distinct."
  (if (and (>= code 65) (<= code 90)) (+ code 32) code))

(defun $equalp-char= (a b)
  "Two characters, equal ignoring ASCII case only."
  (= ($equalp-ascii-fold (char-code a)) ($equalp-ascii-fold (char-code b))))

(defun $equalp-string= (a b)
  "Two strings, equal ignoring ASCII case only: pairwise $equalp-char=
characters. Walks the character lists in a loop, so a long string compares
in linear time without recursion."
  (let ((ca (string->list a)) (cb (string->list b)) (ok t))
    (while (and ok (not (null ca)) (not (null cb)))
      (if ($equalp-char= (car ca) (car cb))
          (progn (setq ca (cdr ca)) (setq cb (cdr cb)))
          (setq ok nil)))
    (and ok (null ca) (null cb))))

(defun $equalp-cdr-loop (a b)
  "A and B are conses: loop over the cdr chains and recurse only into the
cars, so a proper list of any length compares without growing the stack
or hitting the recursion limit."
  (let ((ok t))
    (while (and ok (consp a) (consp b))
      (if (equalp (car a) (car b))
          (progn (setq a (cdr a)) (setq b (cdr b)))
          (setq ok nil)))
    (if ok (equalp a b) nil)))

(defun $equalp-array-loop (a b)
  "Two arrays, plain or typed in any mix: same length and elementwise
EQUALP. Loops over the indices and recurses only into the elements."
  (let ((n (array-length* a)) (i 0) (ok (= (array-length* a) (array-length* b))))
    (while (and ok (< i n))
      (if (equalp (fetch a i) (fetch b i))
          (setq i (+ i 1))
          (setq ok nil)))
    ok))

(defun $equalp-hash (a b)
  "Two hash tables: same number of keys, and each key of A present in B
(looked up the way the table itself does, with EQUAL) with an EQUALP
value. A key stored with the value NIL still counts as present. Only then
is B's key list searched, once for all such keys, through a table."
  (let* ((ka (keys a)) (kb (keys b)) (ok (= (length ka) (length kb))) (nils nil))
    (while (and ok (not (null ka)))
      (let* ((k (car ka)) (vb (gethash b k)))
        (when (and (null vb) (null nils))
          (setq nils (make-hash-table))
          (for-each (lambda (kb1) (when (null (gethash b kb1)) (sethash nils kb1 t))) kb))
        (if (if (null vb)
                (and (null (gethash a k)) (gethash nils k))
                (equalp (gethash a k) vb))
            (setq ka (cdr ka))
            (setq ok nil))))
    ok))

(defun $equalp-number (a b)
  "Whether the numbers A and B, of different types, have the same value.
`=` does this for all but a sized integer (#821) beside one of another width or
a float, which it refuses: such an integer is compared as a plain one."
  (cond ((and ($sized-p a) (or (floatp b) ($sized-p b))) ($equalp-sized a b))
        ((and ($sized-p b) (floatp a)) ($equalp-sized b a))
        (t (= a b))))

(defun $equalp-sized (a b)
  "$EQUALP-NUMBER for a sized A and a B of another type, sized or float."
  (cond ((not (= a (saturate-s64 a)))
         ;; A u64 above the plain integers. No other width holds it; a float
         ;; can only be equal to an even one, and then the halves are equal.
         (and (floatp b) (evenp a) (= (to-s64 (ash a -1)) (/ b 2.0))))
        ((floatp b) (= (to-s64 a) b))
        (t (and (= b (saturate-s64 b)) (= (to-s64 a) (to-s64 b))))))

(defun equalp (a b)
  "CL EQUALP (#816): like EQUAL, but numbers of any types compare with =,
and characters and strings compare ignoring ASCII case only. Two conses
match when their cars and cdrs EQUALP; two arrays (plain or typed, any
mix) match when they have the same length and EQUALP elements; two hash
tables match when they have the same keys with EQUALP values; two records
of the same brand match when their fields EQUALP in order; two condition
values match when their messages are EQUAL and their data EQUALP. EQ is
tested first, so a shared object costs nothing, and any other pair of
atoms falls back to EQUAL (NaN is EQUALP to itself; closures compare as
EQUAL does). Returns T or NIL."
  (cond ((eq a b) t)
        ((consp a) (if (consp b) ($equalp-cdr-loop a b) nil))
        ((consp b) nil)
        ((numberp a)
         (cond ((not (numberp b)) nil)
               ((eq (integer-type a) (integer-type b)) (= a b))
               (t ($equalp-number a b))))
        ((numberp b) nil)
        ((charp a) (if (charp b) ($equalp-char= a b) nil))
        ((charp b) nil)
        ((stringp a) (if (stringp b) ($equalp-string= a b) nil))
        ((stringp b) nil)
        ((arrayp a) (if (arrayp b) ($equalp-array-loop a b) nil))
        ((arrayp b) nil)
        ((hash-table-p a) (if (hash-table-p b) ($equalp-hash a b) nil))
        ((hash-table-p b) nil)
        ((record-brand a) (if (and (record-brand b)
                                   (eq (record-brand a) (record-brand b)))
                              (equalp (record-fields a) (record-fields b))
                              nil))
        ((record-brand b) nil)
        ((error-p a) (if (error-p b)
                         (and (equal (error-message a) (error-message b))
                              (equalp (error-data a) (error-data b)))
                         nil))
        ((error-p b) nil)
        (t (equal a b))))

(defun type-of (x)
  "CL TYPE-OF: a symbol naming X's runtime type. NULL, CONS, CHARACTER,
FLOAT, FLOAT32, INTEGER, STRING, SYMBOL, TYPED-ARRAY, ARRAY, HASH-TABLE, ERROR,
MACRO, FUNCTION (lambdas, builtins, fexprs and vau operatives), PORT or
EXTENSION; a record yields its brand, e.g. POINT for a DEFRECORD POINT.
Anything else is T."
  (cond ((null x) 'null)
        ((consp x) 'cons)
        ((charp x) 'character)
        ((float32p x) 'float32)
        ((floatp x) 'float)
        ((eq (integer-type x) 's64) 'integer)
        ((integer-type x) (integer-type x))
        ((stringp x) 'string)
        ((symbolp x) 'symbol)
        ((record-brand x) (record-brand x))
        ((typed-array-p x) 'typed-array)
        ((arrayp x) 'array)
        ((hash-table-p x) 'hash-table)
        ((error-p x) 'error)
        ((macrop x) 'macro)
        ((functionp x) 'function)
        ((port-p* x) 'port)
        ((extension-p x) 'extension)
        (t t)))

;; --- numbers -------------------------------------------------------------------

(defun rem (a b)
  "CL REM: remainder truncating toward zero (alias of REMAINDER).
Contrast MOD, which is always non-negative."
  (remainder a b))

;; --- hash tables ----------------------------------------------------------------

;; REMHASH is the kernel builtin as of 0.3 (collection first).
