# 15. The Language as Specified by Core

This chapter states what a Lamedh program means in terms of **Lamedh Core**,
the small term language onto which every surface form elaborates. It is
written for programmers. The normative tables are in
[Lamedh Core](../core.md) (grammar, tail positions, primitives, the
per-form elaboration table) and [Core Inventory](../core-inventory.md);
this chapter explains them and does not repeat them.

Status. Core is a specification with two executable readings: `core-eval`
(Lisp, in the `elaborate` library) and `lamedh-core-ref` (Lean 4). The
interpreter you run is the Rust evaluator. The three agree on the *Core
subset* of the conformance corpus (§15.6); outside that subset Core makes no
claim. The examples below need the optional library:

```lisp
(require 'elaborate)
; => ELABORATE
```

## 15.1 What Core is, and why

Surface Lamedh has about forty special forms, macros, and a large library.
Core has nineteen terms:

| Term | Meaning |
|---|---|
| `(quote d)` | a datum |
| `(lex n i)` `(global S)` `(dyn S)` | a variable: lexical slot, global cell, dynamic variable |
| `(lambda params e)` `(vau (o env) e)` | applicative and operative abstraction |
| `(app e e...)` | call of a known applicative; operands are terms |
| `(opapp e d...)` | call of a known operative; operands are data |
| `(dispatch e d...)` | call whose operator kind is decided at run time; operands are data |
| `(if e e e)` `(seq e e...)` | choice and sequence |
| `(let ((x e)...) e)` `(letrec ((x e)...) e)` | parallel binding; recursive binding |
| `(set! x e)` | assignment |
| `(dynbind (((dyn x) e)...) e)` | dynamic binding |
| `(catch e e)` `(throw e e)` `(unwind-protect e e)` | non-local exit and cleanup |
| `(handle e ((error x e)))` | error handler |
| `(fence (cap...) e)` | capability restriction |
| `(prim p e...)` | one of seventeen primitives (`cons car cdr eq atom null + - * < = eval the-environment make-environment`, environment lookup, environment define, `error`) |

