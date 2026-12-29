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

/-! ## The Lisp passes (`lib/11-optimizer-vau.lisp`) -/

/-! ### Flattening nested `progn` -/

/-- A `progn` inside a `progn` can be spliced into it, at any position: a run
that completes before the rewrite has the same outcome after it. -/
def PrognFlatten : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (pre : List Term) (a : Term) (as post : List Term)
    (r : Outcome),
    r ≠ .outOfFuel →
    eval (n + 2) s ρ (.seq (pre ++ .seq (a :: as) :: post)) = r →
    eval (n + 2) s ρ (.seq (pre ++ a :: as ++ post)) = r

/-! ### Removing a `let` of one binding -/

mutual
  /-- Put `t` for the variable of a `let` of one binding, in a body of
variables, literals, `if`, `atom` and `null`; `none` for any other body.
Every other lexical variable is one frame closer. -/
  def substLet (t : Term) : Term → Option Term
    | .var (.lex 0 0) => some t
    | .var (.lex 0 (_ + 1)) => none
    | .var (.lex (d + 1) i) => some (.var (.lex d i))
    | .var (.global x) => some (.var (.global x))
    | .lit v => some (.lit v)
    | .ite c a b =>
      match substLet t c, substLet t a, substLet t b with
      | some c', some a', some b' => some (.ite c' a' b')
      | _, _, _ => none
    | .prim p args =>
      if p = "ATOM" ∨ p = "NULL" then (substLetList t args).map (.prim p) else none
    | _ => none
  termination_by structural e => e

  def substLetList (t : Term) : List Term → Option (List Term)
    | [] => some []
    | e :: es =>
      match substLet t e, substLetList t es with
      | some e', some es' => some (e' :: es')
      | _, _ => none
end

/-- The `let` rewrites of one binding whose initializer is silent: a literal
or a variable put where the name was, and such an unused binding dropped.
`opt-collapse-single` also moves an initializer that allocates or can signal
to its first use, and unused `cons` or `lambda` initializers are dropped:
neither is covered. The `atom` and `null` of a body here are Core's primitive
nodes, not calls of the globals. If the rewritten body delivers a
value, the `let` delivers the same value and leaves the store of the rewritten
body plus the one frame of the `let`, which nothing refers to unless the value
did before. `t` is any term that delivers `v` and leaves the store alone at
every bound, as a literal or a bound variable does. That the extra frame
cannot be observed is not stated here. -/
def LetOfSilent : Prop :=
  ∀ (n : Nat) (s s₁ : Store) (ρ : Env) (x : String) (t body body' : Term) (v w : Value),
    (∀ k, eval (k + 1) s ρ t = .ok v s) →
    substLet t body = some body' →
    eval n s ρ body' = .ok w s₁ →
    s₁ = s ∧
      eval (n + 1) s ρ (.let_ [(x, t)] body)
        = .ok w (s.alloc (.env [(x, v)] (childOf s ρ))).2

/-! ### The `int64` identities and the rulebook (`lib/24-rules.lisp`) -/

/-- A call of the primitive `p`, held by the global `name`, on two terms that
deliver `u` and `v` and leave the store alone. -/
def TwoCall (n : Nat) (s : Store) (ρ : Env) (name : String) (p : Prim)
    (a b : Term) (u v : Value) : Prop :=
  (∃ l, lookup s ρ (.global name) = .ok (.loc l) s ∧ s.cells l = some (.prim p)) ∧
    eval (n + 1) s ρ a = .ok u s ∧ eval (n + 1) s ρ b = .ok v s

/-- The call of two terms, as the optimizer sees it. -/
def call2 (name : String) (a b : Term) : Term := .app (.var (.global name)) [a, b]

/-- The identities that `opt-int-identity` applies to a parameter declared
`int64`: the call has the integer outcome, with no flag set. The condition
that the operand is an integer cannot come from Core, which has no types. -/
def IntIdentities : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (a b : Term) (x : BitVec 64),
    let is (name : String) (p : Prim) (u v r : BitVec 64) : Prop :=
      TwoCall n s ρ name p a b (.int u) (.int v) →
        eval (n + 2) s ρ (call2 name a b) = .ok (.int r) s
    is "+" .add x 0 x ∧ is "+" .add 0 x x ∧ is "-" .sub x 0 x ∧
      is "*" .mul x 1 x ∧ is "*" .mul 1 x x ∧ is "*" .mul x 0 0 ∧ is "*" .mul 0 x 0 ∧
      is "/" (.k .quotient) x 1 x

/-- The global `name` holds the primitive `p`. -/
def Holds (s : Store) (ρ : Env) (name : String) (p : Prim) : Prop :=
  ∃ l, lookup s ρ (.global name) = .ok (.loc l) s ∧ s.cells l = some (.prim p)

/-- The rules `car-of-cons` and `cdr-of-cons`: the call delivers the field and
leaves the store with one more cell, the cons, which nothing refers to unless
a field did before. Both fields are taken to leave the store alone; the rules
ask that only of the field they drop, so a kept field with an effect is not
covered. The globals must still hold `car`, `cdr` and `cons` once the cons
is allocated. -/
def CarCdrOfCons : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (a b : Term) (u v : Value),
    eval (n + 1) s ρ a = .ok u s → eval (n + 1) s ρ b = .ok v s →
    Holds s ρ "CONS" .cons →
    (Holds s ρ "CAR" .car →
      eval (n + 3) s ρ (.app (.var (.global "CAR")) [call2 "CONS" a b])
        = .ok u (s.alloc (.cons u v)).2) ∧
    (Holds s ρ "CDR" .cdr →
      eval (n + 3) s ρ (.app (.var (.global "CDR")) [call2 "CONS" a b])
        = .ok v (s.alloc (.cons u v)).2)

end Lamedh.Spec
