import Lamedh

/-!
# `lamedh-core-ref`: the executable reference for the Core (#919)

`lamedh-core-ref --run FILE…` (see `runFiles`) runs surface programs: it loads
the files in order into one world and exits 0, or stops at the first error with exit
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

/-! ## The host

A program reaches files, standard input and the clock by asking the runner. The
Skin puts the request `(WANTED kind a b)` in the mailbox, the hash table bound
to `$HOST` in the global frame, and throws `$K-HOST`. The runner stops the
machine there, carries the request out, puts `(OK . value)` or `(ERR .
message)` in its place and lets the `throw` return. Core's semantics is
unchanged: between two requests a run is the machine of `Lamedh.CEK` up to the
bound on recursion (`Lamedh.Skin.Depth`), and the
answers are inputs of the run. The runner keeps the location of the mailbox and
removes its name before a program runs. -/

/-- The global frame's name for the mailbox. -/
def mailboxName : String := "$HOST"

/-- The location of the mailbox of the world `ρ`. -/
def mailbox (s : Store) (ρ : Env) : Option Nat :=
  match s.cells ρ with
  | some (.env bs _) => (bs.lookup mailboxName).bind fun v => (tableOf s v).map Prod.fst
  | _ => none

/-- Remove the mailbox's name from the global frame, so that no program can
read or change it. -/
def hideMailbox (s : Store) (ρ : Env) : Store :=
  match s.cells ρ with
  | some (.env bs link) =>
    s.set ρ (.env (bs.map fun (x, v) => if x == mailboxName then (x, .nil) else (x, v)) link)
  | _ => s

/-- What a program asks the runner for. -/
structure Request where
  kind : String
  path : String
  text : String

/-- The request in the mailbox at `l`, if there is one. -/
def requestAt (s : Store) (l : Nat) : Option Request := do
  let (_, t) ← tableOf s (.loc l)
  let (_, v) ← t.head?
  let (w, v) ← pair v
  guard (w == .sym "WANTED")
  let (kind, v) ← pair v
  let (a, v) ← pair v
  let (b, _) ← pair v
  let .sym kind := kind | none
  some ⟨kind, (strOf s a).getD "", (strOf s b).getD ""⟩
where
  pair : Value → Option (Value × Value)
    | .loc c => match s.cells c with
      | some (.cons x y) => some (x, y)
      | _ => none
    | _ => none

/-- The bytes of the next line of `h` with its newline, empty at the end. Read
a byte at a time: `getLine` would replace bytes that are not UTF-8. The bound
is never reached. -/
def lineBytes (h : IO.FS.Stream) : IO ByteArray := do
  let mut acc := ByteArray.empty
  for _ in [0:1000000000] do
    let b ← h.read 1
    if b.isEmpty then break
    acc := acc ++ b
    if b.get! 0 == 10 then break
  return acc

/-- The answer to `r`. Without `files` the run may see no file but the
library's. `LIBRARY` is the request of `require` for the library file `NAME` in
`lib`, where `NAME` is a file name, not a path; every other path is the
program's and is taken as it is. A failure of the host is thrown. -/
def answer (files : Bool) (lib : String) (r : Request) : IO Datum.Datum := do
  let flag := fun (b : Bool) => if b then Datum.Datum.sym "T" else .nil
  let t := Datum.Datum.sym "T"
  let file : Option String := if files then some r.path else none
  match r.kind with
  | "LINE" =>
    let bytes ← try lineBytes (← IO.getStdin) catch _ => pure ByteArray.empty
    match String.fromUTF8? bytes with
    | some x => return .str x
    | none => throw (IO.userError "stream did not contain valid UTF-8")
  | "CLOCK" => return .int ((← IO.monoNanosNow) / 1000)
  | "LIBRARY" =>
    if r.path.contains '/' then throw (IO.userError "no such file")
    return .str (← IO.FS.readFile s!"{lib}/{r.path}")
  | "EXISTS" => match file with
    | some f => return flag (← System.FilePath.pathExists f)
    | none => return .nil
  | "READ" => match file with
    | some f => return .str (← IO.FS.readFile f)
    | none => throw (IO.userError "no such file")
  | "WRITE" => match file with
    | some f => IO.FS.writeFile f r.text; return t
    | none => throw (IO.userError "no such file")
  | "DIRECTORY-P" => match file with
    | some f => return flag (← System.FilePath.isDir f)
    | none => return .nil
  | "LIST" => match file with
    | some f =>
      let names := ((← System.FilePath.readDir f).map (·.fileName)).qsort (· < ·)
      return names.foldr (fun n ds => .cons (.str n) ds) .nil
    | none => throw (IO.userError "no such directory")
  | "MKDIR" => match file with
    -- The reference takes the empty path to be there.
    | some f => if !f.isEmpty then IO.FS.createDirAll f
                return t
    | none => throw (IO.userError "no such directory")
  | "DELETE" => match file with
    | some f => IO.FS.removeFile f; return t
    | none => throw (IO.userError "no such file")
  | k => throw (IO.userError s!"unknown request {k}")

