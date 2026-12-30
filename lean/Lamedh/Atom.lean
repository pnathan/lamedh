import Lamedh.Sized

/-!
# The value domain

The value domain of Core (D7, #889): `BitVec 64` integers (so 64-bit
wraparound is decidable), characters (a byte, as in the reference), binary64
floats (their 64 bits, `Lamedh.Float64`; #1019), binary32 floats (their 32
bits, `Lamedh.Float32`; #425), integers of a declared width (`Lamedh.Sized`,
#821), symbols, `NIL`, and store locations. It is kept
in a module of its own, below `Lamedh.Term`, so that a term can carry an
already computed value as a literal (`Term.lit`, L7, #917); the cells a
location addresses, which do contain terms, are in `Lamedh.Value`.
-/
namespace Lamedh

inductive Value where
  | int : BitVec 64 → Value
  | char : BitVec 8 → Value
  | float : BitVec 64 → Value
  | float32 : BitVec 32 → Value
  | sized : SizedInt → Value
  | sym : String → Value
  | nil : Value
  | loc : Nat → Value
deriving Repr, DecidableEq

/-- Whose code a form is, for the step price (`docs/fuel.md`, #809). A form of
the `program` costs 1 when it is evaluated, and so does each form in it. The
Skin (`skin/`) does the host's own work, so a form of the `host` costs nothing.
The Skin evaluates an operator's body for a program as `parts`: the form, which
the Skin built, costs nothing, and each form in it costs 1. A call whose
operator the Skin has already evaluated runs as `operands`: the form and its
operator cost nothing. -/
inductive Payer where
  | host | program | parts | operands
deriving Repr, DecidableEq

end Lamedh
