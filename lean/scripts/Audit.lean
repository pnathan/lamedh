/-
Audit of the built `lamedh` Lean package (#812). Trusted: CI runs the
base branch's copy of this file, never a PR's.

  lake env lean --run scripts/Audit.lean theorems.txt

Fails (exit 1) when
  * any constant defined in a `Lamedh*` module depends on an axiom outside
    `propext`, `Classical.choice`, `Quot.sound` (this catches `sorry`, which
    is the axiom `sorryAx`, `native_decide`, which is `Lean.ofReduceBool`,
    and any user `axiom`);
  * any such constant is an axiom, an opaque constant, or unsafe;
  * a manifest line names a missing constant, or a proof whose type is not
    exactly its statement constant.
-/
import Lean
open Lean

def allowedAxioms : List Name := [``propext, ``Classical.choice, ``Quot.sound]

def ownModule (env : Environment) (n : Name) : Bool :=
  match env.getModuleIdxFor? n with
  | some idx =>
    let m := env.header.moduleNames[idx.toNat]!
    m.getRoot == `Lamedh || m.getRoot == `LamedhTest
  | none => false

def axiomsOf (env : Environment) (n : Name) : IO (Array Name) := do
  let ctx : Core.Context := { fileName := "<audit>", fileMap := default }
  let (axs, _) ← (collectAxioms n : CoreM (Array Name)).toIO ctx { env }
  return axs

/-- Manifest lines: `.ok (proof, statement)`, or `.error line` if malformed. -/
def parseManifest (text : String) : List (Except String (Name × Name)) :=
  text.splitOn "\n" |>.filterMap fun line =>
    let line := line.trimAscii.toString
    if line.isEmpty || line.startsWith "#" then none else
    match line.splitOn " " |>.filter (· ≠ "") with
    | [p, s] => some (.ok (p.toName, s.toName))
    | _ => some (.error line)

unsafe def main (args : List String) : IO UInt32 := do
  let some manifestPath := args.head? | IO.eprintln "usage: Audit <theorems.txt>"; return 2
  initSearchPath (← findSysroot)
  let env ← importModules #[{module := `Lamedh}, {module := `LamedhTest}] {} (trustLevel := 0)
  let mut errors : Array String := #[]
  let mut checked := 0
  for (n, ci) in env.constants.map₁.toList do
    unless ownModule env n do continue
    checked := checked + 1
    match ci with
    | .axiomInfo _ => errors := errors.push s!"{n}: is an axiom"
    | .opaqueInfo _ => errors := errors.push s!"{n}: is opaque (partial/opaque/implemented_by)"
    | _ => pure ()
    if ci.isUnsafe then errors := errors.push s!"{n}: is unsafe"
    for ax in (← axiomsOf env n) do
      unless allowedAxioms.contains ax do
        errors := errors.push s!"{n}: depends on axiom {ax}"
  let manifest := parseManifest (← IO.FS.readFile manifestPath)
  if manifest.isEmpty then errors := errors.push "manifest is empty"
  for entry in manifest do
    let (p, s) ← match entry with
      | .ok ps => pure ps
      | .error line =>
        errors := errors.push s!"manifest: malformed line: {line}"; continue
    match env.find? p, env.find? s with
    | none, _ => errors := errors.push s!"manifest: proof {p} not found"
    | _, none => errors := errors.push s!"manifest: statement {s} not found"
    | some pc, some sc =>
      unless pc matches .thmInfo _ do
        errors := errors.push s!"manifest: {p} is not a theorem"
      unless sc.type == .sort .zero do
        errors := errors.push s!"manifest: {s} is not a Prop"
      unless (s.getPrefix == `Lamedh.Spec) do
        errors := errors.push s!"manifest: {s} is not in Lamedh.Spec"
      unless pc.type == .const s [] do
        errors := errors.push s!"manifest: type of {p} is not exactly {s}"
  for e in errors do IO.eprintln s!"AUDIT-FAIL {e}"
  IO.println s!"audit: {checked} constants, {manifest.length} manifest theorems, {errors.size} errors"
  return if errors.isEmpty then 0 else 1
