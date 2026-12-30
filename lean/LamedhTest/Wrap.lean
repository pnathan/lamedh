import Lamedh.Spec
import Lamedh.Wrap
import LamedhTest.Eval

/-!
# Tests for `wrap`, `unwrap` and application to values (#776, #924)

The values are built by evaluating a Core term in the initial world; the
specified operations of `Lamedh.Wrap` then act on that store. The expected
results are those of decisions 1 and 2 of #776 and the laws of
`Lamedh.Spec`; `skin/tests/wrap.lisp` is the comparison with the reference.
-/

namespace LamedhTest.Wrap

open Lamedh
open Lamedh.Datum
open LamedhTest.Eval

/-- An operative `q` = `(vau (o e) o)` and a closure `c` =
`(lambda (a b) (cons b a))`, with the store that holds them. -/
def setup : Option (Value × Value × Store) :=
  match termOf
      "(prim cons (vau (o e) (lex 0 0))
        (prim cons (lambda (a b) (prim cons (lex 0 1) (lex 0 0))) (quote nil)))" with
  | .ok t =>
    match evalTop 100 t with
    | .ok v s =>
      match properList s v with
      | some [q, c] => some (q, c, s)
      | _ => none
    | _ => none
  | .error _ => none

def ev : Store → Env → Term → Outcome := fun s ρ t => eval 100 s ρ t

def root : Env := World.init.2

/-- The printed outcome of applying `f` to the printed list `vals`
(read as data, so its elements are values) with `applyW`. -/
def applyOn (pick : Value → Value → Store → Option (Value × Store)) (vals : String) : String :=
  match setup, parse vals with
  | some (q, c, s), .ok d =>
    match pick q c s with
    | some (f, s₁) =>
      let (l, s₂) := quoteDatum s₁ d
      match properList s₂ l with
      | some vs => showOutcome (applyW ev root f vs s₂)
      | none => "NOT A LIST"
    | none => "PICK FAILED"
  | _, _ => "SETUP FAILED"

def dispatchOn' (pick : Value → Value → Store → Option (Value × Store)) (ops : String) : String :=
  match setup, parse ops with
  | some (q, c, s), .ok d =>
    match pick q c s with
    | some (f, s₁) =>
      let (l, s₂) := quoteDatum s₁ d
      showOutcome (dispatchW ev root f l s₂)
    | none => "PICK FAILED"
  | _, _ => "SETUP FAILED"

def bare (q _c : Value) (s : Store) : Option (Value × Store) := some (q, s)
def closure (_q c : Value) (s : Store) : Option (Value × Store) := some (c, s)
def wrapped (q _c : Value) (s : Store) : Option (Value × Store) := wrapValue s .read q
def unwrappedC (_q c : Value) (s : Store) : Option (Value × Store) := unwrapValue s c

/-! ## The laws on values -/

-- unwrap (wrap q) is q itself (`eq`)
#guard match setup with
  | some (q, _, s) =>
    match wrapValue s .read q with
    | some (w, s₁) => (unwrapValue s₁ w).map (·.1) == some q
    | none => false
  | none => false
-- wrap (unwrap c) is c itself
#guard match setup with
  | some (_, c, s) =>
    match unwrapValue s c with
    | some (u, s₁) => (wrapValue s₁ .read u).map (·.1) == some c
    | none => false
  | none => false
-- single wrapping: wrap of a closure, of a wrapped value, unwrap of an operative
#guard match setup with
  | some (q, c, s) =>
    (wrapValue s .read c).isNone && (unwrapValue s q).isNone &&
      match wrapValue s .read q with
      | some (w, s₁) => (wrapValue s₁ .read w).isNone
      | none => false
  | none => false
-- each prints with what it was made of
#guard match setup with
  | some (q, c, s) =>
    match wrapValue s .read q, unwrapValue s c with
    | some (w, s₁), some (u, s₂) =>
      printValue 10 s₁ w == "<wrapped <vau>>" && printValue 10 s₂ u == "<unwrapped <lambda>>"
    | _, _ => false
  | none => false

/-! ## Decision 1: the environment view

`setup`'s operative names its environment parameter `E`, so the default
view refuses it and `:read` admits it. An operative whose environment
parameter is `ignoreName` is allocated directly: Core source cannot write
it. -/

