import Lamedh.Observe
import Lamedh.Spec

/-!
# Proofs about the observational relation (#813)

Reflexivity of `OutcomeEq` and `ProgEquiv`, and two facts that say what the
relation observes: the flags, and the value when it is an atom.
-/
namespace LamedhTest.Observe

open Lamedh

theorem Value.relabel_id (v : Value) : v.relabel id = v := by
  cases v <;> rfl

mutual
  theorem Term.relabel_id : ∀ t : Term, Term.relabel id t = t
    | .var _ => rfl
    | .quote _ => rfl
    | .lambda _ _ b => by simp [Term.relabel, Term.relabel_id b]
    | .vau _ _ b => by simp [Term.relabel, Term.relabel_id b]
    | .app g as => by simp [Term.relabel, Term.relabel_id g, Term.relabelList_id as]
    | .opapp g _ => by simp [Term.relabel, Term.relabel_id g]
    | .dispatch g _ => by simp [Term.relabel, Term.relabel_id g]
    | .ite c a b => by
      simp [Term.relabel, Term.relabel_id c, Term.relabel_id a, Term.relabel_id b]
    | .let_ bs b => by simp [Term.relabel, Term.relabelPairs_id bs, Term.relabel_id b]
    | .letrec bs b => by simp [Term.relabel, Term.relabelPairs_id bs, Term.relabel_id b]
    | .set _ e => by simp [Term.relabel, Term.relabel_id e]
    | .seq ts => by simp [Term.relabel, Term.relabelList_id ts]
    | .dynbind bs b => by simp [Term.relabel, Term.relabelPairs_id bs, Term.relabel_id b]
    | .catch a b => by simp [Term.relabel, Term.relabel_id a, Term.relabel_id b]
    | .throw a b => by simp [Term.relabel, Term.relabel_id a, Term.relabel_id b]
    | .unwindProtect a b => by simp [Term.relabel, Term.relabel_id a, Term.relabel_id b]
    | .handle b cs => by simp [Term.relabel, Term.relabel_id b, Term.relabelClauses_id cs]
    | .fence _ b => by simp [Term.relabel, Term.relabel_id b]
    | .prim _ as => by simp [Term.relabel, Term.relabelList_id as]
    | .lit v => by simp [Term.relabel, Value.relabel_id v]
    | .dispatchV _ g ops => by simp [Term.relabel, Term.relabel_id g, Value.relabel_id ops]
    | .opappV g ops => by simp [Term.relabel, Term.relabel_id g, Value.relabel_id ops]
    | .orElse a b => by simp [Term.relabel, Term.relabel_id a, Term.relabel_id b]
    | .step a => by simp [Term.relabel, Term.relabel_id a]
    | .withFuel a b => by simp [Term.relabel, Term.relabel_id a, Term.relabel_id b]

  theorem Term.relabelList_id : ∀ ts : List Term, Term.relabelList id ts = ts
    | [] => rfl
    | t :: ts => by simp [Term.relabelList, Term.relabel_id t, Term.relabelList_id ts]

  theorem Term.relabelPairs_id :
      ∀ bs : List (String × Term), Term.relabelPairs id bs = bs
    | [] => rfl
    | (x, t) :: bs => by simp [Term.relabelPairs, Term.relabel_id t, Term.relabelPairs_id bs]

  theorem Term.relabelClauses_id :
      ∀ bs : List (String × String × Term), Term.relabelClauses id bs = bs
    | [] => rfl
    | (c, x, t) :: bs => by
      simp [Term.relabelClauses, Term.relabel_id t, Term.relabelClauses_id bs]
end

/-- The identity correspondence. -/
def idMap : LocMap := ⟨id, fun _ => True, fun _ _ _ _ h => h⟩

theorem val_refl (v : Value) : idMap.val v v := by
  cases v with
  | int _ | char _ | float _ | float32 _ | sized _ => rfl
  | sym _ => rfl
  | nil => trivial
  | loc _ => exact ⟨trivial, rfl⟩

theorem binds_refl : ∀ bs : List (String × Value), idMap.binds bs bs
  | [] => trivial
  | (_, v) :: bs => ⟨rfl, val_refl v, binds_refl bs⟩

theorem vals_refl : ∀ vs : List Value, idMap.vals vs vs
  | [] => trivial
  | v :: vs => ⟨val_refl v, vals_refl vs⟩

theorem entries_refl : ∀ es : List (Value × Value), idMap.entries es es
  | [] => trivial
  | (k, v) :: es => ⟨val_refl k, val_refl v, entries_refl es⟩

theorem cell_refl (c : Cell) : idMap.cell c c := by
  cases c with
  | cons a d => exact ⟨val_refl a, val_refl d⟩
  | str _ => rfl
  | env bs l =>
    refine ⟨binds_refl bs, ?_⟩
    cases l with
    | root _ => rfl
    | child p r => exact ⟨trivial, rfl, trivial, rfl⟩
  | closure ps r b e => exact ⟨rfl, rfl, Term.relabel_id b, fun _ _ => trivial, trivial, rfl⟩
  | operative o x b e => exact ⟨rfl, rfl, Term.relabel_id b, fun _ _ => trivial, trivial, rfl⟩
  | wrapped v => exact val_refl v
  | unwrapped v => exact val_refl v
  | prim _ => rfl
  | condition _ d _ => exact ⟨rfl, rfl, val_refl d⟩
  | array _ vs => exact ⟨rfl, vals_refl vs.toList⟩
  | table es => exact entries_refl es
  | record _ vs => exact ⟨rfl, vals_refl vs⟩

