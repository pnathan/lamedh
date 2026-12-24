import Lamedh.CEK
import Lamedh.Eval
import Lamedh.Observe
import Lamedh.Wrap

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

/-! ### `wrap` and `unwrap` (D10, #776)

Over `Lamedh.Wrap`, the specified semantics under Paul's decisions of
2026-12-17: `wrap` and `unwrap` are inverse on the values they accept, and
a bare operative applied to evaluated values is not an error (`applyW`
stands for `apply`, `funcall` and `mapcar` alike). `WrappedApplyIsOperativeApply`, `ApplyIsEvalUnwrap` and
`WrappedDispatchEvaluates` read the operative again after `wrap` allocates
and so assume `s.Wf` (no cell at or above `nextFree`, true of every store
built by `Store.alloc` from `Store.empty`); without it an allocation could
overwrite the operative. The inverse laws cover a plain operative and a
plain closure or primitive. They do not cover `wrap` of an unwrapped value
followed by `unwrap`, or the converse: each returns a fresh cell, equal in
behavior but not `eq`. None of the statements has a proof yet (#924), so
none is in `theorems.txt`. Decision 1 (final, 2026-12-18): `wrapValue`
takes an `EnvView`; `ignore`, the default, admits only an operative whose
environment parameter is `ignoreName`, and `read` admits any. The laws
below hold for every view: each is hypothetical in a successful `wrapValue`,
so the view restricts which operatives they cover and changes none of them.
The last four statements state the condition itself. -/

/-- T3 (#924), law 1: `unwrap` undoes `wrap`. For an operative `v` that
`wrap` accepts, `(unwrap (wrap v))` is `v` itself (hence `eq` to it) and
allocates nothing. -/
def UnwrapWrap : Prop :=
  ∀ (s : Store) (view : EnvView) (v w : Value) (s₁ : Store),
    (operativeOf s v).isSome → wrapValue s view v = some (w, s₁) →
      ∃ s₂, unwrapValue s₁ w = some (v, s₂) ∧ s₂ = s₁

/-- T3 (#924), law 2: `wrap` undoes `unwrap`. For a closure or primitive
`f`, `(wrap (unwrap f))` is `f` itself and allocates nothing. -/
def WrapUnwrap : Prop :=
  ∀ (s : Store) (view : EnvView) (f u : Value) (s₁ : Store),
    isLambdaValue s f = true → unwrapValue s f = some (u, s₁) →
      ∃ s₂, wrapValue s₁ view u = some (f, s₂) ∧ s₂ = s₁

/-- T3 (#924), decision 2: a bare operative applied to evaluated values
`vs` is called, not rejected. It receives the values as one fresh operand
list and the caller's environment `ρ`, as `callOperative` does for an
unevaluated call. -/
def BareOperativeApplies : Prop :=
  ∀ (ev : Store → Env → Term → Outcome) (ρ : Env) (fv : Value) (vs : List Value) (s : Store)
    (o e : String) (body : Term) (cenv : Env),
    operativeOf s fv = some (o, e, body, cenv) →
      applyW ev ρ fv vs s =
        callOperative ev ρ o e body cenv (allocList s vs).1 (allocList s vs).2

/-- T3 (#924), coherence: a wrapped operative applied to values behaves as
the operative applied to them. `apply`, `funcall` and `mapcar` agree on
both. -/
def WrappedApplyIsOperativeApply : Prop :=
  ∀ (ev : Store → Env → Term → Outcome) (ρ : Env) (view : EnvView) (q w : Value)
    (vs : List Value) (s s₁ : Store),
    s.Wf → (operativeOf s q).isSome → wrapValue s view q = some (w, s₁) →
      applyW ev ρ w vs s₁ = applyW ev ρ q vs s₁

/-- T3 (#924), the Kernel equation: `(apply f args)` is
`(eval (cons (unwrap f) args) e)`. For a wrapped operative `f` and values
`vs` (an operand list `ops` of the same elements, allocated after the
unwrap), evaluating the call form of `(unwrap f)` with operands `ops` is
applying `f` to `vs`. -/
def ApplyIsEvalUnwrap : Prop :=
  ∀ (ev : Store → Env → Term → Outcome) (ρ : Env) (view : EnvView) (q f u : Value)
    (vs : List Value) (s s₁ : Store),
    s.Wf → (operativeOf s q).isSome → wrapValue s view q = some (f, s₁) →
    unwrapValue s₁ f = some (u, s₁) →
      dispatchW ev ρ u (allocList s₁ vs).1 (allocList s₁ vs).2 = applyW ev ρ f vs s₁

/-- T3 (#924): what makes a wrap differ from its operative. Called with
operands `ops` that form a proper list, a wrapped operative evaluates them
left to right, each as the form it is, and then calls the operative with
the values as its operand list. -/
def WrappedDispatchEvaluates : Prop :=
  ∀ (ev : Store → Env → Term → Outcome) (ρ : Env) (view : EnvView) (q f : Value)
    (ops : Value) (args : List Value) (s s₁ : Store),
    s.Wf → (operativeOf s q).isSome → wrapValue s view q = some (f, s₁) →
    properList s₁ ops = some args →
      dispatchW ev ρ f ops s₁ =
        match evalArgs (fun s t => ev s ρ t) s₁
            (args.map (formTerm s₁ (s₁.nextFree + 1))) with
        | .ok vs s₂ => callWithValues ev ρ q vs s₂
        | .stop o => o

/-- T3 (#924), decision 1: under the default view, an operative whose
environment parameter is `ignoreName` is wrapped. -/
def WrapIgnoreAdmits : Prop :=
  ∀ (s : Store) (v : Value) (o : String) (body : Term) (cenv : Env),
    operativeOf s v = some (o, ignoreName, body, cenv) →
      ∃ w s₁, wrapValue s .ignore v = some (w, s₁)

/-- T3 (#924), decision 1: under the default view, an operative whose
environment parameter is any other name is refused. -/
def WrapIgnoreRefuses : Prop :=
  ∀ (s : Store) (v : Value) (o e : String) (body : Term) (cenv : Env),
    operativeOf s v = some (o, e, body, cenv) → e ≠ ignoreName →
      wrapValue s .ignore v = none

/-- T3 (#924), decision 1: the explicit `:read` view wraps every operative. -/
def WrapReadAdmits : Prop :=
  ∀ (s : Store) (v : Value),
    (operativeOf s v).isSome → ∃ w s₁, wrapValue s .read v = some (w, s₁)

/-- T3 (#924), decision 1: `:read` only widens. Whatever the default view
wraps, `:read` wraps the same way (same applicative, same store). -/
def WrapReadWidens : Prop :=
  ∀ (s : Store) (v w : Value) (s₁ : Store),
    wrapValue s .ignore v = some (w, s₁) → wrapValue s .read v = some (w, s₁)

/-! ### The observational relation (#813, `Lamedh.Observe`)

`OutcomeEq` relates two completed outcomes that no program can tell apart:
the same kind of outcome, values and reachable cells that correspond under
one bijection of locations (so `equal` and the `eq` relation agree), and
the same flags. `ProgEquiv` lifts it to closed programs. -/

/-- T4 (#813): `OutcomeEq` is reflexive on completed outcomes. -/
def OutcomeEqRefl : Prop :=
  ∀ (ρ : Env) (r : Outcome), r ≠ .outOfFuel → OutcomeEq ρ r r

/-- T4 (#813): `ProgEquiv` is reflexive. -/
def ProgEquivRefl : Prop := ∀ t : Term, ProgEquiv t t

/-- T4 (#813): the condition flags are observable. Two values delivered
with `OutcomeEq` leave the same flags set. -/
def OutcomeEqFlags : Prop :=
  ∀ (ρ : Env) (v w : Value) (s t : Store),
    OutcomeEq ρ (.ok v s) (.ok w t) → ∀ f, f ∈ s.flags ↔ f ∈ t.flags

/-- T4 (#813): an integer result is observed exactly. -/
def OutcomeEqInt : Prop :=
  ∀ (ρ : Env) (x : BitVec 64) (w : Value) (s t : Store),
    OutcomeEq ρ (.ok (.int x) s) (.ok w t) → w = .int x

/-- T4 (#813): outcomes of different kinds are never related: a value is not
a signalled condition. -/
def OutcomeEqKind : Prop :=
  ∀ (ρ : Env) (v w : Value) (s t : Store), ¬ OutcomeEq ρ (.ok v s) (.err w t)

/-- T4 (#813): `eq` agrees. If two delivered locations are conses, the
sharing of their fields is the same in both runs: the car and the cdr are
the same object in one exactly when they are in the other. -/
def OutcomeEqEq : Prop :=
  ∀ (ρ : Env) (a a' x y x' y' : Nat) (s t : Store),
    OutcomeEq ρ (.ok (.loc a) s) (.ok (.loc a') t) →
    s.cells a = some (.cons (.loc x) (.loc y)) →
    t.cells a' = some (.cons (.loc x') (.loc y')) →
    (x = y ↔ x' = y')

/-! ### Allocation may not be merged (#925)

Decision of 2026-12-18 on #925: the theorem "allocation may be deleted, not
merged" is split. The non-merge half is a counterexample on two closed
terms and needs only pointer `eq` (#808 decision 1). The deletion half waits
for the optimizer to run on Core. -/

/-- The term `(let ((a (cons 1 2)) (b (cons 1 2))) (eq a b))`: two
allocations, compared by `eq`. -/
def twoAllocations : Term :=
  .let_ [("A", .prim "CONS" [.quote (.int 1), .quote (.int 2)]),
         ("B", .prim "CONS" [.quote (.int 1), .quote (.int 2)])]
    (.prim "EQ" [.var (.lex 0 0), .var (.lex 0 1)])

/-- The term `(let ((a (cons 1 2))) (let ((b a)) (eq a b)))`: the two
allocations of `twoAllocations` merged into one. -/
def mergedAllocation : Term :=
  .let_ [("A", .prim "CONS" [.quote (.int 1), .quote (.int 2)])]
    (.let_ [("B", .var (.lex 0 0))]
      (.prim "EQ" [.var (.lex 1 0), .var (.lex 0 0)]))

/-- #925: allocation may not be merged. A rewrite that merges two
allocations of equal conses is observable: `twoAllocations` and
`mergedAllocation` are not `ProgEquiv`. -/
def AllocationNotMerged : Prop := ¬ ProgEquiv twoAllocations mergedAllocation

/-! ### Tail positions do not consume depth (#925)

`eval` spends its bound on tail positions too, so the theorem is about the
machine of `Lamedh.CEK`, whose continuation is a value. The first three
statements say that the machine is `eval`: from a closed store
(`Config.Ok`, true of every loaded program in `World.init`) it finishes with
an outcome exactly when `eval` has that outcome at some bound. The fourth is
the theorem (the form of Clinger, "Proper tail recursion and space
efficiency", PLDI 1998). -/

/-- #925: what `eval` computes within some bound, the machine computes. -/
def MachineComplete : Prop :=
  ∀ (n : Nat) (s : Store) (ρ : Env) (e : Term) (r : Outcome),
    Config.Ok ⟨e, ρ, s⟩ → eval n s ρ e = r → r ≠ .outOfFuel →
      ∃ i, steps i (.eval ⟨e, ρ, s⟩ []) = .ret r []

/-- #925: what the machine computes in `i` steps, `eval` computes within
the bound `i`. With `MachineComplete`, the machine runs forever exactly when
`eval` runs out at every bound. -/
def MachineSound : Prop :=
  ∀ (i : Nat) (s : Store) (ρ : Env) (e : Term) (r : Outcome),
    Config.Ok ⟨e, ρ, s⟩ → steps i (.eval ⟨e, ρ, s⟩ []) = .ret r [] → eval i s ρ e = r

/-- #925: the machine and `evalTop` give every closed program the same
outcomes. -/
def MachineTop : Prop :=
  ∀ (t : Term) (r : Outcome), r ≠ .outOfFuel →
    ((∃ n, evalTop n t = r) ↔ ∃ i, steps i (startTop t) = .ret r [])

/-- #925: tail positions do not consume depth. If evaluating `a` comes to
`b` through tail positions and tail calls only (`TailChain`), the machine
goes from `a` under any continuation `K` to `b` under a continuation that
has the same frames below a restore frame on top, and is larger by at most
one restore frame and one save for each dynamic cell of `D`, the cells the
chain may bind. If the chain binds none, the continuation is `K` itself. The
bound does not mention the length of the chain, so a loop made of tail calls
runs in a continuation of bounded size, through `dynbind` too. The bound is
on the continuation at `b`, not on its peak while an operand of the chain is
evaluated: an operand is not a tail position. -/
def TailChainBounded : Prop :=
  ∀ (D : List (Env × String)) (a b : Config) (K : Kont), a.Ok → TailChain D a b →
    ∃ i K', steps i (.eval a K) = .eval b K' ∧ Kont.base K' = Kont.base K ∧
      Kont.size K' ≤ Kont.size K + D.length + 1 ∧ (D = [] → K' = K)

end Lamedh.Spec
