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

theorem evalSeq_cons (ev : Store → Term → Outcome) (s : Store) (e : Term) (es : List Term)
    (h : es ≠ []) :
    evalSeq ev s (e :: es) =
      match ev s e with
      | .ok _ s₁ => evalSeq ev s₁ es
      | o => o := by
  cases es with
  | nil => exact absurd rfl h
  | cons _ _ => rfl

/-- A completed `progn` is unchanged under a larger bound. -/
theorem evalSeq_mono (n : Nat) (ρ : Env) (es : List Term) :
    ∀ (s : Store) (r : Outcome), r ≠ .outOfFuel →
      evalSeq (fun s t => eval n s ρ t) s es = r →
      evalSeq (fun s t => eval (n + 1) s ρ t) s es = r := by
  intro s r hr h
  have := LamedhTest.Mono.evalBoundMonotone (n + 1) (n + 2) s ρ (.seq es) r
    (by rw [eval]; exact h) hr (Nat.le_succ _)
  rw [eval] at this
  exact this

theorem evalSeq_flat (n : Nat) (ρ : Env) (a : Term) (as post : List Term) (s : Store)
    (r : Outcome) (hr : r ≠ .outOfFuel)
    (h : evalSeq (fun s t => eval (n + 1) s ρ t) s (.seq (a :: as) :: post) = r) :
    evalSeq (fun s t => eval (n + 1) s ρ t) s (a :: as ++ post) = r := by
  by_cases hp : post = []
  · subst hp
    rw [List.append_nil]
    simp only [evalSeq] at h
    rw [eval] at h
    exact evalSeq_mono n ρ _ _ _ hr h
  rw [evalSeq_cons _ _ _ _ hp, eval] at h
  have go : ∀ (as : List Term) (a : Term) (s : Store),
      (match evalSeq (fun s t => eval n s ρ t) s (a :: as) with
        | .ok _ s₁ => evalSeq (fun s t => eval (n + 1) s ρ t) s₁ post
        | o => o) = r →
      evalSeq (fun s t => eval (n + 1) s ρ t) s (a :: as ++ post) = r := by
    intro as
    induction as with
    | nil =>
      intro a s h
      rw [List.cons_append, List.nil_append, evalSeq_cons _ _ _ _ hp]
      simp only [evalSeq] at h
      cases ha : eval n s ρ a with
      | ok w s₁ =>
        rw [ha] at h
        rw [LamedhTest.Mono.evalBoundMonotone n (n + 1) s ρ a _ ha (by simp) (Nat.le_succ _)]
        exact h
      | err c s₁ =>
        rw [ha] at h
        rw [LamedhTest.Mono.evalBoundMonotone n (n + 1) s ρ a _ ha (by simp) (Nat.le_succ _)]
        exact h
      | throw c d s₁ =>
        rw [ha] at h
        rw [LamedhTest.Mono.evalBoundMonotone n (n + 1) s ρ a _ ha (by simp) (Nat.le_succ _)]
        exact h
      | outOfFuel => rw [ha] at h; exact absurd h.symm hr
    | cons b bs ih =>
      intro a s h
      rw [List.cons_append, evalSeq_cons _ _ _ _ (by simp)]
      rw [evalSeq_cons _ _ _ _ (by simp : (b :: bs) ≠ [])] at h
      cases ha : eval n s ρ a with
      | ok w s₁ =>
        rw [ha] at h
        rw [LamedhTest.Mono.evalBoundMonotone n (n + 1) s ρ a _ ha (by simp) (Nat.le_succ _)]
        exact ih b s₁ h
      | err c s₁ =>
        rw [ha] at h
        rw [LamedhTest.Mono.evalBoundMonotone n (n + 1) s ρ a _ ha (by simp) (Nat.le_succ _)]
        exact h
      | throw c d s₁ =>
        rw [ha] at h
        rw [LamedhTest.Mono.evalBoundMonotone n (n + 1) s ρ a _ ha (by simp) (Nat.le_succ _)]
        exact h
      | outOfFuel => rw [ha] at h; exact absurd h.symm hr
  exact go as a s h

