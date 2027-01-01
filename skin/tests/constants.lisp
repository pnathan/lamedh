;;; `t` and keywords are constants: no form binds or sets them.
;;; run-skin.py runs this file on both implementations: they must print the same.
(setq *variable-lock* ()) ; this file redefines Core functions
(defmacro show forms
  `(mapc (lambda (form)
           (let ((r (handler-case (eval form)
                      (t (c) (list 'error (error-class c) (error-message c))))))
             (princ (prin1-to-string form)) (princ " => ") (princ (prin1-to-string r)) (terpri)))
         ',forms))
(defun mapc (f xs) (while xs (f (car xs)) (setq xs (cdr xs))))
(show (let ((t 1)) 1) (let ((:k 1)) 1) (let* ((t 1)) 1) (let* ((:k 1)) 1) (let ((a (car 5)) (t 1)) 1) (let ((t (car 5))) 1) (let* ((a 1) (t (car 5))) 1)
  (lambda (t) 1) ((lambda (:k) 1) 2) (lambda (a &rest t) 1) (setq t 1) (setq :k 1) (def t 1) (def :k 1) (defdynamic t 1) (label t (lambda (x) x)) (label :k (lambda (x) x))
 (prog (t) (return 1)) (prog (:k) (return 1)) (progn (defun t (x) x) 1) (progn (defun :k (x) x) 1) (defmacro t (x) x) (letrec ((t 1)) 1) (dolist (t '(1)) t) (dotimes (t 2) t)
 (vau (t e) 1) (vau (a t) 1) (vau (a :k) 1) (fexpr (t) 1) (macro (t) 1) (flet ((t (x) x)) 1) (labels ((t (x) x)) 1) (handler-case (car 5) (error (t) 1)) (named-let t ((a 1)) a) (define ((t 1))) (defun h (t) 1)
 (let ((a 1) (a 2)) a) (progn (defdynamic *d* 1) (let ((*d* 2) (t 1)) 1)) (progn (defdynamic *d* 1) (let ((*d* 2)) *d*))
 (setq t (car 5)) (setq a 1 t (car 5)) (setq a 1 t 2) (lambda (t t) 1) (lambda (a a t) 1) (fexpr (a :k) 1) (macro (a t) 1) (macro (a . t) 1) (lambda (a . t) 1) (lambda t 1) (lambda :k 1) (let () t) (defdynamic :k (car 5)) (defdynamic t (car 5)) (defvar t 1) (list t :k) (prog (a t) (print 1)) (defmacro :k (x) x) (defmacro t (t) x) (define ((:k 1))) (define ((t (car 5)))) (label t (car 5)) (for (:k 1 2) 1))
(show (set 't 2) (set ':k 2) (cset t 1) (csetq t 1) (csetq :k 1) (set 'a 3) a (list t :k)
      (defdynamic ":x" 1) (defdynamic 5 1) (label ":x" 1) (label 5 1) (defun* t () 1) (defun* t (x) x)
      (defun* :k ((x int64)) x))
