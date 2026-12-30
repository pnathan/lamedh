import Lamedh.Eval

/-!
# The observational relation (#813)

When two runs of a Core program are the same run, as far as any program
can tell. This is the relation of the observational contract (#813,
decision of 2026-12-13 on pointer equality, of 2026-12-17 on the flags):
two completed outcomes are equivalent when

1. they are the same kind of outcome (a value, a signalled condition, or a
   `throw` in flight);
2. the values they carry agree: integers, characters, floats, symbols and `NIL` are equal, and
   locations correspond under one **bijection of locations** that carries
   cells to cells of the same shape, fields to corresponding fields. So the
   returned values are `equal`, and the `eq` relation among them, and
   among everything they reach, is the same: two locations are the same
   object in one run exactly when their images are in the other;
3. the cells reachable from the root frame correspond the same way, so every
   assignment the continuation can read (globals, dynamic cells, any
   environment or cons reached from either) is the same;
4. the same condition flags are set (#1001: flags are observable);
5. the same text was written (#1018: `$write-string` is Core's one output);
6. the same number of units is left of the step budget, if one is armed (#809).

Not observable: which location an allocation received, the order of
allocation, cells reachable from nothing, the capability mask (a fence
restores it), and the bound `n`, which is Lean's totality measure and not
Lamedh's `with-fuel` (D11, #809). The effect sequence of #813 is the text
written, in order. Core has no capability-gated effect; one joins the
relation when it enters Core.

The bijection is strict: it distinguishes the sharing of an immutable cell
(a string, a primitive) that `eq` does not. A rewrite that merges two equal
strings is therefore outside the relation, which errs on the safe side.
`eq` of two conses is identity (KERNEL Part IV), so a rewrite that merges
two allocated conses is observable and is outside it for a reason.

`ProgEquiv` lifts the relation to programs: every completed run of one is
matched by a completed run of the other at some bound, and conversely. So
two equivalent programs also agree on whether they complete.
-/
namespace Lamedh

/-- Rename the locations in a value. -/
def Value.relabel (f : Nat → Nat) : Value → Value
  | .loc n => .loc (f n)
  | v => v

mutual
  /-- Rename the locations in the literals of a term (`lit`, `dispatchV`,
  `opappV`). Closures and operatives carry loaded terms, which carry
  literal locations. -/
  def Term.relabel (f : Nat → Nat) : Term → Term
    | .var x => .var x
    | .quote d => .quote d
    | .lambda ps r b => .lambda ps r (Term.relabel f b)
    | .vau o e b => .vau o e (Term.relabel f b)
    | .app g as => .app (Term.relabel f g) (Term.relabelList f as)
    | .opapp g ds => .opapp (Term.relabel f g) ds
    | .dispatch g ds => .dispatch (Term.relabel f g) ds
    | .ite c a b => .ite (Term.relabel f c) (Term.relabel f a) (Term.relabel f b)
    | .let_ bs b => .let_ (Term.relabelPairs f bs) (Term.relabel f b)
    | .letrec bs b => .letrec (Term.relabelPairs f bs) (Term.relabel f b)
    | .set x e => .set x (Term.relabel f e)
    | .seq ts => .seq (Term.relabelList f ts)
    | .dynbind bs b => .dynbind (Term.relabelPairs f bs) (Term.relabel f b)
    | .catch a b => .catch (Term.relabel f a) (Term.relabel f b)
    | .throw a b => .throw (Term.relabel f a) (Term.relabel f b)
    | .unwindProtect a b => .unwindProtect (Term.relabel f a) (Term.relabel f b)
    | .handle b cs => .handle (Term.relabel f b) (Term.relabelClauses f cs)
    | .fence caps b => .fence caps (Term.relabel f b)
    | .prim p as => .prim p (Term.relabelList f as)
    | .lit v => .lit (v.relabel f)
    | .dispatchV p g ops => .dispatchV p (Term.relabel f g) (ops.relabel f)
    | .opappV g ops => .opappV (Term.relabel f g) (ops.relabel f)
    | .orElse a b => .orElse (Term.relabel f a) (Term.relabel f b)
    | .step a => .step (Term.relabel f a)
    | .withFuel a b => .withFuel (Term.relabel f a) (Term.relabel f b)
  termination_by structural t => t

  def Term.relabelList (f : Nat → Nat) : List Term → List Term
    | [] => []
    | t :: ts => Term.relabel f t :: Term.relabelList f ts

  def Term.relabelPairs (f : Nat → Nat) : List (String × Term) → List (String × Term)
    | [] => []
    | (x, t) :: bs => (x, Term.relabel f t) :: Term.relabelPairs f bs

  def Term.relabelClauses (f : Nat → Nat) :
      List (String × String × Term) → List (String × String × Term)
    | [] => []
    | (c, x, t) :: bs => (c, x, Term.relabel f t) :: Term.relabelClauses f bs
end

/-- The location of a value, if it is one. -/
def Value.locs : Value → List Nat
  | .loc n => [n]
  | _ => []

mutual
  /-- The locations a term names in its literals (`lit`, `dispatchV`,
  `opappV`): the cells only the term reaches. A closure that carries the
  term reaches them, so the relation must compare them. -/
  def Term.lits : Term → List Nat
    | .var _ => []
    | .quote _ => []
    | .lambda _ _ b => Term.lits b
    | .vau _ _ b => Term.lits b
    | .app g as => Term.lits g ++ Term.litsList as
    | .opapp g _ => Term.lits g
    | .dispatch g _ => Term.lits g
    | .ite c a b => Term.lits c ++ Term.lits a ++ Term.lits b
    | .let_ bs b => Term.litsPairs bs ++ Term.lits b
    | .letrec bs b => Term.litsPairs bs ++ Term.lits b
    | .set _ e => Term.lits e
    | .seq ts => Term.litsList ts
    | .dynbind bs b => Term.litsPairs bs ++ Term.lits b
    | .catch a b => Term.lits a ++ Term.lits b
    | .throw a b => Term.lits a ++ Term.lits b
    | .unwindProtect a b => Term.lits a ++ Term.lits b
    | .handle b cs => Term.lits b ++ Term.litsClauses cs
    | .fence _ b => Term.lits b
    | .prim _ as => Term.litsList as
    | .lit v => v.locs
    | .dispatchV _ g ops => Term.lits g ++ ops.locs
    | .opappV g ops => Term.lits g ++ ops.locs
    | .orElse a b => Term.lits a ++ Term.lits b
    | .step a => Term.lits a
    | .withFuel a b => Term.lits a ++ Term.lits b
  termination_by structural t => t

  def Term.litsList : List Term → List Nat
    | [] => []
    | t :: ts => Term.lits t ++ Term.litsList ts

  def Term.litsPairs : List (String × Term) → List Nat
    | [] => []
    | (_, t) :: bs => Term.lits t ++ Term.litsPairs bs

  def Term.litsClauses : List (String × String × Term) → List Nat
    | [] => []
    | (_, _, t) :: bs => Term.lits t ++ Term.litsClauses bs
end

/-- A correspondence between the locations of two stores: `f` sends each
location of `dom` (the locations in play in the first store) to its image
in the second, and is one-to-one on `dom`. -/
structure LocMap where
  f : Nat → Nat
  dom : Nat → Prop
  inj : ∀ a b, dom a → dom b → f a = f b → a = b

/-- The values `v₁` and `v₂` correspond under `m`: equal atoms, or
locations that `m` pairs. -/
def LocMap.val (m : LocMap) : Value → Value → Prop
  | .int x, .int y => x = y
  | .char x, .char y => x = y
  | .float x, .float y => x = y
  | .float32 x, .float32 y => x = y
  | .sized x, .sized y => x = y
  | .sym x, .sym y => x = y
  | .nil, .nil => True
  | .loc a, .loc b => m.dom a ∧ m.f a = b
  | _, _ => False

/-- Binding lists correspond: the same names in the same order, values
that correspond. -/
def LocMap.binds (m : LocMap) : List (String × Value) → List (String × Value) → Prop
  | [], [] => True
  | (x, v) :: bs, (y, w) :: cs => x = y ∧ m.val v w ∧ LocMap.binds m bs cs
  | _, _ => False

/-- Value lists correspond: the same length, values that correspond. -/
def LocMap.vals (m : LocMap) : List Value → List Value → Prop
  | [], [] => True
  | v :: vs, w :: ws => m.val v w ∧ LocMap.vals m vs ws
  | _, _ => False

/-- Hash-table entries correspond: in the same order (`keys` shows it), keys
and values that correspond. -/
def LocMap.entries (m : LocMap) : List (Value × Value) → List (Value × Value) → Prop
  | [], [] => True
  | (k, v) :: es, (k', w) :: fs => m.val k k' ∧ m.val v w ∧ LocMap.entries m es fs
  | _, _ => False

/-- Frame links correspond: equal grants at a root, corresponding
locations for the parent and the root of a child frame. -/
def LocMap.link (m : LocMap) : Link → Link → Prop
  | .root g, .root h => g = h
  | .child p r, .child q t => m.dom p ∧ m.f p = q ∧ m.dom r ∧ m.f r = t
  | _, _ => False

/-- Cells correspond: the same shape, equal text and names, parameter
lists and operations, bodies equal after renaming their literals, every
literal location of a body in play (so the literal cells are compared), and
fields that correspond. -/
def LocMap.cell (m : LocMap) : Cell → Cell → Prop
  | .cons a d, .cons a' d' => m.val a a' ∧ m.val d d'
  | .str x, .str y => x = y
  | .env bs l, .env cs k => m.binds bs cs ∧ m.link l k
  | .closure ps r b e, .closure ps' r' b' e' =>
    ps = ps' ∧ r = r' ∧ b.relabel m.f = b' ∧ (∀ l ∈ b.lits, m.dom l) ∧ m.dom e ∧ m.f e = e'
  | .operative o x b e, .operative o' x' b' e' =>
    o = o' ∧ x = x' ∧ b.relabel m.f = b' ∧ (∀ l ∈ b.lits, m.dom l) ∧ m.dom e ∧ m.f e = e'
  | .wrapped v, .wrapped w => m.val v w
  | .unwrapped v, .unwrapped w => m.val v w
  | .prim p, .prim q => p = q
  | .condition x d c, .condition y e c' => x = y ∧ c = c' ∧ m.val d e
  | .array t vs, .array u ws => t = u ∧ m.vals vs.toList ws.toList
  | .table es, .table fs => m.entries es fs
  | .record b vs, .record c ws => b = c ∧ m.vals vs ws
  | _, _ => False

/-- Optional cells correspond: both absent, or both present and
corresponding. -/
def LocMap.cellOpt (m : LocMap) : Option Cell → Option Cell → Prop
  | none, none => True
  | some c, some d => m.cell c d
  | _, _ => False

/-- The stores correspond under `m`: every location in play holds, in the
two stores, cells that correspond (or neither holds one). -/
def LocMap.stores (m : LocMap) (s₁ s₂ : Store) : Prop :=
  ∀ a, m.dom a → m.cellOpt (s₁.cells a) (s₂.cells (m.f a))

/-- The same condition flags are set. -/
def sameFlags (s₁ s₂ : Store) : Prop := ∀ x, x ∈ s₁.flags ↔ x ∈ s₂.flags

/-- Two final stores agree, seen from the root frame `ρ` of the world both
runs started in: the root is in play and keeps its location, the stores
correspond under `m`, the flags agree, and the runs wrote the same text. -/
def LocMap.observes (m : LocMap) (ρ : Env) (s₁ s₂ : Store) : Prop :=
  m.dom ρ ∧ m.f ρ = ρ ∧ m.stores s₁ s₂ ∧ sameFlags s₁ s₂ ∧ s₁.out = s₂.out ∧
    s₁.budget.left = s₂.budget.left

/-- The observational relation on completed outcomes, for runs started in
a world whose root frame is `ρ`. An `outOfFuel` outcome is no
observation: it relates to nothing. -/
def OutcomeEq (ρ : Env) : Outcome → Outcome → Prop
  | .ok v s, .ok w t => ∃ m : LocMap, m.observes ρ s t ∧ m.val v w
  | .err v s, .err w t => ∃ m : LocMap, m.observes ρ s t ∧ m.val v w
  | .throw a v s, .throw b w t =>
    ∃ m : LocMap, m.observes ρ s t ∧ m.val a b ∧ m.val v w
  | _, _ => False

/-- Two closed terms are observationally equivalent: run in the initial
world, each completed run of one is matched, at some bound, by a completed
run of the other, and the two outcomes are `OutcomeEq`. -/
def ProgEquiv (t₁ t₂ : Term) : Prop :=
  (∀ n, evalTop n t₁ ≠ .outOfFuel →
    ∃ k, OutcomeEq World.init.2 (evalTop n t₁) (evalTop k t₂)) ∧
  (∀ n, evalTop n t₂ ≠ .outOfFuel →
    ∃ k, OutcomeEq World.init.2 (evalTop k t₁) (evalTop n t₂))

end Lamedh
