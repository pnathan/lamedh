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
;;; ELABORATE (E1, #894) handles atoms, QUOTE, IF, PROGN and SETQ; every other
;;; form signals `elaborate: unsupported form` until E2..E13 land.  Decisions:
;;;
;;;   * Self-evaluating atoms (KERNEL.md Part VI): an integer, a string, NIL,
;;;     T and a keyword each elaborate to `(quote ATOM)`.  T is a constant
;;;     (`(setq t 1)` is an error), so it is never a variable.  Floats, chars
;;;     and every opaque value are self-evaluating in the reference but are
;;;     not Core datums (D4), so they signal.
;;;   * A bare symbol elaborates to `(global SYM)`: E1 has no scope
;;;     information, so every free symbol is global.  E5 (#898) replaces this
;;;     one clause (and the SETQ target) with lex/global/dyn resolution; no
;;;     other clause depends on it.  Special-form names are not reserved as
;;;     variables (`(let ((if 3)) if)` is 3), so a bare `IF` is `(global IF)`.
;;;   * `(quote d)` is kept as `(quote d)`; d must be a Core datum.
;;;   * `(if a b c)` needs exactly three operands in every position.
;;;   * `(progn)` is `(quote nil)`, `(progn e)` is E (a one-term SEQ is E),
;;;     `(progn e1 e2 ...)` is `(seq E1 E2 ...)`.
;;;   * `(setq)` is `(quote nil)`; `(setq v e ...)` is `(set! V E)` per pair,
;;;     joined by SEQ when there are several (value: the last assignment's).
;;;     The target is `(global V)` until E5.  The reference creates a binding
;;;     when none exists (KERNEL.md Part VI); that run-time rule is E5/E6's.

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

(defun $elab-keyword-p (x)
  (and (symbolp x) x (equal (char-at (princ-to-string x) 0) ":")))

(defun $elab-quoted (x) (list 'quote x))

;; Elaborate each form of the proper list FORMS.
(defun $elab-each (forms)
  (let ((out nil))
    (while (consp forms)
      (setq out (cons (elaborate (car forms)) out))
      (setq forms (cdr forms)))
    (reverse out)))

(defun $elab-setq-target (v)
  (if (and v (symbolp v) (not ($elab-keyword-p v)) (not (eq v t)))
      (list 'global v)
      (error "elaborate: setq variable must be a non-keyword symbol other than T")))

(defun $elab-setq (pairs)
  (let ((out nil))
    (while (consp pairs)
      (if (consp (cdr pairs))
          (setq out (cons (list 'set! ($elab-setq-target (car pairs))
                                (elaborate (cadr pairs)))
                          out))
          (error "elaborate: setq requires an even number of operands"))
      (setq pairs (cddr pairs)))
    (cond ((null out) (list 'quote nil))
          ((null (cdr out)) (car out))
          (t (cons 'seq (reverse out))))))

(defun elaborate (form)
  "Elaborate surface FORM to Core (E1: atoms, quote, if, progn, setq)."
  (cond ((null form) (list 'quote nil))
        ((eq form t) (list 'quote t))
        ((symbolp form) (if ($elab-keyword-p form)
                            ($elab-quoted form)
                            (list 'global form)))
        ((stringp form) ($elab-quoted form))
        ((numberp form)
         (if (floatp form)
             (error "elaborate: float is not a Core datum")
             ($elab-quoted form)))
        ((not (consp form)) (error "elaborate: atom is not a Core datum"))
        (t
         (let ((h (car form)) (n ($elab-proper-length form)))
           (cond ((eq h 'quote)
                  (if (and (= n 2) (core-datum-p (cadr form)))
                      ($elab-quoted (cadr form))
                      (error "elaborate: quote takes exactly one datum operand")))
                 ((eq h 'if)
                  (if (= n 4)
                      (list 'if (elaborate (cadr form))
                            (elaborate (car (cddr form)))
                            (elaborate (cadr (cddr form))))
                      (error "elaborate: if takes exactly three operands")))
                 ((eq h 'progn)
                  (cond ((< n 0) (error "elaborate: progn operands must be a proper list"))
                        ((= n 1) (list 'quote nil))
                        ((= n 2) (elaborate (cadr form)))
                        (t (cons 'seq ($elab-each (cdr form))))))
                 ((eq h 'setq)
                  (if (>= n 0)
                      ($elab-setq (cdr form))
                      (error "elaborate: setq operands must be a proper list")))
                 (t (error "elaborate: unsupported form")))))))

(provide 'elaborate)