theorem prognFlatten : PrognFlatten := by
  intro n s ρ pre a as post r hr h
  rw [eval] at h ⊢
  rw [List.append_assoc]
  induction pre generalizing s with
  | nil => exact evalSeq_flat n ρ a as post s r hr h
  | cons e pre ih =>
    rw [List.cons_append, evalSeq_cons _ _ _ _ (by simp)] at h ⊢
    cases he : eval (n + 1) s ρ e with
    | ok w s₁ => rw [he] at h; exact ih s₁ h
    | err c s₁ => rw [he] at h; exact h
    | throw c d s₁ => rw [he] at h; exact h
    | outOfFuel => rw [he] at h; exact h

/-! ### `let` -/

/-- A cell of `s` is still there after an allocation. -/
theorem cells_alloc_of_some {s : Store} {c d : Cell} {a : Nat} (h : s.cells a = some d) :
    (s.alloc c).2.cells a = some d := by
  rw [Store.alloc_cells]
  split
  · next he =>
    rw [s.cells_ge (by omega)] at h
    simp at h
  · exact h

theorem frameAt_alloc (s : Store) (c : Cell) :
    ∀ (d : Nat) (ρ g : Env), frameAt s d ρ = some g → frameAt (s.alloc c).2 d ρ = some g := by
  intro d
  induction d with
  | zero =>
    intro ρ g h
    simp only [frameAt] at h ⊢
    split at h
    · next bs l hc => rw [cells_alloc_of_some hc]; exact h
    · simp at h
  | succ d ih =>
    intro ρ g h
    simp only [frameAt] at h ⊢
    split at h
    · next bs p rt hc =>
      rw [cells_alloc_of_some hc]
      exact ih p g h
    · simp at h

theorem isCons_alloc_env (s : Store) (bs : List (String × Value)) (l : Link) (v : Value) :
    isCons (s.alloc (.env bs l)).2 v = isCons s v := by
  cases v with
  | loc a =>
    by_cases h : a = s.nextFree
    · subst h
      simp [isCons, Store.alloc_cells, s.cells_ge (Nat.le_refl _)]
    · simp [isCons, Store.alloc_cells, h]
  | _ => rfl

/-- Reading a variable of `ρ` from the frame of the `let`, one level up. -/
theorem lookup_up (s : Store) (ρ : Env) (bs : List (String × Value)) (d i : Nat) (w : Value)
    (s₁ : Store) (h : lookup s ρ (.lex d i) = .ok w s₁) :
    s₁ = s ∧
      lookup (s.alloc (.env bs (childOf s ρ))).2 (s.alloc (.env bs (childOf s ρ))).1
          (.lex (d + 1) i) = .ok w (s.alloc (.env bs (childOf s ρ))).2 := by
  have hf : (s.alloc (.env bs (childOf s ρ))).2.cells (s.alloc (.env bs (childOf s ρ))).1
      = some (.env bs (childOf s ρ)) := by
    rw [Store.alloc_cells, Store.alloc_fst]; simp
  simp only [lookup] at h ⊢
  split at h
  · next g hg =>
    split at h
    · next cs l hc =>
      split at h
      · next u hu =>
        injection h with h1 h2
        subst h1
        refine ⟨h2.symm, ?_⟩
        have : frameAt (s.alloc (.env bs (childOf s ρ))).2 (d + 1)
            (s.alloc (.env bs (childOf s ρ))).1 = some g := by
          simp only [frameAt, hf]
          exact frameAt_alloc _ _ _ _ _ hg
        simp only [this, cells_alloc_of_some hc, hu]
      · simp [raise] at h
    · simp [raise] at h
  · simp [raise] at h

theorem lookup_global (s : Store) (ρ : Env) (bs : List (String × Value)) (x : String)
    (w : Value) (s₁ : Store) (h : lookup s ρ (.global x) = .ok w s₁) :
    s₁ = s ∧
      lookup (s.alloc (.env bs (childOf s ρ))).2 (s.alloc (.env bs (childOf s ρ))).1
          (.global x) = .ok w (s.alloc (.env bs (childOf s ρ))).2 := by
  have hf : (s.alloc (.env bs (childOf s ρ))).2.cells (s.alloc (.env bs (childOf s ρ))).1
      = some (.env bs (childOf s ρ)) := by
    rw [Store.alloc_cells, Store.alloc_fst]; simp
  simp only [lookup] at h ⊢
  split at h
  · next g hg =>
    split at h
    · next cs l hc =>
      split at h
      · next u hu =>
        injection h with h1 h2
        subst h1
        refine ⟨h2.symm, ?_⟩
        have : rootOf (s.alloc (.env bs (childOf s ρ))).2
            (s.alloc (.env bs (childOf s ρ))).1 = some g := by
          unfold rootOf
          rw [hf]
          simp only [childOf, hg, Option.getD_some]
        simp only [this, cells_alloc_of_some hc, hu]
      · simp [raise] at h
    · simp [raise] at h
  · simp [raise] at h

