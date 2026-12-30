# Core inventory: the elaboration of every surface special form

Task C0 of #889, building toward #811 (Lamedh Core) and #812 stage 2.
**Descriptive only.** This file records what the reference does today for
each of the 40 `SpecialForm` tags (`src/lib.rs:1028`), which Core term
#811 names for it, and what that leaves open. It proposes nothing; the
design lives in #811 and `docs/core.md` (task C1).

`tests/test_docs_core_inventory.rs` keeps the table below in step with the
enum: the set of tags in column 1 must equal the set of `SpecialForm`
variants.

## How to read the table

- **Tag** is the `SpecialForm` variant. **Surface** is the interned symbol
  name(s) that carry it (`src/environment.rs:308-347`; aliases `DEFVAR` and
  `$VAU` share a tag).
- **KERNEL.md** cites the Part and the line where the form is specified.
  KERNEL.md has no numbered subsections below Part level.
- **Current behaviour** cites the tree-walker arm in
  `src/evaluator/special_forms.rs` (written `sf:LINE`). `cc:LINE` is
  `src/evaluator/compile.rs`, whose `compile_cons` (`cc:207-241`)
  compiles thirteen tags to the closure `Code` IR and sends every other tag
  to the tree-walker (`Code::Interp`, `cc:235-237`). `ck:` is
  `src/check.rs`, whose special-form match (`ck:1181-1391`) covers 24
  tags.
- **Tail positions** are the positions the trampoline treats as tail
  calls today (`TcoStep::TailCall`; KERNEL.md Part VI, line 742). "none"
  means no subform is in tail position. Every position not listed is
  non-tail.
- **#811 Core term** is the candidate from the #811 grammar, verbatim
  where #811 names one. "derived" is #811's wording for forms it lists as
  eliminated by elaboration. "(none named)" means #811 does not mention
  the form.
- **Open questions** are observations where the current behaviour and the
  candidate term do not obviously coincide. They are questions, not
  proposals. Decisions D1-D13 of #889 are taken as settled and are not
  reopened here.

## Table

