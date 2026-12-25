import Lamedh

/-!
# `lamedh-core-ref`: the executable reference for the Core (#919)

Reads ONE Core term in the D4 text form from stdin, runs it in the initial
world with the fixed bound `bound`, and reports the outcome.

I/O contract (what `conformance/ports/run-lean.py`, #921, relies on):

| outcome                    | stdout            | stderr                         | exit |
|----------------------------|-------------------|--------------------------------|------|
| value `v`                  | `prin1` of `v`    | empty                          | 0    |
| `err` (signalled condition)| `ERROR`           | `status: err` + the condition  | 0    |
| uncaught `throw`           | `ERROR`           | `status: throw` + tag, value   | 0    |
| `outOfFuel`                | `OUT-OF-FUEL`     | `status: out-of-fuel`          | 0    |
| unreadable / not a Core term | empty           | `status: parse-error` + reason | 2    |

`ERROR` for both `err` and an uncaught `throw` matches the corpus EXPECT
`ERROR` and the Rust CLI, which treats an uncaught throw as an error
(`lamedh -s '(throw (quote a) 1)'` fails, message on stderr). stdout alone
cannot tell a value from a non-value (the symbol `ERROR` prints as
`ERROR`), so the decisive channel is stderr: it is empty exactly when the
outcome is a value, and otherwise its FIRST line is `status: <kind>`.
Everything after the first stderr line is diagnostic and not part of the
contract. stdout is one line, newline-terminated.

`bound` counts evaluator DEPTH, tail calls included: the Rust evaluator runs
a tail-recursive loop in constant depth, but here a 5000-iteration loop
already exhausts `bound` and prints `OUT-OF-FUEL` where Rust returns a
value. A consumer must treat `OUT-OF-FUEL` as INCONCLUSIVE (neither a pass
nor a mismatch), never as agreement or disagreement with Rust.

`bound` is Lean's totality measure (the evaluator's fuel argument), not
Lamedh's `with-fuel` (D11, #809).
-/

open Lamedh

/-- The fixed evaluator bound. Not larger because the evaluator's store is a
function chain, so a diverging term costs roughly cubic time in the bound:
10000 is ~1.4 s, 30000 is ~14 s (measured; revisit when the store gets a
flatter representation). -/
def bound : Nat := 10000

/-- Read all of stdin. -/
def readAll (h : IO.FS.Stream) : IO String := do
  let mut acc := ""
  for _ in [0:1000000000] do
    let line ← h.getLine
    if line.isEmpty then break
    acc := acc ++ line
  return acc

def report (kind : String) (detail : String) : IO Unit :=
  IO.eprintln s!"status: {kind}\n{detail}"

def main : IO UInt32 := do
  let src ← readAll (← IO.getStdin)
  match Datum.parse src with
  | .error e =>
    report "parse-error" e
    return 2
  | .ok d =>
    match Term.ofDatum d with
    | .error e =>
      report "parse-error" e
      return 2
    | .ok t =>
      match evalTop bound t with
      | .ok v s =>
        IO.println (prin1 s v)
        return 0
      | .err c s =>
        IO.println "ERROR"
        report "err" (prin1 s c)
        return 0
      | .throw tag v s =>
        IO.println "ERROR"
        report "throw" s!"{prin1 s tag} {prin1 s v}"
        return 0
      | .outOfFuel =>
        IO.println "OUT-OF-FUEL"
        report "out-of-fuel" s!"bound {bound}"
        return 0
