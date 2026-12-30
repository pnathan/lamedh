# Lamedh Core

Task C1 of #889, building toward #811 (Lamedh Core) and #812 stage 2.
This page transcribes the adopted decisions D1, D2, D3, D4, D10 and D11 of
#889. It adds nothing to them. The per-form inventory it rests on is
[`core-inventory.md`](core-inventory.md); the executable form of the concrete
syntax is `Term.ofDatum` in `lean/Lamedh/Term.lean`, and this page agrees
with it production by production.

Core is a small term language onto which every surface form elaborates. The
elaboration of each surface form, as the elaborator performs it today, is given
in the [elaboration table](#elaboration-table) (task C2 of #889).

## Grammar (D1)

Core terms. `SYM` is a symbol, `Nat` a non-negative integer, `datum` plain
reader syntax (D4).

```text
e ::= x                          variable (resolved; see Concrete syntax)
    | (quote d)
    | (lambda (x... [. r]) e)    also (lambda r e): rest-only
    | (vau (o env) e)
    | (app e e...)               applicative application
    | (opapp e d...)             operative application: operands are data
    | (dispatch e d...)          operator kind unknown until run time
    | (if e e e)
    | (let ((x e)...) e)         parallel
    | (letrec ((x e)...) e)
    | (set! x e)
    | (seq e e...)
    | (dynbind (((dyn x) e)...) e)
    | (catch e e) | (throw e e) | (unwind-protect e e)
    | (handle e ((class x e)...))
    | (fence (cap...) e)
    | (prim p e...)
```

- `dispatch` is kept (D1): an application whose operator is not statically
  known to be applicative or operative is `(dispatch e d...)`. It tests the
  operator at run time. Rejecting operatives passed through variables is not
  adopted, because it breaks Kernel-style code.
- `fence` carries capabilities only (D11). There is no budget slot; fuel
  (`with-fuel`, `kernel-fuel-*`) is not elaborated, and fuel cases fall
  outside the Core subset. Lean's fuel argument is its internal totality
  measure and asserts nothing about Lamedh step counts.
- `handle` matches class `error` only, carrying the two-field value of
  KERNEL.md Part VIII (D8; stated here because the `class` position of the
  grammar depends on it).
- `wrap` and `unwrap` are not terms. They are primitives (D10). #776 settled their semantics (2026-12-17): inverse on the values they accept; a bare operative applied to evaluated values is called with them as operands, not rejected; `wrap` accepts an operative that takes the caller's environment only under the explicit `:read` view, and under the default `#ignore` view only an operative whose environment parameter is `#ignore` (decision 1, final 2026-12-18). The Lean statements are in `lean/Lamedh/Spec.lean`; the reference (the Rust host) implements them as functions. The Lean evaluator follows them: `app` gives an operative the values as its operands, and `dispatch` evaluates the operands of a wrapped operative and hands those of an unwrapped applicative over as they are. A `vau` whose second parameter is `#IGNORE` binds its operands only.

### Derived forms (D1, D2)

Everything else is derived by elaboration, not a Core term:
`cond and or progn let* while for prog go return block return-from label
define defun defmacro defexpr macro fexpr quasiquote`, and the typed
definition forms (which add annotations, not terms).

`prog`/`go` are derived via `catch` and tail calls, not Core labels (D2).

## Concrete syntax (D4)

The Core text form is the s-expression serialization the elaborator prints
and Lean reads. Symbols are uppercased; data follow plain reader rules.

```text
term     ::= (lex Nat Nat) | (global SYM) | (dyn SYM)
           | (quote datum)
           | (lambda params term) | (vau (SYM SYM) term)
           | (app term term*) | (opapp term datum*) | (dispatch term datum*)
           | (if term term term)
           | (let binds term) | (letrec binds term)
           | (set! var term) | (seq term term*)
           | (dynbind varbinds term)
           | (catch term term) | (throw term term)
           | (unwind-protect term term)
           | (handle term clauses)
           | (fence (SYM*) term)
           | (prim SYM term*)
var      ::= (lex Nat Nat) | (global SYM) | (dyn SYM)
params   ::= (SYM* [. SYM]) | SYM
binds    ::= ((SYM term)*)
varbinds ::= (((dyn SYM) term)*)
clauses  ::= ((SYM SYM term)*)
```

- **Variables** are the tagged heads `(lex depth index)`, `(global SYM)` and
  `(dyn SYM)` (D4). A bare atom or symbol is not a term; constants are
  written `(quote d)`.
- **Datum** is plain reader syntax, including strings and conses; it appears
  in `quote` and as the operands of `opapp` and `dispatch`.
- **`lambda` parameters** are a proper list of symbols, a dotted list
  `(a b . r)`, or a bare symbol `r` meaning rest-only.
- **`vau`** takes exactly two distinct symbols, `(vau (o e) body)` (KERNEL.md
  Part VI): `o` is bound to the whole operand list and `e` to the caller's
  environment. The environment is a full first-class environment; attenuation
  is deferred to #777 (D9).
- **`dynbind`** binders are only `((dyn SYM) term)`.
- **`set!`** targets a variable form.
- **`seq`** has at least one term.
- **`fence`** lists capabilities only (D11).

## Tail positions

A tail position is a position the evaluator must run without growing the
host stack. The list below is by structure, one line per term. Each row is
derived from the surface forms that elaborate to that term, read against
KERNEL.md Part VI, line 742. That closed list includes, among forms that are
Core terms: the last form of a `lambda` body, both branches of `if`, the
last form of `seq` (`progn`), the body of `let` (`let` with dynamic binders
included, restored when the tail chain returns; KERNEL.md:747), the body of
a `vau`, and macro expansion. Every position that the derivation does not
make tail is non-tail. A call through `funcall` or `apply`, and `eval` in a
given environment, are tail calls where they stand in a tail position (#776
item 1); `eval` of one argument and a call through a host embedding API are
not.

| Term | Tail positions |
|---|---|
| `x` (variable) | none (no subterm) |
| `(quote d)` | none (no subterm) |
| `(lambda params e)` | `e`, inside the closure |
| `(vau (o env) e)` | `e`, inside the operative |
| `(app e e...)` | none: the operator and every operand are non-tail. The application itself is a tail call when it stands in a tail position |
| `(opapp e d...)` | none: the operator is non-tail and the operands are data. The operative's body is tail (see `vau`) |
| `(dispatch e d...)` | none: as `opapp`. A macro operator's expansion is tail; an operative's body is tail |
| `(if e1 e2 e3)` | `e2` and `e3`; `e1` is non-tail |
| `(let ((x e)...) e0)` | `e0`; every init is non-tail |
| `(letrec ((x e)...) e0)` | `e0`; every init is non-tail (the image of `label`; the body behaves like a `let` body) |
| `(set! x e)` | none |
| `(seq e1 ... en)` | `en`; `e1`...`en-1` are non-tail |
| `(dynbind (((dyn x) e)...) e0)` | `e0`; every init is non-tail (the image of `let` with dynamic binders; the bindings are restored when the tail chain returns, `TailCallWithGuards`; KERNEL.md:747) |
| `(catch e1 e2)` | none |
| `(throw e1 e2)` | none |
| `(unwind-protect e1 e2)` | none |
| `(handle e ((class x e')...))` | none: the protected term and every clause body are non-tail |
| `(fence (cap...) e)` | none |
| `(prim p e...)` | none: every operand is non-tail. `(prim eval e env)` evaluates the form as a tail call when it stands in a tail position (#776 item 1); `(prim eval e)` does not |

## Primitive table (D3)

`prim` names one of the mechanized primitives of #812 stage 1. D3 lists
these for the stage-2 Core; #1018 adds the library primitives of the next
section:

| Primitive | Meaning |
|---|---|
| `cons` | pair construction |
| `car` | first of a pair |
| `cdr` | rest of a pair |
| `eq` | identity |
| `atom` | non-pair test |
| `null` | empty-list test |
| `+` | 64-bit wrapping addition; a wrap sets `OVERFLOW` |
| `-` | 64-bit wrapping subtraction; a wrap sets `OVERFLOW` |
| `*` | 64-bit wrapping multiplication; a wrap sets `OVERFLOW` |
| `<` | 64-bit comparison |
| `=` | 64-bit equality |
| `eval` | evaluate a form in an environment |
| `the-environment` | the current environment as a first-class value |
| `make-environment` | a new environment |
| env lookup | look a name up in an environment |
| env define | bind a name in an environment |
| `error` | raise an error |
| `set-flag` | set a condition flag (#1001) |
| `clear-flag` | clear a condition flag (#1001) |
| `flag-set-p` | read a condition flag (#1001) |
| `clear-all-flags` | clear every condition flag (#1001) |

The four flag primitives amend D3 by the decision of 2026-12-17 on #813:
the `OVERFLOW` flag is observable, so the Core models the condition flags
of the world as a set of names. A `fence` puts the caller's flags back on
every exit (value, error, throw), as it puts the caller's mask back: the
body sees the caller's flags, and no flag change inside it leaks out. Core has no world fork; a forked
or spawned world starts with every flag clear (KERNEL.md Part V).

D3 names the env lookup and env define operations without fixing their symbols; the symbols
are chosen by L7 (#917). Other primitives are specified by tests only. `wrap`
and `unwrap` (D10, #776) are among the library primitives below.

### Library primitives (#1018)

Real programs need a store that Core terms cannot express with the table
above: strings by character, hash tables, arrays, records, conditions as
data, and output. #1018 amends D3 with the primitives below. A primitive is
added only when the Skin (`skin/skin.lisp`, #1017) cannot define it from the
others. The names that begin with `$`, `string->codes` and `codes->string`
have no counterpart in the reference; each other one is the reference's
builtin of that name, with its arity and its error messages.

| Group | Primitives |
|---|---|
| environments | `environment-set!` (`(environment-set! sym v env)`: assign the nearest binding, else bind in `env`) |
| symbols and kinds | `intern`, `$kind-of` |
| operatives | `wrap`, `unwrap` (#776; laws in `lean/Lamedh/Spec.lean`) |
| code | `$scan`, `$late-p`, `$takes-forms-p`: how the Skin expands macros when code is defined (#814, `lean/Lamedh/Expand.lean`) |
| strings | `concat`, `substring`, `string-length*`, `string->codes`, `codes->string`, `princ-to-string`, `prin1-to-string` |
| integers | `/`, `mod`, `remainder`, `>`, `logand`, `logior`, `logxor`, `ash`, `lognot`, `rot`, `$int-convert` (the conversions `to-T`, `wrap-T` and `saturate-T` of #821) |
| hash tables | `make-hash-table`, `gethash`, `sethash`, `remhash`, `keys` |
| numbers | `$round` (`floor`, `ceiling`, `round` or `truncate` of a number), `sqrt`, `float`, `float32`, `string->number` |
| characters | `make-char` |
| arrays | `array`, `typed-array`, `fetch`, `store`, `array-length*` |
| records | `$record-new`, `record-brand`, `record-fields` |
| conditions | `make-error`, `error-message`, `error-data`, `error-class`, `$make-native-error` (`KERNEL.md` Part VIII: a condition in the store has a message, data and a class) |
| reading | `read-from-string` |
| capabilities | `feature-enabled-p` (whether the caller's mask and the grant of the world allow a name) |
| output | `$write-string` |

They amend D7 too: a store cell may be an array, a hash table (keys in
insertion order, compared as `equal` does) or a record (a brand and its
fields). Arrays and hash tables are the only cells other than frames that a
program can change. `eq` compares all three by identity (#816).
The store also holds the text written, which is observable.

Characters and binary64 floats are values (#1019). The arithmetic of floats is
defined on their bits by exact integer arithmetic with one rounding
(`lean/Lamedh/Float64.lean`), not by the float type of the host, so what a
float operation returns can be proved by computation. The text form of a Core
term still has no float or character datum (D4). A `float32` is its 32 bits
(`lean/Lamedh/Float32.lean`): an operation widens to binary64 and rounds the
result once.

An integer of a declared width (`s8`, `u8`, `s16`, `u16`, `s32`, `u32`, `u64`; #821)
is its type and its bits (`lean/Lamedh/Sized.lean`); `BitVec 64` stays the plain
integer, `s64`. If an operand of `+ - * / mod remainder < = > logand logior logxor`
is one, the operation is on that type: each step is computed exactly and
wrapped to the width, and sets `OVERFLOW` when that changes it. A plain integer
operand is taken as one of the type, and is an error if it is out of range; `<`,
`=` and `>` compare it by value. Two such types, or any other operand, are an
error. `eq` and `equal` tell the types apart. The text form of a Core term has
no such datum.
A typed array takes these types as its element type; a store takes a value of
that type or a plain integer in its range.

What each primitive returns is specified by tests against the reference
(`LamedhTest/KPrim.lean`, `conformance/ports/run-skin.py`), not by a theorem.
What is proved is that they keep the invariants that the theorems of
`lean/theorems.txt` rest on, so those theorems hold with them.

A form evaluated at run time (`eval`, an operand of an applicative reached by
`dispatch`) has a direct Core term for `quote`, `if`, `progn`, `lambda`,
`vau`, `let`, `let*`, `catch`, `throw`, `unwind-protect`, `and`, `or`, `cond`,
`setq`, `function` and `handler-case`, and for `with-capabilities` of a quoted
list (a `fence`). Any other operator, and `with-capabilities` of a computed
list, is looked up by
name, so an environment can bind a surface form to an operative. This is
how the Skin defines `def`, `defmacro`, `while`, `prog` and the rest.

### Files (#1021)

Core has no primitive that reads a file. The files of a run are part of its
initial store: a hash table bound to `$host-files` in the global frame, from
path to text, which the Skin's `read-file` and `file-exists-p` read after
asking `feature-enabled-p` for `read-fs`. The runner removes the name before
a program runs, so only those functions and `require` reach the table. The embedded library files that
`require` loads are entered in the same table, under `lib:`, and need no
capability. The runner (`lean/Main.lean`) fills the table as forms ask: a
form that asks for a path that is not there is evaluated again from the store
it started in, with the path added, so a form that asks for many files is
evaluated once for each. The capability is checked by the Skin, not by Core.

## Elaboration table

Task C2 of #889. This section records what `elaborate` in
`lib/48-elaborate.lisp` (`--library elaborate`, `(require 'elaborate)`) does
today. It is descriptive and adds no decision: D1 to D13 of #889 stand. Every
example below is run against the elaborator by
`tests/test_docs_core_elaboration.rs`, so a row cannot drift from the code.

How to read the tables:

- **Surface** is a form handed to `(elaborate 'FORM)`. **Core term** is the
  printed result. Case is not significant. `g1`, `g2` stand for the
  uninterned temporaries the elaborator generates (they print as `G0019` and
  so on); the same number is the same temporary within one row.
- A Core cell that begins `error:` is an elaboration error. The text after
  `error:` is the start of the message. A form the elaborator does not
  handle yet signals `elaborate: unsupported form`; it is never silently
  mis-elaborated.
- `*d*` is a dynamic variable (`defdynamic`) in the test world. A symbol
  that is not bound by an enclosing `lambda`, `let`, `vau`, `label`,
  `prog` or `handler-case` resolves to `(dyn S)` if it is dynamic at
  elaboration time and to `(global S)` otherwise; a bound one resolves to
  `(lex depth index)`: depth counts frames outward, index is the position
  in that frame.
- "Derived forms" above is the design (D1, D2); this section is the current
  state. `macro` is derived there but not elaborated: Core has no macro
  value, so it signals `elaborate: unsupported form`.
- Tag rows are keyed by the 40 `SpecialForm` tags of
  [`core-inventory.md`](core-inventory.md); the test requires the tag set
  here to equal the enum and the inventory table. A tag may have several
  rows.
- Special-form names are recognised by name in operator position, whatever
  the lexical bindings, as the reference does (inventory, cross-cutting 4).

### Special forms

| Tag | Surface | Core term | Notes |
|---|---|---|---|
| `Quote` | `(quote (1 "s" . 2))` | `(quote (1 "s" . 2))` | The operand must be a Core datum. |
| `Quote` | `(quote 1.5)` | `error: elaborate: quote takes exactly one datum operand` | Floats are not Core datums (D4); nor are chars and opaque values. |
| `Quasiquote` | `(quasiquote (a (unquote b)))` | `(prim cons (quote a) (prim cons (global b) (quote nil)))` | One `cons` per template pair, so the result is fresh on every evaluation. |
| `Quasiquote` | `(quasiquote (unquote-splicing x))` | `(prim cons (quote unquote-splicing) (prim cons (quote x) (quote nil)))` | A splice that is not a list element is data, as in the reference. There is no nesting level. A splice that is an element calls a closed `lambda` that appends, all in D3 primitives. |
| `Cond` | `(cond)` | `(quote nil)` | No clause: `nil`. |
| `Cond` | `(cond (a b) (c d))` | `(if (global a) (global b) (if (global c) (global d) (quote nil)))` | One `if` per clause; each test is elaborated once. |
| `Cond` | `(cond (a b c))` | `(if (global a) (seq (global b) (global c)) (quote nil))` | A clause body is a `seq`. |
| `Cond` | `(cond (a) (b c))` | `(let ((g1 (global a))) (if (lex 0 0) (lex 0 0) (if (global b) (global c) (quote nil))))` | A bodiless clause binds its test value once, in a fresh `let`. |
| `Cond` | `(cond 1)` | `error: elaborate: cond clause must be a non-empty proper list` | Raised at elaboration, where the reference raises it only when the clause is reached. |
| `If` | `(if a b c)` | `(if (global a) (global b) (global c))` | Exactly three operands. |
| `If` | `(if)` | `error: elaborate: if takes exactly three operands` | Eager: `(if t 1 (if 2 3))` is `1` in the reference and an error here. |
| `And` | `(and)` | `(quote t)` | `and` of no operands is `t`. |
| `And` | `(and a b c)` | `(if (global a) (if (global b) (global c) (quote nil)) (quote nil))` | `(and a)` is `a`. The last operand is in tail position of the `if`; the reference gives `and` no tail position (inventory, `And`). |
| `Or` | `(or)` | `(quote nil)` | `or` of no operands is `nil`. |
| `Or` | `(or a b)` | `(let ((g1 (global a))) (if (lex 0 0) (lex 0 0) (global b)))` | The first operand is bound once, then tested and returned. `(or a)` is `a`. Tail position as for `and`. |
| `UnwindProtect` | `(unwind-protect a b c)` | `(unwind-protect (unwind-protect (global a) (global b)) (global c))` | Several cleanup forms nest to the left, so the cleanups run in source order. |
| `UnwindProtect` | `(unwind-protect)` | `error: elaborate: unwind-protect requires a body form` | A body form is required. |
| `Catch` | `(catch 1 2 3)` | `(catch (quote 1) (seq (quote 2) (quote 3)))` | The body forms form a `seq`. The tag is elaborated as an expression. |
| `Catch` | `(catch 1)` | `(catch (quote 1) (quote nil))` | Empty body: `nil`. |
| `Throw` | `(throw 1 2)` | `(throw (quote 1) (quote 2))` | Both operands are elaborated as expressions. |
| `Block` | `(block b 1 2)` | `(catch (quote ($elab-exit-mark block b)) (seq (quote 1) (quote 2)))` | The tag is the datum `($ELAB-EXIT-MARK BLOCK B)`, built from the reserved symbol `$ELAB-EXIT-MARK` and the block name, so no user `throw` tag collides with it. A user datum containing the reserved symbol is rejected. |
| `ReturnFrom` | `(return-from b 1)` | `(throw (quote ($elab-exit-mark block b)) (quote 1))` | Dynamic extent, as the reference: it reaches its `block` through function calls. |
| `ReturnFrom` | `(return-from b)` | `(throw (quote ($elab-exit-mark block b)) (quote nil))` | Value defaults to `nil`. |
| `HandlerCase` | `(handler-case a (error (e) e))` | `(handle (global a) ((error e (lex 0 0))))` | The clause body runs in a fresh one-slot frame (`e` is `(lex 0 0)`). |
| `HandlerCase` | `(handler-case a (t (e) 1 2))` | `(handle (global a) ((error e (seq (quote 1) (quote 2)))))` | The heads `error`, `condition` and `t` match everything and become `error` (D8). |
| `HandlerCase` | `(handler-case a (foo (e) 1))` | `error: elaborate: unsupported form` | A record type or protocol as head, and several clauses, have no Core term yet. |
| `HandlerCase` | `(handler-case a (error () 1))` | `(handle (global a) ((error g1 (quote 1))))` | An empty variable list binds a fresh name the body cannot name. |
| `HandlerCase` | `(handler-case a)` | `error: elaborate: handler-case takes an expression and one or more (head (var) ...) clauses` | At least one clause. |
| `Def` | `(def x 1)` | `(seq (set! (global x) (quote 1)) (quote x))` | Root frame only: the global cell is the root frame's binding. The docstring (`(def x 1 "doc")` gives the same term) and the host bookkeeping are dropped. |
| `Def` | `(let ((x 1)) (def y 2))` | `error: elaborate: unsupported form (def binds in the current frame` | A non-root `def` binds in the current frame, for which Core has no term (`set!` walks outward, `letrec` adds a frame). |
| `Defdynamic` | `(defdynamic *q* 1)` | `(seq (set! (dyn *q*) (quote 1)) (quote *q*))` | At any depth. `defvar` is the same tag and the same term. Marks `*q*` dynamic for the rest of the same `elaborate` call. A name bound lexically in the current scope is refused (`unsupported form`). |
| `Lambda` | `(lambda (x y) x y)` | `(lambda (x y) (seq (lex 0 0) (lex 0 1)))` | The body is one term: no form is `(quote nil)`, one form is itself, several a `seq`. |
| `Lambda` | `(lambda (a . r) r)` | `(lambda (a . r) (lex 0 1))` | The rest parameter follows the fixed ones in the frame. `&rest r` is the same: `(lambda (a &rest r) r)`. |
| `Lambda` | `(lambda r r)` | `(lambda r (lex 0 0))` | Rest-only. |
| `Lambda` | `(lambda (x) (setq x 2))` | `(lambda (x) (set! (lex 0 0) (quote 2)))` | A parameter assignment resolves to the lexical slot. |
| `Lambda` | `(lambda (*d*) *d*)` | `(lambda (g1) (dynbind (((dyn *d*) (lex 0 0))) (dyn *d*)))` | A dynamic parameter is a fresh lexical slot and a `dynbind` around the body. |
| `Lambda` | `(lambda (a &optional b) a)` | `error: elaborate: only &REST` | Any `&` name other than `&rest` is an error, as are duplicates, non-symbols, `nil`, `t` and keywords. |
| `Function` | `(function (lambda (x) x))` | `(lambda (x) (lex 0 0))` | A literal `lambda` is that `lambda`. |
| `Function` | `(function car)` | `(app (global $elab-function-value) (quote car) (global car))` | The callable test has no D3 primitive, so a symbol operand calls a host helper and is outside the Core subset. For an unbound name the message is the variable's, not the reference's. |
| `Function` | `(function 1)` | `error: elaborate: FUNCTION requires a symbol or lambda expression` | Neither a symbol nor a `lambda`. |
| `Label` | `(label f (lambda (n) (f n)))` | `(letrec ((f (lambda (n) (dispatch (lex 1 0) n)))) (lex 0 0))` | The lambda sees `f` one frame out. The second operand must be a literal `(lambda ...)`. The call is a `dispatch` (see below). |
| `Label` | `(label f 1)` | `error: elaborate: label expression must be a lambda expression` | The reference rejects it too. |
| `Define` | `(define ((a 1) (b 2)))` | `(seq (set! (global a) (quote 1)) (set! (global b) (quote 2)) (quote (a b)))` | Root frame only, as `def`. The `EXPR` property write is dropped. |
| `Define` | `(define (quote ((a 1))))` | `(seq (set! (global a) (quote 1)) (quote (a)))` | The pair list may be quoted. |
| `Define` | `(define ())` | `(quote nil)` | No pairs: `nil`. |
| `Define` | `(lambda () (define ((a 1))))` | `error: elaborate: unsupported form (define binds in the current frame` | Non-root, as `def`. |
| `Defexpr` | `(defexpr f (a) a)` | `(seq (set! (global f) (vau (g1 #ignore) (let ((a (lex 0 0))) (lex 0 0)))) (quote f))` | A docstring is dropped. Root frame only, like `def`. |
| `Defmacro` | `(defmacro m (a) a)` | `(app (global $elab-define-macro) (quote (defmacro m (a) a)))` | Core has no macro value: the term defines the host macro when it runs, and a later `elaborate` call expands it. Root frame only. Outside the Core subset. This does not decide #814. |
| `Defmacro` | `(progn (defmacro m (a) a) (m 1))` | `error: elaborate: unsupported form (a macro used in the same form that defines it)` | The macro does not exist yet when the use is elaborated. |
| `DefunTyped` | `(defun-typed (f int64) ((x int64)) x)` | see [the `defun` expansion](#the-defun-expansion) | The annotations are dropped; the term is that of `(defun f (x) x)`. |
| `WithFuel` | `(with-fuel 1 2)` | `error: elaborate: unsupported form` | Out of scope (D11): fence carries capabilities only. |
| `WithCapabilities` | `(with-capabilities (quote (a b)) 1 2)` | `(fence (a b) (seq (quote 1) (quote 2)))` | The list must be a quoted list of symbols. |
| `WithCapabilities` | `(with-capabilities nil 1)` | `(fence () (quote 1))` | An empty capability list is a fence with no capability. |
| `WithCapabilities` | `(with-capabilities (list (quote shell)) 1)` | `error: elaborate: unsupported form (with-capabilities needs a literal quoted list` | The reference evaluates the list; `fence` holds a literal one. Outside the Core subset. |
| `DefunStar` | `(defun* f ((x int64)) int64 x)` | see [the `defun` expansion](#the-defun-expansion) | As `defun-typed`: type annotations are dropped. A `&` marker in the parameters is `error: elaborate: unsupported form (defun*: lambda-list markers`. |
| `JitOptimize` | `(jit-optimize f)` | `error: elaborate: unsupported form (jit-optimize` | A host-side rebinding to a typed membrane; not a Core term. |
| `CheckType` | `(check-type 1)` | `error: elaborate: unsupported form (check-type` | A static query whose operand is not evaluated. |
| `DefstructTyped` | `(defstruct-typed s (a int))` | `error: elaborate: unsupported form (defstruct-typed` | A checker-registry effect. |
| `DeclareTyped` | `(declare-typed f (int) int)` | `error: elaborate: unsupported form (declare-typed` | A checker-registry effect. |
| `Progn` | `(progn)` | `(quote nil)` | No form: `nil`. |
| `Progn` | `(progn 1)` | `(quote 1)` | One form is itself. |
| `Progn` | `(progn 1 2)` | `(seq (quote 1) (quote 2))` | Several forms: a `seq`. |
| `Setq` | `(setq)` | `(quote nil)` | No pair: `nil`. |
| `Setq` | `(setq x 1 y 2)` | `(seq (set! (global x) (quote 1)) (set! (global y) (quote 2)))` | One `set!` per pair, left to right. The target resolves like a variable: `(lex ..)`, `(dyn ..)` or `(global ..)`. |
| `Setq` | `(setq *d* 1)` | `(set! (dyn *d*) (quote 1))` | A dynamic target is `(dyn ..)`. |
| `Setq` | `(setq x)` | `error: elaborate: setq requires an even number of operands` | A `setq` of an unbound name inside a frame creates a binding in that frame in the reference and writes the global cell in Core (see the departures below). |
| `Prog` | `(prog () (return 1))` | see [the `prog` expansion](#the-prog-expansion) | Bare symbols in the body are labels. |
| `Return` | `(return 1)` | `(throw (quote ($elab-exit-mark return)) (quote 1))` | Thrown to the nearest dynamically enclosing `prog`. |
| `Go` | `(go l)` | `(throw (quote ($elab-exit-mark go)) (quote l))` | The label is data. |
| `Go` | `(go)` | `error: elaborate: go takes exactly one symbol operand` | Exactly one symbol. |
| `For` | `(for (i 1 2) i)` | see [the `for` expansion](#the-for-expansion) | One frame for the loop variable, shared by every pass. A separate counter drives the loop, so assigning the variable does not change it. The addition never wraps. |
| `For` | `(for (i 1) i)` | `error: elaborate: for spec must be (var start end [step])` | The spec has three or four items. |
| `While` | `(while a b)` | `(letrec ((g1 (lambda () (if (global a) (seq (global b) (app (lex 1 0))) (quote nil))))) (app (lex 0 0)))` | The recursive call is in tail position. The reference pushes no frame here; the difference shows only to environment constructs. |
| `While` | `(while)` | `error: elaborate: while requires a condition and a body` | A condition is required. |
| `Let` | `(let ((x 1) (y 2)) x)` | `(let ((x (quote 1)) (y (quote 2))) (lex 0 0))` | Every init is elaborated in the outer scope. |
| `Let` | `(let ((x 1) (x 2)) x)` | `(let ((x (quote 1)) (x (quote 2))) (lex 0 1))` | A repeated name resolves to the later slot, as the reference does. |
| `Let` | `(let ((*d* 1)) *d*)` | `(dynbind (((dyn *d*) (quote 1))) (dyn *d*))` | All binders dynamic: no frame. |
| `Let` | `(let ((*d* 1) (y 2)) y)` | `(let ((g1 (quote 1)) (y (quote 2))) (dynbind (((dyn *d*) (lex 0 0))) (lex 0 1)))` | Mixed: one `let` frame with a slot per binder, then a `dynbind` in its body. |
| `Let` | `(let ((x 1)))` | `error: elaborate: let/let* requires a binding list and at least one body form` | A body form is required, as in the reference. |
| `LetStar` | `(let* ((x 1) (y x)) y)` | `(let ((x (quote 1))) (let ((y (lex 0 0))) (lex 0 0)))` | Nested single-binding `let`s. `(let* () 1)` is `(let () (quote 1))`. See the departures below. |
| `LetStar` | `(let* ((*d* 1) (y 2)) y)` | `(dynbind (((dyn *d*) (quote 1))) (let ((y (quote 2))) (lex 0 0)))` | A dynamic binder is a single-binder `dynbind`; no frame. |
| `Macro` | `(macro (a) a)` | `error: elaborate: unsupported form` | Core has no macro value. |
| `Fexpr` | `(fexpr (a) a)` | `(vau (g1 #ignore) (let ((a (lex 0 0))) (lex 0 0)))` | One parameter binds the whole operand list. |
| `Fexpr` | `(fexpr (a b) b)` | `(vau (g1 #ignore) (if (prim = (prim length (lex 0 0)) (quote 2)) (let ((a (prim car (lex 0 0))) (b (prim car (prim cdr (lex 0 0))))) (lex 0 1)) (prim error (prim concat (quote "fexpr: expected 2 arguments, got ") (prim prin1-to-string (prim length (lex 0 0)))))))` | Any other number of parameters takes exactly that many operands. The message names `fexpr` where the reference names the called symbol. Outside the Core subset. |
| `Vau` | `(vau (o e) o)` | `(vau (o e) (lex 0 0))` | `o` is `(lex 0 0)` and `e` is `(lex 0 1)`. `$vau` is the same tag and term. |
| `Vau` | `(vau (o e) 1 2)` | `(vau (o e) (seq (quote 1) (quote 2)))` | Body as for `lambda`. |
| `Vau` | `(vau (o) o)` | `error: elaborate: vau parameter list must have exactly two symbols` | Exactly two distinct symbols: operands and environment. |

### Forms that are not special-form tags

| Form | Surface | Core term | Notes |
|---|---|---|---|
| integer | `42` | `(quote 42)` | Self-evaluating atoms become `(quote ATOM)`. |
| string | `"str"` | `(quote "str")` | As integers. |
| `nil`, `t`, keyword | `:kw` | `(quote :kw)` | `nil` and `t` likewise; neither is ever a variable. |
| float | `1.5` | `error: elaborate: float is not a Core datum` | Floats, chars and opaque values are not Core datums (D4). |
| global variable | `x` | `(global x)` | Not bound by any enclosing binder and not dynamic. |
| dynamic variable | `*d*` | `(dyn *d*)` | Dynamic at elaboration time. |
| call, operator not a literal lambda or vau | `(f 1 2)` | `(dispatch (global f) 1 2)` | No surface call is `(prim ...)`, even `(car x)`: the name may be redefined before the call runs (maintainer decision on #903). The operands are the surface forms themselves, as data. |
| call | `(car x)` | `(dispatch (global car) x)` | Not `(prim car x)`. |
| call | `((f 1) 2)` | `(dispatch (dispatch (global f) 1) 2)` | The operator is elaborated; the operands stay data. |
| call through a lexical | `(let ((f (lambda (x) x))) (f 1))` | `(let ((f (lambda (x) (lex 0 0)))) (dispatch (lex 0 0) 1))` | A variable is never a known operator kind, lexical or not. |
| literal lambda operator | `((lambda (x y) x) 1 (f 2))` | `(app (lambda (x y) (lex 0 0)) (quote 1) (dispatch (global f) 2))` | Only here are the operands elaborated, left to right. |
| literal vau operator | `((vau (o e) o) a b)` | `(opapp (vau (o e) (lex 0 0)) a b)` | Operands are data. |
| macro call | `(when a b)` | `(if (global a) (global b) (quote nil))` | A visible, not lexically shadowed, macro is expanded one step at a time at elaboration time, with the macros of the world that runs `elaborate`. Operands of `dispatch` and `opapp` are data and are not expanded. |
| macro call | `(when 1 2 3)` | `(if (quote 1) (seq (quote 2) (quote 3)) (quote nil))` | Several body forms form a `seq`. |

### Long expansions

#### The `defun` expansion

`defun` is a macro over `def`, `lambda` and bookkeeping calls that
survive as `dispatch` terms. `(defun f (x) x)` elaborates to the term below.
`(defun-typed (f int64) ((x int64)) x)` and `(defun* f ((x int64)) int64 x)`
elaborate to the same term: the annotations are dropped.

```elab
(defun f (x) x)
=>
(seq
  (dispatch (global putp) (quote f) "$keep-typed-edition" (quote defun))
  (seq (set! (global f) (lambda (x) (lex 0 0))) (quote f))
  (dispatch (global remprop) (quote f) "pure-checked")
  (dispatch (global remprop) (quote f) "source-form")
  (if (dispatch (global boundp) (quote $cg-pending))
      (set! (global $cg-pending) (dispatch (global cons) (quote f) $cg-pending))
      (quote nil))
  (if (dispatch (global boundp) (quote $call-graph))
      (dispatch (global remhash) $call-graph (quote f))
      (quote nil))
  (dispatch (global $defun-auto-compile) (quote f))
  (quote f))
```

```elab
(defun-typed (f int64) ((x int64)) x)
=>
(seq
  (dispatch (global putp) (quote f) "$keep-typed-edition" (quote defun))
  (seq (set! (global f) (lambda (x) (lex 0 0))) (quote f))
  (dispatch (global remprop) (quote f) "pure-checked")
  (dispatch (global remprop) (quote f) "source-form")
  (if (dispatch (global boundp) (quote $cg-pending))
      (set! (global $cg-pending) (dispatch (global cons) (quote f) $cg-pending))
      (quote nil))
  (if (dispatch (global boundp) (quote $call-graph))
      (dispatch (global remhash) $call-graph (quote f))
      (quote nil))
  (dispatch (global $defun-auto-compile) (quote f))
  (quote f))
```

```elab
(defun* f ((x int64)) int64 x)
=>
(seq
  (dispatch (global putp) (quote f) "$keep-typed-edition" (quote defun))
  (seq (set! (global f) (lambda (x) (lex 0 0))) (quote f))
  (dispatch (global remprop) (quote f) "pure-checked")
  (dispatch (global remprop) (quote f) "source-form")
  (if (dispatch (global boundp) (quote $cg-pending))
      (set! (global $cg-pending) (dispatch (global cons) (quote f) $cg-pending))
      (quote nil))
  (if (dispatch (global boundp) (quote $call-graph))
      (dispatch (global remhash) $call-graph (quote f))
      (quote nil))
  (dispatch (global $defun-auto-compile) (quote f))
  (quote f))
```

#### The `for` expansion

The three bounds are bound and checked one at a time, so their errors come in
the reference's order. The check is `(* x 0)` against `0`, which uses D3 only.

```elab
(for (i 1 2) i)
=>
(let ((g1 (quote 1)))
  (seq
    (if (prim eq (prim * (lex 0 0) (quote 0)) (quote 0))
        (quote nil)
        (prim error (quote "for start must be an integer")))
    (let ((g2 (quote 2)))
      (seq
        (if (prim eq (prim * (lex 0 0) (quote 0)) (quote 0))
            (quote nil)
            (prim error (quote "for end must be an integer")))
        (let ((g3 (quote 1)))
          (seq
            (if (prim eq (prim * (lex 0 0) (quote 0)) (quote 0))
                (quote nil)
                (prim error (quote "for step must be an integer")))
            (if (prim = (lex 0 0) (quote 0))
                (prim error (quote "for step must be non-zero"))
                (quote nil))
            (let ((i (lex 2 0)))
              (letrec ((g4 (lambda (g5)
                             (if (if (prim < (quote 0) (lex 3 0))
                                     (prim < (lex 4 0) (lex 0 0))
                                     (prim < (lex 0 0) (lex 4 0)))
                                 (quote nil)
                                 (seq
                                   (set! (lex 2 0) (lex 0 0))
                                   (lex 2 0)
                                   (if (if (prim < (quote 0) (lex 3 0))
                                           (prim < (prim - (quote 9223372036854775807) (lex 3 0)) (lex 0 0))
                                           (prim < (lex 0 0) (prim - (quote -9223372036854775808) (lex 3 0))))
                                       (quote nil)
                                       (app (lex 1 0) (prim + (lex 0 0) (lex 3 0)))))))))
                (app (lex 0 0) (lex 4 0))))))))))
```

#### The `prog` expansion

`prog` has no Core label (D2). Variables bind to `nil` in a `let`. Each
maximal run of items between bare-symbol labels becomes a thunk of a
`letrec`; a thunk runs its items and then tail-calls the next one, and the
last returns `nil`. A final driver takes a thunk, runs it under a `catch` for
`go`, and on a `go` whose label it knows calls itself with that label's thunk;
a label it does not know is `(prim error "GO: label not found in PROG")`.
`return` is a `throw` to the `catch` that surrounds the `letrec`. The
generated `(prim ...)` terms are the only `prim`s the elaborator emits.

```elab
(prog () (return 1))
=>
(let ()
  (catch (quote ($elab-exit-mark return))
    (letrec ((g1 (lambda ()
                   (seq (throw (quote ($elab-exit-mark return)) (quote 1))
                        (quote nil))))
             (g2 (lambda (k)
                   (let ((r (catch (quote ($elab-exit-mark go))
                              (seq (app (lex 0 0)) (quote nil)))))
                     (if (prim null (lex 0 0))
                         (quote nil)
                         (prim error (quote "GO: label not found in PROG")))))))
      (app (lex 0 1) (lex 0 0)))))
```

```elab
(prog (x) 1 l 2 (go l))
=>
(let ((x (quote nil)))
  (catch (quote ($elab-exit-mark return))
    (letrec ((g1 (lambda () (seq (quote 1) (app (lex 1 1)))))
             (g2 (lambda () (seq (quote 2)
                                 (throw (quote ($elab-exit-mark go)) (quote l))
                                 (quote nil))))
             (g3 (lambda (k)
                   (let ((r (catch (quote ($elab-exit-mark go))
                              (seq (app (lex 0 0)) (quote nil)))))
                     (if (prim null (lex 0 0))
                         (quote nil)
                         (if (prim eq (lex 0 0) (quote l))
                             (app (lex 2 2) (lex 2 1))
                             (prim error (quote "GO: label not found in PROG"))))))))
      (app (lex 0 2) (lex 0 0)))))
```

### Departures from the reference

The elaborator keeps these differences from the reference interpreter
deliberately; each is recorded in the header of `lib/48-elaborate.lisp` or in `core-inventory.md`.

- **Redefined primitives.** `core-eval` resolves `(prim ...)` in the global
  cell, so redefining a D3 name (`cons`, `*`) changes what `for`, quasiquote
  and `prog` do in `core-eval`; the reference is unaffected.
- **`for` and splice error messages.** The derived checks signal where the
  reference does, with a message that does not name the offending value.
  Message text is not part of the portable surface (KERNEL.md Part VIII).
- **Eager shape errors.** Arity and shape errors are raised when the form is
  elaborated, where the reference raises them when the form is reached.
- **`let*` with a repeated name.** The reference uses one shared frame; Core
  nests `let`s. `(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))` is `2`
  in the reference and `1` in Core, as in Scheme, Haskell, Common Lisp and
  Kernel. Core keeps the nesting; the Core-subset selector excludes a `let*`
  whose init makes a `lambda`, `vau` or `the-environment` while a later
  binding rebinds a name that init can see: bound above it, outside the `let*`, read as a global, or its own (#920). Repeats without a
  capture agree and stay: `(let* ((x 1) (x (+ x 10))) x)` is `11` in both.
- **Tail position of `and`, `or`.** See the rows above.
- **Dynamic status is fixed at elaboration time.** Since #1010 the reference
  does the same, so a closure built before a later `defdynamic` stays lexical
  in both (KERNEL.md Part VI).
- **`setq` of an unbound name inside a frame.** The reference binds the name
  in that frame; Core writes the global cell. Only the state after the form
  differs.
- **Dropped host effects.** Docstrings, the `EXPR` property of `define` and
  stderr warnings have no Core term and are dropped; so is the backtrace
  capture of `handler-case` (inventory, cross-cutting 5).
- **`go` to an unknown label.** The error text is `GO: label not found in
  PROG` in Core; the reference appends the label.
