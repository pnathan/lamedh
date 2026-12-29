import LamedhTest.CEKTail

/-!
# Tests for the machine (`Lamedh.CEK`, #925)

Runs of whole programs: the machine gives the outcome `evalTop` gives, and
the peak size of its continuation (`Kont.size`) is the same for a short and
a long loop made of tail calls. `Lamedh.Spec.TailChainBounded` bounds the
continuation where a chain arrives; these checks measure the peak over every
step, operands included, on examples. The last loop is not tail recursive,
and its peak does grow.
-/
namespace LamedhTest.Machine

open Lamedh LamedhTest.Eval

/-- Run to the end, within `n` steps: the outcome, and the peak size of the
continuation; `none` if the run does not finish. -/
def runPeak : Nat → Nat → State → Option (Outcome × Nat)
  | _, m, .ret r [] => some (r, m)
  | 0, _, _ => none
  | n + 1, m, S =>
    let T := step S
    let k := match T with
      | .eval _ K | .ret _ K => Kont.size K
    runPeak n (max m k) T

/-- The machine's outcome, printed, and the peak. -/
def machine (input : String) : String × Nat :=
  match termOf input with
  | .ok t =>
    match runPeak 10000 0 (startTop t) with
    | some (r, m) => (showOutcome r, m)
    | none => ("UNFINISHED", 0)
  | .error e => ("READ: " ++ e, 0)

/-- `input` reads as a term, the machine finishes on it, and it and
`evalTop` print the same outcome. -/
def agree (input : String) : Bool :=
  (termOf input).isOk && (machine input).1 != "UNFINISHED" && (machine input).1 == runN 1000 input

/-! ## The machine is `eval` -/

#guard agree "(quote (1 \"a\" b))"
#guard agree "(app (lambda (x . r) (prim cons (lex 0 1) (lex 0 0))) (quote 1) (quote 2) (quote 3))"
#guard agree "(letrec ((f (lambda () (quote 1)))) (seq (set! (global y) (app (lex 0 0))) (global y)))"
#guard agree "(app (quote 3) (quote 4))"
#guard agree "(global nope)"
#guard agree "(catch (quote a) (unwind-protect (throw (quote a) (quote 1)) (set! (global y) (quote 2))))"
#guard agree "(throw (quote a) (quote 1))"
#guard agree "(handle (prim car (quote 1)) ((error c (quote caught))))"
#guard agree "(fence () (dispatch (vau (o e) (lex 0 0)) a b))"
#guard agree "(opapp (vau (o e) (prim eval (prim car (lex 0 0)) (lex 0 1))) (cons 1 2))"
#guard agree "(prim eval (quote (or nil (cond (nil 1) (t 2)))))"
-- A `dynbind` puts the contents back on a value and on a throw, and a cell
-- bound twice, in one `dynbind` or in nested ones, gets its first contents.
#guard agree "(seq (set! (dyn d) (quote 0)) (dynbind (((dyn d) (quote 1)) ((dyn d) (quote 2))) (dynbind (((dyn d) (quote 3))) (dyn d))))"
#guard (machine "(seq (set! (dyn d) (quote 0)) (dynbind (((dyn d) (quote 1)) ((dyn d) (quote 2))) (dynbind (((dyn d) (quote 3))) (dyn d))) (dyn d))").1 == "0"
#guard (machine "(seq (set! (dyn d) (quote 0)) (catch (quote a) (dynbind (((dyn d) (quote 1))) (throw (quote a) (quote 9)))) (dyn d))").1 == "0"
-- A cell without contents has none again.
#guard agree "(seq (dynbind (((dyn d) (quote 1))) (dynbind (((dyn d) (quote 2))) (dyn d))) (dyn d))"

/-! ## The peak of a loop -/

/-- A loop that counts down from `n` by a tail call, the call placed by
`wrap`. -/
def loop (wrap : String → String) (n : Nat) : String :=
  "(letrec ((f (lambda (n) (if (prim = (lex 0 0) (quote 0)) (quote done) " ++
    wrap "(app (lex 1 0) (prim - (lex 0 0) (quote 1)))" ++ ")))) (app (lex 0 0) (quote " ++
    toString n ++ ")))"

#guard machine (loop id 3) == ("DONE", 3)
#guard machine (loop id 100) == ("DONE", 3)

/-- The same loop, each call inside a `dynbind`. -/
def dynLoop : Nat → String := loop (fun c => "(dynbind (((dyn d) (lex 0 0))) " ++ c ++ ")")

#guard machine (dynLoop 3) == ("DONE", 5)
#guard machine (dynLoop 100) == ("DONE", 5)

/-- The same loop, each call an operand: not a tail call. -/
def growing : Nat → String := loop (fun c => "(prim cons (quote 1) " ++ c ++ ")")

#guard (machine (growing 3)).2 < (machine (growing 10)).2
#guard (machine (growing 10)).2 < (machine (growing 100)).2

end LamedhTest.Machine
