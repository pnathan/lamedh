import Lamedh

/-!
# `lamedh-core-ref`: the executable reference for the Core (#919)

`lamedh-core-ref --run FILE…` runs surface programs: it loads the files in
order into one world and exits 0, or stops at the first error with exit
status 1 and `Error: …` on stderr, as the `lamedh` CLI does. The files
usually begin with those of `skin/world.txt`; `skin/lamedh` passes them.

With no argument it reads ONE Core term in the D4 text form from stdin, runs it in the initial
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

/-- The fixed evaluator bound. It bounds the recursion depth of
`eval`, so it is kept small enough for the C stack. -/
def bound : Nat := 10000

/-- The step limit of a run: far more than any run reaches. -/
def stepLimit : Nat := 1000000000000000

/-- What a condition says. -/
def conditionText (s : Store) (c : Value) : String :=
  match KPrim.errorMessage.out [c] s with
  | .newStr m => m
  | _ => prin1 s c

/-- Report a failed run: the output so far, then the message. -/
def fail (path : String) (s : Store) (m : String) : IO (Option Store) := do
  IO.print s.out
  (← IO.getStdout).flush
  IO.eprintln s!"Error: {m} ({path})"
  return none

/-- Evaluate the forms `ds` in order, writing the output of each as it
completes. `none` after an error, which is reported on stderr. A recursion and
not a `for` loop: a loop keeps a second reference to the store across the
call, so that the whole store is copied at each form. -/
def runForms (path : String) (ρ : Env) : List Datum.Datum → Store → IO (Option Store)
  | [], s => return some s
  | d :: ds, s =>
    match Skin.runForm stepLimit s ρ d with
    | some (.ok _ s₁) => do
      let (out, s₂) := Skin.takeOutput s₁
      IO.print out
      runForms path ρ ds s₂
    | some (.err c s₁) => fail path s₁ (conditionText s₁ c)
    | some (.throw tag v s₁) =>
      fail path s₁ s!"no catch for tag {prin1 s₁ tag} (value {prin1 s₁ v})"
    | some .outOfFuel | none => fail path Store.empty "step limit"

/-- Evaluate the forms of a file in order; see `runForms`. -/
def runFile (path : String) (ρ : Env) (s : Store) : IO (Option Store) := do
  match Skin.readAll (← IO.FS.readFile path) with
  | .error e => fail path (Skin.takeOutput s).2 e
  | .ok ds => runForms path ρ ds s

/-- The value of the last of the forms `ds`, printed, and no reason; or
`ERROR` and the reason. What the forms write is dropped. -/
def valueText (s : Store) (ρ : Env) (ds : List Datum.Datum) : String × String :=
  let rec go (s : Store) (text : String) : List Datum.Datum → String × String
    | [] => (text, "")
    | d :: ds =>
      match Skin.runForm stepLimit s ρ d with
      | some (.ok v s₁) => go s₁ (if ds.isEmpty then prin1 s₁ v else text) ds
      | some (.err c s₁) => ("ERROR", conditionText s₁ c)
      | some (.throw tag _ s₁) => ("ERROR", s!"no catch for tag {prin1 s₁ tag}")
      | _ => ("ERROR", "step limit")
  go s "" ds

/-- `--run FILE… [--each FILE…]`: load the files before `--each` in order
into one world. Then evaluate each file after it in its own copy of that
world, and write the printed value of its last form, or `ERROR`, and the
character U+001E; the reason of an `ERROR` goes to stderr, with a U+001E
after each file. The copy has no capability, as the host that defines the
conformance cases has none (`tests/test_conformance.rs`). -/
def runFiles (paths : List String) : IO UInt32 := do
  let mut s := World.init.1
  for p in paths.takeWhile (· != "--each") do
    match ← runFile p World.init.2 s with
    | some s₁ => s := s₁
    | none => return 1
  let ρ := World.init.2
  let s₀ := match s.cells ρ with
    | some (.env bs (.root _)) => s.set ρ (.env bs (.root (some [])))
    | _ => s
  for p in (paths.dropWhile (· != "--each")).drop 1 do
    let (text, reason) := match Skin.readAll (← IO.FS.readFile p) with
      | .ok ds => valueText s₀ ρ ds
      | .error e => ("ERROR", e)
    IO.print s!"{text}\x1e"
    IO.eprint s!"{reason}\x1e"
  return 0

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

def runTerm : IO UInt32 := do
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

def main (args : List String) : IO UInt32 := do
  match args with
  | [] => runTerm
  | "--run" :: paths => runFiles paths
  | _ =>
    IO.eprintln "usage: lamedh-core-ref < TERM | lamedh-core-ref --run FILE... [--each FILE...]"
    return 2
