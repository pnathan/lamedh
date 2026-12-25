import Lamedh

/-! Proof of `Lamedh.Spec.EvalBoundMonotone` (T1, #922): the evaluator
bound is monotone. Each helper is shown to extend (`Ext`, `Ext2`): wherever
the evaluator at the smaller bound did not run out, the larger bound gives
the same outcome. -/
namespace LamedhTest.Mono

open Lamedh

/-- `ev'` extends `ev`: agrees wherever `ev` did not run out. -/
def Ext (ev ev' : Store → Term → Outcome) : Prop :=
  ∀ s t, ev s t ≠ .outOfFuel → ev' s t = ev s t

theorem evalArgs_ext {ev ev'} (h : Ext ev ev') :
    ∀ s ts, evalArgs ev s ts ≠ .stop .outOfFuel → evalArgs ev' s ts = evalArgs ev s ts := by
  intro s ts
  induction ts generalizing s with
  | nil => intro _; rfl
  | cons t ts ih =>
    intro hne
    simp only [evalArgs] at hne ⊢
    by_cases hv : ev s t = .outOfFuel
    · rw [hv] at hne; exact absurd rfl hne
    · rw [h s t hv]
      cases hev : ev s t with
      | ok v s₁ =>
        rw [hev] at hne; simp only at hne ⊢
        cases ha : evalArgs ev s₁ ts with
        | ok vs s₂ => rw [ih s₁ (by rw [ha]; simp), ha]
        | stop o => rw [ha] at hne; rw [ih s₁ (by rw [ha]; exact hne), ha]
      | _ => rfl

theorem evalSeq_ext {ev ev'} (h : Ext ev ev') :
    ∀ s ts, evalSeq ev s ts ≠ .outOfFuel → evalSeq ev' s ts = evalSeq ev s ts := by
  intro s ts
  induction ts generalizing s with
  | nil => intro _; rfl
  | cons t ts ih =>
    intro hne
    cases ts with
    | nil => simp only [evalSeq] at hne ⊢; exact h s t hne
    | cons t' ts' =>
      simp only [evalSeq] at hne ⊢
      by_cases hv : ev s t = .outOfFuel
      · rw [hv] at hne; exact absurd rfl hne
      · rw [h s t hv]
        split
        · rename_i v s₁ heq; rw [heq] at hne; exact ih s₁ hne
        · rfl

theorem evalInits_ext {ev ev'} (h : Ext ev ev') (f : Env) :
    ∀ j s bs, evalInits ev f j s bs ≠ .stop .outOfFuel →
      evalInits ev' f j s bs = evalInits ev f j s bs := by
  intro j s bs
  induction bs generalizing j s with
  | nil => intro _; rfl
  | cons b bs ih =>
    obtain ⟨x, t⟩ := b
    intro hne
    simp only [evalInits] at hne ⊢
    by_cases hv : ev s t = .outOfFuel
    · rw [hv] at hne; exact absurd rfl hne
    · rw [h s t hv]
      cases hev : ev s t with
      | ok v s₁ =>
        rw [hev] at hne; simp only at hne ⊢
        cases has : assign s₁ f (.lex 0 j) v with
        | ok _ s₂ => rw [has] at hne; exact ih _ _ hne
        | _ => rfl
      | _ => rfl

theorem mapStore_ne {f : Store → Store} {o : Outcome} (h : mapStore f o ≠ .outOfFuel) :
    o ≠ .outOfFuel := by
  cases o <;> simp_all [mapStore]

theorem leaveFence_ne {b : Budget} {g : Nat} {o : Outcome} (h : leaveFence b g o ≠ .outOfFuel) :
    o ≠ .outOfFuel := by
  cases o <;> simp_all [leaveFence, mapStore]

/-- The environment-open extension relation, for helpers that take `ev = eval n`. -/
def Ext2 (ev ev' : Store → Env → Term → Outcome) : Prop :=
  ∀ s ρ t, ev s ρ t ≠ .outOfFuel → ev' s ρ t = ev s ρ t

theorem evalValue_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (x : Value) (s : Store)
    (hne : evalValue ev ρ x s ≠ .outOfFuel) : evalValue ev' ρ x s = evalValue ev ρ x s := by
  unfold evalValue at hne ⊢
  exact h _ _ _ hne

theorem applyPrim_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (p : Prim) (vs : List Value)
    (s : Store) (hne : applyPrim ev ρ p vs s ≠ .outOfFuel) :
    applyPrim ev' ρ p vs s = applyPrim ev ρ p vs s := by
  cases p <;> try rfl
  -- only `eval` uses `ev`
  simp only [applyPrim] at hne ⊢
  split
  · exact evalValue_ext h _ _ _ hne
  · split
    · rename_i hl; simp only [hl] at hne; exact evalValue_ext h _ _ _ hne
    · rfl
  · rfl

theorem applyPlain_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (fv : Value) (vs : List Value)
    (s : Store) (hne : applyPlain ev ρ fv vs s ≠ .outOfFuel) :
    applyPlain ev' ρ fv vs s = applyPlain ev ρ fv vs s := by
  unfold applyPlain at hne ⊢
  split
  · rename_i l
    simp only at hne
    split
    · rename_i ps r body cenv hc
      rw [hc] at hne; simp only at hne ⊢
      split
      · rename_i bs s₁ hb
        rw [hb] at hne; simp only at hne ⊢
        exact h _ _ _ hne
      · rfl
    · rename_i p hc
      rw [hc] at hne; simp only at hne
      exact applyPrim_ext h _ _ _ _ hne
    · rfl
  · rfl

theorem callOperative_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (o e : String) (body : Term)
    (cenv : Env) (ops : Value) (s : Store)
    (hne : callOperative ev ρ o e body cenv ops s ≠ .outOfFuel) :
    callOperative ev' ρ o e body cenv ops s = callOperative ev ρ o e body cenv ops s := by
  unfold callOperative at hne ⊢
  exact h _ _ _ hne

theorem callWithValues_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (q : Value) (vs : List Value)
    (s : Store) (hne : callWithValues ev ρ q vs s ≠ .outOfFuel) :
    callWithValues ev' ρ q vs s = callWithValues ev ρ q vs s := by
  unfold callWithValues at hne ⊢
  cases hq : operativeOf s q with
  | some p => simp only [hq] at hne ⊢; exact callOperative_ext h _ _ _ _ _ _ _ hne
  | none => rfl

theorem applyFn_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (fv : Value) (vs : List Value)
    (s : Store) (hne : applyFn ev ρ fv vs s ≠ .outOfFuel) :
    applyFn ev' ρ fv vs s = applyFn ev ρ fv vs s := by
  unfold applyFn at hne ⊢
  cases hq : valuesOperative s fv with
  | some p => simp only [hq] at hne ⊢; exact callOperative_ext h _ _ _ _ _ _ _ hne
  | none => simp only [hq] at hne ⊢; exact applyPlain_ext h _ _ _ _ hne

theorem dispatchOn_ext {ev ev'} (h : Ext2 ev ev') (ρ : Env) (fv ops : Value) (s : Store)
    (hne : dispatchOn ev ρ fv ops s ≠ .outOfFuel) :
    dispatchOn ev' ρ fv ops s = dispatchOn ev ρ fv ops s := by
  unfold dispatchOn at hne ⊢
  split
  · rename_i o e body cenv hop
    rw [hop] at hne; simp only at hne
    exact callOperative_ext h _ _ _ _ _ _ _ hne
  · rename_i hop
    rw [hop] at hne; simp only at hne
    split
    · rename_i args heq
      rw [heq] at hne; simp only at hne
      cases hu : isUnwrapped s fv with
      | true =>
        simp only [hu, ↓reduceIte] at hne ⊢
        exact applyFn_ext h _ _ _ _ hne
      | false =>
        simp only [hu, Bool.false_eq_true, ↓reduceIte] at hne ⊢
        have he : Ext (fun s t => ev s ρ t) (fun s t => ev' s ρ t) := fun s t hh => h s ρ t hh
        by_cases ha : evalArgs (fun s t => ev s ρ t) s (args.map (formTerm s (s.nextFree + 1))) = .stop .outOfFuel
        · rw [ha] at hne; exact absurd rfl hne
        · rw [evalArgs_ext he s _ ha]
          cases hargs : evalArgs (fun s t => ev s ρ t) s (args.map (formTerm s (s.nextFree + 1))) with
          | ok vs s₂ =>
            rw [hargs] at hne
            cases hw : wrappedOf s fv with
            | some q => simp only [hw] at hne ⊢; exact callWithValues_ext h _ _ _ _ hne
            | none => simp only [hw] at hne ⊢; exact applyFn_ext h _ _ _ _ hne
          | stop o => rfl
    · rfl

theorem eval_mono : ∀ n m, n ≤ m → ∀ s ρ t,
    eval n s ρ t ≠ .outOfFuel → eval m s ρ t = eval n s ρ t := by
  intro n
  induction n with
  | zero => intro m _ s ρ t h; exact absurd rfl h
  | succ n ih =>
    intro m hm s ρ t hne
    obtain ⟨m, rfl⟩ : ∃ k, m = k + 1 := ⟨m - 1, by omega⟩
    have hnm : n ≤ m := by omega
    have IH : ∀ ρ, Ext (fun s t => eval n s ρ t) (fun s t => eval m s ρ t) :=
      fun ρ s t h => ih m hnm s ρ t h
    have IH2 : Ext2 (fun s ρ t => eval n s ρ t) (fun s ρ t => eval m s ρ t) :=
      fun s ρ t h => ih m hnm s ρ t h
    cases t with
    | var => rfl
    | quote => rfl
    | lambda => rfl
    | ite c a b =>
      simp only [eval] at hne ⊢
      by_cases hc : eval n s ρ c = .outOfFuel
      · rw [hc] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ c hc]
        cases hev : eval n s ρ c with
        | ok v s₁ =>
          rw [hev] at hne
          cases v <;> (simp only at hne ⊢; exact ih m hnm _ _ _ hne)
        | _ => rfl
    | orElse a b =>
      simp only [eval] at hne ⊢
      by_cases ha : eval n s ρ a = .outOfFuel
      · rw [ha] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ a ha]
        cases hev : eval n s ρ a with
        | ok v s₁ =>
          rw [hev] at hne
          cases v <;> (simp only at hne ⊢; try exact ih m hnm _ _ _ hne)
        | _ => rfl
    | step a =>
      simp only [eval] at hne ⊢
      split
      · rename_i hc; rw [hc] at hne; exact ih m hnm _ _ _ hne
      · rfl
    | withFuel a b =>
      simp only [eval] at hne ⊢
      by_cases ha : eval n s ρ a = .outOfFuel
      · rw [ha] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ a ha]
        cases hev : eval n s ρ a with
        | ok v s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          split
          · rename_i hb; rw [hb] at hne; rw [ih m hnm _ _ _ (leaveFence_ne hne)]
          · rfl
        | _ => rfl
    | seq ts =>
      simp only [eval] at hne ⊢
      exact evalSeq_ext (IH ρ) s ts hne
    | set x e =>
      simp only [eval] at hne ⊢
      by_cases hc : eval n s ρ e = .outOfFuel
      · rw [hc] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ e hc]
    | let_ bs body =>
      simp only [eval] at hne ⊢
      by_cases ha : evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) = .stop .outOfFuel
      · rw [ha] at hne; exact absurd rfl hne
      · rw [evalArgs_ext (IH ρ) s _ ha]
        split
        · rename_i vs s₁ heq; rw [heq] at hne; simp only at hne ⊢
          exact ih m hnm _ _ _ hne
        · rfl
    | letrec bs body =>
      simp only [eval] at hne ⊢
      generalize hf : s.alloc _ = p at hne ⊢
      obtain ⟨f, s₁⟩ := p
      simp only at hne ⊢
      by_cases ha : evalInits (fun s t => eval n s f t) f 0 s₁ bs = .stop .outOfFuel
      · rw [ha] at hne; exact absurd rfl hne
      · rw [evalInits_ext (IH f) f 0 s₁ bs ha]
        split
        · rename_i vs s₂ heq; rw [heq] at hne; exact ih m hnm _ _ _ hne
        · rfl
    | prim name args =>
      simp only [eval] at hne ⊢
      split
      · rename_i p hp
        rw [hp] at hne; simp only at hne
        by_cases ha : evalArgs (fun s t => eval n s ρ t) s args = .stop .outOfFuel
        · rw [ha] at hne; exact absurd rfl hne
        · rw [evalArgs_ext (IH ρ) s _ ha]
          cases hargs : evalArgs (fun s t => eval n s ρ t) s args with
          | ok vs s₁ =>
            rw [hargs] at hne; simp only at hne ⊢
            exact applyPrim_ext IH2 _ _ _ _ hne
          | stop o => rfl
      · rfl
    | app f args =>
      simp only [eval] at hne ⊢
      by_cases hf : eval n s ρ f = .outOfFuel
      · rw [hf] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ f hf]
        cases hev : eval n s ρ f with
        | ok fv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          by_cases ha : evalArgs (fun s t => eval n s ρ t) s₁ args = .stop .outOfFuel
          · rw [ha] at hne; exact absurd rfl hne
          · rw [evalArgs_ext (IH ρ) s₁ _ ha]
            cases hargs : evalArgs (fun s t => eval n s ρ t) s₁ args with
            | ok vs s₂ =>
              rw [hargs] at hne; simp only at hne ⊢
              exact applyFn_ext IH2 _ _ _ _ hne
            | stop o => rfl
        | _ => rfl
    | «catch» tag body =>
      simp only [eval] at hne ⊢
      by_cases hc : eval n s ρ tag = .outOfFuel
      · rw [hc] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ tag hc]
        cases hev : eval n s ρ tag with
        | ok tv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          by_cases hb : eval n s₁ ρ body = .outOfFuel
          · rw [hb] at hne; exact absurd rfl hne
          · rw [ih m hnm s₁ ρ body hb]
        | _ => rfl
    | «throw» tag val =>
      simp only [eval] at hne ⊢
      by_cases hc : eval n s ρ tag = .outOfFuel
      · rw [hc] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ tag hc]
        cases hev : eval n s ρ tag with
        | ok tv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          by_cases hb : eval n s₁ ρ val = .outOfFuel
          · rw [hb] at hne; exact absurd rfl hne
          · rw [ih m hnm s₁ ρ val hb]
        | _ => rfl
    | unwindProtect body cleanup =>
      simp only [eval] at hne ⊢
      by_cases hb : eval n s ρ body = .outOfFuel
      · rw [hb] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ body hb]
        cases hev : eval n s ρ body with
        | outOfFuel => rfl
        | _ =>
          rw [hev] at hne; simp only at hne ⊢
          rename_i s₁
          by_cases hcl : eval n s₁ ρ cleanup = .outOfFuel
          · rw [hcl] at hne; exact absurd rfl hne
          · rw [ih m hnm s₁ ρ cleanup hcl]
    | dynbind bs body =>
      simp only [eval] at hne ⊢
      by_cases ha : evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) = .stop .outOfFuel
      · rw [ha] at hne; exact absurd rfl hne
      · rw [evalArgs_ext (IH ρ) s _ ha]
        cases hargs : evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) with
        | ok vs s₁ =>
          rw [hargs] at hne; simp only at hne ⊢
          rw [ih m hnm _ _ _ (mapStore_ne hne)]
        | stop o => rfl
    | handle body cs =>
      simp only [eval] at hne ⊢
      by_cases hb : eval n s ρ body = .outOfFuel
      · rw [hb] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ body hb]
        cases hev : eval n s ρ body with
        | err c s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          cases hh : handlerFor cs with
          | some p =>
            obtain ⟨x, h⟩ := p
            rw [hh] at hne; simp only at hne ⊢
            exact ih m hnm _ _ _ hne
          | none => rfl
        | _ => rfl
    | fence caps body =>
      simp only [eval] at hne ⊢
      rw [ih m hnm _ _ _ (mapStore_ne hne)]
    | vau => rfl
    | lit => rfl
    | opapp f ds =>
      simp only [eval] at hne ⊢
      by_cases hf : eval n s ρ f = .outOfFuel
      · rw [hf] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ f hf]
        cases hev : eval n s ρ f with
        | ok fv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          split
          · rename_i o e body cenv hop
            rw [hop] at hne; simp only at hne
            exact callOperative_ext IH2 _ _ _ _ _ _ _ hne
          · rfl
        | _ => rfl
    | dispatch f ds =>
      simp only [eval] at hne ⊢
      by_cases hf : eval n s ρ f = .outOfFuel
      · rw [hf] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ f hf]
        cases hev : eval n s ρ f with
        | ok fv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          exact dispatchOn_ext IH2 _ _ _ _ hne
        | _ => rfl
    | opappV f ops =>
      simp only [eval] at hne ⊢
      by_cases hf : eval n s ρ f = .outOfFuel
      · rw [hf] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ f hf]
        cases hev : eval n s ρ f with
        | ok fv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          split
          · rename_i o e body cenv hop
            rw [hop] at hne; simp only at hne
            exact callOperative_ext IH2 _ _ _ _ _ _ _ hne
          · rfl
        | _ => rfl
    | dispatchV p f ops =>
      simp only [eval] at hne ⊢
      by_cases hf : eval n s ρ f = .outOfFuel
      · rw [hf] at hne; exact absurd rfl hne
      · rw [ih m hnm s ρ f hf]
        cases hev : eval n s ρ f with
        | ok fv s₁ =>
          rw [hev] at hne; simp only at hne ⊢
          exact dispatchOn_ext IH2 _ _ _ _ hne
        | _ => rfl

theorem eval_mono' (n m : Nat) (s : Store) (ρ : Env) (e : Term) (r : Outcome) :
    eval n s ρ e = r → r ≠ .outOfFuel → n ≤ m → eval m s ρ e = r := by
  intro h hr hnm; subst h; exact eval_mono n m hnm s ρ e hr


/-- `evalTop` is monotone in the bound too (the literal pre-pass does not
depend on it). -/
theorem evalTop_mono (n m : Nat) (t : Term) (h : evalTop n t ≠ .outOfFuel) (hnm : n ≤ m) :
    evalTop m t = evalTop n t := by
  unfold evalTop at *; exact eval_mono n m hnm _ _ _ h

/-- T1 (#922). -/
theorem evalBoundMonotone : Lamedh.Spec.EvalBoundMonotone :=
  fun n m s ρ e r h hr hnm => eval_mono' n m s ρ e r h hr hnm

end LamedhTest.Mono
