;;; 48-elaborate.lisp -- the elaborator to Lamedh Core (#889, task E0 = #893).
;;;
;;; An OPT-IN library (`--library elaborate`, `(require 'elaborate)`): it never
;;; autoloads (D12).  It is the scaffold of the elaborator that will rewrite
;;; surface Lamedh into the Core term language of #811, settled by D1 and D4
;;; of the #889 decision table:
;;;
;;;   term    ::= (lex Nat Nat) | (global SYM) | (dyn SYM)
;;;             | (quote datum)
;;;             | (lambda params body) | (vau (SYM SYM) body)
;;;             | (app term term*) | (opapp term datum*) | (dispatch term datum*)
;;;             | (if term term term)
;;;             | (let binds body) | (letrec binds body)
;;;             | (set! var term) | (seq term term*)
;;;             | (dynbind varbinds body)
;;;             | (catch term term) | (throw term term)
;;;             | (unwind-protect term term)
;;;             | (handle term clauses)
;;;             | (fence (SYM*) body)
;;;             | (prim SYM term*)
;;;   params    ::= (SYM* [. SYM]) | SYM   (a bare SYM is the rest-only list)
;;;   binds     ::= ((SYM term)*)
;;;   varbinds  ::= (((dyn SYM) term)*)
;;;   var       ::= (lex Nat Nat) | (global SYM) | (dyn SYM)   (set! targets)
;;;   clauses   ::= ((SYM SYM term)*)
;;;   datum     ::= integer | SYM | string | NIL | (datum . datum)
;;;
;;; The Lean side reads the same text with `Term.ofDatum`
;;; (lean/Lamedh/Term.lean); CORE-TERM-P accepts exactly what it accepts, so
;;; a bare atom is NOT a term (`1` is `(quote 1)`), `vau` takes exactly two
;;; distinct symbols (operands, environment; KERNEL.md Part VI), `dynbind`
;;; binders are `(dyn SYM)` only, `seq` needs at least one term, every list position is a proper list, and the operands of `opapp`
;;; and `dispatch` and the body of `quote` are plain datums (unchecked beyond
;;; being data).  `fence` carries capabilities only; fuel is out of scope
;;; (D11).
;;;
;;; ELABORATE itself is a stub until E1..E13 land: it signals for every form.

;; Length of a proper list, or -1 when X is not one.
(defun $elab-proper-length (x)
  (let ((n 0))
    (while (consp x)
      (setq n (+ n 1))
      (setq x (cdr x)))
    (if (null x) n -1)))

(defun $elab-sym-p (x)
  "A Core symbol: a non-NIL symbol."
  (and x (symbolp x)))

(defun $elab-nat-p (x)
  (and (numberp x) (not (floatp x)) (>= x 0)))

;; The datum type of D4: integers, symbols, strings, NIL and conses of datums.
(defun core-datum-p (x)
  "True iff X is a Core datum: an integer, symbol, string, NIL, or a cons of datums."
  (cond ((consp x) (and (core-datum-p (car x)) (core-datum-p (cdr x))))
        ((null x) t)
        ((symbolp x) t)
        ((stringp x) t)
        ((numberp x) (not (floatp x)))
        (t nil)))

;; All of LIST are Core datums; LIST is a proper list.
(defun $elab-datums-p (list)
  (and (>= ($elab-proper-length list) 0)
       (let ((ok t))
         (while (and ok (consp list))
           (setq ok (core-datum-p (car list)))
           (setq list (cdr list)))
         ok)))

;; All of LIST satisfy PRED; LIST is a proper list.
(defun $elab-all-p (pred list)
  (and (>= ($elab-proper-length list) 0)
       (let ((ok t))
         (while (and ok (consp list))
           (setq ok (funcall pred (car list)))
           (setq list (cdr list)))
         ok)))

(defun $elab-var-p (x)
  "A resolved variable: (lex Nat Nat), (global SYM) or (dyn SYM)."
  (and (consp x)
       (let ((n ($elab-proper-length x)))
         (cond ((eq (car x) 'lex)
                (and (= n 3) ($elab-nat-p (cadr x)) ($elab-nat-p (car (cddr x)))))
               ((or (eq (car x) 'global) (eq (car x) 'dyn))
                (and (= n 2) ($elab-sym-p (cadr x))))
               (t nil)))))

;; (SYM* [. SYM]) or a bare non-NIL SYM (rest-only); NIL is the empty list.
(defun $elab-params-p (x)
  (if (consp x)
      (progn
        (while (consp x)
          (if ($elab-sym-p (car x))
              (setq x (cdr x))
              (setq x 0)))
        (or (null x) ($elab-sym-p x)))
      (or (null x) ($elab-sym-p x))))

(defun $elab-term-list-p (list)
  (and (>= ($elab-proper-length list) 0)
       ($elab-all-p #'core-term-p list)))

;; ((SYM term)*)
(defun $elab-binding-p (b)
  (and (= ($elab-proper-length b) 2)
       ($elab-sym-p (car b))
       (core-term-p (cadr b))))

;; (((dyn SYM) term)*)
(defun $elab-dynbinding-p (b)
  (and (= ($elab-proper-length b) 2)
       (= ($elab-proper-length (car b)) 2)
       (eq (car (car b)) 'dyn)
       ($elab-sym-p (cadr (car b)))
       (core-term-p (cadr b))))

;; ((SYM SYM term)*)
(defun $elab-clause-p (c)
  (and (= ($elab-proper-length c) 3)
       ($elab-sym-p (car c))
       ($elab-sym-p (cadr c))
       (core-term-p (car (cddr c)))))

(defun core-term-p (x)
  "True iff X is a well-formed Lamedh Core term in the D4 concrete syntax.
Accepts exactly what lean/Lamedh/Term.lean `Term.ofDatum` accepts."
  (and (consp x)
       (symbolp (car x))
       (car x)
       (let ((h (car x)) (n ($elab-proper-length x)))
         (cond ((or (eq h 'lex) (eq h 'global) (eq h 'dyn)) ($elab-var-p x))
               ((eq h 'quote) (and (= n 2) (core-datum-p (cadr x))))
               ((eq h 'lambda)
                (and (= n 3) ($elab-params-p (cadr x)) (core-term-p (car (cddr x)))))
               ((eq h 'vau)
                (and (= n 3)
                     (let ((pe (cadr x)))
                       (and (= ($elab-proper-length pe) 2)
                            ($elab-sym-p (car pe))
                            ($elab-sym-p (cadr pe))
                            (not (eq (car pe) (cadr pe)))))
                     (core-term-p (car (cddr x)))))
               ((eq h 'app)
                (and (>= n 2) (core-term-p (cadr x)) ($elab-term-list-p (cddr x))))
               ((or (eq h 'opapp) (eq h 'dispatch))
                (and (>= n 2) (core-term-p (cadr x)) ($elab-datums-p (cddr x))))
               ((eq h 'if)
                (and (= n 4) (core-term-p (cadr x)) (core-term-p (car (cddr x)))
                     (core-term-p (cadr (cddr x)))))
               ((or (eq h 'let) (eq h 'letrec))
                (and (= n 3) ($elab-all-p #'$elab-binding-p (cadr x))
                     (core-term-p (car (cddr x)))))
               ((eq h 'set!)
                (and (= n 3) ($elab-var-p (cadr x)) (core-term-p (car (cddr x)))))
               ((eq h 'seq) (and (>= n 2) ($elab-term-list-p (cdr x))))
               ((eq h 'dynbind)
                (and (= n 3) ($elab-all-p #'$elab-dynbinding-p (cadr x))
                     (core-term-p (car (cddr x)))))
               ((or (eq h 'catch) (eq h 'throw) (eq h 'unwind-protect))
                (and (= n 3) (core-term-p (cadr x)) (core-term-p (car (cddr x)))))
               ((eq h 'handle)
                (and (= n 3) (core-term-p (cadr x))
                     ($elab-all-p #'$elab-clause-p (car (cddr x)))))
               ((eq h 'fence)
                (and (= n 3) ($elab-all-p #'$elab-sym-p (cadr x))
                     (core-term-p (car (cddr x)))))
               ((eq h 'prim)
                (and (>= n 2) ($elab-sym-p (cadr x)) ($elab-term-list-p (cddr x))))
               (t nil)))))

(defun elaborate (form)
  "Elaborate surface FORM to Core.  Scaffold: signals for every form until E1+ land."
  (error "elaborate: unsupported form"))

(provide 'elaborate)