One elaborator maps surface to Core (#811). The checker, the optimizer, the
compilers and the Lean semantics (#812) then share one small definition of
meaning instead of each re-deriving it from forty forms. A change to a
derived form (`cond`, `let*`, `prog`) is a change to the elaborator, not to
every consumer.

`(elaborate FORM)` prints the Core term of a surface form. Symbols print in
upper case; `nil` prints `()`:

```lisp
; doc-test: require elaborate
(elaborate '(lambda (x) (if x 1 2)))
; => (LAMBDA (X) (IF (LEX 0 0) (QUOTE 1) (QUOTE 2)))
```

`(lex 0 0)` is depth 0, slot 0: the parameter `x`. Depth counts frames
outward; the index is the position in that frame.

## 15.2 Surface to Core, form by form

Each row is an instance of the elaboration table in
[Lamedh Core](../core.md#elaboration-table), run against the elaborator.

**Binding.** `let` is parallel: every init is elaborated in the outer scope.
`let*` is a nest of single-binding `let`s.

```lisp
; doc-test: require elaborate
(elaborate '(let ((x 1) (y 2)) (cons x y)))
; => (LET ((X (QUOTE 1)) (Y (QUOTE 2))) (DISPATCH (GLOBAL CONS) X Y))
(elaborate '(let* ((x 1) (y x)) y))
; => (LET ((X (QUOTE 1))) (LET ((Y (LEX 0 0))) (LEX 0 0)))
```

**Choice.** `cond`, `and`, `or` become `if`. `and` is a plain `if`; `or`
binds its first operand to a fresh name in a `let` and tests that name, so
the operand is evaluated once. `and`:

```lisp
; doc-test: require elaborate
(elaborate '(and a b))
; => (IF (GLOBAL A) (GLOBAL B) (QUOTE ()))
```

**Application.** A call whose operator is a literal `lambda` is an `app`: the
operands are terms, elaborated left to right. A call whose operator is a
literal `vau` is an `opapp`. Every other call is a `dispatch`: the operator
is looked up and its kind (applicative, macro, operative) decides at run time
whether the operands are evaluated. The operands of `opapp` and `dispatch`
stay data, exactly as written.

```lisp
; doc-test: require elaborate
(elaborate '((lambda (x) x) (f 2)))
; => (APP (LAMBDA (X) (LEX 0 0)) (DISPATCH (GLOBAL F) 2))
(elaborate '(f 1 2))
; => (DISPATCH (GLOBAL F) 1 2)
```

A macro whose name is visible and not shadowed is expanded at elaboration
time, one step at a time:

```lisp
; doc-test: require elaborate
(elaborate '(when a b))
; => (IF (GLOBAL A) (GLOBAL B) (QUOTE ()))
```

**Non-local exit.** `catch` and `throw` are terms. `block`/`return-from` are
a `catch`/`throw` on a reserved tag no user tag can equal; `prog`/`go` are
derived from `catch`, `letrec` and tail calls. Core has no label term (D2).

```lisp
; doc-test: require elaborate
(elaborate '(block b (return-from b 1)))
; => (CATCH (QUOTE ($ELAB-EXIT-MARK BLOCK B)) (THROW (QUOTE ($ELAB-EXIT-MARK BLOCK B)) (QUOTE 1)))
```

**Dynamic binding.** A symbol is `(dyn S)` when it is dynamic
(`defdynamic`) at elaboration time. `let` of a dynamic symbol is a `dynbind`.

**Errors.** `handler-case` is `handle`. The clause head is not inspected:
every clause is class `error` (D8).

```lisp
; doc-test: require elaborate
(elaborate '(handler-case (f) (error (e) e)))
; => (HANDLE (DISPATCH (GLOBAL F)) ((ERROR E (LEX 0 0))))
```

**Capabilities.** `with-capabilities` with a literal quoted list is a
`fence`:

```lisp
; doc-test: require elaborate
(elaborate '(with-capabilities '(shell) (f)))
; => (FENCE (SHELL) (DISPATCH (GLOBAL F)))
```

**Definitions.** `def` and `define` write the global cell with `set!`, at
the root frame only; docstrings and host bookkeeping are dropped.
`defdynamic` writes the dynamic cell, `(set! (dyn S) ...)`, at any depth.
`defun` expands to `def` of a `lambda` plus the host bookkeeping calls
(property lists, call graph, auto-compilation) as ordinary `dispatch`
terms. The expansion is printed in full in
[Lamedh Core](../core.md#the-defun-expansion).

**Fexprs.** `fexpr` and `defexpr` elaborate to a `vau` whose environment
parameter is `#ignore`: the body runs in a fresh child of the definition
environment and cannot reach the caller's. One parameter binds the whole
unevaluated operand list; any other number of parameters requires exactly
that many operands, checked with the reference's own arity error before
anything is bound, and binds each parameter to a `car`/`cdr` chain of the
operand list.

```lisp
; doc-test: require elaborate
(elaborate '(fexpr (a b) (list a b)))
; => (VAU (G0056 #IGNORE) (IF (PRIM = (PRIM LENGTH (LEX 0 0)) (QUOTE 2)) (LET ((A (DISPATCH (GLOBAL CAR) G0056)) (B (DISPATCH (GLOBAL CAR) (CDR G0056)))) (DISPATCH (GLOBAL LIST) A B)) (PRIM ERROR (PRIM CONCAT (QUOTE "fexpr: expected 2 arguments, got ") (PRIM PRIN1-TO-STRING (PRIM LENGTH (LEX 0 0)))))))
```

**Not yet elaborated:** `macro` — Core has no macro value. It signals
`elaborate: unsupported form`; nothing is mis-elaborated silently.

## 15.3 Semantics a program may rely on

**1. Left-to-right evaluation.** Operands of an `app`, inits of a `let`,
and the members of a `seq` are evaluated left to right.

```lisp
(list (progn (princ "a") 1) (progn (princ "b") 2))
; => (1 2)
```

(The call prints `ab` before its value.)

**2. `let` is parallel.** No init sees a sibling binder. This is theorem T2
(§15.6): a literal `lambda` with no rest parameter, applied to as many
operands as it has parameters, means the parallel `let` of those
parameters over the operands, in the store after the closure is allocated.

```lisp
; doc-test: require elaborate
(let ((x 1)) (let ((x 2) (y x)) y))
; => 1
(core-eval (elaborate '(let ((x 1)) (let ((x 2) (y x)) y))))
; => 1
```

**3. Tail positions.** The last term of a `lambda` or `vau` body, both
branches of `if`, the last term of `seq`, and the body of `let`,
`letrec` and `dynbind` run without growing the host stack; so does
macro expansion. `funcall`, `apply`, `eval` and host embedding calls get
no tail treatment. The per-term table is in
[Lamedh Core](../core.md#tail-positions).

```lisp
(defun count-down (n) (if (= n 0) 'done (count-down (- n 1))))
(count-down 1000000)
; => DONE
```

**4. Dynamic bindings are restored** when the body of a `dynbind` returns
or unwinds. A handler runs after the restore:

```lisp
(defdynamic *depth* 1)
(defun read-depth () *depth*)
(list (handler-case (let ((*depth* 2)) (error "x")) (error (e) (read-depth)))
      *depth*)
; => (1 1)
```

**5. One error class (D8).** `handle` catches errors and nothing else. The
clause head is ignored. A `throw` with no matching `catch` is not an
error: it passes through `handle`.

```lisp
(handler-case (car 1) (foo (e) 'caught))
; => CAUGHT
```

**6. Quoted literals keep their identity.** A `(quote d)` in the program
text is one value per site, built once (#957). Two calls that return the
same quoted list return the same object:

```lisp
(defun lit () '(a))
(eq (lit) (lit))
; => T
```

**7. Redefinition is always allowed, and calls stay late-bound.** No surface
call is `(prim ...)`, not even `(car x)`: it is `(dispatch (global car)
x)`, resolved when the call runs (maintainer decision, #903). Redefining
a function changes every caller that has already been defined:

```lisp
(defun h () 1)
(defun k () (h))
(list (k) (progn (defun h () 2) (k)))
; => (1 2)
```

The consequence is that an optimizer or compiler may not inline a global
without a guard, and that the checker's verdict on `k` is a verdict
about `k` *and the `h` that exists when it is asked*.

## 15.4 Outside the Core subset

A form is **outside the subset** when its meaning is not fixed by its
elaborated term alone. Core says nothing about such a form; the reference
interpreter remains the authority. The decision is made by machine:
`(core-subset-reason FORM)` returns `NIL` for a member and otherwise a list
naming why not.

- **Fuel.** `with-fuel` and `kernel-fuel-*` are not elaborated (D11);
  `fence` carries capabilities and no budget. Fuel has no settled
  semantics (#809). Lean's own `Nat` bound is a totality measure and
  asserts nothing about Lamedh step counts.
- **Typed-registry effects.** `declare-typed`, `defstruct-typed`,
  `check-type`, `jit-optimize` change a checker or JIT table, not the
  program's value; they have no Core term. `defun-typed` and `defun*`
  elaborate (the annotations are dropped) and are excluded from the subset
  as registry effects.

  ```lisp
  (core-subset-reason '(declare-typed f (int) int))
  ; => (ELABORATE "elaborate: unsupported form (declare-typed is a checker-registry effect: it keeps an existing typed body and binds a membrane only when none exists; not a Core term)")
  ```

- **Computed capability lists.** `fence` holds a literal list.
  `(with-capabilities (list 'shell) ...)` is refused; the reference
  evaluates the list.
- **Run-time binding of a dynamic symbol.** Data that run time reads as a
  form (an operand of `dispatch`, an argument of `eval`) may not `let`,
  `let*`, `lambda` or `vau`-bind a dynamic symbol: Lean binds lexically, so
  the two would differ. Core and the host both fix dynamic status at
  elaboration time, so a closure built before a later `defdynamic` stays
  lexical in both.
- **References to global cells outside the primitive table.** A term is in
  the subset only if every `(global S)`, `(dyn S)` and `(prim S ...)` in it,
  including symbols that `eval` may read from a datum, names a primitive of
  D3. `(f 1)` for a user `f` is outside; `(cons 1 2)` is inside.
- **Data read as forms.** A datum that run time reads as a form may use
  only the special forms the Lean reference translates: `quote if progn
  lambda vau let let* catch throw unwind-protect and or cond`.
- **A repeated name in one frame, with environment lookup.** If a frame
  repeats a name and the term can look names up (`eval`,
  `the-environment`, `environment-lookup`, `environment-define`), the host
  takes the last slot and Lean the first.
- **Environment capture across frames Core adds.** `or`, a `cond` clause
  with only a test, `prog`, a mixed `let` and a `let*` of two bindings or
  more push frames the host does not. `(the-environment)`, `eval` or `vau`
  beneath such a frame sees a different frame count in Core and the host.
- **`let*` with a repeated name and a capture.** The host runs a `let*` in
  one frame; Core nests. They differ only when a closure or environment
  captured in an init sees a name that a later binding repeats (#920):

  ```lisp
  (let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))
  ; => 2
  (core-eval (elaborate '(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))))
  ; => 1
  (core-subset-reason '(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f)))
  ; => (HAZARD LET*-REPEATED-NAME-CAPTURED)
  ```

  Core gives 1, as do Scheme, Haskell, Common Lisp and Kernel. A repeat
  without a capture agrees and stays in the subset:
  `(let* ((x 1) (x (+ x 10))) x)` is 11 in both.

- **`(make-environment)` with no argument.** Lean and Core give a world of
  the D3 primitives and `T`; the host gives every builtin. The selector
  returns `(MAKE-ENVIRONMENT-EMPTY)`; `(make-environment E)` with an
  argument is unaffected.

- **A planned warning.** When a rebinding changes the type of a function
  that other definitions depend on, the system is to emit a WARN (maintainer
  note on #889). It is not implemented.

Also differing, by design and recorded in
[Lamedh Core](../core.md#departures-from-the-reference): shape errors
(`(if)`) are raised at elaboration, not when reached; `setq` of an unbound
name inside a frame writes the global cell; docstrings, the `EXPR`
property of `define` and backtrace capture have no Core term.

## 15.5 Running Core

`(core-eval TERM)` evaluates a Core term in a fresh world. It is the Lisp
reading of the semantics:

```lisp
; doc-test: require elaborate
(core-eval (elaborate '(handler-case (car 1) (error (e) 'caught))))
; => CAUGHT
(core-eval (elaborate '(catch 'k (progn (throw 'k 1) 2))))
; => 1
```

`lamedh-core-ref` is the Lean reading. It takes one Core term on standard
input (the D4 text form that `elaborate` prints, with variables resolved)
and prints the value; its contract is the table in `lean/Main.lean`.

## 15.6 How it is checked

Three independent checks tie the readings to each other and to the
interpreter.

1. **Core against the host (#910).** For each member of the Core subset of
   `conformance/cases`, the program is run through the Rust evaluator and as
   `(core-eval (elaborate FORM))`; the printed results must be equal and
   equal to the case's `EXPECT`. An error agrees only with an error. A
   `core-eval` refusal is inconclusive, never agreement.
   `tests/test_conformance_core.rs` runs it; a mutation test swaps the
   branches of every `if` and requires disagreement, so the check cannot
   pass vacuously.
2. **Lean against the host (#921).** `scripts/emit-core-corpus.sh` writes the
   Core term of each subset member; `conformance/ports/run-lean.py` runs
   each through `lamedh-core-ref` and compares with `EXPECT`. An uncaught
   `throw` in Lean agrees with a host error; Lean's out-of-fuel is
   inconclusive and must be listed. At the time of writing the subset is
   37 of the 145 runnable cases and all 37 agree.
3. **Theorems about the Lean semantics**, stated in `lean/Lamedh/Spec.lean`
   and checked by `.github/workflows/lean.yml` with no `sorry`, no axiom
   beyond `propext`, `Classical.choice`, `Quot.sound`:
   - **T1, bound monotonicity (#922).** If `eval` reaches a result other than
     out-of-fuel at bound `n`, it reaches the same result at every larger
     bound. With determinism, every completed result is independent of the
     bound.
   - **T2, `let` is parallel (#923).** Applying a literal `lambda` without
     a rest parameter to as many operands as it has parameters equals the
     parallel `let` of those parameters over the operands, in the store
     after the closure allocation.

What is **not** established. The elaborator is not verified; the agreement
checks are tests on a finite corpus. The theorems concern the Lean
semantics, not the Rust evaluator. The subset is small (37 cases) and
excludes what §15.4 lists, which is the complete list; it matches the
selector's own comment in `lib/48-elaborate.lisp`. A disagreement outside the subset is not a
Core defect.
