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
    | .dispatchV g ops => by simp [Term.relabel, Term.relabel_id g, Value.relabel_id ops]
    | .opappV g ops => by simp [Term.relabel, Term.relabel_id g, Value.relabel_id ops]
    | .orElse a b => by simp [Term.relabel, Term.relabel_id a, Term.relabel_id b]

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
  | int _ => rfl
  | sym _ => rfl
  | nil => trivial
  | loc _ => exact ⟨trivial, rfl⟩

theorem binds_refl : ∀ bs : List (String × Value), idMap.binds bs bs
  | [] => trivial
  | (_, v) :: bs => ⟨rfl, val_refl v, binds_refl bs⟩

theorem cell_refl (c : Cell) : idMap.cell c c := by
  cases c with
  | cons a d => exact ⟨val_refl a, val_refl d⟩
  | str _ => rfl
  | env bs l =>
    refine ⟨binds_refl bs, ?_⟩
    cases l with
    | root _ => rfl
    | child p r => exact ⟨trivial, rfl, trivial, rfl⟩
  | closure ps r b e => exact ⟨rfl, rfl, Term.relabel_id b, trivial, rfl⟩
  | operative o x b e => exact ⟨rfl, rfl, Term.relabel_id b, trivial, rfl⟩
  | wrapped v => exact val_refl v
  | unwrapped v => exact val_refl v
  | prim _ => rfl
  | condition _ d => exact ⟨rfl, val_refl d⟩

theorem observes_refl (ρ : Env) (s : Store) : idMap.observes ρ s s := by
  refine ⟨trivial, rfl, ?_, fun _ => Iff.rfl⟩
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
  intro ρ v w s t ⟨m, ⟨_, _, _, hf⟩, _⟩
  exact hf

theorem outcomeEqInt : Spec.OutcomeEqInt := by
  intro ρ x w s t ⟨m, _, hv⟩
  cases w with
  | int y => exact congrArg Value.int hv.symm
  | sym _ => exact hv.elim
  | nil => exact hv.elim
  | loc _ => exact hv.elim

theorem outcomeEqKind : Spec.OutcomeEqKind := by
  intro ρ v w s t h
  exact h

end LamedhTest.Observe
