;;; EQUALP (#816): EQUAL, with numbers by value across types, letters without
;;; ASCII case, and arrays, tables, records and conditions by content.
;;; run-skin.py runs this file on both implementations: they must print the same.
(require 'condensation)
(defmacro show (form)
  `(progn (princ (prin1-to-string ',form)) (princ " => ")
          (print (handler-case ,form (error (c) (list 'error (error-message c)))))))
(defrecord pt (x any) (tag any))
(defrecord qt (x any) (tag any))
(def table (lambda (&rest kvs)
  (let ((h (make-hash-table)))
    (while kvs (sethash h (car kvs) (cadr kvs)) (setq kvs (cddr kvs)))
    h)))
(def arr (lambda (&rest xs) (list->array xs)))
(def nan (/ 0.0 0.0))

;; Numbers
(show (list (equalp 1 1) (equalp 1 1.0) (equalp 1.0 (float32 1.0)) (equalp 1 2) (equalp 0.0 -0.0)))
(show (list (equalp nan nan) (equalp nan 1.0) (equalp nan (float32 nan))))
(show (list (equalp 9007199254740993 9007199254740992.0) (equalp 97 'a') (equalp 'a' 97)))

;; Characters and strings
(show (list (equalp 'a' 'A') (equalp 'a' 'b') (equalp '[' '{') (equalp '@' '`')))
(show (list (equalp "AbC" "aBc") (equalp "abc" "abcd") (equalp "" "") (equalp "é" "É") (equalp "éA" "éa")))
(show (list (equalp "a" 'a') (equalp "a" 'a) (equalp "a" (arr 'a')) (equalp 'x 'X)))

;; Lists
(show (list (equalp '(1 "A" (b . 2)) '(1.0 "a" (b . 2.0))) (equalp '(1 2) '(1 2 3)) (equalp '(1 . 2) '(1 2))))
(show (list (equalp () ()) (equalp () '(1)) (equalp '(1) ()) (equalp '(1) 1) (equalp 1 '(1))))

;; Arrays
(show (list (equalp (arr 1 "A") (arr 1.0 "a")) (equalp (arr 1) (arr 1 2)) (equalp (arr) (arr))
            (equalp (arr 1 2) '(1 2)) (equalp (arr (arr 1)) (arr (arr 1.0)))))
(show (let ((a (typed-array 2 'float64)) (b (typed-array 2 'int64)))
  (progn (store a 0 1.0) (store a 1 2.0) (store b 0 1) (store b 1 2)
         (list (equalp a b) (equalp a (arr 1 2)) (equalp a (arr 1 3))))))

;; Hash tables: keys as the table finds them, values by EQUALP
(show (list (equalp (table 'a 1 "k" "V") (table "k" "v" 'a 1.0)) (equalp (table 'a 1) (table 'a 2))
            (equalp (table "k" 1) (table "K" 1)) (equalp (table) (table)) (equalp (table 'a 1) (table))))
(show (list (equalp (table 'a ()) (table 'a ())) (equalp (table 'a ()) (table 'b ()))
            (equalp (table 'a () 'b 1) (table 'a () 'b 1)) (equalp (table 'a 1) (table 'a ()))))

;; Records and conditions
(show (list (equalp (make-pt 1 "A") (make-pt 1.0 "a")) (equalp (make-pt 1 "A") (make-qt 1 "A"))
            (equalp (make-pt 1 "A") (make-pt 2 "A")) (equalp (make-pt 1 2) '(1 2))))
(show (list (equalp (make-error "m" '(1)) (make-error "m" '(1.0))) (equalp (make-error "m") (make-error "M"))
            (equalp (make-error "m" 1) (make-error "m" 2)) (equalp (make-error "m") "m")))

;; Functions, environments, and shared objects
(show (list (equalp car car) (equalp car cdr) (equalp (lambda (x) x) (lambda (x) x))
            (equalp (lambda (x) x) (lambda (x) 1)) (equalp (make-environment) (make-environment))))
(show (let ((h (table 'a 1))) (list (equalp h h) (equalp (list h) (list h)))))

;; Long lists and arrays take no stack.
(def upto (lambda (n) (let ((r ())) (while (< 0 n) (setq r (cons n r)) (setq n (- n 1))) r)))
(show (equalp (upto 3000) (upto 3000)))
(show (equalp (list->array (upto 1000)) (list->array (upto 1000))))

;; Fuel
(defmacro cost (form)
  `(with-fuel 100000 (let ((n (kernel-fuel-remaining))) ,form (- n (kernel-fuel-remaining)))))
(show (list (cost (equalp 1 1)) (cost (equalp 1 1.0)) (cost (equalp "abc" "ABC")) (cost (equalp '(1 2) '(1 2)))
            (cost (equalp (make-error "m") (make-error "m")))))
