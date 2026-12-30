;;; What a builtin costs a program beyond the step of its call, while a fuel
;;; budget is armed: the prices of docs/fuel.md (#809).
;;;
;;; $k-prices maps an operator to one that charges its price and then runs it.
;;; Core calls that one when the caller is a program and a budget is armed
;;; (Store.priced); a call from the Skin costs nothing. $charge takes units, and
;;; ($size MEASURE X...) measures: T, H, L and B are those of docs/fuel.md, BYTES
;;; is the bytes of a text, C, KEY, ASSOC, EFFACE, SUBST and SUBLIS are prices of
;;; comparing and searching. $size returns 0 when no budget is armed.

(def $k-prices (make-hash-table))
(def $k-blocks (lambda (bytes) (/ (+ bytes 31) 32)))
;; ORIGINAL applied to values that are not quoted, as an operative.
(def $k-raw (lambda (f) (if ($k-operative-p f) f ($k-unwrap f))))
;; F costs (BEFORE ARGS), and (AFTER RESULT) once it has returned.
(def $k-price ((lambda (prices) (lambda (f before)
  (let ((g ($k-raw f)))
    (sethash prices f
             (lambda args ($charge (before args)) ($k-eval (cons g args)))))))
  $k-prices))
(def $k-price-result ((lambda (prices) (lambda (f before after)
  (let ((g ($k-raw f)))
    (sethash prices f
             (lambda args
               ($charge (before args))
               (let ((r ($k-eval (cons g args)))) ($charge (after r)) r))))))
  $k-prices))
(def $k-each (lambda (price fs)
  (if ($k-null fs) () (progn (price (car fs)) ($k-each price (cdr fs))))))

(def $k-first (lambda (args) (car args)))
(def $k-second (lambda (args) (car (cdr args))))
(def $k-free (lambda (args) 0))
(def $k-size (lambda (measure) (lambda (args) ($size measure (car args)))))
(def $k-result-size (lambda (r) ($size 'T r)))
(def $k-total (lambda (f xs n) (if ($k-consp xs) ($k-total f (cdr xs) (+ n (f (car xs)))) n)))
(def $k-bytes-of (lambda (x) ($size 'BYTES x)))

;;; Lists and arrays

($k-price $length (lambda (args)
  (if (stringp (car args)) ($size 'B (car args)) ($size 'L (car args)))))
($k-each
  (lambda (f)
    ($k-price f (lambda (args)
      (if (if ($k-consp (car args)) ($k-consp ($k-second args)) ()) 0
          ($size 'C (car args) ($k-second args))))))
  (list eq $atom-equal))
($k-price last ($k-size 'L))
(def $k-passed (lambda (args)
  (let ((n (car args)) (l ($size 'L ($k-second args))))
    (if ($k-int-p n) (if (< n 0) l (if (< n l) n l)) 0))))
($k-price nth $k-passed)
($k-price nthcdr $k-passed)
($k-price append (lambda (args)
  ($k-total (lambda (x) ($size 'L x)) args (- 0 (if args ($size 'L (car (last args))) 0)))))
($k-price assoc (lambda (args) ($size 'ASSOC (car args) ($k-second args))))
($k-price efface (lambda (args) ($size 'EFFACE (car args) ($k-second args))))
($k-price subst (lambda (args) ($size 'SUBST ($k-second args) (car (cdr (cdr args))))))
($k-price sublis (lambda (args) ($size 'SUBLIS (car args) ($k-second args))))
($k-price hash-code ($k-size 'H))
($k-each
  (lambda (f) ($k-price f (lambda (args) ($size 'KEY (car args) ($k-second args)))))
  (list gethash sethash remhash))
($k-price-result keys $k-free (lambda (r) ($size 'L r)))
(def $k-count (lambda (n) (if ($k-int-p n) (if (< n 0) 0 n) 0)))
($k-price array (lambda (args) ($k-count (car args))))
($k-price typed-array (lambda (args) ($k-blocks (* 8 ($k-count (car args))))))
($k-price $list->array ($k-size 'L))
(def $k-elements (lambda (x) (if (arrayp x) (array-length* x) 0)))
($k-price $array->list (lambda (args) ($k-elements (car args))))
($k-each
  (lambda (f)
    ($k-price f (lambda (args)
      ($k-total (lambda (x) ($k-blocks (* 8 ($k-elements x)))) args 0))))
  (list array-add! array-sub! array-mul! array-div! array-scale! array-fma! array-neg!
        array-sum array-dot))
($k-price record-new (lambda (args) ($k-len (cdr args) 0)))
(def $k-field-count (lambda (args)
  (if (eq ($kind-of (car args)) 'record) ($k-len (record-fields (car args)) 0) 0)))
($k-price record-with $k-field-count)
($k-price record-fields $k-field-count)
($k-each
  (lambda (f) ($k-price-result f $k-free (lambda (r) ($size 'L r))))
  (list plist features host-features))
($k-each
  (lambda (f) ($k-price f (lambda (args) ($size 'B ($k-second args)))))
  (list getp get putp remprop))
($k-price deflist (lambda (args)
  (* ($size 'L (car args)) (+ 1 ($size 'B ($k-second args))))))

;; What DEFSTRUCT-TYPED defines costs what (record-new 'name field...) and
;; (record-ref self 'field) cost as a body, and T of an array that is copied.
(def $k-array-size (lambda (x) (if (arrayp x) ($size 'T x) 0)))
(def $k-price-constructor ((lambda (price)
  (lambda (f)
    (price f (lambda (args) (+ (+ 3 (* 2 ($k-len args 0))) ($k-total $k-array-size args 0))))
    f))
  $k-price))
(def $k-price-accessor ((lambda (price-result)
  (lambda (f)
    (price-result f (lambda (args) 4) $k-array-size)
    f))
  $k-price-result))

;;; Text

(def $k-joined (lambda (pieces) ($k-blocks ($k-total $k-bytes-of pieces 0))))
($k-price spaces (lambda (args) ($k-blocks ($k-count (car args)))))
($k-price concat $k-joined)
($k-each (lambda (f) ($k-price f ($k-size 'B)))
  (list substring index string-length* string->number intern))
($k-each (lambda (f) ($k-price-result f $k-free $k-result-size))
  (list number->string error-message regex-pattern*))
($k-each (lambda (f) ($k-price f (lambda (args) ($k-joined (car args)))))
  (list implode maknam))
($k-price string-join* (lambda (args)
  (let ((n ($k-len (car args) 0)))
    (* 2 ($k-blocks (+ ($k-total $k-bytes-of (car args) 0)
                       (* ($size 'BYTES ($k-second args)) (if (< n 1) 0 (- n 1)))))))))
;; T of a value is charged before its text is made: the text of a value whose
;; parts are shared can be too long to make.
(def $k-printed (lambda (x) ($charge ($size 'T x)) ($size 'BYTES (prin1-to-string x))))
(def $k-print-price (lambda (args) ($k-blocks ($k-printed (car args)))))
(def $k-princ-price (lambda (args)
  (if (stringp (car args)) (* 2 ($size 'B (car args)))
      (progn
        ($charge ($size 'T (car args)))
        ($size 'B (princ-to-string (car args)))))))
($k-price print (lambda (args) ($k-blocks ($k-total $k-printed args 1))))
($k-price prin1 $k-print-price)
($k-price prin1-to-string $k-print-price)
($k-price princ $k-princ-price)
($k-price princ-to-string $k-princ-price)
($k-price make-error (lambda (args)
  (if (if ($k-null args) t (stringp (car args))) 0 ($k-print-price args))))
($k-price error (lambda (args)
  (if (if ($k-null args) t (if (stringp (car args)) t (error-p (car args)))) 0
      ($k-print-price args))))
($k-price string->utf8* (lambda (args) ($k-bytes-of (car args))))
($k-price utf8->string* (lambda (args) ($k-elements (car args))))
($k-price utf8->string-lossy* (lambda (args) ($k-elements (car args))))
($k-each (lambda (f) ($k-price-result f ($k-size 'B) $k-result-size))
  (list string-casefold* string-upcase* string-downcase* regex-escape* string->list*
        string-split* explode read-string read-from-string read-all-positioned))
($k-price-result read $k-free $k-result-size)
($k-price regex-compile* (lambda (args) ($k-bytes-of (car args))))
($k-each
  (lambda (f)
    ($k-price-result f
      (lambda (args)
        (let* ((text (stringp (car args)))
               (n ($k-bytes-of (if text (car args)
                                (handler-case (regex-pattern* (car args)) (error (c) ())))))
               (pattern (if (< n 1) 1 n)))
          (+ (if text pattern 0) (* pattern ($size 'B ($k-second args))))))
      $k-result-size))
  (list regex-is-match* regex-find* regex-find-all* regex-captures* regex-captures-named*
        regex-replace* regex-replace-all* regex-split*))

;;; Definitions, reflection, files

($k-price-result optimize ($k-size 'T) $k-result-size)
($k-price-result sexpr-rename ($k-size 'T) $k-result-size)
;; The declarations of a host with a checker of its own. The checker of this one
;; is lib/46-hm-check.lisp, which wraps these and does what they are for; here
;; they return their value and have their price.
(def declare-type! (lambda (name form) form))
(def variant-declare (lambda (head ctors) ($k-head head)))
(def declare-instance! (lambda (name form) (string-downcase* (princ-to-string form))))
(def declare-protocol-dispatch! (lambda (name index)
  (cond ((not (symbolp name))
         ($k-fail 'type-error "DECLARE-PROTOCOL-DISPATCH!: name must be a symbol"))
        ((not ($k-int-p index))
         ($k-fail 'type-error "DECLARE-PROTOCOL-DISPATCH!: index must be an integer"))
        ((< index 0)
         ($k-fail 'range-error "DECLARE-PROTOCOL-DISPATCH!: index must be non-negative"))
        (t name))))
($k-each (lambda (f) ($k-price f (lambda (args) ($k-total (lambda (x) ($size 'T x)) args 0))))
  (list declare-type! record-declare variant-declare declare-instance!
        declare-protocol-dispatch!))
($k-each (lambda (f) ($k-price-result f $k-free $k-result-size))
  (list $module-source-lookup $module-search-paths $available-module-names))
($k-each
  (lambda (f)
    ($k-price-result f
      (lambda (args) (+ 100 ($k-total (lambda (x) ($size 'T x)) args 0)))
      $k-result-size))
  (list read-file file-exists-p write-file directory-p directory-files
        create-directory delete-file))
($k-price make-environment (lambda (args) (if ($k-null args) 100000 0)))

;;; Builtins that call back. A callback costs what a call of the function costs.

;; F as a program calls it: the operator that charges its price, if it has one.
(def $k-priced ((lambda (prices)
  (lambda (f) (let ((g (gethash prices f))) (if g g f))))
  $k-prices))
(def $k-price-caller ((lambda (prices) (lambda (f change)
  (let ((g ($k-unwrap f)))
    (sethash prices f
             (wrap (vau (args e) ($k-eval (cons g (change args e)) e)) :read)))))
  $k-prices))
(def $k-callee (lambda (f)
  (if (symbolp f)
      (handler-case ($k-priced (environment-lookup f $k-global)) (error (c) f))
      ($k-priced f))))
($k-price-caller funcall (lambda (args e)
  (if ($k-null args) args (cons ($k-callee (car args)) (cdr args)))))
($k-price-caller apply (lambda (args e)
  (if ($k-null (cdr args)) args
      (progn
        ($charge ($size 'L (car (last args))))
        (cons ($k-callee (car args)) (cdr args))))))
(def $k-price-map (lambda (args e)
  (if ($k-null (cdr args)) args
      (progn
        ($charge ($size 'L ($k-second args)))
        (cons ($k-priced (car args)) (cdr args))))))
($k-price-caller mapcar $k-price-map)
($k-price-caller maplist $k-price-map)
($k-price-caller sort (lambda (args e)
  (if (if ($k-consp (car args)) (if ($k-consp (cdr (car args))) ($k-null (cdr args)) t) t) args
      (progn
        ($charge ($size 'L (car args)))
        (let ((less ($k-callable ($k-named ($k-callee ($k-second args))) e)))
          (cons (car args)
                (cons (lambda (a b) ($charge 1) (less a b)) (cdr (cdr args)))))))))
;; These read the environment of their caller.
(sethash $k-prices current-environment
  ((lambda (g)
    (wrap (vau (args e)
      (let ((r ($k-eval (cons g args) e))) ($charge ($k-len (keys r) 0)) r)) :read))
   ($k-unwrap current-environment)))
($k-price-caller describe (lambda (args e)
  (if (if ($k-consp args) ($k-null (cdr args)) ())
      (progn
        ($charge ($size 'T (car args)))
        (if (symbolp (car args))
            (handler-case ($charge ($size 'T (environment-lookup (car args) e))) (error (c) ()))
            ())
        ($charge ($size 'B ($k-describe-text (car args) e))))
      ())
  args))
($k-price $eval-module-source (lambda (args) ($size 'B ($k-second args))))
;; New code costs T of its text (F9).
($k-price-caller eval (lambda (args e) ($charge ($size 'T (car args))) args))

;;; Forms that use the library's checker, whose work is not paid for (F10)

(def defstruct-typed ((lambda (library-aside price-constructor price-accessor) (vau (ops e)
  (let* ((name (car ops))
         (fields (mapcar car (cdr ops)))
         (checks (mapcar (lambda (spec) ($k-as (car (cdr spec)))) (cdr ops)))
         (named (lambda parts (intern (apply concat parts))))
         (text (princ-to-string name)))
    ($charge ($size 'T (cons 'defstruct-typed ops)))
    (library-aside (lambda () (record-declare name (cdr ops))))
    (environment-define (named "MAKE-" text)
      (price-constructor
        (lambda vals
          (if (eq ($k-len vals 0) ($k-len fields 0))
              (apply $record-new (cons name (mapcar funcall checks vals)))
              ($k-fail 'arity-error (concat "MAKE-" text ": expected " (princ-to-string ($k-len fields 0))
                             (if (eq ($k-len fields 0) 1) " argument, got " " arguments, got ")
                             (princ-to-string ($k-len vals 0)))))))
      e)
    (mapcar (lambda (field)
              (let ((i ($k-position "record-ref" () field fields 0)))
                (environment-define (named text "-" (princ-to-string field))
                  (price-accessor
                    (lambda (r)
                      (if (eq (record-brand r) name)
                          ($k-nth i (mapcar funcall checks (record-fields r)))
                          ($k-fail 'type-error (concat "expected struct " text ", got "
                                         (prin1-to-string r))))))
                  e)))
            fields)
    name)))
  $k-library-aside $k-price-constructor $k-price-accessor))
;; CHECK-TYPE of an expression, by the portable checker. The host's own
;; checker writes type names in lower case; these are as the portable one
;; writes them. A function name is not supported.
(def check-type ((lambda (library-aside) (vau (ops e)
  (let ((form (car ops)))
    (if (if (symbolp form) t (if ($k-consp form) (eq (car form) 'quote) ()))
        ($k-fail () "core error: CHECK-TYPE of a function name is not supported")
        (library-aside (lambda ()
          (let ((verdict (hm-check-expr form)))
            (if (eq (car verdict) 'checked)
                (string-downcase (princ-to-string (car (cdr verdict))))
                (concat "type error: " (car (cdr verdict)))))))))))
  $k-library-aside))

;;; What has to be known of the library, once it is loaded

;; The functions that the library's DEFUN uses, also through each other, as
;; Environment::operators_of (src/environment.rs) finds them, and the policy of
;; the checker's hook. The fixed price of DEFUN is for these only (docs/fuel.md, F8).
(def $k-values-in (lambda (names e)
  (if ($k-null names) ()
      (cons (handler-case (environment-lookup (car names) e) (error (c) ()))
            ($k-values-in (cdr names) e)))))
(def $k-same-values (lambda (names values e)
  (if ($k-null names) t
      (if (eq (car values) (handler-case (environment-lookup (car names) e) (error (c) ())))
          ($k-same-values (cdr names) (cdr values) e)
          ()))))
(def $k-library-defun-intact
  (lambda ()
   (let* ((names '(quasiquote def remhash remprop princ-to-string concat intern append cons
                  gensym list eval getp boundp putp eq atom cdr car stringp
                  $param-keyword $key-bindings $opt-bindings $rev $split-params
                  $extended-lambda $params-extended-p $defun-auto-compile $hm-on-defun
                  $hm-policy))
         (values ($k-values-in names $k-global))
         (same $k-same-values)
         (global $k-global))
    (lambda (e)
      (if (same names values global) (if (eq e global) t (same names values e)) ())))))

;; The functions and macros of the library that its checker (the names HM-... and
;; $HM-...) and RECORD-DECLARE use, also through each other. What they do for
;; CHECK-TYPE and DEFSTRUCT-TYPED is not paid for unless the program has redefined
;; one of these. Extend the list when lib/46-hm-check.lisp uses another one.
(def $k-checker-uses
  '($mapc-aux $mapcan-append-aux $mapcan-aux $protocol-dispatch-idx $protocol-lookup
    $protocol-type-key $take-aux + - / < <= = > >= append apply arrayp assoc atom caar
    cadddr caddr cadr car cdddr cddr cdr char-code charp cl-reverse-aux concat
    condense-get cons consp dotimes dotimes-body-closes-p dotimes-closure-head-p
    dotimes-forms-close-p drop eq equal error error-message eval every exists filter
    float32p floatp floor foldl-aux funcall gensym gethash getp has-key-p hash-table-p
    intern keys last length list list->string listp macroexpand macrop make-hash-table
    mapc mapcan mapcar member mod not nth null numberp prin1-to-string princ-to-string
    record-brand record-declare reduce remhash reverse reverse-aux sethash sort
    string->list string->list* string-join string-join* string-length string-length*
    string-lessp string-lessp-aux string< stringp substring symbolp take variant-of))
(def $k-checker-table (make-hash-table))
($k-each (lambda (name) (sethash $k-checker-table name t)) $k-checker-uses)
(def $k-checkers-name-p (lambda (name)
  (if (gethash $k-checker-table name) t
      (let ((s (princ-to-string name)))
        (if (< (string-length* s) 5) ()
            (if ($atom-equal (substring s 0 4) "$HM-") t ($atom-equal (substring s 0 3) "HM-")))))))
;; A list of names and values with the number of those before each that matters.
(def $k-checkers-values (lambda (bs skipped)
  (if ($k-null bs) ()
      (if (if (or (functionp (car (cdr bs))) ($k-macro-p (car (cdr bs))))
              ($k-checkers-name-p (car bs)) ())
          (cons (cons skipped (car (cdr bs))) ($k-checkers-values (cdr (cdr bs)) 1))
          ($k-checkers-values (cdr (cdr bs)) (+ skipped 1))))))
;; Is each of these values still there? New names come after the old ones.
(def $k-intact (lambda (then now)
  (if ($k-null then) t
      (let ((now ($k-drop (* 2 (car (car then))) now)))
        (if (eq (cdr (car then)) (car (cdr now))) ($k-intact (cdr then) now) ())))))

;; A program that reached these could run without paying.
(def $k-hidden
  '($k-library $k-aside $k-library-aside $k-library-defun-p $k-paid-expansion $k-define-op
    $k-definition $k-prices $k-price $k-price-result $k-price-caller $k-price-constructor
    $k-price-accessor $budget-enter $budget-leave $prices!))
(def $k-hide (lambda (names)
  (if ($k-null names) ()
      (progn (environment-define (car names) () $k-global) ($k-hide (cdr names))))))
;; skin/library.lisp calls this once, when the library is loaded.
(def $k-know-library (lambda (defun)
  (let ((library $k-library))
    (store library 0 defun)
    (store library 1 ($k-library-defun-intact))
    ($k-hide $k-hidden)
    (store library 2
      (let ((then ($k-checkers-values ($env-bindings $k-global) 0)) (intact $k-intact) (bindings $env-bindings)
            (global $k-global))
        (lambda () (intact then (bindings global))))))))

($prices! $k-prices)

;; Every top-level form after this one is run by this function.
(def $k-top (lambda (form) ($charge ($size 'T form)) ($k-expand-eval form $k-global)))
(environment-define 'def $k-def $k-global)
