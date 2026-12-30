;;; `gensym` makes an uninterned symbol (KERNEL.md): `eq` to nothing else, also not
;;; to the symbol that prints alike. run-skin.py runs this file on both
;;; implementations: they must print the same.
(defmacro show (form)
  `(progn (princ (prin1-to-string ',form)) (princ " => ")
          (print (handler-case ,form (t (c) (list 'error (error-message c)))))))
(def g (gensym))
(def twin (intern (princ-to-string g)))

(show (list (symbolp g) (atom g) (eq g g) (eq g twin) (equal g twin) (equalp g twin) (eq g (gensym))))
(show (eq (intern g) g))
(show (equal (princ-to-string g) (princ-to-string twin)))
(show (equal (prin1-to-string (list g)) (prin1-to-string (list twin))))
(show (eq (intern g) twin))
(show (eq (read-string (princ-to-string g)) g))
(show (eq (implode (explode g)) g))
(show (list (length (explode g)) (length (explode twin))))
(show (equal (explode g) (explode twin)))

;; Bindings
(show ((eval (list 'lambda (list g twin) g)) 1 2))
(show ((eval (list 'lambda (list g twin) twin)) 1 2))
(show ((eval (list 'lambda (list g g) g)) 1 2))
(show (eval (list 'let (list (list g 1) (list twin 2)) (list 'list g twin))))
(show (eval (list 'let (list (list twin 1)) g)))
(show (progn (set g 5) (list (eval g) (boundp twin))))
(show (eval twin))
(show (eval (list 'quote g)))
(show (eval (list g 1)))
(show (funcall twin))
(show ((eval (list 'vau (list g twin) (list 'car g))) 42))
(show (catch g (throw g 1)))
(show (catch twin (catch g (throw twin 1)) 2))
(show (eval (list 'let (list (list g 1)) (list 'setq g 2) (list 'list g))))

;; Where a name goes into a message, or names a flag
(def op (vau ((a b) e) a))
(show (eval (list 'let (list (list g 'op)) (list g 1))))
(show (typed-array 1 g))
(show (progn (set-flag g) (flag-set-p twin)))

;; Tables and properties
(show (let ((h (make-hash-table))) (sethash h g 1) (sethash h twin 2) (list (gethash h g) (gethash h twin))))
(show (progn (putp g "k" 1) (list (getp g "k") (getp twin "k"))))
(show (assoc g (list (cons twin 1) (cons g 2))))

;; Text
(show (string-length (princ-to-string g)))
(show (concat "a" (princ-to-string g)))
(show (car g))
(show (+ g 1))
(show (error g))
(defmacro cost (form)
  `(with-fuel 100000 (let ((n (kernel-fuel-remaining))) ,form (- n (kernel-fuel-remaining)))))
(show (list (cost (princ-to-string g)) (cost (princ-to-string twin)) (cost (eval (list 'quote g))) (cost (list g))))

;; A macro that needs a temporary: no program text can name it.
(defmacro my-or (a b) (let ((tmp (gensym))) `(let ((,tmp ,a)) (if ,tmp ,tmp ,b))))
(show (let ((g0000 1) (g0001 2)) (my-or () (list g0000 g0001))))