/-- Carry out the request in the mailbox at `l` and put the reply there. -/
def serve (files : Bool) (lib : String) (l : Nat) (s : Store) : IO Store := do
  let some r := requestAt s l | return s
  let reply ← try
      pure (Datum.Datum.cons (.sym "OK") (← answer files lib r))
    catch e => pure (.cons (.sym "ERR") (.str (toString e)))
  let (v, s) := quoteDatum s reply
  match tableOf s (.loc l) with
  | some (l, t) => return s.set l (.table (tablePut s (.int 0) v t))
  | none => return s

/-- Run the machine from `S` with `n` steps, and carry out the requests it
makes of the host. A recursion, so that nothing holds the store while the
machine runs (see `runForms`). The bound `k` on the requests is never
reached. -/
def serveFrom (files : Bool) (lib : String) (l : Nat) :
    Nat → Nat → Skin.Depth → State → IO (Option Outcome)
  | 0, _, _, _ => return none
  | k + 1, n, d, S => do
    match Skin.runToStop (fun s => (requestAt s l).isSome) n d S with
    | none => return none
    | some (.done o) => return some o
    | some (.request n d s K) =>
      serveFrom files lib l k n d (Skin.resume (← serve files lib l s) K)

/-- `Skin.runForm`, with the requests that the form makes of the host carried
out. -/
def runServed (files : Bool) (lib : String) (l : Nat) (s : Store) (ρ : Env)
    (d : Datum.Datum) : IO (Option Outcome) :=
  serveFrom files lib l 1000000000000 stepLimit {} (.eval (Skin.formConfig s ρ d) [])

/-- What a condition says. -/
def conditionText (s : Store) (c : Value) : String :=
  match KPrim.errorMessage.out [c] s with
  | .newStr m => m
  | _ => prin1 s c

/-- Report a failed run: the output so far, then the message. -/
def fail (path : String) (s : Store) (m : String) : IO (Except UInt32 Store) := do
  IO.print s.out
  (← IO.getStdout).flush
  IO.eprintln s!"Error: {m} ({path})"
  return .error 1

/-- Evaluate the forms `ds` in order, writing the output of each as it
completes. `error n` when the run is over with exit status `n`: after `(exit
n)`, or 1 after an error, which is reported on stderr. A recursion and not a
`for` loop: a loop keeps a second reference to the store across the call, so
that the whole store is copied at each form. -/
def runForms (lib path : String) (table : Option Nat) (ρ : Env) :
    List Datum.Datum → Store → IO (Except UInt32 Store)
  | [], s => return .ok s
  | d :: ds, s => do
    let d := Skin.topForm s ρ d
    let r ← match table with
      | none => pure (Skin.runForm stepLimit s ρ d)
      | some l => runServed true lib l s ρ d
    match r with
    | some (.ok _ s₁) =>
      let (out, s₂) := Skin.takeOutput s₁
      IO.print out
      runForms lib path table ρ ds s₂
    | some (.err c s₁) => fail path s₁ (conditionText s₁ c)
    | some (.throw (.sym "$K-EXIT") (.int n) s₁) =>
      IO.print s₁.out
      return .error (n.toNat % 256).toUInt32
    | some (.throw tag v s₁) =>
      fail path s₁ (if s₁.isExhaustion tag then exhaustedText
        else s!"no catch for tag {prin1 s₁ tag} (value {prin1 s₁ v})")
    | some .outOfFuel | none => fail path Store.empty "step limit"

