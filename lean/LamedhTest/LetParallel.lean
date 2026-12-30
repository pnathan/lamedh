import Lamedh

/-! Proof of `Lamedh.Spec.LetIsParallel` (T2, #923). The one invariant:
evaluation never rewrites a cell that is not a frame, an array or a hash
table (`Cell.isMutable`), so the closure cell
that `app` allocates for its `lambda` operator survives the evaluation of
the operands. `PresL l s s'` says the cell at `l < nextFree` survives from
`s` to `s'` whenever it is immutable. -/
namespace LamedhTest.LetParallel

open Lamedh

def PresL (l : Nat) (s s' : Store) : Prop :=
  ∀ c, c.isMutable = false → s.cells l = some c → l < s.nextFree →
    s'.cells l = some c ∧ l < s'.nextFree

theorem PresL.refl (l : Nat) (s : Store) : PresL l s s := fun _ _ h hl => ⟨h, hl⟩

theorem PresL.trans {l : Nat} {s s' s'' : Store} (h : PresL l s s') (h' : PresL l s' s'') :
    PresL l s s'' := by
  intro c hc hcl hlt
  obtain ⟨a, b⟩ := h c hc hcl hlt
  exact h' c hc a b

theorem PresL.alloc (l : Nat) (s : Store) (c : Cell) : PresL l s (s.alloc c).2 := by
  intro d _ h hl
  refine ⟨?_, ?_⟩
  · have hne : l ≠ s.nextFree := by omega
    simp [Store.alloc_cells, hne, h]
  · rw [Store.alloc_nextFree]; omega

theorem PresL.set (l : Nat) (s : Store) (f : Nat) (c : Cell)
    (hf : ∃ d, s.cells f = some d ∧ d.isMutable = true) : PresL l s (s.set f c) := by
  intro d hd h hl
  obtain ⟨b, hf, hb⟩ := hf
  have hne : l ≠ f := by
    intro e; subst e; rw [hf] at h; cases h; rw [hd] at hb; cases hb
  exact ⟨by rw [s.set_cells_ne _ hne, h], by rw [Store.set_nextFree]; exact hl⟩

theorem PresL.mask (l : Nat) (s : Store) (m : Option (List String)) :
    PresL l s { s with mask := m } := fun _ _ h hl => ⟨h, hl⟩

theorem PresL.maskFlags (l : Nat) (s : Store) (m : Option (List String)) (fs : List String) :
    PresL l s { s with mask := m, flags := fs } := fun _ _ h hl => ⟨h, hl⟩

/-- A store that differs only in its flags (#1001). -/
theorem PresL.flags (l : Nat) (s : Store) (fs : List String) :
    PresL l s { s with flags := fs } := fun _ _ h hl => ⟨h, hl⟩

theorem PresL.setFlag (l : Nat) (s : Store) (f : String) : PresL l s (s.setFlag f) := by
  unfold Store.setFlag; split
  · exact PresL.refl l s
  · exact PresL.flags l s _

theorem PresL.clearFlag (l : Nat) (s : Store) (f : String) : PresL l s (s.clearFlag f) :=
  PresL.flags l s _

/-- Outcomes. -/
def OP (l : Nat) (s : Store) : Outcome → Prop
  | .ok _ s' => PresL l s s'
  | .err _ s' => PresL l s s'
  | .throw _ _ s' => PresL l s s'
  | .outOfFuel => True

def OPs (l : Nat) (s : Store) : Outcomes → Prop
  | .ok _ s' => PresL l s s'
  | .stop o => OP l s o

theorem OP.raise (l : Nat) (msg : String) (s : Store) (c : ErrorClass) :
    OP l s (raise msg s c) := by
  simp only [Lamedh.raise, OP]; exact PresL.alloc l s _

theorem OP.ok (l : Nat) (v : Value) (s : Store) : OP l s (.ok v s) := PresL.refl l s

theorem allocList_pres (l : Nat) (s : Store) : ∀ vs, PresL l s (allocList s vs).2 := by
  intro vs
  induction vs with
  | nil => exact PresL.refl l s
  | cons v vs ih =>
    simp only [allocList]
    exact ih.trans (PresL.alloc l _ _)

theorem allocCode_pres (l : Nat) : ∀ cs s, PresL l s (allocCode s cs) := by
  intro cs
  induction cs with
  | nil => intro s; exact PresL.refl l s
  | cons c cs ih => intro s; exact (PresL.alloc l s _).trans (ih _)

theorem quoteDatum_pres (l : Nat) : ∀ d s, PresL l s (quoteDatum s d).2 := by
  intro d
  induction d with
  | int i => intro s; exact PresL.refl l s
  | sym x => intro s; exact PresL.refl l s
  | nil => intro s; exact PresL.refl l s
  | str x => intro s; exact PresL.alloc l s _
  | cons a d iha ihd =>
    intro s
    simp only [quoteDatum]
    exact (iha s).trans ((ihd _).trans (PresL.alloc l _ _))
  | char c => intro s; exact PresL.refl l s
  | float32 x => intro s; exact PresL.refl l s
  | sized x => intro s; exact PresL.refl l s
  | float x wide =>
    intro s
    simp only [quoteDatum]
    split
    · exact PresL.setFlag l s _
    · exact PresL.refl l s
  | array d ih => intro s; exact (ih s).trans (PresL.alloc l _ _)
  | record b d ih => intro s; exact (ih s).trans (PresL.alloc l _ _)

/-! ## Frame access -/

theorem assign_pres (l : Nat) (s : Store) (ρ : Env) (x : Var) (v : Value) :
    OP l s (assign s ρ x v) := by
  unfold assign
  split <;> repeat' split
  all_goals first
    | exact OP.raise _ _ _ _
    | exact PresL.set l s _ _ ⟨_, by assumption, rfl⟩

theorem arithFold_pres (l : Nat) (name : String) (op : BitVec 64 → BitVec 64 → BitVec 64)
    (exact : Int → Int → Int) : ∀ (vs : List Value) (acc : BitVec 64) (s : Store),
    OP l s (arithFold name op exact acc vs s) := by
  intro vs
  induction vs with
  | nil => intro acc s; exact OP.ok l _ s
  | cons v vs ih =>
    intro acc s
    cases v with
    | int x =>
      simp only [arithFold]
      split
      · exact OP_trans_flag (PresL.setFlag l s _) (ih _ _)
      · exact ih _ _
    | _ => exact OP.raise _ _ _ _
where
  OP_trans_flag {s s₁ : Store} {o : Outcome} (h : PresL l s s₁) (h' : OP l s₁ o) : OP l s o := by
    cases o <;> first | exact h.trans h' | trivial

theorem sizedArith_pres (l : Nat) (name : String) (f) (vs : List Value) (s : Store) :
    OP l s (sizedArith name f vs s) := by
  unfold sizedArith
  split
  · exact OP.raise _ _ _ _
  · show PresL l s _
    split
    · exact PresL.setFlag l s _
    · exact PresL.refl l s

theorem arith_pres (l : Nat) (name : String) (k k32 z) {i : List Value → Store → Outcome}
    (hi : ∀ vs s, OP l s (i vs s)) (vs : List Value) (s : Store) :
    OP l s (arith name k k32 z i vs s) := by
  unfold arith
  repeat' split
  all_goals first
    | exact sizedArith_pres _ _ _ _ _
    | exact OP.ok l _ s
    | exact OP.raise _ _ _ _
    | exact hi _ _

theorem subInts_pres (l : Nat) (vs : List Value) (s : Store) : OP l s (subInts vs s) := by
  unfold subInts
  repeat' split
  all_goals first
    | exact OP.raise _ _ _ _
    | exact arithFold_pres _ _ _ _ _ _ _
    | exact PresL.setFlag _ _ _
    | exact PresL.refl _ _

theorem flagOp_pres (l : Nat) (lower upper : String) (k : Store → String → Outcome)
    (hk : ∀ s f, OP l s (k s f)) (vs : List Value) (s : Store) :
    OP l s (flagOp lower upper k vs s) := by
  unfold flagOp
  repeat' split
  all_goals first | exact hk _ _ | exact OP.raise _ _ _ _

theorem kapply_pres (l : Nat) (p : KPrim) (vs : List Value) (s : Store) :
    OP l s (p.apply vs s) := by
  unfold KPrim.apply
  generalize p.out vs s = r
  cases r <;> simp only [KOut.run]
  case val => exact PresL.refl l s
  case wrapped => exact PresL.setFlag l s _
  case budgetEnter => exact PresL.alloc l s _
  case write | payer | prices | budgetLeave => exact fun _ _ h hl => ⟨h, hl⟩
  case charge n =>
    split
    all_goals
      rename_i s₁ hc
      have g : PresL l s s₁ := by
        have : s₁ = (s.charge n).1 := by rw [hc]
        subst this; exact fun _ _ h hl => ⟨h, hl⟩
      exact g
  case fuel n v =>
    cases n with
    | none => exact fun _ _ h hl => ⟨h, hl⟩
    | some n =>
      simp only
      split
      · exact PresL.alloc l s .exhaustion
      · exact fun _ _ h hl => ⟨h, hl⟩
  case fail => exact OP.raise _ _ _ _
  case list vs => exact allocList_pres l s vs
  case datum d => exact quoteDatum_pres l d s
  case code cs v => exact allocCode_pres l cs s
  case renamed =>
    split
    · exact PresL.alloc _ _ _
    · exact OP.raise _ _ _ _
  case setArray | setTable =>
    split
    · exact PresL.set l s _ _ ⟨_, by assumption, rfl⟩
    · exact OP.raise _ _ _ _
  all_goals exact PresL.alloc _ _ _

theorem apply_pres (l : Nat) (p : Prim) (vs : List Value) (s : Store) :
    OP l s (p.apply vs s) := by
  cases p
  case k => exact kapply_pres _ _ _ _
  case add | mul => exact arith_pres _ _ _ _ _ (fun _ _ => arithFold_pres _ _ _ _ _ _ _) _ _
  case sub => exact arith_pres _ _ _ _ _ (subInts_pres _) _ _
  all_goals simp only [Prim.apply, carCdr, lessChain, numEqChain]
  all_goals repeat' split
  all_goals first
    | exact OP.raise _ _ _ _
    | exact OP.ok _ _ _
    | exact PresL.alloc _ _ _
    | exact PresL.refl _ _
    | exact PresL.setFlag _ _ _
    | exact PresL.flags _ _ _
    | (apply flagOp_pres; intro s f
       first | exact PresL.setFlag l s f | exact PresL.clearFlag l s f | exact OP.ok l _ s)

theorem OP.trans {l : Nat} {s s₁ : Store} {o : Outcome} (h : PresL l s s₁) (h' : OP l s₁ o) :
    OP l s o := by
  cases o <;> first | exact h.trans h' | trivial

theorem OPs.trans {l : Nat} {s s₁ : Store} {o : Outcomes} (h : PresL l s s₁) (h' : OPs l s₁ o) :
    OPs l s o := by
  cases o with
  | ok _ _ => exact h.trans h'
  | stop o => exact OP.trans h h'

theorem makeRoot_pres (l : Nat) (s : Store) (g : Option (List String)) :
    PresL l s (makeRoot s g).2 := by
  have : ∀ ps (s : Store), PresL l s (allocPrims s ps).2 := by
    intro ps
    induction ps with
    | nil => intro s; exact PresL.refl l s
    | cons p ps ih => intro s; simp only [allocPrims]; exact (PresL.alloc l s _).trans (ih _)
  have h1 := this Prim.all s
  unfold makeRoot
  revert h1
  generalize allocPrims s Prim.all = p
  obtain ⟨bs, s₁⟩ := p
  intro h1
  exact h1.trans (PresL.alloc l _ _)

theorem dynPut_pres (l : Nat) (s : Store) (ρ : Env) (x : String) (v : Option Value) :
    PresL l s (dynPut s ρ x v) := by
  unfold dynPut
  repeat' split
  all_goals first
    | exact PresL.refl _ _
    | exact PresL.set l s _ _ ⟨_, by assumption, rfl⟩

theorem dynInstall_pres (l : Nat) (ρ : Env) : ∀ bs (s : Store), PresL l s (dynInstall ρ s bs).2 := by
  intro bs
  induction bs with
  | nil => intro s; exact PresL.refl l s
  | cons b bs ih =>
    intro s
    obtain ⟨x, v⟩ := b
    simp only [dynInstall]
    exact (dynPut_pres l s ρ x (some v)).trans (ih _)

theorem dynRestore_pres (l : Nat) (ρ : Env) : ∀ saved (s : Store), PresL l s (dynRestore ρ saved s) := by
  intro saved
  induction saved with
  | nil => intro s; exact PresL.refl l s
  | cons b bs ih =>
    intro s
    obtain ⟨x, v⟩ := b
    simp only [dynRestore]
    exact (ih s).trans (dynPut_pres l _ ρ x v)

theorem mapStore_pres {l : Nat} {s : Store} {f : Store → Store} {o : Outcome}
    (h : OP l s o) (hf : ∀ s', PresL l s' (f s')) :
    OP l s (mapStore f o) := by
  cases o with
  | ok v s₁ => exact PresL.trans (show PresL l s s₁ from h) (hf s₁)
  | err v s₁ => exact PresL.trans (show PresL l s s₁ from h) (hf s₁)
  | throw a b s₁ => exact PresL.trans (show PresL l s s₁ from h) (hf s₁)
  | outOfFuel => trivial

theorem leaveFence_pres {l : Nat} {s : Store} {b : Budget} {g : Nat} {o : Outcome}
    (h : OP l s o) : OP l s (leaveFence b g o) := by
  cases o with
  | throw t v s₁ =>
    simp only [leaveFence]
    split
    · exact OP.trans (s₁ := s₁.leaveFence b g) h (OP.raise _ _ _ _)
    · exact h
  | _ => exact h

theorem evalArgs_pres (l : Nat) {ev : Store → Term → Outcome} (h : ∀ s t, OP l s (ev s t)) :
    ∀ ts s, OPs l s (evalArgs ev s ts) := by
  intro ts
  induction ts with
  | nil => intro s; exact PresL.refl l s
  | cons t ts ih =>
    intro s
    have h1 := h s t
    cases hv : ev s t with
    | ok v s₁ =>
      rw [hv] at h1
      replace h1 : PresL l s s₁ := h1
      have h2 := ih s₁
      simp only [evalArgs, hv]
      cases ha : evalArgs ev s₁ ts with
      | ok vs s₂ =>
        rw [ha] at h2
        exact h1.trans h2
      | stop o =>
        rw [ha] at h2
        exact OP.trans h1 h2
    | err c s₁ => rw [hv] at h1; simp only [evalArgs, hv]; exact h1
    | throw a b s₁ => rw [hv] at h1; simp only [evalArgs, hv]; exact h1
    | outOfFuel => simp only [evalArgs, hv]; trivial

theorem evalSeq_pres (l : Nat) {ev : Store → Term → Outcome} (h : ∀ s t, OP l s (ev s t)) :
    ∀ ts s, OP l s (evalSeq ev s ts) := by
  intro ts
  induction ts with
  | nil => intro s; exact PresL.refl l s
  | cons t ts ih =>
    intro s
    cases ts with
    | nil => exact h s t
    | cons t' ts' =>
      have h1 := h s t
      cases hv : ev s t with
      | ok v s₁ =>
        rw [hv] at h1
        replace h1 : PresL l s s₁ := h1
        simp only [evalSeq, hv]
        exact OP.trans h1 (ih s₁)
      | err c s₁ => rw [hv] at h1; simp only [evalSeq, hv]; exact h1
      | throw a b s₁ => rw [hv] at h1; simp only [evalSeq, hv]; exact h1
      | outOfFuel => simp only [evalSeq, hv]; trivial

theorem evalInits_pres (l : Nat) {ev : Store → Term → Outcome} (f : Env)
    (h : ∀ s t, OP l s (ev s t)) :
    ∀ bs j s, OPs l s (evalInits ev f j s bs) := by
  intro bs
  induction bs with
  | nil => intro j s; exact PresL.refl l s
  | cons b bs ih =>
    intro j s
    obtain ⟨x, t⟩ := b
    have h1 := h s t
    cases hv : ev s t with
    | ok v s₁ =>
      rw [hv] at h1
      replace h1 : PresL l s s₁ := h1
      have h3 := assign_pres l s₁ f (.lex 0 j) v
      simp only [evalInits, hv]
      cases ha : assign s₁ f (.lex 0 j) v with
      | ok _ s₂ =>
        rw [ha] at h3
        replace h3 : PresL l s₁ s₂ := h3
        have h4 := ih (j + 1) s₂
        exact OPs.trans (h1.trans h3) h4
      | err c s₂ => rw [ha] at h3; exact OP.trans h1 h3
      | throw a b s₂ => rw [ha] at h3; exact OP.trans h1 h3
      | outOfFuel => trivial
    | err c s₁ => rw [hv] at h1; simp only [evalInits, hv]; exact h1
    | throw a b s₁ => rw [hv] at h1; simp only [evalInits, hv]; exact h1
    | outOfFuel => simp only [evalInits, hv]; trivial

theorem bindParams_pres (l : Nat) :
    ∀ (ps : List String) (r : Option String) (vs : List Value) (s : Store) bs s₁,
      bindParams s ps r vs = some (bs, s₁) → PresL l s s₁ := by
  intro ps
  induction ps with
  | nil =>
    intro r vs s bs s₁ h
    cases r with
    | none =>
      cases vs with
      | nil => simp only [bindParams, Option.some.injEq, Prod.mk.injEq] at h; rw [← h.2]; exact PresL.refl l s
      | cons _ _ => simp [bindParams] at h
    | some r =>
      simp only [bindParams, Option.some.injEq, Prod.mk.injEq] at h
      rw [← h.2]; exact allocList_pres l s vs
  | cons x ps ih =>
    intro r vs s bs s₁ h
    cases vs with
    | nil => simp [bindParams] at h
    | cons v vs =>
      simp only [bindParams] at h
      cases hb : bindParams s ps r vs with
      | none => rw [hb] at h; simp at h
      | some p =>
        obtain ⟨bs', s'⟩ := p
        rw [hb] at h
        simp only [Option.some.injEq, Prod.mk.injEq] at h
        rw [← h.2]; exact ih r vs s bs' s' hb

theorem assignByName_pres (l : Nat) (s : Store) (x : String) (v : Value) (ρ : Env) :
    OP l s (assignByName s x v ρ) := by
  unfold assignByName
  repeat' split
  all_goals first
    | exact OP.raise _ _ _ _
    | exact assign_pres _ _ _ _ _
    | exact PresL.set l s _ _ ⟨_, by assumption, rfl⟩

section ev
variable {l : Nat} {ev : Store → Env → Term → Outcome} (hev : ∀ s ρ t, OP l s (ev s ρ t))
include hev

-- `allocPrims` of the 55 primitives must not be unfolded.
seal makeRoot in
theorem applyPrim_pres (ρ : Env) (p : Prim) (vs : List Value) (s : Store) :
    OP l s (applyPrim ev ρ p vs s) := by
  cases p
  case k => simp only [applyPrim]; exact apply_pres _ _ _ _
  all_goals simp only [applyPrim]
  all_goals repeat' split
  all_goals first
    | exact OP.raise _ _ _ _
    | exact makeRoot_pres l s (some [])
    | exact PresL.refl _ _
    | exact hev _ _ _
    | exact apply_pres _ _ _ _
    | exact assignByName_pres _ _ _ _ _
    | exact PresL.set l s _ _ ⟨_, by assumption, rfl⟩
    | exact PresL.alloc l s _

theorem applyPlain_pres (ρ : Env) (fv : Value) (vs : List Value) (s : Store) :
    OP l s (applyPlain ev ρ fv vs s) := by
  unfold applyPlain
  split
  · split
    · split
      · rename_i bs s₁ hb
        exact OP.trans (bindParams_pres l _ _ _ _ _ _ hb) (OP.trans (PresL.alloc l s₁ _) (hev _ _ _))
      · exact OP.raise _ _ _ _
    · exact applyPrim_pres hev _ _ _ _
    · exact OP.raise _ _ _ _
  · exact OP.raise _ _ _ _


theorem callOperative_pres (ρ : Env) (o e : String) (body : Term) (cenv : Env) (ops : Value)
    (s : Store) : OP l s (callOperative ev ρ o e body cenv ops s) := by
  unfold callOperative
  exact OP.trans (PresL.alloc l s _) (hev _ _ _)

theorem callWithValues_pres (ρ : Env) (q : Value) (vs : List Value) (s : Store) :
    OP l s (callWithValues ev ρ q vs s) := by
  unfold callWithValues
  split
  · exact OP.trans (allocList_pres l s vs) (callOperative_pres hev _ _ _ _ _ _ _)
  · exact OP.raise _ _ _ _

theorem applyFn_pres (ρ : Env) (fv : Value) (vs : List Value) (s : Store) :
    OP l s (applyFn ev ρ fv vs s) := by
  unfold applyFn
  split
  · exact OP.trans (allocList_pres l s vs) (callOperative_pres hev _ _ _ _ _ _ _)
  · exact applyPlain_pres hev _ _ _ _

theorem dispatchOn_pres (ρ : Env) (fv ops : Value) (s : Store) :
    OP l s (dispatchOn ev ρ fv ops s) := by
  unfold dispatchOn
  split
  · exact callOperative_pres hev _ _ _ _ _ _ _
  · split
    · rename_i args heq0
      have h2 := evalArgs_pres l (ev := fun s t => ev s ρ t) (fun s t => hev s ρ t)
        (args.map (formTerm s (s.nextFree + 1))) s
      split
      · exact applyFn_pres hev _ _ _ _
      · split
        · rename_i vs s₁ heq
          rw [heq] at h2
          split
          · exact OP.trans h2 (callWithValues_pres hev _ _ _ _)
          · exact OP.trans h2 (applyFn_pres hev _ _ _ _)
        · rename_i o heq
          rw [heq] at h2; exact h2
    · exact OP.raise _ _ _ _

end ev

/-! ## The evaluator -/

theorem eval_pres (l : Nat) : ∀ n s ρ t, OP l s (eval n s ρ t) := by
  intro n
  induction n with
  | zero => intro s ρ t; simp only [eval, OP]
  | succ n ih =>
    intro s ρ t
    have IE : ∀ ρ, ∀ s t, OP l s (eval n s ρ t) := fun ρ s t => ih s ρ t
    cases t with
    | var x =>
      simp only [eval]
      unfold lookup
      repeat' split
      all_goals first
        | exact OP.raise _ _ _ _
        | exact PresL.refl _ _
    | quote d =>
      simp only [eval]
      exact quoteDatum_pres l d s
    | lambda ps r body => simp only [eval]; exact PresL.alloc l s _
    | ite c a b =>
      simp only [eval]
      have h1 := ih s ρ c
      generalize eval n s ρ c = o at h1 ⊢
      rcases o with ⟨v, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · cases v <;> exact OP.trans h1 (ih _ _ _)
      · exact h1
      · exact h1
      · trivial
    | seq ts => simp only [eval]; exact evalSeq_pres l (IE ρ) ts s
    | set x e =>
      simp only [eval]
      have h1 := ih s ρ e
      generalize eval n s ρ e = o at h1 ⊢
      rcases o with ⟨v, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · exact OP.trans h1 (assign_pres l _ _ _ _)
      · exact h1
      · exact h1
      · trivial
    | let_ bs body =>
      simp only [eval]
      have h1 := evalArgs_pres l (IE ρ) (bs.map Prod.snd) s
      generalize evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) = o at h1 ⊢
      rcases o with ⟨vs, s₁⟩ | o
      · exact OP.trans h1 (OP.trans (PresL.alloc l s₁ _) (ih _ _ _))
      · exact h1
    | letrec bs body =>
      simp only [eval]
      generalize hf : s.alloc _ = q
      obtain ⟨f, s₁⟩ := q
      have h0 : PresL l s s₁ := by have := PresL.alloc l s (.env (bs.map (fun b => (b.1, Value.nil))) (childOf s ρ)); rw [hf] at this; exact this
      simp only
      have h1 := evalInits_pres l f (IE f) bs 0 s₁
      generalize evalInits (fun s t => eval n s f t) f 0 s₁ bs = o at h1 ⊢
      rcases o with ⟨vs, s₂⟩ | o
      · exact OP.trans h0 (OP.trans h1 (ih _ _ _))
      · exact OP.trans h0 h1
    | prim name args =>
      simp only [eval]
      split
      · have h1 := evalArgs_pres l (IE ρ) args s
        generalize evalArgs (fun s t => eval n s ρ t) s args = o at h1 ⊢
        rcases o with ⟨vs, s₁⟩ | o
        · exact OP.trans h1 (applyPrim_pres (fun s ρ t => ih s ρ t) _ _ _ _)
        · exact h1
      · exact OP.raise _ _ _ _
    | app f args =>
      simp only [eval]
      have h1 := ih s ρ f
      generalize eval n s ρ f = o at h1 ⊢
      rcases o with ⟨fv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        have h2 := evalArgs_pres l (IE ρ) args s₁
        generalize evalArgs (fun s t => eval n s ρ t) s₁ args = o at h2 ⊢
        rcases o with ⟨vs, s₂⟩ | o
        · exact OP.trans h1 (OP.trans h2 (applyFn_pres (fun s ρ t => ih s ρ t) _ _ _ _))
        · exact OP.trans h1 h2
      · exact h1
      · exact h1
      · trivial
    | «catch» tag body =>
      simp only [eval]
      have h1 := ih s ρ tag
      generalize eval n s ρ tag = o at h1 ⊢
      rcases o with ⟨tv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        have h2 := ih s₁ ρ body
        generalize eval n s₁ ρ body = o2 at h2 ⊢
        rcases o2 with ⟨v, s₂⟩ | ⟨v, s₂⟩ | ⟨t', v, s₂⟩ | _
        · exact OP.trans h1 h2
        · exact OP.trans h1 h2
        · exact OP.trans h1 (by simp only; split <;> exact h2)
        · trivial
      · exact h1
      · exact h1
      · trivial
    | «throw» tag val =>
      simp only [eval]
      have h1 := ih s ρ tag
      generalize eval n s ρ tag = o at h1 ⊢
      rcases o with ⟨tv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        have h2 := ih s₁ ρ val
        generalize eval n s₁ ρ val = o2 at h2 ⊢
        rcases o2 with ⟨v, s₂⟩ | ⟨v, s₂⟩ | ⟨t', v, s₂⟩ | _
        · exact OP.trans h1 h2
        · exact OP.trans h1 h2
        · exact OP.trans h1 h2
        · trivial
      · exact h1
      · exact h1
      · trivial
    | unwindProtect body cleanup =>
      simp only [eval]
      have h1 := ih s ρ body
      generalize eval n s ρ body = o at h1 ⊢
      rcases o with ⟨v, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      all_goals simp only
      all_goals first
        | trivial
        | (have h2 := ih s₁ ρ cleanup
           generalize eval n s₁ ρ cleanup = o2 at h2 ⊢
           rcases o2 with ⟨v2, s₂⟩ | ⟨v2, s₂⟩ | ⟨a2, b2, s₂⟩ | _
           all_goals first
             | trivial
             | exact PresL.trans h1 h2
             | (simp only [afterCleanup]; split <;> exact PresL.trans h1 h2))
    | dynbind bs body =>
      simp only [eval]
      have h1 := evalArgs_pres l (IE ρ) (bs.map Prod.snd) s
      generalize evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) = o at h1 ⊢
      rcases o with ⟨vs, s₁⟩ | o
      · exact OP.trans h1 (OP.trans (dynInstall_pres l ρ _ s₁)
          (mapStore_pres (ih _ _ _) (dynRestore_pres l ρ _)))
      · exact h1
    | handle body cs =>
      simp only [eval]
      have h1 := ih s ρ body
      generalize eval n s ρ body = o at h1 ⊢
      rcases o with ⟨v, s₁⟩ | ⟨c, s₁⟩ | ⟨a', b', s₁⟩ | _
      · exact h1
      · cases handlerFor cs with
        | some p =>
          obtain ⟨x, h⟩ := p
          exact OP.trans h1 (OP.trans (PresL.alloc l s₁ _) (ih _ _ _))
        | none => exact h1
      · exact h1
      · trivial
    | fence caps body =>
      simp only [eval]
      exact mapStore_pres (OP.trans (PresL.mask l s _) (ih _ _ _)) (fun s' => PresL.maskFlags l s' _ _)
    | vau o e body => simp only [eval]; exact PresL.alloc l s _
    | lit v => simp only [eval]; exact PresL.refl l s
    | opapp f ds =>
      simp only [eval]
      have h1 := ih s ρ f
      generalize eval n s ρ f = o at h1 ⊢
      rcases o with ⟨fv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        split
        · exact OP.trans h1 (OP.trans (quoteDatum_pres l _ s₁)
            (callOperative_pres (fun s ρ t => ih s ρ t) _ _ _ _ _ _ _))
        · exact OP.trans h1 (OP.raise _ _ _ _)
      · exact h1
      · exact h1
      · trivial
    | dispatch f ds =>
      simp only [eval]
      have h1 := ih s ρ f
      generalize eval n s ρ f = o at h1 ⊢
      rcases o with ⟨fv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        exact OP.trans h1 (OP.trans (quoteDatum_pres l _ s₁)
          (dispatchOn_pres (fun s ρ t => ih s ρ t) _ _ _ _))
      · exact h1
      · exact h1
      · trivial
    | opappV f ops =>
      simp only [eval]
      have h1 := ih s ρ f
      generalize eval n s ρ f = o at h1 ⊢
      rcases o with ⟨fv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        split
        · exact OP.trans h1 (callOperative_pres (fun s ρ t => ih s ρ t) _ _ _ _ _ _ _)
        · exact OP.trans h1 (OP.raise _ _ _ _)
      · exact h1
      · exact h1
      · trivial
    | step a =>
      simp only [eval]
      split
      · rename_i s₁ hc
        have hs : PresL l s s₁ := by
          have : s₁ = (s.charge 1).1 := by rw [hc]
          subst this; exact fun _ _ h hl => ⟨h, hl⟩
        exact OP.trans hs (ih _ _ _)
      · rename_i s₁ hc
        have : s₁ = (s.charge 1).1 := by rw [hc]
        subst this; exact fun _ _ h hl => ⟨h, hl⟩
    | withFuel a b =>
      simp only [eval]
      have h1 := ih s ρ a
      generalize eval n s ρ a = o at h1 ⊢
      rcases o with ⟨v, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        split
        · exact leaveFence_pres (OP.trans h1 (OP.trans
            (show PresL l s₁ (s₁.enterFence _) from PresL.alloc l s₁ .exhaustion) (ih _ _ _)))
        · exact OP.trans h1 (OP.raise _ _ _ _)
      · exact h1
      · exact h1
      · trivial
    | dispatchV p f ops =>
      simp only [eval]
      have h1 := ih s ρ f
      generalize eval n s ρ f = o at h1 ⊢
      rcases o with ⟨fv, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · simp only
        exact OP.trans (s₁ := s₁.payAs p) h1 (dispatchOn_pres (fun s ρ t => ih s ρ t) _ _ _ _)
      · exact h1
      · exact h1
      · trivial
    | orElse a b =>
      simp only [eval]
      have h1 := ih s ρ a
      generalize eval n s ρ a = o at h1 ⊢
      rcases o with ⟨v, s₁⟩ | ⟨v, s₁⟩ | ⟨a', b', s₁⟩ | _
      · cases v <;> first | exact OP.trans h1 (ih _ _ _) | exact h1
      · exact h1
      · exact h1
      · trivial

theorem evalArgs_length {ev : Store → Term → Outcome} :
    ∀ ts s vs s', evalArgs ev s ts = .ok vs s' → vs.length = ts.length := by
  intro ts
  induction ts with
  | nil => intro s vs s' h; simp only [evalArgs, Outcomes.ok.injEq] at h; rw [← h.1]; rfl
  | cons t ts ih =>
    intro s vs s' h
    cases hv : ev s t with
    | ok v s₁ =>
      simp only [evalArgs, hv] at h
      cases ha : evalArgs ev s₁ ts with
      | ok vs₂ s₂ =>
        rw [ha] at h
        simp only [Outcomes.ok.injEq] at h
        rw [← h.1]; simp [ih _ _ _ ha]
      | stop o => rw [ha] at h; simp at h
    | err c s₁ => simp only [evalArgs, hv] at h; simp at h
    | throw a b s₁ => simp only [evalArgs, hv] at h; simp at h
    | outOfFuel => simp only [evalArgs, hv] at h; simp at h

theorem bindParams_zip (s : Store) :
    ∀ (xs : List String) (vs : List Value), xs.length = vs.length →
      bindParams s xs none vs = some (xs.zip vs, s) := by
  intro xs
  induction xs with
  | nil =>
    intro vs h
    cases vs with
    | nil => rfl
    | cons _ _ => simp at h
  | cons x xs ih =>
    intro vs h
    cases vs with
    | nil => simp at h
    | cons v vs =>
      simp only [List.length_cons, Nat.add_right_cancel_iff] at h
      simp [bindParams, ih vs h]

/-- T2 (#923). -/
theorem letIsParallel : Lamedh.Spec.LetIsParallel := by
  intro n s ρ xs es b hlen
  have hm : (xs.zip es).map Prod.snd = es := List.map_snd_zip (by omega)
  have hf : (xs.zip es).map Prod.fst = xs := List.map_fst_zip (by omega)
  cases n with
  | zero => simp [eval]
  | succ k =>
    by_cases hk : k = 0
    · subst hk
      cases es with
      | nil => simp [eval, evalArgs]
      | cons e es => simp [eval, hm, evalArgs]
    · have hlam : eval k s ρ (.lambda xs none b) =
          .ok (.loc s.nextFree) (s.alloc (.closure xs none b ρ)).2 := by
        cases k with
        | zero => exact absurd rfl hk
        | succ k => simp [eval, Store.alloc_fst]
      have hcl : (s.alloc (.closure xs none b ρ)).2.cells s.nextFree
          = some (.closure xs none b ρ) := by simp [Store.alloc_cells]
      have hlt : s.nextFree < (s.alloc (.closure xs none b ρ)).2.nextFree := by
        simp [Store.alloc_nextFree]
      simp only [eval, hm, hf, hlam]
      have h1 := evalArgs_pres s.nextFree (ev := fun s t => eval k s ρ t)
        (fun s t => eval_pres _ k s ρ t) es (s.alloc (.closure xs none b ρ)).2
      generalize hg : evalArgs (fun s t => eval k s ρ t) (s.alloc (.closure xs none b ρ)).2 es = o
      rw [hg] at h1
      rcases o with ⟨vs, s₂⟩ | o
      · obtain ⟨hc2, _⟩ := h1 (.closure xs none b ρ) rfl hcl hlt
        have hl := evalArgs_length _ _ _ _ hg
        simp only [applyFn, applyPlain, valuesOperative, operativeOf, underlying, hc2, bindParams_zip s₂ xs vs (by omega)]
      · rfl

end LamedhTest.LetParallel