def withIgnoring : Option (Value × Value × Store) :=
  match setup with
  | some (q, _, s) =>
    match operativeOf s q with
    | some (o, _, body, cenv) =>
      let (l, s₁) := s.alloc (.operative o ignoreName body cenv)
      some (q, .loc l, s₁)
    | none => none
  | none => none

#guard match setup with
  | some (q, _, s) => (wrapValue s .ignore q).isNone && (wrapValue s .read q).isSome
  | none => false
#guard match withIgnoring with
  | some (_, i, s) => (wrapValue s .ignore i).isSome && (wrapValue s .read i).isSome
  | none => false
-- `:read` widens: what the default view wraps, `:read` wraps identically
#guard match withIgnoring with
  | some (_, i, s) =>
    (wrapValue s .ignore i).map (fun r => (r.1, r.2.nextFree)) ==
      (wrapValue s .read i).map (fun r => (r.1, r.2.nextFree))
  | none => false
-- a wrapped ignoring operative behaves as the operative, as any wrap does
#guard match withIgnoring with
  | some (_, i, s) =>
    match wrapValue s .ignore i with
    | some (w, s₁) => showOutcome (applyW ev root w [] s₁) == showOutcome (applyW ev root i [] s₁)
    | none => false
  | none => false
-- no view blocks an unwrapped applicative: `wrap` returns the original
#guard match setup with
  | some (_, c, s) =>
    match unwrapValue s c with
    | some (u, s₁) => (wrapValue s₁ .ignore u).map (·.1) == some c
    | none => false
  | none => false

/-! ## Decision 2: a bare operative applied to values does not error -/

#guard applyOn bare "(1 2)" == "(1 2)"
#guard applyOn wrapped "(1 2)" == "(1 2)"
#guard applyOn closure "(1 2)" == "(2 . 1)"
#guard applyOn unwrappedC "(1 2)" == "(2 . 1)"
/-! ## Called with unevaluated operands -/

-- a bare operative receives the operands as written
#guard dispatchOn' bare "((+ 1 2) 4)" == "((+ 1 2) 4)"
-- its wrap evaluates them first: (wrap q) called as (f (+ 1 2) 4) => (3 4)
#guard dispatchOn' wrapped "((+ 1 2) 4)" == "(3 4)"
-- a closure evaluates them
#guard dispatchOn' closure "(1 2)" == "(2 . 1)"
-- its unwrap receives them as written and applies the closure to them
#guard dispatchOn' unwrappedC "(1 2)" == "(2 . 1)"
#guard dispatchOn' unwrappedC "((+ 1 2) 4)" == "(4 + 1 2)"

/-! ## The primitives

`wrap` and `unwrap` answer as `wrapValue` and `unwrapValue` do. -/

theorem wrap_run (s : Store) (view : EnvView) (v w : Value) (s₁ : Store)
    (h : wrapValue s view v = some (w, s₁)) : (wrapOut s view v).run s = .ok w s₁ := by
  unfold wrapValue at h
  unfold wrapOut
  cases v with
  | loc l =>
    simp only at h ⊢
    split at h <;> rename_i hc <;> simp only [hc]
    · split at h <;> rename_i ha
      · cases h; rw [ite_eq_left ha]; rfl
      · cases h
    · cases h; rfl
    · cases h
  | _ => cases h

theorem unwrap_run (s : Store) (f u : Value) (s₁ : Store)
    (h : unwrapValue s f = some (u, s₁)) : (unwrapOut s f).run s = .ok u s₁ := by
  unfold unwrapValue at h
  unfold unwrapOut
  cases f with
  | loc l =>
    simp only at h ⊢
    split at h <;> rename_i hc <;> try simp only [hc]
    · cases h; rfl
    · cases h; rfl
    · cases h; rfl
    · cases h
  | _ => cases h

/-- When `wrapValue` gives nothing, the primitive signals an error. -/
theorem wrap_run_none (s : Store) (view : EnvView) (v : Value)
    (h : wrapValue s view v = none) : ∃ m c, (wrapOut s view v).run s = raise m s c := by
  unfold wrapValue at h
  unfold wrapOut
  cases v with
  | loc l =>
    simp only at h ⊢
    split at h <;> rename_i hc <;> simp only [hc]
    · split at h <;> rename_i ha
      · cases h
      · rw [ite_eq_right ha]; exact ⟨_, _, rfl⟩
    · cases h
    · exact ⟨_, _, rfl⟩
  | _ => exact ⟨_, _, rfl⟩

/-! ## Proofs of the laws (T3, #924)