/-- Evaluate the forms of a file in order; see `runForms`. -/
def runFile (lib path : String) (table : Option Nat) (ρ : Env) (s : Store) : IO (Except UInt32 Store) := do
  match Skin.readAll (← IO.FS.readFile path) with
  | .error e => fail path (Skin.takeOutput s).2 e
  | .ok ds => runForms lib path table ρ ds s

/-- The value of the last of the forms `ds`, printed, and no reason; or
`ERROR` and the reason. What the forms write is dropped. -/
def valueText (lib : String) (table : Option Nat) (s : Store) (ρ : Env) (ds : List Datum.Datum) :
    IO (String × String) := do
  let mut s := s
  let mut text := ""
  for d in ds do
    let d := Skin.topForm s ρ d
    let r ← match table with
      | none => pure (Skin.runForm stepLimit s ρ d)
      | some l => runServed false lib l s ρ d
    match r with
    | some (.ok v s₁) => text := prin1 s₁ v; s := s₁
    | some (.err c s₁) => return ("ERROR", conditionText s₁ c)
    | some (.throw tag _ s₁) => 
      return ("ERROR", if s₁.isExhaustion tag then exhaustedText
        else s!"no catch for tag {prin1 s₁ tag}")
    | _ => return ("ERROR", "step limit")
  return (text, "")

/-- `(setq *argv* '("ARG"…))`. -/
def argvForm (args : List String) : Datum.Datum :=
  let list := args.foldr (fun a ds => .cons (.str a) ds) .nil
  .cons (.sym "SETQ") (.cons (.sym "*ARGV*")
    (.cons (.cons (.sym "QUOTE") (.cons list .nil)) .nil))

/-- `--run [--lib DIR] FILE… [--args ARG… | --each FILE…]`: load the files
into one world, in order. With `--args`, everything after it is `*ARGV*` of
the last of them, a program. With `--each`, evaluate each file after it in
its own copy of the world, and write the printed value of its last form, or
`ERROR`, and the character U+001E; the reason of an `ERROR` goes to stderr,
with a U+001E after each file. Such a copy has no capability, as the host
that defines the conformance cases has none (`tests/test_conformance.rs`),
and it is given only the library files, which need none. `--lib` is where the
library files that `require` reads are (`lib` by default). -/
def runFiles (argv : List String) : IO UInt32 := do
  let (lib, argv) := match argv with
    | "--lib" :: dir :: rest => (dir, rest)
    | _ => ("lib", argv)
  let ρ := World.init.2
  let isFlag := fun a => a == "--args" || a == "--each"
  let paths := argv.takeWhile (!isFlag ·)
  let (args, each) := match argv.dropWhile (!isFlag ·) with
    | "--args" :: rest => (rest, none)
    | "--each" :: rest => ([], some rest)
    | _ => ([], none)
  -- The last file is the program, unless the files of `--each` are.
  let world := if each.isSome then paths else paths.dropLast
  let program := if each.isSome then none else paths.getLast?
  let mut s := World.init.1
  for p in world do
    match ← runFile lib p none ρ s with
    | .ok s₁ => s := s₁
    | .error n => return n
  -- The mailbox exists once the Skin is loaded.
  let table := mailbox s ρ
  s := hideMailbox s ρ
  if !args.isEmpty then
    match Skin.runForm stepLimit s ρ (argvForm args) with
    | some (.ok _ s₁) => s := s₁
    | _ => IO.eprintln "Error: cannot set *ARGV*"; return 1
  if let some p := program then
    match ← runFile lib p table ρ s with
    | .ok s₁ => s := s₁
    | .error n => return n
  let s₀ := match s.cells ρ with
    | some (.env bs (.root _)) => s.set ρ (.env bs (.root (some [])))
    | _ => s
  for p in each.getD [] do
    let (text, reason) ← match Skin.readAll (← IO.FS.readFile p) with
      | .ok ds => valueText lib table s₀ ρ ds
      | .error e => pure ("ERROR", e)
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
    IO.eprintln "usage: lamedh-core-ref < TERM | lamedh-core-ref --run [--lib DIR] FILE... [--args ARG... | --each FILE...]"
    return 2
