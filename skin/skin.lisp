;;; The Skin: surface Lamedh over Lamedh Core (#1017, #1018).
;;;
;;; Lean Core (lean/) evaluates a small language: lexical functions,
;;; operatives, first-class environments, exits, conditions and the primitives
;;; of lean/Lamedh/Prim.lean. This file defines the rest of the kernel that
;;; the standard library (lib/*.lisp) expects of a host: the surface forms are
;;; operatives, the other builtins are functions. skin/world.txt loads this
;;; file first and then the library files, unmodified.
;;;
;;; What Rust prints is the test (conformance/ports/run-skin.py). A name that
;;; begins with $k- is internal. Not here yet: the compiler (#1021).
;;; lean/README.md lists the other differences.

(environment-define '$k-eval eval (the-environment))
(environment-define 'def
  (vau (ops e) (environment-define (car ops) ($k-eval (car (cdr ops)) e) e))
  (the-environment))

(def $k-global (the-environment))

;; Signal an error of the host, with a class or () for none (#815). ERROR alone
;; gives the class of a program's own error.
(def $k-fail (lambda (class text) (error ($make-native-error class text))))
;; The class of an error about X where a number within a range must stand.
(def $k-number-class (lambda (x) (if (eq ($kind-of x) 'integer) 'range-error 'type-error)))

;;; Dynamic variables (#1020). Core reads $k-dynamics when it translates a
;;; form, and gives a binder or reference of a listed name the dynamic term.
;;; A form translated earlier is not changed (#819).

(def $k-dynamics ())
(def defdynamic (vau (ops e)
  (progn
    (if (symbolp (car ops)) ()
        ($k-fail 'type-error "defdynamic first argument must be a symbol"))
    ($k-bindable "DEFDYNAMIC" (car ops))
    (setq $k-dynamics (cons (car ops) $k-dynamics))
    (let ((value ($k-eval (car (cdr ops)) ($pay-as 'program e))))
      (if ($k-consp (cdr (cdr ops)))
          (putp (car ops) "docstring" (car (cdr (cdr ops))))
          ())
      (environment-define (car ops) value $k-global)))))
(def defvar defdynamic)
(def $k-dynamic-p (lambda (x)
  ($k-eval (list '$k-memq (list 'quote x) '$k-dynamics) $k-global)))
(def $k-memq (lambda (x xs)
  (if ($k-null xs) () (if (eq x (car xs)) t ($k-memq x (cdr xs))))))
(def $k-any-dynamic-p (lambda (xs)
  (if ($k-null xs) () (if ($k-dynamic-p (car xs)) t ($k-any-dynamic-p (cdr xs))))))

;;; Lists

(def list (lambda xs xs))
(def not null)
;; The library defines NULL and CONSP again. A program would pay for what the
;; Skin does through those, so the Skin has names of its own.
(def $k-null null)
(def $k-memq (lambda (x xs)
  (if ($k-null xs) () (if (eq x (car xs)) t ($k-memq x (cdr xs))))))
(def $k-rev (lambda (xs acc) (if ($k-null xs) acc ($k-rev (cdr xs) (cons (car xs) acc)))))
(def $k-append2 (lambda (xs tail) ($k-rev ($k-rev xs ()) tail)))
(def $k-len (lambda (xs n) (if ($k-null xs) n ($k-len (cdr xs) (+ n 1)))))
(def $k-improper (lambda (who xs)
  (if ($k-null xs) ()
      (if (eq ($kind-of xs) 'cons) ($k-improper who (cdr xs))
          ($k-fail 'type-error (concat who (prin1-to-string xs)))))))
(def $k-take (lambda (n xs) (if (eq n 0) () (cons (car xs) ($k-take (- n 1) (cdr xs))))))
(def $k-drop (lambda (n xs) (if (eq n 0) xs ($k-drop (- n 1) (cdr xs)))))

;;; Kinds

(def $k-operative-p $takes-forms-p)
(def $k-consp (lambda (x) (eq ($kind-of x) 'cons)))
(def consp $k-consp)
(def symbolp (lambda (x) (eq ($kind-of x) 'symbol)))
(def stringp (lambda (x) (eq ($kind-of x) 'string)))
;; A plain integer. FIXP takes an integer of a declared width too (#821); an index, a
;; count or a character code is a plain one.
(def $k-int-p (lambda (x) (eq ($kind-of x) 'integer)))
(def $k-width-p (lambda (kind) ($k-memq kind '(u8 s8 u16 s16 u32 s32 u64))))
(def integer-type (lambda (x)
  (let ((kind ($kind-of x))) (if (eq kind 'integer) 's64 (if ($k-width-p kind) kind ())))))
(def fixp (lambda (x)
  (let ((kind ($kind-of x))) (if (eq kind 'integer) t ($k-width-p kind)))))
(def floatp (lambda (x) (if (eq ($kind-of x) 'float) t (eq ($kind-of x) 'float32))))
(def numberp (lambda (x) (if (fixp x) t (floatp x))))
;; A number that a function on floats takes.
(def $k-real-p (lambda (x) (if ($k-int-p x) t (floatp x))))
(def charp (lambda (x) (eq ($kind-of x) 'character)))
(def error-p (lambda (x) (eq ($kind-of x) 'condition)))
(def hash-table-p (lambda (x) (eq ($kind-of x) 'hash-table)))
(def typed-array-p (lambda (x) (eq ($kind-of x) 'typed-array)))
(def arrayp (lambda (x) (if (eq ($kind-of x) 'array) t (typed-array-p x))))
(def float32p (lambda (x) (eq ($kind-of x) 'float32)))
(def port-p* (lambda (x) ()))
(def extension-p port-p*)
(def $k-string! (lambda (who x)
  (if (stringp x) x ($k-fail 'type-error (concat who ": expected a string, got " (prin1-to-string x))))))

;;; Application. An operative that is applied to values receives them as its
;;; operands, and the environment of the caller (#776). So FUNCALL, APPLY and
;;; MAPCAR are wrapped operatives, which receive that environment.

(def $k-quote-each (lambda (xs)
  (if ($k-null xs) () (cons (list 'quote (car xs)) ($k-quote-each (cdr xs))))))
(def $k-apply (lambda (f args) ($k-apply-in f args $k-global)))
(def $k-apply-in (lambda (f args env)
  ($k-eval (cons f (if ($k-operative-p f) args ($k-quote-each args))) env)))
;; A function that applies F to its arguments, called from ENV: F itself unless
;; F, bare or wrapped, is an operative, which receives that environment. A
;; macro is refused, since it transforms code.
(def $k-callable (lambda (f env)
  (if (eq ($kind-of f) 'function) f
    (if (eq ($kind-of f) 'wrapped)
      (wrap (vau (args #ignore) ($k-eval (cons f ($k-quote-each args)) env)))
      (if (if ($k-operative-p f) (not ($k-macro-p f)) ())
          (wrap (vau (args #ignore) ($k-eval (cons f args) env)))
          ($k-fail 'type-error
            (if ($k-macro-p f)
                "Not a function: <macro> (a macro transforms unevaluated code and cannot be applied)"
                (concat "Not a function: " (if (symbolp f) "the symbol " "") (prin1-to-string f)
                        (if (symbolp f)
                            (concat " (pass the function it names with #'" (prin1-to-string f) ")")
                            "")))))))))
;; FUNCALL, APPLY and SORT take the name of a function too.
(def $k-named (lambda (f)
  (if (symbolp f)
      (handler-case (environment-lookup f $k-global)
        (error (c) ($k-fail 'unbound-variable (concat "Function not found: " (prin1-to-string f)))))
      f)))
(def $k-spread (lambda (xs)
  (if ($k-null (cdr xs))
      (progn
        (if ($k-null (car xs)) ()
            (if ($k-consp (car xs)) ()
                ($k-fail 'type-error (concat "APPLY: last argument must be a proper list, got "
                               (prin1-to-string (car xs))))))
        (car xs))
      (cons (car xs) ($k-spread (cdr xs))))))
(def apply (wrap (vau (xs env)
  (if ($k-null (cdr xs)) ($k-fail 'arity-error "APPLY requires a function and an argument list")
      (let ((g ($k-named (car xs))))
        ($k-apply-in (if ($k-operative-p g) g ($k-callable g env)) ($k-spread (cdr xs)) env))))
  :read))
;; One and two arguments to a function need no form to be built.
(def funcall (wrap (vau (xs env)
  (if ($k-null xs) ($k-fail 'arity-error "funcall requires at least one argument")
      (if (eq ($kind-of (car xs)) 'function)
          (if ($k-null (cdr xs)) ((car xs))
              (if ($k-null (cdr (cdr xs))) ((car xs) (car (cdr xs)))
                  (if ($k-null (cdr (cdr (cdr xs)))) ((car xs) (car (cdr xs)) (car (cdr (cdr xs))))
                      ($k-apply-in (car xs) (cdr xs) env))))
          ($k-apply-in ($k-callable ($k-named (car xs)) env) (cdr xs) env))))
  :read))

(def append (lambda xs
  (if ($k-null xs) ()
      (if ($k-null (cdr xs)) (car xs)
          (progn
            ($k-improper "APPEND: expected a proper list, got tail " (car xs))
            ($k-append2 (car xs) (apply append (cdr xs))))))))

(def $k-any-null (lambda (ls)
  (if ($k-null ls) () (if ($k-null (car ls)) t ($k-any-null (cdr ls))))))
(def $k-map1 (lambda (f xs acc)
  (if ($k-null xs) ($k-rev acc ())
      (if ($k-consp xs) ($k-map1 f (cdr xs) (cons (f (car xs)) acc))
          ($k-fail 'type-error (concat "MAPCAR: expected a proper list, got tail " (prin1-to-string xs)))))))
(def $k-map (lambda (f ls acc)
  (if ($k-any-null ls) ($k-rev acc ())
      ($k-map f ($k-map1 cdr ls ()) (cons ($k-apply f ($k-map1 car ls ())) acc)))))
;; What is not a function is an error once there is something to apply it to.
(def mapcar (wrap (vau (args env)
  (if ($k-null (cdr args)) ($k-fail 'arity-error "mapcar requires a function and at least one list")
      (if ($k-any-null (cdr args)) ()
          (if ($k-null (cdr (cdr args)))
              (if ($k-consp (car (cdr args))) ($k-map1 ($k-callable (car args) env) (car (cdr args)) ())
                  ($k-map1 car (car (cdr args)) ()))
              ($k-map ($k-callable (car args) env) (cdr args) ())))))
  :read))

(def $k-nth (lambda (n xs) (if ($k-null xs) () (if (eq n 0) (car xs) ($k-nth (- n 1) (cdr xs))))))
(def nth (lambda (n xs)
  (if ($k-int-p n) (if (< n 0) () ($k-nth n xs))
      ($k-fail 'type-error (concat "NTH: expected a number as first argument, got " (prin1-to-string n))))))
(def nthcdr (lambda (n xs)
  (if ($k-int-p n) (if (< n 0) () ($k-nthcdr n xs))
      ($k-fail 'type-error (concat "NTHCDR: expected a number as first argument, got " (prin1-to-string n))))))
(def $k-nthcdr (lambda (n xs) (if (eq n 0) xs (if ($k-consp xs) ($k-nthcdr (- n 1) (cdr xs)) ()))))
(def $k-maplist (lambda (f xs acc env)
  (if ($k-null xs) ($k-rev acc ())
      (if ($k-consp xs) ($k-maplist f (cdr xs) (cons (($k-callable f env) xs) acc) env)
          ($k-fail 'type-error (concat "MAPLIST: expected a proper list, got tail " (prin1-to-string xs)))))))
(def maplist (wrap (vau (args env)
  (if (eq ($k-len args 0) 2) ($k-maplist (car args) (car (cdr args)) () env)
      ($k-fail 'arity-error "maplist requires exactly two arguments")))
  :read))
(def last (lambda (xs) (if ($k-consp xs) (if ($k-consp (cdr xs)) (last (cdr xs)) xs) xs)))
(def assoc (lambda (key al)
  (if ($k-null al) ()
      (if ($k-consp (car al))
          (if ($k-equal key (car (car al))) (car al) (assoc key (cdr al)))
          (assoc key (cdr al))))))
;; EQUAL is a library function; $ATOM-EQUAL compares conses by identity.
(def $k-equal (lambda (a b)
  (if ($atom-equal a b) t
      (if ($k-consp a)
          (if ($k-consp b)
              (if ($k-equal (car a) (car b)) ($k-equal (cdr a) (cdr b)) ())
              ())
          ()))))
(def subst (lambda (new old tree)
  (if ($k-equal tree old) new
      (if ($k-consp tree) (cons (subst new old (car tree)) (subst new old (cdr tree))) tree))))
(def sublis (lambda (al tree)
  (if ($k-consp tree) (cons (sublis al (car tree)) (sublis al (cdr tree)))
      (let ((pair (if ($k-consp al) (assoc tree al) ())))
        (if pair (cdr pair) tree)))))
(def $k-delete (lambda (x xs acc)
  (if ($k-null xs) ($k-rev acc ())
      (if ($k-equal x (car xs)) ($k-rev acc (cdr xs))
          ($k-delete x (cdr xs) (cons (car xs) acc))))))
(def efface (lambda (x xs)
  (progn ($k-improper "EFFACE: expected a proper list, got tail " xs) ($k-delete x xs ()))))
(def delete efface)
(def $length (lambda (x)
  (if (stringp x) (string-length* x)
      (if (hash-table-p x) ($k-len (keys x) 0)
          (if (arrayp x) (array-length* x)
              (progn
                ($k-improper "length: argument must be a proper list, got tail " x)
                ($k-len x 0)))))))

;; A stable merge sort.
(def $k-merge (lambda (a b lt acc)
  (if ($k-null a) ($k-rev acc b)
      (if ($k-null b) ($k-rev acc a)
          (if (lt (car b) (car a))
              ($k-merge a (cdr b) lt (cons (car b) acc))
              ($k-merge (cdr a) b lt (cons (car a) acc)))))))
(def $k-sort (lambda (xs n lt)
  (if (< n 2) xs
      (let ((h (/ n 2)))
        ($k-merge ($k-sort ($k-take h xs) h lt) ($k-sort ($k-drop h xs) (- n h) lt) lt ())))))
(def sort (wrap (vau (args env)
  (if (eq ($k-len args 0) 2)
      (let ((n ($k-len (car args) 0)))
        (if (< n 2) (car args)
            ($k-sort (car args) n ($k-callable ($k-named (car (cdr args))) env))))
      ($k-fail 'arity-error "sort requires exactly two arguments: (sort list comparator)")))
  :read))

;;; Macros: a macro is an operative with an environment parameter named
;;; $k-macro-env, by which Core knows it. Called from $k-expand-env it returns
;;; the expansion; called from any other environment, it evaluates that too.
;;; skin/expand.lisp expands the macro calls of a form before it runs (#814).

(def $k-expand-env (make-environment))
(def $k-unwrap unwrap)
;; A docstring is no part of the body, so it costs nothing.
(def $k-undocumented (lambda (ops)
  (let ((body (if ($k-consp ops) (cdr ops) ())))
    (if (if ($k-consp body) (if (stringp (car body)) ($k-consp (cdr body)) ()) ())
        (cons (car ops) (cdr body))
        ops))))
(def macro (vau (ops e)
  (let ((expander ($k-unwrap ($k-function "macro" ops e))))
    (vau ($k-args $k-macro-env)
      (if (eq $k-macro-env $k-expand-env)
          ($k-eval (cons expander $k-args))
          ($k-expand-new ($k-eval (cons expander $k-args)) $k-macro-env))))))
;; Evaluate new code, which costs T of its text (docs/fuel.md, F9).
(def $k-expand-new (lambda (form e) ($charge ($size 'T form)) ($k-expand-eval form e)))
(def $k-assq (lambda (key al)
  (if ($k-null al) () (if (eq key (car (car al))) (car al) ($k-assq key (cdr al))))))
(def $k-macro-p (lambda (x) (eq ($kind-of x) 'macro)))
(def macrop $k-macro-p)
(def $k-expansion (lambda (m form) ($k-eval (cons m (cdr form)) $k-expand-env)))
;; Replaced by skin/expand.lisp.
(def $k-expand-eval (lambda (form e) ($k-eval form ($pay-as 'program e))))
;; The function of a KIND, macro or fexpr, whose operands are OPS. The error for a
;; parameter named twice (#803), or for a constant, says KIND, not lambda.
(def $k-function (lambda (kind ops e)
  (handler-case ($k-expand-parts (cons 'lambda ops) e)
    (error (c) ($k-repeated kind (car ops) c)))))
(def $k-repeated (lambda (kind ps c)
  (if (if ($k-consp ps) (symbolp (car ps)) ())
      (let ((start (concat "duplicate parameter " (princ-to-string (car ps)) " in ")))
        (if (equal (error-message c) (concat start "lambda parameter list"))
            ($k-fail () (concat start kind " parameter list"))
            (if (equal (error-message c) ($k-unbindable "lambda" (car ps)))
                ($k-fail () ($k-unbindable kind (car ps)))
                ($k-repeated kind (cdr ps) c))))
      ;; The rest parameter.
      (let ((why ($k-unbindable kind ps)))
        (if (if why (equal (error-message c) ($k-unbindable "lambda" ps)) ())
            ($k-fail () why)
            (error c))))))
;; Why the form WHO may not bind NAME, or () if it may.
(def $k-unbindable (lambda (who name)
  (if (eq name 't) (concat who ": cannot rebind the constant T")
      (if (if (symbolp name) ($atom-equal (substring (princ-to-string name) 0 1) ":") ())
          (concat who ": cannot bind the keyword " (princ-to-string name))
          ()))))
(def $k-bindable (lambda (who name)
  (let ((why ($k-unbindable who name))) (if why ($k-fail () why) ()))))
(def $k-expand-parts (lambda (form e) ($k-eval form ($pay-as 'parts e))))
(def functionp (lambda (x)
  (if (if (eq ($kind-of x) 'function) t (eq ($kind-of x) 'wrapped)) t
      (if ($k-operative-p x) (not ($k-macro-p x)) ()))))
;; A macro is an operative here and no operative to the program.
(def $k-wrap wrap)
(def wrap (lambda xs
  (if (if ($k-consp xs) ($k-macro-p (car xs)) ())
      ($k-fail 'type-error "WRAP: expected an operative, got <macro>")
      ($k-apply $k-wrap xs))))
(def unwrap (lambda xs
  (if (if ($k-consp xs) ($k-macro-p (car xs)) ())
      ($k-fail 'type-error "UNWRAP: expected an applicative, got <macro>")
      ($k-apply $k-unwrap xs))))
(def defmacro (vau (ops e)
  ($k-bindable "DEFMACRO" (car ops))
  (let ((body (cdr (cdr ops)))
        (m ($k-eval (cons 'macro ($k-undocumented (cdr ops))) e)))
    (if (if ($k-consp body) (if (stringp (car body)) ($k-consp (cdr body)) ()) ())
        (putp (car ops) "docstring" (car body))
        ())
    ($charge 1)
    (environment-define (car ops) m e))))
(def $k-value (lambda (s)
  (handler-case (environment-lookup s $k-global) (error (c) ()))))
(def $k-macroexpand (lambda (form e)
  (if ($k-consp form)
      (if (symbolp (car form))
          (let ((m (handler-case (environment-lookup (car form) e) (error (c) ()))))
            (if ($k-macro-p m)
                ($k-expansion m form)
                form))
          form)
      form)))
(def macroexpand (wrap (vau (args e)
  (if (eq ($k-len args 0) 1) ($k-macroexpand (car args) e)
      ($k-fail 'arity-error "macroexpand requires exactly one argument")))
  :read))

;; One parameter is the list of the operands; any other number of parameters
;; bind the operands one to one (KERNEL.md, "A fexpr").
(def fexpr (vau (ops e)
  (let ((ps (car ops)))
    (if ($k-consp ps) (if ($k-consp (last ps)) (if (cdr (last ps)) ($k-fexpr-tail) ()) ())
        (if ($k-null ps) () ($k-fexpr-tail)))
    (if ($k-memq '&rest ps)
        ($k-fail () "&REST is not supported in fexpr parameter lists (only &REST is)") ())
    (let ((f ($k-function "fexpr" ops e)) (ps ps))
      ;; DESCRIBE knows a fexpr by the name of its operands, and reads PS.
      (if (if ($k-consp ps) ($k-null (cdr ps)) ())
          (vau ($k-fexpr-args #ignore) (f $k-fexpr-args))
          (vau ($k-fexpr-args #ignore) ($k-apply f $k-fexpr-args)))))))
(def $k-fexpr-tail (lambda ()
  ($k-fail 'arity-error "fexpr parameter list is (args env) — it takes no rest tail")))
(def defexpr (vau (ops e)
  (let ((body (cdr (cdr ops)))
        (f ($k-eval (cons 'fexpr ($k-undocumented (cdr ops))) e)))
    (if (if ($k-consp body) (if (stringp (car body)) ($k-consp (cdr body)) ()) ())
        (putp (car ops) "docstring" (car body))
        ())
    ($charge 1)
    (environment-define (car ops) f e))))

;; There is no nesting level: an unquote inside an inner quasiquote belongs to
;; the outer one too (KERNEL.md Part VI).
(def $k-qq (lambda (x e)
  (if ($k-consp x)
      (if (eq (car x) 'unquote) ($k-eval (car (cdr x)) ($pay-as 'program e))
          (if (if ($k-consp (car x)) (eq (car (car x)) 'unquote-splicing) ())
              (let ((part ($k-eval (car (cdr (car x))) ($pay-as 'program e))))
                ($charge ($size 'L part))
                (append part ($k-qq (cdr x) e)))
              (let ((part ($k-qq (car x) e)))
                ($charge 1)
                (cons part ($k-qq (cdr x) e)))))
      x)))
(def quasiquote (vau (ops e) ($k-qq (car ops) e)))

;;; Loops and exits

(def $k-while (lambda (test body e)
  (if ($k-eval test ($pay-as 'program e)) (progn ($k-eval body ($pay-as 'parts e)) ($k-while test body e)) ())))
(def while (vau (ops e)
  (if ($k-consp ops) () ($k-fail 'arity-error "while requires a condition and a body"))
  ($k-while (car ops) (cons 'progn (cdr ops)) e)))
;; LAST is the last value to which STEP can be added without overflow. The loop
;; ends there, as in the reference, and sets no flag.
(def $k-for (lambda (var i end step last body e)
  (if (if (< 0 step) (> i end) (< i end)) ()
      (progn
        (if ($k-dynamic-p var)
            ($k-eval (list 'setq var i) e)
            (environment-define var i e))
        (if (cdr body) ($k-eval body ($pay-as 'parts e)) ($charge 1))
        (if (if (< 0 step) (> i last) (< i last)) ()
            ($k-for var (+ i step) end step last body e))))))
(def $k-for-int (lambda (x who)
  (if ($k-int-p x) x
      ($k-fail 'type-error (concat "for " who " must be an integer, got " (prin1-to-string x))))))
(def $k-for-spec (lambda (ops)
  (if ($k-consp ops) ()
      ($k-fail 'arity-error "for requires a spec list (var start end [step]) and a body"))
  (let ((spec (car ops)))
    ($k-proper "FOR spec" spec)
    (if ($k-memq ($k-len spec 0) '(3 4)) ()
        ($k-fail () "for spec must be (var start end [step])"))
    (if (symbolp (car spec)) ()
        ($k-fail 'type-error "for loop variable must be a symbol"))
    ($k-bindable "FOR" (car spec))
    spec)))
(def for (vau (ops e)
  (let* ((spec ($k-for-spec ops))
         (var (car spec))
         (start ($k-for-int ($k-eval (car (cdr spec)) ($pay-as 'program e)) "start"))
         (end ($k-for-int ($k-eval (car (cdr (cdr spec))) ($pay-as 'program e)) "end"))
         (step (if (cdr (cdr (cdr spec)))
                   ($k-for-int ($k-eval (car (cdr (cdr (cdr spec)))) ($pay-as 'program e)) "step")
                   1))
         (last (cond ((eq step 0) ($k-fail 'range-error "for step must be non-zero"))
                     ((< 0 step) (- 9223372036854775807 step))
                     (t (- -9223372036854775808 step))))
         (body (cons 'progn (cdr ops))))
    (if ($k-dynamic-p var)
        ;; A let of var, translated now, is the dynamic binding.
        ($k-eval (list 'let (list (list var start))
                    (list $k-for (list 'quote var) start end step last
                          (list 'quote body) (list 'the-environment)))
              e)
        ($k-for var start end step last body (make-environment e))))))

(def block (vau (ops e)
  (catch (list '$k-block (car ops)) ($k-eval (cons 'progn (cdr ops)) ($pay-as 'parts e)))))
(def return-from (vau (ops e)
  (throw (list '$k-block (car ops)) ($k-eval (car (cdr ops)) ($pay-as 'program e)))))
(def return (vau (ops e) (throw '$k-return ($k-eval (car ops) ($pay-as 'program e)))))
(def go (vau (ops e) (throw '$k-go (list (car ops)))))
(def $k-label (lambda (label body)
  (if ($k-null body)
      ($k-fail () (concat "GO: label not found in PROG: " (prin1-to-string label)))
      (if (eq label (car body)) body ($k-label label (cdr body))))))
(def $k-prog (lambda (items body e)
  (if ($k-null items) ()
      (if (symbolp (car items)) ($k-prog (cdr items) body e)
          (let ((jump (catch '$k-go (progn ($k-eval (car items) ($pay-as 'program e)) ()))))
            ($k-prog (if jump ($k-label (car jump) body) (cdr items)) body e))))))
(def $k-prog-vars (lambda (vars)
  (mapcar (lambda (v)
            (if (symbolp v) (progn ($k-bindable "PROG" v) (list v ()))
                ($k-fail () "PROG variable list must contain only symbols")))
          vars)))
(def $k-run-prog (lambda (body frame)
  (catch '$k-return ($k-prog body body frame))))
(def prog (vau (ops e)
  (if ($k-any-dynamic-p (car ops))
      ;; A let of the variables, translated now, binds the dynamic ones.
      (progn
        ($charge (/ ($k-len (car ops) 0) 8))
        ($k-eval (list 'let ($k-prog-vars (car ops))
                    (list $k-run-prog (list 'quote (cdr ops)) (list 'the-environment)))
              e))
      (let ((frame (make-environment e)))
        (mapcar (lambda (v) (environment-define (car v) () frame))
                ($k-prog-vars (car ops)))
        ($charge (/ ($k-len (car ops) 0) 8))
        ($k-run-prog (cdr ops) frame)))))
(def errorset (vau (ops e)
  (let ((form ($k-eval (car ops) ($pay-as 'program e))))
    (handler-case (list ($k-expand-new form e)) (error (c) ())))))
(def label (vau (ops e)
  (if (symbolp (car ops)) () ($k-fail 'type-error "LABEL name must be a symbol"))
  ($k-bindable "LABEL" (car ops))
  (let ((frame (make-environment e)))
    (environment-define (car ops) ($k-eval (car (cdr ops)) ($pay-as 'program frame)) frame)
    ($k-eval (car ops) frame))))

;;; Numbers

(def $k-number! (lambda (p who kind x)
  (if (p x) x ($k-fail 'type-error (concat who ": expected " kind ", got " (prin1-to-string x))))))
(def 1+ (lambda (x) (+ ($k-number! numberp "ADD1" "a number" x) 1)))
(def 1- (lambda (x) (- ($k-number! numberp "SUB1" "a number" x) 1)))
(def zerop (lambda (x) (= ($k-number! fixp "ZEROP" "a number" x) 0)))
(def plusp (lambda (x) (< 0 ($k-number! numberp "PLUSP" "a number" x))))
(def signum (lambda (x)
  (let ((s (if (< ($k-number! numberp "SIGNUM" "a number" x) 0) -1 (if (= x 0) 0 1))))
    (if (floatp x)
        (if (= x x) (if (float32p x) (float32 s) (* s 1.0)) x)
        (if ($k-int-p x) s (+ (- x x) s))))))
(def evenp (lambda (n) (= (logand ($k-number! fixp "EVENP" "an integer" n) 1) 0)))
(def oddp (lambda (n) (= (logand ($k-number! fixp "ODDP" "an integer" n) 1) 1)))
(def quotient /)
(def plus +)
(def times *)
(def difference -)
(def lessp <)
(def greaterp >)
(def equal-number =)
(def add1 1+)
(def sub1 1-)
;; As ASH, but a plain integer shifted by 64 places or more is an overflow, also when
;; no bit is lost.
(def leftshift (lambda (n k)
  (if (if (fixp n) ($k-int-p k) ())
      (progn
        (if (if ($k-int-p n) (if (< -64 k) (not (< k 64)) t) ()) (set-flag 'overflow) ())
        (ash n k))
      ($k-fail 'type-error
        (concat (if (if (fixp n) (not ($k-int-p n)) ())
                    "LEFTSHIFT: expected an integer and a plain integer count, got "
                    "LEFTSHIFT: expected integer arguments, got ")
                (prin1-to-string n) " and " (prin1-to-string k))))))
;; TO-U8 and its like, of Core's one conversion.
(def to-s8 (lambda xs ($int-convert 'to 's8 xs)))
(def to-u8 (lambda xs ($int-convert 'to 'u8 xs)))
(def to-s16 (lambda xs ($int-convert 'to 's16 xs)))
(def to-u16 (lambda xs ($int-convert 'to 'u16 xs)))
(def to-s32 (lambda xs ($int-convert 'to 's32 xs)))
(def to-u32 (lambda xs ($int-convert 'to 'u32 xs)))
(def to-s64 (lambda xs ($int-convert 'to 's64 xs)))
(def to-u64 (lambda xs ($int-convert 'to 'u64 xs)))
(def wrap-s8 (lambda xs ($int-convert 'wrap 's8 xs)))
(def wrap-u8 (lambda xs ($int-convert 'wrap 'u8 xs)))
(def wrap-s16 (lambda xs ($int-convert 'wrap 's16 xs)))
(def wrap-u16 (lambda xs ($int-convert 'wrap 'u16 xs)))
(def wrap-s32 (lambda xs ($int-convert 'wrap 's32 xs)))
(def wrap-u32 (lambda xs ($int-convert 'wrap 'u32 xs)))
(def wrap-s64 (lambda xs ($int-convert 'wrap 's64 xs)))
(def wrap-u64 (lambda xs ($int-convert 'wrap 'u64 xs)))
(def saturate-s8 (lambda xs ($int-convert 'saturate 's8 xs)))
(def saturate-u8 (lambda xs ($int-convert 'saturate 'u8 xs)))
(def saturate-s16 (lambda xs ($int-convert 'saturate 's16 xs)))
(def saturate-u16 (lambda xs ($int-convert 'saturate 'u16 xs)))
(def saturate-s32 (lambda xs ($int-convert 'saturate 's32 xs)))
(def saturate-u32 (lambda xs ($int-convert 'saturate 'u32 xs)))
(def saturate-s64 (lambda xs ($int-convert 'saturate 's64 xs)))
(def saturate-u64 (lambda xs ($int-convert 'saturate 'u64 xs)))
(def $k-gcd2 (lambda (a b) (if (eq b 0) (if (< a 0) (- 0 a) a) ($k-gcd2 b (remainder a b)))))
(def $k-gcd (lambda (xs acc)
  (if ($k-null xs) acc
      (if ($k-int-p (car xs)) ($k-gcd (cdr xs) ($k-gcd2 acc (car xs)))
          ($k-fail 'type-error (concat "GCD: expected integers, got " (prin1-to-string (car xs))))))))
(def gcd (lambda xs ($k-gcd xs 0)))
(def $k-lcm (lambda (xs acc)
  (if ($k-null xs) acc
      (if ($k-int-p (car xs))
          ($k-lcm (cdr xs)
            (let ((g ($k-gcd2 acc (car xs))))
              (if (eq g 0) 0
                  (let ((m (* (/ acc g) (car xs)))) (if (< m 0) (- 0 m) m)))))
          ($k-fail 'type-error (concat "LCM: expected integers, got " (prin1-to-string (car xs))))))))
(def lcm (lambda xs ($k-lcm xs 1)))
;; Newton's iteration from above, on integers; n + 1 may not fit, n / 2 + 1 does.
(def $k-isqrt (lambda (n r)
  (let ((q (/ (+ r (/ n r)) 2))) (if (< q r) ($k-isqrt n q) r))))
(def isqrt (lambda (n)
  (if (< ($k-number! $k-int-p "ISQRT" "an integer" n) 0)
      ($k-fail ($k-number-class n) (concat "ISQRT: expected a non-negative integer, got " (prin1-to-string n)))
      (if (< n 2) n ($k-isqrt n (+ (/ (if (< n 4000000000000000000) n 4000000000000000000) 2) 1))))))

;; SplitMix64, as the reference; wrapping here is not an overflow of the
;; program, so the flag is put back.
(def $k-seed 1)
(def random-seed! (lambda (n)
  (setq $k-seed (logior ($k-number! $k-int-p "RANDOM-SEED!" "an integer" n) 1))
  n))
(def $k-shr (lambda (z k) (logand (ash z (- 0 k)) (- (ash 1 (- 64 k)) 1))))
(def $k-random (lambda ()
  (let ((flagged (flag-set-p 'overflow)))
    (setq $k-seed (+ $k-seed -7046029254386353131))
    (let* ((a (* (logxor $k-seed ($k-shr $k-seed 30)) -4658895280553007687))
           (b (* (logxor a ($k-shr a 27)) -7723592293110705685)))
      (if flagged () (clear-flag 'overflow))
      (logxor b ($k-shr b 31))))))
;; The remainder of an unsigned 64-bit word.
(def random (lambda (n)
  (if (if ($k-int-p n) (> n 0) ())
      (let ((z ($k-random)))
        (mod (+ (* 2 (mod ($k-shr z 1) n)) (logand z 1)) n))
      ($k-fail ($k-number-class n) (concat "RANDOM: expected a" (if ($k-int-p n) " positive" "n") " integer, got "
                     (prin1-to-string n))))))

;; A float operand makes an operation a float one (Core).
(def floor (lambda (x) ($round 'floor x)))
(def ceiling (lambda (x) ($round 'ceiling x)))
(def round (lambda (x) ($round 'round x)))
(def truncate (lambda (x) ($round 'truncate x)))
(def $k-power (lambda (b n r)
  (let ((r (if (eq (logand n 1) 1) (* r b) r)) (n (/ n 2)))
    (if (eq n 0) r ($k-power (* b b) n r)))))
;; An integer power that does not fit is an error; its wrapping sets no flag.
(def $k-int-power (lambda (b n)
  (let ((flagged (flag-set-p 'overflow)))
    (clear-flag 'overflow)
    (let* ((r ($k-power b n 1)) (bad (flag-set-p 'overflow)))
      (if flagged (set-flag 'overflow) (clear-flag 'overflow))
      (if bad ($k-fail 'arithmetic-error "exponentiation overflow") r)))))
;; Repeated squaring while the exponent is a 32-bit one; past that the
;; reference takes the C library's power of the magnitude and the sign by parity.
(def $k-float-power (lambda (b n)
  (if (if (< n -2147483648) t (< 2147483647 n))
      (let* ((negative ($atom-equal (substring (prin1-to-string b) 0 1) "-"))
             (m ($libm 'expt (if negative (* -1.0 b) b) (* 1.0 n))))
        (if (if negative (eq (logand n 1) 1) ()) (* -1.0 m) m))
      (if (< n 0) (/ 1.0 ($k-power b (- 0 n) 1.0)) ($k-power b n 1.0)))))
(def $k-expt (lambda (b n)
    (if (if ($k-real-p b) ($k-real-p n) ())
        (if (floatp n)
            ($libm 'expt (* 1.0 b) n)
            (if (if ($k-int-p b) (not (< n 0)) ())
                (if (< 4294967295 n) ($k-fail 'arithmetic-error "exponent too large") ($k-int-power b n))
                ($k-float-power (* 1.0 b) n)))
        ($k-fail 'type-error (concat "EXPT: expected numbers, got " (prin1-to-string b) " and "
                       (prin1-to-string n))))))
;; A float32 operand, with no float64 one, is computed in float64 and rounded
;; once.
(def $k-single-p (lambda (xs)
  (if (null xs) ()
      (if (eq ($kind-of (car xs)) 'float) ()
          (if (float32p (car xs)) (not ($k-memq 'float (mapcar $kind-of xs)))
              ($k-single-p (cdr xs)))))))
(def $k-widen (lambda (x) (if (float32p x) (float x) x)))
(def expt (lambda args
  (if (eq ($k-len args 0) 2) () ($k-fail 'arity-error "expt requires 2 args"))
  (let ((b (car args)) (n (car (cdr args))))
    (if (if ($k-real-p b) ($k-real-p n) ())
        (if ($k-single-p args)
            (float32 ($k-expt ($k-widen b) ($k-widen n)))
            ($k-expt ($k-widen b) ($k-widen n)))
        ($k-expt b n)))))

;;; Symbols

(def set (lambda (s v)
  (if (symbolp s) (progn ($k-bindable "SET" s) (environment-define s v $k-global) v)
      ($k-fail 'type-error (concat "SET: first argument must be a symbol, got " (prin1-to-string s))))))
(def boundp (lambda (s)
  (if (symbolp s)
      (handler-case (progn (environment-lookup s $k-global) t) (error (c) ()))
      ($k-fail 'type-error (concat "BOUNDP: expected a symbol, got " (prin1-to-string s))))))
(def $k-plists (make-hash-table))
(def $k-plist (lambda (who s)
  (if (symbolp s)
      (let ((p (gethash $k-plists s)))
        (if p p
            (let ((new (make-hash-table)))
              (sethash $k-plists s new)
              new)))
      ($k-fail 'type-error (concat who ": expected a symbol as its first argument, got " (prin1-to-string s))))))
;; Does the clause head HEAD, a symbol, of a HANDLER-CASE match the condition C? The
;; evaluator asks for each head that does not match everything (KERNEL.md Part
;; VIII): a class, the type of a record, or a protocol with an instance for C. An error
;; while the library looks for the instance is no match.
(def $k-error-class error-class)
(def $k-record-brand record-brand)
(def $k-clause-p (lambda (head c)
  (if (if (eq head ($k-error-class c)) t (eq head ($k-record-brand c))) t
      (let ((plist (gethash $k-plists head)))
        (if (if plist (eq (gethash plist "condense.kind") 'protocol) ())
            (if (boundp '$condition-implements-p)
                (handler-case (if ($condition-implements-p c head) t ()) (error (e) ()))
                ())
            ())))))
(def $k-indicator (lambda (who x)
  (if (stringp x) x
      (if (symbolp x) (princ-to-string x)
          ($k-fail 'type-error (concat who ": expected a symbol or string as its second argument, got "
                         (prin1-to-string x)))))))
(def putp (lambda (s key v)
  (progn (sethash ($k-plist "PUT-P" s) ($k-indicator "PUT-P" key) v) t)))
(def getp (lambda (s key) (gethash ($k-plist "GET-P" s) ($k-indicator "GET-P" key))))
(def remprop (lambda (s key)
  (let* ((p ($k-plist "REMPROP" s)) (key ($k-indicator "REMPROP" key)) (old (gethash p key)))
    (remhash p key)
    old)))
(def get (lambda (s key) (getp s key)))
(def put putp)
(def deflist (lambda (pairs key)
  ($k-indicator "DEFLIST" key)
  (if ($k-consp pairs)
      (progn
        (if ($k-consp (car pairs))
            (if (symbolp (car (car pairs)))
                (if ($k-consp (cdr (car pairs))) (putp (car (car pairs)) key (car (cdr (car pairs)))) ())
                ())
            ())
        (deflist (cdr pairs) key))
      t)))
;; The DEF of programs: its operands are checked, and it keeps a docstring.
;; skin/expand.lisp binds DEF to it, once the Skin is complete: what it defines
;; is a program's, which pays for its steps (docs/fuel.md).
(def $k-def (vau (ops e)
  (let ((name (if ($k-consp ops) (car ops) ())) (n ($k-len ops 0)))
    (if (if (< n 2) t (< 3 n)) ($k-fail 'arity-error "def takes two or three arguments") ())
    (if (symbolp name) () ($k-fail 'type-error "def requires a symbol as its first argument"))
    (if (eq name 't) ($k-fail () "DEF: cannot rebind the constant T") ())
    (if ($atom-equal (substring (princ-to-string name) 0 1) ":")
        ($k-fail () (concat "DEF: cannot bind the keyword " (princ-to-string name))) ())
    (let ((value ($k-eval (car (cdr ops)) ($pay-as 'program e))) (doc (if (eq n 3) (car (cdr (cdr ops))) ())))
      (if (eq n 3)
          (if (stringp doc) (putp name "docstring" doc) ($k-fail 'type-error "docstring must be a string"))
          ())
      (environment-define name value e)))))

(def $k-gensyms 0)
(def $k-pad (lambda (s) (if (< (string-length* s) 4) ($k-pad (concat "0" s)) s)))
; The name has the mark of an uninterned symbol (gensymMark, Printer.lean).
(def gensym (lambda ()
  (let ((n $k-gensyms))
    (setq $k-gensyms (+ n 1))
    ($intern-exact (concat "gensym G" ($k-pad (princ-to-string n)))))))

;;; Strings.

(def char-code (lambda (c)
  (if (charp c) (+ c 0)
      (let ((codes (string->codes ($k-string! "CHAR-CODE" c))))
        (if ($k-null codes) ($k-fail 'type-error "CHAR-CODE: expected a non-empty string, got \"\"")
            (car codes))))))
(def code-char (lambda (n)
  (if (if ($k-int-p n) (not (< n 0)) ())
      (if (if (< n 55296) t (if (< 57343 n) (< n 1114112) ())) (codes->string (list n))
          ($k-fail 'range-error (concat "code-char: " (princ-to-string n) " is not a valid code point")))
      ($k-fail ($k-number-class n) (concat "CODE-CHAR: expected a non-negative integer, got " (prin1-to-string n))))))
;; A float with no fraction has no point here: "3".
(def number->string (lambda (x)
  (if (numberp x)
      (let* ((s (princ-to-string x)) (n (- (string-length* s) 2)))
        (if (floatp x) (if ($atom-equal (substring s n) ".0") (substring s 0 n) s) s))
      ($k-fail 'type-error (concat "NUMBER->STRING: expected a number, got " (prin1-to-string x))))))
(def string->list* (lambda (s)
  (mapcar code-char (string->codes ($k-string! "STRING->LIST*" s)))))
(def $k-join (lambda (sep xs)
  (if ($k-null xs) ()
      (progn
        (if (stringp (car xs)) ()
            ($k-fail 'type-error (concat "STRING-JOIN*: expected a list of strings, got element "
                           (prin1-to-string (car xs)))))
        (if ($k-null (cdr xs)) xs
            (cons (car xs) (cons sep ($k-join sep (cdr xs)))))))))
(def string-join* (lambda (xs sep) (apply concat ($k-join sep xs))))
;; Over code points: a substring of the whole for each position would make
;; splitting quadratic. $K-STRIP is the list of what follows SEP in CS, or ().
(def $k-strip (lambda (cs sep)
  (if ($k-null sep) (list cs)
      (if ($k-null cs) ()
          (if (eq (car cs) (car sep)) ($k-strip (cdr cs) (cdr sep)) ())))))
(def $k-split (lambda (cs sep piece acc)
  (if ($k-null cs) ($k-rev (cons (codes->string ($k-rev piece ())) acc) ())
      (let ((after ($k-strip cs sep)))
        (if after
            ($k-split (car after) sep () (cons (codes->string ($k-rev piece ())) acc))
            ($k-split (cdr cs) sep (cons (car cs) piece) acc))))))
(def string-split* (lambda (s sep)
  (if (eq 0 (string-length* sep)) (list s)
      ($k-split (string->codes s) (string->codes sep) () ()))))
;; Letters are ASCII (the reference maps all of Unicode).
(def $k-upper-p (lambda (c) (if (< 64 c) (< c 91) ())))
(def $k-lower-p (lambda (c) (if (< 96 c) (< c 123) ())))
(def $k-code (lambda (c name)
  (if ($k-int-p c) c
      ($k-fail 'type-error (concat name ": expected an integer code point, got " (prin1-to-string c))))))
(def char-numeric-p* (lambda (c) (if (< 47 ($k-code c "CHAR-NUMERIC-P*")) (< c 58) ())))
(def char-uppercase-p* (lambda (c) ($k-upper-p ($k-code c "CHAR-UPPERCASE-P*"))))
(def char-lowercase-p* (lambda (c) ($k-lower-p ($k-code c "CHAR-LOWERCASE-P*"))))
(def char-alphabetic-p* (lambda (c)
  (if ($k-upper-p ($k-code c "CHAR-ALPHABETIC-P*")) t ($k-lower-p c))))
(def $k-map-codes (lambda (f s) (codes->string (mapcar f (string->codes s)))))
(def string-downcase* (lambda (s)
  ($k-map-codes (lambda (c) (if ($k-upper-p c) (+ c 32) c)) s)))
(def string-upcase* (lambda (s)
  ($k-map-codes (lambda (c) (if ($k-lower-p c) (- c 32) c)) s)))
(def string-casefold* string-downcase*)

;;; Output

(def princ (lambda (x) (progn ($write-string (princ-to-string x)) x)))
(def prin1 (lambda (x) (progn ($write-string (prin1-to-string x)) x)))
(def spaces (lambda (n)
  (if (< 0 ($k-number! $k-int-p "SPACES" "a number" n)) (progn ($write-string " ") (spaces (- n 1))) ())))
(def terpri (lambda () ($write-string "\n")))
(def print (lambda xs (progn (mapcar prin1 xs) (terpri))))

;;; Arrays

(def make-array array)
(def aref fetch)
(def aset store)
(def $k-array->list (lambda (a i acc)
  (if (< i 0) acc ($k-array->list a (- i 1) (cons (fetch a i) acc)))))
(def $array->list (lambda (a) ($k-array->list a (- (array-length* a) 1) ())))
(def $k-fill (lambda (a i xs)
  (if ($k-null xs) a (progn (store a i (car xs)) ($k-fill a (+ i 1) (cdr xs))))))
(def $list->array (lambda (xs) ($k-fill (array ($k-len xs 0)) 0 xs)))

;;; Records: the brand names the fields; a value holds them in order.

(def $k-fields (make-hash-table))
(def $k-head (lambda (head) (if ($k-consp head) (car head) head)))
(def record-declare (lambda (head specs)
  (progn (sethash $k-fields ($k-head head) (mapcar car specs)) ($k-head head))))
;; The position of a field, or an error in the name of the caller.
(def $k-field (lambda (who r field)
  (if (record-brand r)
      ($k-position who r field (gethash $k-fields (record-brand r)) 0)
      ($k-fail 'type-error (concat (string-upcase* who) ": not a record value, got " (prin1-to-string r))))))
(def $k-position (lambda (who r field names i)
  (if ($k-null names)
      ($k-fail () (concat who ": record " (princ-to-string (record-brand r)) " has no field "
                     (string-downcase* (princ-to-string field))))
      (if (eq (car names) field) i ($k-position who r field (cdr names) (+ i 1))))))
(def record-ref (lambda (r field)
  ($k-nth ($k-field "record-ref" r field) (record-fields r))))
(def record-with (lambda (r field v)
  (let ((i ($k-field "record-with" r field)) (vals (record-fields r)))
    (apply $record-new
      (cons (record-brand r)
            ($k-append2 ($k-take i vals) (cons v ($k-drop (+ i 1) vals))))))))
(def record-new (lambda (brand . vals) (apply $record-new (cons brand vals))))
;; A record whose fields all have native types is typed: its constructor
;; checks and converts, and its accessors do so for the whole record, as the
;; compiled ones of the reference do (RECORD-WITH stores what it is given).
(def $k-as (lambda (type) ($k-as-or type $k-fail)))
;; FAIL gets the class and the text of an error.
(def $k-as-or (lambda (type fail)
  (if (if (eq type 'int64) t (eq type 's64))
      (lambda (x) (if ($k-int-p x) x (fail 'type-error (concat "expected int64 argument, got " (prin1-to-string x)))))
  (if (eq type 'float64)
      (lambda (x)
        (if (if ($k-real-p x) (not (float32p x)) ()) (float x)
            (fail 'type-error (concat "expected float64 argument, got " (prin1-to-string x)))))
  (if (eq type 'float32)
      (lambda (x)
        (if (float32p x) x
            (fail 'type-error (concat "expected float32 argument, got " (prin1-to-string x)))))
  (if ($k-width-p type)
      (lambda (x)
        (if (eq ($kind-of x) type) x
            (fail 'type-error (concat "expected " (string-downcase* (princ-to-string type))
                                         " argument, got " (prin1-to-string x)))))
  (if (eq type 'bool) (lambda (x) (if x t ()))
  (if (eq type 'char)
      (lambda (x)
        (if (charp x) x
            (if ($k-int-p x)
                (if (if (< x 0) t (< 255 x))
                    (fail 'range-error (concat "char argument: " (prin1-to-string x) " out of range 0-255"))
                    (make-char x))
                (fail 'type-error (concat "expected char argument, got " (prin1-to-string x))))))
  (if (if ($k-consp type) (eq (car type) 'array) ())
      (lambda (x)
        ($k-as-array (car (cdr type)) x fail))
      (lambda (x) x))))))))))
;; A type with S64 and BYTE by their other names.
(def $k-type-name (lambda (type)
  (cond ((eq type 's64) 'int64)
        ((eq type 'byte) 'char)
        ((if ($k-consp type) (eq (car type) 'array) ())
         (list 'array ($k-type-name (car (cdr type)))))
        (t type))))
;; An array of characters is kept as a string, as in the reference.
(def $k-as-array (lambda (elem x fail)
  (let* ((elem ($k-type-name elem))
         (name (string-downcase* (princ-to-string elem)))
         (chars (eq elem 'char)))
    (cond ((if chars (stringp x) ()) x)
          ((if (typed-array-p x) (not ($atom-equal ($k-elem-type x) name)) ())
           (fail 'type-error (concat "expected array of " name ", got typed array of " ($k-elem-type x))))
          ((arrayp x)
           (let ((xs ($list->array ($k-as-elems elem name ($array->list x) 0 fail))))
             (if chars (utf8->string-lossy* xs) xs)))
          (t (fail 'type-error (concat "expected array argument, got " (prin1-to-string x))))))))
(def $k-as-elems (lambda (elem name xs i fail)
  (if ($k-null xs) ()
      (let ((complain (lambda (text) (fail 'type-error (concat "expected (array " name ") argument, " text)))))
        (cons
          (if (if ($k-null (car xs)) (if ($k-width-p elem) t ($k-memq elem '(int64 float64 float32 char))) ())
              (complain (concat "but element " (princ-to-string i)
                " is () -- an uninitialized (make-array n) slot. Build the array with (typed-array n '"
                name "), which is zero-filled, or store every element before the call"))
              (($k-as-or elem (lambda (class text)
                 (complain (concat "element " (princ-to-string i) ": " text))))
               (car xs)))
          ($k-as-elems elem name (cdr xs) (+ i 1) fail))))))
;; DEFSTRUCT-TYPED is in skin/prices.lisp.

;;; What the library asks of a host about its compiler: there is none here.

(def jit-optimize (vau (ops e) (car ops)))
(def compiled-p (lambda (s) ()))
(def see-type (lambda (s) (list 'unknown)))
;; SEE-SOURCE is in skin/parity.lisp.
;; CHECK-TYPE is in skin/prices.lisp.
;; Core answers for any name; these are the ones that exist.
(def $k-capabilities
  '(read-fs create-fs temp-fs shell io net-dns net-connect net-listen
    os-env os-env-write os-process os-signal))
(def $k-allowed-p feature-enabled-p)
(def feature-enabled-p (lambda (name)
  (if ($k-allowed-p name) ($k-memq (intern name) $k-capabilities) ())))
;;; Capabilities. Core's FENCE takes a quoted list of names; a computed list
;;; is evaluated here and then quoted.

(def $k-capability-names (lambda (names)
  (if ($k-null names) ()
      (if ($k-consp names)
          (if (symbolp (car names)) ($k-capability-names (cdr names))
              ($k-fail 'type-error (concat "with-capabilities: capabilities must be symbols, got "
                             (prin1-to-string (car names)))))
          ($k-fail 'type-error "with-capabilities: capability list must be a proper list")))))
(def with-capabilities (vau (ops e)
  (let ((names ($k-eval (car ops) ($pay-as 'program e))))
    ($k-capability-names names)
    ($k-eval (list 'with-capabilities (list 'quote names)
                   (list $k-parts (list 'quote (cdr ops)) (list 'quote e)))
             e))))
;; Evaluate FORMS in order in E, for a program.
(def $k-parts (lambda (forms e) ($k-eval (cons 'progn forms) ($pay-as 'parts e))))

;;; Files, standard input and the clock belong to the host (lean/Main.lean).
;;; A request is left in the mailbox $HOST and the throw of $K-HOST hands it to
;;; the runner, which puts (ok . value) or (err . message) in its place and lets
;;; the throw return. An embedded library file is a request of its own, which
;;; needs no capability.
;;;
;;; A program must not reach the mailbox or get round a capability check, so
;;; the functions below take all they use as arguments of one lambda, out of
;;; reach of a redefinition, and the runner removes the global binding of the
;;; mailbox before a program runs.

(def $host (make-hash-table))
(def $k-host-functions
  ((lambda (mailbox allowed gethash sethash list car cdr stringp $k-null eq
            error concat show parse)
     ((lambda (ask)
        ((lambda (answer readable writable path-arg)
           (list
             ;; file-exists-p
             (lambda (path)
               (readable)
               (path-arg path "FILE-EXISTS-P")
               (answer "file-exists-p: " (ask 'exists path "")))
             ;; read-file
             (lambda (path)
               (readable)
               (path-arg path "READ-FILE")
               (answer (concat "read-file: cannot read " path ": ")
                       (ask 'read path "")))
             ;; $k-library-file
             (lambda (file)
               (answer "require: " (ask 'library file "")))
             ;; write-file
             (lambda (path text)
               (writable)
               (path-arg path "WRITE-FILE")
               (if (stringp text) t
                   ($k-fail 'type-error (concat "WRITE-FILE: content must be a string, got "
                                  (show text))))
               (answer "write-file: " (ask 'write path text)))
             ;; directory-p
             (lambda (path)
               (readable)
               (path-arg path "DIRECTORY-P")
               (answer "directory-p: " (ask 'directory-p path "")))
             ;; directory-files
             (lambda (path)
               (readable)
               (path-arg path "DIRECTORY-FILES")
               (answer "directory-files: " (ask 'list path "")))
             ;; create-directory
             (lambda (path)
               (writable)
               (path-arg path "CREATE-DIRECTORY")
               (answer "create-directory: " (ask 'mkdir path "")))
             ;; delete-file
             (lambda (path)
               (writable)
               (path-arg path "DELETE-FILE")
               (answer "delete-file: " (ask 'delete path "")))
             ;; monotonic-micros
             (lambda args
               (if ($k-null args) ()
                   ($k-fail 'arity-error "monotonic-micros takes no arguments"))
               (answer "monotonic-micros: " (ask 'clock "" "")))
             ;; read
             (lambda args
               (if (allowed "IO") ()
                   ($k-fail 'capability-denied "IO capability is not enabled (grant it via --capability IO or the host API)"))
               (if ($k-null args) () ($k-fail 'arity-error "read takes no arguments"))
               (parse (answer "Failed to read input: " (ask 'line "" ""))))))
         (lambda (context reply)
           (if (eq (car reply) 'ok) (cdr reply)
               ($k-fail () (concat context (cdr reply)))))
         (lambda ()
           (if (allowed "READ-FS") t
               ($k-fail 'capability-denied "READ-FS capability is not enabled (grant it via --capability READ-FS or the host API)")))
         (lambda ()
           (if (allowed "CREATE-FS") t
               ($k-fail 'capability-denied "CREATE-FS capability is not enabled (grant it via --capability CREATE-FS or the host API)")))
         (lambda (path name)
           (if (stringp path) t
               ($k-fail 'type-error (concat name ": path must be a string, got "
                              (show path)))))))
      (lambda (kind path text)
        (sethash mailbox 0 (list 'wanted kind path text))
        (throw '$k-host ())
        (gethash mailbox 0))))
   $host $k-allowed-p gethash sethash list car cdr stringp $k-null eq error concat prin1-to-string
   ;; The datum that READ takes from a line.
   ((lambda (read-datum message error concat)
      (lambda (text)
        (handler-case (read-datum text)
          (error (c) ($k-fail () (concat "Failed to parse input: " (message c)))))))
    read-from-string error-message error concat)))
(def file-exists-p (car $k-host-functions))
(def read-file (car (cdr $k-host-functions)))
(def $k-library-file (car (cdr (cdr $k-host-functions))))
(def write-file (car (cdr (cdr (cdr $k-host-functions)))))
(def directory-p (car (cdr (cdr (cdr (cdr $k-host-functions))))))
(def directory-files (car (cdr (cdr (cdr (cdr (cdr $k-host-functions)))))))
(def create-directory (car (cdr (cdr (cdr (cdr (cdr (cdr $k-host-functions))))))))
(def delete-file (car (cdr (cdr (cdr (cdr (cdr (cdr (cdr $k-host-functions)))))))))
(def monotonic-micros (car (cdr (cdr (cdr (cdr (cdr (cdr (cdr (cdr $k-host-functions))))))))))
(def read (car (cdr (cdr (cdr (cdr (cdr (cdr (cdr (cdr (cdr $k-host-functions)))))))))))
(def read-string (lambda (s)
  (if (stringp s) ($read-all s)
      ($k-fail 'type-error (concat "read-string requires a string, got " (prin1-to-string s))))))

;;; The host's features (#1049). The reader that reads this file holds the
;;; list and drops each name that is not in it. Every name hostFeatures
;;; (lean/Lamedh/Skin/Reader.lean) can have is here, in order.

(def $k-features
  '(#+aarch64 aarch64 #+freebsd freebsd #+lamedh lamedh #+lean lean
    #+linux linux #+macos macos #+reader-block-comments reader-block-comments
    #+reader-floats reader-floats #+reader-radix reader-radix
    #+riscv64 riscv64 #+unix unix #+windows windows #+x86-64 x86-64))
(def host-features (lambda () $k-features))

;;; The arguments of the script, which the runner sets.

(def *argv* ())

;;; REQUIRE (lib/06-require.lisp) over the optional modules of src/lib.rs.
;;; conformance/ports/run-skin.py checks that this is OPTIONAL_MODULES.

(def $k-modules
  '(
    ("SHELL" . "07-shell.lisp")
    ("LISP15" . "09-lisp15.lisp")
    ("TESTING" . "10-testing.lisp")
    ("OPTIMIZER-VAU" . "11-optimizer-vau.lisp")
    ("CALL-GRAPH" . "19-call-graph.lisp")
    ("CONDENSATION" . "20-condensation.lisp")
    ("GUARD" . "22-guard.lisp")
    ("MATCH" . "23-match.lisp")
    ("RULES" . "24-rules.lisp")
    ("VARIANTS" . "25-variants.lisp")
    ("INSTRUMENT" . "26-instrument.lisp")
    ("MODULES" . "27-modules.lisp")
    ("TYPES" . "28-types.lisp")
    ("TEXT" . "30-text.lisp")
    ("PORTS" . "31-ports.lisp")
    ("BASE64" . "32-base64.lisp")
    ("HEX" . "33-hex.lisp")
    ("URL" . "34-url.lisp")
    ("JSON" . "35-json.lisp")
    ("MIME" . "36-mime.lisp")
    ("NET" . "37-net.lisp")
    ("TCP" . "38-tcp.lisp")
    ("UDP" . "39-udp.lisp")
    ("HTTP" . "40-http.lisp")
    ("OS" . "41-os.lisp")
    ("OS-LINUX" . "42-os-linux.lisp")
    ("TLS" . "43-tls.lisp")
    ("REGEX" . "44-regex.lisp")
    ("HASHTABLE" . "45-hashtable.lisp")
    ("DOC-RENDERER" . "97-doc-renderer.lisp")
    ("HELP-SYSTEM" . "98-help-system.lisp")
    ("HELP-DATA" . "99-help-data.lisp")
    ("TYPED-ISLAND" . "47-typed-island.lisp")
    ("ELABORATE" . "48-elaborate.lisp")
    ("HOST" . "49-host.lisp")))
(def $module-source-lookup (lambda (name)
  (let ((entry (assoc name $k-modules)))
    (if entry
        (cons ($k-library-file (cdr entry)) "embedded")
        ()))))
(def $available-module-names (lambda ()
  '("BASE64" "CALL-GRAPH" "CONDENSATION" "DOC-RENDERER" "ELABORATE" "GUARD" "HASHTABLE" "HELP-DATA" "HELP-SYSTEM" "HEX" "HOST" "HTTP" "INSTRUMENT" "JSON" "LISP15" "MATCH" "MIME" "MODULES" "NET" "OPTIMIZER-VAU" "OS" "OS-LINUX" "PORTS" "REGEX" "RULES" "SHELL" "TCP" "TESTING" "TEXT" "TLS" "TYPED-ISLAND" "TYPES" "UDP" "URL" "VARIANTS")))
(def $module-search-paths (lambda () ()))
(def $k-load (lambda (forms)
  (if ($k-null forms) ()
      (progn ($k-top (car forms)) ($k-load (cdr forms))))))
(def $eval-module-source (lambda (name source) ($k-load ($read-all source))))

;;; (exit [n]) leaves the program: a throw that the runner takes, so unlike the
;;; reference it runs the cleanups of UNWIND-PROTECT on the way.

;;; Fenced code may not leave the program (#783). The check is captured, so a
;;; program that redefines $FENCED-P does not lift it.

(def exit ((lambda (fenced-p error)
  (lambda args
    (if (fenced-p)
        ($k-fail () "exit: not allowed inside a with-fuel or with-capabilities fence")
        (if (if ($k-null args) t (if ($k-null (cdr args)) ($k-int-p (car args)) ()))
            (throw '$k-exit (if ($k-null args) 0 (car args)))
            ($k-fail () "exit takes an optional integer exit code")))))
  $fenced-p error))

;;; Typed definitions define the untyped function, as the elaborator does
;;; (#906): there is no compiler here.

(def $k-untyped (lambda (params)
  (if ($k-consp params)
      (cons (if ($k-consp (car params)) (car (car params)) (car params))
            ($k-untyped (cdr params)))
      params)))
(def $k-defun-untyped (vau (ops e)
  (let ((name (if ($k-consp (car ops)) (car (car ops)) (car ops))))
    ;; The step of the call below is not in the price.
    ($charge (- ($size 'T (cons 'defun-typed ops)) 1))
    (let ((r ($k-expand-eval (cons 'defun (cons name (cons ($k-untyped (car (cdr ops))) (cdr (cdr ops))))) e)))
      (putp name "source-form" (cons 'defun-typed ops))
      r))))
(def defun-typed $k-defun-untyped)
