# Lamedh Core

Task C1 of #889, building toward #811 (Lamedh Core) and #812 stage 2.
This page transcribes the adopted decisions D1, D2, D3, D4, D10 and D11 of
#889. It adds nothing to them. The per-form inventory it rests on is
[`core-inventory.md`](core-inventory.md); the executable form of the concrete
syntax is `Term.ofDatum` in `lean/Lamedh/Term.lean`, and this page agrees
with it production by production.

Core is a small term language onto which every surface form elaborates. The
elaboration of each surface form is task C2 and is not given here.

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
- `wrap` and `unwrap` are not terms. They are primitives (D10), pending #776.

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
make tail is non-tail. A call through `funcall`, `apply` or a host embedding
API gets no tail treatment (KERNEL.md:755). `eval` is stated separately: the
reference gives it none, and #776 item 1, which would add `eval`/`apply`
tail positions, is pending.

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
| `(prim p e...)` | none: every operand is non-tail, and `eval` through `prim` gets no tail treatment (pending #776 item 1) |

## Primitive table (D3)

`prim` names one of the mechanized primitives of #812 stage 1. D3 lists
exactly these, and nothing else is a primitive of the stage-2 Core:

| Primitive | Meaning |
|---|---|
| `cons` | pair construction |
| `car` | first of a pair |
| `cdr` | rest of a pair |
| `eq` | identity |
| `atom` | non-pair test |
| `null` | empty-list test |
| `+` | 64-bit wrapping addition |
| `-` | 64-bit wrapping subtraction |
| `*` | 64-bit wrapping multiplication |
| `<` | 64-bit comparison |
| `=` | 64-bit equality |
| `eval` | evaluate a form in an environment |
| `the-environment` | the current environment as a first-class value |
| `make-environment` | a new environment |
| env lookup | look a name up in an environment |
| env define | bind a name in an environment |
| `error` | raise an error |

D3 names the last two operations without fixing their symbols; the symbols
are chosen by L7 (#917). Other primitives are specified by tests only. `wrap`
and `unwrap` enter the table only when #776 has settled their semantics (D10).
