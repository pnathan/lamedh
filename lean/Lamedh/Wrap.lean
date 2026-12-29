import Lamedh.Eval

/-!
# `wrap` and `unwrap`: the specified semantics (D10, #776, #924)

The decisions of #776 (Paul, 2026-12-17) as definitions over the store, the
vocabulary of the laws in `Lamedh.Spec`. The evaluator follows them: `applyW`
and `dispatchW` are its own `applyFn` and `dispatchOn`, and the primitives
`wrap` and `unwrap` (`KPrim`) answer as `wrapValue` and `unwrapValue` do
(`wrap_run` and `unwrap_run` in `LamedhTest/Wrap.lean`).

- `wrap` takes an operative to an applicative (`Cell.wrapped`) and an
  `unwrap`-ped applicative back to itself. `unwrap` takes a closure or a
  primitive to an operative (`Cell.unwrapped`) and a wrapped applicative to
  its operative. Single wrapping only: `wrap` of a wrapped value and
  `unwrap` of an unwrapped value fail (`none`).
- Decision 2: a bare operative is **not** an error under application to
  evaluated values (`applyW`, standing for `apply`, `funcall` and
  `mapcar` alike). It receives the values as its operand list and the
  caller's environment, as the reference's `apply` does.
- A wrapped operative applied to values behaves as the operative applied
  to the same values. Called through `dispatchW` (a form with unevaluated
  operands) it evaluates the operands first, left to right: that is the
  whole difference between an operative and its `wrap`.
- An unwrapped applicative called through `dispatchW` receives its
  operands unevaluated and applies the closure or primitive to them.

- Decision 1 (Paul, 2026-12-18, final): `wrap` accepts an operative that
  receives the caller's environment only under a condition. The condition
  is an `EnvView` passed to `wrapValue`, standing for the view the
  applicative's type declares. `EnvView.ignore`, the default, admits an
  operative whose environment parameter is the marker `ignoreName` (RFC
  #776, item 4: the operative declares that it takes no caller
  environment) and refuses every other. `EnvView.read`, the explicit
  `:read`, admits any operative. `#ignore` reads as
  a symbol with that name, which no frame binds: an operative that has it as
  its environment parameter binds its operands only.
  Unwrapping needs no view: it returns what `wrap` accepted.
-/
namespace Lamedh

/-- A store with no cell at or above `nextFree`: true of every store built
by `Store.alloc` from `Store.empty`, and kept by it. Without it an
allocation could overwrite a live cell. -/
def Store.Wf (s : Store) : Prop := ∀ n, s.nextFree ≤ n → s.cells n = none

/-- `wrap v` under `view`: a fresh applicative over the operative `v` when
`view` admits its environment parameter, or `v`'s original applicative when
`v` is an unwrapped one (an applicative takes no caller environment, so
every view admits it). `none` for any other value, and for an operative the
view refuses. -/
def wrapValue (s : Store) (view : EnvView) (v : Value) : Option (Value × Store) :=
  match v with
  | .loc l =>
    match s.cells l with
    | some (.operative _ e _ _) =>
      if view.admits e then
        let (w, s₁) := s.alloc (.wrapped v)
        some (.loc w, s₁)
      else none
    | some (.unwrapped f) => some (f, s)
    | _ => none
  | _ => none

/-- `unwrap f`: the operative of a wrapped applicative, or a fresh
operative over a closure or a primitive. `none` for any other value. -/
def unwrapValue (s : Store) (f : Value) : Option (Value × Store) :=
  match f with
  | .loc l =>
    match s.cells l with
    | some (.wrapped q) => some (q, s)
    | some (.closure ..) | some (.prim _) =>
      let (u, s₁) := s.alloc (.unwrapped f)
      some (.loc u, s₁)
    | _ => none
  | _ => none

/-- Whether `f` is a closure or a primitive: a value `unwrap` accepts and
`wrap` returns. -/
def isLambdaValue (s : Store) (f : Value) : Bool :=
  match f with
  | .loc l =>
    match s.cells l with
    | some (.closure ..) | some (.prim _) => true
    | _ => false
  | _ => false

/-- Apply `fv` to evaluated values `vs` (`apply`, `funcall`, `mapcar`),
from `ρ`: what the evaluator does. -/
abbrev applyW := applyFn

/-- The operator `fv` applied to the operand list `ops`, kind tested at
run time: what the evaluator does. -/
abbrev dispatchW := dispatchOn

end Lamedh
