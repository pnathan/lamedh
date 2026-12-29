import Lamedh
import Lamedh.Spec.Rewrite
import LamedhTest.Merge
import LamedhTest.Observe

/-! Proofs of `Lamedh.Spec.Rewrite`. -/
namespace LamedhTest.Rewrite

open Lamedh
open Lamedh.Spec
open LamedhTest.Merge

theorem OutcomeEqInt_aux {ρ : Env} {x : BitVec 64} {w : Value} {s t : Store}
    (h : OutcomeEq ρ (.ok (.int x) s) (.ok w t)) : w = .int x :=
  LamedhTest.Observe.outcomeEqInt ρ x w s t h

theorem prognSingle : PrognSingle := by
  intro n s ρ t
  simp [eval, evalSeq]

theorem evalSeq_drop (ev : Store → Term → Outcome) (t t' : Term) (rest : List Term) :
    ∀ (pre : List Term) (s : Store),
      (∀ vs s₁, evalArgs ev s pre = .ok vs s₁ → ∃ v, ev s₁ t = .ok v s₁) →
      evalSeq ev s (pre ++ t :: t' :: rest) = evalSeq ev s (pre ++ t' :: rest) := by
  intro pre
  induction pre with
  | nil =>
    intro s h
    obtain ⟨v, hv⟩ := h [] s rfl
    simp only [List.nil_append, evalSeq, hv]
  | cons a pre ih =>
    intro s h
    have split : ∀ (x y : Term) (ys : List Term),
        evalSeq ev s (a :: (pre ++ x :: y :: ys)) =
          match ev s a with
          | .ok _ s₁ => evalSeq ev s₁ (pre ++ x :: y :: ys)
          | o => o := by
      intro x y ys
      cases pre <;> rfl
    have split' : ∀ (x : Term) (ys : List Term),
        evalSeq ev s (a :: (pre ++ x :: ys)) =
          match ev s a with
          | .ok _ s₁ => evalSeq ev s₁ (pre ++ x :: ys)
          | o => o := by
      intro x ys
      cases pre <;> rfl
    rw [List.cons_append, List.cons_append, split, split']
    cases ha : ev s a with
    | ok w s₁ =>
      refine ih s₁ (fun vs s₂ hp => ?_)
      exact h (w :: vs) s₂ (by simp only [evalArgs, ha, hp])
    | err _ _ => rfl
    | throw _ _ _ => rfl
    | outOfFuel => rfl

theorem prognDropsSilent : PrognDropsSilent := by
  intro n s ρ pre t t' rest h
  rw [eval, eval]
  exact evalSeq_drop _ t t' rest pre s h

theorem quietCallSilent : QuietCallSilent := by
  intro n s ρ name p l args vs hp hl hc ha
  have hop : eval (n + 1) s ρ (.var (.global name)) = .ok (.loc l) s := by
    simpa [eval] using hl
  have key : eval (n + 2) s ρ (.app (.var (.global name)) args)
      = applyPrim (fun s ρ t => eval (n + 1) s ρ t) ρ p vs s := by
    rw [eval]
    simp only [hop, ha, applyFn, valuesOperative, operativeOf, underlying, applyPlain, hc]
  rw [key]
  rcases hp with ⟨rfl, hlen⟩ | ⟨rfl | rfl, hlen⟩
  · match vs, hlen with
    | [a, b], _ => exact ⟨_, rfl⟩
  · match vs, hlen with
    | [a], _ => exact ⟨_, rfl⟩
  · match vs, hlen with
    | [a], _ => cases a <;> exact ⟨_, rfl⟩

theorem ifKnownCondition : IfKnownCondition := by
  intro n s ρ c a b v h
  rw [eval]
  simp only [h]
  cases v <;> simp

/-- Quoted integers evaluate to themselves and leave the store alone. -/
theorem evalArgs_ints (n : Nat) (s : Store) (ρ : Env) (xs : List (BitVec 64)) :
    evalArgs (fun s t => eval (n + 1) s ρ t) s
        (xs.map fun x => .quote (.int x.toInt))
      = .ok (xs.map Value.int) s := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    have hx : eval (n + 1) s ρ (.quote (.int x.toInt)) = .ok (.int x) s := by
      simp [eval, quoteDatum, BitVec.ofInt_toInt]
    simp only [List.map_cons, evalArgs, hx, ih]

theorem arithFold_checked (name : String) (op : BitVec 64 → BitVec 64 → BitVec 64)
    (exact : Int → Int → Int) (s : Store) (c : BitVec 64) :
    ∀ (xs : List (BitVec 64)) (acc : BitVec 64), checkedFold op exact acc xs = some c →
      arithFold name op exact acc (xs.map Value.int) s = .ok (.int c) s := by
  intro xs
  induction xs with
  | nil => intro acc h; simp [checkedFold] at h; simp [arithFold, h]
  | cons x xs ih =>
    intro acc h
    simp only [checkedFold] at h
    split at h
    · simp at h
    · next hno => simp [arithFold, hno, ih _ h]

theorem ints_not_float (xs : List (BitVec 64)) :
    (xs.map Value.int).any isFloat = false ∧ (xs.map Value.int).any isFloat32 = false ∧
      (xs.map Value.int).map uncharacter = xs.map Value.int := by
  induction xs with
  | nil => simp
  | cons x xs ih => simp_all [isFloat, isFloat32, uncharacter]

/-- The primitive gives the folded value without touching the store. -/
theorem apply_folded (name : String) (p : Prim) (xs : List (BitVec 64)) (c : BitVec 64)
    (s : Store) (hp : Prim.ofName name = some p) (h : foldOf name xs = some c) :
    Prim.apply p (xs.map Value.int) s = .ok (.int c) s ∧
      (p = .add ∨ p = .mul ∨ p = .sub ∨ p = .k .quotient) := by
  have hf := ints_not_float xs
  cases xs with
  | nil => simp [foldOf] at h
  | cons x rest =>
    by_cases h1 : name = "+"
    · subst h1
      have : p = .add := by simpa [Prim.ofName] using hp.symm
      subst this
      refine ⟨?_, .inl rfl⟩
      simp only [Prim.apply, arith, hf]
      exact arithFold_checked _ _ _ _ _ _ _ h
    by_cases h2 : name = "*"
    · subst h2
      have : p = .mul := by simpa [Prim.ofName] using hp.symm
      subst this
      refine ⟨?_, .inr (.inl rfl)⟩
      simp only [Prim.apply, arith, hf]
      exact arithFold_checked _ _ _ _ _ _ _ h
    by_cases h3 : name = "-"
    · subst h3
      have : p = .sub := by simpa [Prim.ofName] using hp.symm
      subst this
      refine ⟨?_, .inr (.inr (.inl rfl))⟩
      simp only [Prim.apply, arith, hf]
      cases rest with
      | nil =>
        change (if stepOverflows (· - ·) (· - ·) 0 x then none else some (0 - x)) = some c at h
        split at h
        · simp at h
        · next hno =>
          have h0 : stepOverflows (· - ·) (· - ·) 0 x = false := by simpa using hno
          simp only [Option.some.injEq] at h
          simp only [List.map_cons, List.map_nil, subInts, h0, h]
          simp
      | cons y ys =>
        simp only [List.map_cons, subInts]
        exact arithFold_checked _ _ _ _ _ (y :: ys) _ h
    by_cases h4 : name = "/"
    · subst h4
      have : p = .k .quotient := by simpa [Prim.ofName, KPrim.ofName] using hp.symm
      subst this
      refine ⟨?_, .inr (.inr (.inr rfl))⟩
      match rest, h with
      | [], h => simp [foldOf] at h
      | [y], h =>
        change (if y = 0 then none else
          if (BitVec.ofInt 64 (x.toInt.tdiv y.toInt)).toInt = x.toInt.tdiv y.toInt
          then some (BitVec.ofInt 64 (x.toInt.tdiv y.toInt)) else none) = some c at h
        split at h
        · simp at h
        · next hy =>
          split at h
          · next hfit =>
            simp only [Option.some.injEq] at h
            have hout : KPrim.out .quotient [.int x, .int y] s = .val (.int c) := by
              have hy' : y ≠ 0#64 := hy
              simp [KPrim.out, uncharacter, division, int2, KOut.ofInt, hy', h]
              rw [← h]; exact hfit
            simp only [Prim.apply, KPrim.apply, List.map_cons, List.map_nil, hout, KOut.run]
          · simp at h
      | _ :: _ :: _, h => simp [foldOf] at h
    · exfalso
      unfold foldOf at h
      split at h <;> simp_all

theorem foldArithmetic : FoldArithmetic := by
  intro n s ρ name p l xs c hp h hl hc
  obtain ⟨happ, hcases⟩ := apply_folded name p xs c s hp h
  have hop : eval (n + 1) s ρ (.var (.global name)) = .ok (.loc l) s := by
    simpa [eval] using hl
  have hq : eval (n + 2) s ρ (.quote (.int c.toInt)) = .ok (.int c) s := by
    simp [eval, quoteDatum, BitVec.ofInt_toInt]
  rw [hq, eval]
  simp only [hop, evalArgs_ints]
  simp only [applyFn, valuesOperative, operativeOf, underlying, applyPlain, hc]
  rcases hcases with rfl | rfl | rfl | rfl <;> exact happ

theorem redefined_is_six : okVal (evalTop 10 redefinedCall) = some (.int 6) := by
  decide

theorem folded_is_five : okVal (evalTop 10 redefinedCallFolded) = some (.int 5) := by
  decide

theorem folded_stable (k : Nat) (hk : evalTop k redefinedCallFolded ≠ .outOfFuel) :
    evalTop k redefinedCallFolded = evalTop 10 redefinedCallFolded := by
  have h10 : evalTop 10 redefinedCallFolded ≠ .outOfFuel := by
    intro h; have := folded_is_five; rw [h] at this; simp [okVal] at this
  unfold evalTop at hk h10 ⊢
  have a := LamedhTest.Mono.evalBoundMonotone k (max k 10) _ _ _ _ rfl hk (Nat.le_max_left _ _)
  have b := LamedhTest.Mono.evalBoundMonotone 10 (max k 10) _ _ _ _ rfl h10 (Nat.le_max_right _ _)
  rw [← a, b]

/-- `OutcomeEq` relates no delivered 6 to a delivered 5. -/
theorem six_not_five (ρ : Env) (r₁ r₂ : Outcome) (h₁ : okVal r₁ = some (.int 6))
    (h₂ : okVal r₂ = some (.int 5)) : ¬ OutcomeEq ρ r₁ r₂ := by
  intro hr
  cases r₁ with
  | ok v s =>
    cases r₂ with
    | ok w t =>
      have hv : v = .int 6 := Option.some.inj h₁
      have hw : w = .int 5 := Option.some.inj h₂
      subst hv; subst hw
      exact absurd (OutcomeEqInt_aux hr) (by decide)
    | err _ _ => exact absurd h₂ (by simp [okVal])
    | throw _ _ _ => exact absurd h₂ (by simp [okVal])
    | outOfFuel => exact absurd h₂ (by simp [okVal])
  | err _ _ => exact absurd h₁ (by simp [okVal])
  | throw _ _ _ => exact absurd h₁ (by simp [okVal])
  | outOfFuel => exact absurd h₁ (by simp [okVal])

theorem foldNeedsPrimitive : FoldNeedsPrimitive := by
  intro ⟨h, _⟩
  have h6 := redefined_is_six
  have hne : evalTop 10 redefinedCall ≠ .outOfFuel := by
    intro e; rw [e] at h6; simp [okVal] at h6
  obtain ⟨k, hk⟩ := h 10 hne
  by_cases hko : evalTop k redefinedCallFolded = .outOfFuel
  · rw [hko] at hk; exact not_outOfFuel _ _ hk
  · have h5 := folded_is_five
    rw [← folded_stable k hko] at h5
    exact six_not_five _ _ _ h6 h5 hk

/-! The condition of `foldArithmetic` holds in the initial world, so the
theorem is not empty there. -/

example : (match lookup World.init.1 World.init.2 (.global "+") with
    | .ok (.loc l) _ => (World.init.1.cells l matches some (.prim .add))
    | _ => false) = true := by
  decide

example : okVal (evalTop 3 (.app (.var (.global "/")) [.quote (.int (-7)), .quote (.int 2)]))
    = some (.int (-3)) := by
  decide

end LamedhTest.Rewrite
