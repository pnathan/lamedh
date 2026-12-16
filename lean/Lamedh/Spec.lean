import Lamedh.Eval

/-!
# Theorem statements

Each required theorem is stated here as a `def NAME : Prop`, and listed in
`lean/theorems.txt` with the name of the theorem that proves it. The audit
(`lean/scripts/Audit.lean`) checks that the proof's type is exactly the
statement, so a proof cannot pass by weakening the statement.

This directory is a guarded path: statements are written or changed only
with a maintainer's `guard-change` label. Proofs live elsewhere.

The evaluator's `Nat` argument is Lean's totality measure (an evaluation
depth bound), not Lamedh's `with-fuel` budget (D11, #809).
-/
namespace Lamedh.Spec

open Lamedh

/-- T1 (#922): the evaluator bound is monotone. A result reached at bound
`n` that is not `outOfFuel` is reached unchanged at every larger bound.
Determinism is immediate (`eval` is a function); with this, every
completed result is independent of the bound. -/
def EvalBoundMonotone : Prop :=
  ∀ (n m : Nat) (s : Store) (ρ : Env) (e : Term) (r : Outcome),
    eval n s ρ e = r → r ≠ .outOfFuel → n ≤ m → eval m s ρ e = r

/-- T2 (#923): `let` is parallel. Applying a literal `lambda` (no rest
parameter) to as many operands as it has parameters is the parallel `let`
of those parameters over the operands, in the store after the closure
`app` allocates for the operator (the only observable difference: `app`
evaluates its operator first). The bound does not shift: operator,
operands and body are all evaluated at the same `n`. Stated here; its
proof is listed in `theorems.txt` when it lands. -/
def LetIsParallel : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (xs : List String) (es : List Term) (b : Term),
    xs.length = es.length →
    eval n s ρ (.app (.lambda xs none b) es) =
      eval n (s.alloc (.closure xs none b ρ)).2 ρ (.let_ (xs.zip es) b)

end Lamedh.Spec
