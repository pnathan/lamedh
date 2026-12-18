import Lamedh.Eval

/-!
# `wrap` and `unwrap`: the specified semantics (D10, #776, #924)

The decisions of #776 (Paul, 2026-12-17) as definitions over the store.
Nothing here is wired into `eval`: `Prim` has no `wrap`/`unwrap` and
`applyFn` still rejects a bare operative, as the reference does today. The
definitions are what the evaluator becomes when the reference implements
#776; `Lamedh.Spec` states the laws over them.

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
  `:read`, admits any operative. The marker `#IGNORE` cannot be written as
  a Core symbol (the Core reader rejects a symbol that starts with `#`), so
  no operative body can name the parameter it binds. Core's `vau` form
  still takes two symbols; an operative with the marker is built by the
  host or by a later elaboration of `#ignore`, not by source today.
  Unwrapping needs no view: it returns what `wrap` accepted.
-/
namespace Lamedh

/-- A store with no cell at or above `nextFree`: true of every store built
by `Store.alloc` from `Store.empty`, and kept by it. Without it an
allocation could overwrite a live cell. -/
def Store.Wf (s : Store) : Prop := ∀ n, s.nextFree ≤ n → s.cells n = none

/-- The reserved name of an environment parameter that receives no caller
environment (`#ignore`, RFC #776 item 4). No Core symbol has this name. -/
def ignoreName : String := "#IGNORE"

/-- The environment view an applicative made by `wrap` declares (#776,
decision 1): `ignore` (the default) sees no caller environment; `read` (the
explicit `:read`) may see it. -/
inductive EnvView where
  | ignore
  | read
deriving Repr, DecidableEq

/-- Whether `view` admits an operative whose environment parameter is `e`. -/
def EnvView.admits : EnvView → String → Bool
  | .ignore, e => e == ignoreName
  | .read, _ => true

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

/-- Call the operative `q` with the evaluated values `vs` as its operand
list, from `ρ`. -/
def callWithValues (ev : Store → Env → Term → Outcome) (ρ : Env) (q : Value) (vs : List Value)
    (s : Store) : Outcome :=
  match operativeOf s q with
  | some (o, e, body, cenv) =>
    let (ops, s₁) := allocList s vs
    callOperative ev ρ o e body cenv ops s₁
  | none => raise "core error: not an operative" s

/-- Apply `fv` to evaluated values `vs` (`apply`, `funcall`, `mapcar`),
from `ρ`. A bare operative is called with the values as operands (decision
2); a wrapped operative likewise; an unwrapped applicative applies its
closure or primitive to the values; everything else is `applyFn`. -/
def applyW (ev : Store → Env → Term → Outcome) (ρ : Env) (fv : Value) (vs : List Value)
    (s : Store) : Outcome :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.operative ..) => callWithValues ev ρ fv vs s
    | some (.wrapped q) => callWithValues ev ρ q vs s
    | some (.unwrapped g) => applyFn ev ρ g vs s
    | _ => applyFn ev ρ fv vs s
  | _ => applyFn ev ρ fv vs s

/-- The operator `fv` applied to the operand list `ops`, kind tested at
run time (`dispatchOn` extended): a wrapped operative evaluates the
operands left to right, each as the form it is, and calls its operative
with the values; an unwrapped applicative applies its closure or primitive
to the operands as they are; everything else is `dispatchOn`. -/
def dispatchW (ev : Store → Env → Term → Outcome) (ρ : Env) (fv ops : Value) (s : Store) :
    Outcome :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.wrapped q) =>
      match properList s ops with
      | some args =>
        match evalArgs (fun s t => ev s ρ t) s (args.map (formTerm s (s.nextFree + 1))) with
        | .ok vs s₁ => callWithValues ev ρ q vs s₁
        | .stop o => o
      | none => raise s!"function call arguments must be a proper list, got {errVal s ops}" s
    | some (.unwrapped g) =>
      match properList s ops with
      | some args => applyFn ev ρ g args s
      | none => raise s!"function call arguments must be a proper list, got {errVal s ops}" s
    | _ => dispatchOn ev ρ fv ops s
  | _ => dispatchOn ev ρ fv ops s

end Lamedh
