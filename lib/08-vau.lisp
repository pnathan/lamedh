;;; Kernel-style vau operative combinators.
;;; These demonstrate derived forms built on (defvau name (operands-param env-param) body...).

(defvau $if (x e)
  "Kernel-style conditional operative. Evaluates the test in the caller's
environment; evaluates exactly one of the two branches."
  (if (eval (car x) e)
      (eval (cadr x) e)
      (eval (caddr x) e)))

;; These iterate in their own body and evaluate only the operands in E. Building
;; `($AND ...)` and evaluating it in E would look the name up in the caller's
;; scope, and would cost an eval frame per operand (#774).
(defvau $and (x e)
  "Short-circuit AND operative. Evaluates operands left-to-right in the
caller's environment; stops at the first false value and returns NIL.
Returns T if all operands are true, or T for an empty operand list; a single
operand's own value is returned."
  (cond ((null x) t)
        (t (let ((xs x) (ok t))
             (while (and ok (cdr xs))
               (if (eval (car xs) e)
                   (setq xs (cdr xs))
                   (setq ok nil)))
             (if ok (eval (car xs) e) nil)))))

(defvau $or (x e)
  "Short-circuit OR operative. Evaluates operands left-to-right in the
caller's environment; returns T at the first true value without evaluating
the rest. Returns NIL for an empty operand list."
  (let ((xs x) (found nil))
    (while (and xs (not found))
      (if (eval (car xs) e) (setq found t) nil)
      (setq xs (cdr xs)))
    found))

(defvau $sequence (x e)
  "Sequences evaluation of operands in the caller's environment, returning
the value of the last form. Analogous to PROGN but as an operative."
  (cond ((null x) nil)
        (t (let ((xs x))
             (while (cdr xs)
               (eval (car xs) e)
               (setq xs (cdr xs)))
             (eval (car xs) e)))))

(defvau without-variable-lock (forms e)
  "Evaluate FORMS in order with *VARIABLE-LOCK* off, so that they may redefine
Core functions: (without-variable-lock (defun filter ...)). Library code that
calls a redefined function gets the new one. A LET of *VARIABLE-LOCK* around a
DEFUN is not enough: definitions inside a LET are local to it."
  (let ((*variable-lock* nil))
    (eval (cons 'progn forms) e)))