theorem observes_refl (ρ : Env) (s : Store) : idMap.observes ρ s s := by
  refine ⟨trivial, rfl, ?_, fun _ => Iff.rfl, rfl, rfl⟩
  intro a _
  show idMap.cellOpt (s.cells a) (s.cells a)
  cases s.cells a with
  | none => trivial
  | some c => exact cell_refl c

theorem outcomeEqRefl : Spec.OutcomeEqRefl := by
  intro ρ r hr
  cases r with
  | ok v s => exact ⟨idMap, observes_refl ρ s, val_refl v⟩
  | err v s => exact ⟨idMap, observes_refl ρ s, val_refl v⟩
  | throw a v s => exact ⟨idMap, observes_refl ρ s, val_refl a, val_refl v⟩
  | outOfFuel => exact absurd rfl hr

theorem progEquivRefl : Spec.ProgEquivRefl := by
  intro t
  exact ⟨fun n h => ⟨n, outcomeEqRefl _ _ h⟩, fun n h => ⟨n, outcomeEqRefl _ _ h⟩⟩

theorem outcomeEqFlags : Spec.OutcomeEqFlags := by
  intro ρ v w s t ⟨m, ⟨_, _, _, hf, _⟩, _⟩
  exact hf

theorem outcomeEqInt : Spec.OutcomeEqInt := by
  intro ρ x w s t ⟨m, _, hv⟩
  cases w with
  | int y => exact congrArg Value.int hv.symm
  | char _ => exact hv.elim
  | float _ => exact hv.elim
  | float32 _ => exact hv.elim
  | sized _ => exact hv.elim
  | sym _ => exact hv.elim
  | nil => exact hv.elim
  | loc _ => exact hv.elim

theorem outcomeEqKind : Spec.OutcomeEqKind := by
  intro ρ v w s t h
  exact h

theorem outcomeEqEq : Spec.OutcomeEqEq := by
  intro ρ a a' x y x' y' s t ⟨m, ⟨_, _, hs, _⟩, ⟨hd, hf⟩⟩ hc hc'
  have h := hs a hd
  rw [hc, hf, hc'] at h
  obtain ⟨⟨hx, hx'⟩, hy, hy'⟩ := h
  refine ⟨fun e => ?_, fun e => ?_⟩
  · subst e; exact hx'.symm.trans hy'
  · exact m.inj x y hx hy (hx'.trans (e.trans hy'.symm))

/-! ### Regression: a quoted literal is compared (review of #1005)

Two stores that differ only in the cell a closure body quotes (`(1)` and
`(2)`) are not related: the body's literal location is in play, so the cells
there are compared. -/

def litCells (k : Int) : Array Cell :=
  #[.env [] (.root none), .cons (.int (BitVec.ofInt 64 k)) .nil,
    .closure [] none (.lit (.loc 1)) 0]

def litS₁ : Store := ⟨litCells 1, none, [], "", .none, .host⟩
def litS₂ : Store := ⟨litCells 2, none, [], "", .none, .host⟩

theorem literalCellsDiffer :
    ¬ OutcomeEq 0 (.ok (.loc 2) litS₁) (.ok (.loc 2) litS₂) := by
  intro ⟨m, ⟨_, _, hs, _⟩, ⟨hd, hf⟩⟩
  have h2 := hs 2 hd
  rw [hf] at h2
  obtain ⟨_, _, hb, hl, _⟩ := h2
  have h1 := hl 1 (by simp [Term.lits, Value.locs])
  have hf1 : m.f 1 = 1 := by simpa [Term.relabel, Value.relabel] using hb
  have c := hs 1 h1
  rw [hf1] at c
  obtain ⟨hv, _⟩ := c
  have : (BitVec.ofInt 64 1 : BitVec 64) = BitVec.ofInt 64 2 := hv
  exact absurd this (by decide)

/-- Two runs that wrote different text are not related (#1018). -/
theorem outputDiffers (ρ : Env) (v w : Value) (s t : Store) (h : s.out ≠ t.out) :
    ¬ OutcomeEq ρ (.ok v s) (.ok w t) := by
  intro ⟨m, ⟨_, _, _, _, ho, _⟩, _⟩
  exact h ho

/-- Two runs that left a different number of units are not related (#809). -/
theorem fuelDiffers (ρ : Env) (v w : Value) (s t : Store) (h : s.budget.left ≠ t.budget.left) :
    ¬ OutcomeEq ρ (.ok v s) (.ok w t) := by
  intro ⟨m, ⟨_, _, _, _, _, hb⟩, _⟩
  exact h hb

end LamedhTest.Observe