| Tag | Surface | KERNEL.md | Current behaviour | Tail positions | #811 Core term | Open questions |
|---|---|---|---|---|---|---|
| `Quote` | `QUOTE` | Part VI, 717 | Exactly one operand, returned unevaluated; any other arity is an error (sf:482). Compiled to `Code::Const` (cc:207). | none | `(quote d)` | None found. |
| `Quasiquote` | `QUASIQUOTE` | Part VI, 718 | One template, rebuilt by `quasiquote_eval` (sf:492, `src/evaluator/quasiquote.rs`). No nesting-level tracking: an inner quasiquote is plain data and inner unquotes run at the outer level. Not compiled (cc:235). | none | derived | Whether the elaboration reproduces the absent nesting rule (KERNEL.md:725-727) or the nested behaviour of other Lisps. `UNQUOTE-SPLICING` that is ill-formed is data, not an error. |
| `Cond` | `COND` | Part VI, 701 | Clauses tried in order; a clause must be a non-empty proper list, and a bad clause is an error only when reached (sf:502). `(test)` returns the test value (sf:535). Compiled to `Code::Cond` (cc:218), except that a `(test)` clause and every clause after it fall back to the tree-walker (cc:330). | last body form of the selected clause | derived | A `(test)` clause needs the test value kept: the elaboration needs a binding for it. Error timing: malformed clauses are errors at evaluation, not at elaboration. Two implementations (tree-walker, `Code::Cond`) already differ in structure. |
| `If` | `IF` | Part VI, 690 | Exactly three operands in every position and tier (sf:578, cc:216). Test evaluated non-tail. | both branches | `(if e e e)` | None found. |
| `And` | `AND` | Part VI, 711 | `(and)` is `T`; stops at the first false; returns the last value (sf:600, cc:221). The last form is evaluated with `eval`, not as a tail call. | none | derived | The usual `if` derivation puts the last operand in tail position; the reference does not (KERNEL.md:715 states no position is tail). The elaboration must say which behaviour it preserves. Part XII axis 3 permits a host to derive it provided tail positions match. |
| `Or` | `OR` | Part VI, 711 | `(or)` is `NIL`; returns the first truthy value (sf:611, cc:225). No tail call. | none | derived | As `And`; in addition the truthy value must be bound once, since it is both tested and returned. |
| `UnwindProtect` | `UNWIND-PROTECT` | Part VI, 923 | Needs at least a body form; body evaluated first, then every cleanup form for effect, then the body's outcome is delivered (sf:621, cc:230). Cleanup errors and exits are discarded (`let _ =`, sf:634). Zero body forms is an error. | none | `(unwind-protect e e)` | Surface takes any number of cleanup forms; the Core term takes one. The discarded cleanup outcome includes non-error exits (`throw`, `return-from`, `return`, `go`) as well as errors. |
| `Catch` | `CATCH` | Part VI, 902 | Tag evaluated, then body forms in order; a `Throw` whose tag is `EQUAL` (`PartialEq`, sf:658) to the tag yields its value; other errors pass (sf:639). Empty body yields `NIL`; missing tag is an error. | none | `(catch e e)` | Surface takes a body of zero or more forms; the Core term takes one expression. Tag comparison is structural, not `EQ` (KERNEL.md:906). |
| `Throw` | `THROW` | Part VI, 902 | Exactly two operands, tag then value, both evaluated; raises `LispError::Throw` (sf:671). An unmatched throw is not a condition and reaches the top level (KERNEL.md:897-898). | none | `(throw e e)` | None found beyond what `Catch` and `HandlerCase` record. |
| `Block` | `BLOCK` | Part VI, 911 | Name is an unevaluated symbol; body forms evaluated in order; a `ReturnFrom` with an equal name string ends the block (sf:687). Dynamic extent, matched by name string (`rname == name`), not lexical and not by symbol identity. | none | derived | `return-from` reaches a block through function calls, so a derivation through `catch` needs a tag that cannot collide with user `throw` tags, and the two exit kinds are distinct today (`ReturnFrom` vs `Throw`). Name matching is by uppercased string (two distinct gensyms with one name match). |
| `ReturnFrom` | `RETURN-FROM` | Part VI, 911 | Name unevaluated; value defaults to `NIL` (sf:722). Only the first value operand is used: `(return-from b 1 2 3)` returns `1` with no arity error (checked on the built binary). | none | derived | The silent acceptance of extra operands. Result of an unmatched `return-from` is a top-level halt, not a condition. |
| `HandlerCase` | `HANDLER-CASE` | Part VIII, 993 | The protected form plus one or more clauses (sf:748). Clause heads: `error`/`condition`/`t` match all, a record brand matches that brand, a protocol name matches via the global `$condition-implements-p`; any other head never matches and the error propagates unchanged (#815). Only `Signaled` and `Generic` errors are caught; `Throw`, `ReturnFrom`, `Return`, `Go` and fuel exhaustion pass through. The chosen handler body runs in a fresh child frame, non-tail, and fills `LAST-BACKTRACE` (`bt_capture`, only when a clause matched). | none (protected form and handler body both non-tail) | `(handle e (class x e)...)` | D8 settles the clause-head question for stage 2: `handle` matches class `error` only, so elaboration keeps one `error`-headed clause and rejects every other handler-case as unsupported. Backtrace capture is a side effect with no Core counterpart. |
| `Def` | `DEF` | Part VII, 949 | `(def name value [doc])`; name checked by `check_bindable`; value evaluated non-tail; at the root frame writes the global cell and calls `retire_rebound`, otherwise binds in the current frame (sf:797-837). Stores the docstring on the symbol plist. Returns the symbol. | none | (none named) in #811; #899 (E6) maps it to `set!` / global definition | The Core grammar has no definition term: a non-root `def` creates a binding in the current frame (not `set!`, which walks outward, and not `letrec`). `take_keep_typed_edition` and `retire_rebound` are host-side typed-edition bookkeeping. |
| `Defdynamic` | `DEFDYNAMIC`, `DEFVAR` | Part VI, 813 | Two or three operands (sf:843). Marks the symbol dynamic in the shared registry first, then evaluates the init, then writes the global cell and optional docstring (sf:875-899). Warns on stderr if the name is not `*earmuffed*`. Irreversible. | none | (none named) in #811; #899 (E6) maps it to `set!` / global definition | See cross-cutting question 1: the dynamic flag is global, retroactive and set at run time, so it changed how every earlier-created closure resolves the name (superseded by #1010: earlier definitions stay lexical). The mark precedes init evaluation, so `(defdynamic *q* *q*)` reads the cell before it is set (error: unbound). |
| `Lambda` | `LAMBDA` | Part VI, 771 | Parameters and body; several body forms are wrapped in `PROGN`, zero body forms yield `NIL` (sf:903, cc:233). Parameter list is fixed arity plus at most one rest parameter, `&REST` or dotted; other `&` names are errors at definition time. Closure captures the defining environment. | last body form (inside the closure) | `(lambda (x... [. r]) e)` | Several-body-form and zero-body-form wrapping. Which parameter errors occur at elaboration and which at closure creation (`make_lambda`, `src/evaluator/functions.rs:4`). |
| `Function` | `FUNCTION` | Part VI, 784 | One operand (sf:920). A literal `(lambda ...)` builds the closure; a symbol is looked up with `env.get` and must be a `Lambda`, `Builtin`, `Fexpr`, `Macro` or `Native` (sf:947-960). A `Vau` value is rejected (checked on the built binary). | none | (none named) | #811 does not mention `function`. The lambda case is matched by the head name `LAMBDA` (sf:929-934). The symbol case is a variable reference plus a run-time callable test, which is not a Core term. `#'` reads as this form. |
| `Label` | `LABEL` | Part VII, 948 (listed only; no semantics given) | `(label name (lambda ...))` (sf:975). The second operand must be syntactically a `LAMBDA` form; `(label x x)` is a named error. Evaluates the lambda in a fresh child frame, then binds `name` in that frame, so the closure sees itself. | none (lambda body tail only inside the closure) | derived (`letrec`) | Syntactic restriction to a lambda literal, which `letrec` does not carry. |
| `Define` | `DEFINE` | Part VII, 949 (listed only) | One operand: a list of `(name value)` pairs, optionally quoted (quote detected by head name `QUOTE`, then evaluated) (sf:1031). Each value is evaluated in order and bound in the current frame, and also stored under the `EXPR` property of the symbol. Returns the list of names. | none | derived | The `EXPR` plist write is a side effect with no Core counterpart. Values are evaluated, unlike Lisp 1.5 `DEFINE`, which takes unevaluated lambda expressions. |
| `Defexpr` | `DEFEXPR` | Part VI, 854, 893 | Three or four operands (`name params [doc] body`, single body form) (sf:1074). Builds a fexpr (`make_fexpr`, `functions.rs:130`) and binds it in the current frame. One parameter binds the whole operand list; `n != 1` parameters require exactly `n` operands, unevaluated. No access to the caller's environment. | fexpr body (at application) | derived (`vau`) | A fexpr is a distinct value type from a `Vau`; a derivation through `vau` has to reproduce the arity rule and hide the environment parameter. |
| `Defmacro` | `DEFMACRO` | Part VI, 862, 893 | Same arm as `Defexpr` (sf:1074) with `make_macro` (`functions.rs:177`). The expansion is evaluated in the caller's environment, as a tail call (`apply_unevaluated`, sf:164). A call is expanded when the code around it is elaborated, and again if the name gets another value (KERNEL.md Part VI, #814). | macro expansion | derived (macros expanded at elaboration time, #811 step 1) | Settled by #814: a macro body runs once per call site, when the code around it is elaborated. |
| `DefunTyped` | `DEFUN-TYPED` | Part VII, 955 | Type-checks and compiles (`env.jit_define`; under a fuel budget it is compiled at the first call after it), installs a `Native` membrane entry, records `source-form` and call-graph info on the symbol (sf:1249-1306). | none | typed definition forms add annotations, not terms (#811) | The runtime value is a `Native` entry, not a `Lambda`; elaborating to untyped Core drops that distinction. Fuel interaction is out of scope (#809, D11). |
| `WithFuel` | `WITH-FUEL` | Part X, 1188 | Out of scope (#809, D11): no behaviour is inventoried. Dispatched at sf:1135. | none (KERNEL.md:754) | not elaborated (D11) | None recorded. Fuel has no settled semantics. |
| `WithCapabilities` | `WITH-CAPABILITIES` | Part IX, 1092 | First operand is evaluated and must yield a proper list of symbols; the mask is the request, or its intersection with the enclosing mask; body forms run in order, non-tail; the previous mask is restored after (sf:1190-1247). Empty body yields `NIL`. | none | `(fence budget caps e)` | The capability list is a run-time expression today, not a literal. The mask follows the call, not the lexical extent (KERNEL.md:1104). The Core term carries a `budget` slot; D11 says `fence` carries capabilities only. |
| `DefunStar` | `DEFUN*` | Part VII, 955 | Parses an optional docstring, flexible parameter styles and an optional return type, tries inference, and installs either a typed `Native` membrane or a plain lambda (`eval_defun_star`, sf:2014; dispatch sf:1308). | none | typed definition forms add annotations, not terms (#811) | Which runtime value results (`Native` or `Lambda`) depends on whether the checker succeeded, so it is a function of checker state. |
| `JitOptimize` | `JIT-OPTIMIZE` | Part VII, 955 | Takes a symbol unevaluated (or a form that evaluates to one); returns a status string, never an error; rebinds the name to a typed membrane when inference succeeds. Returns `COMPILE-DISABLED-BY-GUARD` while a fuel fence is armed (sf:1309-1360). | none | (none named) | A host-side meta-operation on an existing binding; it changes representation, not meaning. #811 does not say what, if anything, it elaborates to. |
| `CheckType` | `CHECK-TYPE` | Part VII, 955 | Static query; the operand is never evaluated (#791). Returns a string (sf:1362-1405). | none | (none named) | The operand is data, not an expression; the form is operative-like without being a `vau`. |
| `DefstructTyped` | `DEFSTRUCT-TYPED` | Part VII, 955 | Registers a typed struct and installs `Native` membrane entries for its generated functions; returns the list of names (sf:1407-1422). | none | typed definition forms add annotations, not terms (#811) | The generated names and the registry mutation are the observable effect; Core has no counterpart for the registry. |
| `DeclareTyped` | `DECLARE-TYPED` | Part VII, 955 | Forward-declares a typed signature and installs a membrane that errors if called before the body exists (sf:1424-1435). | none | typed definition forms add annotations, not terms (#811) | As `DefstructTyped`. |
| `Progn` | `PROGN` | Part VI, 708 | `(progn)` is `NIL`; all but the last form are evaluated non-tail (sf:1437, cc:217). | last form | `(seq e e...)` | Core `seq` needs at least one expression; `(progn)` is `NIL`. |
| `Setq` | `SETQ` | Part VI, 794 | Pairs `var val`, evaluated and assigned left to right; odd count is an error; each var is checked by `check_bindable`; returns the last value, `NIL` for `(setq)` (sf:1450, cc:229). Dynamic symbols write the global cell; otherwise the first frame that binds the name is updated; if none does, a binding is **created** in the current frame (KERNEL.md:796-808). | none | `(set! x e)` | `setq` of an unknown name creates a binding at run time, so the target cannot always be resolved at elaboration. Multi-pair form is a sequence of `set!`. Both the dynamic and the create-on-miss rules depend on run-time state (cross-cutting question 1). |
| `Prog` | `PROG` | Part VI, 916 | Variable list bound to `NIL` in a child frame; bare symbol items are labels; `go` jumps to a label of the innermost `PROG`, `return` leaves it; falling off the end yields `NIL` (sf:1503). A `go` whose label is not in the innermost `PROG` is converted there into a plain error, not propagated to an outer `PROG` (`(prog (a) (prog () (go L)) L (return 5))` errors; checked on the built binary). Duplicate labels warn on stderr, last wins. Items are non-tail. | none | derived (D2: via `catch` and tail calls) | `return` and `go` reach the `PROG` through function calls (dynamic extent). The inner-`PROG` conversion of an unmatched `go` into an error is observable and differs from `catch`-style propagation. The duplicate-label warning is an effect. |
| `Return` | `RETURN` | Part VI, 916 | Exactly one operand, evaluated; raises `LispError::Return` (sf:1591). | none | derived | Propagates to the innermost dynamically enclosing `PROG`, or to the top level if there is none. |
| `Go` | `GO` | Part VI, 916 | Exactly one operand, an unevaluated symbol; raises `LispError::Go` (sf:1601). | none | derived | As `Return`. |
| `For` | `FOR` | Part VI, 932 | `(for (var start end [step]) body...)`: `start`, `end`, `step` evaluated once in that order, fixnums only, zero step is an error; iterates inclusive, in **one reused frame** (`loop_env.set_id` each pass), stops on step overflow, returns `NIL` (`eval_for`, sf:40; dispatch sf:1616; cc:232). | none | derived | KERNEL.md:932-938 requires the single shared frame; a derivation by fresh binding per iteration would change what closures created in the body see. Dynamic loop variable is written in the global cell each pass. |
| `While` | `WHILE` | Part VI, 932 | Test re-evaluated before each pass, body forms in order, returns `NIL`; runs in the enclosing environment with no new frame (`eval_while`, sf:134; dispatch sf:1617; cc:231). | none | derived | None beyond the `For` note on derivation by tail recursion and the absence of a frame. |
| `Let` | `LET` | Part VI, 731 | Bindings are exactly `(name init)` pairs; at least one body form; inits evaluated in the outer environment, in order, before any binding is installed; body wrapped in `PROGN` (sf:1618, cc:219). A binding whose symbol is dynamic at that moment installs a dynamic binding through a guard instead of a frame slot. | body | `(let ((x e)...) e)` | Whether a binding is lexical or dynamic is decided per binding when the form runs (cross-cutting question 1); Core `let` is lexical and `dynbind` is a separate term. Dynamic guards accumulate across a tail-call chain and are restored in LIFO order when the chain returns (`TailCallWithGuards`). |
| `LetStar` | `LET*` | Part VI, 731 | Sequential bindings in a **single** frame; each init is evaluated in that frame and then written into it (sf:1697, cc:220). Both paths agree: `(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))` is `2`, while the same program with nested `let` is `1` (checked on the built binary, tree-walker and compiled `defun`). | body | derived (nested `let`) | Nested `let` allocates a frame per binding and so does not match the single shared frame when a name repeats in one `let*` and a closure captured the earlier binding. Dynamic bindings later in the same `let*` see earlier ones. |
| `Macro` | `MACRO` | Part VI, 862 | `(macro (params...) body...)` yields a first-class macro value (sf:1746; body wrapped by `progn_wrap`). | macro expansion (at application) | derived | An anonymous macro is a value created at run time (it is how `macrolet` is built in the Lisp layer), so it cannot always be expanded away at elaboration time; this is the `dispatch` case of #811. |
| `Fexpr` | `FEXPR` | Part VI, 854 | `(fexpr (params...) body...)` yields a first-class fexpr value (sf:1760). | fexpr body (at application) | derived (`vau`) | As `Defexpr`. |
| `Vau` | `VAU`, `$VAU` | Part VI, 845 | Parameter list is exactly two symbols (operands, environment), distinct, checked by `check_param_name`; body wrapped in `PROGN` (sf:1773). On application a child of the definition environment binds the unevaluated operand list and the caller's environment as a first-class `Environment` value (`apply_unevaluated`, sf:164). | body | `(vau (p env) e)` | #811's `p` is an operand tree; the surface parameter is a single symbol bound to the whole operand list. The environment parameter is a full first-class environment (D9); the child frame is created with the caller's dynamic registry (`new_child_with_dynamic`, sf:176). |

## Cross-cutting observations

1. **Lexical vs dynamic is decided when a form runs, not when it is read.**
   `SymbolTable` tags symbols for special forms at intern time, but the
   dynamic flag is a separate, global, retroactive registry
   (KERNEL.md:813-836). `Let` (sf:1674), `LetStar` (sf:1726),
   `Prog` (sf:1524), `For` (sf:91-107) and lambda application each check it
   per binding, and `Setq` and variable lookup check it per reference.
   #811 resolves each identifier to `lex`, `global` or `dyn` at
   elaboration time. `(defun f (x) (lambda () x))`, `(setq g (f 10))`,
   `(defdynamic x 99)`, `(funcall g)` yields `99` (checked on the built
   binary), so resolution of an already-built closure changes after the
   fact. *Superseded by #1010:* the reference now fixes specialness at
   elaboration, and this example yields `10` (KERNEL.md Part VI).
2. **Three consumers already interpret these tags separately**: the
   tree-walker (all 40), the closure compiler (thirteen, `cc:207-233`),
   and the checker (24, `ck:1181-1391`). Where they overlap the structures
   differ (for example `Cond` single-form clauses, `cc:330`).
3. **Error timing.** Most operand-shape errors occur when the form is
   evaluated (a malformed `cond` clause, a `let` with no body, a `for`
   spec). Lambda `&`-parameter errors occur when the closure is built. An
   elaborator that walks bodies ahead of time makes some of these errors
   earlier than today.
4. **Head recognition is by symbol identity.** A form headed by a tagged
   symbol is always that special form, whatever the lexical bindings
   (KERNEL.md:669-677). `Function`'s lambda case and `Define`'s quote case
   compare the head by name string instead (sf:929-934, sf:1042).
5. **Host-side effects outside any Core term**: docstring and `EXPR`
   property writes (`Def`, `Defdynamic`, `Define`, `Defexpr`, `Defmacro`,
   `DefunTyped`), `retire_rebound` and `take_keep_typed_edition` (`Def`),
   `LAST-BACKTRACE` capture (`HandlerCase`), stderr warnings (`Defdynamic`,
   `Prog`), and the call-graph and `source-form` plist writes (typed forms).

## Not covered

- Applications (`eval_application`, sf:280), macro/fexpr/vau operator
  dispatch at run time, and the `Code` IR beyond the compile arms cited.
- Fuel (`with-fuel`, `kernel-fuel-*`): #809, D11.
- Library definitions that are macros over these forms (`defun`,
  `when`, `defvau`, ...), which are not `SpecialForm` tags.
