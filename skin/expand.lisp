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

;; What each operative that stands for a special form evaluates. MACRO, FEXPR
;; and the forms that define one are not here: they expand their body when they
;; run.
(def $k-shapes
  (list (cons while 'all) (cons return 'all) (cons errorset 'all)
        (cons block 'rest) (cons return-from 'rest) (cons def 'def)
        (cons defdynamic 'rest) (cons label 'label) (cons define 'pairs)
        (cons prog 'prog) (cons for 'for) (cons quasiquote 'template)))


;; The limits of the reference (src/evaluator/expand.rs) for a macro whose
;; expansion contains calls of itself: how deep, and how many in one form. A
;; call past them is expanded when it runs.
(def $k-max-nesting 400)
(def $k-max-inside 4000)
(def $k-inside 0)

;; The error of a macro defined after the code that calls it.
(def $k-late (vau (name #ignore)
  (let ((s (prin1-to-string name)))
    (error (concat s " is a macro defined after the code that calls it was read as a function call; define "
                   s " first, then define the caller again")))))

;; A call whose head is computed: the head decides whether the operands are the
;; written ones or those with sites.
(def $k-computed (vau (call e)
  (let ((f ($k-eval (car call) e)))
    ($k-eval (cons (list 'quote f)
                   (car (if ($k-operative-p f) (cdr call) (cdr (cdr call)))))
             e))))
;; (vau . FORM), with the macro calls of its body expanded now.
(def $k-vau (vau (form e)
  (let ((r ($scan (cons 'lambda form) () e $k-global $k-shapes $k-operatives)))
    (setq $k-inside 0)
    ($k-expand-sites (cdr r) e 0)
    ($k-eval (cons 'vau (cdr (car r))) e))))

;; Expand the call of a site that will run in E, and the calls in the expansion.
;; A name that is no macro any more makes the call a function call.
(def $k-expand-site (lambda (site e nesting)
  (let* ((m (environment-lookup ($k-fetch site 0) e))
         (form ($k-fetch site 4))
         (r ($scan (if ($k-macro-p m) ($k-expansion m form) form)
                   ($k-fetch site 5) e $k-global $k-shapes $k-operatives)))
    ($k-store site 1 m)
    ($k-store site 2 (car r))
    ($k-store site 3 t)
    ($k-expand-sites (cdr r) e (+ nesting 1)))))
;; A call whose macro signals an error keeps it for when the call runs.
(def $k-expand-sites (lambda (sites e nesting)
  (if (null sites) ()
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
  ($k-eval ($k-fetch site 2) e)))

(def $k-operatives (list $k-site-run $k-late $k-computed $k-vau))

;; Expand FORM and evaluate it in E. The forms of a PROGN are taken in turn, so
;; that one may use a macro that an earlier one defines.
;; What every call uses is held in the closure: a global is found by a search.
(def $k-expand-eval
  (let ((scan $scan) (run $k-eval) (global $k-global) (shapes $k-shapes)
        (operatives $k-operatives))
    (lambda (form e)
      (if (atom form) (run form e)
          (if (eq (car form) 'progn) ($k-expand-progn (cdr form) e)
              (let ((r (scan form () e global shapes operatives)))
                (if (null (cdr r)) (run (car r) e)
                    (if (eq ($kind-of (car r)) 'site)
                        ($k-expand-eval
                          ($k-expansion (environment-lookup (car form) e) form) e)
                        (progn
                          (setq $k-inside 0)
                          ($k-expand-sites (cdr r) e 0)
                          (run (car r) e))))))))))
(def $k-expand-progn (lambda (forms e)
  (if (null (cdr forms)) ($k-expand-eval (car forms) e)
      (progn ($k-expand-eval (car forms) e) ($k-expand-progn (cdr forms) e)))))

(def eval
  (let ((run $k-expand-eval) (kind $kind-of))
    (wrap (vau (args e)
      (if (null args) ($k-eval-badly args)
          (if (null (cdr args)) (run (car args) e)
              (if (if (null (cdr (cdr args))) (eq (kind (car (cdr args))) 'environment) ())
                  (run (car args) (car (cdr args)))
                  ($k-eval-badly args)))))
      :read)))
;; Core signals the error.
(def $k-eval-badly (lambda (args) ($k-apply $k-eval args)))

;; Every top-level form after this one is run by this function.
(def $k-top (lambda (form) ($k-expand-eval form $k-global)))