Each theorem's type is the statement in `Lamedh.Spec`. `wrapValue_operative`
and `unwrapValue_lambda` give the exact result of a successful `wrapValue`
or `unwrapValue`; the rest is reading back the cell just allocated, or, for
the laws that read the operative again, an older cell that allocation left
alone (`Store.Wf`). -/

theorem alloc_new (s : Store) (c : Cell) : (s.alloc c).2.cells s.nextFree = some c := by
  simp [Store.alloc_cells]

/-- Allocation in a well-formed store keeps every live cell. -/
theorem alloc_old {s : Store} (hs : s.Wf) {l : Nat} {d : Cell} (c : Cell)
    (h : s.cells l = some d) : (s.alloc c).2.cells l = some d := by
  have hl : l ≠ s.nextFree := by
    intro he
    rw [hs l (by omega)] at h
    cases h
  simp [Store.alloc_cells, hl, h]

theorem alloc_wf {s : Store} (_ : s.Wf) (c : Cell) : (s.alloc c).2.Wf :=
  fun _ hn => Store.cells_ge _ hn

theorem allocList_wf {s : Store} (hs : s.Wf) (vs : List Value) : (allocList s vs).2.Wf := by
  induction vs with
  | nil => exact hs
  | cons v vs ih => exact alloc_wf ih _

theorem allocList_old {s : Store} (hs : s.Wf) {l : Nat} {d : Cell} (vs : List Value)
    (h : s.cells l = some d) : (allocList s vs).2.cells l = some d := by
  induction vs with
  | nil => exact h
  | cons v vs ih => exact alloc_old (allocList_wf hs vs) _ ih

/-- An operative value is a location that holds an operative cell. -/
theorem operativeOf_some {s : Store} {v : Value} {o e : String} {body : Term} {cenv : Env}
    (h : operativeOf s v = some (o, e, body, cenv)) :
    ∃ l, v = .loc l ∧ s.cells l = some (.operative o e body cenv) := by
  unfold operativeOf at h
  split at h
  · rename_i l
    split at h
    · rename_i hc
      cases h
      exact ⟨l, rfl, hc⟩
    · cases h
  · cases h

/-- `wrapValue` on an operative: admitted, it allocates one `wrapped` cell. -/
theorem wrapValue_operative {s : Store} {view : EnvView} {l : Nat} {o e : String} {body : Term}
    {cenv : Env} (hc : s.cells l = some (.operative o e body cenv)) :
    wrapValue s view (.loc l) =
      if view.admits e then some (.loc s.nextFree, (s.alloc (.wrapped (.loc l))).2) else none := by
  simp only [wrapValue, hc]
  rfl

/-- Everything a successful `wrap` of an operative tells. -/
theorem wrapValue_inv {s : Store} {view : EnvView} {q w : Value} {s₁ : Store}
    (hq : (operativeOf s q).isSome) (hw : wrapValue s view q = some (w, s₁)) :
    ∃ l o e body cenv, q = .loc l ∧ s.cells l = some (.operative o e body cenv) ∧
      w = .loc s.nextFree ∧ s₁ = (s.alloc (.wrapped q)).2 := by
  obtain ⟨⟨o, e, body, cenv⟩, ho⟩ := Option.isSome_iff_exists.mp hq
  obtain ⟨l, rfl, hc⟩ := operativeOf_some ho
  rw [wrapValue_operative hc] at hw
  split at hw
  · cases hw
    exact ⟨l, o, e, body, cenv, rfl, hc, rfl, rfl⟩
  · cases hw

/-- `unwrapValue` on a closure or primitive allocates one `unwrapped` cell. -/
theorem unwrapValue_lambda {s : Store} {f : Value} (hf : isLambdaValue s f = true) :
    unwrapValue s f = some (.loc s.nextFree, (s.alloc (.unwrapped f)).2) := by
  unfold isLambdaValue at hf
  split at hf
  · split at hf
    · rename_i hc; simp only [unwrapValue, hc]; rfl
    · rename_i hc; simp only [unwrapValue, hc]; rfl
    · cases hf
  · cases hf

theorem unwrapWrap : Lamedh.Spec.UnwrapWrap := by
  intro s view v w s₁ hv hw
  obtain ⟨l, o, e, body, cenv, _, _, rfl, rfl⟩ := wrapValue_inv hv hw
  exact ⟨_, by simp only [unwrapValue, alloc_new], rfl⟩

