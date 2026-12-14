import Lamedh.Term

/-!
# Values, cells and the store

The value domain of Core (D7, #889): `BitVec 64` integers (so 64-bit
wraparound is decidable), symbols, `NIL`, and store locations. A location
addresses a `Cell` in the `Store`: cons, string, environment, closure or
operative. `Store` is a total function `Nat → Option Cell` plus the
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
deriving BEq

structure Store where
  cells : Nat → Option Cell
  nextFree : Nat

def Store.empty : Store := ⟨fun _ => none, 0⟩

end Lamedh
