import Lamedh.Prim
import Lamedh.Term

/-!
# Values, cells and the store

The value domain of Core (D7, #889) is `Value` (`Lamedh.Atom`): `BitVec 64`
integers (so 64-bit wraparound is decidable), characters, floats, symbols,
`NIL`, and store locations. A location addresses a `Cell` in the `Store`: cons, string, environment, closure,
operative, primitive (a primitive as a first-class value), condition
(the two-field value of KERNEL Part VIII, D8), array, hash table or record.
`Store` holds the cells (D7), the
capability mask of the current dynamic extent (L6, #916), the
condition flags of the world (#1001) and the text written so far (#1018). The standing
capability grant is not in the store's own fields: it belongs to an
environment's root frame (`Link.root`, L7, #917).
-/
namespace Lamedh

/-- Where a frame sits in its environment (L7, #917). A root frame holds
the global cells and the **standing capability grant** of its world
(KERNEL Part IX): `none` grants every capability (the CLI default, which
`World.init` stands for), `some cs` exactly the names `cs`
(`(make-environment)` with no argument has `some []`). The grant is
shared by every frame under the root and nothing in Core widens or
narrows it. Any other frame records its parent and its root, so the root
(and with it the globals, the dynamic cells and the grant) is found
without walking the chain. -/
inductive Link where
  | root : Option (List String) → Link
  | child : Nat → Nat → Link
deriving Repr, DecidableEq, BEq

/-- What an array holds: any value, or unboxed numbers of one type. -/
inductive ElemTy where
  | any | int64 | float64
deriving Repr, DecidableEq

def ElemTy.name : ElemTy → String
  | .any => "any"
  | .int64 => "int64"
  | .float64 => "float64"

inductive Cell where
  | cons : Value → Value → Cell
  | str : String → Cell
  /-- A frame: its bindings, by name, in position order, and its link. -/
  | env : List (String × Value) → Link → Cell
  | closure : List String → Option String → Term → Nat → Cell
  | operative : String → String → Term → Nat → Cell
  /-- An applicative made of an operative: `wrap` of an operative value
  (D10, #776). Single wrapping only: the field is always an operative
  cell. Not produced by the evaluator yet (see `Lamedh.Wrap`). -/
  | wrapped : Value → Cell
  /-- The operative form of an applicative: `unwrap` of a closure or a
  primitive (D10, #776). The field is always a closure or primitive cell. -/
  | unwrapped : Value → Cell
  /-- A primitive operation as a value; two such cells holding the same
  `Prim` are `EQ` (KERNEL Part IV, "Builtin"). -/
  | prim : Prim → Cell
  /-- A condition: message text and data (KERNEL Part VIII, D8). The
  message is always a string: `error` converts a non-string message with
  the printer, as the reference does. -/
  | condition : String → Value → Cell
  /-- A mutable array of fixed length (KERNEL Part IV); a typed array holds
  only integers or only floats. -/
  | array : ElemTy → Array Value → Cell
  /-- A mutable hash table: the keys, distinct under `valueEq`, with their
  values, in the order the keys were first added. The reference leaves the
  order unspecified. -/
  | table : List (Value × Value) → Cell
  /-- An immutable record: its brand and its field values in order. The names
  of the fields belong to the Skin. -/
  | record : String → List Value → Cell
deriving BEq

/-- Can the contents of this cell change? Every other cell is written once,
when it is allocated. -/
def Cell.isMutable : Cell → Bool
  | .env .. | .array .. | .table _ => true
  | _ => false

/-- The cells are an array, so that a read takes constant time however many
writes came before; `Store.cells` reads it as the function `Nat → Option Cell`
of D7, and the semantics uses only that. -/
structure Store where
  arr : Array Cell
  /-- The capability attenuation mask of the current dynamic extent (KERNEL
  Part IX): `none` when no `fence` is active, otherwise the names an
  operation may still use. It lives in the store, not in an environment,
  because it follows the call, not the lexical scope: a closure created
  inside a fence and called outside it runs unmasked. Only `fence` (L6,
  #916) changes it, and only by narrowing. It has no default, so every
  construction of a store names it and none can drop a fence silently. -/
  mask : Option (List String)
  /-- The condition flags of the world (KERNEL Part V; #1001): the names of
  the flags that are set, each name once. A flag is named by a symbol's
  name or a string's text. Every program can read them, like a CPU FLAGS
  word (decision of 2026-12-17 on #813). A `fence` puts the caller's flags
  back on every exit, so no flag change inside it leaks out (#1001). Integer `+`, `-` and `*` set
  `OVERFLOW` when they wrap; `set-flag`, `clear-flag`, `flag-set-p` and
  `clear-all-flags` write and read them. No default, as for `mask`. -/
  flags : List String
  /-- The text written so far (#1018): the world's output. A primitive only
  appends to it, and nothing in Core reads it, but the user does, so it is
  observable (`Lamedh.Observe`). Nothing puts it back: not a `fence`, not an
  error or a throw. No default, as for `mask`. -/
  out : String

/-- The cell at location `n`, if one was allocated. -/
def Store.cells (s : Store) (n : Nat) : Option Cell := s.arr[n]?

/-- The next free location: the number of cells allocated. -/
def Store.nextFree (s : Store) : Nat := s.arr.size

def Store.empty : Store := ⟨#[], none, [], ""⟩

/-- Allocate `c` at the next free location; return the location and the
extended store. Earlier cells are unchanged. -/
def Store.alloc (s : Store) (c : Cell) : Nat × Store :=
  let ⟨a, m, f, o⟩ := s
  (a.size, ⟨a.push c, m, f, o⟩)

/-- Append `x` to the output. -/
def Store.write (s : Store) (x : String) : Store :=
  let ⟨a, m, f, o⟩ := s
  ⟨a, m, f, o ++ x⟩

theorem Store.alloc_fst (s : Store) (c : Cell) : (s.alloc c).1 = s.nextFree := rfl

theorem Store.alloc_nextFree (s : Store) (c : Cell) :
    (s.alloc c).2.nextFree = s.nextFree + 1 := by
  simp [Store.alloc, Store.nextFree]

theorem Store.alloc_cells (s : Store) (c : Cell) (n : Nat) :
    (s.alloc c).2.cells n = if n = s.nextFree then some c else s.cells n := by
  by_cases h : n = s.arr.size <;>
    simp [Store.alloc, Store.nextFree, Store.cells, Array.getElem?_push, h]

/-- No cell lies at or above `nextFree`. -/
theorem Store.cells_ge (s : Store) {n : Nat} (h : s.nextFree ≤ n) : s.cells n = none := by
  simp only [Store.nextFree] at h
  simp [Store.cells, h]

/-- Set flag `f`. A flag already set stays set once. -/
def Store.setFlag (s : Store) (f : String) : Store :=
  if f ∈ s.flags then s else { s with flags := f :: s.flags }

/-- Clear flag `f`. -/
def Store.clearFlag (s : Store) (f : String) : Store :=
  { s with flags := s.flags.filter (· ≠ f) }

/-- Is flag `f` set? -/
def Store.flagSet (s : Store) (f : String) : Bool :=
  decide (f ∈ s.flags)

end Lamedh
