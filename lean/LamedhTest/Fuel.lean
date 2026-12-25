import LamedhTest.Eval

/-!
# Tests for the step budget (`docs/fuel.md`; #809)

`Term.step` and `Term.withFuel` have no text in Core, so the terms are built
here. `skin/tests/fuel.lisp` compares whole programs with the Rust reference.
-/

namespace LamedhTest.Fuel

open Lamedh LamedhTest.Eval

/-- The outcome of `t` in the initial world, evaluated with bound 100. -/
def show_ (t : Term) : String := showOutcome (evalTop 100 t)

def lit (n : Int) : Term := .lit (.int n)
/-- `n` steps around `t`. -/
def steps (n : Nat) (t : Term) : Term := n.repeat .step t
def left : Term := .prim "KERNEL-FUEL-REMAINING" []
def exhausted : String := "ERR: fuel exhausted (kernel step budget)"

/-! ## F2: a charge that does not fit does not run -/

#guard show_ (.withFuel (lit 3) (steps 3 (lit 7))) == "7"
#guard show_ (.withFuel (lit 2) (steps 3 (lit 7))) == exhausted
#guard show_ (.withFuel (lit 0) (lit 7)) == "7"
#guard show_ (steps 50 (lit 7)) == "7"
#guard show_ (.withFuel (lit 10) (steps 4 left)) == "6"
#guard show_ left == "()"

/-! ## F3: no handler inside the fence takes the exhaustion -/

#guard show_ (.withFuel (lit 2) (.handle (steps 3 (lit 7)) [("ERROR", "E", lit 1)])) == exhausted
#guard show_ (.handle (.withFuel (lit 2) (steps 3 (lit 7))) [("ERROR", "E", lit 1)]) == "1"

/-! ## F5: the caller of a nested fence keeps 1/64 -/

#guard show_ (.withFuel (lit 6400) (.withFuel (lit 100000) left)) == "6300"
#guard show_ (.withFuel (lit 6400) (.seq [.withFuel (lit 100) (steps 10 (lit 1)), left])) == "6390"

/-! ## F6: cleanup has an allowance, which the caller pays -/

#guard show_ (.withFuel (lit 6400) (.seq [
  .handle (.withFuel (lit 50) (.unwindProtect (steps 60 (lit 1)) (steps 10 (lit 2))))
    [("ERROR", "E", lit 1)], left])) == "6340"

end LamedhTest.Fuel
