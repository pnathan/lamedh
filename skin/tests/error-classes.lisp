;;; Error classes (#815, KERNEL.md Part VIII): what ERROR-CLASS gives, and clauses
;;; that name a class. run-skin.py runs this file on both implementations: they
;;; must print the same.
(setq *variable-lock* ()) ; this file redefines Core functions
(defmacro show (form)
  `(progn (princ (prin1-to-string ',form)) (princ " => ")
          (print (handler-case ,form (t (c) (list 'error (error-class c) (error-message c)))))))
;; The class of the error of each form, without its text.
(defmacro classes forms
  `(mapc (lambda (form)
           (prin1 form) (princ " => ")
           (print (handler-case (progn (eval form) 'no-error) (t (c) (error-class c)))))
         ',forms))
(defun mapc (f xs) (while xs (f (car xs)) (setq xs (cdr xs))))
(defun two (a b) a)
(defun more (a &rest b) a)
(defmacro mac (a b) a)
(def fx (fexpr (a b) a))
(def tree (vau ((a (b c)) e) a))

(classes
  ;; Types
  (car 5) (cdr "a") (+ 1 'a) (+ 1.5 "a") (< 1 'a) (= 1 "a") (mod 'a 1) (logand 1 2.5) (floor "a") (sqrt "a")
  (expt 'a 2) (float 'a) (5 1) ("a") (funcall 5) (apply 5 '(1)) (apply car 5) (mapcar 5 '(1)) (mapcar car 5)
  (length 5) (length '(1 . 2)) (append 5 '(1)) (nth 'a '(1)) (concat "a" 5) (substring 5 0) (substring "abc" 'a)
  (string-length* 5) (char-code 5) (code-char 'a) (number->string "a") (string->number 5) (read-string 5)
  (gethash 1 2) (sethash 1 2 3) (keys 5) (fetch 5 0) (fetch (array 2) 'a) (store (typed-array 2 'int64) 0 "a")
  (array 'a) (array-length* 5) (error-message 5) (error-data 5) (error-class 5) (error-class) (intern 5) (set 5 1)
  (putp 5 "a" 1) (eval 1 2) (tree 1 2) (cond 5) (def 5 1) (regex-find* 5 "a") (record-fields 5) (wrap 5) (unwrap 5)
  (with-capabilities 5 1) (with-fuel 'a 1) (float32 'a) (isqrt 'a) (random 'a) (make-char 'a)
  ;; Numbers of arguments
  (car) (cons 1) (eq 1) (two 1) (two 1 2 3) (more) (mac 1) (fx 1) (tree 1) (tree 1 (2)) ((lambda (x) x)) (gethash 1)
  (sort '(1 2)) (mapcar car) (apply car) (funcall) (quote) (quote 1 2) (if 1) (let) (vau) (setq x) (eval) (eval 1 2 3)
  (with-fuel) (make-error) (expt 2) (/ 1) (substring "a") (array) (unwind-protect) (def) (while) (macroexpand) (describe)
  ;; Names
  nosuch (nosuch 1) (funcall 'nosuch 1) (setq zz nosuch) (eval 'nosuch) (+ 1 nosuch)
  ;; Ranges
  (fetch (array 2) 5) (fetch (array 2) -1) (store (array 2) 9 1) (array -1) (typed-array -1 'int64) (substring "abc" -1)
  (substring "abc" 2 1) (code-char -3) (code-char 1114112) (code-char 55296) (isqrt -4) (random 0) (make-char 300)
  ;; Arithmetic
  (/ 1 0) (mod 1 0) (remainder 1 0) (expt 2 100) (expt 2 5000000000)
  ;; Capabilities and resources
  (with-capabilities () (read-file "/nonexistent")) (with-capabilities () (write-file "/nonexistent/x" "a"))
  (with-fuel 50 (while t 1))
  ;; A program's own
  (error "m") (error "m" 1) (error 'a) (error) (error (make-error "m"))
  ;; No class
  (read-string ")") (lambda (x x) x) (vau (a) 1) (wrap) (handler-case 1) (handler-case (car 5) (bad)) (define 5 6) (evcon '((1))))

;; Clauses that name a class
(show (handler-case (car 5) (range-error (e) 'range) (type-error (e) (error-class e))))
(show (handler-case (car 5) (error (e) 'error) (type-error (e) 'type)))
(show (handler-case (car 5) (range-error (e) 'range) (arity-error (e) 'arity)))
(show (handler-case (error "m") (type-error (e) 'type) (user-error (e) 'user)))
(show (handler-case (fetch (array 3) 9) (type-error (e) 'type) (range-error (e) (error-message e))))
(show (handler-case (with-fuel 50 (while t 1)) (resource-exhausted (e) (error-message e))))
(show (handler-case (with-fuel 50 (handler-case (while t 1) (resource-exhausted (e) 'inside))) (error (e) 'outside)))
(show (handler-case (handler-case (car 5) (range-error (e) 'inner)) (type-error (e) (error-message e))))
(show (handler-case (error (handler-case (car 5) (error (c) c))) (type-error (e) (error-class e))))
(show (handler-case (unwind-protect (car 5) (cons 1 2)) (type-error (e) 'type)))
(show (handler-case (restart-case (car 5) (again () 1)) (type-error (e) 'type)))
(show (let ((seen ()))
  (handler-case (handler-bind ((error (lambda (c) (setq seen (error-class c))))) (car 5)) (type-error (e) seen))))
(show (errorset '(car 5)))

;; The class is no part of the text, the data or equality
(def native ($make-native-error 'type-error "m"))
(show (list native (error-class native) (error-message native) (error-data native) (error-p native)))
(show (list (equal native (make-error "m")) (equalp native (make-error "m")) (eq native (make-error "m"))))
(show (list (error-class (make-error "m")) (error-class ($make-native-error () "m")) (error-class ($make-native-error 'other "m"))))
(show (handler-case (error native) (type-error (e) (eq e native))))
(show ($make-native-error 5 "m"))
(show ($make-native-error 'type-error 5))
(show ($make-native-error 'type-error))

;; Records and protocols
(require 'condensation)
(defprotocol problem "doc")
(definstance problem ((c type-error)) symbol 'type)
(show (handler-case (car 5) (problem (c) (problem c)) (error (c) 'other)))
(show (handler-case (car) (problem (c) (problem c)) (error (c) 'other)))
(definstance problem ((c error)) symbol 'error)
(show (handler-case (car) (problem (c) (problem c)) (error (c) 'other)))
(show (handler-case (car 5) (problem (c) (problem c))))
(defrecord type-error (message string))
(show (handler-case (error (make-type-error "r")) (type-error (c) (list (error-class c) (type-error-message c)))))
(show (handler-case (car 5) (type-error (c) (error-class c))))
(show (handler-case (error (make-type-error "r")) (range-error (c) 'range) (error (c) 'error)))

(defmacro cost (form)
  `(with-fuel 100000 (let ((n (kernel-fuel-remaining))) ,form (- n (kernel-fuel-remaining)))))
(show (list (cost (error-class native)) (cost (handler-case (car 5) (range-error (e) 1) (type-error (e) 1)))
            (cost (handler-case (car 5) (error (e) 1)))))

;; A program's own ERROR-CLASS does not decide which clause matches.
(define '((error-class (lambda (x) 'mine))))
(show (handler-case (car 5) (type-error (e) 'type) (error (e) 'error)))
(show (handler-case (car 5) (mine (e) 'mine) (error (e) 'error)))
