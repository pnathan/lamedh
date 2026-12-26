;;;; runtime.lisp -- environment, evaluator, and builtins for the SBCL port
;;;; of Lamedh.
;;;;
;;;; This is a from-scratch, standalone implementation: it does not embed or
;;;; call into the Rust `lamedh` crate. It is written to be *semantically*
;;;; conformant with the reference implementation (docs/lamedh-manual.md,
;;;; src/evaluator/*.rs) for the Lisp-1.5-plus-modern-extensions core: lexical
;;;; closures, macros, fexprs, Kernel-style vau operatives, dynamic (special)
;;;; variables, PROG/GO/RETURN, and the standard special-form set. See
;;;; sbcl/README.md for the precise scope and the deliberate deviations.

(in-package #:lamedh-rt)

;;; ============================================================================
;;; Environments
;;; ============================================================================
;;;
;;; A Lamedh environment is a chain of lexical frames terminating at a single
;;; root (global) frame. Non-dynamic bindings live in a frame's hash table
;;; (keyed by the LAMEDH symbol, EQ-compared -- symbols are interned once, so
;;; EQ is the right test and matches Lamedh's own EQ semantics for symbols).
;;; The root frame's "table" is unused; global bindings for non-dynamic
;;; symbols are also just written into a table -- the *global* table, kept
;;; distinct from SYMBOL-VALUE so that ordinary (non-DEFDYNAMIC) globals do
;;; not require every Lamedh symbol to be a CL special variable.
;;;
;;; A symbol marked dynamic via DEFDYNAMIC/DEFVAR is bound with CL's own
;;; PROGV, and read/written via SYMBOL-VALUE. This reuses SBCL's special
;;; variable machinery (shallow binding, correct unwind on non-local exit)
;;; instead of reimplementing it.

(defvar *world-owner* nil
  "NIL on the main thread. In a SPAWNed thread, a token unique to that
thread: every root environment made there (its snapshot, and any
MAKE-ENVIRONMENT world it creates) carries it as its OWNER, and SET
redirects a write aimed at any root this thread does not own to the
thread's own *GLOBAL-ENV* (issue #797).")

(defstruct (lenv (:constructor %make-lenv (parent rootp &aux (table (and rootp (make-hash-table :test 'eq)))
                                                            (owner (and rootp *world-owner*))
                                                            (made (if parent (lenv-made parent) 0)))))
  "A lexical frame. A root frame keeps its (large, global) namespace in
TABLE; every other frame keeps its (few) bindings in VARS, an alist of
(sym . val) -- allocating and probing a hash table per LET/lambda call
frame dominated array-heavy loops (#542)."
  (table nil :type (or null hash-table))
  (vars nil :type list)
  parent
  (rootp nil)
  (owner nil)
  ;; How many environments made by (MAKE-ENVIRONMENT parent) lie on the chain
  ;; from this frame up. A search for a variable pays for those it passes.
  (made 0 :type fixnum))

(defvar *dynamic-syms* (make-hash-table :test 'eq)
  "Process-wide: which Lamedh symbols are dynamic (DEFDYNAMIC/DEFVAR).
Deliberately not per-environment -- see MAKE-ENVIRONMENT's docstring below
on why dynamic-variable identity stays process-wide even across isolated
worlds. MARK-DYNAMIC mirrors each entry onto the symbol's own plist (see
DYNAMIC-SYM-P), which is what the evaluator's hot path reads.")
(defvar *global-env* (%make-lenv nil t)
  "The process's default global (root) environment -- what the CLI, REPL,
and bootstrap/test files use. MAKE-ENVIRONMENT (below) creates additional,
independent root environments; each is a genuine ROOT (its own TABLE is
its own global namespace), not a child of this one.")

(defun make-global-environment () *global-env*)

;;; Per-symbol flags the evaluator reads on every step -- "is this symbol
;;; dynamic?", "is it a special form, and whose handler?" -- live in SYMTABs:
;;; a fixed vector of buckets indexed by the symbol's own stable hash
;;; (SXHASH of a symbol is its precomputed name hash), each bucket a short
;;; (sym . value) alist. A probe is a few inline instructions; both an EQ
;;; hash table and CL:GET's out-of-line plist walk were measurable in LEVAL's
;;; profile (#542). Writers are rare (DEFDYNAMIC, special-form registration)
;;; and serialize on a lock; a reader sees either the old or the new bucket.

(defconstant +symtab-size+ 1024)

(deftype symtab () '(simple-vector 1024))

(defun make-symtab () (make-array +symtab-size+ :initial-element nil))

(defvar *symtab-lock* (sb-thread:make-mutex :name "lamedh symtab"))

(declaim (inline symtab-get))
(defun symtab-get (tab sym)
  (declare (type symtab tab) (symbol sym))
  (loop for cell in (svref tab (logand (sxhash sym) (1- +symtab-size+)))
        when (eq (car (the cons cell)) sym) return (cdr cell)))

(defun symtab-put (tab sym val)
  (declare (type symtab tab) (symbol sym))
  (sb-thread:with-mutex (*symtab-lock*)
    (let ((i (logand (sxhash sym) (1- +symtab-size+))))
      (setf (svref tab i)
            (acons sym val (remove sym (svref tab i) :key #'car :test #'eq)))))
  val)

(sb-ext:defglobal **dynamic-flags** (make-array +symtab-size+ :initial-element nil))

(declaim (inline dynamic-sym-p))
(defun dynamic-sym-p (sym)
  (symtab-get **dynamic-flags** sym))

(defun mark-dynamic (sym)
  (symtab-put **dynamic-flags** sym t)
  (setf (gethash sym *dynamic-syms*) t))

(define-condition lamedh-unbound-variable (error)
  ((name :initarg :name :reader lamedh-unbound-variable-name))
  (:report (lambda (c s) (format s "Unbound variable: ~A" (lamedh-unbound-variable-name c)))))

(declaim (inline frame-cell))
(defun frame-cell (sym e)
  "SYM's (sym . val) binding cell in non-root frame E, or NIL."
  (loop for cell in (lenv-vars e)
        when (eq (car (the cons cell)) sym) return cell))

(defun env-boundp (env sym)
  (if (dynamic-sym-p sym)
      (boundp sym)
      (loop for e = env then (lenv-parent e)
            while e
            do (if (lenv-rootp e)
                   (multiple-value-bind (v present) (gethash sym (lenv-table e))
                     (declare (ignore v))
                     (return-from env-boundp present))
                   (when (frame-cell sym e) (return-from env-boundp t)))
            finally (return nil))))

(defun env-resolve (env sym)
  "Resolve SYM's value starting from ENV -- a root frame's own TABLE slot
IS its global namespace, so this is one uniform frame walk with no
special-cased global storage. Signals LAMEDH-UNBOUND-VARIABLE if unbound."
  (if (dynamic-sym-p sym)
      (if (boundp sym)
          (symbol-value sym)
          (error 'lamedh-unbound-variable :name sym))
      (loop for e = env then (lenv-parent e)
            while e
            do (if (lenv-rootp e)
                   (multiple-value-bind (v present) (gethash sym (lenv-table e))
                     (when present (return v))
                     (unless (lenv-parent e)
                       (error 'lamedh-unbound-variable :name sym)))
                   (let ((cell (frame-cell sym e)))
                     (when cell (return (cdr cell)))))
            finally (error 'lamedh-unbound-variable :name sym))))

(defun env-set-local (env sym val)
  "Bind SYM to VAL in ENV's own frame -- for a root frame, that frame's
TABLE is its global namespace. Used by DEF, lambda/fexpr/macro/vau
parameter binding, and LET/LET* bindings for non-dynamic variables."
  (if (lenv-rootp env)
      (setf (gethash sym (lenv-table env)) val)
      (let ((cell (frame-cell sym env)))
        (if cell
            (setf (cdr cell) val)
            (progn (push (cons sym val) (lenv-vars env)) val)))))

(defun env-update (env sym val)
  "SETQ semantics: mutate the nearest existing binding for SYM, or create
one in the global table if none exists anywhere in the chain (matching the
reference implementation's SETQ, which is intentionally permissive)."
  (when (dynamic-sym-p sym)
    (return-from env-update (setf (symbol-value sym) val)))
  (loop for e = env then (lenv-parent e)
        while e
        do (if (lenv-rootp e)
               (return-from env-update (setf (gethash sym (lenv-table e)) val))
               (let ((cell (frame-cell sym e)))
                 (when cell (return-from env-update (setf (cdr cell) val))))))
  (env-set-local env sym val))

(defun env-root (env)
  "The root (global) frame of ENV's chain."
  (loop for e = env then (lenv-parent e)
        when (or (lenv-rootp e) (null (lenv-parent e))) return e))

(defun make-child-env (parent) (%make-lenv parent nil))

(defun charge-made-passed (env sym)
  "1 unit for each environment made by (MAKE-ENVIRONMENT parent) that a search
for SYM from ENV passes. A dynamic variable is not searched for."
  (unless (or (zerop (lenv-made env)) (dynamic-sym-p sym))
    (loop with made = (lenv-made env)
          for e = env then (lenv-parent e)
          while (and e (plusp (lenv-made e)))
          when (frame-cell sym e) return (charge-kernel-fuel-n (- made (lenv-made e)))
          finally (charge-kernel-fuel-n made))))

(defun make-fresh-root-env (&key (copy-from *global-env*) deep-for)
  "A genuinely independent root environment: its own TABLE (global
namespace), pre-populated with a snapshot of COPY-FROM's current bindings
(default: the process's default global environment, so a fresh world
starts with the full stdlib already loaded rather than a bare kernel --
see MAKE-ENVIRONMENT's docstring for why this differs from the reference
implementation's bare-kernel NEW_WITH_BUILTINS default)."
  (let ((new (%make-lenv nil t)))
    (when copy-from
      (setf (lenv-table new)
            (make-hash-table :test 'eq :size (max 16 (hash-table-count (lenv-table copy-from)))))
      (maphash (lambda (k v) (setf (gethash k (lenv-table new)) v)) (lenv-table copy-from))
      ;; Copied callables must not keep pointing at COPY-FROM: a fresh
      ;; world calling one would otherwise read and SET the source's
      ;; globals (issue #797). A spawned thread gets a deep copy.
      (when deep-for
        ;; SPAWN: a deep, share-nothing copy owned by the new thread.
        (setf (lenv-owner new) deep-for)
        (return-from make-fresh-root-env (deep-snapshot-root new copy-from deep-for)))
      (rehome-snapshot-callables new copy-from))
    new))

;;; ============================================================================
;;; Callable value types
;;; ============================================================================

;; ORIGIN is (FACTORY . LITERALS) when COMPILED came from the compile
;; hook: COMPILED is (apply FACTORY ENV LITERALS). Re-rooting a copy of the
;; lambda in another environment re-applies the factory instead of
;; compiling the body again (issue #797's spawn snapshot).
;; CODE-PURE caches, for SPAWN's deep snapshot, whether BODY (and a
;; lambda's ORIGIN literals) reach anything mutable: NIL = not yet known,
;; :PURE or :IMPURE. Code never changes, so the answer is fixed.
(defstruct lambda-obj params rest env body name (compiled nil) (origin nil) (code-pure nil))
(defstruct macro-obj params rest env body (code-pure nil))
(defstruct fexpr-obj params env body (code-pure nil))
(defstruct vau-obj operands-sym env-sym env body (code-pure nil))
(defstruct lamedh-error-obj message data)

(defvar *kernel-fuel* nil
  "The units that the current budget has left, or NIL when none is armed. After
exhaustion it holds the cleanup allowance, so charging needs no second case.")

(defvar *lambda-compile-hook* nil
  "Set by src/compile.lisp (loaded after this file) to TRY-COMPILE-LAMBDA.
LAMBDA-OBJ construction below calls it, when set, to fill in COMPILED --
an ahead-of-time SBCL-native closure LEVAL and LAPPLY-FN call directly
instead of tree-walking BODY, whenever it is non-NIL and the call's
argument count matches this lambda's declared arity exactly (see
LC-ARITY-OK-P). See src/compile.lisp's header for the compiled subset and
why leaving it NIL -- an ordinary tree-walked lambda -- is always
correct, never merely a fallback for something broken.")

(defun rehome-snapshot-callables (new-root old-root)
  "Rehome every callable in NEW-ROOT's table whose environment chain
ends at OLD-ROOT into the snapshot: copy the callable (and any lexical
frames it captured, memoized so sharing is preserved) with the chain
re-rooted at NEW-ROOT, recompiling a lambda's native edition against
the new environment. Callables from other roots are left alone. This is
MAKE-ENVIRONMENT's snapshot: a closure copied into the new world reads
and SETs that world's globals, not the source's (issue #797). SPAWN
uses DEEP-SNAPSHOT-ROOT instead."
  (let ((env-memo (make-hash-table :test 'eq))
        (val-memo (make-hash-table :test 'eq :size (hash-table-count (lenv-table new-root)))))
    (labels ((rehome-env (env)
               (cond ((null env) nil)
                     ((eq env old-root) new-root)
                     ((lenv-rootp env) env)
                     ((gethash env env-memo))
                     ;; A frame from another root keeps its own cells:
                     ;; only OLD-ROOT's chains move into the snapshot.
                     ((not (eq (env-root env) old-root))
                      (setf (gethash env env-memo) env))
                     (t (let ((copy (%make-lenv nil nil)))
                          (setf (gethash env env-memo) copy)
                          (setf (lenv-made copy) (lenv-made env))
                          (setf (lenv-parent copy)
                                (rehome-env (lenv-parent env)))
                          (setf (lenv-vars copy)
                                (mapcar (lambda (cell)
                                          (cons (car cell)
                                                (rehome-value (cdr cell))))
                                        (lenv-vars env)))
                          copy))))
             (rehome-value (v)
               (cond ((gethash v val-memo))
                     ((lambda-obj-p v)
                      (let ((env (rehome-env (lambda-obj-env v))))
                        ;; RECURSION through the captured frames may
                        ;; already have copied V (a closure that sees
                        ;; itself, as LABEL makes): reuse that copy so
                        ;; the snapshot keeps one object, not two.
                        (if (or (eq env (lambda-obj-env v)) (gethash v val-memo))
                            (or (gethash v val-memo) v)
                            (let ((copy (copy-lambda-obj v)))
                              (setf (gethash v val-memo) copy)
                              (setf (lambda-obj-env copy) env)
                              ;; Re-apply the compiled factory to the new
                              ;; root: no call to the compiler, so a spawn
                              ;; costs a table copy, not a recompile of
                              ;; every global closure. A lambda that did
                              ;; not compile stays tree-walked.
                              (setf (lambda-obj-compiled copy)
                                    (let ((origin (lambda-obj-origin v)))
                                      (cond ((null (lambda-obj-compiled v)) nil)
                                            (origin (apply (car origin) env (cdr origin)))
                                            (*lambda-compile-hook*
                                             (funcall *lambda-compile-hook*
                                                      (lambda-obj-params v)
                                                      (lambda-obj-rest v)
                                                      (lambda-obj-body v)
                                                      env)))))
                              copy))))
                     ((macro-obj-p v)
                      (let ((env (rehome-env (macro-obj-env v))))
                        ;; RECURSION through the captured frames may
                        ;; already have copied V (a closure that sees
                        ;; itself, as LABEL makes): reuse that copy so
                        ;; the snapshot keeps one object, not two.
                        (if (or (eq env (macro-obj-env v)) (gethash v val-memo))
                            (or (gethash v val-memo) v)
                            (let ((copy (copy-macro-obj v)))
                              (setf (gethash v val-memo) copy)
                              (setf (macro-obj-env copy) env)
                              copy))))
                     ((fexpr-obj-p v)
                      (let ((env (rehome-env (fexpr-obj-env v))))
                        ;; RECURSION through the captured frames may
                        ;; already have copied V (a closure that sees
                        ;; itself, as LABEL makes): reuse that copy so
                        ;; the snapshot keeps one object, not two.
                        (if (or (eq env (fexpr-obj-env v)) (gethash v val-memo))
                            (or (gethash v val-memo) v)
                            (let ((copy (copy-fexpr-obj v)))
                              (setf (gethash v val-memo) copy)
                              (setf (fexpr-obj-env copy) env)
                              copy))))
                     ((vau-obj-p v)
                      (let ((env (rehome-env (vau-obj-env v))))
                        ;; RECURSION through the captured frames may
                        ;; already have copied V (a closure that sees
                        ;; itself, as LABEL makes): reuse that copy so
                        ;; the snapshot keeps one object, not two.
                        (if (or (eq env (vau-obj-env v)) (gethash v val-memo))
                            (or (gethash v val-memo) v)
                            (let ((copy (copy-vau-obj v)))
                              (setf (gethash v val-memo) copy)
                              (setf (vau-obj-env copy) env)
                              copy))))
                     (t v))))
      (let ((keys nil))
        (maphash (lambda (k v) (declare (ignore v)) (push k keys))
                 (lenv-table new-root))
        (dolist (k keys)
          (setf (gethash k (lenv-table new-root))
                (rehome-value (gethash k (lenv-table new-root))))))))
  new-root)

;;; ---- SPAWN's deep snapshot (issue #797) -----------------------------------
;;;
;;; A spawned thread shares nothing mutable with its parent: every array,
;;; hash table, record, closure, lexical frame and root environment
;;; reachable from the parent's globals is copied once, through one memo,
;;; so aliases and cycles survive in the copy. Lists and strings are
;;; immutable in Lamedh (nothing changes a cons; ASET/STORE refuse a
;;; string), so a list is copied only along the cells that lead to
;;; something mutable; pure data is shared as is. Ports, OS handles, sockets, channels and regexes are
;;; shared: they are handles to things outside the Lamedh heap.

(defun relink-lambda-compiled (v env &optional (origin (lambda-obj-origin v)) (body (lambda-obj-body v)))
  "The native edition of lambda V re-rooted at ENV: re-apply its compiled
factory to ORIGIN's literals (no call to the compiler); a lambda that did
not compile stays tree-walked."
  (cond ((null (lambda-obj-compiled v)) nil)
        (origin (apply (car origin) env (cdr origin)))
        (*lambda-compile-hook*
         (funcall *lambda-compile-hook* (lambda-obj-params v) (lambda-obj-rest v) body env))))

(defun deep-snapshot-mutable-p (v)
  "True for a value whose copy must be distinct: it can be changed in
place, or it closes over an environment that can."
  (or (lenv-p v) (lambda-obj-p v) (macro-obj-p v) (fexpr-obj-p v) (vau-obj-p v)
      (hash-table-p v) (lamedh-struct-p v) (lamedh-error-obj-p v)
      (and (arrayp v) (not (stringp v)))))

(defvar *list-reaches-mutable* nil
  "This thread's memo for DEEP-SNAPSHOT-ROOT: does a cons reach anything
mutable? Lamedh conses never change, so a cell's answer is fixed when it
is made and one walk serves every later SPAWN from this thread. Each
thread keeps its own table (SPAWN-THREAD binds this to NIL), so lookups
take no lock; it is cleared when it passes *LIST-MEMO-LIMIT* entries, so
it holds at most that many dead cells alive.")

(defparameter *list-memo-limit* 262144)

(defun deep-snapshot-root (new-root old-root owner)
  "Fill NEW-ROOT (already holding OLD-ROOT's bindings) with a deep copy of
every value, as SPAWN's share-nothing snapshot. Every root environment
the copy creates is owned by OWNER. Returns NEW-ROOT, then the bound
dynamic symbols and copies of their current values, through the same
memo, for the new thread to PROGV."
  (let ((needs (let ((tab (or *list-reaches-mutable*
                              (setf *list-reaches-mutable* (make-hash-table :test 'eq)))))
                 (when (> (hash-table-count tab) *list-memo-limit*) (clrhash tab))
                 tab))
        (memo (make-hash-table :test 'eq :size (* 2 (hash-table-count (lenv-table new-root))))))
    (setf (gethash old-root memo) new-root)
    (labels ((needs-copy-p (v)
               ;; Does V reach anything mutable? Only conses are walked:
               ;; a mutable value answers T at once, so a cycle (which
               ;; must pass through one) never re-enters the walk.
               (cond ((deep-snapshot-mutable-p v) t)
                     ((not (consp v)) nil)
                     (t (multiple-value-bind (known found) (gethash v needs)
                          (if found
                              known
                              ;; Walk the CDR chain iteratively, then
                              ;; settle the cells from the tail back.
                              (let ((cells nil) (tail v))
                                (loop while (and (consp tail)
                                                 (not (nth-value 1 (gethash tail needs))))
                                      do (push tail cells) (setf tail (cdr tail)))
                                (let ((acc (needs-copy-p tail)))
                                  (dolist (c cells acc)
                                    (setf acc (or (needs-copy-p (car c)) acc))
                                    (setf (gethash c needs) acc)))))))))
             (code-pure-p (callable known body literals)
               ;; Cached on the callable: its code never changes.
               (case known
                 (:pure t)
                 (:impure nil)
                 (t (let ((pure (not (or (needs-copy-p body) (needs-copy-p literals)))))
                      (setf (slot-value callable 'code-pure) (if pure :pure :impure))
                      pure))))
             (copy-env (env)
               (cond ((null env) nil)
                     ((gethash env memo))
                     ((lenv-rootp env)
                      (let ((root (%make-lenv nil t)))
                        (setf (lenv-owner root) owner)
                        (setf (gethash env memo) root)
                        (maphash (lambda (k v) (setf (gethash k (lenv-table root)) (copy v)))
                                 (lenv-table env))
                        root))
                     (t (let ((frame (%make-lenv nil nil)))
                          (setf (gethash env memo) frame)
                          (setf (lenv-made frame) (lenv-made env))
                          (setf (lenv-parent frame) (copy-env (lenv-parent env)))
                          (setf (lenv-vars frame)
                                (mapcar (lambda (cell) (cons (car cell) (copy (cdr cell))))
                                        (lenv-vars env)))
                          frame))))
             (copy-list-cells (v)
               ;; Copy the cells of V that lead to something mutable,
               ;; iteratively along the CDR; each new cell is memoized
               ;; before its CAR is copied, so a cycle back to it finds it.
               (let ((head nil) (prev nil) (cell v))
                 (loop
                   (cond ((not (consp cell))
                          (let ((tail (copy cell)))
                            (if prev (setf (cdr prev) tail) (setf head tail)))
                          (return))
                         ((nth-value 1 (gethash cell memo))
                          (let ((tail (gethash cell memo)))
                            (if prev (setf (cdr prev) tail) (setf head tail)))
                          (return))
                         ((not (needs-copy-p cell))
                          (if prev (setf (cdr prev) cell) (setf head cell))
                          (return))
                         (t (let ((new (cons nil nil)))
                              (setf (gethash cell memo) new)
                              (if prev (setf (cdr prev) new) (setf head new))
                              (setf (car new) (copy (car cell)))
                              (setf prev new cell (cdr cell))))))
                 head))
             (copy (v)
               (multiple-value-bind (known found) (gethash v memo)
                 (when found (return-from copy known)))
               (cond ((consp v) (copy-list-cells v))
                     ((not (deep-snapshot-mutable-p v)) v)
                     ((lenv-p v) (copy-env v))
                     ;; A callable's body is code, but a quoted literal in
                     ;; it (an array, say) is a live object the callable
                     ;; hands out: the body and a compiled lambda's literal
                     ;; vector go through the memo too, so the copy and any
                     ;; value it returned stay one object. A body that
                     ;; reaches nothing mutable is shared as is.
                     ((lambda-obj-p v)
                      (let ((new (copy-lambda-obj v)))
                        (setf (gethash v memo) new)
                        (let* ((env (copy-env (lambda-obj-env v)))
                               (pure (code-pure-p v (lambda-obj-code-pure v)
                                                  (lambda-obj-body v) (cdr (lambda-obj-origin v))))
                               (body (if pure (lambda-obj-body v) (copy (lambda-obj-body v))))
                               (origin (lambda-obj-origin v))
                               (origin (if (or pure (null origin))
                                           origin
                                           (cons (car origin) (copy (cdr origin))))))
                          (setf (lambda-obj-env new) env
                                (lambda-obj-body new) body
                                (lambda-obj-origin new) origin
                                (lambda-obj-compiled new) (relink-lambda-compiled v env origin body)))
                        new))
                     ((macro-obj-p v)
                      (let ((new (copy-macro-obj v)))
                        (setf (gethash v memo) new)
                        (setf (macro-obj-env new) (copy-env (macro-obj-env v))
                              (macro-obj-body new)
                              (if (code-pure-p v (macro-obj-code-pure v) (macro-obj-body v) nil)
                                  (macro-obj-body v)
                                  (copy (macro-obj-body v))))
                        new))
                     ((fexpr-obj-p v)
                      (let ((new (copy-fexpr-obj v)))
                        (setf (gethash v memo) new)
                        (setf (fexpr-obj-env new) (copy-env (fexpr-obj-env v))
                              (fexpr-obj-body new)
                              (if (code-pure-p v (fexpr-obj-code-pure v) (fexpr-obj-body v) nil)
                                  (fexpr-obj-body v)
                                  (copy (fexpr-obj-body v))))
                        new))
                     ((vau-obj-p v)
                      (let ((new (copy-vau-obj v)))
                        (setf (gethash v memo) new)
                        (setf (vau-obj-env new) (copy-env (vau-obj-env v))
                              (vau-obj-body new)
                              (if (code-pure-p v (vau-obj-code-pure v) (vau-obj-body v) nil)
                                  (vau-obj-body v)
                                  (copy (vau-obj-body v))))
                        new))
                     ((hash-table-p v)
                      (let ((new (make-hash-table :test (hash-table-test v)
                                                  :size (max 1 (hash-table-count v)))))
                        (setf (gethash v memo) new)
                        (maphash (lambda (k x) (setf (gethash (copy k) new) (copy x))) v)
                        new))
                     ((lamedh-struct-p v)
                      (let ((new (copy-lamedh-struct v)))
                        (setf (gethash v memo) new)
                        (setf (lamedh-struct-values new) (copy (lamedh-struct-values v)))
                        new))
                     ((lamedh-error-obj-p v)
                      (let ((new (copy-lamedh-error-obj v)))
                        (setf (gethash v memo) new)
                        (setf (lamedh-error-obj-data new) (copy (lamedh-error-obj-data v)))
                        new))
                     ((eq (array-element-type v) t)
                      (let ((new (make-array (array-dimensions v))))
                        (setf (gethash v memo) new)
                        (dotimes (i (array-total-size v) new)
                          (setf (row-major-aref new i) (copy (row-major-aref v i))))))
                     (t
                      ;; A specialized (numeric) array: its elements are
                      ;; immediate, so a flat copy is a deep one.
                      (let ((new (make-array (array-dimensions v)
                                             :element-type (array-element-type v))))
                        (setf (gethash v memo) new)
                        (dotimes (i (array-total-size v) new)
                          (setf (row-major-aref new i) (row-major-aref v i))))))))
      (let ((keys nil))
        (maphash (lambda (k v) (declare (ignore v)) (push k keys)) (lenv-table new-root))
        (dolist (k keys)
          (setf (gethash k (lenv-table new-root)) (copy (gethash k (lenv-table new-root))))))
      ;; Dynamic globals live in the process-wide SYMBOL-VALUE, not the
      ;; root table: copy their current values too, for the new thread to
      ;; bind (PROGV) so its reads and writes stay its own.
      (let ((dyn-syms nil) (dyn-vals nil))
        (maphash (lambda (sym flag)
                   (declare (ignore flag))
                   (when (boundp sym)
                     (push sym dyn-syms)
                     (push (copy (symbol-value sym)) dyn-vals)))
                 *dynamic-syms*)
        (values new-root dyn-syms dyn-vals)))))

(defun lc-arity-ok-p (fn args)
  (let ((n (length (lambda-obj-params fn))) (m (length args)))
    (if (lambda-obj-rest fn) (>= m n) (= m n))))

(defun callable-p (v)
  (or (functionp v) (lambda-obj-p v) (macro-obj-p v) (fexpr-obj-p v) (vau-obj-p v)))

;;; ============================================================================
;;; Errors / conditions
;;; ============================================================================


(define-condition lamedh-condition (error)
  ((value :initarg :value :reader lamedh-condition-value))
  (:report (lambda (c s) (format s "~A" (lamedh-condition-value-string c)))))

(defun lamedh-condition-value-string (c)
  (let ((v (lamedh-condition-value c)))
    (if (lamedh-error-obj-p v) (lamedh-error-obj-message v) (lprint-to-string v))))

(defun lamedh-error (msg &optional data)
  "Signal a Lamedh-visible error carrying MSG (a string) and optional DATA."
  (error 'lamedh-condition :value (make-lamedh-error-obj :message msg :data data)))

;;; ============================================================================
;;; Reader-symbol helpers
;;; ============================================================================

(defun lsym (name) (intern-lamedh name))
(define-compiler-macro lsym (&whole whole name)
  "A literal NAME interns once, at load time, not on every call: LEVAL's
special forms (LAMBDA's &REST check, WRAP-PROGN, ...) run per evaluation,
and the package lookup + FIND-SYMBOL showed in its profile (#542)."
  (if (stringp name) `(load-time-value (intern-lamedh ,name) t) whole))
(defvar *t-sym* (lsym "T"))

(defun lamedh-truthy-p (v) (not (null v)))

(defvar *current-env* nil
  "The Lamedh environment a native builtin is currently being called from
-- bound around every builtin invocation in LEVAL's application branch so
that env-sensitive primitives (BOUNDP) can see the caller's lexical scope,
matching the reference implementation's builtins, which all receive the
calling environment explicitly.")

(declaim (inline self-evaluating-symbol-p))
(defun self-evaluating-symbol-p (sym)
  "T when SYM (already known to be a symbol, not NIL) evaluates to itself:
the truth constant T, or a keyword-style symbol (its print name starts
with ':')."
  (or (eq sym *t-sym*)
      (char= (char (symbol-name sym) 0) #\:)))

;;; ---- property lists -----------------------------------------------------------
;;;
;;; Lamedh symbol property lists (GETP/PUTP/REMPROP/PLIST, and the
;;; "docstring" indicator DEF/DEFEXPR/DEFMACRO/DEFDYNAMIC install). Each
;;; symbol's plist is an alist of (indicator . value), indicators compared
;;; under EQUAL (they are ordinarily strings), matching the reference
;;; implementation's HashMap<String, LispVal>-per-symbol plist.

(defvar *plists* (make-hash-table :test 'eq))

(defun getp (sym key) (cdr (assoc key (gethash sym *plists*) :test #'equal)))
(defun putp (sym key val)
  (let* ((alist (gethash sym *plists*)) (cell (assoc key alist :test #'equal)))
    (if cell (setf (cdr cell) val) (setf (gethash sym *plists*) (append alist (list (cons key val)))))
    val))
(defun remprop* (sym key)
  (setf (gethash sym *plists*) (remove key (gethash sym *plists*) :key #'car :test #'equal))
  sym)
(defun plist-flat (sym) (loop for (k . v) in (gethash sym *plists*) append (list k v)))

;;; ============================================================================
;;; Special form registry
;;; ============================================================================

(defvar *special-forms* (make-hash-table :test 'eq))

(sb-ext:defglobal **special-form-handlers** (make-array +symtab-size+ :initial-element nil))

(defun register-special-form (sym fn)
  "Register FN as SYM's special-form handler: in *SPECIAL-FORMS* (the
registry) and in the SYMTAB LEVAL's per-form dispatch probes."
  (symtab-put **special-form-handlers** sym fn)
  (setf (gethash sym *special-forms*) fn))

(declaim (inline special-form-handler))
(defun special-form-handler (op)
  (and (symbolp op) (symtab-get **special-form-handlers** op)))

(defmacro defspecial (name (args-var env-var whole-var) &body body)
  "Register a special-form handler under NAME (a string). The handler
returns (VALUES :done RESULT) for a final value, or (VALUES :tail NEW-FORM
NEW-ENV) to continue the trampoline in tail position."
  (let ((fn-name (intern (format nil "SF-~A" (substitute #\- #\* (string-upcase name))))))
    `(progn
       (defun ,fn-name (,args-var ,env-var ,whole-var)
         (declare (ignorable ,args-var ,env-var ,whole-var))
         ,@body)
       (register-special-form (lsym ,name) #',fn-name))))

(defun done (v) (values :done v))
(defun tail (form env) (values :tail form env))

;;; ---- helpers shared by several special forms --------------------------------

(defun progn-eval (forms env)
  "Evaluate FORMS (a CL list of Lamedh forms) in sequence, non-tail; return
the value of the last, or NIL for an empty list."
  (let ((result nil))
    (dolist (f forms result) (setf result (leval f env)))))

(defun wrap-progn (forms)
  (cond ((null forms) nil)
        ((null (cdr forms)) (car forms))
        (t (cons (lsym "PROGN") forms))))

(defun parse-param-list (params what)
  "Split a lambda/macro-style parameter list into (VALUES FIXED REST), where
FIXED is a list of symbols and REST is a symbol or NIL. Accepts both
(a b &rest r) and the dotted-tail shorthand (a b . r)."
  (let (fixed cur)
    (setf cur params)
    (loop
      (cond
        ((null cur) (return (values (nreverse fixed) nil)))
        ((symbolp cur) (return (values (nreverse fixed) cur)))
        ((eq (car cur) (lsym "&REST"))
         (unless (and (consp (cdr cur)) (symbolp (cadr cur)) (null (cddr cur)))
           (lamedh-error (format nil "~A: &rest must be followed by exactly one symbol" what)))
         (return (values (nreverse fixed) (cadr cur))))
        (t (push (car cur) fixed) (setf cur (cdr cur)))))))

(defun charge-names (n)
  "One eighth of a unit for each name that a form binds without evaluating
anything for it: the parameters of a function, the variables of a PROG."
  (when (>= n 8) (charge-kernel-fuel-n (floor n 8))))

(defun charge-params (fixed rest)
  (charge-names (+ (length fixed) (if rest 2 0))))

(defun bind-params (env fixed rest args what)
  "Destructively bind FIXED/REST parameters to already-evaluated (or, for
macros/fexprs, unevaluated) ARGS into ENV. Handles dynamic parameters via
PROGV by returning the list of (sym . val) pairs that must be dynamically
bound; the caller wraps the body evaluation in PROGV for those."
  (let (dyn-pairs (remaining args))
    (dolist (p fixed)
      (when (null remaining)
        (lamedh-error (format nil "~A: too few arguments" what)))
      (if (dynamic-sym-p p)
          (push (cons p (car remaining)) dyn-pairs)
          (env-set-local env p (car remaining)))
      (setf remaining (cdr remaining)))
    (when (and rest (equal what "lambda")) (charge-kernel-fuel-n (length remaining)))
    (if rest
        (if (dynamic-sym-p rest)
            (push (cons rest remaining) dyn-pairs)
            (env-set-local env rest remaining))
        (when remaining (lamedh-error (format nil "~A: too many arguments" what))))
    (nreverse dyn-pairs)))

(defmacro with-dyn-pairs (pairs-var &body body)
  `(if (null ,pairs-var)
       (progn ,@body)
       (progv (mapcar #'car ,pairs-var) (mapcar #'cdr ,pairs-var) ,@body)))

;;; ---- QUOTE / QUASIQUOTE ------------------------------------------------------

(defspecial "QUOTE" (args env whole) (declare (ignore env whole)) (done (car args)))

(defun qq-expand (form env depth)
  (cond
    ((not (consp form)) form)
    ((eq (car form) (lsym "UNQUOTE"))
     (if (= depth 1)
         (leval (cadr form) env)
         (let ((inner (qq-expand (cadr form) env (1- depth))))
           (charge-kernel-fuel-n 2)
           (list (lsym "UNQUOTE") inner))))
    ((eq (car form) (lsym "QUASIQUOTE"))
     (let ((inner (qq-expand (cadr form) env (1+ depth))))
       (charge-kernel-fuel-n 2)
       (list (lsym "QUASIQUOTE") inner)))
    ((and (consp (car form)) (eq (caar form) (lsym "UNQUOTE-SPLICING")) (= depth 1))
     (let ((spliced (leval (cadr (car form)) env))
           (tail (qq-expand (cdr form) env depth)))
       (when *kernel-fuel* (charge-list spliced))
       (append spliced tail)))
    (t (let ((head (qq-expand (car form) env depth))
             (tail (qq-expand (cdr form) env depth)))
         (charge-kernel-fuel)
         (cons head tail)))))

(defspecial "QUASIQUOTE" (args env whole) (declare (ignore whole)) (done (qq-expand (car args) env 1)))

;;; ---- COND / IF / AND / OR ----------------------------------------------------

(defspecial "IF" (args env whole)
  (declare (ignore whole))
  ;; KERNEL: IF takes exactly three operands -- no implicit NIL else.
  (unless (and (consp args) (consp (cdr args)) (consp (cddr args)) (null (cdddr args)))
    (lamedh-error "IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS"))
  (destructuring-bind (test then else) args
    (if (lamedh-truthy-p (leval test env))
        (tail then env)
        (tail else env))))

(defspecial "COND" (args env whole)
  (declare (ignore whole))
  (dolist (clause args (done nil))
    (let ((test (leval (car clause) env)))
      (when (lamedh-truthy-p test)
        (return-from sf-cond
          (if (null (cdr clause))
              (done test)
              (loop for (form . more) on (cdr clause)
                    do (if more (leval form env) (return (tail form env))))))))))

(defspecial "AND" (args env whole)
  (declare (ignore whole))
  (if (null args)
      (done *t-sym*)
      (loop
        (when (null (cdr args)) (return (tail (car args) env)))
        (unless (lamedh-truthy-p (leval (car args) env)) (return (done nil)))
        (setf args (cdr args)))))

(defspecial "OR" (args env whole)
  (declare (ignore whole))
  (if (null args)
      (done nil)
      (loop
        (when (null (cdr args)) (return (tail (car args) env)))
        (let ((v (leval (car args) env)))
          (when (lamedh-truthy-p v) (return (done v))))
        (setf args (cdr args)))))

(defspecial "PROGN" (args env whole)
  (declare (ignore whole))
  (if (null args)
      (done nil)
      (progn (dolist (f (butlast args)) (leval f env))
             (tail (car (last args)) env))))

;;; ---- SETQ / DEF / DEFDYNAMIC --------------------------------------------------

(defspecial "SETQ" (args env whole)
  (declare (ignore whole))
  (let ((result nil))
    (loop while args do
      (let ((var (pop args)) (val-form (pop args)))
        (let ((value (leval val-form env)))
          (when *kernel-fuel* (charge-made-passed env var))
          (setf result (env-update env var value)))))
    (done result)))

(defspecial "DEF" (args env whole)
  (declare (ignore whole))
  (destructuring-bind (name val-form &optional doc) args
    (let ((v (leval val-form env)))
      (when doc (putp name "docstring" doc))
      (env-set-local env name v)
      (done name))))

(defspecial "DEFDYNAMIC" (args env whole)
  (declare (ignore whole))
  (destructuring-bind (name val-form &optional doc) args
    (mark-dynamic name)
    (setf (symbol-value name) (leval val-form env))
    (when doc (putp name "docstring" doc))
    (done name)))
(register-special-form (lsym "DEFVAR") (gethash (lsym "DEFDYNAMIC") *special-forms*))

;;; ---- LAMBDA / FUNCTION / LABEL ------------------------------------------------

(defspecial "LAMBDA" (args env whole)
  (declare (ignore whole))
  (multiple-value-bind (fixed rest) (parse-param-list (car args) "lambda")
    (charge-params fixed rest)
    (let* ((body (wrap-progn (cdr args)))
           (fn (make-lambda-obj :params fixed :rest rest :env env :body body)))
      ;; Not under a fuel budget: the work is not counted, and the code could
      ;; not run there (LC-USABLE-P).
      (when (and *lambda-compile-hook* (null *kernel-fuel*))
        (multiple-value-bind (compiled origin)
            (funcall *lambda-compile-hook* fixed rest body env)
          (setf (lambda-obj-compiled fn) compiled
                (lambda-obj-origin fn) origin)))
      (done fn))))

(defspecial "FUNCTION" (args env whole)
  (declare (ignore whole))
  (let ((form (car args)))
    (if (and (consp form) (eq (car form) (lsym "LAMBDA")))
        (multiple-value-call #'sf-lambda (cdr form) env nil)
        (if (symbolp form)
            (let ((v (progn (when *kernel-fuel* (charge-made-passed env form))
                            (env-resolve env form))))
              (if (callable-p v) (done v)
                  (lamedh-error (format nil "Symbol '~A' is not bound to a function" form))))
            (lamedh-error "FUNCTION argument must be a LAMBDA expression or a symbol")))))

(defspecial "LABEL" (args env whole)
  (declare (ignore whole))
  (destructuring-bind (name expr) args
    (unless (and (consp expr) (eq (car expr) (lsym "LAMBDA")))
      (lamedh-error "LABEL expression must be a LAMBDA expression"))
    (let ((new-env (make-child-env env)))
      (charge-kernel-fuel)
      (multiple-value-bind (kind func) (sf-lambda (cdr expr) new-env nil)
        (declare (ignore kind))
        (env-set-local new-env name func)
        (done func)))))

(defspecial "DEFINE" (args env whole)
  (declare (ignore whole))
  (let* ((raw (car args))
         (quoted (and (consp raw) (eq (car raw) (lsym "QUOTE"))))
         (def-list (if quoted (leval raw env) raw))
         (names nil))
    (dolist (pair def-list)
      ;; Values in quoted data become code here (docs/fuel.md F9).
      (when quoted (charge-tree (cadr pair)))
      (let ((name (car pair)) (v (leval (cadr pair) env)))
        (env-set-local env name v)
        (push name names)))
    (done (nreverse names))))

(defconstant +definition-price+ 1
  "What evaluating a definition form costs beyond the unit that every form costs
(docs/fuel.md F8).")

;;; ---- DEFEXPR / DEFMACRO / anonymous MACRO / FEXPR / VAU ------------------------

(defun parse-macro-fexpr-args (args)
  "(name params [doc] body...) or (params [doc] body...) for the anonymous
constructors -- returns (values name params doc body)."
  (if (symbolp (car args))
      (destructuring-bind (name params &rest rest) args
        (if (and rest (stringp (car rest)))
            (values name params (car rest) (cdr rest))
            (values name params nil rest)))
      (destructuring-bind (params &rest rest) args
        (values nil params nil rest))))

(defspecial "DEFEXPR" (args env whole)
  (declare (ignore whole))
  (multiple-value-bind (name params doc body) (parse-macro-fexpr-args args)
    (multiple-value-bind (fixed rest) (parse-param-list params "fexpr")
      (when rest (lamedh-error "fexpr parameter list takes no &rest tail"))
      (charge-kernel-fuel-n +definition-price+)
      (charge-params fixed rest)
      (let ((f (make-fexpr-obj :params fixed :env env :body (wrap-progn body))))
        (when doc (putp name "docstring" doc))
        (env-set-local env name f)
        (done name)))))

(defspecial "DEFMACRO" (args env whole)
  (declare (ignore whole))
  (multiple-value-bind (name params doc body) (parse-macro-fexpr-args args)
    (multiple-value-bind (fixed rest) (parse-param-list params "macro")
      (charge-kernel-fuel-n +definition-price+)
      (charge-params fixed rest)
      (let ((m (make-macro-obj :params fixed :rest rest :env env :body (wrap-progn body))))
        (when doc (putp name "docstring" doc))
        (env-set-local env name m)
        (done name)))))

(defspecial "MACRO" (args env whole)
  (declare (ignore whole))
  (multiple-value-bind (fixed rest) (parse-param-list (car args) "macro")
    (charge-params fixed rest)
    (done (make-macro-obj :params fixed :rest rest :env env :body (wrap-progn (cdr args))))))

(defspecial "FEXPR" (args env whole)
  (declare (ignore whole))
  (multiple-value-bind (fixed rest) (parse-param-list (car args) "fexpr")
    (when rest (lamedh-error "fexpr parameter list takes no &rest tail"))
    (charge-params fixed rest)
    (done (make-fexpr-obj :params fixed :env env :body (wrap-progn (cdr args))))))

(defspecial "VAU" (args env whole)
  (declare (ignore whole))
  (destructuring-bind (ops-sym env-sym) (car args)
    (done (make-vau-obj :operands-sym ops-sym :env-sym env-sym :env env :body (wrap-progn (cdr args))))))
(register-special-form (lsym "$VAU") (gethash (lsym "VAU") *special-forms*))

(defvar *capability-mask* :all
  "The keyword :ALL (unmasked -- every host-granted capability is
effective, the default with no enclosing fence) or a list of
capability-name strings, the intersection of every enclosing
WITH-CAPABILITIES fence -- which may be the empty list, meaning nothing
is currently allowed. Keeping :ALL as a distinct sentinel (rather than
NIL) matters: NIL and '() are the same object in Lisp, so a NIL-means-
unmasked convention could not tell an empty, everything-denied fence
apart from no fence at all.")

(defparameter *all-capability-names*
  '("READ-FS" "CREATE-FS" "TEMP-FS" "SHELL" "IO" "NET-DNS" "NET-CONNECT"
    "NET-LISTEN" "OS-ENV" "OS-ENV-WRITE" "OS-PROCESS" "OS-SIGNAL"))

(defun capability-mask-allows-p (name)
  (or (eq *capability-mask* :all)
      (and (member (if (symbolp name) (symbol-name name) name) *capability-mask* :test #'string=) t)))

;;; ---- capability grants (real enforcement) ----------------------------------
;;;
;;; Matches the reference implementation's model: every host-facing
;;; primitive is off by default (the library/embedding default); a host
;;; grants specific capabilities with ENABLE-FEATURE. The CLI grants every
;;; capability by default (see cli.lisp), same as the reference `lamedh`
;;; binary, with --sandbox for none and --capability NAME for one at a
;;; time. WITH-CAPABILITIES (above) can only narrow what a host has
;;; granted, never widen it.

(defvar *enabled-features* nil
  "List of capability-name strings this process has been granted, via
ENABLE-FEATURE (library/embedding API) or the CLI's default-all-on /
--sandbox / --capability handling.")

(defun feature-granted-p (name)
  (let ((name (if (symbolp name) (symbol-name name) (string-upcase name))))
    (and (member name *enabled-features* :test #'string=) t)))

(defun feature-active-p (name)
  "T iff NAME is both host-granted (ENABLE-FEATURE) and not excluded by
any enclosing WITH-CAPABILITIES fence."
  (and (feature-granted-p name) (capability-mask-allows-p name)))

(defun enable-feature (name)
  "Grant capability NAME (a string or symbol) to this process. Public
embedding API, analogous to the reference implementation's
Environment::enable_feature."
  (pushnew (if (symbolp name) (symbol-name name) (string-upcase name)) *enabled-features* :test #'string=)
  name)

(defun disable-feature (name)
  (setf *enabled-features*
        (remove (if (symbolp name) (symbol-name name) (string-upcase name)) *enabled-features* :test #'string=))
  name)

(defun enable-all-features () (setf *enabled-features* (copy-list *all-capability-names*)))

(defun require-feature! (name)
  "Signal a catchable Lamedh error unless NAME is currently active (granted
and not masked out). Called at the top of every gated builtin (io.lisp)."
  (unless (feature-active-p name)
    (lamedh-error
     (if (feature-granted-p name)
         (format nil "capability denied: ~A (excluded by an enclosing WITH-CAPABILITIES fence)" name)
         (format nil "capability denied: ~A (not granted -- see ENABLE-FEATURE / --capability ~A)" name name))))
  t)

;;; ---- fuel: docs/fuel.md F3 to F7 --------------------------------------------
;;;
;;; Mirrors src/evaluator/core.rs. A LEVAL trampoline iteration costs one unit.
;;; What primitives cost beyond that is in prices.lisp.

(defstruct fuel-budget
  "Everything about a budget except the units left. ARMED tells who may lift
it: :PROGRAM (KERNEL-FUEL-SET! where nothing else had armed one) or :FENCE
(WITH-FUEL, or a spawned child's budget)."
  armed
  (exhausted nil)
  ;; Granted at exhaustion.
  (allowance 0)
  ;; The budget around this one, and what it has left if this one is spent to 0.
  (parent nil)
  (enclosing-left nil)
  ;; In a child that a budget paid for, the units held back from the start as
  ;; its cleanup allowance.
  (reserve nil))

(defvar *fuel-budget* nil
  "The current FUEL-BUDGET, or NIL when none is armed.")

(define-condition lamedh-fuel-exhausted (condition) ()
  (:documentation "The current budget is spent. Not an ERROR, so no handler
inside the budget sees it; the fence turns it into a Lamedh error.")
  (:report "fuel exhausted (kernel step budget)"))

(defconstant +cleanup-allowance+ 256
  "The most units that cleanup forms may use after exhaustion (F6).")

(defun fuel-exhaust ()
  "A charge failed: grant the cleanup allowance, once, and unwind."
  (let ((b *fuel-budget*))
    (cond
      ((fuel-budget-exhausted b) (setf *kernel-fuel* 0))
      (t (let ((k (fuel-budget-enclosing-left b)))
           (setf (fuel-budget-exhausted b) t
                 (fuel-budget-allowance b) (or (fuel-budget-reserve b)
                                               (if k
                                                   (min +cleanup-allowance+ (floor k 2))
                                                   +cleanup-allowance+))
                 *kernel-fuel* (fuel-budget-allowance b))))))
  (error 'lamedh-fuel-exhausted))

(defun fuel-exhausted-p ()
  (and *fuel-budget* (fuel-budget-exhausted *fuel-budget*)))

(defun fuel-grantable (left)
  "The most that a budget with LEFT units may hand to a nested fence or a child."
  (- left (floor left 64)))

(defun fuel-amount-p (n) (and (integerp n) (>= n 0)))

(defspecial "WITH-FUEL" (args env whole)
  (declare (ignore whole))
  (when (null args) (lamedh-error "with-fuel requires a budget and body"))
  (destructuring-bind (n-form &rest body) args
    (let ((n (leval n-form env)))
      (unless (fuel-amount-p n)
        (lamedh-error (format nil "with-fuel: budget must be a non-negative integer, got ~A"
                              (err-val n))))
      (let* ((left *kernel-fuel*)
             (grant (if left (min n (fuel-grantable left)) n))
             (budget (make-fuel-budget :armed :fence :parent *fuel-budget*
                                       :enclosing-left (and left (- left grant))))
             (unused 0)
             (exhausted nil)
             (result nil))
        ;; Each exit path returns the unused units; what cleanup used after
        ;; exhaustion is taken from the enclosing budget.
        (unwind-protect
             (handler-case
                 (let ((*kernel-fuel* grant) (*fuel-budget* budget))
                   (unwind-protect (setf result (progn-eval body env))
                     (setf unused *kernel-fuel*)))
               (lamedh-fuel-exhausted () (setf exhausted t)))
          (when left
            (setf *kernel-fuel*
                  (max 0 (- (+ (fuel-budget-enclosing-left budget) unused)
                            (fuel-budget-allowance budget))))))
        (when exhausted (lamedh-error "fuel exhausted (kernel step budget)"))
        (done result)))))

(defun fuel-set (n)
  "KERNEL-FUEL-SET!: returns the previous count. A program may lower a budget
that something else imposed, never raise or disarm it (F5)."
  (let ((previous *kernel-fuel*))
    (cond
      ((and previous (eq (fuel-budget-armed *fuel-budget*) :fence))
       (unless (and n (<= n previous))
         (lamedh-error "kernel-fuel-set!: cannot widen or disarm inside a fuel fence"))
       (setf *kernel-fuel* n))
      (t (setf *fuel-budget* (and n (make-fuel-budget :armed :program))
               *kernel-fuel* n)))
    previous))

(defun fuel-take-for-child (requested)
  "Take a child's budget from the current one (F7); NIL asks for as much as
possible. Returns the child's units, or NIL for no limit, and the budget that
paid, if one is armed."
  (if (null *kernel-fuel*)
      (values requested nil)
      (let* ((most (fuel-grantable *kernel-fuel*))
             (grant (if requested (min requested most) most)))
        (decf *kernel-fuel* grant)
        (values grant *fuel-budget*))))

(defun fuel-refund (payer units)
  "Return UNITS that a child did not use to the budget PAYER (F7). They are lost
if that budget has ended or is exhausted."
  (when (and payer (not (fuel-budget-exhausted payer)))
    (if (eq payer *fuel-budget*)
        (incf *kernel-fuel* units)
        ;; The payer's units are held by the next budget in.
        (loop for b = *fuel-budget* then (fuel-budget-parent b)
              while b
              when (eq (fuel-budget-parent b) payer)
                do (incf (fuel-budget-enclosing-left b) units) (return)))))

(defun lc-usable-p (fn args)
  "Can a call with ARGS run FN's compiled code? Not under a fuel budget, because
compiled code does not count its steps."
  (and (lambda-obj-compiled fn) (null *kernel-fuel*) (lc-arity-ok-p fn args)))

(defspecial "WITH-CAPABILITIES" (args env whole)
  (declare (ignore whole))
  (destructuring-bind (caps-form &rest body) args
    (let* ((requested (mapcar (lambda (c) (if (symbolp c) (symbol-name c) c)) (leval caps-form env)))
           (new-mask (if (eq *capability-mask* :all) requested
                         (intersection *capability-mask* requested :test #'string=))))
      (done (let ((*capability-mask* new-mask)) (progn-eval body env))))))

(defspecial "DEFSTRUCT-TYPED" (args env whole)
  "(DEFSTRUCT-TYPED name (field type)...) -- the native-record kernel
primitive DEFRECORD's compiled tier expands into. In this port every
record uses the same LAMEDH-STRUCT representation (see the \"Records\"
section above), so this just declares the schema and installs a
constructor, field accessors, and mutating setters -- each given a
DECLARED type scheme, exactly as the reference implementation's compiled
tier does."
  (destructuring-bind (name . field-specs) args
    ;; The types are checked at each evaluation (docs/fuel.md F8).
    (when *kernel-fuel* (charge-value whole :tree))
    (record-declare* name field-specs)
    (let ((ctor (lsym (concatenate 'string "MAKE-" (symbol-name name)))))
      (env-set-local env ctor
                     (priced-constructor (lambda (&rest vals) (apply #'record-new* name vals))))
      (declare-type!* ctor (list (lsym "->") (mapcar #'cadr field-specs) name)))
    (dolist (spec field-specs)
      (let* ((field (car spec))
             (getter (lsym (concatenate 'string (symbol-name name) "-" (symbol-name field))))
             (setter (lsym (concatenate 'string "SET-" (symbol-name name) "-" (symbol-name field) "!"))))
        (env-set-local env getter (priced-accessor (lambda (self) (record-ref* self field)) 4))
        (declare-type!* getter (list (lsym "->") (list name) (cadr spec)))
        (env-set-local env setter
                       (priced-accessor (lambda (self val) (record-set!* self field val)) 5))))
    (done name)))

(defspecial "JIT-OPTIMIZE" (args env whole)
  "No-op in the SBCL port: no separate typed JIT exists here. Native
compilation happens uniformly, unconditionally, and untyped via SBCL's
own compiler at every LAMBDA/DEFUN -- see src/compile.lisp's
TRY-COMPILE-LAMBDA and the README's \"Ahead-of-time compilation\" section."
  (declare (ignore env whole))
  (done (car args)))

;;; DEFUN* -- the reference implementation's inferring definition form: it
;;; tries HM inference + typed compilation and, when that fails, silently
;;; falls back to a plain untyped function. With no checker here, that
;;; fallback is the only outcome, so DEFUN* parses the reference grammar
;;; (optional docstring; a classic arglist, or flat bare/`(p ty)` params;
;;; an optional return-type annotation; a non-empty body), discards the
;;; type annotations, and defines the function exactly as DEFUN would.

(defun defun*-type-p (form)
  "try_parse_ty_simple: a scalar type keyword, or (ARRAY <type>)."
  (cond ((and form (symbolp form))
         (member (symbol-name form) '("INT64" "FLOAT64" "BOOL" "CHAR" "U8" "BYTE" "BOXED") :test #'string=))
        ((consp form)
         (and (symbolp (car form)) (string= (symbol-name (car form)) "ARRAY")
              (consp (cdr form)) (null (cddr form)) (defun*-type-p (cadr form))))))

(defun defun*-flat-param (item)
  "The parameter name of a flat-style `p`, `(p)` or `(p ty)`, else NIL."
  (cond ((null item) nil)
        ((symbolp item) (and (not (defun*-type-p item)) item))
        ((and (consp item) (car item) (symbolp (car item))
              (or (null (cdr item))
                  (and (consp (cdr item)) (null (cddr item)) (defun*-type-p (cadr item)))))
         (car item))))

(defun defun*-classic-param (item)
  (cond ((and item (symbolp item)) item)
        ((and (consp item) (car item) (symbolp (car item))) (car item))
        ((consp item) (lamedh-error "defun*: parameter name must be a symbol"))
        (t (lamedh-error "defun*: malformed parameter"))))

(defspecial "DEFUN*" (args env whole)
  (when (null args) (lamedh-error "defun*: missing name"))
  (let ((name (car args)) (items (cdr args)) (doc nil) (params '()))
    (unless (and name (symbolp name)) (lamedh-error "defun*: name must be a symbol"))
    (when (stringp (car items)) (setf doc (pop items)))
    (let ((first (car items)))
      (cond ((and items (null first)) (pop items))
            ((and (consp first) (not (defun*-flat-param first)))
             (setf params (mapcar #'defun*-classic-param (pop items))))
            (t (loop for p = (and items (defun*-flat-param (car items)))
                     while p do (push p params) (pop items))
               (setf params (nreverse params)))))
    (when (and items (defun*-type-p (car items))) (pop items))
    (when (null items) (lamedh-error (format nil "defun*: ~A: no body forms" (symbol-name name))))
    (let ((form (list* (lsym "DEFUN") name params (if doc (cons doc items) items))))
      (cond
        ((null *kernel-fuel*) (tail form env))
        (t (charge-value whole :tree)
           (done (let ((m (env-resolve *global-env* (lsym "DEFUN"))))
                   (if (and (macro-obj-p m) (priced-definition-p m env))
                       (run-definition m form env)
                       (leval form env)))))))))

(defspecial "DEFUN-TYPED" (args env whole)
  "DEFUN-TYPED is the reference implementation's HM-checker/typed-JIT
entry point (SpecialForm::DefunTyped: elaborates a typed signature, then
hands a type-checked body to Cranelift) -- not ported here (see README's
\"The type checker\"): there is no HM checker in this port to elaborate
the signature against. Signaling a clear, named error here (rather than
leaving the name unbound, an opaque \"Unbound variable\" crash) is the
same honesty this port applies to CHECK-TYPE/SEE-TYPE/RECORD-COMPILED-P
elsewhere: DEFUN-TYPED genuinely cannot run in this port, and says so."
  (declare (ignore env whole))
  (let ((name (and (consp (car args)) (caar args))))
    (lamedh-error
     (format nil "DEFUN-TYPED (~A): not supported in this port -- no HM type checker exists here to elaborate the typed signature (see sbcl/README.md's \"The type checker\"); use ordinary DEFUN/DEFUN* instead" (or name "?")))))

;;; ---- PROG / RETURN / GO / WHILE / FOR -----------------------------------------

(defspecial "PROG" (args env whole)
  (declare (ignore whole))
  (let* ((var-list (car args)) (body (coerce (cdr args) 'vector))
         (prog-env (make-child-env env))
         (labels (make-hash-table :test 'eq)))
    (charge-names (length var-list))
    (dolist (v var-list) (env-set-local prog-env v nil))
    (dotimes (i (length body)) (when (symbolp (aref body i)) (setf (gethash (aref body i) labels) i)))
    (done
     (catch 'lamedh-prog-return
       (let ((pc 0))
         (loop
           (when (>= pc (length body)) (return nil))
           (let ((item (aref body pc)))
             (if (symbolp item)
                 (incf pc)
                 (let ((r (catch 'lamedh-prog-go (leval item prog-env) :lamedh-prog-next)))
                   (if (eq r :lamedh-prog-next)
                       (incf pc)
                       (let ((idx (gethash r labels)))
                         (if idx (setf pc idx) (lamedh-error (format nil "GO: label not found in PROG: ~A" r))))))))))))))

(defspecial "RETURN" (args env whole)
  (declare (ignore whole))
  (throw 'lamedh-prog-return (leval (car args) env)))

(defspecial "GO" (args env whole)
  (declare (ignore env whole))
  (throw 'lamedh-prog-go (car args)))

(defspecial "WHILE" (args env whole)
  (declare (ignore whole))
  (loop while (lamedh-truthy-p (leval (car args) env))
        do (dolist (f (cdr args)) (leval f env)))
  (done nil))

(defspecial "FOR" (args env whole)
  (declare (ignore whole))
  (destructuring-bind (spec &rest body) args
    (destructuring-bind (var start-form end-form &optional step-form) spec
      (let ((v (leval start-form env)) (end (leval end-form env))
            (step (if step-form (leval step-form env) 1))
            (for-env (make-child-env env)))
        (when (zerop step) (lamedh-error "for step must be non-zero"))
        (loop while (if (plusp step) (<= v end) (>= v end)) do
          (env-set-local for-env var v)
          (when (null body) (charge-kernel-fuel))
          (when *kernel-fuel* (charge-kernel-fuel-n (integer-blocks v)))
          (dolist (f body) (leval f for-env))
          (incf v step))
        (done nil)))))

;;; ---- LET / LET* -----------------------------------------------------------------

(defspecial "LET" (args env whole)
  (declare (ignore whole))
  (let* ((bindings (car args)) (body (wrap-progn (cdr args)))
         (let-env (make-child-env env))
         dyn-pairs)
    (dolist (b bindings)
      (let ((sym (car b)) (v (leval (cadr b) env)))
        (if (dynamic-sym-p sym) (push (cons sym v) dyn-pairs) (env-set-local let-env sym v))))
    (if dyn-pairs
        (done (progv (mapcar #'car dyn-pairs) (mapcar #'cdr dyn-pairs) (leval body let-env)))
        (tail body let-env))))

(defun let*-run (bindings let-env body)
  "Bind LET* bindings sequentially, each in the extent established by the
previous ones (so a later binding referencing an earlier DYNAMIC one sees
its shallow-bound value), then evaluate BODY."
  (if (null bindings)
      (leval body let-env)
      (destructuring-bind (sym val-form) (car bindings)
        (let ((v (leval val-form let-env)))
          (if (dynamic-sym-p sym)
              (progv (list sym) (list v) (let*-run (cdr bindings) let-env body))
              (progn (env-set-local let-env sym v) (let*-run (cdr bindings) let-env body)))))))

(defspecial "LET*" (args env whole)
  (declare (ignore whole))
  (let* ((bindings (car args)) (body (wrap-progn (cdr args))) (let-env (make-child-env env)))
    (if (some (lambda (b) (dynamic-sym-p (car b))) bindings)
        (done (let*-run bindings let-env body))
        (progn (dolist (b bindings) (env-set-local let-env (car b) (leval (cadr b) let-env)))
               (tail body let-env)))))

;;; ---- BLOCK / RETURN-FROM / CATCH / THROW / UNWIND-PROTECT / HANDLER-CASE -------

(defspecial "BLOCK" (args env whole)
  (declare (ignore whole))
  (done (catch (car args) (progn-eval (cdr args) env))))

(defspecial "RETURN-FROM" (args env whole)
  (declare (ignore whole))
  (throw (car args) (leval (cadr args) env)))

(defvar *catch-frames* nil
  "The CATCH forms being evaluated, innermost first, as conses whose car is the
tag. The cons is the CL catch tag, because a Lamedh tag is compared by value.")

(defspecial "CATCH" (args env whole)
  (declare (ignore whole))
  (let ((frame (list (leval (car args) env))))
    (done (catch frame
            (let ((*catch-frames* (cons frame *catch-frames*))) (progn-eval (cdr args) env))))))

(defspecial "THROW" (args env whole)
  (declare (ignore whole))
  (let ((tag (leval (car args) env)) (value (leval (cadr args) env)))
    ;; Each CATCH that the throw reaches compares the tags, at a price.
    (dolist (frame *catch-frames*)
      (when (paid-equal (car frame) tag) (throw frame value)))
    (lamedh-error (format nil "throw: no catch for tag ~A" (err-val tag)))))

(defun run-cleanup (form env)
  "Evaluate a cleanup form of UNWIND-PROTECT. An error, throw or other exit out
of it is discarded (KERNEL.md Part VI). True if it ran out of fuel, which is not
discarded (docs/fuel.md F4)."
  (let ((exhausted nil))
    (block cleanup
      (unwind-protect
           (handler-case (leval form env)
             (lamedh-fuel-exhausted () (setf exhausted t))
             ((or error storage-condition) () nil))
        ;; RETURN-FROM here stops whatever is leaving: a throw of the program,
        ;; but not the end of the process.
        (unless sb-sys:*exit-in-progress* (return-from cleanup))))
    exhausted))

(defspecial "UNWIND-PROTECT" (args env whole)
  (declare (ignore whole))
  (let ((exhausted nil))
    (done
     (unwind-protect (leval (car args) env)
       ;; Every cleanup form runs, and the body's outcome stands unless one of
       ;; them exhausts the budget.
       (dolist (f (cdr args))
         (when (run-cleanup f env) (setf exhausted t)))
       (when exhausted (error 'lamedh-fuel-exhausted))))))

(defun lamedh-condition-lisp-value (c)
  (lamedh-condition-value c))

(defspecial "HANDLER-CASE" (args env whole)
  (declare (ignore whole))
  (let* ((protected (car args)) (clause (cadr args)))
    (unless (and clause (eq (car clause) (lsym "ERROR")))
      (lamedh-error "handler-case: only an (error (var) ...) clause is supported"))
    (let ((var (caadr clause)) (handler-body (cddr clause)))
      (done
       (handler-case (leval protected env)
         (lamedh-unbound-variable (c)
           (let ((henv (make-child-env env)))
             (env-set-local henv var
                             (make-lamedh-error-obj
                              :message (format nil "Unbound variable: ~A" (lamedh-unbound-variable-name c))))
             (progn-eval handler-body henv)))
         (lamedh-condition (c)
           (let ((henv (make-child-env env)))
             (env-set-local henv var (lamedh-condition-lisp-value c))
             (progn-eval handler-body henv)))
         ((or error storage-condition) (c)
           ;; Catch-all: any other CL condition of type ERROR that escapes a
           ;; builtin (division by zero, a wrong-type argument, ...) is
           ;; still catchable as a Lamedh error, carrying its report string.
           ;; STORAGE-CONDITION (control stack or heap exhausted) is not an
           ;; ERROR in CL, but in Lamedh it must be catchable like one: it is
           ;; the backstop should native recursion (a compiled lambda, a
           ;; builtin) outrun the *EVAL-DEPTH-LIMIT* guard.
           (let ((henv (make-child-env env)))
             (env-set-local henv var (make-lamedh-error-obj :message (condition-text c)))
             (progn-eval handler-body henv))))))))

;;; ============================================================================
;;; Records (DEFRECORD/DEFSTRUCT-TYPED's runtime representation)
;;; ============================================================================
;;;
;;; One runtime representation for every record, matching the reference
;;; implementation's StructObj: LAMEDH-STRUCT (defined in reader.lisp, ahead
;;; of the #S(...) literal reader) holds a brand (type-name symbol) and a
;;; values vector. A global schema registry maps a brand to its ordered
;;; field-name list so RECORD-REF/RECORD-WITH can resolve a field name to a
;;; vector index. This port has no separate "compiled tier": every record,
;;; whether DEFRECORD chose the compiled or dynamic tier in the reference
;;; implementation, is represented and accessed identically here -- see
;;; sbcl/README.md.

(defvar *record-schemas* (make-hash-table :test 'eq)
  "Brand (symbol) -> ordered list of field-name symbols.")

(defun record-declare* (name field-specs)
  (setf (gethash name *record-schemas*) (mapcar #'car field-specs))
  name)

(defun record-field-index (brand field)
  (or (position field (gethash brand *record-schemas*))
      (lamedh-error (format nil "record ~A has no field ~A" brand field))))

(defun record-new* (brand &rest values)
  (make-lamedh-struct :type-name brand :values (coerce values 'simple-vector)))

(defun record-ref* (self field)
  (unless (lamedh-struct-p self) (lamedh-error (format nil "RECORD-REF: not a record: ~A" (err-val self))))
  (svref (lamedh-struct-values self) (record-field-index (lamedh-struct-type-name self) field)))

(defun record-set!* (self field val)
  (setf (svref (lamedh-struct-values self) (record-field-index (lamedh-struct-type-name self) field)) val))

(defun record-with* (self &rest kvs)
  (let ((new (copy-seq (lamedh-struct-values self))) (brand (lamedh-struct-type-name self)))
    (loop for (k v) on kvs by #'cddr do (setf (svref new (record-field-index brand k)) v))
    (make-lamedh-struct :type-name brand :values new)))

(defun record-brand* (v) (and (lamedh-struct-p v) (lamedh-struct-type-name v)))
(defun record-fields* (v) (and (lamedh-struct-p v) (coerce (lamedh-struct-values v) 'list)))

;;; ============================================================================
;;; The (approximated) type-checker surface
;;; ============================================================================
;;;
;;; This port does not implement the reference implementation's HM type
;;; checker (src/check.rs): the declared-scheme axiom system it works
;;; alongside (DECLARE-TYPE!/SEE-TYPE) is preserved honestly instead of
;;; faked as fully verified -- see sbcl/README.md. DECLARE-TYPE! is exactly
;;; what its name says even in the reference implementation: an axiom
;;; trusted at call sites, not derived from the body, so reporting every
;;; declared symbol as DECLARED (never TYPED/CHECKED, which promise
;;; body-derived verification this port cannot perform) is accurate, not
;;; optimistic.

(defvar *declared-types* (make-hash-table :test 'eq))

(defun declare-type!* (name scheme) (setf (gethash name *declared-types*) scheme) name)

(defun see-type* (name)
  (let ((scheme (gethash name *declared-types*)))
    (if scheme
        (list (lsym "DECLARED") scheme)
        (list (lsym "DYNAMIC") "not statically checked in this port (no HM checker implemented)"))))

;;; ============================================================================
;;; The evaluator
;;; ============================================================================

(declaim (inline charge-kernel-fuel))
(defun charge-kernel-fuel ()
  (when *kernel-fuel*
    (if (<= *kernel-fuel* 0)
        (fuel-exhaust)
        (decf *kernel-fuel*))))

(declaim (inline charge-kernel-fuel-n))
(defun charge-kernel-fuel-n (n)
  "Charge N units at once. A charge that the budget cannot pay exhausts it."
  (when *kernel-fuel*
    (if (> n *kernel-fuel*)
        (fuel-exhaust)
        (decf *kernel-fuel* n))))

(defun expand-macro-call (m arg-forms)
  (let* ((menv (make-child-env (macro-obj-env m)))
         (dyn (bind-params menv (macro-obj-params m) (macro-obj-rest m) arg-forms "macro")))
    (let ((expansion (with-dyn-pairs dyn (leval (macro-obj-body m) menv))))
      ;; New code (docs/fuel.md F9). This host expands a call each time that it
      ;; is evaluated, so it is paid for each time.
      (charge-tree expansion)
      expansion)))

(defparameter *eval-depth-limit* 10000
  "Maximum number of nested LEVAL calls before a catchable Lamedh error is
signalled instead of exhausting SBCL's control stack -- the reference
implementation's DEFAULT_EVAL_DEPTH_LIMIT (src/evaluator/core.rs). Trampoline
iterations (tail calls) do not count; only genuine nesting does. The host must
run with a control stack large enough for this bound to be reached first (see
README.md, --control-stack-size).")

(defvar *eval-depth* 0
  "Current LEVAL nesting depth. Rebound (not mutated) on every counted LEVAL
entry, so every exit path -- normal return, non-local exit, a caught error --
restores it, and each SB-THREAD thread counts its own depth.")

(declaim (type fixnum *eval-depth* *eval-depth-limit*))

(defun leval (form env)
  ;; An atom (a symbol or a constant) evaluates without recursing, so it
  ;; cannot deepen the stack and skips the depth binding -- most LEVAL calls
  ;; are on atoms (arguments, operators), and the special binding is the
  ;; guard's whole cost.
  (if (atom form)
      (leval-1 form env)
      (let ((*eval-depth* (1+ *eval-depth*)))
        (when (> *eval-depth* *eval-depth-limit*)
          (lamedh-error
           (format nil "recursion limit exceeded (~D eval frames); rewrite iteratively or raise it with set_eval_depth_limit"
                   *eval-depth-limit*)))
        (leval-1 form env))))

(declaim (inline macro-operator))
(defun macro-operator (op env)
  "Under a budget, the macro that the symbol OP names, if it names one: the
operator of a macro call is not evaluated, so it costs no step."
  (and *kernel-fuel* op (symbolp op) (not (self-evaluating-symbol-p op)) (env-boundp env op)
       (let ((v (env-resolve env op))) (and (macro-obj-p v) v))))

(defun leval-1 (form env)
  (loop
    (charge-kernel-fuel)
    (cond
      ((null form) (return nil))
      ((symbolp form)
       (return (cond ((self-evaluating-symbol-p form) form)
                     (t (when *kernel-fuel* (charge-made-passed env form))
                        (env-resolve env form)))))
      ((not (consp form)) (return form))
      (t
       (let ((op (car form)) (rest (cdr form)))
         (let ((sf (special-form-handler op)))
           (if sf
               (multiple-value-bind (kind a b) (funcall sf rest env form)
                 (if (eq kind :tail)
                     (setf form a env b)
                     (return a)))
               (let ((fn (or (macro-operator op env) (leval op env))))
                 (cond
                   ((macro-obj-p fn)
                    (if (priced-definition-p fn env)
                        (return (run-definition fn form env))
                        (setf form (expand-macro-call fn rest))))
                   ((vau-obj-p fn)
                    (let ((new-env (make-child-env (vau-obj-env fn))))
                      (env-set-local new-env (vau-obj-operands-sym fn) rest)
                      (env-set-local new-env (vau-obj-env-sym fn) env)
                      (setf form (vau-obj-body fn) env new-env)))
                   ((fexpr-obj-p fn)
                    (let ((new-env (make-child-env (fexpr-obj-env fn)))
                          (params (fexpr-obj-params fn)))
                      (cond
                        ((and params (null (cdr params)))
                         (if (dynamic-sym-p (car params))
                             (return (progv (list (car params)) (list rest)
                                       (leval (fexpr-obj-body fn) new-env)))
                             (progn (env-set-local new-env (car params) rest)
                                    (setf form (fexpr-obj-body fn) env new-env))))
                        (t
                         (let ((dyn (bind-params new-env params nil rest "fexpr")))
                           (if dyn
                               (return (with-dyn-pairs dyn (leval (fexpr-obj-body fn) new-env)))
                               (setf form (fexpr-obj-body fn) env new-env)))))))
                   (t
                    (let ((eval-args (loop for a in rest collect (leval a env))))
                      (cond
                        ((lambda-obj-p fn)
                         (if (lc-usable-p fn eval-args)
                             ;; As in LAPPLY-FN: compiled code runs with
                             ;; its closure's environment current, so
                             ;; env-sensitive builtins target that
                             ;; world, not the caller's (issue #797).
                             (return (let ((*current-env* (lambda-obj-env fn)))
                                       (funcall (lambda-obj-compiled fn) eval-args)))
                             (let ((new-env (make-child-env (lambda-obj-env fn))))
                               (let ((dyn (bind-params new-env (lambda-obj-params fn) (lambda-obj-rest fn)
                                                        eval-args "lambda")))
                                 (if dyn
                                     (return (with-dyn-pairs dyn (leval (lambda-obj-body fn) new-env)))
                                     (setf form (lambda-obj-body fn) env new-env))))))
                        ((functionp fn) (return (let ((*current-env* env)) (apply-native fn eval-args))))
                        (t (lamedh-error
                            (format nil "not a function: ~A" (err-val fn))))))))))))))))
