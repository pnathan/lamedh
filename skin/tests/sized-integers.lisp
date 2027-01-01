;;; Integers of a declared width (#821): S8 to U64 beside the plain integer, S64.
;;; run-skin.py runs this file on both implementations: they must print the same.
;; Each form, what it gives, and whether it set OVERFLOW.
(setq *variable-lock* ()) ; this file redefines Core functions
(defmacro show forms
  `(mapc (lambda (form)
           (clear-all-flags)
           (let ((r (handler-case (eval form)
                      (t (c) (list 'error (error-class c) (error-message c))))))
             (princ (prin1-to-string form)) (princ " => ") (princ (prin1-to-string r))
             (when (flag-set-p 'overflow) (princ " overflow")) (terpri)))
         ',forms))
(defun mapc (f xs) (while xs (f (car xs)) (setq xs (cdr xs))))

;; Every operation at the edges of every type.
(def types '((s8 -128 127) (u8 0 255) (s16 -32768 32767) (u16 0 65535)
             (s32 -2147483648 2147483647) (u32 0 4294967295)))
(def u64s '(0u64 1u64 2u64 9223372036854775807u64 9223372036854775808u64
            18446744073709551614u64 18446744073709551615u64))
(defun sized (ty n) (string->number (concat (princ-to-string n) (princ-to-string ty))))
(defun table (xs ys)
  (mapc (lambda (op)
          (print op)
          (mapc (lambda (a)
                  (print (mapcar (lambda (b)
                                   (clear-all-flags)
                                   (let ((r (handler-case (funcall (eval op) a b)
                                              (t (c) (error-class c)))))
                                     (if (flag-set-p 'overflow) (list r) r)))
                                 ys)))
                xs))
        '(+ - * quotient remainder mod < > = logand logior logxor max min eq equalp)))
(mapc (lambda (row)
        (let* ((ty (car row)) (lo (cadr row)) (hi (caddr row))
               (in (remove-if (lambda (n) (or (< n lo) (> n hi)))
                              (list lo (+ lo 1) -1 0 1 2 (- hi 1) hi))))
          (table (mapcar (lambda (n) (sized ty n)) in)
                 (append (mapcar (lambda (n) (sized ty n)) in) (list (- lo 1) 3 (+ hi 1))))))
      types)
(table u64s (append u64s '(-1 3 9223372036854775807)))

;; Conversions.
(mapc (lambda (f)
        (print f)
        (print (mapcar (lambda (n)
                         (handler-case (funcall (eval f) n) (t (c) (error-message c))))
                       '(-9223372036854775808 -2147483649 -32769 -129 -128 -1 0 127 128 255 256
                         65536 4294967296 9223372036854775807 -5s8 200u8 -300s16
                         18446744073709551615u64))))
      '(to-s8 to-u8 to-s16 to-u16 to-s32 to-u32 to-s64 to-u64
        wrap-s8 wrap-u8 wrap-s16 wrap-u16 wrap-s32 wrap-u32 wrap-s64 wrap-u64
        saturate-s8 saturate-u8 saturate-s16 saturate-u16 saturate-s32 saturate-u32
        saturate-s64 saturate-u64))
(show (to-u8 1.0) (wrap-u8 "5") (saturate-u8 'a) (to-u8 nil)
      (to-u8) (to-u8 1 2) (wrap-s64) (integer-type 5u8) (integer-type 5) (integer-type 5.0)
      (integer-type 'a))

;; Literals.
(mapc (lambda (s)
        (print (list s (string->number s)
                     (handler-case (read-from-string s) (t (c) 'unreadable)))))
      '("5s32" "-3s8" "255u8" "256u8" "-1u8" "-129s8" "-128S8" "5U8" "5s64"
        "-9223372036854775808s64" "9223372036854775808s64" "18446744073709551615u64"
        "18446744073709551616u64" "99999999999999999999999999999999999999999999u64"
        "007u16" "-0u8" "5u7" "5u80" "5u8x" "1.5u8" "u8" "x5u8" "s8" "5s" "+5u8" "-u8"))
(show (list 1u8 -2s16 '(3u32 . 4u64)) '(5s64 5u8) (number->string 5u8) (prin1-to-string -5s8))

;; One operand, several operands, other names.
(show (- 1u8) (- 0u8) (- -128s8) (abs -128s8) (abs -5s8) (1+ 255u8) (1- 0u8)
      (add1 18446744073709551615u64) (sub1 -32768s16) (/ 7u8 2) (signum -5s8) (signum 200u8)
      (+ 5u8) (* 5u8) (+ 200u8 100 1) (+ 100s8 100s8 -100) (- 200u8 201 1) (* 16u8 16 3)
      (* 18446744073709551615u64 18446744073709551615u64 3) (+ 200 100 1u8) (+ 200 300 1u8)
      (max 1u8 200 3) (max 1u8 300) (min 300 200u16 5) (let ((x 255u8)) (incf x) x)
      (apply (function +) (list 1u8 2)) (reduce (function +) (list 1u8 2u8 254u8))
      (float 18446744073709551615u64) (float32 5u8) (/ 1u8) (/ 1u8 2 3) (mod 1u8) (float) (float 1 2))

;; Types do not mix, and an index or a count is a plain integer.
(show (+ 1u8 2u16) (+ 1u8 2.0) (+ 2.0f0 1u8) (- 1u8 'b') (* 1u8 "2") (quotient 1u8 2s8)
      (mod 2.0 1u8) (< 1u8 2u16) (= 1u8 1.0) (> "a" 1u8) (< 1u8 300) (= 44u8 300)
      (< 1u8 2u8 3u8) (< 1u8 3u8 2u8) (>= 1u8 2) (/= 1u8 1) (logand 1u8 256) (logior 1u8 2u16)
      (nth 1u8 '(a b)) (nthcdr 1u8 '(a b)) (aref (make-array 3) 1u8) (make-array 3u8)
      (substring "abc" 1u8 2) (code-char 97u8) (sqrt 4u8) (expt 2u8 3) (gcd 4u8 6) (floor 5u8)
      (float-equal 1u8 1.0) (random 5u8) (random-seed! 5u8) (index "abc" 1u8) (explode 5u8)
      (string-pad-left "abc" 5u8) (range 0u8 3) (subseq '(a b c) 1u8))

;; Bits.
(show (logand 255u8 15 3) (logxor -1s8 1) (lognot 0u8) (lognot 1s8) (lognot 0u64) (lognot 5)
      (lognot 1.0) (ash 1u8 7) (ash 1u8 8) (ash 200u8 1) (ash 1s8 7) (ash -1s8 7) (ash 0u8 1000)
      (ash 1u64 63) (ash 18446744073709551615u64 64) (ash 18446744073709551615u64 -63)
      (ash 18446744073709551615u64 -9223372036854775808) (ash -128s8 -100) (ash 1 1u8) (ash 1u8 1u8)
      (leftshift 1u8 9223372036854775807) (leftshift 1u8 1.0) (leftshift 0 64) (leftshift -1 -64)
      (leftshift 5 1) (rot 129u8 1) (rot 1u8 -1) (rot -128s8 1) (rot 9223372036854775809u64 1)
      (rot 1u8 1u8) (rot 5 -1) (rot 5 64) (rot 'a 1) (rot 1))

;; Kinds, equality and keys.
(show (list (numberp 5u8) (fixp 5u64) (floatp 5u8) (charp 5u8) (atom 5u8))
      (list (zerop 0u8) (zerop 1u64) (plusp 200u8) (plusp -1s8) (minusp 200u8) (minusp -1s8))
      (list (evenp 4u8) (oddp 4u8) (evenp -3s8) (oddp 18446744073709551615u64))
      (list (type-of 5u8) (type-of 5s32) (type-of 5u64) (type-of 5))
      (list (eq 1u8 1u8) (eq 1u8 1) (eql 1u64 1u64) (equal 1u8 1s8) (equal '(1u8 2) '(1u8 2)))
      (member 1u8 '(1 1s8 1u8)) (assoc 1u8 '((1 . a) (1u8 . b))) (case 1u8 (1 'plain) (1u8 'sized))
      (let ((h (make-hash-table)))
        (sethash h 1u8 'a) (sethash h 1 'b) (sethash h 1u64 'c)
        (list (gethash h 1u8) (gethash h 1) (gethash h 1u64) (gethash h 1s8)))
      (list (equalp 1u8 1) (equalp 1u8 1.0) (equalp 255u8 -1s8)
            (equalp 9223372036854775808u64 9223372036854775808.0))
      (sort (list 3u8 1u8 2u8) (function <)) (describe 5u8))

;; Functions, protocols, stores and libraries.
(defun add-one (x) (+ x 1))
(defun sum-to (n acc) (if (zerop n) acc (sum-to (- n 1) (+ acc n))))
(defprotocol width)
(definstance width ((n u8)) any (list 'u8 n))
(definstance width ((n int64)) any (list 'int64 n))
(show (add-one 255u8) (sum-to 100u8 0u8)
      (width 5u8) (width 5) (width 5u32)
      (let ((a (typed-array 2 'int64))) (store a 0 1u8))
      (let ((a (typed-array 2 'float64))) (store a 0 1u8))
      (parse-integer "5u8") (format nil "~a ~x ~b" 5u8 255u8 -128s8)
      (format nil "~d ~,2f ~f" 5u8 -5s16 18446744073709551615u64)
      (optimize '(+ 1u8 300)) (optimize '(if 0u8 1 2)) (optimize '(progn 5u8 (f))))

;; Records with fields of these types.
(require 'condensation)
(defrecord pixel (red u8) (level s16) (id s64))
(defrecord wide (n u64) (name string))
(def p (make-pixel 200u8 -3s16 7))
(show p (pixel-red p) (+ (pixel-red p) 100) (record-with p 'red 5u8) (pixel-p p)
      (make-pixel 200 -3s16 7) (make-pixel 200u8 -3s8 7) (make-pixel 1u8 2s16 7u8) (make-pixel 1u8)
      (make-wide 5u64 "a") (make-wide 5 "a") (wide-n (make-wide 5u64 "a")))

;; What the checker in the library says.
(defun mixed (x) (+ 1u8 2s8))
(show (hm-see-type 'mixed) (hm-check-expr '(+ 1u8 2u8)) (hm-check-expr '(to-u8 5)) (hm-check-expr '(+ 1u8 2.0)))

;; Loops and character classes take plain integers.
(defun bounds (a b c)
  (let ((n 0)) (for (i a b c) (if (> n 5) (return-early) (setq n (+ n 1)))) n))
(show (for (i 0u8 3) i) (for (i 0 3u8) i) (for (i 0 3 1u8) i) (for (i 0 3 0) i)
      (for (i 0.0 3) i) (for (i 0 'a) i) (for (i "x" (car 5)) i)
      (dotimes (i 3u8) i) (dotimes (i 3) i))
(clear-all-flags)
(show (bounds 1 3 1) (bounds 3 1 -1) (bounds 3 1 1)
      (bounds 9223372036854775806 9223372036854775807 1)
      (bounds 9223372036854775800 9223372036854775807 5)
      (bounds -9223372036854775807 -9223372036854775808 -1)
      (bounds 0 -9223372036854775808 -9223372036854775808)
      (bounds 0 9223372036854775807 9223372036854775807)
      (flag-set-p 'overflow))
(show (char-numeric-p* 50) (char-numeric-p* 50u8) (char-uppercase-p* 65u8) (char-lowercase-p* 1.0)
      (char-alphabetic-p* 65) (char-alphabetic-p* 65u32) (char-alphabetic-p* 'a)
      (string-upcase "aB1") (string-downcase "aB1")
      (declare-protocol-dispatch! 'zz 0) (declare-protocol-dispatch! 'zz 0u8)
      (declare-protocol-dispatch! 'zz -1) (declare-protocol-dispatch! "zz" 0))

;; The list that FOR takes.
(show (for) (for 5) (for (i)) (for (5 1 2)) (for (t 1 2) 1) (for (() 1 2) 1) (for (:k 1 2) 1)
      (for (i 1 2 3 4)) (for (i 1 . 2)) (for (i 1 2)))
