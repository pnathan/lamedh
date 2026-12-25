;;; 49-host.lisp -- choosing code by host (#1049).
;;;
;;; An OPT-IN library (`(require 'host)`, `--library host`), for the optional
;;; library and for programs.  The Skin, the Prelude and the standard library
;;; depend on Core alone (KERNEL.md, "Language layers") and do not use it.
;;;
;;; A feature expression is the one the Rust reader's `#+` takes: a name, or
;;; (and E...), (or E...), (not E).  A leading `:' on a name is ignored.

(defun $host-feature-name (x)
  "The print name of the feature symbol X, without a leading colon."
  (let ((s (princ-to-string x)))
    (if (starts-with-p s ":") (substring s 1 (string-length s)) s)))

(defun $host-operands (exprs)
  "EXPRS, the operands of `and', `or' or `not', which must be a proper list."
  (if ($host-proper-p exprs)
      exprs
      (error "host-feature-p: the operands must be a proper list")))

(defun $host-proper-p (x)
  (or (null x) (and (consp x) ($host-proper-p (cdr x)))))

(defun $host-all (exprs)
  (or (null exprs)
      (and (host-feature-p (car exprs)) ($host-all (cdr exprs)))))

(defun $host-any (exprs)
  (and exprs
       (or (host-feature-p (car exprs)) ($host-any (cdr exprs)))))

(defun host-feature-p (expr)
  "True iff the feature expression EXPR holds on this host."
  (cond ((and expr (symbolp expr))
         (let ((name ($host-feature-name expr)))
           ($host-any-name name (host-features))))
        ((not (consp expr))
         (error "host-feature-p: a feature expression is a name, (and ...), (or ...) or (not e)"))
        ((eq (car expr) 'and) ($host-all ($host-operands (cdr expr))))
        ((eq (car expr) 'or) ($host-any ($host-operands (cdr expr))))
        ((eq (car expr) 'not)
         (if (and (consp (cdr expr)) (null (cddr expr)))
             (not (host-feature-p (cadr expr)))
             (error "host-feature-p: not takes exactly one feature expression")))
        (t (error (string-concat "host-feature-p: unknown feature operator "
                                 (princ-to-string (car expr)))))))

(defun $host-any-name (name features)
  (and features
       (or (equal name (princ-to-string (car features)))
           ($host-any-name name (cdr features)))))

(defun $host-else-p (x)
  "True iff X is `else' or `:else'."
  (and x (symbolp x) (equal ($host-feature-name x) "ELSE")))

(defun $host-select (clauses)
  "The body of the first of CLAUSES whose feature expression holds."
  (cond ((null clauses) nil)
        ((not (consp (car clauses)))
         (error "host-case: each clause is (feature-expression body...)"))
        ((or ($host-else-p (car (car clauses)))
             (eq (car (car clauses)) t)
             (host-feature-p (car (car clauses))))
         (cdr (car clauses)))
        (t ($host-select (cdr clauses)))))

(defmacro host-case (&rest clauses)
  "(host-case (FEATURES BODY...)... (else BODY...)): the body of the first
clause whose feature expression holds, as a PROGN; NIL when none does.  The
other bodies are dropped at expansion, so names they use may be unbound.  They
must still read on every host."
  (cons 'progn ($host-select clauses)))

(provide 'host)
