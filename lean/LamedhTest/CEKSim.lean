import LamedhTest.CEK

/-!
# The machine and `eval` agree (#925)

`sim`: by induction on the bound, `eval n` and the machine compute the same
outcome from a closed store, under every continuation. An evaluation that
completes under `K` arrives at `settle r K`, where a restore frame on top of
`K` has already been absorbed; that is what lets restore frames merge.
-/
namespace LamedhTest.CEK

open Lamedh

/-! ## Runs of the machine -/

/-- The machine comes from `S` to `T`. -/
def Reach (S T : State) : Prop := ∃ i, steps i S = T

theorem steps_add (i j : Nat) (S : State) : steps (i + j) S = steps j (steps i S) := by
  induction i generalizing S with
  | zero => simp [steps]
  | succ i ih => rw [Nat.succ_add]; exact ih (step S)

theorem Reach.refl (S : State) : Reach S S := ⟨0, rfl⟩

theorem Reach.trans {a b c : State} : Reach a b → Reach b c → Reach a c
  | ⟨i, hi⟩, ⟨j, hj⟩ => ⟨i + j, by rw [steps_add, hi, hj]⟩

theorem Reach.step (S : State) : Reach S (step S) := ⟨1, rfl⟩

theorem steps_final (n : Nat) (r : Outcome) : steps n (.ret r []) = .ret r [] := by
  induction n with
  | zero => rfl
  | succ n ih => exact ih

/-- The machine has not finished after `n` steps. -/
def Unfinished (n : Nat) (S : State) : Prop := ∀ r, steps n S ≠ .ret r []

theorem Unfinished.back {n : Nat} {S T : State} (h : Reach S T) (hT : Unfinished n T) :
    Unfinished n S := by
  obtain ⟨i, hi⟩ := h
  intro r hr
  apply hT r
  rw [← hi, ← steps_add, Nat.add_comm, steps_add, hr, steps_final]

/-- Where an evaluation under `K` that completed with `r` arrives. -/
def settle (r : Outcome) (K : Kont) : State :=
  .ret (mapStore (restoreAll (Kont.top K)) r) (Kont.base K)

theorem mapStore_nil (r : Outcome) : mapStore (restoreAll []) r = r := by cases r <;> rfl

/-- `f` is not a restore frame. -/
def Plain : Frame → Prop
  | .restore _ => False
  | _ => True

theorem settle_plain {f : Frame} (hf : Plain f) (r : Outcome) (K : Kont) :
    settle r (f :: K) = .ret r (f :: K) := by
  cases f <;> first | exact hf.elim | simp only [settle, Kont.top, Kont.base, mapStore_nil]

theorem ret_settle (r : Outcome) (K : Kont) : Reach (.ret r K) (settle r K) := by
  cases K with
  | nil => simp only [settle, Kont.top, Kont.base, mapStore_nil]; exact .refl _
  | cons f K =>
    by_cases hf : Plain f
    · rw [settle_plain hf]; exact .refl _
    · cases f <;> first | exact absurd trivial hf | exact .step _

/-- From `S`, the machine does what an evaluation in `s` within `n` with
outcome `r` does under `K`. -/
structure Sim (n : Nat) (s : Store) (S : State) (r : Outcome) (K : Kont) : Prop where
  out : r = .outOfFuel → Unfinished n S
  done : r ≠ .outOfFuel → GoodO s r ∧ Reach S (settle r K)

theorem Sim.back {n s S T r K} (h : Reach S T) (hT : Sim n s T r K) : Sim n s S r K :=
  ⟨fun hr => (hT.out hr).back h, fun hr => ⟨(hT.done hr).1, h.trans (hT.done hr).2⟩⟩

theorem Sim.good {n s s₁ S r K} (g : Good s s₁) (h : Sim n s₁ S r K) : Sim n s S r K :=
  ⟨h.out, fun hr => ⟨GoodO.trans g (h.done hr).1, (h.done hr).2⟩⟩

theorem Sim.ret {n s r K} (g : GoodO s r) : Sim n s (.ret r K) r K :=
  ⟨fun hr => absurd hr g.ne, fun _ => ⟨g, ret_settle r K⟩⟩

/-- One step of the machine pays for one unit of the bound. -/
theorem Sim.succ {n s S r K} (h : Sim n s (step S) r K) : Sim (n + 1) s S r K :=
  ⟨fun hr => h.out hr, fun hr => ⟨(h.done hr).1, (Reach.step S).trans (h.done hr).2⟩⟩

