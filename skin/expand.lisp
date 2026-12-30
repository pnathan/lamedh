;;; Macro calls are expanded when the code around them is defined (#814).
;;;
;;; A top-level form, and the argument of EVAL, is expanded as a whole just
;;; before it runs, so a LAMBDA body is expanded when the LAMBDA is evaluated.
;;; $scan (lean/Lamedh/Expand.lean) finds the macro calls of a form and puts a
;;; site at each; this file runs the macros and fills the sites. A site is an
;;; array: the name, the macro that was expanded, the expansion, whether there
;;; is one, the call as written, the names bound around it, the runner.
;;;
;;; The files before this one contain no macro call.

(def $k-fetch fetch)
(def $k-store store)

;; What each operative that stands for a special form evaluates.
(def $k-shapes
  (list (cons while 'all) (cons return 'all) (cons errorset 'all)
        (cons block 'rest) (cons return-from 'rest) (cons $k-def 'def)
        (cons defdynamic 'rest) (cons label 'label) (cons define 'pairs)
        (cons prog 'prog) (cons for 'for) (cons quasiquote 'template)
        (cons macro 'lambda) (cons fexpr 'lambda)
        (cons defmacro 'defmacro) (cons defexpr 'defmacro)))


;; The limits of the reference (src/evaluator/expand.rs) for a macro whose
;; expansion contains calls of itself: how deep, and how many in one form. A
;; call past them is expanded when it runs.
(def $k-max-nesting 400)
(def $k-max-inside 4000)
(def $k-inside 0)

;; The error of a macro defined after the code that calls it.
(def $k-late (vau (name #ignore)
  (let ((s (prin1-to-string name)))
    ($k-fail () (concat s " is a macro defined after the code that calls it was read as a function call; define "
                   s " first, then define the caller again")))))

;; A call whose head is computed: the head decides whether the operands are the
;; written ones or those with sites.
(def $k-computed (vau (call e)
  (let ((f ($k-eval (car call) ($pay-as 'program e))))
    ($k-eval (cons (list 'quote f)
                   (car (if ($k-operative-p f) (cdr call) (cdr (cdr call)))))
             ($pay-as 'operands e)))))

;; Work that a program does not pay for (docs/fuel.md, F10) runs on a budget of
;; its own. A program must not reach what gives that budget, so the functions
;; here that use it hold it in their closures, and skin/library.lisp unbinds
;; the names at the end.

;; What skin/library.lisp fills in: the library's DEFUN; a function of an
;; environment, whether a DEFUN there still runs only the library's own code; and
;; whether the program has redefined no function of the library.
(def $k-library (array 3))
;; The value of (THUNK), not paid for. The budget it has is large; to use that up
;; is to exhaust the program's.
(def $k-aside ((lambda (enter leave)
  (lambda (thunk)
    (if (kernel-fuel-remaining)
        (let ((old (enter 1000000)))
          (let ((r (catch old (cons (unwind-protect (thunk) (leave old)) ()))))
            (if r (car r) ($charge 4611686018427387904))))
        (thunk))))
  $budget-enter $budget-leave))
;; The same for work of the library; a program that has redefined a function of
;; the library pays.
(def $k-library-aside ((lambda (aside library fetch)
  (lambda (thunk)
    (if (if (kernel-fuel-remaining) ((fetch library 2)) ()) (aside thunk) (thunk))))
  $k-aside $k-library fetch))
;; Is M, called in E, the library's DEFUN? A call of it costs 2 units, whatever
;; the library does, plus 1 for each 8 parameters (F8).
(def $k-library-defun-p ((lambda (library fetch)
  (lambda (m e)
    (if (eq m (fetch library 0))
        (if (kernel-fuel-remaining) ((fetch library 1) e) t)
        ())))
  $k-library fetch))
;; The expansion of FORM by M. It is new code, which costs T of its text (F9).
(def $k-paid-expansion ((lambda (aside library-defun-p)
  (lambda (m form e)
    (if (library-defun-p m e) (aside (lambda () ($k-expansion m form)))
        (let ((expansion ($k-expansion m form)))
          ($charge ($size 'T expansion))
          expansion))))
  $k-aside $k-library-defun-p))
(def $k-parameters (lambda (ps n)
  (if ($k-consp ps)
      (if (if (eq (car ps) '&optional) t (eq (car ps) '&key)) (+ n 2)
          ($k-parameters (cdr ps) (+ n 1)))
      n)))
;; Runs the expansion of a DEFUN. The program may have redefined a function that
;; the expansion uses since it was made.
(def $k-define-op ((lambda (aside library fetch)
  (vau (ops e)
    (if (if (kernel-fuel-remaining) ((fetch library 1) e) t)
        (progn
          ($charge (car ops))
          (aside (lambda () ($k-eval (car (cdr ops)) ($pay-as 'parts e)))))
        ($k-eval (car (cdr ops)) ($pay-as 'program e)))))
  $k-aside $k-library fetch))
;; A call of an operative given as a value, which costs one step (codeTerm in
;; lean/Lamedh/Eval.lean).
(def $k-computed-call (lambda (op ops) ($record-new ($intern-exact "computed") op ops)))
(def $k-definition ((lambda (define-op)
  (lambda (form expansion)
    ($k-computed-call define-op
      (list (/ ($k-parameters (if ($k-consp (cdr form)) (car (cdr (cdr form))) ()) 0) 8)
            expansion))))
  $k-define-op))

;; Expand the call of a site that will run in E, and the calls in the expansion.
;; A name that is no macro any more makes the call a function call.
(def $k-expand-site ((lambda (paid-expansion library-defun-p definition) (lambda (site e nesting)
  (let* ((m (environment-lookup ($k-fetch site 0) e))
         (form ($k-fetch site 4))
         (r ($scan (if ($k-macro-p m) (paid-expansion m form e) form)
                   ($k-fetch site 5) e $k-global $k-shapes $k-operatives)))
    ($k-store site 1 m)
    ($k-store site 2 (if (library-defun-p m e) (definition form (car r)) (car r)))
    ($k-store site 3 t)
    ($k-expand-sites (cdr r) e (+ nesting 1)))))
  $k-paid-expansion $k-library-defun-p $k-definition))
;; A call whose macro signals an error keeps it for when the call runs.
(def $k-expand-sites (lambda (sites e nesting)
  (if ($k-null sites) ()
      (progn
        (if (if (< nesting $k-max-nesting) (< $k-inside $k-max-inside) ())
            (progn
              (if (eq nesting 0) () (setq $k-inside (+ $k-inside 1)))
              (handler-case ($k-expand-site (car sites) e nesting) (error (c) ())))
            ())
        ($k-expand-sites (cdr sites) e nesting)))))

;; Run a site that is not expanded, or whose macro was redefined after the code
;; around it was translated.
(def $k-site-run (vau (site e)
  (if (if ($k-fetch site 3)
          (eq ($k-fetch site 1) (environment-lookup ($k-fetch site 0) e))
          ())
      ()
      (progn (setq $k-inside 0) ($k-expand-site site e 0)))
  ($k-eval ($k-fetch site 2) ($pay-as 'program e))))

(def $k-operatives (list $k-site-run $k-late $k-computed))

;; Expand FORM and evaluate it in E. The forms of a PROGN are taken in turn, so
;; that one may use a macro that an earlier one defines.
;; What every call uses is held in the closure: a global is found by a search.
(def $k-expand-for (lambda (run)
  (let ((paid-expansion $k-paid-expansion) (library-defun-p $k-library-defun-p)
        (scan $scan) (global $k-global) (shapes $k-shapes) (operatives $k-operatives))
    (lambda (form e)
      (if (atom form) (run form e)
          (if (eq (car form) 'progn) (progn ($charge 1) ($k-expand-progn (cdr form) e))
              (let ((r (scan form () e global shapes operatives)))
                (if ($k-null (cdr r)) (run (car r) e)
                    (if (eq ($kind-of (car r)) 'site)
                        (let ((m (environment-lookup (car form) e)))
                          (if (library-defun-p m e)
                              (progn
                                (setq $k-inside 0)
                                ($k-expand-sites (cdr r) e 0)
                                (run (car r) e))
                              (progn
                                ($charge 1)
                                ($k-expand-eval (paid-expansion m form e) e))))
                        (progn
                          (setq $k-inside 0)
                          ($k-expand-sites (cdr r) e 0)
                          (run (car r) e)))))))))))
(def $k-expand-parts
  ($k-expand-for (lambda (form e) ($k-eval form ($pay-as 'parts e)))))
(def $k-expand-eval
  ($k-expand-for (lambda (form e) ($k-eval form ($pay-as 'program e)))))
(def $k-expand-progn (lambda (forms e)
  (if ($k-null (cdr forms)) ($k-expand-eval (car forms) e)
      (progn ($k-expand-eval (car forms) e) ($k-expand-progn (cdr forms) e)))))

(def eval
  (let ((run $k-expand-eval) (kind $kind-of))
    (wrap (vau (args e)
      (if ($k-null args) ($k-eval-badly args)
          (if ($k-null (cdr args)) (run (car args) e)
              (if (if ($k-null (cdr (cdr args))) (eq (kind (car (cdr args))) 'environment) ())
                  (run (car args) (car (cdr args)))
                  ($k-eval-badly args)))))
      :read)))
;; Core signals the error.
(def $k-eval-badly (lambda (args) ($k-apply $k-eval args)))

