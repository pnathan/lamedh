import Lamedh
import LamedhTest.Eval

namespace LamedhTest.CEK

open Lamedh

/-! ## What evaluation keeps of a store -/

/-- `x` is bound in a frame. -/
def Has (x : String) (bs : List (String × Value)) : Prop := (nameGet x bs).isSome

/-- Every frame of `s` is a frame of `s'` with the same link, and has every
name it had. -/
def Ext (s s' : Store) : Prop :=
  ∀ l bs k, s.cells l = some (.env bs k) →
    ∃ bs', s'.cells l = some (.env bs' k) ∧ ∀ x, Has x bs → Has x bs'

/-- `s'` is a store evaluation may reach from `s`. -/
def Good (s s' : Store) : Prop := s'.Closed ∧ Ext s s'

/-- `o` completed, in a store that is `Good`. -/
def GoodO (s : Store) : Outcome → Prop
  | .ok _ s' | .err _ s' | .throw _ _ s' => Good s s'
  | .outOfFuel => False

theorem Ext.refl (s : Store) : Ext s s := fun _ bs _ h => ⟨bs, h, fun _ h => h⟩

theorem Ext.trans {a b c : Store} (h₁ : Ext a b) (h₂ : Ext b c) : Ext a c := by
  intro l bs k h
  obtain ⟨bs₁, h₃, h₄⟩ := h₁ l bs k h
  obtain ⟨bs₂, h₅, h₆⟩ := h₂ l bs₁ k h₃
  exact ⟨bs₂, h₅, fun x hx => h₆ x (h₄ x hx)⟩

theorem Ext.isEnv {a b : Store} (h : Ext a b) {ρ : Env} (hρ : a.IsEnv ρ) : b.IsEnv ρ := by
  obtain ⟨bs, k, hc⟩ := hρ
  obtain ⟨bs', hc', _⟩ := h ρ bs k hc
  exact ⟨bs', k, hc'⟩

theorem Ext.rootOf {a b : Store} (h : Ext a b) {ρ : Env} (hρ : a.IsEnv ρ) :
    rootOf b ρ = rootOf a ρ := by
  obtain ⟨bs, k, hc⟩ := hρ
  obtain ⟨bs', hc', _⟩ := h ρ bs k hc
  simp only [Lamedh.rootOf, hc, hc']
  cases k <;> rfl

theorem Good.refl {s : Store} (h : s.Closed) : Good s s := ⟨h, Ext.refl s⟩

theorem Good.trans {a b c : Store} (h₁ : Good a b) (h₂ : Good b c) : Good a c :=
  ⟨h₂.1, h₁.2.trans h₂.2⟩

theorem GoodO.trans {a b : Store} {o : Outcome} (h₁ : Good a b) (h₂ : GoodO b o) : GoodO a o := by
  cases o <;> first | exact h₂ | exact h₁.trans h₂

theorem GoodO.ne {s : Store} {o : Outcome} (h : GoodO s o) : o ≠ .outOfFuel := by
  intro he; subst he; exact h

/-- Only the cells and `nextFree` matter. -/
theorem Good.congr {s a b : Store} (h : Good s a) (hc : b.cells = a.cells)
    (hn : b.nextFree = a.nextFree) : Good s b := by
  obtain ⟨⟨h₁, h₂, h₃, h₄⟩, h₅⟩ := h
  refine ⟨⟨?_, ?_, ?_, ?_⟩, ?_⟩
  · intro n; rw [hn, hc]; exact h₁ n
  · intro l bs p r; unfold Store.IsEnv; rw [hc]; exact h₂ l bs p r
  · intro l ps r body ρ; unfold Store.IsEnv; rw [hc]; exact h₃ l ps r body ρ
  · intro l o e body ρ; unfold Store.IsEnv; rw [hc]; exact h₄ l o e body ρ
  · intro l bs k; rw [hc]; exact h₅ l bs k

/-- The environments a new cell refers to exist. -/
def CellOk (s : Store) : Cell → Prop
  | .env _ (.child _ r) => s.IsEnv r
  | .closure _ _ _ ρ => s.IsEnv ρ
  | .operative _ _ _ ρ => s.IsEnv ρ
  | _ => True

theorem alloc_ext {s : Store} (h : s.Closed) (c : Cell) : Ext s (s.alloc c).2 := by
  intro l bs k hl
  refine ⟨bs, ?_, fun _ h => h⟩
  have : l ≠ s.nextFree := by
    intro he
    rw [h.fresh l (by omega)] at hl; cases hl
  simp [Store.alloc_cells, this, hl]

theorem alloc_good {s : Store} (h : s.Closed) (c : Cell) (hc : CellOk s c) :
    Good s (s.alloc c).2 := by
  have hx := alloc_ext h c
  refine ⟨⟨?_, ?_, ?_, ?_⟩, hx⟩
  · exact fun n hn => Store.cells_ge _ hn
  · intro l bs p r hl
    simp only [Store.alloc_cells] at hl
    split at hl
    · cases hl; exact hx.isEnv hc
    · exact hx.isEnv (h.root l bs p r hl)
  · intro l ps r body ρ hl
    simp only [Store.alloc_cells] at hl
    split at hl
    · cases hl; exact hx.isEnv hc
    · exact hx.isEnv (h.closure l ps r body ρ hl)
  · intro l o e body ρ hl
    simp only [Store.alloc_cells] at hl
    split at hl
    · cases hl; exact hx.isEnv hc
    · exact hx.isEnv (h.operative l o e body ρ hl)

theorem alloc_isEnv (s : Store) (bs k) :
    (s.alloc (.env bs k)).2.IsEnv (s.alloc (.env bs k)).1 := ⟨bs, k, by simp [Store.alloc_cells, Store.alloc_fst]⟩

theorem set_isEnv {s : Store} {l : Nat} {bs' k}
    {ρ : Env} (h : s.IsEnv ρ) : (s.set l (.env bs' k)).IsEnv ρ := by
  obtain ⟨cs, j, hc⟩ := h
  by_cases he : ρ = l
  · subst he; exact ⟨bs', k, Store.set_cells_self hc _⟩
  · exact ⟨cs, j, by rw [s.set_cells_ne _ he, hc]⟩

/-- A frame may be given any bindings. -/
theorem set_closed {s : Store} (h : s.Closed) {l : Nat} {bs bs' k}
    (hl : s.cells l = some (.env bs k)) : (s.set l (.env bs' k)).Closed := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · exact fun n hge => Store.cells_ge _ hge
  · intro m cs p r hm
    rw [s.set_cells _ _ (Store.lt_of_cells hl)] at hm
    split at hm
    · cases hm; exact set_isEnv (h.root l bs p r hl)
    · exact set_isEnv (h.root m cs p r hm)
  · intro m ps r body ρ hm
    rw [s.set_cells _ _ (Store.lt_of_cells hl)] at hm
    split at hm
    · cases hm
    · exact set_isEnv (h.closure m ps r body ρ hm)
  · intro m o e body ρ hm
    rw [s.set_cells _ _ (Store.lt_of_cells hl)] at hm
    split at hm
    · cases hm
    · exact set_isEnv (h.operative m o e body ρ hm)

theorem set_good {s : Store} (h : s.Closed) {l : Nat} {bs bs' k}
    (hl : s.cells l = some (.env bs k)) (hn : ∀ x, Has x bs → Has x bs') :
    Good s (s.set l (.env bs' k)) := by
  refine ⟨set_closed h hl, ?_⟩
  intro m cs j hm
  by_cases he : m = l
  · subst he; rw [hl] at hm; cases hm
    exact ⟨bs', Store.set_cells_self hl _, hn⟩
  · exact ⟨cs, by rw [s.set_cells_ne _ he, hm], fun _ h => h⟩

/-- The contents of an array or a hash table may change. -/
theorem box_good {s : Store} (h : s.Closed) {l : Nat} {c d : Cell} (hl : s.cells l = some d)
    (hd : ∀ bs k, d ≠ .env bs k)
    (hc : (∃ t vs, c = .array t vs) ∨ ∃ t, c = .table t) : Good s (s.set l c) := by
  have hx : Ext s (s.set l c) := by
    intro m cs j hm
    have he : m ≠ l := by
      intro he; subst he; rw [hl] at hm; exact hd cs j (Option.some.inj hm)
    exact ⟨cs, by rw [s.set_cells_ne _ he, hm], fun _ h => h⟩
  have key : ∀ m c', (s.set l c).cells m = some c' → c' = c ∨ s.cells m = some c' := by
    intro m c' hm
    rw [s.set_cells _ _ (Store.lt_of_cells hl)] at hm
    split at hm
    · exact .inl (Option.some.inj hm).symm
    · exact .inr hm
  refine ⟨⟨fun n hge => Store.cells_ge _ hge, ?_, ?_, ?_⟩, hx⟩
  · intro m bs p r hm
    rcases key _ _ hm with he | hm
    · rcases hc with ⟨_, _, rfl⟩ | ⟨_, rfl⟩ <;> cases he
    · exact hx.isEnv (h.root m bs p r hm)
  · intro m ps r body ρ hm
    rcases key _ _ hm with he | hm
    · rcases hc with ⟨_, _, rfl⟩ | ⟨_, rfl⟩ <;> cases he
    · exact hx.isEnv (h.closure m ps r body ρ hm)
  · intro m o e body ρ hm
    rcases key _ _ hm with he | hm
    · rcases hc with ⟨_, _, rfl⟩ | ⟨_, rfl⟩ <;> cases he
    · exact hx.isEnv (h.operative m o e body ρ hm)

/-- An environment has a root, which is an environment. -/
theorem rootOf_env {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) :
    ∃ r, rootOf s ρ = some r ∧ s.IsEnv r := by
  obtain ⟨bs, k, hc⟩ := hρ
  cases k with
  | root g => exact ⟨ρ, by simp [Lamedh.rootOf, hc], bs, _, hc⟩
  | child p r => exact ⟨r, by simp [Lamedh.rootOf, hc], h.root ρ bs p r hc⟩

theorem childOk {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) (bs) :
    CellOk s (.env bs (childOf s ρ)) := by
  obtain ⟨r, hr, he⟩ := rootOf_env h hρ
  simp only [childOf, hr, Option.getD, CellOk]; exact he

/-! ### Names of a frame -/

theorem has_nameSet (x y : String) (v : Value) (bs) :
    Has x (nameSet y v bs) ↔ x = y ∨ Has x bs := by
  induction bs with
  | nil => simp [Has, nameSet, nameGet]
  | cons b bs ih =>
    obtain ⟨z, w⟩ := b
    simp only [Has, nameSet] at ih ⊢
    by_cases h₁ : y = z
    · subst h₁; simp only [ite_true, nameGet]
      by_cases h₂ : x = y <;> simp [h₂]
    · simp only [ite_eq_right h₁, nameGet]
      by_cases h₂ : x = z
      · simp [h₂]
      · simp only [ite_eq_right h₂]; exact ih

theorem nameGet_nameDel_ne {x y : String} (h : x ≠ y) (bs) :
    nameGet x (nameDel y bs) = nameGet x bs := by
  induction bs with
  | nil => rfl
  | cons b bs ih =>
    obtain ⟨z, w⟩ := b
    simp only [nameDel]
    by_cases h₁ : y = z
    · subst h₁; simp [nameGet, h]
    · simp only [ite_eq_right h₁, nameGet, ih]

theorem has_slotSet {bs j v bs'} (h : slotSet bs j v = some bs') (x : String) :
    Has x bs → Has x bs' := by
  induction bs generalizing j bs' with
  | nil => cases h
  | cons b bs ih =>
    obtain ⟨z, w⟩ := b
    cases j with
    | zero =>
      simp only [slotSet, Option.some.injEq] at h; subst h
      simp only [Has, nameGet]; split <;> simp
    | succ j =>
      simp only [slotSet] at h
      split at h
      · rename_i bs₁ h₁; cases h
        simp only [Has, nameGet]
        split
        · simp
        · exact ih h₁
      · cases h

/-! ## Helpers of the evaluator -/

theorem raise_good {s : Store} (h : s.Closed) (m : String) (c : ErrorClass) :
    GoodO s (raise m s c) :=
  alloc_good h _ trivial

theorem setFlag_good {s : Store} (h : s.Closed) (f : String) : Good s (s.setFlag f) := by
  unfold Store.setFlag; split
  · exact Good.refl h
  · exact (Good.refl h).congr rfl rfl

theorem quoteDatum_good (d : Datum.Datum) : ∀ {s : Store}, s.Closed → Good s (quoteDatum s d).2 := by
  induction d with
  | cons a d iha ihd =>
    intro s h
    have h₁ := iha h
    have h₂ := ihd h₁.1
    exact (h₁.trans h₂).trans (alloc_good h₂.1 _ trivial)
  | str x => intro s h; exact alloc_good h _ trivial
  | float x wide =>
    intro s h
    simp only [quoteDatum]
    split
    · exact setFlag_good h _
    · exact Good.refl h
  | array d ih => intro s h; exact (ih h).trans (alloc_good (ih h).1 _ trivial)
  | record b d ih => intro s h; exact (ih h).trans (alloc_good (ih h).1 _ trivial)
  | _ => intro s h; exact Good.refl h

theorem allocList_good (vs : List Value) : ∀ {s : Store}, s.Closed → Good s (allocList s vs).2 := by
  induction vs with
  | nil => intro s h; exact Good.refl h
  | cons v vs ih => intro s h; exact (ih h).trans (alloc_good (ih h).1 _ trivial)

theorem allocCode_good (cs : List CodeCell) :
    ∀ {s : Store}, s.Closed → Good s (allocCode s cs) := by
  induction cs with
  | nil => intro s h; exact Good.refl h
  | cons c cs ih =>
    intro s h
    have h₁ := alloc_good h c.cell (by cases c <;> trivial)
    exact h₁.trans (ih h₁.1)

theorem bindParams_good {ps r vs} : ∀ {s : Store} {bs s₁}, s.Closed →
    bindParams s ps r vs = some (bs, s₁) → Good s s₁ := by
  induction ps generalizing vs with
  | nil =>
    intro s bs s₁ h hb
    cases r with
    | none =>
      cases vs with
      | nil => simp only [bindParams, Option.some.injEq, Prod.mk.injEq] at hb
               rw [← hb.2]; exact Good.refl h
      | cons => cases hb
    | some r =>
      simp only [bindParams, Option.some.injEq, Prod.mk.injEq] at hb
      rw [← hb.2]; exact allocList_good vs h
  | cons x xs ih =>
    intro s bs s₁ h hb
    cases vs with
    | nil => cases hb
    | cons v vs =>
      simp only [bindParams] at hb
      split at hb
      · rename_i heq; cases hb; exact ih h heq
      · cases hb

theorem lookup_good {s : Store} (h : s.Closed) (ρ : Env) (x : Var) : GoodO s (lookup s ρ x) := by
  unfold lookup
  repeat' split
  all_goals first | exact raise_good h _ _ | exact Good.refl h

theorem assign_good {s : Store} (h : s.Closed) (ρ : Env) (x : Var) (v : Value) :
    GoodO s (assign s ρ x v) := by
  unfold assign
  repeat' split
  all_goals first
    | exact raise_good h _ _
    | (rename_i hc _ _ hs; exact set_good h hc (fun x => has_slotSet hs x))
    | (rename_i hc; exact set_good h hc (fun x hx => (has_nameSet ..).2 (.inr hx)))

theorem arithFold_good (nm op ex) (vs : List Value) : ∀ (acc) {s : Store}, s.Closed →
    GoodO s (arithFold nm op ex acc vs s) := by
  induction vs with
  | nil => intro acc s h; exact Good.refl h
  | cons v vs ih =>
    intro acc s h
    cases v with
    | int x =>
      simp only [arithFold]
      have : Good s (if stepOverflows op ex acc x then s.setFlag "OVERFLOW" else s) := by
        split
        · unfold Store.setFlag; split
          · exact Good.refl h
          · exact (Good.refl h).congr rfl rfl
        · exact Good.refl h
      exact GoodO.trans this (ih _ this.1)
    | _ => exact raise_good h _ _

theorem sizedArith_good (nm f) (vs : List Value) {s : Store} (h : s.Closed) :
    GoodO s (sizedArith nm f vs s) := by
  unfold sizedArith
  split
  · exact raise_good h _ _
  · show Good s _
    split
    · exact setFlag_good h _
    · exact Good.refl h

theorem arith_good (nm k k32 z) {i : List Value → Store → Outcome} {s : Store} (h : s.Closed)
    (hi : ∀ vs, GoodO s (i vs s)) (vs : List Value) : GoodO s (arith nm k k32 z i vs s) := by
  unfold arith
  repeat' split
  all_goals first
    | exact sizedArith_good _ _ _ h
    | exact Good.refl h
    | exact raise_good h _ _
    | exact hi _

theorem subInts_good (vs : List Value) {s : Store} (h : s.Closed) : GoodO s (subInts vs s) := by
  unfold subInts
  repeat' split
  all_goals first
    | exact raise_good h _ _
    | exact arithFold_good _ _ _ _ _ h
    | exact setFlag_good h _
    | exact Good.refl h

theorem flagOp_good (a b : String) {k : Store → String → Outcome} {s : Store} (h : s.Closed)
    (hk : ∀ f, GoodO s (k s f)) (vs : List Value) : GoodO s (flagOp a b k vs s) := by
  unfold flagOp
  repeat' split
  all_goals first | exact raise_good h _ _ | exact hk _

theorem charge_good {s : Store} (h : s.Closed) (n : Nat) : Good s (s.charge n).1 :=
  (Good.refl h).congr rfl rfl

theorem kapply_good (p : KPrim) (vs : List Value) {s : Store} (h : s.Closed) :
    GoodO s (p.apply vs s) := by
  unfold KPrim.apply
  generalize p.out vs s = r
  cases r <;> simp only [KOut.run]
  case val => exact Good.refl h
  case wrapped => exact setFlag_good h _
  case budgetEnter => exact (alloc_good h (.array .any _) trivial).congr rfl rfl
  case write | payer | prices | budgetLeave => exact (Good.refl h).congr rfl rfl
  case charge n =>
    split
    all_goals
      rename_i s₁ hc
      have g : Good s s₁ := by
        have : s₁ = (s.charge n).1 := by rw [hc]
        subst this; exact charge_good h n
      exact g
  case fuel n v =>
    cases n with
    | none => exact (Good.refl h).congr rfl rfl
    | some n =>
      simp only
      split
      · exact (alloc_good h .exhaustion trivial).congr rfl rfl
      · exact (Good.refl h).congr rfl rfl
  case fail => exact raise_good h _ _
  case list vs => exact allocList_good vs h
  case datum d => exact quoteDatum_good d h
  case code cs v => exact allocCode_good cs h
  case renamed =>
    split
    · exact alloc_good h _ (h.operative _ _ _ _ _ (by assumption))
    · exact raise_good h _ _
  case setArray =>
    split
    · exact box_good h (by assumption) (fun _ _ => Cell.noConfusion) (.inl ⟨_, _, rfl⟩)
    · exact raise_good h _ _
  case setTable =>
    split
    · exact box_good h (by assumption) (fun _ _ => Cell.noConfusion) (.inr ⟨_, rfl⟩)
    · exact raise_good h _ _
  all_goals exact alloc_good h _ trivial

theorem enterFence_good {s : Store} (h : s.Closed) (u : Nat) : Good s (s.enterFence u) :=
  (alloc_good h .exhaustion trivial).congr rfl rfl

theorem leaveFence_good {s₀ : Store} {b : Budget} {g : Nat} {o : Outcome} (h : GoodO s₀ o) :
    GoodO s₀ (leaveFence b g o) := by
  cases o with
  | throw t v s =>
    have h : Good s₀ s := h
    have h' : Good s₀ (s.leaveFence b g) := h.congr rfl rfl
    simp only [leaveFence]
    split
    · exact GoodO.trans h' (raise_good h'.1 _ _)
    · exact h'
  | outOfFuel => exact h
  | _ => exact Good.congr h rfl rfl

theorem primApply_good (p : Prim) (vs : List Value) {s : Store} (h : s.Closed) :
    GoodO s (p.apply vs s) := by
  cases p <;> simp only [Prim.apply]
  case k => exact kapply_good _ _ h
  case add | mul => exact arith_good _ _ _ _ h (fun _ => arithFold_good _ _ _ _ _ h) _
  case sub => exact arith_good _ _ _ _ h (fun _ => subInts_good _ h) _
  case setFlag => apply flagOp_good _ _ h; intro f; exact setFlag_good h f
  case clearFlag => apply flagOp_good _ _ h; intro f; exact (Good.refl h).congr rfl rfl
  case flagSetP => apply flagOp_good _ _ h; intro f; exact Good.refl h
  all_goals
    try unfold carCdr
    try unfold lessChain
    try unfold numEqChain
    repeat' split
    all_goals first
      | exact raise_good h _ _
      | exact Good.refl h
      | exact alloc_good h _ trivial
      | exact (Good.refl h).congr rfl rfl

theorem allocPrims_good (ps : List Prim) : ∀ {s : Store}, s.Closed → Good s (allocPrims s ps).2 := by
  induction ps with
  | nil => intro s h; exact Good.refl h
  | cons p ps ih =>
    intro s h
    have h₁ : Good s (s.alloc (.prim p)).2 := alloc_good h _ trivial
    exact h₁.trans (ih h₁.1)

theorem makeRoot_good {s : Store} (h : s.Closed) (g) :
    Good s (makeRoot s g).2 ∧ (makeRoot s g).2.IsEnv (makeRoot s g).1 := by
  have h₁ := allocPrims_good Prim.all h
  unfold makeRoot
  revert h₁
  generalize allocPrims s Prim.all = p
  obtain ⟨bs, s₁⟩ := p
  intro h₁
  exact ⟨h₁.trans (alloc_good h₁.1 (.env _ (.root g)) trivial), alloc_isEnv ..⟩

theorem envOf_env {s : Store} {v : Value} {l : Env} (h : envOf s v = some l) : s.IsEnv l := by
  unfold envOf at h
  repeat' split at h
  all_goals first | (cases h; done) | (cases h; exact ⟨_, _, by assumption⟩)

theorem frameOf_env {s : Store} {x : String} : ∀ {n ρ f}, frameOf s x n ρ = some f → s.IsEnv f := by
  intro n
  induction n with
  | zero => intro ρ f h; cases h
  | succ n ih =>
    intro ρ f h
    simp only [frameOf] at h
    repeat' split at h
    all_goals first | (cases h; done) | exact ih h | (cases h; exact ⟨_, _, by assumption⟩)

theorem assignByName_good {s : Store} (h : s.Closed) (x : String) (v : Value) (ρ : Env) :
    GoodO s (assignByName s x v ρ) := by
  unfold assignByName
  repeat' split
  all_goals first
    | exact raise_good h _ _
    | exact assign_good h _ _ _
    | exact set_good h (by assumption) (fun x hx => (has_nameSet ..).2 (.inr hx))

-- `allocPrims` of the 55 primitives must not be unfolded.
seal makeRoot in
/-- A primitive that evaluates nothing. -/
theorem applyPrim_good {s : Store} (h : s.Closed) {ρ : Env} {p : Prim} {vs : List Value}
    (he : enterEval s ρ p vs = none) (ev) :
    applyPrim ev ρ p vs s = applyPrim noEval ρ p vs s ∧ GoodO s (applyPrim noEval ρ p vs s) := by
  cases p
  case eval =>
    simp only [applyPrim]
    split
    · cases he
    · simp only [enterEval] at he
      split
      · rename_i hl; rw [hl] at he; cases he
      · exact ⟨rfl, raise_good h _ _⟩
    · exact ⟨rfl, raise_good h _ _⟩
  case k p => simp only [applyPrim]; exact ⟨trivial, primApply_good _ _ h⟩
  all_goals refine ⟨rfl, ?_⟩
  all_goals simp only [applyPrim]
  all_goals first
    | exact primApply_good _ _ h
    | (repeat' split
       all_goals first
        | exact raise_good h _ _
        | exact (makeRoot_good h _).1
        | exact Good.refl h
        | exact assignByName_good h _ _ _
        | exact alloc_good h _ (childOk h (envOf_env (by assumption)) _)
        | exact set_good h (by assumption) (fun x hx => (has_nameSet ..).2 (.inr hx)))

theorem applyPrim_eval {s : Store} (h : s.Closed) {ρ : Env} (hρ : s.IsEnv ρ) {p : Prim}
    {vs : List Value} {c : Config} (he : enterEval s ρ p vs = some c) (ev) :
    applyPrim ev ρ p vs s = ev c.store c.env c.term ∧ c.store = s ∧ c.Ok := by
  unfold enterEval at he
  repeat' split at he
  all_goals first | cases he | skip
  · exact ⟨rfl, rfl, h, hρ⟩
  · rename_i hl
    exact ⟨by simp only [applyPrim, hl]; rfl, rfl, h, envOf_env hl⟩

/-! ## Restore frames -/

/-- The cell `c` has contents in `s`. -/
def Pres (s : Store) (c : Env × String) : Prop :=
  ∃ bs k, s.cells c.1 = some (.env bs k) ∧ Has c.2 bs

theorem Ext.pres {a b : Store} (h : Ext a b) {c} (hc : Pres a c) : Pres b c := by
  obtain ⟨bs, k, h₁, h₂⟩ := hc
  obtain ⟨bs', h₃, h₄⟩ := h _ _ _ h₁
  exact ⟨bs', k, h₃, h₄ _ h₂⟩

theorem nameSet_comm {x y : String} (h : x ≠ y) (v w : Value) {bs} (hx : Has x bs) :
    nameSet y w (nameSet x v bs) = nameSet x v (nameSet y w bs) := by
  induction bs with
  | nil => simp [Has, nameGet] at hx
  | cons b bs ih =>
    obtain ⟨z, u⟩ := b
    by_cases h₁ : x = z
    · subst h₁; simp [nameSet, Ne.symm h]
    · have : Has x bs := by simpa [Has, nameGet, h₁] using hx
      by_cases h₂ : y = z
      · subst h₂; simp [nameSet, h]
      · simp [nameSet, h₁, h₂, ih this]

theorem nameDel_nameSet_ne {x y : String} (h : x ≠ y) (v : Value) (bs) :
    nameDel y (nameSet x v bs) = nameSet x v (nameDel y bs) := by
  induction bs with
  | nil => simp [nameSet, nameDel, Ne.symm h]
  | cons b bs ih =>
    obtain ⟨z, u⟩ := b
    by_cases h₁ : x = z
    · subst h₁; simp [nameSet, nameDel, Ne.symm h]
    · by_cases h₂ : y = z
      · subst h₂; simp [nameSet, nameDel, h]
      · simp [nameSet, nameDel, h₁, h₂, ih]

theorem nameSet_nameSet (x : String) (v w : Value) (bs) :
    nameSet x w (nameSet x v bs) = nameSet x w bs := by
  induction bs with
  | nil => simp [nameSet]
  | cons b bs ih =>
    obtain ⟨z, u⟩ := b
    by_cases h₁ : x = z <;> simp [nameSet, h₁, ih]

theorem nameDel_nameSet (x : String) (v : Value) {bs} (hx : Has x bs) :
    nameDel x (nameSet x v bs) = nameDel x bs := by
  induction bs with
  | nil => simp [Has, nameGet] at hx
  | cons b bs ih =>
    obtain ⟨z, u⟩ := b
    by_cases h₁ : x = z
    · simp [nameSet, nameDel, h₁]
    · have : Has x bs := by simpa [Has, nameGet, h₁] using hx
      simp [nameSet, nameDel, h₁, ih this]

/-- What putting a save back does to the bindings of its frame. -/
def Save.act (e : Save) (bs : List (String × Value)) : List (String × Value) :=
  match e.old with
  | some v => nameSet e.name v bs
  | none => nameDel e.name bs

theorem put_env {e : Save} {s : Store} {bs k} (h : s.cells e.root = some (.env bs k)) :
    e.put s = s.set e.root (.env (Save.act e bs) k) := by
  simp only [Save.put, h, Save.act]; cases e.old <;> rfl

theorem put_other {e : Save} {s : Store} (h : ∀ bs k, s.cells e.root ≠ some (.env bs k)) :
    e.put s = s := by
  unfold Save.put; split
  · rename_i hc; exact absurd hc (h _ _)
  · rfl

/-- An older save of the same cell overwrites a newer one. -/
theorem put_collapse {d e : Save} {s : Store} (hc : d.cell = e.cell) {v} (he : e.old = some v)
    (hp : Pres s e.cell) : d.put (e.put s) = d.put s := by
  obtain ⟨bs, k, h₁, h₂⟩ := hp
  obtain ⟨hr, hn⟩ := Prod.mk.inj hc
  simp only [Save.cell] at h₁ h₂
  have h₃ : (s.set e.root (.env (Save.act e bs) k)).cells d.root = some (.env (Save.act e bs) k) := by
    rw [hr]; exact Store.set_cells_self h₁ _
  rw [put_env h₁, put_env h₃, put_env (by rw [hr]; exact h₁), hr, Store.set_set]
  congr 2
  unfold Save.act; rw [he, hn]
  cases d.old with
  | some w => exact nameSet_nameSet ..
  | none => exact nameDel_nameSet _ _ h₂

/-- Saves of different cells commute, when one keeps a cell that is there. -/
theorem put_comm {d e : Save} {s : Store} (hc : d.cell ≠ e.cell) {v} (he : e.old = some v)
    (hp : Pres s e.cell) : d.put (e.put s) = e.put (d.put s) := by
  obtain ⟨bs, k, h₁, h₂⟩ := hp
  simp only [Save.cell] at h₁ h₂
  rw [put_env h₁]
  by_cases hr : d.root = e.root
  · have hn : e.name ≠ d.name := by
      intro hn; exact hc (by simp [Save.cell, hr, hn])
    have h₃ : (s.set e.root (.env (Save.act e bs) k)).cells d.root =
        some (.env (Save.act e bs) k) := by rw [hr]; exact Store.set_cells_self h₁ _
    have h₄ : (s.set d.root (.env (Save.act d bs) k)).cells e.root =
        some (.env (Save.act d bs) k) := by rw [hr]; exact Store.set_cells_self h₁ _
    have h₅ : d.put s = s.set d.root (.env (Save.act d bs) k) := put_env (by rw [hr]; exact h₁)
    rw [put_env h₃, h₅, put_env h₄, hr, Store.set_set, Store.set_set]
    congr 2
    unfold Save.act; rw [he]
    cases d.old with
    | some w => exact nameSet_comm hn v w h₂
    | none => exact nameDel_nameSet_ne hn v bs
  · by_cases hd : ∃ cs j, s.cells d.root = some (.env cs j)
    · obtain ⟨cs, j, hd⟩ := hd
      have h₃ : (s.set e.root (.env (Save.act e bs) k)).cells d.root = some (.env cs j) := by
        rw [Store.set_cells_ne _ _ hr, hd]
      have h₄ : (s.set d.root (.env (Save.act d cs) j)).cells e.root = some (.env bs k) := by
        rw [Store.set_cells_ne _ _ (Ne.symm hr), h₁]
      rw [put_env h₃, put_env hd, put_env h₄, Store.set_comm s (Ne.symm hr)]
    · have hd' : ∀ cs j, s.cells d.root ≠ some (.env cs j) := fun cs j h => hd ⟨cs, j, h⟩
      rw [put_other hd', put_env h₁]
      apply put_other
      intro cs j; rw [Store.set_cells_ne _ _ hr]; exact hd' cs j

/-- A frame survives a restore with its link and every name not deleted. -/
theorem restoreAll_env (E : List Save) {s : Store} {l bs k} (h : s.cells l = some (.env bs k)) :
    ∃ bs', (restoreAll E s).cells l = some (.env bs' k) ∧
      ∀ x, (∀ e ∈ E, e.cell = (l, x) → e.old ≠ none) → Has x bs → Has x bs' := by
  induction E with
  | nil => exact ⟨bs, h, fun _ _ h => h⟩
  | cons e E ih =>
    obtain ⟨bs₁, h₁, h₂⟩ := ih
    simp only [restoreAll]
    by_cases hr : e.root = l
    · subst hr
      refine ⟨Save.act e bs₁, by rw [put_env h₁]; exact Store.set_cells_self h₁ _, ?_⟩
      intro x hx hb
      have h₃ := h₂ x (fun e he => hx e (List.mem_cons_of_mem _ he)) hb
      have h₄ := hx e List.mem_cons_self
      unfold Save.act
      cases ho : e.old with
      | some v => exact (has_nameSet ..).2 (.inr h₃)
      | none =>
        have : x ≠ e.name := by
          intro hn; exact h₄ (by simp [Save.cell, hn]) ho
        unfold Has; simp only [nameGet_nameDel_ne this]; exact h₃
    · refine ⟨bs₁, ?_, fun x hx hb => h₂ x (fun e he => hx e (List.mem_cons_of_mem _ he)) hb⟩
      by_cases he : ∃ cs j, (restoreAll E s).cells e.root = some (.env cs j)
      · obtain ⟨cs, j, he⟩ := he
        rw [put_env he, Store.set_cells_ne _ _ (Ne.symm hr), h₁]
      · rw [put_other (fun cs j h => he ⟨cs, j, h⟩)]; exact h₁

theorem restoreAll_pres {E : List Save} {s : Store} {c} (hp : Pres s c)
    (h : ∀ e ∈ E, e.cell = c → e.old ≠ none) : Pres (restoreAll E s) c := by
  obtain ⟨bs, k, h₁, h₂⟩ := hp
  obtain ⟨bs', h₃, h₄⟩ := restoreAll_env E h₁
  exact ⟨bs', k, h₃, h₄ _ h h₂⟩

theorem restoreAll_rootOf {E : List Save} {s : Store} {ρ : Env} (h : s.IsEnv ρ) :
    rootOf (restoreAll E s) ρ = rootOf s ρ := by
  obtain ⟨bs, k, h₁⟩ := h
  obtain ⟨bs', h₂, _⟩ := restoreAll_env E h₁
  simp only [Lamedh.rootOf, h₁, h₂]; cases k <;> rfl

theorem restoreAll_closed {E : List Save} {s : Store} (h : s.Closed) :
    (restoreAll E s).Closed := by
  induction E with
  | nil => exact h
  | cons e E ih =>
    simp only [restoreAll]
    by_cases he : ∃ cs j, (restoreAll E s).cells e.root = some (.env cs j)
    · obtain ⟨cs, j, he⟩ := he
      rw [put_env he]; exact set_closed ih he
    · rw [put_other (fun cs j h => he ⟨cs, j, h⟩)]; exact ih

theorem restoreAll_append (A B : List Save) (s : Store) :
    restoreAll (A ++ B) s = restoreAll A (restoreAll B s) := by
  induction A with
  | nil => rfl
  | cons a A ih => simp only [List.cons_append, restoreAll, ih]

/-- Putting back a newer save of a cell in `R` first changes nothing. -/
theorem restoreAll_absorb {R : List Save} {e : Save} {v} (he : e.old = some v) :
    ∀ {s : Store}, Pres s e.cell → (∃ d ∈ R, d.cell = e.cell) →
      restoreAll R (e.put s) = restoreAll R s := by
  -- Without a save of the cell in `R`, the put moves out to the front.
  have key : ∀ (R : List Save) {s : Store}, Pres s e.cell → (∀ d ∈ R, d.cell ≠ e.cell) →
      restoreAll R (e.put s) = e.put (restoreAll R s) := by
    intro R
    induction R with
    | nil => intros; rfl
    | cons d R ih =>
      intro s hp hn
      simp only [restoreAll]
      rw [ih hp (fun d hd => hn d (List.mem_cons_of_mem _ hd))]
      exact put_comm (hn d List.mem_cons_self) he
        (restoreAll_pres hp (fun d hd hc => absurd hc (hn d (List.mem_cons_of_mem _ hd))))
  induction R with
  | nil => rintro s _ ⟨_, h, _⟩; cases h
  | cons d R ih =>
    intro s hp hd
    simp only [restoreAll]
    by_cases hR : ∃ d ∈ R, d.cell = e.cell
    · rw [ih hp hR]
    · have hn : ∀ d ∈ R, d.cell ≠ e.cell := fun d hd hc => hR ⟨d, hd, hc⟩
      rw [key R hp hn]
      obtain ⟨d', hd', hc⟩ := hd
      cases hd' with
      | head => exact put_collapse hc he (restoreAll_pres hp (fun d hd hc => absurd hc (hn d hd)))
      | tail _ hd' => exact absurd hc (hn _ hd')

/-- In saves made in order, a later save of a cell has contents. -/
def Later : List Save → Prop
  | [] => True
  | e :: E => (∀ d ∈ E, d.cell = e.cell → d.old ≠ none) ∧ Later E

/-- A merged restore frame puts back what the separate ones do. -/
theorem restoreAll_merge (E : List Save) : ∀ (R : List Save) {s : Store}, Later E →
    (∀ e ∈ E, Pres s e.cell) →
      restoreAll (E.foldl addSave R) s = restoreAll R (restoreAll E s) := by
  induction E with
  | nil => intros; rfl
  | cons e E ih =>
    intro R s hL hp
    rw [List.foldl_cons, ih _ hL.2 (fun d hd => hp d (List.mem_cons_of_mem _ hd))]
    simp only [restoreAll]
    unfold addSave
    split
    · rename_i h
      simp only [Bool.and_eq_true, List.any_eq_true, decide_eq_true_eq, Option.isSome_iff_exists] at h
      obtain ⟨hd, v, hv⟩ := h
      exact (restoreAll_absorb hv (restoreAll_pres (hp e List.mem_cons_self) hL.1) hd).symm
    · rw [restoreAll_append]; rfl

/-! ### Installing -/

theorem dynGet_none {s : Store} {ρ r : Env} (hr : rootOf s ρ = some r) (x : String)
    (h : dynGet s ρ x = none) : ¬ Pres s (r, x) := by
  rintro ⟨bs, k, h₁, h₂⟩
  simp only [dynGet, hr] at h
  simp only at h₁ h₂
  rw [h₁] at h; simp only at h
  simp [Has, h] at h₂

theorem dynPut_good {s : Store} (h : s.Closed) {ρ r : Env} (hr : rootOf s ρ = some r)
    (he : s.IsEnv r) (x v) :
    Good s (dynPut s ρ x (some v)) ∧ Pres (dynPut s ρ x (some v)) (r, x) := by
  obtain ⟨bs, k, hc⟩ := he
  simp only [dynPut, hr, hc]
  exact ⟨set_good h hc (fun y hy => (has_nameSet ..).2 (.inr hy)),
    nameSet x v bs, k, Store.set_cells_self hc _, (has_nameSet ..).2 (.inl rfl)⟩

/-- The saves of a `dynbind`: see the four parts. -/
theorem dynInstall_spec (bs : List (String × Value)) : ∀ {s : Store} {ρ r : Env}, s.Closed →
    s.IsEnv ρ → rootOf s ρ = some r →
    let E := (dynInstall ρ s bs).1.map (fun p => (⟨r, p.1, p.2⟩ : Save))
    Good s (dynInstall ρ s bs).2 ∧ (∀ e ∈ E, Pres (dynInstall ρ s bs).2 e.cell) ∧
      (∀ e ∈ E, e.old = none → ¬ Pres s e.cell) ∧ Later E := by
  induction bs with
  | nil => intro s ρ r h _ _; exact ⟨Good.refl h, by simp [dynInstall], by simp [dynInstall], trivial⟩
  | cons b bs ih =>
    obtain ⟨x, v⟩ := b
    intro s ρ r h hρ hr
    have he : s.IsEnv r := by
      obtain ⟨r', h₁, h₂⟩ := rootOf_env h hρ
      rw [hr] at h₁; cases h₁; exact h₂
    obtain ⟨hg, hp⟩ := dynPut_good h hr he x v
    obtain ⟨g, p, a, l⟩ := ih hg.1 (hg.2.isEnv hρ) ((hg.2.rootOf hρ).trans hr)
    simp only [dynInstall, List.map_cons, List.mem_cons]
    refine ⟨hg.trans g, ?_, ?_, ?_, l⟩
    · rintro e (rfl | he)
      · exact g.2.pres hp
      · exact p e he
    · rintro e (rfl | he) ho
      · exact dynGet_none hr x ho
      · exact fun hs => a e he ho (hg.2.pres hs)
    · intro d hd hc ho
      exact a d hd ho (hc ▸ hp)

theorem dynRestore_eq {ρ r : Env} (saved : List (String × Option Value)) {s : Store}
    (h : s.IsEnv ρ) (hr : rootOf s ρ = some r) :
    dynRestore ρ saved s = restoreAll (saved.map (fun p => (⟨r, p.1, p.2⟩ : Save))) s := by
  induction saved with
  | nil => rfl
  | cons p saved ih =>
    obtain ⟨x, old⟩ := p
    simp only [dynRestore, List.map_cons, restoreAll, ih]
    simp only [dynPut, restoreAll_rootOf h, hr, Save.put]
    cases old <;> rfl

end LamedhTest.CEK
