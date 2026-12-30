;;; 46-hm-check.lisp -- the PORTABLE Hindley-Milner type checker, in Lamedh
;;; (issue #451).
;;;
;;; ---- what this is ---------------------------------------------------------
;;;
;;; A complete port of the reference implementation's native HM checker --
;;; `src/jit/infer.rs` (the inference substrate), `src/jit/types.rs` (the type
;;; vocabulary), `src/jit/elaboration.rs` in its CHECKING mode (the
;;; bidirectional elaborator over real Lamedh surface syntax), and
;;; `src/jit/registry.rs`'s declaration plane (the struct / variant / generic /
;;; declared-scheme / protocol-instance tables) -- into portable Lamedh source,
;;; operating on Lamedh code-as-data exactly the way `lib/23-match.lisp`'s
;;; pattern matcher and `lib/24-rules.lisp`'s rulebook optimizer already do.
;;;
;;; None of that logic has any host dependency: no representation access, no
;;; native syscalls, nothing Rust-specific. That is what makes it a better fit
;;; as ONE shared library than as native code duplicated in every host language
;;; a Lamedh port targets (the SBCL port, #449, is the immediate second
;;; consumer, and the reason #451 exists).
;;;
;;; Also ported (section 7b): the TYPING half of `elaboration.rs`'s CODEGEN
;;; mode (`checking: false`) together with `Infer::resolve`, the
;;; compileable-type GATE -- the decision the kernel makes about whether a
;;; function is admitted to native code, and under which monomorphic
;;; signature. Section 10 exposes it as HM-COMPILE-VERDICT (one function) and
;;; HM-COMPILE-GROUP (a group with pinned signatures); lib/47-typed-island.lisp
;;; builds the typed-island front end on those.
;;;
;;; What is deliberately NOT ported: everything downstream of the decision --
;;; `Core` emission, Cranelift native codegen, the stride/inline layout
;;; rewrites, the membrane. Those are, by definition, host-specific
;;; machine-code concerns; a portable Lamedh library cannot and should not
;;; emit them. Deciding is portable; lowering is the kernel's.
;;;
;;; ---- how it is wired in ---------------------------------------------------
;;;
;;; Not a library nobody calls. Section 9 wraps the five declaration entry
;;; points the checker's registry is fed through -- `declare-type!`,
;;; `record-declare`, `variant-declare`, `declare-instance!`,
;;; `declare-protocol-dispatch!` -- so every call ALREADY in the standard
;;; library feeds the portable registry in lockstep with the host's own:
;;;
;;;   - `defrecord` (lib/20-condensation.lisp), both tiers -- the dynamic and
;;;     parametric tiers through `record-declare`, and the compiled tier
;;;     (which expands to the host-only `defstruct-typed` special form)
;;;     through an explicit `hm-declare-record!` in `record-expansion`;
;;;   - `defvariant` (lib/25-variants.lisp) through `variant-declare` and its
;;;     constructors' `record-declare`s;
;;;   - `defprotocol`/`definstance` (lib/29-protocols.lisp) through
;;;     `declare-instance!`/`declare-protocol-dispatch!`;
;;;   - lib/28-types.lisp's whole axiom table through `declare-type!`.
;;;
;;; `defun` reaches this file through `$defun-auto-compile` (lib/00-core.lisp),
;;; the one door every definition in the language routes through: it calls
;;; `$HM-ON-DEFUN`, which under `(hm-check-policy! 'eager)` checks the
;;; definition on the spot. Verdicts are never cached -- see section 9's "why
;;; there is no verdict cache".
;;;
;;; And `condense-verdict` (lib/20-condensation.lisp) is the seam through
;;; which the condensation layer's honesty machinery -- `condense-classify`,
;;; the dynamic frontier, `edit!`'s type barrier -- consumes THIS checker's
;;; verdicts, on every host.
;;;
;;; That load order is why this file loads early (right after
;;; `21-cl-compat.lisp`, ahead of `20-condensation.lisp`): the wrappers have to
;;; be installed before the first declaration is made. `STDLIB_SOURCES`' order
;;; is explicit rather than numeric, as `20-condensation.lisp` itself already
;;; demonstrates.
;;;
;;; No new host hook was needed for any of it. The two pieces of reflection
;;; this checker needs -- a callee's parameters and body, and (optionally) a
;;; natively typed function's monomorphic signature -- come from `see-source`
;;; and `signature`, primitives that already existed.
;;;
;;; ---- fidelity discipline --------------------------------------------------
;;;
;;; Every rule below mirrors its native counterpart deliberately, including
;;; the native checker's own gradual-typing choices, so both hosts agree:
;;;
;;;   - `HM-WALK`/`HM-OCCURS-P`/`HM-BIND!`/`HM-UNIFY!` mirror `Infer::{walk,
;;;     occurs, bind, unify}`, arm for arm and in the same order (`any` is
;;;     checked BEFORE variable binding). In checking mode the arguments have a
;;;     direction, value then expectation (#792);
;;;   - `HM-UNIFY-ROWS!` mirrors `Infer::unify_rows` (Remy-style rows) and
;;;     `HM-UNIFY-FIELDS-ROW!` mirrors `Infer::unify_fields_row` -- nominal
;;;     records and applied parametric records SUBSUME into row types, which is
;;;     what `lib/20-condensation.lisp`'s row-typed accessors depend on;
;;;   - `HM-GENERALIZE`/`HM-GENERALIZE-AVOIDING`/`HM-INSTANTIATE` mirror
;;;     `Infer::{generalize, generalize_avoiding, instantiate}`;
;;;   - `HM-RENDER-SCHEME` mirrors `scheme_name`/`ty_name_vars`/`ty_name`
;;;     exactly, so a rendered scheme is character-for-character the sexpr the
;;;     native `SEE-TYPE` reports and `CONDENSE-VACUOUS-P` already classifies;
;;;   - `HM-ELAB` and its `HM-ELAB-*` rules mirror `Cx::elab`'s dispatch table
;;;     under `checking: true`, INCLUDING which heads the native checker does
;;;     not model (`WHILE`, `LET*`, the float intrinsics, the
;;;     compiled bitwise family) and therefore routes through the ordinary call
;;;     path to a declared scheme or the gradual `any` frontier. Reproducing
;;;     those non-rules is as load-bearing as reproducing the rules: a checker
;;;     that "improved" on them would disagree with the reference host.
;;;
;;; ---- the honesty rule -----------------------------------------------------
;;;
;;; A construct outside this checker's coverage reports `ANY` (the gradual
;;; frontier) inside a type, and `DYNAMIC` as a whole-function verdict. Neither
;;; is a claim of type safety in either direction -- exactly the discipline the
;;; SBCL port's axiom-only `SEE-TYPE` already keeps. Nothing here ever reports
;;; `CHECKED` for something it did not actually check.
;;;
;;; ---- type representation --------------------------------------------------
;;;
;;;   int64 float64 float32 bool char symbol string any
;;;                                                 scalars (bare symbols)
;;;   s8 u8 s16 u16 s32 u32 u64                     integers of a declared
;;;                                                  width (#821; s64 = int64)
;;;   boxed                                         an opaque, compileable
;;;                                                  handle to any value (#476)
;;;   (tvar N)                                      type variable
;;;   (-> (T ...) R)                                arrow
;;;   (list T) / (array T)                          homogeneous containers
;;;   (pair A B)                                    cons cell, halves typed
;;;   (record ((label . T) ...) REST)               row: REST is NIL (closed),
;;;                                                  a (tvar N) (open), or --
;;;                                                  before flattening --
;;;                                                  another record
;;;   (struct NAME)                                 nominal branded record
;;;   (variant NAME)                                declared sum union
;;;   (app NAME (T ...))                            applied parametric nominal
;;;
;;; A scheme is `(forall (id ...) TY)` with raw integer ids, as
;;; `Infer::generalize` produces; `HM-RENDER-SCHEME` renders one for display
;;; with a, b, c ... standing in for the bound ids.
;;;
;;; ---- verdicts -------------------------------------------------------------
;;;
;;;   (checked SCHEME)     well-typed; SCHEME is the rendered principal type
;;;   (declared SCHEME)    an axiom asserted via DECLARE-TYPE!, not derived
;;;   (type-error "msg")   a genuine clash
;;;   (dynamic "reason")   outside coverage -- NOT a safety claim either way

;;; ==========================================================================
;;; 1. The declaration plane: the portable mirror of `Jit`'s registry.
;;; ==========================================================================
;;;
;;; `src/jit/registry.rs` keeps six maps that the CHECKER (never codegen)
;;; consults: `structs`, `variants`, `generics`, `declared`,
;;; `protocol_instances`, `protocol_dispatch`. They are populated entirely from
;;; the Lisp layer -- `record-declare`, `variant-declare`, `declare-type!`,
;;; `declare-instance!`, `declare-protocol-dispatch!` -- so mirroring them here
;;; needs no new host hook at all: this file wraps those same entry points (see
;;; section 9) and every existing call site in `lib/20-condensation.lisp`,
;;; `lib/25-variants.lisp`, `lib/28-types.lisp` and `lib/29-protocols.lisp`
;;; feeds both planes in lockstep.

(def $hm-structs (make-hash-table))     ; NAME -> ((FIELD . ty) ...)
(def $hm-variants (make-hash-table))    ; NAME -> (CTOR ...)
(def $hm-generics (make-hash-table))    ; NAME -> (arity fields ctors variant)
(def $hm-declared (make-hash-table))    ; NAME -> scheme
(def $hm-protocols (make-hash-table))   ; NAME -> (scheme ...)
(def $hm-pdispatch (make-hash-table))   ; NAME -> index

(defun hm-struct-def (name)
  "Field alist of the nominal record NAME, or NIL when it is not registered.
An EMPTY registered record is distinguished from an unregistered one by
HM-STRUCT-P (a provisional/forward-declared brand has no fields yet)."
  (gethash $hm-structs name))

(defun hm-struct-p (name)
  (has-key-p $hm-structs name))

(defun hm-variant-p (name)
  (has-key-p $hm-variants name))

(defun hm-variant-ctors (name)
  (gethash $hm-variants name))

(defun hm-generic-p (name)
  (has-key-p $hm-generics name))

(defun hm-generic-def (name)
  (gethash $hm-generics name))

(defun hm-generic-arity (def) (nth 0 def))
(defun hm-generic-fields (def) (nth 1 def))
(defun hm-generic-ctors (def) (nth 2 def))
(defun hm-generic-variant (def) (nth 3 def))

(defun hm-declared-scheme (name)
  (gethash $hm-declared name))

(defun hm-protocol-p (name)
  (has-key-p $hm-protocols name))

(defun hm-protocol-instances (name)
  (gethash $hm-protocols name))

(defun hm-protocol-dispatch-index (name)
  (let ((hit (gethash $hm-pdispatch name)))
    (if hit hit 0)))

;;; Type words a bare field type must never be turned into a forward stub for
;;; -- either the declared-type parser resolves them itself (the scalars,
;;; string, symbol, any) or they are structural heads. Mirrors exactly the
;;; reserved set inside `Jit::declare_record`'s two-phase registration, so a
;;; field type outside it becomes a provisional empty record on BOTH sides.
(def $hm-reserved-type-names
  '(int64 float64 float32 bool char s8 u8 s16 u16 s32 u32 s64 u64 byte symbol string
    any list array pair record))

;;; ==========================================================================
;;; 2. Inference state: fresh variables, substitution, per-run memo tables.
;;; ==========================================================================
;;;
;;; One STATE per check, threaded explicitly (never a global), so independent
;;; checks share no variables or bindings. Mirrors `Infer` plus the per-run
;;; fields `Cx` carries (`derived`, `assumptions`, `avoid_gen`).

(defun hm-new-state ()
  "A fresh checker state."
  (let ((st (make-hash-table)))
    (sethash st 'counter 0)
    (sethash st 'subst (make-hash-table))
    ;; The variables bound so far, newest first, so that a trial unification
    ;; can be undone (HM-ROLLBACK!); a (NUM . v) entry is a numeric mark.
    (sethash st 'trail nil)
    ;; The variables that stand for a numeric type only (#792).
    (sethash st 'numeric (make-hash-table))
    ;; Slots found to receive a value their type does not cover, or that code
    ;; the checker cannot read may assign. Mirrors `Cx::reassigned`.
    (sethash st 'reassigned nil)
    ;; What earlier attempts at the same code found (#792); it outlives them,
    ;; or nested repeats would multiply. WIDENED maps a binding form or a
    ;; function name to the variables that must be ANY, POLICY a function name
    ;; to the WIDEN-VARS value that accepts it. Mirrors `Attempts`.
    (sethash st 'widened nil)
    (sethash st 'policy nil)
    ;; Parameters, as (FUNCTION . POSITION), that a call from within the
    ;; function gave an unknown value although their type is specific.
    (sethash st 'open nil)
    ;; Which variables that meet a lone constructor in a join become its
    ;; variant: those a caller chooses (PARAMS), ALL or NOTHING; and whether
    ;; that was ever asked. Mirrors `Infer::widen_vars`.
    (sethash st 'widen-vars 'params)
    (sethash st 'met-ctor nil)
    ;; The parameter variables of the functions being checked.
    (sethash st 'params nil)
    ;; How many functions are being checked, which of them each assumption
    ;; belongs to, and the outermost one the derivation in flight relied on.
    ;; TAINTED lists the memoized schemes that relied on an enclosing one,
    ;; newest first: they are forgotten when what they saw is undone.
    (sethash st 'depth 0)
    (sethash st 'depths (make-hash-table))
    (sethash st 'relied 1000000000)
    (sethash st 'tainted nil)
    ;; Memo of schemes derived on demand through the resolver. A recorded NIL
    ;; (as the marker DYNAMIC) means "could not be derived" so it is not
    ;; re-attempted; such calls stay gradual, mirroring `Cx::derived`.
    (sethash st 'derived (make-hash-table))
    ;; Monotype arrow assumptions for callees being checked up-stack (self and
    ;; mutual recursion), consulted before re-entering the resolver so cycles
    ;; terminate. Mirrors `Cx::assumptions`.
    (sethash st 'assumptions (make-hash-table))
    ;; Type-variable ids of enclosing in-flight checks; a nested callee's
    ;; scheme generalizes AVOIDING these. Mirrors `Cx::avoid_gen`.
    (sethash st 'avoid nil)
    ;; MODE is CHECKING (the default: `Cx` with `checking: true`) or CODEGEN
    ;; (`checking: false` -- the compileable-type GATE, section 7b). REGISTRY
    ;; is the codegen-mode stand-in for `Jit::by_name`: NAME -> monotype arrow
    ;; of every function the run may call natively (the in-flight group, see
    ;; HM-COMPILE-GROUP). NIL in checking mode.
    (sethash st 'mode 'checking)
    (sethash st 'registry nil)
    st))

(defun hm-codegen-state ()
  "A fresh checker state in CODEGEN mode, with an empty call registry."
  (let ((st (hm-new-state)))
    (sethash st 'mode 'codegen)
    (sethash st 'registry (make-hash-table))
    st))

(defun hm-codegen-p (state)
  (eq (gethash state 'mode) 'codegen))

(defun hm-registry-arrow (state name)
  "NAME's monotype arrow in STATE's call registry, or NIL."
  (let ((reg (gethash state 'registry)))
    (if reg (gethash reg name) nil)))

(defun hm-fresh (state)
  "A fresh, currently-unbound type variable. Mirrors Infer::fresh."
  (let ((n (gethash state 'counter)))
    (sethash state 'counter (+ n 1))
    (list 'tvar n)))

(defun hm-tvar-p (ty)
  (and (consp ty) (eq (car ty) 'tvar)))

(defun hm-tag (ty)
  (if (consp ty) (car ty) nil))

(defun hm-walk (state ty)
  "Follow the substitution to TY's representative: chase a bound variable's
chain until reaching a non-variable or an unbound variable. Shallow -- it does
not descend into a compound type's components. Mirrors Infer::walk."
  (if (hm-tvar-p ty)
      (let ((bound (gethash (gethash state 'subst) (cadr ty))))
        (if bound (hm-walk state bound) ty))
      ty))

(defun hm-occurs-p (state v ty)
  "Does variable id V occur anywhere in TY under the current substitution?
The occurs-check that keeps HM-BIND! from building an infinite type such as
a = (list a). Mirrors Infer::occurs -- note VARIANT and STRUCT contain no
variables (a variant is a set of brand names; a struct's fields are declared
monotypes), exactly as the native arms have it."
  (let ((w (hm-walk state ty)))
    (cond
      ((hm-tvar-p w) (= v (cadr w)))
      ((eq (hm-tag w) '->)
       (or (exists (lambda (p) (hm-occurs-p state v p)) (cadr w))
           (hm-occurs-p state v (caddr w))))
      ((member (hm-tag w) '(list array)) (hm-occurs-p state v (cadr w)))
      ((eq (hm-tag w) 'pair)
       (or (hm-occurs-p state v (cadr w)) (hm-occurs-p state v (caddr w))))
      ((eq (hm-tag w) 'app)
       (exists (lambda (a) (hm-occurs-p state v a)) (caddr w)))
      ((eq (hm-tag w) 'record)
       (or (exists (lambda (f) (hm-occurs-p state v (cdr f))) (cadr w))
           (and (caddr w) (hm-occurs-p state v (caddr w)))))
      (t nil))))

(defun hm-bind! (state v ty)
  "Bind variable id V to TY, rejecting a cyclic binding. Mirrors Infer::bind."
  (if (hm-occurs-p state v ty)
      (error (concat "occurs-check: type variable ?" (princ-to-string v)
                     " occurs in itself"))
      (progn (if (hm-numeric-var-p state v) (hm-require-numeric! state ty) nil)
             (sethash (gethash state 'subst) v ty)
             (sethash state 'trail (cons v (gethash state 'trail)))
             nil)))

(defun hm-force-any! (state v)
  "Force variable id V's binding to ANY, OVERWRITING any existing binding.
Mirrors Infer::force_any -- used only by the self-recursion honesty rule in
HM-CHECK-CALLEE, where V is a fresh, definition-scoped variable."
  (sethash (gethash state 'subst) v 'any))

;;; ==========================================================================
;;; 3. Unification.
;;; ==========================================================================

(defun hm-scalar-p (ty)
  (member ty $hm-scalar-words))

;;; Integers of a declared width (issue #821): the type words S8..U64 are
;;; scalars of their own, in annotations and in DECLARE-TYPE!; S64 is INT64. A sized literal is its
;;; type, an integer literal beside a sized operand takes its type (out of
;;; range is a definition-time error), and a width unifies only with itself.
(def $hm-sized-words '(s8 u8 s16 u16 s32 u32 u64))

;;; The word lists of the kind tests below, built once.
(def $hm-scalar-words (append $hm-sized-words '(int64 float64 float32 bool char symbol string any boxed)))
(def $hm-numeric-words (append $hm-sized-words '(int64 float64 float32 char any)))
(def $hm-non-list-words (append $hm-sized-words '(int64 float64 float32 bool char string symbol)))
(def $hm-comparable-words (append $hm-sized-words '(int64 char float64 float32)))
(def $hm-arith-words (append $hm-sized-words '(int64 float64 float32)))
(def $hm-word-types (append $hm-sized-words '(int64 float64 float32 bool char boxed)))
(def $hm-integer-words (append $hm-sized-words '(int64)))

;;; The range of each width, as (WORD LO HI); HI -1 means no i64 upper bound
;;; (U64 accepts every non-negative integer, and its max does not fit an
;;; i64 literal, so it is spelled as a string below).
(def $hm-sized-ranges
  '((s8 -128 127) (u8 0 255) (s16 -32768 32767) (u16 0 65535)
    (s32 -2147483648 2147483647) (u32 0 4294967295) (u64 0 -1)))

(def $hm-u64-max-str "18446744073709551615")

(defun hm-sized-word-p (w)
  "W when W is a declared-width type word, else NIL."
  (if (member w $hm-sized-words) w nil))

(defun hm-first-sized (state tys)
  "The declared width of the first of TYS that has one, else NIL."
  (cond ((null tys) nil)
        ((hm-sized-word-p (hm-walk state (car tys))) (hm-walk state (car tys)))
        (t (hm-first-sized state (cdr tys)))))

(defun hm-sized-range-str (w)
  (let ((row (assoc w $hm-sized-ranges)))
    (if (eq (caddr row) -1)
        (concat "0..=" $hm-u64-max-str)
        (concat (princ-to-string (cadr row)) "..=" (princ-to-string (caddr row))))))

(defun hm-check-sized-lit! (w n op)
  "Signal the definition-time error when integer literal N is out of range
for the declared width W beside an operand of OP. Mirrors Cx::check_sized_lit."
  (let ((row (assoc w $hm-sized-ranges)))
    (if (and row (>= n (cadr row)) (or (eq (caddr row) -1) (<= n (caddr row))))
        nil
        (error (concat "`" (princ-to-string op) "`: integer literal "
                       (princ-to-string n) " is out of range for "
                       (princ-to-string w) " (" (hm-sized-range-str w) ")")))))

;;; The `to-T`/`wrap-T`/`saturate-T` conversion builtins (issue #821):
;;; TO-S8 .. SATURATE-S64, an alist HEAD -> result type (INT64 for the S64
;;; targets, the width's word otherwise). Mirrors parse_int_conv_name plus
;;; IntConvSpec::result_ty.
(def $hm-int-conv-targets '(s8 u8 s16 u16 s32 u32 u64 s64))

(def $hm-int-conv-table
  (apply #'append
         (mapcar (lambda (k)
                   (mapcar (lambda (tg)
                             (cons (intern (concat (princ-to-string k) "-"
                                                   (princ-to-string tg)))
                                   (if (eq tg 's64) 'int64 tg)))
                           $hm-int-conv-targets))
                 '(to wrap saturate))))

;;; Issue #476: a BOXED handle is inert cargo. Arithmetic and ordering
;;; comparison are meaningless on a handle word (it is a root-table index, and
;;; two distinct handles may denote one object), so both modes refuse a boxed
;;; operand with one shared message. Mirrors Cx::reject_boxed_arith_cmp and
;;; BOXED_ARITH_CMP_MSG.
(def $hm-boxed-arith-cmp-msg
  "boxed values support only movement, equal, hash-code, and general-array access")

(defun hm-reject-boxed! (state ty)
  (if (eq (hm-walk state ty) 'boxed) (error $hm-boxed-arith-cmp-msg) nil))

(defun hm-boxed-p (state ty)
  (eq (hm-walk state ty) 'boxed))

(defun hm-nominal-name (ty)
  "The nominal NAME of a (struct N) / (variant N) / (app N args) type."
  (cadr ty))

(defun hm-type-name (ty)
  "TY as its surface name, for diagnostics. Mirrors ty_name."
  (princ-to-string (hm-render-ty ty nil)))

(defun hm-unify! (state a b)
  "Unify TY A and TY B, extending STATE's substitution so they become equal;
signal an error describing the clash on failure. Mirrors Infer::unify arm for
arm and IN THE SAME ORDER. In checking mode A is the type of a value and B the
type expected of it (#792): a variable that receives ANY becomes ANY, while one
whose value goes to an ANY place is left free."
  (let ((wa (hm-settle state a)) (wb (hm-settle state b))
        (directed (not (hm-codegen-p state))))
    (cond
      ((and (hm-tvar-p wa) (hm-tvar-p wb) (= (cadr wa) (cadr wb))) nil)
      ((and directed (eq wa 'any)) (hm-absorb-any! state wb))
      ((eq wa 'any) nil)
      ((eq wb 'any) nil)
      ((hm-tvar-p wa) (hm-bind! state (cadr wa) wb))
      ((hm-tvar-p wb) (hm-bind! state (cadr wb) wa))
      ((and (hm-scalar-p wa) (eq wa wb)) nil)
      ((and (eq (hm-tag wa) 'list) (eq (hm-tag wb) 'list))
       (hm-unify! state (cadr wa) (cadr wb)))
      ;; An array is mutable: its element type goes both ways.
      ((and (eq (hm-tag wa) 'array) (eq (hm-tag wb) 'array))
       (progn (hm-unify! state (cadr wa) (cadr wb))
              (if (and directed (not (eq (hm-walk state (cadr wb)) 'any)))
                  (hm-unify! state (cadr wb) (cadr wa))
                  nil)))
      ((and (eq (hm-tag wa) 'pair) (eq (hm-tag wb) 'pair))
       (progn (hm-unify! state (cadr wa) (cadr wb))
              (hm-unify! state (caddr wa) (caddr wb))))
      ((and (eq (hm-tag wa) '->) (eq (hm-tag wb) '->)
            (= (length (cadr wa)) (length (cadr wb))))
       (progn (hm-unify-list! state (cadr wb) (cadr wa))
              (hm-unify! state (caddr wa) (caddr wb))))
      ;; Sum types: two variants are the same type iff same name; a
      ;; constructor brand is a member of its variant, so a CIRCLE unifies
      ;; where a SHAPE is demanded. In checking mode the reverse is an error:
      ;; a SHAPE need not be a CIRCLE (#792).
      ((and (eq (hm-tag wa) 'variant) (eq (hm-tag wb) 'variant))
       (if (eq (hm-nominal-name wa) (hm-nominal-name wb))
           nil
           (hm-clash wa wb)))
      ((and (eq (hm-tag wa) 'struct) (eq (hm-tag wb) 'variant))
       (hm-unify-ctor-variant! wa wb))
      ((and (eq (hm-tag wa) 'variant) (eq (hm-tag wb) 'struct))
       (if directed
           (error (concat "a " (princ-to-string (cadr wa)) " may not be a "
                          (princ-to-string (cadr wb))))
           (hm-unify-ctor-variant! wb wa)))
      ((and (eq (hm-tag wa) 'app) (eq (hm-tag wb) 'app))
       (hm-unify-app! state wa wb))
      ;; A parametric RECORD application meets a row: expand its fields with
      ;; the arguments substituted. Variants do not row-subsume.
      ((and (eq (hm-tag wa) 'app) (eq (hm-tag wb) 'record))
       (hm-unify-app-row! state wa wb))
      ((and (eq (hm-tag wa) 'record) (eq (hm-tag wb) 'app))
       (hm-unify-app-row! state wb wa))
      ;; Nominal identity is the NAME: a provisional/stale def and the current
      ;; def of the same record are the same type, which is what makes
      ;; recursive field types unify with values of the real type.
      ((and (eq (hm-tag wa) 'struct) (eq (hm-tag wb) 'struct))
       (if (eq (hm-nominal-name wa) (hm-nominal-name wb)) nil (hm-clash wa wb)))
      ((and (eq (hm-tag wa) 'record) (eq (hm-tag wb) 'record))
       (hm-unify-rows! state (cadr wa) (caddr wa) (cadr wb) (caddr wb)))
      ;; A nominal struct meets a row: the struct IS its closed row of fields
      ;; plus identity, so it subsumes into any record it structurally
      ;; satisfies -- this is what lets one row-typed function accept every
      ;; conforming record while two same-shaped brands stay nominally
      ;; distinct (the struct/struct arm above is untouched).
      ((and (eq (hm-tag wa) 'struct) (eq (hm-tag wb) 'record))
       (hm-unify-struct-row! state wa (cadr wb) (caddr wb)))
      ((and (eq (hm-tag wa) 'record) (eq (hm-tag wb) 'struct))
       (hm-unify-struct-row! state wb (cadr wa) (caddr wa)))
      (t (hm-clash wa wb)))))

;;; ---- checking mode: values flow one way (#792) ----------------------------
;;;
;;; In checking mode HM-UNIFY! reads its arguments as "a value of type A goes
;;; where B is expected". The rest of this section is what that needs: ANY
;;; poisons the variables it may fill, branches JOIN, and a row keeps the brand
;;; it was instantiated with. Codegen mode treats the arguments alike.

(defun hm-rollback! (state mark)
  "Undo every binding and numeric constraint made since MARK, an earlier value
of the trail. Mirrors Infer::rollback."
  (dotimes (i (- (length (gethash state 'trail)) (length mark)))
    (let ((step (car (gethash state 'trail))))
      (if (consp step)
          (remhash (gethash state 'numeric) (cdr step))
          (remhash (gethash state 'subst) step))
      (sethash state 'trail (cdr (gethash state 'trail))))))

(defun hm-numeric-var-p (state v)
  (has-key-p (gethash state 'numeric) v))

(defun hm-mark-numeric! (state v)
  "Constrain variable id V to the numeric types. Mirrors Infer::mark_numeric."
  (if (hm-numeric-var-p state v)
      nil
      (progn (sethash (gethash state 'numeric) v t)
             (sethash state 'trail (cons (cons 'num v) (gethash state 'trail)))
             nil)))

(defun hm-require-numeric! (state ty)
  "Demand a number: a variable becomes a numeric one, so a polymorphic
(+ x y) cannot be instantiated at STRING. Mirrors Infer::require_numeric."
  (let ((w (hm-walk state ty)))
    (cond
      ((hm-tvar-p w) (hm-mark-numeric! state (cadr w)))
      ((member w $hm-numeric-words) nil)
      (t (error (concat "expected a number, got " (hm-type-name w)))))))

(defun hm-absorb-any! (state ty)
  "An unknown value reached a place of type TY: every variable it may fill is
ANY, not a type a caller could choose. Mirrors Infer::absorb_any."
  (let* ((w (hm-walk state ty)) (tag (hm-tag w)))
    (cond
      ((hm-tvar-p w)
       (sethash (gethash state 'subst) (cadr w) 'any)
       (sethash state 'trail (cons (cadr w) (gethash state 'trail))))
      ((member tag '(list array)) (hm-absorb-any! state (cadr w)))
      ((eq tag '->) (hm-absorb-any! state (caddr w)))
      ((eq tag 'pair)
       (hm-absorb-any! state (cadr w))
       (hm-absorb-any! state (caddr w)))
      ((eq tag 'app) (mapc (lambda (a) (hm-absorb-any! state a)) (caddr w)))
      ((eq tag 'record)
       (mapc (lambda (f) (hm-absorb-any! state (cdr f))) (cadr w))
       (if (caddr w) (hm-absorb-any! state (caddr w)) nil))
      (t nil))
    nil))

(defun hm-settle (state ty)
  "HM-WALK, reading a record whose row tail turned out to be a nominal type (or
ANY) as that type. Mirrors Infer::settle."
  (let ((w (hm-walk state ty)))
    (if (eq (hm-tag w) 'record)
        (let ((tail (if (caddr w) (hm-walk state (caddr w)) nil)))
          (while (eq (hm-tag tail) 'record)
            (setq tail (if (caddr tail) (hm-walk state (caddr tail)) nil)))
          (if (or (eq tail 'any) (member (hm-tag tail) '(struct app))) tail w))
        w)))

(defun hm-widen (ty)
  "The variant a constructor type belongs to, else TY. Mirrors Infer::widen."
  (cond
    ((eq (hm-tag ty) 'struct)
     (let ((owner (hm-owning-variant (cadr ty))))
       (if owner (list 'variant owner) ty)))
    ((eq (hm-tag ty) 'app)
     (let ((owner (hm-generic-variant (hm-generic-def (cadr ty)))))
       (if (and owner (hm-generic-p owner)) (list 'app owner (caddr ty)) ty)))
    (t ty)))

(defun hm-widen-deep (state ty)
  "TY with every constructor type in a covariant position widened to its
variant. Mirrors Infer::widen_deep."
  (let* ((w (hm-walk state ty)) (tag (hm-tag w)))
    (cond
      ((eq tag 'list) (list 'list (hm-widen-deep state (cadr w))))
      ((eq tag 'pair) (list 'pair (hm-widen-deep state (cadr w))
                            (hm-widen-deep state (caddr w))))
      ((eq tag 'app)
       (hm-widen (list 'app (cadr w)
                       (mapcar (lambda (a) (hm-widen-deep state a)) (caddr w)))))
      (t (hm-widen w)))))

(defun hm-join (state a b)
  "The type of a value that has type A or type B: the branches of an IF, the
elements of a list. ANY in one of them is ANY in the result, and constructors
of one variant meet at it; signals on a clash. Mirrors Infer::join."
  (let* ((wa (hm-settle state a)) (wb (hm-settle state b))
         (ta (hm-tag wa)) (tb (hm-tag wb)))
    (cond
      ((or (eq wa 'any) (eq wb 'any)) 'any)
      ((and (hm-tvar-p wa) (hm-tvar-p wb) (= (cadr wa) (cadr wb))) wa)
      ((hm-tvar-p wa) (hm-join-var! state (cadr wa) wb))
      ((hm-tvar-p wb) (hm-join-var! state (cadr wb) wa))
      ((and (eq ta 'list) (eq tb 'list))
       (list 'list (hm-join state (cadr wa) (cadr wb))))
      ((and (eq ta 'pair) (eq tb 'pair))
       (list 'pair (hm-join state (cadr wa) (cadr wb))
             (hm-join state (caddr wa) (caddr wb))))
      ((and (eq ta 'app) (eq tb 'app))
       (let* ((same (eq (cadr wa) (cadr wb)))
              (va (if same wa (hm-widen wa)))
              (vb (if same wb (hm-widen wb))))
         (if (eq (cadr va) (cadr vb))
             (list 'app (cadr va) (hm-join-lists state (caddr va) (caddr vb)))
             (hm-clash va vb))))
      ((and (member ta '(struct variant)) (member tb '(struct variant)))
       (if (hm-unifies-p state wa wb)
           wb
           (let ((va (hm-widen wa)) (vb (hm-widen wb)))
             (if (hm-unifies-p state va vb) vb (hm-clash wa wb)))))
      ;; Arrays, functions, records: one of the two, whichever promises less,
      ;; or ANY if each promises something the other does not.
      (t (hm-unify! state wa wb)
         (cond
           ((not (hm-loses-any-p state wa wb)) (hm-settle state wb))
           ((hm-loses-any-p state wb wa) 'any)
           (t (hm-settle state wa)))))))

(defun hm-of-parameter-p (state v)
  "Is V part of the type of a parameter, which callers choose? Mirrors
Infer::of_parameter."
  (exists (lambda (p) (hm-occurs-p state v (list 'tvar p)))
          (gethash state 'params)))

(defun hm-assign-p (state value place)
  "Assign a value of type VALUE to a variable of type PLACE. NIL, with nothing
bound, if the variable's type does not cover it, or would only by restricting
what callers may pass: the value a parameter comes with need not be of the type
it is assigned. Mirrors Infer::assign."
  (let ((mark (gethash state 'trail)))
    (if (or (not (hm-unifies-p state value place))
            (hm-loses-any-p state value place))
        (progn (hm-rollback! state mark) nil)
        (let ((touched (mapcar (lambda (step) (if (consp step) (cdr step) step))
                               (hm-trail-since (gethash state 'trail) mark))))
          (if (null touched)
              t
              (progn (hm-rollback! state mark)
                     (if (exists (lambda (v) (hm-of-parameter-p state v)) touched)
                         nil
                         (hm-unifies-p state value place))))))))

(defun hm-last-var (state ty)
  "The last variable on the way to what TY stands for, or NIL: the identity of
a type that several places share. Mirrors Infer::last_var."
  (if (hm-tvar-p ty)
      (let ((next (gethash (gethash state 'subst) (cadr ty))))
        (if (hm-tvar-p next) (hm-last-var state next) (cadr ty)))
      nil))

(defun hm-mentions-p (state v ty)
  "Is variable id V a part of TY, bound or not? Mirrors Infer::mentions."
  (let ((tag (hm-tag ty)))
    (cond
      ((eq tag 'tvar)
       (or (= v (cadr ty))
           (let ((next (gethash (gethash state 'subst) (cadr ty))))
             (and next (hm-mentions-p state v next)))))
      ((member tag '(array list)) (hm-mentions-p state v (cadr ty)))
      ((eq tag 'pair) (or (hm-mentions-p state v (cadr ty))
                          (hm-mentions-p state v (caddr ty))))
      ((eq tag 'app) (exists (lambda (a) (hm-mentions-p state v a)) (caddr ty)))
      ((eq tag '->) (or (exists (lambda (p) (hm-mentions-p state v p)) (cadr ty))
                        (hm-mentions-p state v (caddr ty))))
      ((eq tag 'record)
       (or (exists (lambda (f) (hm-mentions-p state v (cdr f))) (cadr ty))
           (and (caddr ty) (hm-mentions-p state v (caddr ty)))))
      (t nil))))

(defun hm-join-var! (state v ty)
  "Bind variable id V, met in a join, to TY or to TY with its constructors
widened, as the state's WIDEN-VARS says; return what it was bound to."
  (let ((wide (hm-widen-deep state ty)) (policy (gethash state 'widen-vars))
        (new ty))
    (if (equal wide (hm-zonk state ty))
        nil
        (progn
          (sethash state 'met-ctor t)
          (if (or (eq policy 'all)
                  (and (eq policy 'params)
                       (hm-of-parameter-p state v)))
              (setq new wide)
              nil)))
    (hm-bind! state v new)
    new))

(defun hm-join-lists (state as bs)
  "HM-JOIN over two argument lists, stopping at the shorter."
  (if (or (null as) (null bs))
      nil
      (cons (hm-join state (car as) (car bs))
            (hm-join-lists state (cdr as) (cdr bs)))))

(defun hm-try-join (state a b)
  "HM-JOIN, or NIL on a clash."
  (handler-case (hm-join state a b) (error (e) nil)))

(defun hm-join-all (state tys)
  "The join of all of TYS, or NIL if they have none, in which case no variable
is bound. Mirrors Infer::join_all."
  (if (null tys)
      (hm-fresh state)
      (let ((mark (gethash state 'trail))
            (acc (hm-settle state (car tys))))
        (mapc (lambda (ty) (if acc (setq acc (hm-try-join state acc ty)) nil))
              (cdr tys))
        (if acc nil (hm-rollback! state mark))
        acc)))

(defun hm-loses-any-p (state from to)
  "Does a value of type FROM say less than TO promises: ANY where TO is
specific? Meaningful after FROM was unified into TO. Mirrors
Infer::loses_any."
  (let* ((wf (hm-settle state from)) (wt (hm-settle state to)) (tag (hm-tag wf)))
    (cond
      ((eq wt 'any) nil)
      ((eq wf 'any) t)
      ((not (eq tag (hm-tag wt))) nil)
      ((member tag '(list array)) (hm-loses-any-p state (cadr wf) (cadr wt)))
      ((eq tag '->) (or (hm-any-lost-in-p state (cadr wt) (cadr wf))
                        (hm-loses-any-p state (caddr wf) (caddr wt))))
      ((eq tag 'record)
       (exists (lambda (f)
                 (let ((g (assoc (car f) (cadr wt))))
                   (and g (hm-loses-any-p state (cdr f) (cdr g)))))
               (cadr wf)))
      ((eq tag 'pair) (or (hm-loses-any-p state (cadr wf) (cadr wt))
                          (hm-loses-any-p state (caddr wf) (caddr wt))))
      ((eq tag 'app) (hm-any-lost-in-p state (caddr wf) (caddr wt)))
      (t nil))))

(defun hm-any-lost-in-p (state froms tos)
  (cond
    ((or (null froms) (null tos)) nil)
    ((hm-loses-any-p state (car froms) (car tos)) t)
    (t (hm-any-lost-in-p state (cdr froms) (cdr tos)))))

(defun hm-clash (wa wb)
  (error (concat "cannot unify " (hm-type-name wa) " with " (hm-type-name wb))))

(defun hm-unify-list! (state xs ys)
  "Unify two type lists pairwise, stopping at the shorter (matching the
native `zip`)."
  (if (or (null xs) (null ys))
      nil
      (progn (hm-unify! state (car xs) (car ys))
             (hm-unify-list! state (cdr xs) (cdr ys)))))

(defun hm-unify-ctor-variant! (sty vty)
  "A constructor brand absorbs into its owning variant."
  (if (member (hm-nominal-name sty) (hm-variant-ctors (hm-nominal-name vty)))
      nil
      (error (concat (princ-to-string (hm-nominal-name sty))
                     " is not a constructor of variant "
                     (princ-to-string (hm-nominal-name vty))))))

(defun hm-unify-app! (state wa wb)
  "Two applied parametric nominals. Same name: arguments unify pairwise. A
constructor application absorbs into its owning variant's application -- in
codegen mode in both orders, and SIBLING constructors meet at their variant.
Mirrors Infer::unify's Ty::App/Ty::App arms."
  (let ((na (hm-nominal-name wa)) (nb (hm-nominal-name wb)))
    (if (eq na nb)
        (hm-unify-list! state (caddr wa) (caddr wb))
        (let ((va (hm-generic-variant (hm-generic-def na)))
              (vb (hm-generic-variant (hm-generic-def nb))))
          (if (or (eq va nb)
                  (and (hm-codegen-p state)
                       (or (eq vb na) (and va (eq va vb)))))
              (hm-unify-list! state (caddr wa) (caddr wb))
              (hm-clash wa wb))))))

(defun hm-canonical-subst (args)
  "Alist mapping canonical parameter ids 0..n-1 to ARGS -- the substitution a
parametric nominal's declared field types are read under."
  (let ((i -1))
    (mapcar (lambda (a) (setq i (+ i 1)) (cons i a)) args)))

(defun hm-unify-app-row! (state aty rty)
  "An applied parametric RECORD meets a record row: substitute the arguments
into its declared fields and subsume. Mirrors Infer::unify's App/Record arm."
  (let* ((name (hm-nominal-name aty))
         (def (hm-generic-def name)))
    (if (hm-generic-ctors def)
        (error (concat "variant " (princ-to-string name)
                       " does not subsume into a record row"))
        (let* ((m (hm-canonical-subst (caddr aty)))
               (sfields (mapcar (lambda (f)
                                  (cons (car f) (hm-subst-vars (cdr f) m)))
                                (hm-generic-fields def))))
          (hm-unify-fields-row! state name aty sfields (cadr rty) (caddr rty))))))

(defun hm-unify-struct-row! (state sty fields rest)
  "A nominal struct against a record row. Mirrors Infer::unify_struct_row --
the def is re-resolved BY NAME through the registry so a provisional def
embedded in a recursive field type expands to the current definition."
  (let ((name (hm-nominal-name sty)))
    (hm-unify-fields-row! state name sty (hm-struct-def name) fields rest)))

(defun hm-unify-fields-row! (state name nominal sfields fields rest)
  "The shared half of nominal-into-row subsumption: SFIELDS (a struct's or an
instantiated generic's declared fields) against a record row. Every row field
must exist on the nominal with a unifying type; the nominal's remaining fields
form a CLOSED remainder bound to the row tail, so a closed record requires an
exact field-set match. Mirrors Infer::unify_fields_row."
  (let* ((flat (hm-flatten-row state fields rest))
         (fs (car flat))
         (tail (cdr flat)))
    (mapc (lambda (entry)
            (let ((hit (assoc (car entry) sfields)))
              (if hit
                  (hm-unify! state (cdr hit) (cdr entry))
                  (error (concat "struct " (princ-to-string name)
                                 " has no field "
                                 (princ-to-string (car entry)))))))
          fs)
    (let ((remainder (hm-sort-fields
                      (filter (lambda (sf) (not (assoc (car sf) fs))) sfields))))
      (cond
        ((null tail)
         (if (null remainder)
             nil
             (error (concat "closed record does not mention struct "
                            (princ-to-string name) "'s field "
                            (princ-to-string (car (car remainder)))))))
        (t (let ((w (hm-walk state tail)))
             (cond
               ;; The tail keeps the nominal type itself, so the row reads as
               ;; it from here on (see HM-SETTLE).
               ((hm-tvar-p w)
                (hm-bind! state (cadr w)
                          (if (hm-codegen-p state)
                              (list 'record remainder nil)
                              nominal)))
               ((eq (hm-tag w) 'record)
                (hm-unify-rows! state remainder nil (cadr w) (caddr w)))
               (t (error "malformed record row tail")))))))))

(defun hm-flatten-row (state fields rest)
  "Walk a row tail bound to another record, merging its fields in, until the
tail is an unbound variable or absent. Returns (FIELDS . TAIL) with FIELDS
sorted by label. Mirrors Infer::flatten_row."
  (let ((fs fields) (tail (if rest (hm-walk state rest) nil)))
    (while (eq (hm-tag tail) 'record)
      (setq fs (append fs (cadr tail)))
      (setq tail (if (caddr tail) (hm-walk state (caddr tail)) nil)))
    (cons (hm-sort-fields fs) tail)))

(defun hm-sort-fields (fields)
  "A freshly SORTed copy of FIELDS (an alist of LABEL . TY) by label name."
  (sort fields (lambda (a b) (string< (princ-to-string (car a))
                                      (princ-to-string (car b))))))

(defun hm-unify-rows! (state fa ra fb rb)
  "Row unification (Remy-style): shared labels unify pointwise; each side's
private labels must be absorbed by the other side's row tail, with two
disagreeing open tails sharing one fresh tail so `rest` stays a single row. A
closed record (REST = NIL) absorbs nothing. Mirrors Infer::unify_rows."
  (let* ((flat-a (hm-flatten-row state fa ra))
         (flat-b (hm-flatten-row state fb rb))
         (fa (car flat-a)) (ra (cdr flat-a))
         (fb (car flat-b)) (rb (cdr flat-b)))
    (mapc (lambda (entry)
            (let ((other (assoc (car entry) fb)))
              (if other (hm-unify! state (cdr entry) (cdr other)) nil)))
          fa)
    (let ((only-a (filter (lambda (e) (not (assoc (car e) fb))) fa))
          (only-b (filter (lambda (e) (not (assoc (car e) fa))) fb)))
      (cond
        ((and (null ra) (null rb))
         (if (and (null only-a) (null only-b))
             nil
             (error (concat "record fields disagree: {"
                            (hm-field-names only-a) "} vs {"
                            (hm-field-names only-b) "}"))))
        ((and (hm-tvar-p ra) (null rb))
         (if only-a
             (error (concat "closed record lacks field(s) "
                            (hm-field-names only-a)))
             (hm-bind! state (cadr ra) (list 'record only-b nil))))
        ((and (null ra) (hm-tvar-p rb))
         (if only-b
             (error (concat "closed record lacks field(s) "
                            (hm-field-names only-b)))
             (hm-bind! state (cadr rb) (list 'record only-a nil))))
        ((and (hm-tvar-p ra) (hm-tvar-p rb))
         (if (= (cadr ra) (cadr rb))
             (if (and (null only-a) (null only-b))
                 nil
                 (error "record rows with a shared tail disagree on fields"))
             (let ((shared (hm-fresh state)))
               (hm-bind! state (cadr ra) (list 'record only-b shared))
               (hm-bind! state (cadr rb) (list 'record only-a shared)))))
        (t (error "malformed record row tail"))))))

(defun hm-field-names (fields)
  (string-join (mapcar (lambda (f) (princ-to-string (car f))) fields) ", "))

;;; ==========================================================================
;;; 4. Zonking, generalization, instantiation.
;;; ==========================================================================

(defun hm-zonk (state ty)
  "Deeply apply STATE's substitution, KEEPING free variables in place (never
errors) -- the read-back used before generalizing a still-polymorphic type.
Mirrors Infer::zonk."
  (let ((w (hm-settle state ty)))
    (cond
      ((eq (hm-tag w) 'list) (list 'list (hm-zonk state (cadr w))))
      ((eq (hm-tag w) 'array) (list 'array (hm-zonk state (cadr w))))
      ((eq (hm-tag w) 'pair)
       (list 'pair (hm-zonk state (cadr w)) (hm-zonk state (caddr w))))
      ((eq (hm-tag w) '->)
       (list '-> (mapcar (lambda (p) (hm-zonk state p)) (cadr w))
             (hm-zonk state (caddr w))))
      ((eq (hm-tag w) 'app)
       (list 'app (cadr w) (mapcar (lambda (a) (hm-zonk state a)) (caddr w))))
      ((eq (hm-tag w) 'record)
       (let* ((flat (hm-flatten-row state (cadr w) (caddr w)))
              (fs (car flat))
              (tail (cdr flat)))
         (list 'record
               (mapcar (lambda (f) (cons (car f) (hm-zonk state (cdr f)))) fs)
               tail)))
      (t w))))

(defun hm-free-vars-into (ty acc)
  "Collect the free (TVAR) ids of a ZONKED TY, first-seen order, into ACC.
Mirrors Infer::free_vars."
  (cond
    ((hm-tvar-p ty) (if (member (cadr ty) acc) acc (append acc (list (cadr ty)))))
    ((member (hm-tag ty) '(list array)) (hm-free-vars-into (cadr ty) acc))
    ((eq (hm-tag ty) 'pair)
     (hm-free-vars-into (caddr ty) (hm-free-vars-into (cadr ty) acc)))
    ((eq (hm-tag ty) '->)
     (hm-free-vars-into (caddr ty)
                        (reduce (lambda (a p) (hm-free-vars-into p a)) (cadr ty) acc)))
    ((eq (hm-tag ty) 'app)
     (reduce (lambda (a p) (hm-free-vars-into p a)) (caddr ty) acc))
    ((eq (hm-tag ty) 'record)
     (let ((acc2 (reduce (lambda (a f) (hm-free-vars-into (cdr f) a)) (cadr ty) acc)))
       (if (caddr ty) (hm-free-vars-into (caddr ty) acc2) acc2)))
    (t acc)))

(defun hm-free-vars (ty)
  (hm-free-vars-into ty nil))

(defun hm-generalize (state ty)
  "Generalize (zonked) TY into a scheme, closing over its free variables.
Mirrors Infer::generalize."
  (let ((z (hm-zonk state ty)))
    (hm-scheme state (hm-free-vars z) z)))

(defun hm-scheme (state vars ty)
  "The scheme quantifying VARS over TY: (FORALL ids ty), with the ids that
stand for a number as a fourth element if there are any (#792)."
  (let ((nums (filter (lambda (v) (hm-numeric-var-p state v)) vars)))
    (if nums (list 'forall vars ty nums) (list 'forall vars ty))))

(defun hm-generalize-avoiding (state ty avoid)
  "Like HM-GENERALIZE but never quantifies a variable reachable from AVOID
(each avoid entry expanded through the current substitution). Used when
generalizing a callee checked INSIDE another check: variables entangled with
the enclosing in-flight function must stay free monotypes, or instantiation
would sever the link. Mirrors Infer::generalize_avoiding."
  (let* ((z (hm-zonk state ty))
         (vars (hm-free-vars z))
         (blocked (reduce (lambda (acc v)
                            (hm-free-vars-into (hm-zonk state (list 'tvar v)) acc))
                          avoid nil)))
    (hm-scheme state (filter (lambda (v) (not (member v blocked))) vars) z)))

(defun hm-subst-vars (ty mapping)
  "Pure substitution: replace every (TVAR id) in TY per alist MAPPING
(id -> TY), leaving unmapped ids as-is. Mirrors Infer::subst_vars."
  (cond
    ((hm-tvar-p ty) (let ((hit (assoc (cadr ty) mapping))) (if hit (cdr hit) ty)))
    ((eq (hm-tag ty) 'list) (list 'list (hm-subst-vars (cadr ty) mapping)))
    ((eq (hm-tag ty) 'array) (list 'array (hm-subst-vars (cadr ty) mapping)))
    ((eq (hm-tag ty) 'pair)
     (list 'pair (hm-subst-vars (cadr ty) mapping)
           (hm-subst-vars (caddr ty) mapping)))
    ((eq (hm-tag ty) '->)
     (list '-> (mapcar (lambda (p) (hm-subst-vars p mapping)) (cadr ty))
           (hm-subst-vars (caddr ty) mapping)))
    ((eq (hm-tag ty) 'app)
     (list 'app (cadr ty)
           (mapcar (lambda (a) (hm-subst-vars a mapping)) (caddr ty))))
    ((eq (hm-tag ty) 'record)
     (list 'record
           (mapcar (lambda (f) (cons (car f) (hm-subst-vars (cdr f) mapping)))
                   (cadr ty))
           (if (caddr ty) (hm-subst-vars (caddr ty) mapping) nil)))
    (t ty)))

(defun hm-instantiate (state scheme)
  "Instantiate SCHEME with fresh variables for each bound id. Mirrors
Infer::instantiate."
  (let ((mapping (mapcar (lambda (v) (cons v (hm-fresh state))) (cadr scheme))))
    (mapc (lambda (v) (hm-mark-numeric! state (caddr (assoc v mapping))))
          (cadddr scheme))
    (hm-subst-vars (caddr scheme) mapping)))

;;; ==========================================================================
;;; 5. Rendering (letter-named variables) -- mirrors scheme_name / ty_name.
;;; ==========================================================================

(def $hm-alphabet
  '("a" "b" "c" "d" "e" "f" "g" "h" "i" "j" "k" "l" "m" "n" "o" "p" "q" "r" "s"
    "t" "u" "v" "w" "x" "y" "z"))

(defun hm-var-letter (i)
  "The I-th letter name (a, b, ... z, a1, b1, ...). Mirrors var_letter."
  (let ((base (nth (mod i 26) $hm-alphabet)))
    (if (< i 26) base (concat base (princ-to-string (floor (/ i 26)))))))

(defun hm-render-ty (ty names)
  "TY with every (TVAR id) present in alist NAMES (id -> letter symbol)
replaced by its letter; a free id absent from NAMES renders as ?id. Mirrors
ty_name_vars, including its record-field spelling ((label type), NOT a dotted
pair) and its bare rendering of struct/variant nominals."
  (cond
    ((hm-tvar-p ty)
     (let ((hit (assoc (cadr ty) names)))
       (if hit (cdr hit) (intern (concat "?" (princ-to-string (cadr ty)))))))
    ((eq (hm-tag ty) 'list) (list 'list (hm-render-ty (cadr ty) names)))
    ((eq (hm-tag ty) 'array) (list 'array (hm-render-ty (cadr ty) names)))
    ((eq (hm-tag ty) 'pair)
     (list 'pair (hm-render-ty (cadr ty) names) (hm-render-ty (caddr ty) names)))
    ((eq (hm-tag ty) '->)
     (list '-> (mapcar (lambda (p) (hm-render-ty p names)) (cadr ty))
           (hm-render-ty (caddr ty) names)))
    ;; A struct/variant renders as its bare nominal name; an application as
    ;; (name arg...).
    ((eq (hm-tag ty) 'struct) (cadr ty))
    ((eq (hm-tag ty) 'variant) (cadr ty))
    ((eq (hm-tag ty) 'app)
     (cons (cadr ty) (mapcar (lambda (a) (hm-render-ty a names)) (caddr ty))))
    ((eq (hm-tag ty) 'record)
     (let ((fs (mapcar (lambda (f) (list (car f) (hm-render-ty (cdr f) names)))
                       (cadr ty))))
       (if (caddr ty)
           (list 'record fs (hm-render-ty (caddr ty) names))
           (list 'record fs))))
    (t ty)))

(defun hm-render-scheme (scheme)
  "Render SCHEME for display: bound ids renamed a, b, c ... Mirrors
scheme_name -- the result is exactly the sexpr the native SEE-TYPE reports,
directly consumable by lib/20-condensation.lisp's CONDENSE-VACUOUS-P."
  (let* ((vars (cadr scheme))
         (names (let ((i -1))
                  (mapcar (lambda (v)
                            (setq i (+ i 1))
                            (cons v (intern (hm-var-letter i))))
                          vars)))
         (body (hm-render-ty (caddr scheme) names)))
    (cond
      ((null vars) body)
      ((cadddr scheme)
       (list 'forall (mapcar #'cdr names) body
             (cons 'num (mapcar (lambda (v) (cdr (assoc v names))) (cadddr scheme)))))
      (t (list 'forall (mapcar #'cdr names) body)))))

;;; ==========================================================================
;;; 6. Surface type parsing -- mirrors parse_declared_ty / parse_scheme_form.
;;; ==========================================================================

(defun hm-parse-ty (form vars)
  "Parse a surface type FORM into the internal representation. VARS is an
alist of type-variable name -> canonical id. Mirrors parse_declared_ty,
including its BARE-generic sugar (a bare parametric name means the all-ANY
application, the gradual reading pre-parametric code wrote)."
  (cond
    ((symbolp form)
     (let ((hit (assoc form vars)))
       (cond
         (hit (list 'tvar (cdr hit)))
         ((eq form 'int64) 'int64)
         ((eq form 'float64) 'float64)
         ((eq form 'float32) 'float32)
         ((eq form 'bool) 'bool)
         ((eq form 'char) 'char)
         ((hm-sized-word-p form) form)
         ((eq form 's64) 'int64)
         ((eq form 'symbol) 'symbol)
         ((eq form 'string) 'string)
         ((eq form 'any) 'any)
         ((hm-struct-p form) (list 'struct form))
         ((hm-variant-p form) (list 'variant form))
         ((hm-generic-p form)
          (list 'app form
                (mapcar (lambda (i) 'any)
                        (hm-iota (hm-generic-arity (hm-generic-def form))))))
         (t (error (concat "declare-type!: unknown type `"
                           (princ-to-string form) "'"))))))
    ((consp form)
     (let ((head (car form)) (n (length form)))
       (cond
         ((not (symbolp head))
          (error "declare-type!: malformed compound type"))
         ((and (eq head 'list) (= n 2))
          (list 'list (hm-parse-ty (cadr form) vars)))
         ((and (eq head 'array) (= n 2))
          ;; `(array u8)` is an array of the integer type u8 (#821);
          ;; `(array char)`/`(array byte)` stay the character array.
          (list 'array (hm-parse-ty (cadr form) vars)))
         ((and (eq head 'pair) (= n 3))
          (list 'pair (hm-parse-ty (cadr form) vars)
                (hm-parse-ty (caddr form) vars)))
         ((and (eq head '->) (= n 3))
          (list '-> (mapcar (lambda (a) (hm-parse-ty a vars)) (cadr form))
                (hm-parse-ty (caddr form) vars)))
         ((and (eq head 'record) (or (= n 2) (= n 3)))
          (hm-parse-record-ty form vars n))
         ((hm-generic-p head)
          (let ((def (hm-generic-def head)))
            (if (= (- n 1) (hm-generic-arity def))
                (list 'app head
                      (mapcar (lambda (a) (hm-parse-ty a vars)) (cdr form)))
                (error (concat "declare-type!: `" (princ-to-string head)
                               "' takes " (princ-to-string (hm-generic-arity def))
                               " type argument(s), got "
                               (princ-to-string (- n 1)))))))
         (t (error (concat "declare-type!: unknown type constructor `"
                           (princ-to-string head) "'"))))))
    (t (error "declare-type!: malformed type"))))

(defun hm-parse-record-ty (form vars n)
  (let ((fields (hm-sort-fields
                 (mapcar (lambda (f)
                           (if (and (consp f) (symbolp (car f)))
                               (cons (car f) (hm-parse-ty (cadr f) vars))
                               (error "declare-type!: record field must be (label type)")))
                         (cadr form)))))
    (mapc (lambda (w)
            (if (and (cdr w) (eq (car (car w)) (car (cadr w))))
                (error (concat "declare-type!: duplicate record label "
                               (princ-to-string (car (car w)))))
                nil))
          (hm-windows2 fields))
    (let ((rest (if (= n 3)
                    (let ((tail (hm-parse-ty (caddr form) vars)))
                      (if (hm-tvar-p tail)
                          tail
                          (error "declare-type!: record row tail must be a type variable")))
                    nil)))
      (list 'record fields rest))))

(defun hm-windows2 (lst)
  "Successive 2-element windows of LST (the duplicate-label scan)."
  (if (or (null lst) (null (cdr lst)))
      nil
      (cons (list (car lst) (cadr lst)) (hm-windows2 (cdr lst)))))

(defun hm-iota (n)
  "(0 1 ... N-1)."
  (if (or (null n) (<= n 0)) nil (append (hm-iota (- n 1)) (list (- n 1)))))

(defun hm-parse-scheme (form)
  "Parse a surface scheme: (forall (v ...) TY), (forall (v ...) TY (num v ...))
or a bare TY. Mirrors parse_scheme_form -- the bound ids are canonical 0..n-1."
  (let* ((num (if (and (consp form) (eq (car form) 'forall) (= (length form) 4)
                       (consp (cadddr form)) (eq (car (cadddr form)) 'num))
                  (cdr (cadddr form))
                  nil))
         (forall-p (and (consp form) (eq (car form) 'forall)
                        (or num (= (length form) 3))))
         (names (if forall-p (cadr form) nil))
         (body (if forall-p (caddr form) form))
         (vars (let ((i -1))
                 (mapcar (lambda (v) (setq i (+ i 1)) (cons v i)) names))))
    (let ((nums (mapcar (lambda (v)
                          (let ((hit (assoc v vars)))
                            (if hit (cdr hit)
                                (error "declare-type!: `num` names no type variable"))))
                        num))
          (ids (mapcar #'cdr vars)))
      (if nums
          (list 'forall ids (hm-parse-ty body vars) nums)
          (list 'forall ids (hm-parse-ty body vars))))))

;;; ==========================================================================
;;; 7. The elaborator -- mirrors src/jit/elaboration.rs in CHECKING mode.
;;; ==========================================================================
;;;
;;; TYENV is an alist of NAME -> TY holding MONOTYPES only, exactly like the
;;; native `Scope`: the native checker has no let-polymorphism (an `elab_let`
;;; binding pushes a plain type). Polymorphism enters only through generalized
;;; CALLEE schemes (declared, protocol instances, or derived on demand).
;;;
;;; A name not in TYENV is the gradual frontier (`any`), matching the native
;;; free-symbol arm; TRUE/FALSE are the two exceptions.

(defun hm-known-non-list (w)
  "Ground types that can never be a list: a CONS onto one of these is a dotted
pair, not a list extension. Mirrors Cx::known_non_list."
  (or (member w $hm-non-list-words)
      (member (hm-tag w) '(array struct variant -> record pair))))

(defun hm-lookup (tyenv name)
  (assoc name tyenv))

(defun hm-unsupported-literal (expr)
  "The codegen path's rejection of every literal outside the unboxed scalars.
Mirrors Cx::elab's `other => Err(\"typed core: unsupported literal\")` arm."
  (error (concat "typed core: unsupported literal " (princ-to-string expr))))

(defun hm-elab (state tyenv expr)
  "Elaborate EXPR and return its type. Mirrors Cx::elab's dispatch table in
BOTH modes: the checking-mode literal arms (a string is STRING, nil/() an
empty list, anything else the gradual ANY) exist only under `checking: true`;
in CODEGEN mode every literal but a number, a float and TRUE/FALSE is
rejected, exactly as the native codegen path rejects it."
  (cond
    ;; A bare nil/() literal is an empty list of unknown element type.
    ((null expr) (if (hm-codegen-p state)
                     (hm-unsupported-literal expr)
                     (list 'list (hm-fresh state))))
    ((float32p expr) 'float32)
    ((and (numberp expr) (floatp expr)) 'float64)
    ((eq (integer-type expr) 's64) 'int64)
    ;; A sized literal is its type (issue #821), in both modes.
    (($sized-p expr) (integer-type expr))
    ((stringp expr) (if (hm-codegen-p state) (hm-unsupported-literal expr) 'string))
    ((charp expr) (if (hm-codegen-p state) (hm-unsupported-literal expr) 'char))
    ((symbolp expr) (hm-elab-symbol state tyenv expr))
    ((not (consp expr)) (if (hm-codegen-p state) (hm-unsupported-literal expr) 'any))
    (t (let ((head (car expr)) (args (cdr expr)))
         (cond
           ((symbolp head) (hm-elab-form state tyenv (hm-unalias head) args))
           ((hm-codegen-p state) (error "typed core: call head must be a symbol"))
           ;; `((lambda (x) ...) a)` and other computed operators: the callee's
           ;; type is not tracked, so the call is gradual.
           (t (hm-elab-all state tyenv expr) 'any))))))

(defun hm-unalias (head)
  "The name an operator head stands for: $HYG-CAR, a hygienic library alias
(#794), is CAR. Mirrors unaliased_head in src/jit/elaboration.rs."
  (let ((name (prin1-to-string head)))
    (if (and (> (string-length* name) 5) (equal (substring name 0 5) "$HYG-"))
        (intern (substring name 5 (string-length* name)))
        head)))

(defun hm-elab-symbol (state tyenv sym)
  (cond
    ((eq sym 'true) 'bool)
    ((eq sym 'false) 'bool)
    (t (let ((hit (hm-lookup tyenv sym)))
         ;; A free symbol in checker mode is a global we don't track: the
         ;; gradual frontier. The codegen path rejects it.
         (cond
           (hit (cdr hit))
           ((hm-codegen-p state)
            (error (concat "unbound variable: " (princ-to-string sym))))
           ;; T is the canonical true (#505): BOOL, as a comparison or
           ;; predicate produces, so a t/nil function types as BOOL instead of
           ;; letting an absorbing ANY vanish into a quantified return.
           ((eq sym t) 'bool)
           ;; EVAL as a value may be called, and it runs in the caller's scope
           ;; (#792).
           ((eq sym 'eval) (hm-may-assign-any! state tyenv) 'any)
           (t 'any))))))

(defun hm-elab-all (state tyenv args)
  "Elaborate every argument for its side effects on the substitution (so a
type error nested inside one surfaces), discarding the types."
  (progn (mapc (lambda (a) (hm-elab state tyenv a)) args) nil))

(defun hm-lower-small-numeric (head args)
  "Lowering of the small numeric predicates/successors (zerop plusp minusp onep
evenp oddp 1+ add1 1- sub1) to forms the elaborator already types (#427), or
NIL. One argument only. Mirrors lower_small_numeric in src/jit/elaboration.rs."
  (if (and (consp args) (null (cdr args)))
      (let ((x (car args)))
        (cond
          ;; zerop/evenp/oddp are integer-only in the evaluator: $INTEGER pins to
          ;; int64, or to the operand's own declared width (#821).
          ((eq head 'zerop)
           (list 'let-typed (list (list '$lower-arg '$integer x)) (list '= '$lower-arg 0)))
          ((eq head 'plusp) (list '> x 0))
          ((eq head 'minusp) (list '< x 0))
          ((eq head 'onep) (list '= x 1))
          ((member head '(1+ add1)) (list '+ x 1))
          ((member head '(1- sub1)) (list '- x 1))
          ((eq head 'evenp)
           (list 'let-typed (list (list '$lower-arg '$integer x))
                 (list '= (list 'remainder '$lower-arg 2) 0)))
          ((eq head 'oddp)
           (list 'let-typed (list (list '$lower-arg '$integer x))
                 (list 'not (list '= (list 'remainder '$lower-arg 2) 0))))
          (t nil)))
      nil))

(defun hm-elab-form (state tyenv head args)
  (let ((lowered (hm-lower-small-numeric head args)))
    (cond
      (lowered (hm-elab state tyenv lowered))
      ((hm-codegen-p state) (hm-elab-form-codegen state tyenv head args))
      (t (hm-elab-form-checking state tyenv head args)))))

(defun hm-elab-form-checking (state tyenv head args)
  "Cx::elab's dispatch table under `checking: true`."
  (cond
    ((member head '(+ - * / quotient mod remainder rem))
     (hm-elab-bin state tyenv head args))
    ((member head '(< > <= >= = /=)) (hm-elab-cmp state tyenv head args))
    ((eq head 'not) (hm-elab-not state tyenv args))
    ((member head '(and or)) (progn (hm-elab-all state tyenv args) 'any))
    ((eq head 'if) (hm-elab-if state tyenv args))
    ;; let binds in parallel, let*/let-typed sequentially (#789).
    ((member head '(let let-typed)) (hm-elab-let state tyenv args nil head))
    ((eq head 'let*) (hm-elab-let state tyenv (hm-check-let-star args) nil 'let*))
    ((eq head 'progn) (hm-elab-body state tyenv args))
    ((eq head 'char-code) (hm-elab-char-code state tyenv args))
    ((eq head 'code-char) (hm-elab-code-char state tyenv args))
    ((member head '(array make-array)) (hm-elab-array-new state tyenv args))
    ((member head '(fetch aref)) (hm-elab-fetch state tyenv args))
    ((member head '(store aset)) (hm-elab-store state tyenv args))
    ((eq head 'array-length*) (hm-elab-array-len state tyenv args))
    ((eq head 'equal) (hm-elab-equal state tyenv args))
    ((eq head 'hash-code) (hm-elab-hash-code state tyenv args))
    ((eq head 'cons) (hm-elab-cons state tyenv args))
    ((member head '(car first)) (hm-elab-car state tyenv args))
    ((member head '(cdr rest)) (hm-elab-cdr state tyenv args))
    ((eq head 'list) (hm-elab-list state tyenv args))
    ((member head '(null null? endp)) (hm-elab-null state tyenv args))
    ((eq head 'record-ref) (hm-elab-record-ref state tyenv args))
    ((eq head 'record-new) (hm-elab-record-new state tyenv args))
    ((eq head 'record-with) (hm-elab-record-with state tyenv args))
    ((eq head 'append) (hm-elab-append state tyenv args))
    ((eq head 'concat) (hm-elab-mono-variadic state tyenv args 'string "concat"))
    ;; `logand`/`logior`/`logxor` of a sized operand are that width in
    ;; checking mode too (issue #821); `gcd`/`lcm` stay int64.
    ((member head '(logand logior logxor)) (hm-elab-bitwise state tyenv head args))
    ((member head '(gcd lcm))
     (hm-elab-mono-variadic state tyenv args 'int64 "bitwise/gcd"))
    ((member head '(min max)) (hm-elab-min-max state tyenv args))
    ;; #425: a one-argument float intrinsic on a float32 is float32; on
    ;; anything else it is the declared (-> (any) float64) of 28-types.
    ((and (member head '(sqrt sin cos tan exp log)) (consp args) (null (cdr args)))
     (let ((ta (hm-walk state (hm-elab state tyenv (car args)))))
       (cond
         ((eq ta 'float32) 'float32)
         ((hm-sized-word-p ta)
          (error (concat "`" (princ-to-string head)
                         "` expects a float or an int64, got " (princ-to-string ta))))
         (t 'float64))))
    ((eq head 'quote) (hm-elab-quote state args))
    ((eq head 'cond) (hm-elab-cond state tyenv args))
    ((eq head 'case) (hm-elab-case-check state tyenv args))
    ((eq head 'variant-case) (hm-elab-variant-case state tyenv args))
    ((member head '(when unless)) (hm-elab-when state tyenv args))
    ((eq head 'setq) (hm-elab-setq-check state tyenv args))
    ;; `to-T`/`wrap-T`/`saturate-T` of an int64 or sized operand (issue #821),
    ;; in both modes. Mirrors Cx::elab_int_conv.
    ((assoc head $hm-int-conv-table) (hm-elab-int-conv state tyenv head args))
    ((hm-elab-scoped-form state tyenv head args) 'any)
    ;; The library's `abs` infers as int64 -> int64; an operand known to be
    ;; another number keeps its own type.
    ;; A compound operand is bound first, so that it is elaborated once.
    ((and (eq head 'abs) (consp args) (null (cdr args)) (consp (car args)))
     (hm-elab-let state tyenv
                  (list (list (list '$abs-arg (car args))) (list head '$abs-arg))
                  nil 'let))
    ((and (eq head 'abs) (consp args) (null (cdr args)))
     (let ((ta (hm-walk state (hm-elab state tyenv (car args)))))
       (if (or (hm-sized-word-p ta) (member ta '(float64 float32)))
           ta
           (hm-elab-call state tyenv head args))))
    (t (hm-elab-call state tyenv head args))))

;;; ---- forms whose operands are not all code in the caller's scope (#793) ----

(def $hm-scoped-special-forms
  '(lambda quasiquote for prog handler-case vau $vau fexpr macro label define
    defexpr defmacro defun* defun-typed declare-typed defstruct-typed))

(defun hm-elab-scoped-form (state tyenv head args)
  "Checker-mode binders, templates and definitions, and calls of a local
variable: elaborate the operands that are code, in their own scope, and return
T (the form's type is ANY). NIL for any other head. Mirrors
Cx::elab_scoped_form."
  (cond
    ;; A local variable in head position is what gets called, whatever its
    ;; global namesake is, and nothing is known about its signature.
    ((and (hm-lookup tyenv head) (not (member head $hm-scoped-special-forms)))
     (hm-elab-all state tyenv args) t)
    ;; EVAL runs in the caller's scope, so it may assign any variable the code
    ;; it is given names (#792).
    ((and (eq head 'eval) args)
     (hm-elab-all state tyenv args)
     (let ((code (car args)))
       (cond
         ((or (numberp code) (stringp code)) nil)
         ((and (consp code) (eq (car code) 'quote))
          (hm-may-assign! state tyenv (cdr code)))
         (t (hm-may-assign-any! state tyenv))))
     t)
    ((and (eq head 'lambda) args)
     (hm-elab-under state tyenv (hm-binder-names (car args)) (cdr args)))
    ((and (eq head 'quasiquote) args (null (cdr args)))
     (hm-elab-template state tyenv (car args)))
    ((and (member head '(for dotimes dolist)) args)
     (hm-elab-loop-form state tyenv head (car args) (cdr args)))
    ((and (eq head 'prog) args)
     (hm-elab-under state tyenv (hm-binder-names (car args)) (cdr args)))
    ((and (eq head 'handler-case) args)
     (hm-elab state tyenv (car args))
     (mapc (lambda (clause)
             (if (and (consp clause) (consp (cdr clause)))
                 (hm-elab-under state tyenv (hm-binder-names (cadr clause))
                                (cddr clause))
                 nil))
           (cdr args))
     t)
    ((member head $hm-scoped-special-forms)
     (hm-may-assign! state tyenv args) t)
    (t nil)))

;;; ---- assigned variables (#792) ---------------------------------------------
;;;
;;; A variable has one type for its whole scope, so an assignment must be of
;;; that type. Where it is not, or where code the checker does not read may
;;; assign the variable, the form that binds it is checked again with the
;;; variable as ANY. A SLOT is a binding's position in TYENV counted from the
;;; outermost end, which a second run reproduces.

(defun hm-find-slot (tyenv name)
  "(SLOT . TY) of the innermost binding of NAME in TYENV, or NIL."
  (cond
    ((null tyenv) nil)
    ((eq (car (car tyenv)) name) (cons (length (cdr tyenv)) (cdr (car tyenv))))
    (t (hm-find-slot (cdr tyenv) name))))

(defun hm-reassigned! (state slot)
  (sethash state 'reassigned (cons slot (gethash state 'reassigned)))
  nil)

(defun hm-may-assign-any! (state tyenv)
  "Any variable of TYENV may be assigned by code the checker does not read.
Mirrors Cx::may_assign_any."
  (if (null tyenv)
      nil
      (progn (if (eq (cdr (car tyenv)) 'any)
                 nil
                 (hm-reassigned! state (length (cdr tyenv))))
             (hm-may-assign-any! state (cdr tyenv)))))

(defun hm-may-assign! (state tyenv form)
  "Every variable of TYENV that FORM mentions may be assigned by code the
checker does not read. Mirrors Cx::may_assign."
  (cond
    ((consp form)
     (hm-may-assign! state tyenv (car form))
     (hm-may-assign! state tyenv (cdr form)))
    ((and form (symbolp form))
     (let ((hit (hm-find-slot tyenv form)))
       (if (and hit (not (eq (cdr hit) 'any))) (hm-reassigned! state (car hit)) nil)))
    (t nil)))

(defun hm-elab-setq-check (state tyenv args)
  "Checking-mode `(setq x e)`: the value must be of the variable's type, else
the variable has no one type and is ANY. The form's own type is ANY: an
assignment is mostly an effect, and the arms of an effect-only IF need not
agree. Mirrors Cx::elab_setq_check."
  (if (not (and (= (length args) 2) (symbolp (car args))))
      (progn (hm-elab-all state tyenv args)
             (hm-may-assign! state tyenv args))
      (let ((tv (hm-elab state tyenv (cadr args)))
            (hit (hm-find-slot tyenv (car args))))
        (if (and hit (not (hm-assign-p state tv (cdr hit))))
            (hm-reassigned! state (car hit))
            nil)))
  'any)

(defun hm-widening (state site ptys tyenv check)
  "Call CHECK, which binds slots on top of TYENV and gives those at the offsets
it is passed the type ANY. If the code it checks puts a value of another type
in one of them, undo everything learned and call it again with that one added.
In codegen mode it runs once. The slots found are kept under SITE, so a second
visit of the same code starts with them: each variable costs one repeat, not
one for every repeat of the forms around it.

PTYS are the parameter types if the slots are a function's. What the body
demands of a widened one on entry is lost, so if it demands anything (the
DEMANDED ones) the function's type must not claim that it takes any type.
Mirrors Cx::widening."
  (let* ((base (length tyenv))
         (known (hm-assq site (gethash state 'widened)))
         (widened (car known)) (demanded (cdr known))
         (result nil))
    (while (null result)
      (let* ((mark (gethash state 'trail))
             (tainted (gethash state 'tainted))
             (absorbed (mapc (lambda (i) (hm-absorb-any! state (nth i ptys)))
                             demanded))
             (out (handler-case (list t (funcall check widened))
                    (error (e) (list nil (error-message e)))))
             (flagged (gethash state 'reassigned))
             (own (filter (lambda (i) (not (member i widened)))
                          (mapcar (lambda (slot) (- slot base))
                                  (filter (lambda (slot) (>= slot base)) flagged))))
             (mine (lambda (entry) (and ptys (eq (car entry) site))))
             (open (filter (lambda (i) (not (member i demanded)))
                           (mapcar #'cdr (filter mine (gethash state 'open))))))
        (sethash state 'open
                 (filter (lambda (entry) (not (funcall mine entry)))
                         (gethash state 'open)))
        (sethash state 'reassigned (filter (lambda (slot) (< slot base)) flagged))
        (if (and (null own) (null open))
            (setq result out)
            (progn (setq own (append (filter (lambda (i) (not (member i widened))) open)
                                     own))
                   (setq demanded
                         (append open (filter (lambda (i)
                                           (and ptys
                                                (not (and (car out)
                                                          (hm-unconstrained-p
                                                           state (nth i ptys))))))
                                         own)
                                 demanded))
                   (hm-forget-since! state mark tainted)
                   (setq widened (append own widened))
                   (if site
                       (sethash state 'widened
                                (cons (cons site (cons widened demanded))
                                      (gethash state 'widened)))
                       nil)))))
    (if (car result) (cadr result) (error (cadr result)))))

(defun hm-unconstrained-p (state ty)
  "Is TY a variable that nothing was demanded of? Mirrors
Infer::unconstrained."
  (and (hm-tvar-p ty)
       (not (has-key-p (gethash state 'subst) (cadr ty)))
       (not (hm-numeric-var-p state (cadr ty)))))

(defun hm-assq (key alist)
  "The value of KEY in ALIST by EQ, or NIL."
  (cond ((null alist) nil)
        ((eq (car (car alist)) key) (cdr (car alist)))
        (t (hm-assq key (cdr alist)))))

(defun hm-forget-since! (state mark tainted)
  "Undo what was learned since the trail was MARK and the tainted schemes were
TAINTED. A scheme that relies on nothing in flight stays good. Mirrors
Cx::forget_since."
  (hm-rollback! state mark)
  (dotimes (i (- (length (gethash state 'tainted)) (length tainted)))
    (remhash (gethash state 'derived) (car (gethash state 'tainted)))
    (sethash state 'tainted (cdr (gethash state 'tainted)))))

(defun hm-with-widen-policies (state name check)
  "Run CHECK, the check of the function NAME, under each WIDEN-VARS policy
until one accepts it; the error is the first one's. Mirrors
Cx::with_widen_policies."
  (let* ((known (hm-assq name (gethash state 'policy)))
         (saved (gethash state 'widen-vars))
         (met (gethash state 'met-ctor))
         (mark (gethash state 'trail))
         (tainted (gethash state 'tainted))
         (todo (if known (list known) '(params nothing all)))
         (first nil) (result nil))
    (sethash state 'met-ctor nil)
    (while todo
      (if first (hm-forget-since! state mark tainted) nil)
      (sethash state 'widen-vars (car todo))
      (setq result (handler-case (list (car todo) (funcall check))
                     (error (e) (progn (if first nil (setq first (list (error-message e))))
                                       nil))))
      (setq todo (if (or result (not (gethash state 'met-ctor))) nil (cdr todo))))
    (sethash state 'widen-vars saved)
    (sethash state 'met-ctor met)
    (if (and first (not known))
        (sethash state 'policy
                 (cons (cons name (if result (car result) 'params))
                       (gethash state 'policy)))
        nil)
    (if result (cadr result) (error (car first)))))

(defun hm-elab-with-vars (state site tyenv vars forms &optional function)
  "The type of the body FORMS in TYENV extended with VARS, an alist of
name -> type, outermost first. With FUNCTION they are its parameters. Mirrors
Cx::elab_with_vars."
  (hm-widening state site (if function (mapcar #'cdr vars) nil) tyenv
               (lambda (widened)
                 (let ((inner tyenv) (i -1))
                   (mapc (lambda (v)
                           (setq i (+ i 1))
                           (setq inner (cons (cons (car v)
                                                   (if (member i widened) 'any (cdr v)))
                                             inner)))
                         vars)
                   (hm-elab-body state inner forms)))))

(defun hm-elab-function-body (state name params ptys body)
  "The type of the body of the function NAME. Its slots are its own, not the
caller's. Mirrors Cx::elab_function_body."
  (let ((pending (gethash state 'reassigned)) (outer (gethash state 'params)))
    (sethash state 'reassigned nil)
    (sethash state 'params (append (mapcar #'cadr ptys) outer))
    (let ((ty (handler-case
                  (hm-elab-with-vars state (if name name body) nil
                                     (mapcar #'cons params ptys) body t)
                (error (e) (progn (sethash state 'params outer)
                                  (error (error-message e)))))))
      (sethash state 'reassigned pending)
      (sethash state 'params outer)
      ty)))

(defun hm-elab-under (state tyenv vars forms)
  "Elaborate FORMS with VARS bound to ANY (nothing is known of them),
discarding the types. Returns T."
  (hm-elab-all state
               (append (mapcar (lambda (v) (cons v 'any)) (reverse vars)) tyenv)
               forms)
  t)

(defun hm-binder-names (binders)
  "The names a list of binders introduces: a symbol, the symbol a `(name ...)`
element starts with, and a rest variable in tail position (`(a . r)`, or `r`
alone). Lambda-list markers are harmless."
  (cond
    ((null binders) nil)
    ((symbolp binders) (list binders))
    ((not (consp binders)) nil)
    ((and (car binders) (symbolp (car binders)))
     (cons (car binders) (hm-binder-names (cdr binders))))
    ((and (consp (car binders)) (caar binders) (symbolp (caar binders)))
     (cons (caar binders) (hm-binder-names (cdr binders))))
    (t (hm-binder-names (cdr binders)))))

(defun hm-elab-template (state tyenv form)
  "Elaborate the operand of every UNQUOTE/UNQUOTE-SPLICING in a quasiquote
template; the rest is data. No nesting level (KERNEL.md Part VI). Returns T."
  (cond
    ((not (consp form)) t)
    ((and (member (car form) '(unquote unquote-splicing))
          (consp (cdr form)) (null (cddr form)))
     (hm-elab state tyenv (cadr form)) t)
    (t (hm-elab-template state tyenv (car form))
       (hm-elab-template state tyenv (cdr form)))))

(defun hm-elab-loop-form (state tyenv head spec body)
  "`(for (var start end [step]) body...)`, `(dotimes (var count [result])
body...)`, `(dolist (var list [result]) body...)`: VAR is bound in the body and
the result form only. Returns T."
  (if (not (and (consp spec) (car spec) (symbolp (car spec))))
      t
      (let ((vars (list (car spec))) (rest (cdr spec)))
        (if (or (eq head 'for) (null rest))
            (progn (hm-elab-all state tyenv rest)
                   (hm-elab-under state tyenv vars body))
            (progn (hm-elab state tyenv (car rest))
                   (hm-elab-under state tyenv vars body)
                   (hm-elab-under state tyenv vars (cdr rest)))))))

(defun hm-elab-body (state tyenv forms &optional stmt)
  "A body: every form elaborated in order, the last one's type is the result.
With STMT the body's value is discarded, so the last form is in statement
mode too (#513). Mirrors Cx::elab_body_mode."
  (if (null forms)
      (error "empty body")
      (if (null (cdr forms))
          (if stmt
              (hm-elab-stmt state tyenv (car forms))
              (hm-elab state tyenv (car forms)))
          (progn (hm-elab-stmt state tyenv (car forms))
                 (hm-elab-body state tyenv (cdr forms) stmt)))))

(defun hm-elab-stmt (state tyenv form)
  "A form whose value is discarded. In codegen a COND/WHEN/UNLESS/CASE there
desugars in statement mode (every branch yields FALSE), and statement mode
reaches through a LET/LET*/LET-TYPED/PROGN's last form (#513). Mirrors
Cx::elab_stmt."
  (cond
    ((not (and (hm-codegen-p state) (consp form))) (hm-elab state tyenv form))
    ((member (car form) '(cond when unless case))
     (hm-elab state tyenv (hm-desugar-branch (car form) (cdr form) t)))
    ((member (car form) '(let let-typed)) (hm-elab-let state tyenv (cdr form) t (car form)))
    ((eq (car form) 'let*)
     (hm-elab-let state tyenv (hm-check-let-star (cdr form)) t 'let*))
    ((eq (car form) 'progn) (hm-elab-body state tyenv (cdr form) t))
    ;; A discarded IF need not join its branch types: each arm becomes
    ;; (progn arm false), so both are BOOL. Mirrors the "IF" arm of elab_stmt.
    ((and (eq (car form) 'if) (= (length form) 4))
     (hm-elab state tyenv
              (list 'if (cadr form)
                    (hm-branch-body (list (caddr form)) t)
                    (hm-branch-body (list (cadddr form)) t))))
    (t (hm-elab state tyenv form))))

(defun hm-elab-loop-body (state tyenv forms)
  "A WHILE/FOR body: every form's value is discarded. Mirrors
Cx::elab_loop_body."
  (if (null forms)
      (error "empty body")
      (mapc (lambda (f) (hm-elab-stmt state tyenv f)) forms)))

(defun hm-branch-body (body stmt)
  "BODY as one form; in statement mode followed by FALSE. Empty is FALSE."
  (cond ((null body) 'false)
        (stmt (cons 'progn (append body (list 'false))))
        (t (cons 'progn body))))

(defun hm-desugar-branch (head args stmt)
  "Codegen desugaring of COND/WHEN/UNLESS/CASE to nested IF (#404); a missed
branch is FALSE (native NIL). CASE compiles only for integer keys. Mirrors
desugar_branch in src/jit/elaboration.rs."
  (cond
    ((member head '(when unless))
     (if (null args)
         (error "`when`/`unless` need a condition")
         (if (eq head 'when)
             (list 'if (car args) (hm-branch-body (cdr args) stmt) 'false)
             (list 'if (car args) 'false (hm-branch-body (cdr args) stmt)))))
    ((eq head 'cond)
     (let ((acc 'false))
       (mapc (lambda (clause)
               (setq acc
                     (cond
                       ((not (consp clause)) (error "`cond`: empty clause"))
                       ((eq (car clause) t)
                        (if (null (cdr clause)) 'true (hm-branch-body (cdr clause) stmt)))
                       ((null (cdr clause)) (list 'if (car clause) 'true acc))
                       (t (list 'if (car clause) (hm-branch-body (cdr clause) stmt) acc)))))
             (reverse args))
       acc))
    ((eq head 'case)
     (if (null args)
         (error "`case` needs a key")
         ;; CASE compares with EQL and `=` converts: they agree when the key has
         ;; the type of every datum, so the key is pinned to it (#821).
         (let* ((k (gensym))
                (pin nil)
                (eqk (lambda (d)
                       (let ((ty (integer-type d)))
                         (cond
                           ((null ty) (error "`case`: only integer keys compile"))
                           ((null pin) (setq pin ty))
                           ((not (eq pin ty)) (error "`case`: keys of different types")))
                         (list '= k d))))
                (clauses
                 (mapcar (lambda (clause)
                           (if (not (consp clause))
                               (error "`case`: empty clause")
                               (let ((sel (car clause)))
                                 (cons (cond ((or (eq sel t) (eq sel 'otherwise)) t)
                                             ((consp sel) (cons 'or (mapcar eqk sel)))
                                             (t (funcall eqk sel)))
                                       (if (null (cdr clause)) (list 'false) (cdr clause))))))
                         (cdr args))))
           (if pin
               (list 'let-typed (list (list k pin (car args)))
                     (hm-desugar-branch 'cond clauses stmt))
               (list 'let (list (list k (car args)))
                     (hm-desugar-branch 'cond clauses stmt))))))
    (t (error "hm-desugar-branch"))))

(defun hm-print-limited (value limit)
  "Render VALUE for a diagnostic, stopping traversal once LIMIT characters
have been emitted, then truncating to LIMIT with an ellipsis. The Lisp
twin of printer::print_limited: shared structure is never expanded past
the limit, because every nesting level emits a character before its
children are visited. Only list structure is walked; atoms render with
PRIN1-TO-STRING, and opaque values render as #<...> rather than
expanding their contents."
  (let ((out "") (stack (list (cons 'val value))))
    (while (and stack (<= (string-length out) limit))
      (let ((task (car stack)))
        (setq stack (cdr stack))
        (cond
          ((eq (car task) 'text)
           (setq out (concat out (cdr task))))
          ((eq (car task) 'tail)
           (let ((v (cdr task)))
             (cond
               ((null v) (setq out (concat out ")")))
               ((consp v)
                (setq stack (cons (cons 'text " ")
                                  (cons (cons 'val (car v))
                                        (cons (cons 'tail (cdr v)) stack)))))
               (t
                (setq stack (cons (cons 'text " . ")
                                  (cons (cons 'val v)
                                        (cons (cons 'text ")") stack))))))))
          (t
           (let ((v (cdr task)))
             (cond
               ((consp v)
                (setq stack (cons (cons 'text "(")
                                  (cons (cons 'val (car v))
                                        (cons (cons 'tail (cdr v)) stack)))))
               ((or (null v) (symbolp v) (stringp v) (numberp v))
                (setq out (concat out (prin1-to-string v))))
               (t (setq out (concat out "#<...>")))))))))
    (if (> (string-length out) limit)
        (concat (substring out 0 (- limit 3)) "...")
        out)))

(defun hm-check-let-star (args)
  "ARGS of a `let*`, unchanged, once they have the evaluator's shapes (#522): a
binding list, a body, and every binding a `(name init)` pair -- so `let-typed`'s
`(name type init)` shape does not leak into `let*`. Mirrors check_let_star in
src/jit/elaboration.rs."
  (cond
    ((or (null (cdr args)) (not (listp (car args))))
     (error "let* requires a binding list and at least one body form"))
    (t (let ((bad (hm-bad-let-star-binding (car args))))
         (if bad
             (error (concat "LET*: each binding must be (NAME VALUE), got "
                            (hm-print-limited (car bad) 60)))
             args)))))

(defun hm-bad-let-star-binding (bindings)
  "A one-element list holding the first binding that is not a `(name init)`
pair, or NIL when every binding is well-shaped. The wrapper keeps a bad
binding that is itself NIL distinguishable from no bad binding."
  (cond
    ((null bindings) nil)
    ((let ((b (car bindings)))
       (and (consp b) (symbolp (car b)) (consp (cdr b)) (null (cddr b))))
     (hm-bad-let-star-binding (cdr bindings)))
    (t (list (car bindings)))))

;;; ---- arithmetic and comparison -------------------------------------------

(defun hm-elab-bin (state tyenv op args)
  "`+ - * / mod`, plus `quotient` (the evaluator's name for `/`) and
`remainder`/`rem` (truncated remainder, #522). `/`, `mod` and `remainder` are
strictly BINARY in the evaluator and must be rejected at every other arity here
too; `-` needs at least one operand. Mirrors Cx::elab_bin's checking path."
  (cond
    ((and (member op '(/ quotient mod remainder rem)) (not (= (length args) 2)))
     (error (concat "`" (princ-to-string op) "` requires exactly 2 arguments, got "
                    (princ-to-string (length args)))))
    ((and (eq op '-) (null args))
     (error "`-` requires at least 1 argument"))
    ((null args) 'int64)
    ((null (cdr args))
     (let ((ta (hm-elab state tyenv (car args))))
       (hm-reject-boxed! state ta)
       (cond
         ((not (hm-codegen-p state)) (hm-numeric-result state op (list ta) nil))
         ;; Codegen: (- x) is (0 - x), so the operand's KIND must resolve now.
         ((eq op '-)
          (let ((rt (hm-resolve-operand state ta op)))
            (if (hm-arith-kind-p rt)
                rt
                (error (concat "`-` expects a numeric operand, got "
                               (hm-type-name rt))))))
         (t ta))))
    ;; #530: an integer LITERAL meeting a float64 operand types as float64
    ;; (the evaluator promotes it with `as f64`); `+`/`*` at any arity, `-`
    ;; and `/` (alias `quotient`, BinOp::Div natively) only at arity 2, `mod`
    ;; never. LITS holds the operands
    ;; so far while they are ALL int literals, so a later float64 or sized
    ;; operand re-types that prefix.
    (t (let ((ty (hm-elab state tyenv (car args)))
             (coerces (or (member op '(+ *))
                          (and (member op '(- / quotient)) (= (length args) 2))))
             (lits (if (hm-int-literal-p (car args)) (list (car args)) nil))
             ;; Checking mode: some operand so far is ANY.
             (unknown nil))
         (hm-reject-boxed! state ty)
         (mapc (lambda (a)
                 (let ((tb (hm-elab state tyenv a)))
                   (hm-reject-boxed! state tb)
                   (cond
                     ((and coerces (hm-int-literal-p a) (hm-float-kind state ty))
                      (setq tb (hm-float-kind state ty)))
                     ((and coerces lits (hm-float-kind state tb))
                      (setq ty (hm-float-kind state tb)))
                     ;; `mod` and `remainder` are integer operations of two
                     ;; operands: a literal beside a sized one coerces (#821).
                     ((not (or coerces (member op '(mod remainder rem)))) nil)
                     ;; #821: an integer literal beside a sized operand takes
                     ;; its type; out of range is a definition-time error.
                     ((and (hm-int-literal-p a) (hm-sized-word-p (hm-walk state ty)))
                      (hm-check-sized-lit! (hm-walk state ty) a op)
                      (setq tb (hm-walk state ty)))
                     ;; A prefix of int literals re-types as the sized type
                     ;; the current operand carries.
                     ((and lits (hm-sized-word-p (hm-walk state tb)))
                      (mapc (lambda (n) (hm-check-sized-lit! (hm-walk state tb) n op)) lits)
                      (setq ty (hm-walk state tb))))
                   (setq lits (if (and lits (hm-int-literal-p a)
                                      (not (hm-float-kind state tb)))
                                  (append lits (list a))
                                  nil))
                   (cond
                     ((and (not (hm-codegen-p state)) (hm-any-operand-p state ty tb))
                      (setq unknown t)
                      (if (eq (hm-walk state ty) 'any) (setq ty tb) nil))
                     ((hm-unifies-p state ty tb)
                       (progn
                         (setq ty (hm-walk state ty))
                         ;; Codegen resolves the operand kind at EVERY fold
                         ;; step (the native path needs it to pick the
                         ;; iadd/fadd node), so an operand still ambiguous
                         ;; here is a blocker even if a later form would
                         ;; have pinned it. Mirrored deliberately: the gate
                         ;; must agree with the kernel, not improve on it.
                         (if (hm-codegen-p state)
                             (let ((rt (hm-resolve-operand state ty op)))
                               (cond
                                 ((not (hm-arith-kind-p rt))
                                  (error (concat "`" (princ-to-string op)
                                                 "` expects numeric operands, got "
                                                 (hm-type-name rt))))
                                 ;; `mod`/`remainder` are integer-only; a
                                 ;; declared width (u64's unsigned remainder
                                 ;; included) is one.
                                 ((and (eq op 'mod)
                                       (not (member rt $hm-integer-words)))
                                  (error "`mod` is int64-only"))
                                 ((and (member op '(remainder rem))
                                       (not (member rt $hm-integer-words)))
                                  (error "`remainder` is int64-only"))
                                 (t (setq ty rt))))
                             nil)))
                     (t (error (concat "`" (princ-to-string op)
                                       "` operands disagree"))))))
               (cdr args))
         (if (hm-codegen-p state)
             ty
             (hm-numeric-result state op (list ty) unknown))))))

(defun hm-any-operand-p (state ta tb)
  (or (eq (hm-walk state ta) 'any) (eq (hm-walk state tb) 'any)))

(defun hm-numeric-result (state op tys unknown)
  "Checking mode: the type of an arithmetic form whose operands, already
unified, have the types TYS. The evaluator rejects anything but numbers (#322),
so a type variable among them stands for a number from here on (#792). With an
operand that is ANY (UNKNOWN) the result is ANY: it may be a float, and then
the result is one too. Mirrors Cx::numeric_result."
  (mapc (lambda (ty)
          (handler-case (hm-require-numeric! state ty)
            (error (e)
              (error (concat "`" (princ-to-string op) "` expects "
                             (if (member op '(< > <= >= = /=))
                                 "comparable (numeric or char)"
                                 "numeric")
                             " operands, got "
                             (hm-type-name (hm-walk state ty)))))))
        tys)
  (if unknown 'any (hm-walk state (car tys))))

(defun hm-float-kind (state ty)
  "FLOAT64 or FLOAT32 when TY is already known to be that float type (#425),
else NIL. Mirrors Cx::is_float: an integer literal meeting a float operand
types as that float."
  (let ((w (hm-walk state ty)))
    (if (member w '(float64 float32)) w nil)))

(defun hm-int-literal-p (form)
  "An integer LITERAL in source (#530): the only int form coerced to float64.
Mirrors Cx::int_literal -- no general int->float subtyping."
  (eq (integer-type form) 's64))

(defun hm-unifies-p (state a b)
  "T when A and B unify (extending the substitution); NIL on a clash -- the
Lamedh spelling of the native `self.unify(..).is_err()` idiom. NOTE that a
failed unification may still have extended the substitution with the bindings
it made before the clash, exactly as the native `Infer::unify` does: neither
implementation rolls back, and every caller that can see the difference
reports a type error immediately afterwards, or undoes it (HM-ROLLBACK!)."
  (handler-case (progn (hm-unify! state a b) t)
    (error (e) nil)))

(defun hm-exact-f64-literal-p (n)
  "True when integer literal N converts to float64 exactly (|N| <= 2^53)."
  (and (<= n 9007199254740992) (>= n -9007199254740992)))

(defun hm-exact-float-literal-p (ft n)
  "True when integer literal N converts exactly to float type FT: |N| <= 2^53
for FLOAT64, |N| <= 2^24 for FLOAT32 (#425)."
  (if (eq ft 'float32)
      (and (<= n 16777216) (>= n -16777216))
      (hm-exact-f64-literal-p n)))

(defun hm-elab-cmp (state tyenv op args)
  "`< > <= >= = /=`: exactly two operands that unify; result BOOL. Known
non-comparable operand kinds are rejected as the evaluator would at runtime."
  (if (not (= (length args) 2))
      (error (concat "`" (princ-to-string op) "` expects 2 args, got "
                     (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args)))
            (tb (hm-elab state tyenv (cadr args))))
        ;; #530: an integer literal compared with a float64 operand is a
        ;; float64 constant -- the evaluator's own mixed comparison -- only
        ;; when the conversion is exact (|n| <= 2^53, #516; mirrors the native
        ;; `elab_cmp`).
        (cond
          ((and (hm-int-literal-p (cadr args)) (hm-float-kind state ta)
                (hm-exact-float-literal-p (hm-float-kind state ta) (cadr args)))
           (setq tb (hm-float-kind state ta)))
          ((and (hm-int-literal-p (car args)) (hm-float-kind state tb)
                (hm-exact-float-literal-p (hm-float-kind state tb) (car args)))
           (setq ta (hm-float-kind state tb)))
          ;; #821: an integer literal beside a sized operand takes its type.
          ;; Out of range it is still compared, by value: well typed, but not
          ;; compiled.
          ((and (hm-int-literal-p (cadr args)) (hm-sized-word-p (hm-walk state ta)))
           (if (hm-codegen-p state)
               (hm-check-sized-lit! (hm-walk state ta) (cadr args) op)
               nil)
           (setq tb (hm-walk state ta)))
          ((and (hm-int-literal-p (car args)) (hm-sized-word-p (hm-walk state tb)))
           (if (hm-codegen-p state)
               (hm-check-sized-lit! (hm-walk state tb) (car args) op)
               nil)
           (setq ta (hm-walk state tb))))
        ;; #476: refused BEFORE unify, so no comparison is ever typed over a
        ;; handle whose aliasing makes word equality wrong.
        (hm-reject-boxed! state ta)
        (hm-reject-boxed! state tb)
        (cond
          ((and (not (hm-codegen-p state)) (hm-any-operand-p state ta tb))
           (hm-numeric-result state op (list ta tb) nil)
           'bool)
          ((not (hm-unifies-p state ta tb))
           (error (concat "`" (princ-to-string op) "` operands disagree")))
          ;; Codegen: the operand kind must RESOLVE to int64/char/float64
          ;; (Ty::cmp_num) so the comparison node can be chosen; a declared
          ;; width compares its payload and is one too (issue #821).
          ((hm-codegen-p state)
           (let ((rt (hm-resolve-operand state ta op)))
             (if (member rt $hm-comparable-words)
                 'bool
                 (error (concat "`" (princ-to-string op)
                                "` expects comparable operands, got "
                                (hm-type-name rt))))))
          (t (hm-numeric-result state op (list ta) nil) 'bool)))))

(defun hm-elab-not (state tyenv args)
  "`not` follows Lisp truthiness in checker mode: any operand, BOOL result.
The codegen path requires a real BOOL operand."
  (if (not (= (length args) 1))
      (error (concat "`not` expects 1 arg, got " (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args))))
        (if (and (hm-codegen-p state) (not (hm-unifies-p state ta 'bool)))
            (error (concat "`not` expects bool, got " (hm-type-name (hm-walk state ta))))
            'bool))))

(defun hm-elab-logic (state tyenv op args)
  "`and`/`or` in CODEGEN mode: zero operands is the vacuous identity, every
operand must be BOOL, the result is BOOL (3+ operands fold right-associatively
into binary nodes natively; the type is the same). Mirrors Cx::elab_logic's
codegen arm; the checking arm is the ANY rule in HM-ELAB-FORM-CHECKING."
  (progn
    (mapc (lambda (a)
            (let ((ta (hm-elab state tyenv a)))
              (if (hm-unifies-p state ta 'bool)
                  nil
                  (error (concat "`" (princ-to-string op) "` expects bool operands, got "
                                 (hm-type-name (hm-walk state ta)))))))
          args)
    'bool))

;;; ---- conditionals ---------------------------------------------------------

(defun hm-bare-nil-p (state expr)
  "Does a branch SOURCE expression look like a bare nil/() literal (as opposed
to a computed value that merely happens to type as a list)? Meaningless in
codegen mode, where a nil literal is rejected before any branch is joined
(mirrors Cx::is_bare_nil's `self.checking &&` guard)."
  (and (not (hm-codegen-p state)) (null expr)))

(defun hm-ends-in-bare-nil-p (state expr)
  "Does a checker-mode branch/clause yield a bare nil literal -- the literal
itself, or the tail of a PROGN (#505)? Mirrors Cx::ends_in_bare_nil."
  (cond
    ((hm-bare-nil-p state expr) t)
    ((and (consp expr) (eq (car expr) 'progn) (consp (cdr expr)))
     (hm-ends-in-bare-nil-p state (car (last expr))))
    (t nil)))

(defun hm-nil-meets-bool-p (state lhs lty rhs rty)
  "Is this IF a BOOL branch against a branch ending in nil (#505)? NIL is also
false, so the IF is that boolean. Mirrors Cx::nil_meets_bool."
  (or (and (hm-ends-in-bare-nil-p state lhs) (eq (hm-walk state rty) 'bool))
      (and (hm-ends-in-bare-nil-p state rhs) (eq (hm-walk state lty) 'bool))))

(defun hm-elab-if (state tyenv args)
  "`(if c then else)`. The condition follows Lisp truthiness (any type)."
  (if (not (= (length args) 3))
      (error "IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS")
      (progn
        (let ((tc (hm-elab state tyenv (car args))))
          ;; The codegen path requires a real BOOL condition.
          (if (and (hm-codegen-p state) (not (hm-unifies-p state tc 'bool)))
              (error (concat "`if` condition must be bool, got "
                             (hm-type-name (hm-walk state tc))))
              nil))
        (let* ((tt (hm-elab state tyenv (cadr args)))
               (te (hm-elab state tyenv (caddr args)))
               (lhs-nil (hm-bare-nil-p state (cadr args)))
               (rhs-nil (hm-bare-nil-p state (caddr args))))
          (if (hm-nil-meets-bool-p state (cadr args) tt (caddr args) te)
              'bool
              (hm-join-branches state lhs-nil tt rhs-nil te
                                "`if` branches disagree"))))))

(defun hm-join-branches (state lhs-nil lty rhs-nil rty disagreement)
  "Join two branch result types -- the nil-on-miss honesty rule (mirrors
Cx::join_branch_types). A bare nil literal types as (list _) purely so a nil
branch meeting a genuine list branch still unifies as a list. But when a
literal-nil branch meets a branch that is NOT itself a list -- a ground
scalar, or a still-free variable nothing has pinned down -- forcing that
unification either hard-errors (the guard idiom, where the other branch flowed
from a nil-on-miss function) or silently commits that branch's free variable
to `list of something`. Both outcomes are exactly the bias the honesty rule
forbids, so such a join degrades the whole IF to ANY instead. Two branches
that are both nil, both non-nil, or one nil meeting an already-list-or-ANY
branch fall through to ordinary unification, so a genuine conflict between two
concrete branches still errors."
  (if (and (not (eq (if lhs-nil t nil) (if rhs-nil t nil)))
           (let ((other (hm-walk state (if lhs-nil rty lty))))
             (not (or (eq (hm-tag other) 'list) (eq other 'any)))))
      'any
      (cond
        ((not (hm-codegen-p state))
         (or (hm-try-join state lty rty) (error disagreement)))
        ((hm-unifies-p state lty rty) (hm-walk state lty))
        (t (error disagreement)))))

(defun hm-join-clause (state result bt disagreement)
  "RESULT (NIL before the first clause) joined with the type BT of one more
clause body. Mirrors Cx::join_clause."
  (if (null result)
      (hm-walk state bt)
      (or (hm-try-join state result bt) (error disagreement))))

(defun hm-elab-cond (state tyenv clauses)
  "`(cond (test body...) ...)`: every clause body unifies to one result type;
tests follow Lisp truthiness. With no clause, ANY. Mirrors Cx::elab_cond --
including its deliberate NON-application of the nil honesty rule (see that
function's comment: a self-recursive nil-on-miss helper's own clause join
happens before COND's result type is computed, so degrading here arrives too
late and regresses honest CHECKED verdicts into hard TYPE-ERRORs)."
  (let ((result nil) (had nil) (nil-bodies nil))
    (mapc (lambda (clause)
            ;; A non-cons clause has no parts at all (the native
            ;; `list_to_vec` yields an empty vector and the clause is
            ;; skipped); only a real clause list contributes a result type.
            (if (not (consp clause))
                nil
                (let* ((parts clause)
                       (test-ty (hm-elab state tyenv (car parts)))
                       (bt (if (null (cdr parts))
                               test-ty
                               (hm-elab-body state tyenv (cdr parts)))))
                  (progn
                    (setq had t)
                    (cond
                      ((and (cdr parts) (hm-ends-in-bare-nil-p state (car (last parts))))
                       (setq nil-bodies (cons bt nil-bodies)))
                      (t (setq result (hm-join-clause state result bt
                                                      "`cond` clauses disagree"))))))))
          clauses)
    (if had
        (hm-join-nil-clauses state "`cond` clauses disagree" result nil-bodies)
        'any)))

(defun hm-join-nil-clauses (state disagreement result nil-bodies)
  "Join the nil-ending clause bodies of a COND/CASE (#505), deferred until
every other clause has joined: NIL is also false, so once the other clauses
settled on BOOL a nil clause is that boolean's false. Otherwise each joins as
an empty list exactly as an in-order clause would. Returns the joined type.
Mirrors Cx::join_nil_clauses."
  (mapc (lambda (bt)
          (if (and result (eq (hm-walk state result) 'bool))
              nil
              (setq result (hm-join-clause state result bt disagreement))))
        (reverse nil-bodies))
  result)

(defun hm-elab-case-check (state tyenv args)
  "Checker-mode `(case key (data body...) ...)` (#404): selectors are data,
never elaborated; clause bodies join like COND; an empty body is ANY. Mirrors
Cx::elab_case_check."
  (if (null args)
      (error "`case` needs a key")
      (let ((result nil) (had nil) (nil-bodies nil))
        (hm-elab state tyenv (car args))
        (mapc (lambda (clause)
                (if (not (consp clause))
                    nil
                    (let ((bt (if (null (cdr clause))
                                  'any
                                  (hm-elab-body state tyenv (cdr clause)))))
                      (progn
                        (setq had t)
                        (cond
                          ((and (cdr clause)
                                (hm-ends-in-bare-nil-p state (car (last clause))))
                           (setq nil-bodies (cons bt nil-bodies)))
                          (t (setq result (hm-join-clause state result bt
                                                          "`case` clauses disagree"))))))))
              (cdr args))
        (if had
            (hm-join-nil-clauses state "`case` clauses disagree" result nil-bodies)
            'any))))

(defun hm-elab-when (state tyenv args)
  "`(when test body...)` / `(unless ...)`: the value is the body OR nil
(heterogeneous), so the result is ANY."
  (if (null args)
      (error "`when`/`unless` need a condition")
      (progn (hm-elab state tyenv (car args))
             (if (cdr args) (hm-elab-body state tyenv (cdr args)) nil)
             'any)))

(defun hm-elab-quote (state args)
  "`(quote x)`: a quoted symbol is SYMBOL, quoted () a list, anything else ANY
-- the checker does not model quoted structure."
  (cond
    ((null args) 'any)
    ((null (car args)) (list 'list (hm-fresh state)))
    ((symbolp (car args)) 'symbol)
    (t 'any)))

;;; ---- binding forms --------------------------------------------------------

(defun hm-parse-annotation (state form)
  "Parse a LET-TYPED type ANNOTATION. Mirrors `src/jit/parse.rs`'s `parse_ty`,
which is a deliberately different and much smaller grammar than the
DECLARE-TYPE! one HM-PARSE-TY implements: a scalar keyword (`int64`/`s64`,
`float64`, `float32`, `bool`, `char`/`byte` naming the byte scalar, and the
declared widths `s8`..`u64` as types of their own, #821), a registered struct
name, the bare `array` keyword with the element type left as a fresh
inference variable, or `(array T)` with the element pinned (`(array u8)`
is an array of the integer type `u8`; `(array char)`/`(array byte)` stay
the character array). Nothing else -- notably not `(list T)`,
`string`, `symbol` or `any`, none of which the native annotation parser
accepts."
  (cond
    ((symbolp form)
     (cond
       ((eq form 'array) (list 'array (hm-fresh state)))
       ((hm-struct-p form) (list 'struct form))
       ((member form '(int64 s64)) 'int64)
       ((eq form 'float64) 'float64)
       ((eq form 'float32) 'float32)
       ((eq form 'bool) 'bool)
       ((member form '(char byte)) 'char)
       ((hm-sized-word-p form) form)
       ((eq form 'boxed) 'boxed)
       (t (error (concat "unknown type `" (princ-to-string form) "'")))))
    ((consp form)
     (if (and (eq (car form) 'array) (= (length form) 2))
         (list 'array (hm-parse-annotation state (cadr form)))
         (error "type must be a scalar, struct, `array`, or `(array T)`")))
    (t (error "bad type annotation"))))

(defun hm-elab-let (state tyenv args &optional stmt form)
  "`(let ((name init) ...) body...)`, and LET-TYPED's `(name type init)` shape
which pins the type explicitly. Bindings are MONOTYPES. FORM is the head: a
LET init sees none of its siblings, only TYENV (#789); a LET* or LET-TYPED
init sees the bindings before it. STMT: the LET's value is discarded, so its
body is elaborated in statement mode (#513). Mirrors Cx::elab_let."
  (hm-widening state (car args) nil tyenv
               (lambda (widened) (hm-elab-let-once state tyenv args stmt form widened))))

(defun hm-elab-let-once (state tyenv args stmt form widened)
  "HM-ELAB-LET with the bindings at the positions WIDENED typed ANY."
  (if (null (cdr args))
      (error "`let-typed` needs a body")
      (let ((inner tyenv) (i -1))
        (mapc (lambda (b)
                (setq i (+ i 1))
                (let ((parts (if (consp b) b (list b)))
                      (init-env (if (eq form 'let) tyenv inner)))
                  (cond
                    ((and (= (length parts) 3) (symbolp (car parts)))
                     (let* ((integer (eq (cadr parts) '$integer))
                            (d (if integer 'int64 (hm-parse-annotation state (cadr parts))))
                            (init-ty (hm-elab-init state init-env form i (car args)
                                                   (caddr parts) (cdr args))))
                       (if (and integer (hm-sized-word-p (hm-walk state init-ty)))
                           (setq d (hm-walk state init-ty))
                           nil)
                       (if (or (member i widened) (hm-unifies-p state init-ty d))
                           (setq inner (cons (cons (car parts)
                                                   (if (member i widened) 'any d))
                                             inner))
                           (error (concat "binding `" (princ-to-string (car parts))
                                          "` declared type disagrees with its init")))))
                    ((and (= (length parts) 2) (symbolp (car parts)))
                     ;; A fresh variable constrained by the initializer -- NOT
                     ;; resolved here; the var flows to every reference.
                     (let ((init-ty (hm-elab-init state init-env form i (car args)
                                                  (cadr parts) (cdr args))))
                       (if (hm-codegen-p state)
                           (let ((v (hm-fresh state)))
                             (hm-unify! state v init-ty)
                             (setq init-ty v))
                           nil)
                       (setq inner (cons (cons (car parts)
                                               (if (member i widened) 'any init-ty))
                                         inner))))
                    (t (error (concat (if (eq form 'let-typed)
                                           "LET-TYPED: each binding must be (NAME TYPE VALUE) or (NAME VALUE), got "
                                           "LET: each binding must be (NAME VALUE), got ")
                                       (hm-print-limited b 60)))))))
              (car args))
        (hm-elab-body state inner (cdr args) stmt))))

;;; ---- list and pair rules --------------------------------------------------

(defun hm-elab-cons (state tyenv args)
  "`(cons x xs)` : a (list a) -> (list a). A tail already known to be a
non-list ground type makes an improper PAIR (the alist-cell case); an unknown
tail keeps the list-cons view, the useful default for inference through
recursion."
  (if (not (= (length args) 2))
      (error (concat "`cons` expects 2 args, got " (princ-to-string (length args))))
      (let ((tx (hm-elab state tyenv (car args)))
            (txs (hm-elab state tyenv (cadr args))))
        (if (hm-known-non-list (hm-walk state txs))
            (list 'pair tx txs)
            (let ((joined (hm-try-join state (list 'list tx) txs)))
              (cond
                ((null joined) (error "`cons`: tail is not a list of the head's type"))
                ((eq joined 'any) (list 'list 'any))
                (t joined)))))))

(defun hm-elab-car (state tyenv args)
  "`(car xs)` : (list a) -> a, or the CAR half of a known pair."
  (if (not (= (length args) 1))
      (error (concat "`car` expects 1 arg, got " (princ-to-string (length args))))
      (let ((txs (hm-elab state tyenv (car args))))
        (if (eq (hm-tag (hm-walk state txs)) 'pair)
            (cadr (hm-walk state txs))
            (let ((elem (hm-fresh state)))
              (if (hm-unifies-p state txs (list 'list elem))
                  (hm-walk state elem)
                  (error "`car` expects a list")))))))

(defun hm-elab-cdr (state tyenv args)
  "`(cdr xs)` : (list a) -> (list a), or the CDR half of a known pair."
  (if (not (= (length args) 1))
      (error (concat "`cdr` expects 1 arg, got " (princ-to-string (length args))))
      (let ((txs (hm-elab state tyenv (car args))))
        (if (eq (hm-tag (hm-walk state txs)) 'pair)
            (caddr (hm-walk state txs))
            (let ((lst (list 'list (hm-fresh state))))
              (if (hm-unifies-p state txs lst)
                  (hm-walk state lst)
                  (error "`cdr` expects a list")))))))

(defun hm-elab-list (state tyenv args)
  "`(list e0 e1 ...)`: elements of one type a -> (list a); a mixed list is
(list any)."
  (let* ((tys (mapcar (lambda (a) (hm-elab state tyenv a)) args))
         (elem (hm-join-all state tys)))
    (list 'list (if elem (hm-walk state elem) 'any))))

(defun hm-elab-null (state tyenv args)
  "`(null xs)` : (list a) -> bool."
  (if (not (= (length args) 1))
      (error (concat "`null` expects 1 arg, got " (princ-to-string (length args))))
      (let ((txs (hm-elab state tyenv (car args))))
        (if (hm-unifies-p state txs (list 'list (hm-fresh state)))
            'bool
            (error "`null` expects a list")))))

(defun hm-elab-append (state tyenv args)
  "`(append l1 ... ln)` : every argument (list a), result (list a)."
  (let ((acc (list 'list (hm-fresh state))))
    (mapc (lambda (a)
            (let ((joined (hm-try-join state acc (hm-elab state tyenv a))))
              (cond
                ((null joined) (error "`append`: type mismatch"))
                ((eq joined 'any) (setq acc (list 'list 'any)))
                (t (setq acc joined)))))
          args)
    acc))

(defun hm-elab-mono-variadic (state tyenv args ty what)
  "A variadic operator whose arguments and result share one monomorphic type."
  (progn
    (mapc (lambda (a)
            (let ((ta (hm-elab state tyenv a)))
              (if (hm-unifies-p state ta ty)
                  nil
                  (error (concat "`" what "`: type mismatch")))))
          args)
    ty))

(defun hm-elab-min-max (state tyenv args)
  "`(min a b ...)` / `(max ...)`: a numeric chain like `+`; an integer literal
beside a float is that float (#530)."
  (if (null args)
      (error "`min`/`max` require at least one argument")
      (let ((ty (hm-elab state tyenv (car args)))
            (lits (if (hm-int-literal-p (car args)) (list (car args)) nil))
            (unknown nil))
        (hm-reject-boxed! state ty)
        (mapc (lambda (a)
                (let ((tb (hm-elab state tyenv a)))
                  (hm-reject-boxed! state tb)
                  (cond
                    ((and (hm-int-literal-p a) (hm-float-kind state ty))
                     (setq tb ty))
                    ((and lits (hm-float-kind state tb)) (setq ty tb))
                    ;; Beside a sized operand it takes that type (#821).
                    ((and (hm-int-literal-p a) (hm-sized-word-p (hm-walk state ty)))
                     (hm-check-sized-lit! (hm-walk state ty) a "min`/`max")
                     (setq tb ty))
                    ((and lits (hm-sized-word-p (hm-walk state tb)))
                     (mapc (lambda (n) (hm-check-sized-lit! (hm-walk state tb) n "min`/`max"))
                           lits)
                     (setq ty tb)))
                  (setq lits (if (and lits (hm-int-literal-p a)) (cons a lits) nil))
                  (cond
                    ((hm-any-operand-p state ty tb)
                     (setq unknown t)
                     (if (eq (hm-walk state ty) 'any) (setq ty tb) nil))
                    ((hm-unifies-p state ty tb) (setq ty (hm-walk state ty)))
                    (t (error "`min`/`max`: operands disagree")))))
              (cdr args))
        (hm-numeric-result state "min`/`max" (list ty) unknown))))

;;; ---- array rules ----------------------------------------------------------

(defun hm-elab-array-new (state tyenv args &optional filled)
  "`(array n)` / `(make-array n)` : int64 -> (array a). The slots of a new
array are (), which compiled code cannot represent, so codegen demands FILLED:
every slot is stored before the array is used (HM-FILLS-FIRST-P). Mirrors
Cx::elab_array_new."
  (if (not (= (length args) 1))
      (error (concat "`array` expects 1 arg (size), got "
                     (princ-to-string (length args))))
      (let ((tn (hm-elab state tyenv (car args))))
        (cond
          ((not (hm-unifies-p state tn 'int64))
           (error "`array` size must be int64"))
          ((and (hm-codegen-p state) (not filled))
           (error "a new array's slots are (), which compiled code cannot represent; fill the array first, in a loop over its size"))
          (t (list 'array (hm-fresh state)))))))

(defun hm-mentions-name-p (form name)
  (if (consp form)
      (or (hm-mentions-name-p (car form) name) (hm-mentions-name-p (cdr form) name))
      (eq form name)))

(defun hm-assigns-name-p (form name)
  "Does FORM contain `(setq NAME ...)`?"
  (and (consp form)
       (or (and (eq (car form) 'setq) (consp (cdr form)) (eq (cadr form) name))
           (hm-assigns-name-p (car form) name)
           (hm-assigns-name-p (cdr form) name))))

(defun hm-size-vars (size)
  "(T . VARS) for an array size that has the same value wherever its variables
VARS do: an integer, a variable, or a sum, difference or product of those. NIL
for any other. Mirrors size_vars."
  (cond
    ((null size) nil)
    ((hm-int-literal-p size) (list t))
    ((symbolp size) (list t size))
    ((hm-op-p size '(+ - * 1+ 1-))
     (let ((parts (mapcar #'hm-size-vars (cdr size))))
       (if (every (lambda (p) (if p t nil)) parts)
           (cons t (mapcan #'cdr parts))
           nil)))
    (t nil)))

(defun hm-op-p (form ops)
  "Is FORM a call of one of the operators OPS, or of the library macros' alias
of one?"
  (and (consp form) (car form) (symbolp (car form))
       (member (hm-unalias (car form)) ops)))

(defun hm-plain-store-p (form name)
  "Is FORM `(store NAME i v)` with a V that does not read NAME?"
  (and (hm-op-p form '(store aset)) (= (length form) 4)
       (eq (cadr form) name)
       (not (hm-mentions-name-p (cadddr form) name))))

;;; What follows about the array NAME: SIZES are the forms equal to its size,
;;; the first being the one it was made with, and VARS the variables they
;;; consist of. Mirrors `Fill` in src/jit/elaboration.rs.

(defun hm-fills-first-p (name size hidden later body)
  "Does a LET body store every slot of the array bound to NAME, of size SIZE,
before it uses the array in any other way? HIDDEN are bindings whose names the
size does not see but the body does, LATER those after the array's. Mirrors
fills_first."
  (let ((known (hm-size-vars size)))
    (and known
         (every (lambda (b) (hm-names-free-p b name (cdr known))) hidden)
         (let ((scope (hm-fill-bind name (list size) (cdr known) later)))
           (and scope (hm-body-fills-p name (car scope) (cdr scope) body nil))))))

(defun hm-names-free-p (b name vars)
  (and (consp b) (not (eq (car b) name)) (not (member (car b) vars))))

(defun hm-changes-any-p (form vars)
  (exists (lambda (v) (hm-assigns-name-p form v)) vars))

(defun hm-fill-bind (name sizes vars bindings)
  "(SIZES . VARS) in the scope of BINDINGS, or NIL if they use the array or
change what its size means. A variable bound to the size is another form of
it, but not for its siblings: in a parallel LET they do not see it."
  (hm-fill-bind-walk name sizes sizes vars bindings))

(defun hm-fill-bind-walk (name known sizes vars bindings)
  (cond
    ((null bindings) (cons sizes vars))
    ((or (not (hm-names-free-p (car bindings) name vars))
         (hm-mentions-name-p (car bindings) name)
         (hm-changes-any-p (car bindings) vars))
     nil)
    ((and (= (length (car bindings)) 2) (member (cadr (car bindings)) known))
     (hm-fill-bind-walk name known (append sizes (list (car (car bindings))))
                   (cons (car (car bindings)) vars) (cdr bindings)))
    (t (hm-fill-bind-walk name known sizes vars (cdr bindings)))))

(defun hm-body-fills-p (name sizes vars body stored)
  "HM-FILLS-FIRST-P's walk of the body; STORED are the indexes stored so far."
  (let ((form (car body)) (size (car sizes)))
    (cond
      ((and (hm-int-literal-p size) (= size (length stored))) t)
      ((null body) nil)
      ((not (hm-mentions-name-p form name))
       (and (not (hm-changes-any-p form vars))
            (hm-body-fills-p name sizes vars (cdr body) stored)))
      ((and (hm-plain-store-p form name) (hm-int-literal-p size)
            (hm-int-literal-p (caddr form))
            (>= (caddr form) 0) (< (caddr form) size))
       (and (not (hm-changes-any-p form vars))
            (hm-body-fills-p name sizes vars (cdr body)
                             (if (member (caddr form) stored)
                                 stored
                                 (cons (caddr form) stored)))))
      ((hm-op-p form '(progn))
       (hm-body-fills-p name sizes vars (cdr form) nil))
      ((and (hm-op-p form '(let let*)) (consp (cdr form)))
       (let ((scope (hm-fill-bind name sizes vars (cadr form))))
         (and scope
              (hm-body-fills-p name (car scope) (cdr scope) (cddr form) nil))))
      (t (hm-loop-fills-p form name sizes)))))

(defun hm-loop-fills-p (form name sizes)
  "Is FORM a DOTIMES or FOR over all indexes of the array NAME, each pass of
which stores at the loop's variable and uses no other slot?"
  (and (consp form) (consp (cdr form)) (consp (cadr form))
       (consp (cdr (cadr form)))
       (let* ((spec (cadr form)) (var (car spec)) (body (cddr form)))
         (and var (symbolp var) (not (eq var name))
              (or (and (hm-op-p form '(dotimes))
                       (hm-size-form-p (cadr spec) name sizes))
                  (and (hm-op-p form '(for)) (equal (cadr spec) 0) (consp (cddr spec))
                       (hm-last-index-p (caddr spec) name sizes)
                       (or (null (cdddr spec)) (equal (cdddr spec) '(1)))))
              (not (exists (lambda (f)
                             (or (hm-assigns-name-p f var) (hm-rebinds-name-p f var)))
                           body))
              (hm-pass-stores-p body name var)))))

(defun hm-size-form-p (form name sizes)
  (or (member form sizes)
      (and (hm-op-p form '(array-length*)) (equal (cdr form) (list name)))))

(defun hm-last-index-p (form name sizes)
  "Is FORM the length minus one?"
  (or (and (hm-op-p form '(-)) (= (length form) 3) (equal (caddr form) 1)
           (hm-size-form-p (cadr form) name sizes))
      (and (hm-op-p form '(1-)) (= (length form) 2)
           (hm-size-form-p (cadr form) name sizes))
      (exists (lambda (size)
                (cond
                  ((and (hm-int-literal-p form) (hm-int-literal-p size))
                   (and (< form size) (= (+ form 1) size)))
                  ((and (hm-op-p size '(+)) (= (length size) 3))
                   (or (and (equal (caddr size) 1) (equal (cadr size) form))
                       (and (equal (cadr size) 1) (equal (caddr size) form))))
                  ((and (hm-op-p size '(1+)) (= (length size) 2))
                   (equal (cadr size) form))
                  (t nil)))
              sizes)))

(defun hm-rebinds-name-p (form name)
  "Does FORM contain a list element `(NAME ...)`, the shape of a binding or a
loop's spec?"
  (and (consp form)
       (or (and (consp (car form))
                (or (eq (car (car form)) name) (hm-rebinds-name-p (car form) name)))
           (hm-rebinds-name-p (cdr form) name))))

(defun hm-pass-stores-p (forms name var)
  "Do FORMS, one pass of a loop over VAR, store at VAR before any other use of
the array NAME, and use only that slot afterwards?"
  (cond
    ((null forms) nil)
    ((not (hm-mentions-name-p (car forms) name))
     (hm-pass-stores-p (cdr forms) name var))
    ((hm-form-stores-p (car forms) name var)
     (every (lambda (f) (hm-uses-only-p f name var)) (cdr forms)))
    (t nil)))

(defun hm-form-stores-p (form name var)
  (cond
    ((hm-plain-store-p form name) (eq (caddr form) var))
    ((hm-op-p form '(progn)) (hm-pass-stores-p (cdr form) name var))
    ((and (hm-op-p form '(let let*)) (consp (cdr form)))
     (and (not (hm-mentions-name-p (cadr form) name))
          (hm-pass-stores-p (cddr form) name var)))
    ((and (hm-op-p form '(if)) (= (length form) 4))
     (and (not (hm-mentions-name-p (cadr form) name))
          (hm-pass-stores-p (list (caddr form)) name var)
          (hm-pass-stores-p (list (cadddr form)) name var)))
    (t nil)))

(defun hm-uses-only-p (form name var)
  "Is every use of the array NAME in FORM a FETCH or STORE at VAR?"
  (cond
    ((not (hm-mentions-name-p form name)) t)
    ((not (consp form)) nil)
    ((and (hm-op-p form '(fetch aref)) (equal (cdr form) (list name var))) t)
    ((and (hm-op-p form '(store aset)) (= (length form) 4)
          (eq (cadr form) name) (eq (caddr form) var))
     (hm-uses-only-p (cadddr form) name var))
    (t (every (lambda (f) (hm-uses-only-p f name var)) form))))

(defun hm-elab-init (state tyenv form at bindings init body)
  "The type of INIT, the initializer of the binding at position AT of a LET
form. In codegen a new array must be filled first by BODY. Mirrors the array
case of Cx::elab_let_once."
  (if (and (hm-codegen-p state) (consp init) (member (car init) '(array make-array))
           (= (length init) 2))
      (hm-elab-array-new state tyenv (cdr init)
                         (hm-fills-first-p (car (nth at bindings)) (cadr init)
                                           (if (eq form 'let) (take bindings at) nil)
                                           (drop bindings (+ at 1))
                                           body))
      (hm-elab state tyenv init)))

(defun hm-elab-fetch (state tyenv args)
  "`(fetch a i)` : (array a) int64 -> a."
  (if (not (= (length args) 2))
      (error (concat "`fetch` expects 2 args, got " (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args)))
            (ti (hm-elab state tyenv (cadr args)))
            (elem (hm-fresh state)))
        (cond
          ;; #476: a BOXED receiver is a handle to a general array; the
          ;; element is itself a handle (BoxedOp::Aref).
          ((hm-boxed-p state ta)
           (if (hm-unifies-p state ti 'int64)
               'boxed
               (error "`fetch` index must be int64")))
          ((not (hm-unifies-p state ta (list 'array elem)))
           (error "`fetch` expects an array"))
          ((not (hm-unifies-p state ti 'int64))
           (error "`fetch` index must be int64"))
          (t (hm-note-word-access! state (hm-walk state elem)))))))

(defun hm-note-word-access! (state elem)
  "Return ELEM. In codegen, an array access whose element type is still a
variable is lowered with the one-word layout; record it, since a packed
float32 array must not resolve there (#425). Mirrors Cx::note_word_access."
  (progn
    (if (and (hm-codegen-p state) (hm-tvar-p elem))
        (sethash state 'word-elems (cons elem (gethash state 'word-elems)))
        nil)
    elem))

(defun hm-check-word-accesses! (state)
  "Signal when a recorded one-word access resolved to FLOAT32 (#425).
Mirrors Cx::check_word_accesses."
  (if (exists (lambda (e) (eq (hm-walk state e) 'float32)) (gethash state 'word-elems))
      (error "an array is accessed before its element type is known to be float32 (packed); annotate it as (array float32)")
      nil))

(defun hm-elab-store (state tyenv args)
  "`(store a i v)` : (array a) int64 a -> a."
  (if (not (= (length args) 3))
      (error (concat "`store` expects 3 args, got " (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args)))
            (ti (hm-elab state tyenv (cadr args)))
            (tv (hm-elab state tyenv (caddr args)))
            (elem (hm-fresh state)))
        (cond
          ;; #476: a BOXED receiver stores a handle (BoxedOp::Aset); no
          ;; silent boxing of the value.
          ((hm-boxed-p state ta)
           (cond
             ((not (hm-unifies-p state ti 'int64))
              (error "`store` index must be int64"))
             ((not (hm-unifies-p state tv 'boxed))
              (error "`store` value type does not match element type boxed"))
             (t 'boxed)))
          ((not (hm-unifies-p state ta (list 'array elem)))
           (error "`store` expects an array"))
          ((not (hm-unifies-p state ti 'int64))
           (error "`store` index must be int64"))
          ;; #821: a store returns the value it was given, so a plain
          ;; literal beside a sized element type stays plain: well typed when
          ;; in range, but not compiled. Mirrors Cx::elab_store.
          ((and (hm-sized-word-p (hm-walk state elem))
                (numberp (caddr args))
                (eq (integer-type (caddr args)) 's64))
           (progn
             (hm-check-sized-lit! (hm-walk state elem) (caddr args) 'store)
             (if (hm-codegen-p state)
                 (error (concat "`store` of the plain integer "
                                (princ-to-string (caddr args))
                                " into an array of a declared width"))
                 'int64)))
          ((not (hm-unifies-p state tv elem))
           (error "`store` value type does not match the element type"))
          (t
           (if (and (not (hm-codegen-p state)) (hm-loses-any-p state tv elem))
               (hm-mixed-array! state tyenv ta)
               nil)
           (hm-note-word-access! state (hm-walk state elem)))))))

(defun hm-mixed-array! (state tyenv ta)
  "An unknown value went into an array of type TA among specific ones: the
array has no one element type, under whatever names it is known here (#792)."
  (let* ((w (hm-walk state ta))
         (shared (if (eq (hm-tag w) 'array) (hm-last-var state (cadr w)) nil)))
    (while (and shared tyenv)
      (if (hm-mentions-p state shared (cdr (car tyenv)))
          (hm-reassigned! state (length (cdr tyenv)))
          nil)
      (setq tyenv (cdr tyenv)))))

(defun hm-elab-array-len (state tyenv args)
  "`(array-length* a)` : (array a) -> int64."
  (if (not (= (length args) 1))
      (error (concat "`array-length*` expects 1 arg, got "
                     (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args))))
        (cond
          ;; #476: BoxedOp::Len on a handle to a general array.
          ((hm-boxed-p state ta) 'int64)
          ((hm-unifies-p state ta (list 'array (hm-fresh state))) 'int64)
          (t (error "`array-length*` expects an array"))))))

;;; ---- the boxed intrinsics (#476) ------------------------------------------

(defun hm-elab-equal (state tyenv args)
  "`(equal a b)` at a BOXED operand: both operands boxed, result BOOL
(BoxedOp::Equal). Any other operand combination falls through to the
ordinary call path, unchanged from before the arm existed. Mirrors
Cx::elab_equal."
  (if (= (length args) 2)
      (let ((ta (hm-elab state tyenv (car args)))
            (tb (hm-elab state tyenv (cadr args))))
        (if (or (hm-boxed-p state ta) (hm-boxed-p state tb))
            (if (and (hm-unifies-p state ta 'boxed) (hm-unifies-p state tb 'boxed))
                'bool
                (error "`equal` operands disagree"))
            ;; Fall through to the call rule, which re-elaborates the
            ;; arguments exactly as the native `elab_call` does after
            ;; `elab_equal`; re-elaborating a pure argument yields the same
            ;; type, so the verdict is unchanged from an arm-less dispatch.
            (hm-elab-call state tyenv 'equal args)))
      (hm-elab-call state tyenv 'equal args)))

(defun hm-elab-hash-code (state tyenv args)
  "`(hash-code x)` at a BOXED operand: INT64 (BoxedOp::Hash). Any other
operand falls through to the ordinary call path. Mirrors Cx::elab_hash_code."
  (if (= (length args) 1)
      (let ((ta (hm-elab state tyenv (car args))))
        (if (hm-boxed-p state ta)
            'int64
            (hm-elab-call state tyenv 'hash-code args)))
      (hm-elab-call state tyenv 'hash-code args)))


(defun hm-elab-char-code (state tyenv args)
  "`(char-code c)` : char -> int64. The evaluator also accepts a non-empty
STRING (the first char's code point), so the checker must too -- it must never
reject a program the interpreter would run."
  (if (not (= (length args) 1))
      (error (concat "`char-code` expects 1 arg, got " (princ-to-string (length args))))
      (let* ((ta (hm-elab state tyenv (car args)))
             (w (hm-walk state ta))
             (accepts (cond
                        ;; Codegen: only a scalar CHAR lowers to a word.
                        ((hm-codegen-p state) (hm-unifies-p state ta 'char))
                        ((member w '(char string any)) t)
                        ((eq (hm-tag w) 'array)
                         (or (eq (cadr w) 'char) (eq (cadr w) 'any)
                             (hm-tvar-p (cadr w))))
                        ((hm-tvar-p w) (hm-unifies-p state ta 'char))
                        (t nil))))
        (if accepts 'int64 (error "`char-code` expects char or string")))))

(defun hm-elab-code-char (state tyenv args)
  "`(code-char n)` : int64 -> string."
  (if (not (= (length args) 1))
      (error (concat "`code-char` expects 1 arg, got " (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args))))
        (cond
          ((not (hm-unifies-p state ta 'int64))
           (error "`code-char` expects int64"))
          ;; The evaluator returns a one-character string, which has no
          ;; compiled form in a plain defun.
          ((hm-codegen-p state)
           (error "`code-char` returns a string, which has no compiled form in a plain defun"))
          (t 'string)))))

;;; ---- record rules (the row-typing core the condensation layer needs) ------

(defun hm-quoted-field (arg)
  "The quoted field symbol of a `(quote f)` argument, or NIL for a computed
field expression (which falls back to the dynamic path)."
  (if (and (consp arg) (eq (car arg) 'quote) (symbolp (cadr arg)))
      (cadr arg)
      nil))

(defun hm-elab-record-ref (state tyenv args)
  "`(record-ref x 'f)` : (record ((f a)) r) -> a -- the checker-native ROW
rule. This is what makes row types DERIVED end to end: any function reading a
field through the primitive infers an open record requirement with no
declare-type! axioms. A nominal record argument satisfies it by subsumption."
  (if (not (= (length args) 2))
      (error (concat "`record-ref` expects 2 args, got "
                     (princ-to-string (length args))))
      (let ((tx (hm-elab state tyenv (car args)))
            (field (hm-quoted-field (cadr args))))
        (if (null field)
            'any
            (let ((alpha (hm-fresh state)) (rho (hm-fresh state)))
              (if (hm-unifies-p state tx (list 'record (list (cons field alpha)) rho))
                  (hm-walk state alpha)
                  (error (concat "`record-ref`: no field "
                                 (princ-to-string field)))))))))

(defun hm-elab-record-with (state tyenv args)
  "`(record-with x 'f v)` : typed functional update, same record type out."
  (if (not (= (length args) 3))
      (error (concat "`record-with` expects 3 args, got "
                     (princ-to-string (length args))))
      (let ((tx (hm-elab state tyenv (car args)))
            (tv (hm-elab state tyenv (caddr args)))
            (field (hm-quoted-field (cadr args))))
        (if (null field)
            'any
            (let ((alpha (hm-fresh state)) (rho (hm-fresh state)))
              (cond
                ((not (hm-unifies-p state tx (list 'record (list (cons field alpha)) rho)))
                 (error (concat "`record-with`: no field " (princ-to-string field))))
                ((not (hm-unifies-p state tv alpha))
                 (error "`record-with`: replacement value type mismatch"))
                (t (hm-walk state tx))))))))

(defun hm-elab-record-new (state tyenv args)
  "`(record-new 'brand v1 ... vn)` : the BRANDED constructor rule -- looks the
brand up in the registry, unifies each argument with its field type, and
returns the NOMINAL type. This is what makes record-new values carry their
brand in checked code. An unquoted or unregistered brand degrades to ANY."
  (if (null args)
      (error "`record-new` expects a brand and field values")
      (let ((brand (hm-quoted-field (car args)))
            (vals (cdr args)))
        (cond
          ((null brand) (progn (hm-elab-all state tyenv vals) 'any))
          ((hm-struct-p brand)
           (let ((fields (hm-struct-def brand)))
             (if (not (= (length vals) (length fields)))
                 (error (concat "`record-new`: " (princ-to-string brand)
                                " has " (princ-to-string (length fields))
                                " field(s), got " (princ-to-string (length vals))
                                " value(s)"))
                 (progn
                   (mapcar (lambda (v f)
                             (let ((ta (hm-elab state tyenv v)))
                               (if (hm-unifies-p state ta (cdr f))
                                   nil
                                   (error (concat "`record-new`: field "
                                                  (princ-to-string (car f)))))))
                           vals fields)
                   (list 'struct brand)))))
          ((hm-generic-p brand)
           (let* ((def (hm-generic-def brand))
                  (fields (hm-generic-fields def)))
             (if (not (= (length vals) (length fields)))
                 (error (concat "`record-new`: " (princ-to-string brand)
                                " has " (princ-to-string (length fields))
                                " field(s), got " (princ-to-string (length vals))
                                " value(s)"))
                 (let* ((fresh (mapcar (lambda (i) (hm-fresh state))
                                       (hm-iota (hm-generic-arity def))))
                        (m (hm-canonical-subst fresh)))
                   (progn
                     (mapcar (lambda (v f)
                               (let ((ta (hm-elab state tyenv v))
                                     (want (hm-subst-vars (cdr f) m)))
                                 (if (hm-unifies-p state ta want)
                                     nil
                                     (error (concat "`record-new`: field "
                                                    (princ-to-string (car f)))))))
                             vals fields)
                     (list 'app brand fresh))))))
          (t (progn (hm-elab-all state tyenv vals) 'any))))))

;;; ---- the sum eliminator ---------------------------------------------------

(defun hm-owning-variant (ctor)
  "The declared (non-parametric) variant owning constructor brand CTOR."
  (let ((hit (filter (lambda (n) (member ctor (hm-variant-ctors n)))
                     (keys $hm-variants))))
    (if hit (car hit) nil)))

(defun hm-elab-variant-case (state tyenv args)
  "`(variant-case x (ctor (vars...) body...) ... [(else body...)])` -- the sum
eliminator. The scrutinee unifies with each clause ctor's OWNING variant (so
mixed-variant clauses clash); clause vars bind positionally to the ctor's
field types; every clause body joins to one result type. Exhaustiveness stays
a runtime concern. Mirrors Cx::elab_variant_case."
  (if (null args)
      (error "`variant-case` expects a scrutinee and clauses")
      (let ((tx (hm-elab state tyenv (car args)))
            (result nil))
        (mapc (lambda (clause)
                (let ((parts (if (consp clause) clause nil)))
                  (if (or (null parts) (not (symbolp (car parts))))
                      (error "`variant-case`: clause must start with a constructor or `else`")
                      (let* ((ctor (car parts))
                             (bound (if (eq ctor 'else)
                                        (cons nil (cdr parts))
                                        (hm-variant-clause state tx ctor parts)))
                             (body (cdr bound))
                             (bt (if (null body)
                                     'any
                                     (hm-elab-with-vars state clause tyenv (car bound) body))))
                        (setq result (hm-join-clause state result bt
                                                     "`variant-case` clauses disagree"))))))
              (cdr args))
        (if result result 'any))))

(defun hm-variant-clause (state tx ctor parts)
  "One VARIANT-CASE clause as (VARS . BODY-FORMS), VARS an alist of its
positional variables and their types."
  (if (< (length parts) 2)
      (error (concat "`variant-case`: clause for " (princ-to-string ctor)
                     " needs a binding list"))
      (let ((vars (cadr parts)))
        (if (not (every #'symbolp vars))
            (error (concat "`variant-case`: clause for " (princ-to-string ctor)
                           " binds a non-symbol"))
            (let ((field-tys (hm-variant-clause-fields state tx ctor vars)))
              (if (not (= (length vars) (length field-tys)))
                  (error (concat "`variant-case`: clause for " (princ-to-string ctor)
                                 " binds " (princ-to-string (length vars))
                                 " var(s) but " (princ-to-string ctor) " has "
                                 (princ-to-string (length field-tys)) " field(s)"))
                  (cons (mapcar #'cons vars field-tys) (cddr parts))))))))

(defun hm-variant-clause-fields (state tx ctor vars)
  "The clause constructor's field types, after unifying the scrutinee with the
constructor's owning variant (or, for an unregistered brand, the gradual
frontier)."
  (cond
    ((hm-struct-p ctor)
     (let* ((owner (hm-owning-variant ctor))
            (want (if owner (list 'variant owner) (list 'struct ctor))))
       (if (hm-unifies-p state tx want)
           (mapcar #'cdr (hm-struct-def ctor))
           (error "`variant-case`: scrutinee does not match the clause constructor"))))
    ((hm-generic-p ctor)
     (let* ((def (hm-generic-def ctor))
            (fresh (mapcar (lambda (i) (hm-fresh state))
                           (hm-iota (hm-generic-arity def))))
            (m (hm-canonical-subst fresh))
            (owner (hm-generic-variant def))
            (want (if (and owner (hm-generic-p owner))
                      (list 'app owner fresh)
                      (list 'app ctor fresh))))
       (if (hm-unifies-p state tx want)
           (mapcar (lambda (f) (hm-subst-vars (cdr f) m)) (hm-generic-fields def))
           (error "`variant-case`: scrutinee does not match the clause constructor"))))
    ;; Unregistered at check time: the gradual frontier.
    (t (mapcar (lambda (v) 'any) vars))))

;;; ---- calls: protocols, declared axioms, derived schemes, the frontier ----

;;; The host's typed-function registry, consulted through SIGNATURE when the
;;; host has one. This is the portable stand-in for `Cx::elab_call`'s FIRST
;;; arm (`by_name`): a natively typed/compiled function has a concrete,
;;; MONOMORPHIC signature, and the native checker demands exactly that
;;; signature at every call site rather than re-deriving a polymorphic scheme
;;; from the callee's body. Consulting it keeps both hosts' verdicts aligned
;;; wherever the host can actually answer.
;;;
;;; It is strictly OPTIONAL, and its absence is not a gap: a host with no
;;; typed registry has no monomorphic signature to report in the first place,
;;; so the DERIVED path below (which reads the callee's own body) is the
;;; complete and correct answer there. SIGNATURE is an existing introspection
;;; primitive, not a hook added for this file.
(def $hm-host-signature (if (boundp 'signature) (eval 'signature) nil))

(defun hm-before-arrow (sig)
  "SIG's elements up to (not including) the `->` marker; NIL if absent.
Written out rather than reaching for POSITION/SUBSEQ so this file depends
only on the kernel and the core list vocabulary."
  (cond
    ((null sig) nil)
    ((eq (car sig) '->) nil)
    (t (cons (car sig) (hm-before-arrow (cdr sig))))))

(defun hm-after-arrow (sig)
  "SIG's tail starting AT the `->` marker, or NIL if there is none."
  (cond
    ((null sig) nil)
    ((eq (car sig) '->) sig)
    (t (hm-after-arrow (cdr sig)))))

(defun hm-parse-signature-ty (form)
  "A type as the host's `signature`/`see-type` render it (ty_name): the
DECLARE-TYPE! grammar plus `boxed`, which only the annotation grammar and a
rendered signature can spell (#476: never inferred, never declared)."
  (if (eq form 'boxed) 'boxed (hm-parse-ty form nil)))

(defun hm-parse-signature (sig)
  "The surface signature `(t1 t2 -> r)` / `(-> r)` as an internal arrow."
  (let ((tail (hm-after-arrow sig)))
    (if (or (null tail) (null (cdr tail)))
        (error "not a signature")
        (list '-> (mapcar #'hm-parse-signature-ty (hm-before-arrow sig))
              (hm-parse-signature-ty (cadr tail))))))

(defun hm-host-arrow (name)
  "NAME's host-registered MONOMORPHIC arrow, or NIL when the host has no
typed registry, does not know NAME, or reports a signature this checker's
type language cannot express."
  (if (null $hm-host-signature)
      nil
      (let ((sig (handler-case (funcall $hm-host-signature name)
                   (error (e) nil))))
        (if (consp sig)
            (handler-case (hm-parse-signature sig) (error (e) nil))
            nil))))

(defun hm-elab-call (state tyenv name args)
  (if (hm-codegen-p state)
      (hm-elab-call-codegen state tyenv name args)
      (hm-elab-call-checking state tyenv name args)))

(defun hm-elab-call-checking (state tyenv name args)
  "A call to NAME. Mirrors Cx::elab_call's checking-mode order: the host's
typed registry first (see HM-HOST-ARROW), then a typed PROTOCOL (several
instance schemes, selected by the dispatch argument's shape), then a DECLARED
axiom, then an on-demand DERIVED scheme (a recursion assumption, a memoized
result, or a check of the callee's own lambda body), and only then the
gradual frontier."
  (let ((host (hm-host-arrow name)))
    (cond
      (host (hm-apply-arrow state tyenv name host args "registered"))
      ((hm-protocol-p name) (hm-elab-protocol-call state tyenv name args))
      ((hm-declared-scheme name) (hm-elab-declared-call state tyenv name args))
      ;; #775, #793: a macro, fexpr or VAU operative with no rule of its own.
      ;; Nothing says its operands are evaluated once, in this scope, or at
      ;; all, so they are not elaborated.
      ((hm-operative-p name) (hm-may-assign! state tyenv args) 'any)
      (t (let ((derived (hm-elab-derived-call state tyenv name args)))
           (if derived
               (cdr derived)
               ;; Gradual frontier: an unknown/untyped callee yields ANY. The
               ;; arguments are still elaborated so type errors INSIDE them
               ;; surface, but left unconstrained (the callee makes no demand).
               (progn (hm-elab-all state tyenv args) 'any)))))))

(defun hm-operative-p ($hm-name)
  "Is $HM-NAME's current value a macro, a fexpr or a VAU operative? Mirrors the
native resolver's Callee::Operative. EVAL sees this function's own parameter,
hence a name no program uses."
  (let ((value (handler-case (eval $hm-name) (error (e) nil))))
    (cond
      ((null value) nil)
      ((macrop value) t)
      (t (let ((src (handler-case (see-source value) (error (e) nil))))
           (if (and (consp src) (member (car src) '(vau $vau fexpr))) t nil))))))

(defun hm-apply-arrow (state tyenv name arrow args what)
  "Instantiated ARROW applied to ARGS: arity-check, then unify each argument
against its parameter. Returns the result type."
  (if (not (eq (hm-tag arrow) '->))
      ;; A declared non-arrow type says nothing useful about a call.
      (progn (hm-elab-all state tyenv args) 'any)
      (if (not (= (length (cadr arrow)) (length args)))
          (error (concat "`" (princ-to-string name) "` expects "
                         (princ-to-string (length (cadr arrow))) " args, got "
                         (princ-to-string (length args)) " (" what " type)"))
          (progn
            (hm-pass-args state name
                          (mapcar (lambda (a) (hm-elab state tyenv a)) args)
                          (cadr arrow))
            (caddr arrow)))))

(defun hm-pass-args (state name arg-tys params)
  "Pass arguments of types ARG-TYS to parameters of types PARAMS. If a type
variable met one constructor of a variant and then its sibling, all
constructors are read as their variant instead. Mirrors Cx::pass_args."
  (if (or (hm-unify-args state arg-tys params)
          (hm-unify-args state
                         (mapcar (lambda (ty) (hm-widen-deep state ty)) arg-tys)
                         params))
      t
      (error (concat "in call to `" (princ-to-string name)
                     "`: argument type mismatch"))))

(defun hm-pass-recursive-args (state name arg-tys params)
  "HM-PASS-ARGS for a call of NAME, a function that is being checked. An
unknown value passed for a parameter of a specific type makes that parameter
ANY: the function is then checked again (HM-WIDENING). Mirrors
Cx::elab_recursive_args."
  (hm-pass-args state name arg-tys params)
  (let ((i -1))
    (mapc (lambda (p)
            (setq i (+ i 1))
            (if (hm-loses-any-p state (nth i arg-tys) p)
                (sethash state 'open (cons (cons name i) (gethash state 'open)))
                nil))
          params)))

(defun hm-unify-args (state args params)
  "Unify the argument types ARGS with the parameter types PARAMS. A type
variable that receives ANY from one argument is ANY, whatever the others are
and whichever comes first. T, or NIL if they do not fit, in which case no
variable stays bound. Mirrors Infer::unify_args."
  (let ((mark (gethash state 'trail)) (unknown nil) (result nil))
    (while (null result)
      (mapc (lambda (v) (hm-absorb-any! state (list 'tvar v))) unknown)
      (if (handler-case (progn (hm-unify-list! state args params) t)
            (error (e) nil))
          (let* ((all (hm-lossy-vars-in state args params nil))
                 (bound (if all
                            (hm-trail-since (gethash state 'trail) mark)
                            nil))
                 ;; One bound before this call is some other expression's type.
                 (lossy (filter (lambda (v)
                                  (and (member v bound) (not (member v unknown))))
                                all)))
            (if lossy
                (progn (hm-rollback! state mark)
                       (setq unknown (append lossy unknown)))
                (setq result 'fits)))
          (progn (hm-rollback! state mark)
                 (setq result 'clash))))
    (eq result 'fits)))

(defun hm-trail-since (trail mark)
  "The entries of TRAIL that are newer than MARK, an earlier value of it."
  (let ((new nil))
    (dotimes (i (- (length trail) (length mark)))
      (setq new (cons (car trail) new))
      (setq trail (cdr trail)))
    new))

(defun hm-lossy-vars (state arg param acc)
  "ACC with the variables written in the parameter type PARAM that an argument
of type ARG fills with ANY although another argument made them specific.
Meaningful after the arguments were unified. Mirrors Infer::lossy_vars."
  (if (hm-tvar-p param)
      (if (hm-loses-any-p state arg param) (cons (cadr param) acc) acc)
      (let* ((w (hm-settle state arg)) (tag (hm-tag w)))
        (cond
          ((or (null tag) (not (eq tag (hm-tag param)))) acc)
          ((member tag '(list array)) (hm-lossy-vars state (cadr w) (cadr param) acc))
          ((eq tag 'pair)
           (hm-lossy-vars state (cadr w) (cadr param)
                          (hm-lossy-vars state (caddr w) (caddr param) acc)))
          ((eq tag 'app) (hm-lossy-vars-in state (caddr w) (caddr param) acc))
          ((eq tag '->) (hm-lossy-vars state (caddr w) (caddr param) acc))
          ((eq tag 'record)
           (mapc (lambda (f)
                   (let ((p (assoc (car f) (cadr param))))
                     (if p (setq acc (hm-lossy-vars state (cdr f) (cdr p) acc)) nil)))
                 (cadr w))
           acc)
          (t acc)))))

(defun hm-lossy-vars-in (state args params acc)
  "HM-LOSSY-VARS over two lists, stopping at the shorter."
  (if (or (null args) (null params))
      acc
      (hm-lossy-vars-in state (cdr args) (cdr params)
                        (hm-lossy-vars state (car args) (car params) acc))))

(defun hm-elab-declared-call (state tyenv name args)
  (hm-apply-arrow state tyenv name
                  (hm-instantiate state (hm-declared-scheme name))
                  args "declared"))

(defun hm-instance-shape-matches (param arg)
  "Does an argument's WALKED type structurally match an instance scheme's
dispatch-parameter shape? Selection only -- real unification follows once an
instance is chosen. Mirrors Cx::instance_shape_matches."
  (let ((pt (hm-tag param)) (at (hm-tag arg)))
    (cond
      ((and (null pt) (null at)) (and (hm-scalar-p param) (eq param arg)
                                      (not (eq param 'any))))
      ((and (eq pt 'struct) (eq at 'struct)) (eq (cadr param) (cadr arg)))
      ((and (eq pt 'app) (eq at 'app))
       (or (eq (cadr param) (cadr arg))
           (eq (hm-generic-variant (hm-generic-def (cadr arg))) (cadr param))))
      ((and (eq pt 'variant) (eq at 'variant)) (eq (cadr param) (cadr arg)))
      ((and (eq pt 'variant) (eq at 'struct))
       (if (member (cadr arg) (hm-variant-ctors (cadr param))) t nil))
      ((and pt at (eq pt at) (member pt '(list array pair record))) t)
      (t nil))))

(defun hm-elab-protocol-call (state tyenv name args)
  "Select the instance whose dispatch-position parameter shape matches the
corresponding argument, then unify every argument against the instantiated
instance scheme. Fn-first protocols (MAP) dispatch on position 1. An
unresolved dispatch argument stays gradual -- but when every instance agrees
on one GROUND result type, the result is still known. Mirrors
Cx::elab_protocol_call."
  (let* ((instances (hm-protocol-instances name))
         (d (hm-protocol-dispatch-index name)))
    (if (<= (length args) d)
        (error (concat "`" (princ-to-string name)
                       "`: protocol calls need at least "
                       (princ-to-string (+ d 1)) " arguments"))
        (let* ((arg-tys (mapcar (lambda (a) (hm-elab state tyenv a)) args))
               (w (hm-walk state (nth d arg-tys))))
          (if (or (hm-tvar-p w) (eq w 'any))
              (hm-protocol-shared-result instances)
              (hm-protocol-select state name instances d w arg-tys args))))))

(defun hm-protocol-shared-result (instances)
  "When every instance's return type is the SAME ground type, that is still
the result even with an unresolved dispatch argument; otherwise ANY."
  (let ((shared 'none) (ok t))
    (mapc (lambda (inst)
            (let ((ty (caddr inst)))
              (if (eq (hm-tag ty) '->)
                  (let ((r (caddr ty)))
                    (cond
                      ((hm-tvar-p r) (setq ok nil))
                      ((eq shared 'none) (setq shared r))
                      ((equal shared r) nil)
                      (t (setq ok nil))))
                  nil)))
          instances)
    (if (and ok (not (eq shared 'none))) shared 'any)))

(defun hm-protocol-select (state name instances d w arg-tys args)
  (let ((chosen nil))
    (mapc (lambda (inst)
            (if chosen
                nil
                (let ((ty (caddr inst)))
                  (if (and (eq (hm-tag ty) '->)
                           (> (length (cadr ty)) d)
                           (hm-instance-shape-matches (nth d (cadr ty)) w))
                      (setq chosen inst)
                      nil))))
          instances)
    ;; An instance for a type variable stands for the fallback; it comes last.
    (mapc (lambda (inst)
            (let ((ty (caddr inst)))
              (if (and (null chosen) (eq (hm-tag ty) '->)
                       (> (length (cadr ty)) d)
                       (hm-tvar-p (nth d (cadr ty))))
                  (setq chosen inst)
                  nil)))
          instances)
    (if (null chosen)
        (error (concat "no `" (princ-to-string name) "` instance for "
                       (hm-type-name w)))
        (let ((ty (hm-instantiate state chosen)))
          (if (not (= (length (cadr ty)) (length args)))
              (error (concat "`" (princ-to-string name) "`: this instance expects "
                             (princ-to-string (length (cadr ty))) " args, got "
                             (princ-to-string (length args))))
              (progn
                (hm-pass-args state name arg-tys (cadr ty))
                (caddr ty)))))))

;;; ---- on-demand derivation of a callee's own scheme ------------------------

(defun hm-elab-derived-call (state tyenv name args)
  "The derived-scheme path for an unknown callee. Returns (T . TY) or NIL when
nothing can be derived (the caller then stays gradual). Mirrors
Cx::derived_call."
  (let ((assumed (gethash (gethash state 'assumptions) name)))
    (if assumed
        ;; A callee currently being checked up-stack: use its in-flight
        ;; monotype arrow (the standard monomorphic-recursion assumption).
        (if (not (= (length (cadr assumed)) (length args)))
            ;; The function under check is the one the native checker reaches
            ;; through its provisional REGISTRY entry rather than through the
            ;; recursion assumption, and that arm rejects a wrong-arity call
            ;; outright instead of conceding the gradual frontier. A nested
            ;; callee keeps the assumption's own permissive behaviour.
            (if (progn (hm-rely-on! state (gethash (gethash state 'depths) name))
                       (and name (eq name (gethash state 'self))))
                (error (concat "`" (princ-to-string name) "` expects "
                               (princ-to-string (length (cadr assumed)))
                               " args, got " (princ-to-string (length args))))
                nil)
            (progn
              (hm-rely-on! state (gethash (gethash state 'depths) name))
              (hm-pass-recursive-args state name
                                      (mapcar (lambda (a) (hm-elab state tyenv a)) args)
                                      (cadr assumed))
              (cons t (hm-walk state (caddr assumed)))))
        (let ((scheme (hm-derived-scheme state name)))
          (if (eq scheme 'none)
              nil
              (let ((inst (hm-instantiate state scheme)))
                (if (eq (hm-tag inst) '->)
                    (cons t (hm-apply-arrow state tyenv name inst args "inferred"))
                    nil)))))))

(defun hm-rely-on! (state depth)
  "The derivation in flight read the assumption of the function at DEPTH."
  (if (< depth (gethash state 'relied)) (sethash state 'relied depth) nil))

(defun hm-derived-scheme (state name)
  "NAME's scheme derived on demand from its own lambda body, memoized for this
run. The marker NONE records a callee that could not be derived (variadic, not
a plain lambda, or failing its own check) so it is not re-attempted; such
calls stay gradual -- the callee's own error is reported at its own
definition, not here."
  (let ((memo (gethash state 'derived)))
    (if (has-key-p memo name)
        (progn (if (member name (gethash state 'tainted)) (hm-rely-on! state 0) nil)
               (gethash memo name))
        (let* ((src (hm-lambda-source name))
               (relied (gethash state 'relied))
               (scheme (if (null src)
                           'none
                           (handler-case
                               (hm-check-callee state name (car src) (cdr src))
                             (error (e) 'none)))))
          ;; HM-CHECK-CALLEE left in RELIED what this derivation read.
          (sethash memo name scheme)
          (if (and src (<= (gethash state 'relied) (gethash state 'depth)))
              (sethash state 'tainted (cons name (gethash state 'tainted)))
              (sethash state 'relied 1000000000))
          (hm-rely-on! state relied)
          scheme))))

(defun hm-check-callee (state name params body)
  "Check a callee's own body inside this run and return its generalized
scheme. The callee's fresh variables join the AVOID set for the duration (so
deeper callees do not quantify them), and its arrow is generalized avoiding
every ENCLOSING in-flight variable. Mirrors Cx::check_callee."
  (if (null body)
      (error "empty body")
      (let* ((ptys (mapcar (lambda (p) (hm-fresh state)) params))
             (ret (hm-fresh state))
             (own-vars (mapcar #'cadr (cons ret ptys)))
             (mark (gethash state 'trail))
             (tainted (gethash state 'tainted))
             (pending (gethash state 'reassigned)))
        (progn
          (sethash (gethash state 'assumptions) name (list '-> ptys ret))
          (sethash state 'depth (+ (gethash state 'depth) 1))
          (sethash (gethash state 'depths) name (gethash state 'depth))
          (sethash state 'relied 1000000000)
          (sethash state 'avoid (append (gethash state 'avoid) own-vars))
          (let ((outcome (handler-case
                             (hm-with-widen-policies
                              state name
                              (lambda ()
                                (hm-check-callee-body state name params ptys body ret)))
                           (error (e) nil))))
            ;; The assumption and the avoid-set entries are unwound whether or
            ;; not the body checked, so a failed callee never leaks state into
            ;; the enclosing check.
            (progn
              (remhash (gethash state 'assumptions) name)
              (sethash state 'depth (- (gethash state 'depth) 1))
              (sethash state 'reassigned pending)
              (sethash state 'avoid
                       (filter (lambda (v) (not (member v own-vars)))
                               (gethash state 'avoid)))
              ;; The call is gradual then, so nothing half learned may remain.
              (if (null outcome)
                  (progn (hm-forget-since! state mark tainted)
                         (error "callee check failed"))
                  (hm-generalize-avoiding state (list '-> ptys outcome)
                                          (gethash state 'avoid)))))))))

(defun hm-check-callee-body (state name params ptys body ret)
  "Elaborate a callee body, tie it to its assumed return variable and return the
body's own type: a nested ANY that met a specific assumption is in it only.

The self-recursion honesty rule: for a SELF-RECURSIVE callee a recursive call
site unifies against RET while the body is still being elaborated, so an
ordinary sibling clause can concretize RET before the body's OWN top-level
nil-vs-non-list join decides the honest answer is ANY. When that happens BT
(the body's final, authoritative type) is ANY even though RET was already
pinned; unify(any, ret) alone cannot undo that, because ANY only absorbs a
still-FREE variable. Trust BT and force RET back to ANY rather than let the
internal concretization leak into the generalized scheme."
  (let* ((bt (hm-elab-function-body state name params ptys body))
         (wbt (hm-walk state bt)))
    ;; #505: the same holds when RET is still free -- unify(any, ret) would
    ;; leave it free and generalization would turn the gradual ANY into a
    ;; FORALL any caller could instantiate.
    (if (eq wbt 'any)
        (hm-force-any! state (cadr ret))
        (if (hm-unifies-p state bt ret)
            nil
            (error "return type mismatch across branches")))
    bt))

;;; ==========================================================================
;;; 7b. CODEGEN mode: the compileable-type GATE (mirrors `checking: false`).
;;; ==========================================================================
;;;
;;; Section 7 ports the elaborator under `checking: true`. The SAME native
;;; elaborator has a second mode, `checking: false`, and that mode is the
;;; kernel's admission test for native code: `Jit::infer_untyped`,
;;; `compile_reason` and `define` run it and then `Infer::resolve` every
;;; signature type into the compileable sub-lattice -- int64, float64, bool,
;;; char, (array T), struct. A function that passes is a member of the TYPED
;;; ISLAND; one that fails stays interpreted. This section ports that mode:
;;; the typing half of it. `Core` emission and Cranelift stay in the kernel by
;;; definition; what a portable front end owns is the DECISION.
;;;
;;; Codegen mode differs from checking in exactly the ways `elaboration.rs`
;;; gates on `self.checking`, each mirrored here:
;;;
;;;   - literals: only numbers, floats and TRUE/FALSE; a string, a char, nil
;;;     or anything else is "unsupported literal";
;;;   - a free symbol is "unbound variable", not the gradual ANY;
;;;   - an `if` condition, a `not` operand and every `and`/`or` operand must
;;;     be BOOL, and `and`/`or` yield BOOL;
;;;   - arithmetic and comparison RESOLVE their operand kind eagerly, at every
;;;     fold step (the native path chooses the iadd/fadd node right there), so
;;;     an operand still ambiguous at that point blocks the function even when
;;;     a later form would have pinned it;
;;;   - `setq` (local slots only), `while`, `for`, the float intrinsics,
;;;     `float`, the bitwise family, constant-shift `ash`, `abs`, binary
;;;     `min`/`max` and the SIMD array family are rules HERE and not in
;;;     checking mode;
;;;   - `cons`/`car`/`cdr`/`list`/`null`/`record-*`/`append`/`concat`/
;;;     `quote`/`cond`/`variant-case`/`when`/`unless` are checking-only, so
;;;     here they fall to the call rule -- and the codegen call rule knows no
;;;     declared scheme, no protocol and derives nothing: a callee is in the
;;;     run's REGISTRY (HM-REGISTRY-ARROW, the stand-in for `Jit::by_name`:
;;;     the in-flight group), or a host-typed function (`signature`), or
;;;     FUNCALL/APPLY (ANY, which then fails to resolve), or it is "call to
;;;     unknown function".
;;;
;;; Reproducing the eager resolution and the closed call rule is what makes
;;; this a GATE the kernel agrees with rather than an optimistic estimate: a
;;; function this mode admits, handed to `defun-typed` with the signature it
;;; resolved, is accepted by the kernel. tests/test_typed_island.rs holds both
;;; hosts to that over the whole standard library.

(defun hm-arith-kind-p (ty)
  "Ty::as_num: the kinds arithmetic lowers to; a declared width rides the
int64 word (u64 the unsigned one), so it is one too (issue #821)."
  (if (member ty $hm-arith-words) t nil))

(defun hm-array-elem-kind-p (ty)
  "The array family's element kinds: int64/float64/float32 only. A declared
width is NOT an array element (arrays of a width are refused at parse), so
unlike HM-ARITH-KIND-P this excludes the sized words. Mirrors
Cx::reduce_elem_kind's explicit match."
  (if (member ty '(int64 float64 float32)) t nil))

(defun hm-resolve (state ty)
  "Drive TY to a concrete COMPILEABLE type, or signal why it cannot be. Mirrors
Infer::resolve, the codegen gate, message for message: a still-free variable
is `ambiguous`, a checkable-only type `is not compileable`. A nominal STRUCT
passes as-is, exactly as the native arm has it."
  (let ((w (hm-walk state ty)))
    (cond
      ((hm-tvar-p w)
       (error (concat "cannot infer type (ambiguous: type variable ?"
                      (princ-to-string (cadr w)) " is unconstrained)")))
      ((member w $hm-word-types) w)
      ((eq (hm-tag w) 'struct) w)
      ((eq (hm-tag w) 'array) (list 'array (hm-resolve state (cadr w))))
      ((eq w 'any)
       (error (concat "type " (hm-type-name w)
                      " is not compileable (write an explicit `boxed` annotation in a defun-typed/declare-typed signature to carry it through typed code opaquely)")))
      (t (error (concat "type " (hm-type-name w) " is not compileable"))))))

(defun hm-resolve-operand (state ty op)
  "HM-RESOLVE with the codegen path's own wording for an operand of OP (a
symbol, or a string where the native wording is not a symbol: \"min/max\")."
  (handler-case (hm-resolve state ty)
    (error (e)
      (error (concat "`" (princ-to-string op) "`: cannot infer operand type")))))

(defun hm-compileable-ty-p (ty)
  "Does a fully resolved TY lie in the compileable sub-lattice? Mirrors
is_compileable, including its recursion into a struct's fields (read through
the portable registry)."
  (cond
    ((member ty $hm-word-types) t)
    ((eq (hm-tag ty) 'array) (hm-compileable-ty-p (cadr ty)))
    ((eq (hm-tag ty) 'struct)
     (if (every (lambda (f) (hm-compileable-ty-p (cdr f)))
                (hm-struct-def (cadr ty)))
         t nil))
    (t nil)))

(defun hm-elab-form-codegen (state tyenv head args)
  "Cx::elab's dispatch table under `checking: false`."
  (cond
    ((member head '(+ - * / quotient mod remainder rem))
     (hm-elab-bin state tyenv head args))
    ((member head '(< > <= >= = /=)) (hm-elab-cmp state tyenv head args))
    ((eq head 'not) (hm-elab-not state tyenv args))
    ((member head '(and or)) (hm-elab-logic state tyenv head args))
    ((eq head 'if) (hm-elab-if state tyenv args))
    ;; let binds in parallel, let*/let-typed sequentially (#789).
    ((member head '(let let-typed)) (hm-elab-let state tyenv args nil head))
    ((eq head 'let*) (hm-elab-let state tyenv (hm-check-let-star args) nil 'let*))
    ((eq head 'progn) (hm-elab-body state tyenv args))
    ((eq head 'setq) (hm-elab-setq state tyenv args))
    ((eq head 'while) (hm-elab-while state tyenv args))
    ((eq head 'for) (hm-elab-for state tyenv args))
    ((member head '(cond when unless case))
     (hm-elab state tyenv (hm-desugar-branch head args nil)))
    ((eq head 'dotimes) (hm-elab-dotimes state tyenv args))
    ((eq head 'char-code) (hm-elab-char-code state tyenv args))
    ((eq head 'code-char) (hm-elab-code-char state tyenv args))
    ((member head '(array make-array)) (hm-elab-array-new state tyenv args))
    ((member head '(fetch aref)) (hm-elab-fetch state tyenv args))
    ((member head '(store aset)) (hm-elab-store state tyenv args))
    ((eq head 'array-length*) (hm-elab-array-len state tyenv args))
    ((eq head 'equal) (hm-elab-equal state tyenv args))
    ((eq head 'hash-code) (hm-elab-hash-code state tyenv args))
    ((member head '(sqrt sin cos tan exp log))
     (hm-elab-funary state tyenv head 'float64 args))
    ((eq head 'expt) (hm-elab-expt state tyenv args))
    ((member head '(floor ceiling truncate round))
     (hm-elab-funary state tyenv head 'int64 args))
    ((eq head 'float) (hm-elab-float state tyenv args))
    ((eq head 'float32) (hm-elab-float32 state tyenv args))
    ((member head '(logand logior logxor)) (hm-elab-bitwise state tyenv head args))
    ((eq head 'ash) (hm-elab-ash state tyenv args))
    ((eq head 'abs) (hm-elab-abs state tyenv args))
    ((member head '(min max)) (hm-elab-min-max-compiled state tyenv args))
    ;; `to-T`/`wrap-T`/`saturate-T` of an int64 or sized operand (issue #821),
    ;; in both modes. Mirrors Cx::elab_int_conv.
    ((assoc head $hm-int-conv-table) (hm-elab-int-conv state tyenv head args))
    ((member head '(array-div! array-scale! array-fma! array-neg!))
     (hm-elab-array-op state tyenv head args))
    ((member head '(array-add array-sub array-mul))
     (hm-elab-array-alloc state tyenv args))
    ((member head '(array-add! array-sub! array-mul!))
     (hm-elab-array-map2 state tyenv args))
    ((eq head 'array-sum) (hm-elab-array-sum state tyenv args))
    ((eq head 'array-dot) (hm-elab-array-dot state tyenv args))
    (t (hm-elab-call state tyenv head args))))

;;; ---- statements: setq / while / for --------------------------------------

(defun hm-elab-setq (state tyenv args)
  "`(setq var val)` on a LOCAL slot (a parameter or a let binding) only; a
global or dynamic target is not compileable. Mirrors Cx::elab_setq."
  (cond
    ((not (= (length args) 2))
     (error "setq in typed code takes exactly 2 arguments"))
    ((not (symbolp (car args)))
     (error "setq: first argument must be a symbol"))
    (t (let ((hit (hm-lookup tyenv (car args))))
         (if (null hit)
             (error (concat "setq: variable " (princ-to-string (car args))
                            " is not a local binding (only local setq is compileable)"))
             (let ((tv (hm-elab state tyenv (cadr args))))
               (if (hm-unifies-p state (cdr hit) tv)
                   tv
                   (error (concat "setq " (princ-to-string (car args))
                                  ": type mismatch")))))))))

(defun hm-elab-while (state tyenv args)
  "`(while test body...)`: TEST is BOOL or INT64 (truthy word); the value is
always 0, typed BOOL: native code carries NIL as `false`, so a loop in value
position yields NIL as the interpreter does (#524). Mirrors Cx::elab_while,
including its order (BOOL tried first, INT64 second)."
  (if (< (length args) 2)
      (error "while requires a test and at least one body form")
      (let ((tt (hm-elab state tyenv (car args))))
        (if (or (hm-unifies-p state tt 'bool) (hm-unifies-p state tt 'int64))
            (progn (hm-elab-loop-body state tyenv (cdr args)) 'bool)
            (error "while: test must be bool or int64")))))

(defun hm-elab-for (state tyenv args)
  "`(for (var start end [step]) body...)`: START/END/STEP are INT64 in the
OUTER scope, VAR is a fresh INT64 slot for the body, the value is 0 typed BOOL
(NIL, #524). Mirrors Cx::elab_for."
  (if (< (length args) 2)
      (error "for requires a spec list (var start end [step]) and a body")
      (let ((spec (car args)))
        (cond
          ((not (and (consp spec) (member (length spec) '(3 4))))
           (error "for spec must be (var start end [step])"))
          ((not (symbolp (car spec)))
           (error "for: loop variable must be a symbol"))
          (t (progn
               (if (hm-unifies-p state (hm-elab state tyenv (cadr spec)) 'int64)
                   nil
                   (error "for: start must be int64"))
               (if (hm-unifies-p state (hm-elab state tyenv (caddr spec)) 'int64)
                   nil
                   (error "for: end must be int64"))
               (if (= (length spec) 4)
                   (if (hm-unifies-p state (hm-elab state tyenv (nth 3 spec)) 'int64)
                       nil
                       (error "for: step must be int64"))
                   nil)
               (hm-elab-loop-body state (cons (cons (car spec) 'int64) tyenv) (cdr args))
               'bool))))))

(defun hm-elab-dotimes (state tyenv args)
  "`(dotimes (var count [result]) body...)`, desugared to its macro expansion
`(let ((%n count)) (for (var 0 (- %n 1)) body...) [(let ((var %n)) result)])`
with an uninterned count temp. Mirrors Cx::elab_dotimes (#403)."
  (let ((spec (car args)))
    (if (not (and (consp spec) (member (length spec) '(2 3))))
        (error "dotimes spec must be (var count [result])")
        (let ((n (gensym)))
          (hm-elab state tyenv
                   (append (list 'let (list (list n (cadr spec)))
                                 (cons 'for (cons (list (car spec) 0 (list '- n 1))
                                                  (cdr args))))
                           (if (cddr spec)
                               (list (list 'let (list (list (car spec) n))
                                           (caddr spec)))
                               nil)))))))

;;; ---- numeric intrinsics ---------------------------------------------------

(defun hm-elab-funary (state tyenv op result args)
  "A unary float intrinsic: the argument must be FLOAT64; RESULT is FLOAT64
for sqrt/sin/cos/tan/exp and INT64 for the rounding family. Mirrors
Cx::elab_funary."
  (if (not (= (length args) 1))
      (error (concat "`" (princ-to-string op) "` expects 1 argument, got "
                     (princ-to-string (length args))))
      (let ((ta (hm-elab state tyenv (car args))))
        ;; float32 (#425): float64 op on the widening, a float result
        ;; rounded back to float32; the rounding family stays INT64.
        (cond
          ((eq (hm-walk state ta) 'float32)
           (if (eq result 'float64) 'float32 result))
          ((hm-unifies-p state ta 'float64) result)
          (t (error "float intrinsic argument must be float64"))))))

(defun hm-elab-expt (state tyenv args)
  "`(expt b e)` (#398): FLOAT64 when the walked operand kinds are
float/float, float/int or int/float; int/int stays interpreted (integer
result, overflow checks). Mirrors Cx::elab_expt."
  (if (not (= (length args) 2))
      (error (concat "`expt` expects 2 arguments, got "
                     (princ-to-string (length args))))
      (let* ((b (hm-walk state (hm-elab state tyenv (car args))))
             (e (hm-walk state (hm-elab state tyenv (cadr args)))))
        (cond
          ((and (eq b 'int64) (eq e 'int64))
           (error "`expt` of int64 by int64 stays interpreted"))
          ((and (member b '(int64 float64)) (member e '(int64 float64))) 'float64)
          ;; float32 (#425): float32^int64, float32^float32, int64^float32.
          ((and (member b '(int64 float32)) (member e '(int64 float32))) 'float32)
          (t (error (concat "`expt` needs concrete int64 or float64 operands, got "
                            (hm-type-name b) " and " (hm-type-name e))))))))

(defun hm-elab-float (state tyenv args)
  "`(float x)`: FLOAT64 on a float, an int or a declared width (whose payload
is the exact value, #821); anything else -- including a still-free variable,
which the native arm WALKs rather than resolves -- is not compileable.
Mirrors Cx::elab_float."
  (if (not (= (length args) 1))
      (error (concat "`float` expects 1 argument, got "
                     (princ-to-string (length args))))
      (let ((w (hm-walk state (hm-elab state tyenv (car args)))))
        (cond
          ((member w '(float64 float32 int64)) 'float64)
          ((hm-sized-word-p w) 'float64)
          (t (error (concat "`float` needs a concrete int64, float64, float32 or sized argument, got "
                            (hm-type-name w))))))))

(defun hm-elab-float32 (state tyenv args)
  "`(float32 x)` (#425): FLOAT32 on an int64, float64, float32 or declared
width argument; anything else, a still-free variable included, is not
compileable. Mirrors Cx::elab_float32."
  (if (not (= (length args) 1))
      (error (concat "`float32` expects 1 argument, got "
                     (princ-to-string (length args))))
      (let ((w (hm-walk state (hm-elab state tyenv (car args)))))
        (if (member w $hm-arith-words)
            'float32
            (error (concat "`float32` needs a concrete int64, float64, float32 or sized argument, got "
                           (hm-type-name w)))))))

(defun hm-elab-bitwise (state tyenv head args)
  "`logand`/`logior`/`logxor`: every argument INT64, or all of one declared
width (issue #821) -- an integer literal beside a sized operand takes that
type, out of range a definition-time error; zero arguments is the op's
identity element, INT64. Used in BOTH modes: checking mode types the fold the
same way. Mirrors Cx::elab_bitwise."
  (if (null args)
      'int64
      (let ((tys (mapcar (lambda (a) (hm-elab state tyenv a)) args)))
        (let ((st (hm-first-sized state tys)))
          (if st
              (progn
                (mapc (lambda (p)
                        (let ((a (car p)) (ty (cdr p)))
                          (setq ty (if (hm-int-literal-p a)
                                       (progn (hm-check-sized-lit! st a head) st)
                                       ty))
                          (handler-case (hm-unify! state ty st)
                            (error (e)
                              (error (concat "bitwise op argument must be "
                                             (princ-to-string st) ": "
                                             (error-message e)))))))
                      (mapcar #'cons args tys))
                st)
              (progn
                (mapc (lambda (ty)
                        (handler-case (hm-unify! state ty 'int64)
                          (error (e)
                            (error (concat "bitwise op argument must be int64: "
                                           (error-message e))))))
                      tys)
                'int64))))))

(defun hm-elab-int-conv (state tyenv head args)
  "`to-T`/`wrap-T`/`saturate-T` (issue #821): an int64 or sized operand (ANY
too in checking mode) converts to the target's type -- INT64 for the S64
targets, the width's word otherwise. Mirrors Cx::elab_int_conv."
  (let ((spec (assoc head $hm-int-conv-table)))
    (if (not (= (length args) 1))
        (error (concat "`" (princ-to-string head) "` expects 1 argument, got "
                       (princ-to-string (length args))))
        (let ((ta (hm-elab state tyenv (car args))))
          (if (or (member (hm-walk state ta) $hm-integer-words)
                  ;; Its type is not known: only that it is a number.
                  (and (not (hm-codegen-p state))
                       (or (eq (hm-walk state ta) 'any) (hm-tvar-p (hm-walk state ta)))
                       (progn (hm-require-numeric! state ta) t)))
              (cdr spec)
              (error (concat "`" (princ-to-string head)
                             "` expects an integer operand, got "
                             (hm-type-name (hm-walk state ta)))))))))

(defun hm-elab-ash (state tyenv args)
  "`(ash n k)`: N is INT64 and K a compile-time integer constant in -63..63;
a declared-width N shifts on its payload word and yields that width (the
count is still a plain integer), any other shift stays interpreted. Mirrors
Cx::elab_ash."
  (if (not (= (length args) 2))
      (error (concat "`ash` expects 2 arguments, got "
                     (princ-to-string (length args))))
      (let ((tn (hm-elab state tyenv (car args))))
        (if (hm-sized-word-p (hm-walk state tn))
            (let ((k (cadr args)))
              (cond
                ((not (eq (integer-type k) 's64))
                 (error "`ash` shift must be a compile-time integer constant to compile"))
                ((and (>= k -63) (<= k 63) ) (hm-walk state tn))
                (t (error (concat "`ash` shift " (princ-to-string k)
                                  " outside the compilable range -63..=63")))))
            (progn
              (if (hm-unifies-p state tn 'int64)
                  nil
                  (error "`ash` value must be int64"))
              (let ((k (cadr args)))
                (cond
                  ((not (eq (integer-type k) 's64))
                   (error "`ash` shift must be a compile-time integer constant to compile"))
                  ((and (>= k -63) (<= k 63)) 'int64)
                  (t (error (concat "`ash` shift " (princ-to-string k)
                                    " outside the compilable range -63..=63"))))))))))

(defun hm-elab-abs (state tyenv args)
  "`(abs x)` over a RESOLVED int64/float64 operand. Mirrors Cx::elab_abs."
  (if (not (= (length args) 1))
      (error (concat "`abs` expects 1 argument, got "
                     (princ-to-string (length args))))
      (let ((rt (let ((tx (hm-elab state tyenv (car args))))
                  (hm-reject-boxed! state tx)
                  (hm-resolve-operand state tx 'abs))))
        (if (hm-arith-kind-p rt)
            rt
            (error (concat "`abs` expects a numeric operand, got "
                           (hm-type-name rt)))))))

(defun hm-elab-min-max-compiled (state tyenv args)
  "Variadic `min`/`max` (any arity >= 1, #397) over a RESOLVED shared
int64/float64 type. Mirrors Cx::elab_min_max_compiled: elaborate every
argument, reject boxed operands, unify each with the first, resolve."
  (if (null args)
      (error "compiled min/max needs at least 1 argument")
      (let ((tys (mapcar (lambda (a) (hm-elab state tyenv a)) args)))
        (mapc (lambda (ty) (hm-reject-boxed! state ty)) tys)
        ;; An integer literal beside a sized operand takes its type (#821).
        (let ((st (hm-first-sized state tys)))
          (if st
              (setq tys (mapcar (lambda (a ty)
                                  (if (hm-int-literal-p a)
                                      (progn (hm-check-sized-lit! st a "min`/`max") st)
                                      ty))
                                args tys))
              nil))
        ;; #530: no literal coercion here -- min/max return the selected
        ;; argument unchanged ((max 0.5 1) is the integer 1), so say so.
        (mapc (lambda (ty)
                (cond
                  ((hm-unifies-p state (car tys) ty) nil)
                  ((and (not (every (lambda (a) (not (hm-int-literal-p a))) args))
                        (not (every (lambda (u) (not (hm-float-kind state u))) tys)))
                   (error "min/max operands disagree (an integer literal is not coerced to float64 here: min/max return the selected argument unchanged, so write the literal as a float, e.g. 1.0)"))
                  (t (error "min/max operands disagree"))))
              (cdr tys))
        (let ((rt (hm-resolve-operand state (car tys) "min/max")))
          (if (hm-arith-kind-p rt)
              rt
              (error (concat "min/max expects numeric operands, got "
                             (hm-type-name rt))))))))

;;; ---- the SIMD array family ------------------------------------------------

(defun hm-elab-array-map2 (state tyenv args)
  "`(array-add!/-sub!/-mul! out a b)`: three arrays of ONE element type that
must RESOLVE to int64 or float64; the result is that array type. Mirrors
Cx::elab_array_map2."
  (if (not (= (length args) 3))
      (error (concat "array op expects 3 args (out a b), got "
                     (princ-to-string (length args))))
      (let* ((tout (hm-elab state tyenv (car args)))
             (ta (hm-elab state tyenv (cadr args)))
             (tb (hm-elab state tyenv (caddr args)))
             (elem (hm-fresh state))
             (arr (list 'array elem)))
        (cond
          ((not (hm-unifies-p state tout arr))
           (error "array op `out` must be an array"))
          ((not (hm-unifies-p state ta arr))
           (error "array op `a` must be an array of the same element type as `out`"))
          ((not (hm-unifies-p state tb arr))
           (error "array op `b` must be an array of the same element type as `out`"))
          (t (let ((et (handler-case (hm-resolve state elem)
                         (error (e)
                           (error (concat "array op: cannot infer element type: "
                                          (error-message e)))))))
               (if (hm-array-elem-kind-p et)
                   (list 'array et)
                   (error (concat "array op element type must resolve to int64, float64 or float32, got "
                                  (hm-type-name et))))))))))

(defun hm-array-elem-kind (state elem)
  "Resolve an elementwise op's element type to int64 or float64, in the
wording of the native array ops."
  (let ((et (handler-case (hm-resolve state elem)
              (error (e)
                (error (concat "array op: cannot infer element type: "
                               (error-message e)))))))
    (if (hm-array-elem-kind-p et)
        et
        (error (concat "array op element type must resolve to int64, float64 or float32, got "
                       (hm-type-name et))))))

(defun hm-elab-array-op (state tyenv head args)
  "`(array-div!/-scale!/-fma!/-neg! out ...)` (#394): every array operand
unifies with one (array T), the ARRAY-SCALE! factor with T; T resolves to
int64/float64, and to float64 for ARRAY-DIV!. Mirrors Cx::elab_array_op."
  (let ((arity (cond ((eq head 'array-neg!) 2) ((eq head 'array-fma!) 4) (t 3))))
    (if (not (= (length args) arity))
        (error (concat "array op expects " (princ-to-string arity) " args, got "
                       (princ-to-string (length args))))
        (let* ((elem (hm-fresh state))
               (arr (list 'array elem))
               (i 0))
          (mapc (lambda (a)
                  (let ((ty (hm-elab state tyenv a)))
                    (if (and (eq head 'array-scale!) (= i 2))
                        (if (hm-unifies-p state ty elem)
                            nil
                            (error "array-scale! factor must have the array element type"))
                        (if (hm-unifies-p state ty arr)
                            nil
                            (error (concat "array op `" (nth i '("out" "a" "b" "c"))
                                           "` must be an array of the same element type as `out`"))))
                    (setq i (+ i 1))))
                args)
          (let ((et (hm-array-elem-kind state elem)))
            (if (and (eq head 'array-div!) (eq et 'int64))
                (error "array-div! is float64-only; int64 stays interpreted")
                (list 'array et)))))))

(defun hm-elab-array-alloc (state tyenv args)
  "`(array-add/-sub/-mul a b)` (#394): two arrays of one element type that
resolves to int64/float64; the result is a fresh array of that type. Mirrors
Cx::elab_array_alloc."
  (if (not (= (length args) 2))
      (error (concat "allocating array op expects 2 args (a b), got "
                     (princ-to-string (length args))))
      (let* ((ta (hm-elab state tyenv (car args)))
             (tb (hm-elab state tyenv (cadr args)))
             (elem (hm-fresh state))
             (arr (list 'array elem)))
        (cond
          ((not (hm-unifies-p state ta arr)) (error "array op `a` must be an array"))
          ((not (hm-unifies-p state tb arr))
           (error "array op `b` must be an array of the same element type as `a`"))
          (t (list 'array (hm-array-elem-kind state elem)))))))

(defun hm-reduce-elem-type (state elem what)
  "Resolve a reduction's element type to int64 or float64. An unconstrained
element is an error, as for `+` and the elementwise array ops: the function
stays interpreted rather than committing to a guessed element type. Mirrors
Cx::reduce_elem_kind."
  (let ((et (handler-case (hm-resolve state elem)
              (error (e)
                (error (concat what ": cannot infer element type: "
                               (error-message e)))))))
    (if (hm-array-elem-kind-p et)
        et
        (error (concat what " element type must resolve to int64, float64 or float32, got "
                       (hm-type-name et))))))

(defun hm-elab-array-sum (state tyenv args)
  "`(array-sum a)` : (array T) -> T for T in {int64, float64}. int64 wraps;
float64 has Fortran SUM semantics (addition order unspecified). Mirrors
Cx::elab_array_sum."
  (if (not (= (length args) 1))
      (error (concat "`array-sum` expects 1 arg, got "
                     (princ-to-string (length args))))
      (let ((elem (hm-fresh state)))
        (if (hm-unifies-p state (hm-elab state tyenv (car args)) (list 'array elem))
            (hm-reduce-elem-type state elem "`array-sum`")
            (error "`array-sum` expects an (array int64) or (array float64) argument")))))

(defun hm-elab-array-dot (state tyenv args)
  "`(array-dot a b)` : (array T) (array T) -> T for T in {int64, float64}.
Mirrors Cx::elab_array_dot."
  (if (not (= (length args) 2))
      (error (concat "`array-dot` expects 2 args, got "
                     (princ-to-string (length args))))
      (let* ((elem (hm-fresh state))
             (arr (list 'array elem)))
        (if (hm-unifies-p state (hm-elab state tyenv (car args)) arr)
            nil
            (error "`array-dot` expects an (array int64) or (array float64) first argument"))
        (if (hm-unifies-p state (hm-elab state tyenv (cadr args)) arr)
            (hm-reduce-elem-type state elem "`array-dot`")
            (error "`array-dot` expects its second argument to have the first's element type")))))

;;; ---- the closed call rule -------------------------------------------------

;;; Builtins the checking mode types but codegen has no lowering for; the call
;;; rule names them as unsupported in compiled code, not as unknown functions
;;; (#512). Mirrors `checking_only_builtin` in src/jit/elaboration.rs.
(def $hm-checking-only-builtins
  '(cons car first cdr rest list null null? endp record-ref record-new record-with
    append concat gcd lcm quote variant-case))

(defun hm-elab-call-codegen (state tyenv name args)
  "Cx::elab_call under `checking: false`: `by_name` first -- here the run's
REGISTRY (the in-flight group, which shadows the host exactly as the native
provisional registration shadows `prev`) and then the host's typed registry
through SIGNATURE; FUNCALL/APPLY are ANY, which then fails to resolve; nothing
else is a known callee. No declared scheme, no protocol, no derived callee."
  (let ((arrow (let ((mine (hm-registry-arrow state name)))
                 (if mine mine (hm-host-arrow name)))))
    (cond
      (arrow (hm-apply-arrow-codegen state tyenv name arrow args))
      ((member name '(funcall apply))
       (progn (hm-elab-all state tyenv args) 'any))
      ;; A builtin the checker types but codegen cannot lower is not an
      ;; unknown function (#512).
      ((member name $hm-checking-only-builtins)
       (error (concat "builtin `" (princ-to-string name)
                      "` is not supported in compiled code")))
      (t (error (concat "call to unknown function `" (princ-to-string name) "`"))))))

(defun hm-apply-arrow-codegen (state tyenv name arrow args)
  "ARROW applied to ARGS in codegen mode: arity, then each argument unified
with its parameter, positionally reported. Returns the result type."
  (if (not (= (length (cadr arrow)) (length args)))
      (error (concat "`" (princ-to-string name) "` expects "
                     (princ-to-string (length (cadr arrow))) " args, got "
                     (princ-to-string (length args))))
      (let ((i -1))
        (mapcar (lambda (a p)
                  (setq i (+ i 1))
                  (let ((at (hm-elab state tyenv a)))
                    (if (hm-unifies-p state at p)
                        nil
                        (error (concat "`" (princ-to-string name) "` arg "
                                       (princ-to-string i) " expects "
                                       (hm-type-name p) ", got "
                                       (hm-type-name (hm-walk state at)))))))
                args (cadr arrow))
        (caddr arrow))))

;;; ==========================================================================
;;; 8. Source resolution and the public verdict entry points.
;;; ==========================================================================

(defun hm-progn-body (forms)
  "Unwrap a single `(progn ...)` wrapper, matching the native resolver's own
body normalization."
  (if (and (= (length forms) 1)
           (consp (car forms))
           (eq (car (car forms)) 'progn))
      (cdr (car forms))
      forms))

(defun hm-lambda-source ($hm-name)
  "(PARAMS . BODY-FORMS) for the live plain lambda $HM-NAME names, or NIL.
EVAL sees this function's own parameter, hence a name no program uses.

Uses only SEE-SOURCE -- an existing, portable reflection primitive the
condensation layer already depends on -- so no new host hook is needed. A
variadic lambda, a non-lambda value and an unbound name all yield NIL: none of
them is a plain lambda whose body this checker can see. This is exactly the
reference host's own `checker_callee` rule.

SEE-SOURCE is asked about NAME'S CURRENT VALUE, never about the symbol. That
distinction is load-bearing, not stylistic: asked about a SYMBOL, SEE-SOURCE
answers from a `source-form` property, and several host paths write that
property and then rebind the name later without clearing it. On the reference
host, `jit-optimize` records a `source-form` for every function it natively
compiles, so after

    (defun f (n) (+ n 1))            ; auto-compiled; source-form recorded
    (def f (lambda (s) (concat s \"!\")))   ; rebound; property NOT cleared

the symbol still carries the OLD body. Checking that would report a confident
CHECKED scheme for code the name no longer runs -- a fabricated verdict, which
is precisely what this checker's honesty discipline exists to prevent. The
live value cannot lie about itself.

The cost is that a name whose current value is an opaque host object -- a
natively compiled function's membrane, a builtin -- reports DYNAMIC rather
than being checked through. That is the honest answer for a body this checker
cannot see, and on such a host `condense-verdict` already asks the host, which
reports TYPED for exactly those names."
  (let* ((value (handler-case (eval $hm-name) (error (e) nil)))
         (src (if value
                  (handler-case (see-source value) (error (e) nil))
                  nil)))
    (if (and (consp src)
             (eq (car src) 'lambda)
             (not (member '&rest (cadr src)))
             (not (member '&optional (cadr src)))
             (not (member '&key (cadr src)))
             (every #'symbolp (cadr src))
             (cddr src))
        (cons (cadr src) (hm-progn-body (cddr src)))
        nil)))

(defun hm-check-lambda (params body)
  "Check an ANONYMOUS function of PARAMS (a flat list of bare symbols) and
BODY (a list of body forms). Returns (CHECKED scheme) | (TYPE-ERROR \"msg\") |
(DYNAMIC \"reason\") -- the same verdict shape the native SEE-TYPE reports.

NIL for the name, not a sentinel symbol: an anonymous lambda has no name to
call itself by, and any symbol picked to stand in for one would be a name real
code could also use as a call head."
  (hm-check-named nil params body))

(defun hm-check-named (name params body)
  "HM-CHECK-LAMBDA with NAME seeded as a self-recursion assumption, so a
recursive body types against its own in-flight arrow (the native checker gets
this from its provisional registry entry; this is the portable equivalent)."
  (cond
    ((null body) (list 'dynamic "empty body"))
    ((not (every #'symbolp params)) (list 'dynamic "non-symbol parameter"))
    ((exists (lambda (m) (member m params)) '(&rest &optional &key))
     (list 'dynamic "variadic parameter list"))
    (t (handler-case
           (list 'checked (hm-render-scheme (hm-check-scheme name params body)))
         (error (e) (list 'type-error (error-message e)))))))

(defun hm-check-scheme (name params body)
  "HM-CHECK-NAMED's generalized scheme in the internal representation
((FORALL ids arrow)), unrendered; signals the checker's error. PARAMS must
already be a flat list of bare symbols and BODY non-empty."
  (let* ((state (hm-new-state))
         (ptys (mapcar (lambda (p) (hm-fresh state)) params))
         (ret (hm-fresh state))
         (arrow (list '-> ptys ret)))
    (progn
      ;; NAME is the function under check, not merely a callee: the
      ;; native checker reaches it through a provisional registry entry
      ;; (see HM-ELAB-DERIVED-CALL's arity arm). An anonymous check
      ;; (NAME nil) has no such entry and seeds neither.
      (if name
          (progn (sethash (gethash state 'assumptions) name arrow)
                 (sethash (gethash state 'depths) name 0)
                 (sethash state 'self name))
          nil)
      ;; This function's own in-flight variables seed the AVOID set so a
      ;; callee checked on demand never quantifies them.
      (sethash state 'avoid (mapcar #'cadr (cons ret ptys)))
      (let ((bt (hm-with-widen-policies
                 state name
                 (lambda () (hm-check-callee-body state name params ptys body ret)))))
        (hm-generalize state (list '-> (mapcar (lambda (p) (hm-zonk state p)) ptys)
                                   (hm-zonk state bt)))))))

(defun hm-check-expr (expr)
  "Check a single EXPR in an empty environment. Returns (CHECKED scheme) |
(TYPE-ERROR \"msg\"). Mirrors the native CHECK-TYPE entry point."
  (let ((state (hm-new-state)))
    (handler-case
        (list 'checked (hm-render-scheme
                        (hm-generalize state (hm-elab state nil expr))))
      (error (e) (list 'type-error (error-message e))))))

(defun hm-see-type (sym)
  "The PORTABLE checker's verdict for SYM, in SEE-TYPE's own shape:

  (DECLARED scheme)    an axiom asserted via DECLARE-TYPE!
  (CHECKED scheme)     a lambda whose body the checker accepts
  (TYPE-ERROR \"msg\")   the checker rejects it
  (DYNAMIC \"reason\")   variadic, a builtin, or not a function at all

This is the whole of what a host with no native checker can honestly say --
and, on a host that HAS one, exactly the part of its answer that is portable.
DECLARED is checked first, mirroring see_type_form's own order."
  (let ((declared (hm-declared-scheme sym)))
    (if declared
        (list 'declared (hm-render-scheme declared))
        (let ((src (hm-lambda-source sym)))
          (if (null src)
              (list 'dynamic
                    (if (hm-host-arrow sym)
                        "compiled by the host, so its body is not visible here"
                        "variadic or not a plain lambda"))
              (hm-check-named sym (car src) (cdr src)))))))

;;; ==========================================================================
;;; 9. Wiring: the declaration plane, and the DEFUN hook.
;;; ==========================================================================
;;;
;;; Every portable registration entry point below is defined FIRST as a plain
;;; portable function, then the corresponding kernel builtin (when the host has
;;; one) is wrapped so both planes are fed in lockstep from the existing call
;;; sites in lib/20-condensation.lisp, lib/25-variants.lisp, lib/28-types.lisp
;;; and lib/29-protocols.lisp. On a host with no native checker the wrappers
;;; simply become the whole implementation.

;;; A declaration the portable parser cannot express is DROPPED, not
;;; fabricated: the portable registry simply does not learn it, and
;;; HM-SEE-TYPE then honestly reports DYNAMIC where it would otherwise have
;;; reported DECLARED. Dropping rather than raising matters because a host may
;;; register a type through a channel with no portable declaration entry point
;;; at all -- the reference host's `defstruct-typed` special form is exactly
;;; that: it registers a brand straight into the native registry, so an axiom
;;; naming such a brand parses natively and cannot parse here.
;;;
;;; Every drop is recorded, so this can never quietly hide a parser bug:
;;; HM-DROPPED-DECLARATIONS lists them, and the test suite asserts the list is
;;; EMPTY after a full stdlib load -- i.e. that the portable registry really
;;; does learn every declaration the standard library makes.
(def $hm-dropped nil)

(defun hm-dropped-declarations ()
  "Declarations the portable registry could not express, most recent first:
(KIND NAME FORM) triples."
  $hm-dropped)

(defun hm-drop! (kind name form)
  (progn (setq $hm-dropped (cons (list kind name form) $hm-dropped)) nil))

(defun hm-declare-type! (name form)
  "Register a DECLARED scheme axiom for NAME. Portable half of DECLARE-TYPE!."
  (handler-case
      (progn (sethash $hm-declared name (hm-parse-scheme form)) name)
    (error (e) (hm-drop! 'declared name form))))

(defun hm-declare-instance! (name form)
  "Register one protocol INSTANCE scheme for NAME (additive)."
  (handler-case
      (progn
        (sethash $hm-protocols name
                 (append (hm-protocol-instances name)
                         (list (hm-parse-scheme form))))
        name)
    (error (e) (hm-drop! 'instance name form))))

(defun hm-declare-protocol-dispatch! (name idx)
  (progn (sethash $hm-pdispatch name idx) name))

(defun hm-declare-variant! (head ctors)
  "Register a sum type. HEAD is NAME, or (NAME param...) for a parametric
variant. Mirrors declare_variant / declare_generic_variant."
  (let ((name (if (consp head) (car head) head))
        (params (if (consp head) (cdr head) nil)))
    (progn
      (if params
          (sethash $hm-generics name (list (length params) nil ctors nil))
          (sethash $hm-variants name ctors))
      name)))

(defun hm-forward-stub! (ty)
  "Register a bare, unknown, non-reserved field-type symbol as a provisional
empty record, so self- and mutual references resolve NOMINALLY instead of
degrading. Mirrors declare_record's two-phase registration."
  (if (and (symbolp ty)
           ty
           (not (member ty $hm-reserved-type-names))
           (not (hm-struct-p ty))
           (not (hm-variant-p ty))
           (not (hm-generic-p ty)))
      (sethash $hm-structs ty nil)
      nil))

(defun hm-declare-record! (head field-specs)
  "Register a nominal record. HEAD is NAME, or (NAME param...) for a
parametric record/constructor. Two-phase like declare_record: a provisional
def for the record itself and a forward stub for any bare unknown field type
are registered BEFORE the field types are parsed, so recursive definitions
resolve by name."
  (let ((name (if (consp head) (car head) head))
        (params (if (consp head) (cdr head) nil)))
    (handler-case
        (if params
            (hm-declare-generic-record! name params field-specs)
            (progn
              (if (hm-struct-p name) nil (sethash $hm-structs name nil))
              (mapc (lambda (f) (hm-forward-stub! (cadr f))) field-specs)
              (sethash $hm-structs name
                       (mapcar (lambda (f)
                                 (cons (car f) (hm-parse-ty (cadr f) nil)))
                               field-specs))
              name))
      (error (e) (hm-drop! 'record name field-specs)))))

(defun hm-declare-generic-record! (name params field-specs)
  "Register a PARAMETRIC record or variant constructor. If NAME is already a
constructor of a declared parametric variant, the back-reference is recorded
(that is what drives App-into-App absorption)."
  (let* ((arity (length params))
         (owner (hm-generic-owner name))
         (vars (let ((i -1))
                 (mapcar (lambda (p) (setq i (+ i 1)) (cons p i)) params))))
    (progn
      ;; Provisional def so self-references resolve by name.
      (if (hm-generic-p name)
          nil
          (sethash $hm-generics name (list arity nil nil owner)))
      (sethash $hm-generics name
               (list arity
                     (mapcar (lambda (f) (cons (car f) (hm-parse-ty (cadr f) vars)))
                             field-specs)
                     nil
                     owner))
      name)))

(defun hm-generic-owner (ctor)
  "The parametric variant whose constructor list contains CTOR, or NIL."
  (let ((hit (filter (lambda (n)
                       (member ctor (hm-generic-ctors (hm-generic-def n))))
                     (keys $hm-generics))))
    (if hit (car hit) nil)))

;;; ---- kernel wrappers ------------------------------------------------------
;;;
;;; Each wrapper captures the kernel builtin (when present) by VALUE, then
;;; rebinds the name to a function that feeds the portable registry first and
;;; delegates to the kernel second. Definition-time errors from the kernel
;;; still propagate unchanged, so no existing behavior moves.

(def $hm-kernel-declare-type!
  (if (boundp 'declare-type!) (eval 'declare-type!) nil))
(def $hm-kernel-record-declare
  (if (boundp 'record-declare) (eval 'record-declare) nil))
(def $hm-kernel-variant-declare
  (if (boundp 'variant-declare) (eval 'variant-declare) nil))
(def $hm-kernel-declare-instance!
  (if (boundp 'declare-instance!) (eval 'declare-instance!) nil))
(def $hm-kernel-declare-protocol-dispatch!
  (if (boundp 'declare-protocol-dispatch!) (eval 'declare-protocol-dispatch!) nil))

(def declare-type!
  (lambda (name form)
    (progn (hm-declare-type! name form)
           (if $hm-kernel-declare-type!
               (funcall $hm-kernel-declare-type! name form)
               name))))

(def record-declare
  (lambda (head field-specs)
    (progn (hm-declare-record! head field-specs)
           (if $hm-kernel-record-declare
               (funcall $hm-kernel-record-declare head field-specs)
               (if (consp head) (car head) head)))))

(def variant-declare
  (lambda (head ctors)
    (progn (hm-declare-variant! head ctors)
           (if $hm-kernel-variant-declare
               (funcall $hm-kernel-variant-declare head ctors)
               (if (consp head) (car head) head)))))

(def declare-instance!
  (lambda (name form)
    (progn (hm-declare-instance! name form)
           (if $hm-kernel-declare-instance!
               (funcall $hm-kernel-declare-instance! name form)
               name))))

(def declare-protocol-dispatch!
  (lambda (name idx)
    (progn (hm-declare-protocol-dispatch! name idx)
           (if $hm-kernel-declare-protocol-dispatch!
               (funcall $hm-kernel-declare-protocol-dispatch! name idx)
               name))))

;;; ---- the DEFUN hook -------------------------------------------------------
;;;
;;; `lib/00-core.lisp`'s `$defun-auto-compile` -- the one-door hook every
;;; single `defun` in the language routes through -- calls `$HM-ON-DEFUN` when
;;; it is bound. What that does is governed by the check POLICY:
;;;
;;;   'lazy (the default) -- do nothing. Verdicts are computed on demand, the
;;;     same discipline `00-core.lisp` already documents for purity and the
;;;     call graph: "computed LAZILY on first query rather than eagerly at
;;;     definition time. This avoids multi-second startup costs during stdlib
;;;     loading." A tree-walked HM check is exactly that kind of cost.
;;;
;;;   'eager -- run the portable checker on the new definition immediately and
;;;     RECORD the verdict on the symbol's plist. This is what a host with no
;;;     native checker wants: type errors surface where they are introduced.
;;;
;;; ---- why there is no verdict cache ----------------------------------------
;;;
;;; There was one, and it was unsound in two ways that both produced dishonest
;;; CHECKED verdicts -- the exact failure this checker's honesty discipline
;;; exists to prevent -- so it is gone.
;;;
;;;   1. A verdict is derived from the whole world, not from one definition:
;;;      the callee schemes it derives on demand, the declared axioms, the
;;;      record/variant/protocol registries. Invalidating only the redefined
;;;      NAME left every CALLER holding a verdict computed from the callee's
;;;      old body. `(defun a (x) (concat x "!")) (defun b (y) (a y))` then
;;;      redefining `a` to `(+ x 1)` left `b` reporting the old string scheme.
;;;   2. Not every definition path can be hooked. `defun*`, `defun-typed`,
;;;      `def`, `setq` and `set` are all host special forms or builtins that
;;;      never reach `$defun-auto-compile`, so any cache keyed on that hook is
;;;      stale by construction on a host that has them.
;;;
;;; A recomputed verdict cannot be stale, and it is cheap: checking a typical
;;; stdlib function is sub-millisecond, and the consumers (the condensation
;;; layer's `condense-check-type`, `edit!`'s barrier) query a handful of
;;; symbols on demand, not in a loop.
;;;
;;; The EAGER record below is deliberately NOT a cache and nothing serves it as
;;; a current answer: it is a dated note of what the checker said the last time
;;; this hook saw the name defined. HM-SEE-TYPE is the only current answer.

(def $hm-policy 'lazy)
(def $hm-definition-verdict-key "hm.definition-verdict")

(defun hm-check-policy! (policy)
  "Set the portable checker's DEFUN policy: 'LAZY (verdicts computed on
demand) or 'EAGER (every definition checked as it is made). Returns the
previous policy."
  (let ((prev $hm-policy))
    (progn (setq $hm-policy policy) prev)))

(defun hm-check-policy ()
  $hm-policy)

(defun hm-verdict (sym)
  "SYM's portable verdict, computed fresh. An alias for HM-SEE-TYPE, kept as
the name consumers call so it stays obvious that there is nothing cached
behind it (see this section's header for why there must not be)."
  (hm-see-type sym))

(defun hm-definition-verdict (sym)
  "What the checker said about SYM the last time the DEFUN hook saw it defined
under the EAGER policy, or NIL. A DATED NOTE, not an answer: SYM may have been
redefined since, by a path that does not route through the hook. Ask
HM-SEE-TYPE for what is true now."
  (getp sym $hm-definition-verdict-key))

(def $hm-on-defun
  (lambda (name)
    (progn
      (if (eq $hm-policy 'eager)
          (putp name $hm-definition-verdict-key (hm-see-type name))
          nil)
      name)))

;;; ---- bulk auditing --------------------------------------------------------

(defun hm-audit (names)
  "Run the portable checker over every symbol in NAMES and return an alist of
(NAME . STATUS), STATUS being the verdict head. The stdlib-scale exercise the
port is validated against."
  (mapcar (lambda (n) (cons n (car (hm-verdict n)))) names))

(defun hm-audit-summary (names)
  "(status . count) tallies for HM-AUDIT over NAMES."
  (let ((tally nil))
    (progn
      (mapc (lambda (entry)
              (let ((hit (assoc (cdr entry) tally)))
                (if hit
                    (setq tally (mapcar (lambda (e)
                                          (if (eq (car e) (cdr entry))
                                              (cons (car e) (+ (cdr e) 1))
                                              e))
                                        tally))
                    (setq tally (append tally (list (cons (cdr entry) 1)))))))
            (hm-audit names))
      tally)))

;;; ==========================================================================
;;; 10. The gate as a verdict: HM-COMPILE-VERDICT and HM-COMPILE-GROUP.
;;; ==========================================================================
;;;
;;; Section 7b is the codegen-mode elaborator; this is its public face, the
;;; portable twin of `Jit::compile_reason` (one function, dry run) and of the
;;; kernel's "declare every member, then define each" protocol (a group). The
;;; typed-island front end (lib/47-typed-island.lisp) is built on these two.

(defun hm-provisional-arrow (state params)
  "A fresh monotype arrow for a function of PARAMS: the portable
`TypedFn::placeholder` a function is registered under while its own body is
elaborated, so self-calls resolve against it."
  (list '-> (mapcar (lambda (p) (hm-fresh state)) params) (hm-fresh state)))

(defun hm-compile-one (state arrow params body)
  "Elaborate BODY in codegen STATE with PARAMS bound to ARROW's parameter
types, tie the body to ARROW's return type and RESOLVE the whole signature.
Returns (COMPILEABLE (-> (T...) R)) with every type concrete, or (BLOCKED
\"reason\") naming the first blocker -- in the order `Jit::infer_untyped` and
`compile_reason` meet them: the body, the return type, then each parameter."
  (handler-case
      (let* ((tyenv (progn (sethash state 'word-elems nil)
                           (mapcar #'cons params (cadr arrow))))
             (bt (hm-elab-body state tyenv body)))
        (if (not (hm-unifies-p state bt (caddr arrow)))
            (error "return type mismatch")
            (let* ((ret (hm-resolve state (caddr arrow)))
                   (ps (mapcar (lambda (p) (hm-resolve state p)) (cadr arrow))))
              (hm-check-word-accesses! state)
              (list 'compileable (list '-> ps ret)))))
    (error (e) (list 'blocked (error-message e)))))

(defun hm-mono-pin (name params body)
  "The checker's own scheme for NAME as a codegen pin (#512): its internal
arrow when the scheme is monomorphic and every position compileable, else NIL.
Codegen resolves operand types eagerly, so a body the checker solves only as a
whole (`fib`'s `(+ (fib ..) (fib ..))`, whose operands are the still-free
recursive return type) is blocked unpinned; pinned, it compiles -- and codegen
still elaborates the body strictly against the pin. Mirrors `mono_pins`."
  (let ((s (handler-case (hm-check-scheme name params body) (error (e) nil))))
    (if (and s
             (null (cadr s))
             (every #'hm-compileable-ty-p (cadr (caddr s)))
             (hm-compileable-ty-p (caddr (caddr s))))
        (caddr s)
        nil)))

(defun hm-seed-arrow (state name pin params body)
  "The arrow a member is registered under before its body is elaborated:
PIN (see HM-PIN-ARROW) when there is one, its holes `?` filled from the
checker's monomorphic scheme (HM-MONO-PIN) where it has one; otherwise that
scheme; otherwise a provisional arrow. The portable `define_partial`/
`analyze_untyped` seeding. Signals on a malformed pin."
  (let ((mono (hm-mono-pin name params body)))
    (cond
      ((null pin) (if mono mono (hm-provisional-arrow state params)))
      ((and mono (eq (car pin) 'annotated))
       (let ((arrow (hm-pin-arrow state pin params)))
         (list '->
               (mapcar (lambda (a p m) (if (eq a '?) m p))
                       (cadr pin) (cadr arrow) (cadr mono))
               (if (eq (caddr pin) '?) (caddr mono) (caddr arrow)))))
      (t (hm-pin-arrow state pin params)))))

(defun hm-compile-lambda (name params body)
  "The codegen-mode verdict for ONE function in isolation: NAME is registered
provisionally (so it may call itself) and every other callee resolves through
the host's typed registry alone. The portable twin of `Jit::compile_reason`."
  (cond
    ((null body) (list 'blocked "empty body"))
    ((not (every #'symbolp params)) (list 'dynamic "non-symbol parameter"))
    ((exists (lambda (m) (member m params)) '(&rest &optional &key))
     (list 'dynamic "variadic parameter list"))
    (t (let* ((state (hm-codegen-state))
              (arrow (hm-seed-arrow state name nil params body)))
         (sethash (gethash state 'registry) name arrow)
         (hm-compile-one state arrow params body)))))

(defun hm-compile-verdict (name)
  "NAME's codegen-mode verdict from its live plain-lambda source:
(COMPILEABLE (-> (T...) R)) | (BLOCKED reason) | (DYNAMIC reason). The source
is read exactly as HM-SEE-TYPE reads it -- the live value, never the plist --
so a natively compiled function, whose live value is the kernel's membrane, is
DYNAMIC here; lib/47-typed-island.lisp's ISLAND-SOURCE covers that case."
  (let ((src (hm-lambda-source name)))
    (if (null src)
        (list 'dynamic "variadic or not a plain lambda")
        (hm-compile-lambda name (car src) (cdr src)))))

(defun hm-pin-arrow (state pin params)
  "PIN as a registered arrow in STATE. A pin is either an internal arrow
`(-> (T...) R)` (already resolved: reused as is) or a SURFACE pin
`(annotated (A...) R)` in the annotation grammar `defun-typed`/`defun*` read,
where any position may be the hole `?` -- an author's partial annotation --
which becomes a fresh variable, exactly as `define_partial` leaves an
unannotated `defun*` slot free. A surface pin of the wrong arity is an
error: an annotation that does not fit its own parameter list is not a pin."
  (cond
    ((eq (car pin) '->) pin)
    ((eq (car pin) 'annotated)
     (if (not (= (length (cadr pin)) (length params)))
         (error (concat "annotation lists " (princ-to-string (length (cadr pin)))
                        " parameter type(s) for " (princ-to-string (length params))
                        " parameter(s)"))
         (list '->
               (mapcar (lambda (a) (if (eq a '?) (hm-fresh state) (hm-parse-annotation state a)))
                       (cadr pin))
               (if (eq (caddr pin) '?) (hm-fresh state) (hm-parse-annotation state (caddr pin))))))
    (t (error "malformed pin"))))

(defun hm-compile-group (members pins)
  "Codegen-mode verdicts for a GROUP of functions in ONE state. MEMBERS is a
list of (NAME PARAMS . BODY); PINS an alist NAME -> pin (see HM-PIN-ARROW:
a concrete arrow, or a surface annotation with holes). Every member is
registered before any body is elaborated -- a pinned member under its pin (the
portable `declare-typed`), the rest under a provisional arrow -- so mutual
recursion resolves and a caller's argument types flow into a callee's
still-free parameters. Returns an alist NAME -> verdict in MEMBERS order.

One shared state means one member's FAILURE can leave bindings behind that a
later member then resolves under. HM-COMPILE-GROUP does not hide that; the
island layer (lib/47-typed-island.lisp) takes its final answer only from a
round in which every participant compiled."
  (let* ((state (hm-codegen-state))
         (reg (gethash state 'registry)))
    (mapc (lambda (m)
            (let ((pin (assoc (car m) pins)))
              (sethash reg (car m)
                       (handler-case (hm-seed-arrow state (car m) (cdr pin) (cadr m) (cddr m))
                         (error (e) (list 'bad-pin (error-message e)))))))
          members)
    (mapcar (lambda (m)
              (let ((arrow (gethash reg (car m))))
                (cons (car m)
                      (if (eq (car arrow) 'bad-pin)
                          (list 'blocked (cadr arrow))
                          (hm-compile-one state arrow (cadr m) (cddr m))))))
            members)))