theorem wrapUnwrap : Lamedh.Spec.WrapUnwrap := by
  intro s view f u s₁ hf hu
  rw [unwrapValue_lambda hf] at hu
  cases hu
  exact ⟨_, by simp only [wrapValue, alloc_new], rfl⟩

theorem bareOperativeApplies : Lamedh.Spec.BareOperativeApplies := by
  intro ev ρ fv vs s o e body cenv h
  obtain ⟨l, rfl, hc⟩ := operativeOf_some h
  simp only [applyW, applyFn, valuesOperative, hc, h]

theorem wrappedApplyIsOperativeApply : Lamedh.Spec.WrappedApplyIsOperativeApply := by
  intro ev ρ view q w vs s s₁ hs hq hw
  obtain ⟨l, o, e, body, cenv, rfl, hc, rfl, rfl⟩ := wrapValue_inv hq hw
  simp only [applyW, applyFn, valuesOperative, operativeOf, alloc_new, alloc_old hs _ hc]

theorem applyIsEvalUnwrap : Lamedh.Spec.ApplyIsEvalUnwrap := by
  intro ev ρ view q f u vs s s₁ hs hq hw hu
  obtain ⟨l, o, e, body, cenv, rfl, hc, rfl, rfl⟩ := wrapValue_inv hq hw
  simp only [unwrapValue, alloc_new] at hu
  cases hu
  have h₁ := alloc_old hs (.wrapped (.loc l)) hc
  have h₂ := allocList_old (alloc_wf hs (.wrapped (.loc l))) vs h₁
  simp only [dispatchW, h₂, dispatchOn, operativeOf, applyW, applyFn, valuesOperative, alloc_new, h₁]

theorem wrappedDispatchEvaluates : Lamedh.Spec.WrappedDispatchEvaluates := by
  intro ev ρ view q f ops args s s₁ _ hq hw ha
  obtain ⟨l, o, e, body, cenv, rfl, _, rfl, rfl⟩ := wrapValue_inv hq hw
  have hl : listParts (s.alloc (.wrapped (.loc l))).2
      ((s.alloc (.wrapped (.loc l))).2.nextFree + 1) ops = (args, .nil) := by
    unfold properList at ha
    split at ha
    · rename_i heq; cases ha; exact heq
    · cases ha
  simp only [dispatchW, dispatchOn, operativeOf, isUnwrapped, wrappedOf, alloc_new, hl,
    Bool.false_eq_true, ↓reduceIte]
  rfl

theorem wrapIgnoreAdmits : Lamedh.Spec.WrapIgnoreAdmits := by
  intro s v o body cenv h
  obtain ⟨l, rfl, hc⟩ := operativeOf_some h
  exact ⟨.loc s.nextFree, (s.alloc (.wrapped (.loc l))).2,
    by simp only [wrapValue_operative hc, EnvView.admits, beq_self_eq_true, ↓reduceIte]⟩

theorem wrapIgnoreRefuses : Lamedh.Spec.WrapIgnoreRefuses := by
  intro s v o e body cenv h he
  obtain ⟨l, rfl, hc⟩ := operativeOf_some h
  simp [wrapValue_operative hc, EnvView.admits, he]

theorem wrapReadAdmits : Lamedh.Spec.WrapReadAdmits := by
  intro s v h
  obtain ⟨⟨o, e, body, cenv⟩, ho⟩ := Option.isSome_iff_exists.mp h
  obtain ⟨l, rfl, hc⟩ := operativeOf_some ho
  exact ⟨.loc s.nextFree, (s.alloc (.wrapped (.loc l))).2,
    by simp only [wrapValue_operative hc, EnvView.admits, ↓reduceIte]⟩

theorem wrapReadWidens : Lamedh.Spec.WrapReadWidens := by
  intro s v w s₁ h
  cases ho : operativeOf s v with
  | some p =>
    obtain ⟨o, e, body, cenv⟩ := p
    obtain ⟨l, rfl, hc⟩ := operativeOf_some ho
    rw [wrapValue_operative hc] at h ⊢
    split at h
    · simpa only [EnvView.admits, ↓reduceIte] using h
    · cases h
  | none =>
    -- not an operative: `wrapValue` does not look at the view
    cases v with
    | loc l =>
      cases hc : s.cells l with
      | none => simp only [wrapValue, hc] at h; cases h
      | some c => cases c <;> simp_all [wrapValue, operativeOf]
    | _ => cases h

end LamedhTest.Wrap
