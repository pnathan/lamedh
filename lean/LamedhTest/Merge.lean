import Lamedh
import LamedhTest.Mono

/-! Proof of `Lamedh.Spec.AllocationNotMerged` (#925). `twoAllocations`
completes with `NIL`; `mergedAllocation`, at every bound at which it
completes, with `T` (by bound monotonicity, T1). `OutcomeEq` relates `NIL`
to nothing but `NIL`, so no bound of the second matches the first. -/
namespace LamedhTest.Merge

open Lamedh
open Lamedh.Spec

/-- The value an outcome delivers, if it delivers one. -/
def okVal : Outcome → Option Value
  | .ok v _ => some v
  | _ => none

theorem twoAllocations_nil : okVal (evalTop 10 twoAllocations) = some .nil := by
  decide

theorem mergedAllocation_t : okVal (evalTop 10 mergedAllocation) = some (.sym "T") := by
  decide

/-- Every completed run of `mergedAllocation` is the run at bound 10. -/
theorem merged_stable (k : Nat) (hk : evalTop k mergedAllocation ≠ .outOfFuel) :
    evalTop k mergedAllocation = evalTop 10 mergedAllocation := by
  have h10 : evalTop 10 mergedAllocation ≠ .outOfFuel := by
    intro h; have := mergedAllocation_t; rw [h] at this; simp [okVal] at this
  unfold evalTop at hk h10 ⊢
  have a := LamedhTest.Mono.evalBoundMonotone k (max k 10) _ _ _ _ rfl hk (Nat.le_max_left _ _)
  have b := LamedhTest.Mono.evalBoundMonotone 10 (max k 10) _ _ _ _ rfl h10 (Nat.le_max_right _ _)
  rw [← a, b]

/-- `OutcomeEq` relates no outcome to `outOfFuel`. -/
theorem not_outOfFuel (ρ : Env) (r : Outcome) : ¬ OutcomeEq ρ r .outOfFuel := by
  cases r <;> simp [OutcomeEq]

/-- `OutcomeEq` relates no delivered `NIL` to a delivered `T`. -/
theorem nil_not_t (ρ : Env) (r₁ r₂ : Outcome) (h₁ : okVal r₁ = some .nil)
    (h₂ : okVal r₂ = some (.sym "T")) : ¬ OutcomeEq ρ r₁ r₂ := by
  intro hr
  cases r₁ with
  | ok v s =>
    cases r₂ with
    | ok w t =>
      have hv : v = .nil := Option.some.inj h₁
      have hw : w = .sym "T" := Option.some.inj h₂
      subst hv; subst hw
      obtain ⟨m, _, hval⟩ := hr
      exact hval
    | err _ _ => exact hr
    | throw _ _ _ => exact hr
    | outOfFuel => exact hr
  | err _ _ => exact absurd h₁ (by simp [okVal])
  | throw _ _ _ => exact absurd h₁ (by simp [okVal])
  | outOfFuel => exact absurd h₁ (by simp [okVal])

theorem allocationNotMerged : AllocationNotMerged := by
  intro ⟨h, _⟩
  have h1 := twoAllocations_nil
  have hne : evalTop 10 twoAllocations ≠ .outOfFuel := by
    intro e; rw [e] at h1; simp [okVal] at h1
  obtain ⟨k, hk⟩ := h 10 hne
  by_cases hko : evalTop k mergedAllocation = .outOfFuel
  · rw [hko] at hk; exact not_outOfFuel _ _ hk
  · have h2 := mergedAllocation_t
    rw [← merged_stable k hko] at h2
    exact nil_not_t _ _ _ h1 h2 hk

end LamedhTest.Merge
