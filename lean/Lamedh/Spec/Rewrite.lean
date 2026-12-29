import Lamedh.Eval
import Lamedh.Observe

/-!
# The rewrites of the reference's optimizer (`src/optimizer.rs`)

Statements about the Core images of the rewrites that `optimize` performs.
Each holds of the terms named, in an unmetered evaluation: none of these
terms has a `Term.step`, and a rewritten form does cost less fuel.
They say nothing about the Skin's translation of a surface form
(`Term.dispatchV`).
-/
namespace Lamedh.Spec

open Lamedh

/-! ### Constant folding -/

/-- A checked integer fold: `none` as soon as a step overflows, as
`try_fold` with `checked_add`, `checked_sub` or `checked_mul`. -/
def checkedFold (op : BitVec 64 → BitVec 64 → BitVec 64) (exact : Int → Int → Int)
    (acc : BitVec 64) : List (BitVec 64) → Option (BitVec 64)
  | [] => some acc
  | x :: xs =>
    if stepOverflows op exact acc x then none
    else checkedFold op exact (op acc x) xs

/-- `try_fold_numeric`: the operators folded, and when. -/
def foldOf (name : String) (xs : List (BitVec 64)) : Option (BitVec 64) :=
  match name, xs with
  | _, [] => none
  | "+", xs => checkedFold (· + ·) (· + ·) 0 xs
  | "*", xs => checkedFold (· * ·) (· * ·) 1 xs
  | "-", [x] => if stepOverflows (· - ·) (· - ·) 0 x then none else some (0 - x)
  | "-", x :: ys => checkedFold (· - ·) (· - ·) x ys
  | "/", [x, y] =>
    if y = 0 then none
    else
      let q := x.toInt.tdiv y.toInt
      if (BitVec.ofInt 64 q).toInt = q then some (BitVec.ofInt 64 q) else none
  | _, _ => none

/-- A folded call has the outcome of the call: the same value and the same
store, so no flag, output or allocation differs. The condition is that the
global still holds the primitive of its name when the call runs. -/
def FoldArithmetic : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (name : String) (p : Prim) (l : Nat)
    (xs : List (BitVec 64)) (c : BitVec 64),
    Prim.ofName name = some p → foldOf name xs = some c →
    lookup s ρ (.global name) = .ok (.loc l) s → s.cells l = some (.prim p) →
    eval (n + 2) s ρ (.app (.var (.global name)) (xs.map fun x => .quote (.int x.toInt)))
      = eval (n + 2) s ρ (.quote (.int c.toInt))

/-- `(progn (set! + *) (+ 2 3))`: a program that changes `+` between the
time it is optimized and the time the call runs. -/
def redefinedCall : Term :=
  .seq [.set (.global "+") (.var (.global "*")),
        .app (.var (.global "+")) [.quote (.int 2), .quote (.int 3)]]

/-- `redefinedCall` with the call folded, as `optimize` leaves it when the
redefinition is hidden from it, in a function that the form calls or behind
`set` (#1116). It does see a `setq` or `def` written in the form. -/
def redefinedCallFolded : Term :=
  .seq [.set (.global "+") (.var (.global "*")), .quote (.int 5)]

/-- The condition of `FoldArithmetic` cannot be dropped: folding under the
binding in force at optimization time changes the program. -/
def FoldNeedsPrimitive : Prop := ¬ ProgEquiv redefinedCall redefinedCallFolded

/-! ### A literal condition -/

/-- A condition that delivers a value and leaves the store alone selects its
branch, one bound lower. `.lit`, `T` and a quoted number are such
conditions; a quoted string allocates and is covered once loaded, as
`.lit`. -/
def IfKnownCondition : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (c a b : Term) (v : Value),
    eval (n + 1) s ρ c = .ok v s →
    eval (n + 2) s ρ (.ite c a b)
      = if v = .nil then eval (n + 1) s ρ b else eval (n + 1) s ρ a

/-! ### Dead forms in `progn` -/

/-- A form that is not last can be deleted if, in the store that the forms
before it leave, it delivers a value and changes nothing. Literals, quoted
atoms and bound variables do, and so do some calls (`QuietCallSilent`).
`is_total` also deletes `cons`, `list` and `lambda`, which allocate: no
statement here covers those. -/
def PrognDropsSilent : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (pre : List Term) (t t' : Term) (rest : List Term),
    (∀ (vs : List Value) (s₁ : Store),
      evalArgs (fun s u => eval (n + 1) s ρ u) s pre = .ok vs s₁ →
        ∃ v, eval (n + 1) s₁ ρ t = .ok v s₁) →
    eval (n + 2) s ρ (.seq (pre ++ t :: t' :: rest))
      = eval (n + 2) s ρ (.seq (pre ++ t' :: rest))

/-- The calls that `is_total` deletes and that allocate nothing: `eq`, `atom`
and `null` (the Skin's `not`) at their arity, on arguments that leave the store
alone, deliver a value and leave the store alone, so `PrognDropsSilent`
applies to them. The global must still hold the primitive. -/
def QuietCallSilent : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (name : String) (p : Prim) (l : Nat)
    (args : List Term) (vs : List Value),
    (p = .eq ∧ vs.length = 2) ∨ ((p = .atom ∨ p = .null) ∧ vs.length = 1) →
    lookup s ρ (.global name) = .ok (.loc l) s → s.cells l = some (.prim p) →
    evalArgs (fun s u => eval (n + 1) s ρ u) s args = .ok vs s →
    ∃ v, eval (n + 2) s ρ (.app (.var (.global name)) args) = .ok v s

/-- `(progn x)` is `x`, one bound lower. -/
def PrognSingle : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (t : Term),
    eval (n + 2) s ρ (.seq [t]) = eval (n + 1) s ρ t

end Lamedh.Spec