theorem evalArgs_stop (ev : Store → Term → Outcome) (es : List Term) :
    ∀ (s : Store) (o : Outcome), evalArgs ev s es = .stop o →
      ∀ w s₁, o ≠ .ok w s₁ := by
  induction es with
  | nil => intro s o h; simp [evalArgs] at h
  | cons e es ih =>
    intro s o h w s₁ ho
    subst ho
    simp only [evalArgs] at h
    cases h1 : ev s e with
    | ok u s₂ =>
      simp only [h1] at h
      cases h2 : evalArgs ev s₂ es with
      | ok us s₃ => simp [h2] at h
      | stop o' =>
        simp only [h2, Outcomes.stop.injEq] at h
        exact ih s₂ o' h2 w s₁ h
    | err _ _ => simp [h1] at h
    | throw _ _ _ => simp [h1] at h
    | outOfFuel => simp [h1] at h

/-- A rewritten body reads in the store of the `let` what it read without it. -/
theorem substLet_sim (s : Store) (ρ : Env) (x : String) (t : Term) (v : Value)
    (ht : ∀ k, eval (k + 1) s ρ t = .ok v s) :
    ∀ (n : Nat) (body body' : Term) (w : Value) (s₁ : Store),
      substLet t body = some body' → eval n s ρ body' = .ok w s₁ →
      s₁ = s ∧
        eval n (s.alloc (.env [(x, v)] (childOf s ρ))).2
            (s.alloc (.env [(x, v)] (childOf s ρ))).1 body
          = .ok w (s.alloc (.env [(x, v)] (childOf s ρ))).2 := by
  intro n
  induction n with
  | zero => intro body body' w s₁ _ h; simp [eval] at h
  | succ n ih =>
    have args : ∀ (es es' : List Term) (vs : List Value) (s₁ : Store),
        substLetList t es = some es' →
        evalArgs (fun s u => eval n s ρ u) s es' = .ok vs s₁ →
        s₁ = s ∧
          evalArgs (fun s' u => eval n s' (s.alloc (.env [(x, v)] (childOf s ρ))).1 u)
              (s.alloc (.env [(x, v)] (childOf s ρ))).2 es
            = .ok vs (s.alloc (.env [(x, v)] (childOf s ρ))).2 := by
      intro es
      induction es with
      | nil =>
        intro es' vs s₁ hs h
        simp only [substLetList, Option.some.injEq] at hs
        subst hs
        simp only [evalArgs] at h ⊢
        injection h with h1 h2
        exact ⟨h2.symm, by rw [h1]⟩
      | cons e es ihes =>
        intro es' vs s₁ hs h
        simp only [substLetList] at hs
        split at hs
        · next e' es'' he hes =>
          simp only [Option.some.injEq] at hs
          subst hs
          simp only [evalArgs] at h
          cases h1 : eval n s ρ e' with
          | ok u s₂ =>
            obtain ⟨rfl, hu⟩ := ih e e' u s₂ he h1
            simp only [h1] at h
            cases h2 : evalArgs (fun s u => eval n s ρ u) s₂ es'' with
            | ok us s₃ =>
              obtain ⟨rfl, hus⟩ := ihes es'' us s₃ hes h2
              simp only [h2] at h
              injection h with h3 h4
              refine ⟨h4.symm, ?_⟩
              simp only [evalArgs, hu, hus, h3]
            | stop o => simp [h2] at h
          | err _ _ => simp [h1] at h
          | throw _ _ _ => simp [h1] at h
          | outOfFuel => simp [h1] at h
        · simp at hs
    intro body body' w s₁ hs h
    match body, hs with
    | .var (.lex 0 0), hs =>
      simp only [substLet, Option.some.injEq] at hs
      subst hs
      rw [ht n] at h
      injection h with h1 h2
      refine ⟨h2.symm, ?_⟩
      subst h1
      have hf : (s.alloc (.env [(x, v)] (childOf s ρ))).2.cells
          (s.alloc (.env [(x, v)] (childOf s ρ))).1 = some (.env [(x, v)] (childOf s ρ)) := by
        rw [Store.alloc_cells, Store.alloc_fst]; simp
      simp only [eval, lookup, frameAt, hf, slotGet]
    | .var (.lex 0 (_ + 1)), hs => simp [substLet] at hs
    | .var (.lex (d + 1) i), hs =>
      simp only [substLet, Option.some.injEq] at hs
      subst hs
      rw [eval] at h ⊢
      exact lookup_up s ρ _ d i w s₁ h
    | .var (.global y), hs =>
      simp only [substLet, Option.some.injEq] at hs
      subst hs
      rw [eval] at h ⊢
      exact lookup_global s ρ _ y w s₁ h
    | .var (.dyn _), hs => simp [substLet] at hs
    | .lit u, hs =>
      simp only [substLet, Option.some.injEq] at hs
      subst hs
      rw [eval] at h ⊢
      injection h with h1 h2
      exact ⟨h2.symm, by rw [h1]⟩
    | .ite c a b, hs =>
      simp only [substLet] at hs
      split at hs
      · next c' a' b' hc ha hb =>
        simp only [Option.some.injEq] at hs
        subst hs
        rw [eval] at h ⊢
        cases h1 : eval n s ρ c' with
        | ok cv s₂ =>
          obtain ⟨rfl, hcv⟩ := ih c c' cv s₂ hc h1
          simp only [h1] at h
          simp only [hcv]
          cases cv with
          | nil => exact ih b b' w s₁ hb h
          | _ => exact ih a a' w s₁ ha h
        | err _ _ => simp [h1] at h
        | throw _ _ _ => simp [h1] at h
        | outOfFuel => simp [h1] at h
      · simp at hs
    | .prim p es, hs =>
      simp only [substLet] at hs
      split at hs
      · next hp =>
        obtain ⟨es', hes, rfl⟩ := Option.map_eq_some_iff.mp hs
        rw [eval] at h ⊢
        have hq : Prim.ofName p = some .atom ∨ Prim.ofName p = some .null := by
          rcases hp with rfl | rfl
          · exact .inl (by decide)
          · exact .inr (by decide)
        have both : ∀ q : Prim, q = .atom ∨ q = .null →
            (match evalArgs (fun s u => eval n s ρ u) s es' with
              | .ok vs s₂ => applyPrim (fun s ρ t => eval n s ρ t) ρ q vs s₂
              | .stop o => o) = .ok w s₁ →
            s₁ = s ∧
              (match evalArgs
                  (fun s' u => eval n s' (s.alloc (.env [(x, v)] (childOf s ρ))).1 u)
                  (s.alloc (.env [(x, v)] (childOf s ρ))).2 es with
                | .ok vs s₂ => applyPrim (fun s ρ t => eval n s ρ t)
                    (s.alloc (.env [(x, v)] (childOf s ρ))).1 q vs s₂
                | .stop o => o) = .ok w (s.alloc (.env [(x, v)] (childOf s ρ))).2 := by
          intro q hq h
          cases h2 : evalArgs (fun s u => eval n s ρ u) s es' with
          | stop o =>
            rw [h2] at h
            exact absurd h (evalArgs_stop _ _ _ _ h2 w s₁)
          | ok vs s₂ =>
            obtain ⟨rfl, hvs⟩ := args es es' vs s₂ hes h2
            rw [h2] at h
            rw [hvs]
            rcases hq with rfl | rfl <;>
              rcases vs with _ | ⟨a, _ | ⟨b, bs⟩⟩ <;>
              simp only [applyPrim, Prim.apply] at h ⊢ <;>
              (try (simp [raise] at h; done))
            · injection h with h3 h4
              exact ⟨h4.symm, by rw [isCons_alloc_env, h3]⟩
            · cases a <;> injection h with h3 h4 <;> exact ⟨h4.symm, by rw [← h3]⟩
        rcases hq with hq | hq <;> simp only [hq] at h ⊢
        · exact both _ (.inl rfl) h
        · exact both _ (.inr rfl) h
      · simp at hs

theorem letOfSilent : LetOfSilent := by
  intro n s s₁ ρ x t body body' v w ht hs h
  obtain ⟨h1, h2⟩ := substLet_sim s ρ x t v ht n body body' w s₁ hs h
  refine ⟨h1, ?_⟩
  cases n with
  | zero => simp [eval] at h
  | succ n =>
    rw [eval]
    simp only [List.map_cons, List.map_nil, evalArgs, ht n, List.zip_cons_cons, List.zip_nil_right]
    exact h2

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
    (xs.map Value.int).any isSized = false ∧ (xs.map Value.int).any isFloat = false ∧
      (xs.map Value.int).any isFloat32 = false ∧
      (xs.map Value.int).map uncharacter = xs.map Value.int := by
  induction xs with
  | nil => simp
  | cons x xs ih => simp_all [isSized, isFloat, isFloat32, uncharacter]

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
              simp [KPrim.out, isSized, uncharacter, division, int2, KOut.ofInt, hy', h]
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

theorem twoCall_eval (n : Nat) (s : Store) (ρ : Env) (name : String) (p : Prim) (a b : Term)
    (x y : BitVec 64) (r : Outcome)
    (hp : p = .add ∨ p = .mul ∨ p = .sub ∨ p = .k .quotient)
    (h : TwoCall n s ρ name p a b (.int x) (.int y))
    (ha : Prim.apply p [.int x, .int y] s = r) :
    eval (n + 2) s ρ (call2 name a b) = r := by
  obtain ⟨⟨l, hl, hc⟩, h1, h2⟩ := h
  have hop : eval (n + 1) s ρ (.var (.global name)) = .ok (.loc l) s := by
    simpa [eval] using hl
  have hargs : evalArgs (fun s t => eval (n + 1) s ρ t) s [a, b]
      = .ok [.int x, .int y] s := by
    simp only [evalArgs, h1, h2]
  rw [call2, eval]
  simp only [hop, hargs, applyFn, valuesOperative, operativeOf, underlying, applyPlain, hc]
  rcases hp with rfl | rfl | rfl | rfl <;> exact ha

theorem intIdentities : IntIdentities := by
  intro n s ρ a b x
  have ints : ∀ u v : BitVec 64,
      ([Value.int u, .int v].any isSized) = false ∧ ([Value.int u, .int v].any isFloat) = false ∧
        ([Value.int u, .int v].any isFloat32) = false ∧
        [Value.int u, .int v].map uncharacter = [.int u, .int v] :=
    fun u v => ints_not_float [u, v]
  have noAdd : ∀ u v : BitVec 64, (u = 0 ∨ v = 0) →
      stepOverflows (· + ·) (· + ·) u v = false := by
    intro u v h
    have := u.toInt_lt; have := u.le_toInt; have := v.toInt_lt; have := v.le_toInt
    rcases h with rfl | rfl <;> simp [stepOverflows]
  have z : ∀ u : BitVec 64, 0 + u = u := by intro u; simp
  have zeroAdd : ∀ v : BitVec 64, stepOverflows (· + ·) (· + ·) 0 v = false :=
    fun v => noAdd 0 v (.inl rfl)
  have subZero : ∀ u : BitVec 64, stepOverflows (· - ·) (· - ·) u 0 = false := by
    intro u; simp [stepOverflows]
  have mulZero : ∀ u : BitVec 64, stepOverflows (· * ·) (· * ·) u 0 = false := by
    intro u; simp [stepOverflows]
  have zeroMul : ∀ u : BitVec 64, stepOverflows (· * ·) (· * ·) 0 u = false := by
    intro u; simp [stepOverflows]
  have mulOne : ∀ u : BitVec 64, stepOverflows (· * ·) (· * ·) u 1 = false := by
    intro u; simp [stepOverflows]
  have oneMul : ∀ u : BitVec 64, stepOverflows (· * ·) (· * ·) 1 u = false := by
    intro u; simp [stepOverflows]
  have add : ∀ u v : BitVec 64, (u = 0 ∨ v = 0) →
      Prim.apply .add [.int u, .int v] s = .ok (.int (u + v)) s := by
    intro u v h
    simp only [Prim.apply, arith, ints, Bool.false_eq_true, ite_false, arithFold, zeroAdd,
      z, noAdd u v h]
  have mul : ∀ u v : BitVec 64, stepOverflows (· * ·) (· * ·) u v = false →
      Prim.apply .mul [.int u, .int v] s = .ok (.int (u * v)) s := by
    intro u v h
    have one : (1 : BitVec 64) * u = u := BitVec.one_mul u
    simp only [Prim.apply, arith, ints, Bool.false_eq_true, ite_false, arithFold, oneMul, one, h]
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals intro h
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inl rfl) h ?_
    simpa using add x 0 (.inr rfl)
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inl rfl) h ?_
    simpa using add 0 x (.inl rfl)
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inr (.inr (.inl rfl))) h ?_
    simp only [Prim.apply, arith, ints, Bool.false_eq_true, ite_false, subInts, arithFold,
      subZero]
    rw [show x - 0 = x by simp]
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inr (.inl rfl)) h ?_
    simpa using mul x 1 (mulOne x)
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inr (.inl rfl)) h ?_
    simpa using mul 1 x (oneMul x)
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inr (.inl rfl)) h ?_
    simpa using mul x 0 (mulZero x)
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inr (.inl rfl)) h ?_
    simpa using mul 0 x (zeroMul x)
  · refine twoCall_eval _ _ _ _ _ _ _ _ _ _ (.inr (.inr (.inr rfl))) h ?_
    have hfit : (BitVec.ofInt 64 (x.toInt.tdiv (1 : BitVec 64).toInt)).toInt
        = x.toInt.tdiv (1 : BitVec 64).toInt := by
      have : (1 : BitVec 64).toInt = 1 := by decide
      rw [this, Int.tdiv_one, BitVec.ofInt_toInt]
    have hq : BitVec.ofInt 64 (x.toInt.tdiv (1 : BitVec 64).toInt) = x := by
      have : (1 : BitVec 64).toInt = 1 := by decide
      rw [this, Int.tdiv_one, BitVec.ofInt_toInt]
    have hout : KPrim.out .quotient [.int x, .int 1] s = .val (.int x) := by
      have h1 : ¬((1 : BitVec 64) = 0) := by decide
      simp only [KPrim.out, ints, Bool.false_eq_true, division, int2, h1, ite_false, KOut.ofInt]
      rw [ite_eq_left hfit, hq]
    simp only [Prim.apply, KPrim.apply, hout, KOut.run]

