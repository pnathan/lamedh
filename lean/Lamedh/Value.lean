import Lamedh.Prim
import Lamedh.Term

/-!
# Values, cells and the store

The value domain of Core (D7, #889): `BitVec 64` integers (so 64-bit
wraparound is decidable), symbols, `NIL`, and store locations. A location
addresses a `Cell` in the `Store`: cons, string, environment, closure,
operative, primitive (a D3 primitive as a first-class value) or condition
(the two-field value of KERNEL Part VIII, D8). `Store` is a total function `Nat → Option Cell` plus the
next-free counter (D7).
-/
namespace Lamedh

inductive Value where
  | int : BitVec 64 → Value
  | sym : String → Value
  | nil : Value
  | loc : Nat → Value
deriving Repr, BEq

inductive Cell where
  | cons : Value → Value → Cell
  | str : String → Cell
  | env : List (String × Value) → Option Nat → Cell
  | closure : List String → Option String → Term → Nat → Cell
  | operative : List String → Option String → String → Term → Nat → Cell
  /-- A primitive operation as a value; two such cells holding the same
  `Prim` are `EQ` (KERNEL Part IV, "Builtin"). -/
  | prim : Prim → Cell
  /-- A condition: message and data (KERNEL Part VIII, D8). The message is
  the value `error` was given; a native error's message is a string cell.
  KERNEL's conversion of a non-string message to text is the printer's
  (L8). -/
  | condition : Value → Value → Cell
deriving BEq

structure Store where
  cells : Nat → Option Cell
  nextFree : Nat

def Store.empty : Store := ⟨fun _ => none, 0⟩

/-- Allocate `c` at the next free location; return the location and the
extended store. Earlier cells are unchanged. -/
def Store.alloc (s : Store) (c : Cell) : Nat × Store :=
  (s.nextFree, ⟨fun n => if n = s.nextFree then some c else s.cells n, s.nextFree + 1⟩)

end Lamedh
