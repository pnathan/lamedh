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

/-! ## Files

Files are an input of the run. A program sees them through the hash table
bound to `$HOST-FILES` in the global frame, which the Skin reads: path to
text, `ABSENT`, or `UNREADABLE` (there, but not text). The runner keeps the
location of the table and removes its name before a program runs. A form that asks for a path that is not there marks it
`WANTED`; the runner adds the file to the store the form started in and
evaluates the form again. Core's semantics is unchanged: a run is a function
of its initial store, which holds the files it reads. -/

/-- The global frame's name for the file table. -/
def filesName : String := "$HOST-FILES"

/-- The location of the file table of the world `ρ`. -/
def fileTable (s : Store) (ρ : Env) : Option Nat :=
  match s.cells ρ with
  | some (.env bs _) => (bs.lookup filesName).bind fun v => (tableOf s v).map Prod.fst
  | _ => none

/-- Remove the file table's name from the global frame, so that no program
can read or change it. -/
def hideTable (s : Store) (ρ : Env) : Store :=
  match s.cells ρ with
  | some (.env bs link) =>
    s.set ρ (.env (bs.map fun (x, v) => if x == filesName then (x, .nil) else (x, v)) link)
  | _ => s

/-- What a form asks the runner for. -/
inductive Want where
  /-- The file at a path. -/
  | file (path : String)
  /-- Line `n` of standard input, which `read` takes. -/
  | line (n : BitVec 64)

/-- The entries that are marked `WANTED`: a string key is a path, an integer
key a line of standard input. -/
def wanted (s : Store) (table : Option Nat) : List Want :=
  match table.bind fun l => tableOf s (.loc l) with
  | some (_, t) => t.filterMap fun (k, v) =>
    if v != .sym "WANTED" then none
    else match k with
      | .int n => some (.line n)
      | _ => (strOf s k).map .file
  | none => []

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

/-- Enter the next line of standard input, line `n`, in the table: `""` at its
end, `UNREADABLE` if it is not text. -/
def supplyLine (table : Nat) (s : Store) (n : BitVec 64) : IO Store := do
  let bytes ← try lineBytes (← IO.getStdin) catch _ => pure ByteArray.empty
  let (v, s) := match String.fromUTF8? bytes with
    | some x => let (l, s) := s.alloc (.str x); (Value.loc l, s)
    | none => (.sym "UNREADABLE", s)
  match tableOf s (.loc table) with
  | some (l, t) => return s.set l (.table (tablePut s (.int n) v t))
  | none => return s

/-- Enter the file at `path` in the table. `lib:NAME` is the library file
`NAME` in `lib`; `NAME` is a file name, not a path. -/
def supply (lib : String) (table : Nat) (s : Store) (path : String) : IO Store := do
  let name := (path.drop 4).toString
  let file :=
    if path.startsWith "lib:" then
      if name.contains '/' then none else some s!"{lib}/{name}"
    else some path
  let mut text : Option String := none
  let mut there := false
  if let some f := file then
    there ← System.FilePath.pathExists f
    text ← try pure (some (← IO.FS.readFile f)) catch _ => pure none
  let (k, s) := s.alloc (.str path)
  let (v, s) := match text with
    | some x => let (l, s) := s.alloc (.str x); (Value.loc l, s)
    | none => (.sym (if there then "UNREADABLE" else "ABSENT"), s)
  match tableOf s (.loc table) with
  | some (l, t) => return s.set l (.table (tablePut s (.loc k) v t))
  | none => return s

/-- `Skin.runForm`, with every file the form asks for that `give` allows. -/
def runSupplied (give : String → Bool) (lib : String) (table : Option Nat) (s : Store) (ρ : Env)
    (d : Datum.Datum) : IO (Option Outcome) := do
  let mut s := s
  for _ in [0:1000000000] do
    let r := Skin.runForm stepLimit s ρ d
    let paths := match r with
      | some (.ok _ s₁) | some (.err _ s₁) | some (.throw _ _ s₁) => wanted s₁ table
      | _ => []
    let paths := paths.filter fun
      | .file p => give p
      | .line _ => true
    match table with
    | some l =>
      if paths.isEmpty then return r
      for p in paths do
        s ← match p with
          | .file p => supply lib l s p
          | .line n => supplyLine l s n
    | none => return r
  return none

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
that the whole store is copied at each form. Without a file table nothing else
holds the store either; with one, `runSupplied` keeps it to run a form again. -/
def runForms (lib path : String) (table : Option Nat) (ρ : Env) :
    List Datum.Datum → Store → IO (Except UInt32 Store)
  | [], s => return .ok s
  | d :: ds, s => do
    let d := Skin.topForm s ρ d
    let r ← match table with
      | none => pure (Skin.runForm stepLimit s ρ d)
      | some _ => runSupplied (fun _ => true) lib table s ρ d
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
    match ← runSupplied (·.startsWith "lib:") lib table s ρ (Skin.topForm s ρ d) with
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
  -- The table exists once the Skin is loaded.
  let table := fileTable s ρ
  s := hideTable s ρ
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
