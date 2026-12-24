import Lamedh.Value

/-!
# Outcomes

The result of a primitive application and, from L4 (#914) on, of the
evaluator: a value, a signalled condition (D8: one `err` outcome carrying
the two-field condition value of KERNEL Part VIII), a `throw` in flight
(tag, value), or exhaustion of Lean's totality measure. `outOfFuel` asserts
nothing about Lamedh's `with-fuel` (D11, #809); no primitive produces it.
Each outcome but `outOfFuel` carries the store it leaves behind.
-/
namespace Lamedh

inductive Outcome where
  | ok : Value → Store → Outcome
  | err : Value → Store → Outcome
  | throw : Value → Value → Store → Outcome
  | outOfFuel : Outcome

end Lamedh