/-- A call of a global that holds a primitive applies it to its arguments. -/
theorem app_prim (n : Nat) (s s₁ : Store) (ρ : Env) (name : String) (p : Prim)
    (args : List Term) (vs : List Value) (h : Holds s ρ name p)
    (ha : evalArgs (fun s t => eval (n + 1) s ρ t) s args = .ok vs s₁)
    (hk : ∀ l, s.cells l = some (.prim p) → s₁.cells l = some (.prim p))  :
    eval (n + 2) s ρ (.app (.var (.global name)) args)
      = applyPrim (fun s ρ t => eval (n + 1) s ρ t) ρ p vs s₁ := by
  obtain ⟨l, hl, hc⟩ := h
  have hop : eval (n + 1) s ρ (.var (.global name)) = .ok (.loc l) s := by
    simpa [eval] using hl
  rw [eval]
  simp only [hop, ha, applyFn, valuesOperative, operativeOf, underlying, applyPlain, hk l hc]

theorem carCdrOfCons : CarCdrOfCons := by
  intro n s ρ a b u v ha hb hcons
  have inner : eval (n + 2) s ρ (call2 "CONS" a b)
      = .ok (.loc s.nextFree) (s.alloc (.cons u v)).2 := by
    have hargs : evalArgs (fun s t => eval (n + 1) s ρ t) s [a, b] = .ok [u, v] s := by
      simp only [evalArgs, ha, hb]
    rw [call2, app_prim n s s ρ "CONS" .cons _ _ hcons hargs (fun _ h => h)]
    simp only [applyPrim, Prim.apply, Store.alloc_fst]
  have hcell : (s.alloc (.cons u v)).2.cells s.nextFree = some (.cons u v) := by
    rw [Store.alloc_cells]; simp
  have hargs : evalArgs (fun s t => eval (n + 2) s ρ t) s [call2 "CONS" a b]
      = .ok [.loc s.nextFree] (s.alloc (.cons u v)).2 := by
    simp only [evalArgs, inner]
  constructor
  · intro h
    rw [app_prim (n + 1) s _ ρ "CAR" .car _ _ h hargs
      (fun _ hc => cells_alloc_of_some hc)]
    simp only [applyPrim, Prim.apply, carCdr, hcell]
  · intro h
    rw [app_prim (n + 1) s _ ρ "CDR" .cdr _ _ h hargs
      (fun _ hc => cells_alloc_of_some hc)]
    simp only [applyPrim, Prim.apply, carCdr, hcell]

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