/-- Evaluate under a frame, then deliver to it. -/
theorem Sim.bind {n s S r f K r'} (h : Sim n s S r (f :: K)) (hf : Plain f)
    (ho : r = .outOfFuel → r' = .outOfFuel)
    (hk : GoodO s r → Sim n s (f.resume r K) r' K) : Sim n s S r' K := by
  by_cases hr : r = .outOfFuel
  · exact ⟨fun _ => h.out hr, fun h' => absurd (ho hr) h'⟩
  · obtain ⟨g, hR⟩ := h.done hr
    rw [settle_plain hf] at hR
    exact (hk g).back (hR.trans (.step _))

/-- An evaluation that gives a value comes back to its frame. -/
theorem Sim.value {n s S v s₁ f K} (h : Sim n s S (.ok v s₁) (f :: K)) (hf : Plain f) :
    Good s s₁ ∧ Reach S (f.resume (.ok v s₁) K) := by
  obtain ⟨g, hR⟩ := h.done (by intro h; cases h)
  rw [settle_plain hf] at hR
  exact ⟨g, hR.trans (.step _)⟩

/-- The correspondence within `n`. -/
def SimAt (n : Nat) : Prop := ∀ (s : Store) (ρ : Env) (t : Term) (K : Kont),
  s.Closed → s.IsEnv ρ → Sim n s (.eval ⟨t, ρ, s⟩ K) (eval n s ρ t) K

/-! ## Lists of terms -/

theorem bindParams_isSome (r : Option String) : ∀ (ps : List String) (vs : List Value) (s : Store),
    (bindParams s ps r vs).isSome =
      if r.isSome then decide (ps.length ≤ vs.length) else decide (ps.length = vs.length) := by
  intro ps
  induction ps with
  | nil => intro vs s; cases r <;> cases vs <;> simp [bindParams]
  | cons x ps ih =>
    intro vs s
    cases vs with
    | nil => cases r <;> simp [bindParams]
    | cons v vs =>
      have h := ih vs s
      simp only [bindParams]
      split
      · rename_i hb; rw [hb] at h; simpa using h
      · rename_i hb; rw [hb] at h; simpa using h

theorem takesArgs_eq (s : Store) (fv : Value) (vs : List Value) :
    takesArgs s fv vs.length = (enterClosure s fv vs).isSome := by
  unfold takesArgs enterClosure
  cases fv with
  | loc l =>
    simp only
    split
    · rename_i ps r body cenv hc
      rw [← bindParams_isSome r ps vs s]
      cases bindParams s ps r vs <;> rfl
    · rfl
  | _ => rfl

/-- `plainStep` enters the closure when it can, and otherwise applies the
primitive or raises. -/
theorem plainStep_eq (ρ : Env) (fv : Value) (vs : List Value) (s : Store) (K : Kont) :
    plainStep ρ fv vs s K =
      match enterClosure s fv vs with
      | some c => .eval c K
      | none =>
        match primOf s fv with
        | some p => primStep ρ p vs s K
        | none => .ret (applyPlain noEval ρ fv vs s) K := by
  unfold plainStep
  rw [takesArgs_eq]
  cases enterClosure s fv vs <;> rfl

theorem valuesOperative_some {s : Store} {fv q} (h : valuesOperative s fv = some q) :
    ∃ w, operativeOf s w = some q := by
  unfold valuesOperative at h
  split at h <;> try cases h
  split at h
  · exact ⟨_, h⟩
  · exact ⟨_, h⟩

/-- `applyStep` enters whatever body there is to enter. -/
theorem applyStep_enter {ρ : Env} {fv : Value} {vs : List Value} {s : Store} {b : Config}
    (h : enterApply s ρ fv vs = some b) (K : Kont) : applyStep ρ fv vs s K = .eval b K := by
  unfold enterApply at h
  unfold applyStep
  cases hq : valuesOperative s fv with
  | some q => simp only [hq] at h ⊢; cases h; rfl
  | none =>
    simp only [hq] at h ⊢
    unfold enterPlain at h
    rw [plainStep_eq]
    cases hc : enterClosure s (underlying s fv) vs with
    | some c => simp only [hc] at h ⊢; cases h; rfl
    | none =>
      simp only [hc] at h ⊢
      cases hp : primOf s (underlying s fv) with
      | none => simp only [hp] at h; cases h
      | some p =>
        simp only [hp] at h ⊢
        split at h
        · rename_i hl; simp only [primStep, h, evalKont, hl, ↓reduceIte]
        · cases h

section
variable {n : Nat} (ih : SimAt n)
include ih

theorem args_cases (k : ArgsThen) (ρ : Env) (K : Kont) (ts : List Term) :
    ∀ {s : Store} (vs : List Value), s.Closed → s.IsEnv ρ →
    (∃ vs' s', evalArgs (fun s t => eval n s ρ t) s ts = .ok vs' s' ∧ Good s s' ∧
      Reach (argsStep k ρ vs ts s K) (k.run ρ (vs ++ vs') s' K)) ∨
    (∃ o, evalArgs (fun s t => eval n s ρ t) s ts = .stop o ∧
      Sim n s (argsStep k ρ vs ts s K) o K) := by
  induction ts with
  | nil =>
    intro s vs h hρ
    exact .inl ⟨[], s, rfl, .refl h, by rw [List.append_nil]; exact .refl _⟩
  | cons t ts IH =>
    intro s vs h hρ
    have h₁ := ih s ρ t (.args vs ts ρ k :: K) h hρ
    simp only [evalArgs, argsStep]
    cases hr : eval n s ρ t with
    | ok v s₁ =>
      rw [hr] at h₁
      obtain ⟨g, R⟩ := h₁.value trivial
      rcases IH (vs ++ [v]) g.1 (g.2.isEnv hρ) with ⟨vs', s', he, g', R'⟩ | ⟨o, he, S⟩
      · refine .inl ⟨v :: vs', s', by simp only [he], g.trans g', R.trans ?_⟩
        rw [List.append_assoc] at R'; exact R'
      · exact .inr ⟨o, by simp only [he], (S.good g).back R⟩
    | _ =>
      rw [hr] at h₁
      exact .inr ⟨_, rfl, h₁.bind trivial id (fun g => .ret g)⟩

theorem inits_cases (f : Env) (body : Term) (K : Kont) (bs : List (String × Term)) :
    ∀ {s : Store} (j : Nat), s.Closed → s.IsEnv f →
    (∃ vs' s', evalInits (fun s t => eval n s f t) f j s bs = .ok vs' s' ∧ Good s s' ∧
      Reach (initsStep f j bs body s K) (.eval ⟨body, f, s'⟩ K)) ∨
    (∃ o, evalInits (fun s t => eval n s f t) f j s bs = .stop o ∧
      Sim n s (initsStep f j bs body s K) o K) := by
  induction bs with
  | nil => intro s j h _; exact .inl ⟨[], s, rfl, .refl h, .refl _⟩
  | cons b bs IH =>
    obtain ⟨x, t⟩ := b
    intro s j h hf
    have h₁ := ih s f t (.inits f j bs body :: K) h hf
    simp only [evalInits, initsStep]
    cases hr : eval n s f t with
    | ok v s₁ =>
      rw [hr] at h₁
      obtain ⟨g, R⟩ := h₁.value trivial
      have ga := assign_good g.1 f (.lex 0 j) v
      simp only [Frame.resume] at R
      simp only
      cases ha : assign s₁ f (.lex 0 j) v with
      | ok w s₂ =>
        rw [ha] at ga
        simp only [ha] at R
        have g₂ : Good s s₂ := g.trans ga
        rcases IH (j + 1) g₂.1 (g₂.2.isEnv hf) with ⟨vs', s', he, g', R'⟩ | ⟨o, he, S⟩
        · exact .inl ⟨vs', s', he, g₂.trans g', R.trans R'⟩
        · exact .inr ⟨o, he, (S.good g₂).back R⟩
      | _ =>
        rw [ha] at ga
        simp only [ha] at R
        exact .inr ⟨_, rfl, (Sim.ret (GoodO.trans g ga)).back R⟩
    | _ =>
      rw [hr] at h₁
      exact .inr ⟨_, rfl, h₁.bind trivial id (fun g => .ret g)⟩

theorem seq_sim (ρ : Env) (K : Kont) (ts : List Term) : ∀ {s : Store}, s.Closed → s.IsEnv ρ →
    Sim n s (seqStep ρ ts s K) (evalSeq (fun s t => eval n s ρ t) s ts) K := by
  induction ts with
  | nil => intro s h _; exact .ret (.refl h)
  | cons t ts IH =>
    intro s h hρ
    cases ts with
    | nil => exact ih s ρ t K h hρ
    | cons u ts =>
      refine (ih s ρ t (.seq (u :: ts) ρ :: K) h hρ).bind trivial ?_ ?_
      · intro hr; simp only [evalSeq, hr]
      · intro g
        simp only [evalSeq]
        cases hr : eval n s ρ t with
        | ok v s₁ => rw [hr] at g; exact (IH g.1 (g.2.isEnv hρ)).good g
        | _ => rw [hr] at g; exact .ret g

/-- The last term of a `seq` is entered with the continuation of the `seq`. -/
theorem seq_last (ρ : Env) (K : Kont) (t : Term) (ts : List Term) :
    ∀ {s s₁ : Store} {vs}, s.Closed → s.IsEnv ρ →
    evalArgs (fun s t => eval n s ρ t) s ts = .ok vs s₁ →
    Good s s₁ ∧ Reach (seqStep ρ (ts ++ [t]) s K) (.eval ⟨t, ρ, s₁⟩ K) := by
  induction ts with
  | nil => intro s s₁ vs h _ he; cases he; exact ⟨.refl h, .refl _⟩
  | cons u ts IH =>
    intro s s₁ vs h hρ he
    have hs : seqStep ρ (u :: ts ++ [t]) s K = .eval ⟨u, ρ, s⟩ (.seq (ts ++ [t]) ρ :: K) := by
      cases ts <;> rfl
    have h₁ := ih s ρ u (.seq (ts ++ [t]) ρ :: K) h hρ
    simp only [evalArgs] at he
    cases hr : eval n s ρ u with
    | ok v s₂ =>
      rw [hr] at h₁; simp only [hr] at he
      obtain ⟨g, R⟩ := h₁.value trivial
      cases ha : evalArgs (fun s t => eval n s ρ t) s₂ ts with
      | ok ws s₃ =>
        simp only [ha] at he; cases he
        obtain ⟨g', R'⟩ := IH g.1 (g.2.isEnv hρ) ha
        rw [hs]; exact ⟨g.trans g', R.trans R'⟩
      | stop o => simp only [ha] at he; cases he
    | _ => simp only [hr] at he; cases he

end

/-! ## Calls -/

theorem frame_ok {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (bs) (t : Term) :
    Good s (s.alloc (.env bs (childOf s ρ))).2 ∧
      Config.Ok ⟨t, (s.alloc (.env bs (childOf s ρ))).1, (s.alloc (.env bs (childOf s ρ))).2⟩ :=
  have g := alloc_good h _ (childOk h hρ bs)
  ⟨g, g.1, alloc_isEnv ..⟩

theorem enterClosure_ok {s : Store} (h : s.Closed) {fv vs c}
    (he : enterClosure s fv vs = some c) :
    Good s c.store ∧ c.Ok ∧ ∀ ev ρ, applyPlain ev ρ fv vs s = ev c.store c.env c.term := by
  unfold enterClosure at he
  split at he <;> try cases he
  split at he <;> try cases he
  rename_i hc
  split at he <;> try cases he
  rename_i hb
  have g := bindParams_good h hb
  have f := frame_ok g.1 (g.2.isEnv (h.closure _ _ _ _ _ hc)) ‹_› ‹Term›
  exact ⟨g.trans f.1, f.2, fun ev ρ => by simp only [applyPlain, hc, hb]; rfl⟩

theorem enterOperative_ok {s₀ s : Store} (h : s₀.Closed) (g : Good s₀ s) {fv q}
    (hq : operativeOf s₀ fv = some q) (ρ ops) :
    Good s (enterOperative s ρ q ops).store ∧ (enterOperative s ρ q ops).Ok := by
  unfold operativeOf at hq
  split at hq <;> try cases hq
  split at hq <;> try cases hq
  rename_i hc
  exact frame_ok g.1 (g.2.isEnv (h.operative _ _ _ _ _ hc)) _ _

section
variable {n : Nat} (ih : SimAt n)
include ih

theorem config_sim {c : Config} (h : c.Ok) (K : Kont) :
    Sim n c.store (.eval c K) (eval n c.store c.env c.term) K := ih _ _ _ K h.1 h.2

theorem prim_sim {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (p vs K) :
    Sim n s (primStep ρ p vs s K) (applyPrim (fun s ρ t => eval n s ρ t) ρ p vs s) K := by
  unfold primStep
  cases he : enterEval s ρ p vs with
  | some c =>
    obtain ⟨h₁, h₂, h₃⟩ := applyPrim_eval h hρ he (fun s ρ t => eval n s ρ t)
    rw [h₁]
    simp only [evalKont]
    by_cases hl : vs.length = 2
    · have := config_sim ih h₃ K
      rw [h₂] at this ⊢
      simpa only [hl, ↓reduceIte] using this
    · have := config_sim ih h₃ (.pass :: K)
      rw [h₂] at this ⊢
      simp only [hl, ↓reduceIte]
      exact this.bind trivial id (fun g => .ret g)
  | none =>
    obtain ⟨h₁, h₂⟩ := applyPrim_good h he (fun s ρ t => eval n s ρ t)
    rw [h₁]; exact .ret h₂

theorem plain_sim {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (fv vs K) :
    Sim n s (plainStep ρ fv vs s K) (applyPlain (fun s ρ t => eval n s ρ t) ρ fv vs s) K := by
  rw [plainStep_eq]
  cases he : enterClosure s fv vs with
  | some c =>
    obtain ⟨g, hc, h₁⟩ := enterClosure_ok h he
    rw [h₁ (fun s ρ t => eval n s ρ t)]
    show Sim n s (.eval c K) _ K
    exact (config_sim ih hc K).good g
  | none =>
    cases hp : primOf s fv with
    | some p =>
      have : applyPlain (fun s ρ t => eval n s ρ t) ρ fv vs s =
          applyPrim (fun s ρ t => eval n s ρ t) ρ p vs s := by
        unfold primOf at hp
        split at hp <;> try cases hp
        split at hp <;> try cases hp
        rename_i hc
        simp only [applyPlain, hc]
      rw [this]; exact prim_sim ih h hρ p vs K
    | none =>
      have : applyPlain (fun s ρ t => eval n s ρ t) ρ fv vs s = applyPlain noEval ρ fv vs s ∧
          GoodO s (applyPlain noEval ρ fv vs s) := by
        cases fv with
        | loc l =>
          simp only [applyPlain]
          simp only [enterClosure] at he
          simp only [primOf] at hp
          split
          · rename_i hc
            simp only [hc] at he
            split
            · rename_i hb; simp only [hb] at he; cases he
            · exact ⟨rfl, raise_good h _ _⟩
          · rename_i hc; simp only [hc] at hp; cases hp
          · exact ⟨rfl, raise_good h _ _⟩
        | _ => exact ⟨rfl, raise_good h _ _⟩
      rw [this.1]; exact .ret this.2

/-- Calling an operative with a list of values. -/
theorem values_sim {s : Store} (h : s.Closed) {ρ : Env} {fv q} (hq : operativeOf s fv = some q)
    (vs K) :
    Sim n s (.eval (enterOperative (allocList s vs).2 ρ q (allocList s vs).1) K)
      (callOperative (fun s ρ t => eval n s ρ t) ρ q.1 q.2.1 q.2.2.1 q.2.2.2
        (allocList s vs).1 (allocList s vs).2) K := by
  have g₀ := allocList_good vs h
  obtain ⟨g, hc⟩ := enterOperative_ok h g₀ hq ρ (allocList s vs).1
  exact (config_sim ih hc K).good (g₀.trans g)

theorem apply_sim {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (fv vs K) :
    Sim n s (applyStep ρ fv vs s K) (applyFn (fun s ρ t => eval n s ρ t) ρ fv vs s) K := by
  unfold applyStep applyFn
  cases hq : valuesOperative s fv with
  | some q =>
    obtain ⟨w, hw⟩ := valuesOperative_some hq
    exact values_sim ih h hw vs K
  | none => exact plain_sim ih h hρ _ vs K

/-- Calling the operative that an operator wraps. -/
theorem wrapped_sim {s : Store} (h : s.Closed) {ρ : Env} (q vs K) :
    Sim n s ((ArgsThen.values q).run ρ vs s K)
      (callWithValues (fun s ρ t => eval n s ρ t) ρ q vs s) K := by
  simp only [ArgsThen.run]
  unfold callWithValues
  cases hq : operativeOf s q with
  | some p => exact values_sim ih h hq vs K
  | none => exact .ret (raise_good h _ _)

theorem dispatch_sim {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (fv ops K) :
    Sim n s (dispatchStep ρ fv ops s K) (dispatchOn (fun s ρ t => eval n s ρ t) ρ fv ops s) K := by
  unfold dispatchStep
  cases hq : operativeOf s fv with
  | some q =>
    obtain ⟨g, hc⟩ := enterOperative_ok h (.refl h) hq ρ ops
    simp only [dispatchOn, hq]
    exact (config_sim ih hc K).good g
  | none =>
    simp only [dispatchOn, hq, properList]
    rcases hl : listParts s (s.nextFree + 1) ops with ⟨as, t⟩
    cases t with
    | nil =>
      simp only
      cases hu : isUnwrapped s fv with
      | true => simp only [↓reduceIte]; exact apply_sim ih h hρ fv as K
      | false =>
        simp only [Bool.false_eq_true, ↓reduceIte]
        cases hw : wrappedOf s fv with
        | some q =>
          simp only [Option.elim]
          rcases args_cases ih (.values q) ρ K (as.map (formTerm s (s.nextFree + 1))) [] h hρ with
            ⟨vs, s', he, g, R⟩ | ⟨o, he, S⟩
          · simp only [he]
            exact ((wrapped_sim ih g.1 q vs K).good g).back R
          · simp only [he]; exact S
        | none =>
          simp only [Option.elim]
          rcases args_cases ih (.app fv) ρ K (as.map (formTerm s (s.nextFree + 1))) [] h hρ with
            ⟨vs, s', he, g, R⟩ | ⟨o, he, S⟩
          · simp only [he]
            exact ((apply_sim ih g.1 (g.2.isEnv hρ) fv vs K).good g).back R
          · simp only [he]; exact S
    | _ => exact .ret (raise_good h _ _)

/-! ## `dynbind` -/

theorem dynbind_sim {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (bs body K) :
    Sim n s (.eval ⟨body, ρ, (dynInstall ρ s bs).2⟩
        (pushRestore (savesOf s ρ (dynInstall ρ s bs).1) K))
      (mapStore (dynRestore ρ (dynInstall ρ s bs).1) (eval n (dynInstall ρ s bs).2 ρ body)) K := by
  obtain ⟨r, hr, _⟩ := rootOf_env h hρ
  obtain ⟨g, hp, ha, hL⟩ := dynInstall_spec bs h hρ hr
  have hρ₁ := g.2.isEnv hρ
  have hr₁ := (g.2.rootOf hρ).trans hr
  have hs := ih _ ρ body (pushRestore (savesOf s ρ (dynInstall ρ s bs).1) K) g.1 hρ₁
  simp only [savesOf, hr] at hs ⊢
  generalize dynInstall ρ s bs = I at *
  obtain ⟨saved, s₁⟩ := I
  simp only at *
  generalize hE : saved.map (fun p => (⟨r, p.1, p.2⟩ : Save)) = E at *
  -- What the restore does to a store the body left.
  have key : ∀ s₂, Good s₁ s₂ → Good s (dynRestore ρ saved s₂) ∧
      dynRestore ρ saved s₂ = restoreAll E s₂ ∧
      restoreAll (E.foldl addSave (Kont.top K)) s₂ =
        restoreAll (Kont.top K) (dynRestore ρ saved s₂) := by
    intro s₂ g₂
    have hd := dynRestore_eq saved (g₂.2.isEnv hρ₁) ((g₂.2.rootOf hρ₁).trans hr₁)
    rw [hE] at hd
    refine ⟨?_, hd, by rw [hd]; exact restoreAll_merge E _ hL (fun e he => g₂.2.pres (hp e he))⟩
    rw [hd]
    refine ⟨restoreAll_closed g₂.1, ?_⟩
    intro l bs k hl
    obtain ⟨bs', h₁, h₂⟩ := (g.trans g₂).2 l bs k hl
    obtain ⟨bs'', h₃, h₄⟩ := restoreAll_env E h₁
    exact ⟨bs'', h₃, fun x hx => h₄ x (fun e he hc ho => ha e he ho (hc ▸ ⟨bs, k, hl, hx⟩))
      (h₂ x hx)⟩
  have hset : ∀ o, GoodO s₁ o →
      GoodO s (mapStore (dynRestore ρ saved) o) ∧
      settle o (pushRestore E K) = settle (mapStore (dynRestore ρ saved) o) K := by
    intro o go
    have hpush : ∀ s₂, Good s₁ s₂ → restoreAll (Kont.top (pushRestore E K)) s₂ =
        restoreAll (Kont.top K) (dynRestore ρ saved s₂) := by
      intro s₂ g₂
      obtain ⟨_, h₁, h₂⟩ := key s₂ g₂
      cases E with
      | nil => rw [h₁]; rfl
      | cons e E => exact h₂
    have hbase : Kont.base (pushRestore E K) = Kont.base K := by cases E <;> rfl
    cases o with
    | outOfFuel => exact go.elim
    | ok | err | throw =>
      exact ⟨(key _ go).1, by simp only [settle, mapStore, hbase, hpush _ go]⟩
  constructor
  · intro ho
    apply hs.out
    revert ho; cases eval n s₁ ρ body <;> intro ho <;> first | rfl | cases ho
  · intro ho
    have ho' : eval n s₁ ρ body ≠ .outOfFuel := by intro he; rw [he] at ho; exact ho rfl
    obtain ⟨go, R⟩ := hs.done ho'
    obtain ⟨h₁, h₂⟩ := hset _ go
    exact ⟨h₁, h₂ ▸ R⟩

end

/-! ## The simulation -/

theorem GoodO.congrStore {s : Store} {o : Outcome} (h : GoodO s o) (f : Store → Store)
    (hc : ∀ a, (f a).cells = a.cells) (hn : ∀ a, (f a).nextFree = a.nextFree) :
    GoodO s (mapStore f o) := by
  cases o <;> first | exact h.elim | exact Good.congr h (hc _) (hn _)

/-- The machine does what `eval` does, under every continuation. -/
theorem sim : ∀ n, SimAt n := by
  intro n
  induction n with
  | zero =>
    intro s ρ t K _ _
    exact ⟨fun _ r h => (by simp only [steps] at h; cases h), fun h => absurd rfl h⟩
  | succ n ih =>
    intro s ρ t K h hρ
    apply Sim.succ
    cases t with
    | var x => exact .ret (lookup_good h ρ x)
    | quote d => exact .ret (quoteDatum_good d h)
    | lit v => exact .ret (.refl h)
    | lambda ps r body => exact .ret (alloc_good h _ hρ)
    | vau o e body => exact .ret (alloc_good h _ hρ)
    | ite c a b =>
      refine (ih s ρ c (.ite a b ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ c with
        | ok v s₁ =>
          rw [hr] at g
          cases v <;> exact (ih s₁ ρ _ K g.1 (g.2.isEnv hρ)).good g
        | _ => rw [hr] at g; exact .ret g
    | orElse a b =>
      refine (ih s ρ a (.orElse b ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ a with
        | ok v s₁ =>
          rw [hr] at g
          cases v <;> first | exact (ih s₁ ρ _ K g.1 (g.2.isEnv hρ)).good g | exact .ret g
        | _ => rw [hr] at g; exact .ret g
    | seq ts => exact seq_sim ih ρ K ts h hρ
    | set x e =>
      refine (ih s ρ e (.set x ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ e with
        | ok v s₁ => rw [hr] at g; exact .ret (GoodO.trans g (assign_good g.1 ρ x v))
        | _ => rw [hr] at g; exact .ret g
    | let_ bs body =>
      simp only [eval, step, evalStep]
      rcases args_cases ih (.let_ (bs.map Prod.fst) body) ρ K (bs.map Prod.snd) [] h hρ with
        ⟨vs, s', he, g, R⟩ | ⟨o, he, S⟩
      · simp only [he]
        obtain ⟨g', hc⟩ := frame_ok g.1 (g.2.isEnv hρ) ((bs.map Prod.fst).zip vs) body
        exact ((config_sim ih hc K).good (g.trans g')).back R
      · simp only [he]; exact S
    | dynbind bs body =>
      simp only [eval, step, evalStep]
      rcases args_cases ih (.dynbind (bs.map Prod.fst) body) ρ K (bs.map Prod.snd) [] h hρ with
        ⟨vs, s', he, g, R⟩ | ⟨o, he, S⟩
      · simp only [he]
        exact ((dynbind_sim ih g.1 (g.2.isEnv hρ) ((bs.map Prod.fst).zip vs) body K).good g).back R
      · simp only [he]; exact S
    | letrec bs body =>
      simp only [eval, step, evalStep]
      obtain ⟨g, hc⟩ := frame_ok h hρ (bs.map (fun b => (b.1, Value.nil))) body
      rcases inits_cases ih _ body K bs 0 hc.1 hc.2 with ⟨vs, s', he, g', R⟩ | ⟨o, he, S⟩
      · simp only [he]
        exact ((ih _ _ body K g'.1 (g'.2.isEnv hc.2)).good (g.trans g')).back R
      · simp only [he]; exact S.good g
    | prim name args =>
      simp only [eval, step, evalStep]
      cases hp : Prim.ofName name with
      | none => exact .ret (raise_good h _ _)
      | some p =>
        simp only
        rcases args_cases ih (.prim p) ρ K args [] h hρ with ⟨vs, s', he, g, R⟩ | ⟨o, he, S⟩
        · simp only [he]
          exact ((prim_sim ih g.1 (g.2.isEnv hρ) p vs K).good g).back R
        · simp only [he]; exact S
    | app f args =>
      refine (ih s ρ f (.appOp args ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ f with
        | ok fv s₁ =>
          rw [hr] at g
          have g : Good s s₁ := g
          simp only [Frame.resume]
          rcases args_cases ih (.app fv) ρ K args [] g.1 (g.2.isEnv hρ) with
            ⟨vs, s', he, g', R⟩ | ⟨o, he, S⟩
          · simp only [he]
            exact ((apply_sim ih g'.1 ((g.trans g').2.isEnv hρ) fv vs K).good (g.trans g')).back R
          · simp only [he]; exact S.good g
        | _ => rw [hr] at g; exact .ret g
    | opapp f ds =>
      refine (ih s ρ f (.opappOp ds ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ f with
        | ok fv s₁ =>
          rw [hr] at g
          have g : Good s s₁ := g
          simp only [Frame.resume]
          cases hq : operativeOf s₁ fv with
          | none => exact .ret (GoodO.trans g (raise_good g.1 _ _))
          | some q =>
            have g₁ := quoteDatum_good (datumOfList ds) g.1
            obtain ⟨g₂, hc⟩ := enterOperative_ok g.1 g₁ hq ρ (quoteDatum s₁ (datumOfList ds)).1
            exact (config_sim ih hc K).good ((g.trans g₁).trans g₂)
        | _ => rw [hr] at g; exact .ret g
    | opappV f ops =>
      refine (ih s ρ f (.opappVOp ops ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ f with
        | ok fv s₁ =>
          rw [hr] at g
          have g : Good s s₁ := g
          simp only [Frame.resume]
          cases hq : operativeOf s₁ fv with
          | none => exact .ret (GoodO.trans g (raise_good g.1 _ _))
          | some q =>
            obtain ⟨g₂, hc⟩ := enterOperative_ok g.1 (.refl g.1) hq ρ ops
            exact (config_sim ih hc K).good (g.trans g₂)
        | _ => rw [hr] at g; exact .ret g
    | dispatch f ds =>
      refine (ih s ρ f (.dispatchOp ds ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ f with
        | ok fv s₁ =>
          rw [hr] at g
          have g : Good s s₁ := g
          have g₁ := g.trans (quoteDatum_good (datumOfList ds) g.1)
          exact (dispatch_sim ih g₁.1 (g₁.2.isEnv hρ) fv _ K).good g₁
        | _ => rw [hr] at g; exact .ret g
    | step a =>
      cases hc : s.charge 1 with
      | mk s₁ ok =>
        have g : Good s s₁ := by
          have : s₁ = (s.charge 1).1 := by rw [hc]
          subst this; exact charge_good h 1
        cases ok <;> simp only [step, evalStep, eval, hc]
        · exact .ret g
        · exact (ih s₁ ρ a K g.1 (g.2.isEnv hρ)).good g
    | withFuel a b =>
      refine (ih s ρ a (.fuelBudget b ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ a with
        | ok v s₁ =>
          rw [hr] at g
          have g : Good s s₁ := g
          simp only [Frame.resume]
          cases hb : budgetOf v with
          | none => exact .ret (GoodO.trans g (raise_good g.1 _ _))
          | some u =>
            have g₁ := g.trans (enterFence_good g.1 u)
            refine ((ih (s₁.enterFence u) ρ b (.fuelBody s₁.budget (s₁.budget.grant u) :: K)
              g₁.1 (g₁.2.isEnv hρ)).good g₁).bind trivial ?_ ?_
            · intro hr; simp only [hr, leaveFence, mapStore]
            · intro g₂
              exact .ret (leaveFence_good g₂)
        | _ => rw [hr] at g; exact .ret g
    | dispatchV p f ops =>
      refine (ih s ρ f (.dispatchVOp p ops ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ f with
        | ok fv s₁ =>
          rw [hr] at g
          have g : Good s s₁ := g
          have g : Good s (s₁.payAs p) := g.congr rfl rfl
          exact (dispatch_sim ih g.1 (g.2.isEnv hρ) (s₁.priced p fv) _ K).good g
        | _ => rw [hr] at g; exact .ret g
    | «catch» tag body =>
      refine (ih s ρ tag (.catchTag body ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ tag with
        | ok tv s₁ =>
          rw [hr] at g
          refine ((ih s₁ ρ body (.catchBody tv :: K) g.1 (g.2.isEnv hρ)).good g).bind trivial
            ?_ ?_
          · intro hr; simp only [hr]
          · intro g₁
            cases hb : eval n s₁ ρ body with
            | throw t v s₂ =>
              rw [hb] at g₁
              simp only [hb]
              refine .ret ?_
              split <;> exact g₁
            | _ => rw [hb] at g₁; simp only [hb]; exact .ret g₁
        | _ => rw [hr] at g; exact .ret g
    | throw tag val =>
      refine (ih s ρ tag (.throwTag val ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ tag with
        | ok tv s₁ =>
          rw [hr] at g
          refine ((ih s₁ ρ val (.throwVal tv :: K) g.1 (g.2.isEnv hρ)).good g).bind trivial ?_ ?_
          · intro hr; simp only [hr]
          · intro g₁
            cases hb : eval n s₁ ρ val <;> rw [hb] at g₁ <;> simp only [hb] <;> exact .ret g₁
        | _ => rw [hr] at g; exact .ret g
    | unwindProtect body cleanup =>
      refine (ih s ρ body (.unwindBody cleanup ρ :: K) h hρ).bind trivial ?_ ?_ <;>
        simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ body with
        | outOfFuel => rw [hr] at g; exact g.elim
        | _ =>
          rw [hr] at g
          refine ((ih _ ρ cleanup (.unwindCleanup _ :: K) g.1 (g.2.isEnv hρ)).good g).bind trivial
            ?_ ?_
          · intro hr; simp only [hr, afterCleanup]
          · intro g₁
            cases hb : eval n _ ρ cleanup <;> rw [hb] at g₁ <;>
              first
              | exact g₁.elim
              | (simp only [hb]; exact .ret g₁)
              | (simp only [hb]; refine .ret ?_; simp only [afterCleanup]; split <;> exact g₁)
    | handle body cs =>
      refine (ih s ρ body (.handle cs ρ :: K) h hρ).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr]
      · intro g
        cases hr : eval n s ρ body with
        | err c s₁ =>
          rw [hr] at g
          simp only [Frame.resume]
          cases hh : handlerFor cs with
          | none => exact .ret g
          | some p =>
            obtain ⟨x, t⟩ := p
            obtain ⟨g₁, hc⟩ := frame_ok g.1 (g.2.isEnv hρ) [(x, c)] t
            exact ((config_sim ih hc (.pass :: K)).good (Good.trans g g₁)).bind trivial id
              (fun g => .ret g)
        | _ => rw [hr] at g; exact .ret g
    | fence caps body =>
      have g₀ : Good s { s with mask := attenuate caps s.mask } := (Good.refl h).congr rfl rfl
      refine ((ih { s with mask := attenuate caps s.mask } ρ body (.fence s.mask s.flags :: K)
        g₀.1 (g₀.2.isEnv hρ)).good g₀).bind trivial ?_ ?_ <;> simp only [eval]
      · intro hr; simp only [hr, mapStore]
      · intro g
        exact .ret (g.congrStore _ (fun _ => rfl) (fun _ => rfl))

end LamedhTest.CEK
