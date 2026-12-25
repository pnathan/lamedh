/-!
# The value domain

The value domain of Core (D7, #889): `BitVec 64` integers (so 64-bit
wraparound is decidable), symbols, `NIL`, and store locations. It is kept
in a module of its own, below `Lamedh.Term`, so that a term can carry an
already computed value as a literal (`Term.lit`, L7, #917); the cells a
location addresses, which do contain terms, are in `Lamedh.Value`.
-/
namespace Lamedh

inductive Value where
  | int : BitVec 64 → Value
  | sym : String → Value
  | nil : Value
  | loc : Nat → Value
deriving Repr, DecidableEq

end Lamedh
