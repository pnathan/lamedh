import Lamedh.CEK
import Lamedh.Skin.Reader

/-!
# Running top-level forms (#1018)

A top-level form of a surface program is run as Core's `(eval 'form)` in
the root frame: the datum is allocated, `formTerm` gives its Core term, and
the machine of `Lamedh.CEK` runs it. The Skin (`skin/skin.lisp`) is itself
such a program, so all of it runs under Core's semantics; nothing in Lean
knows a surface form beyond those of `formTerm`.

`runForm_sound` (`LamedhTest/Skin.lean`) says that an outcome of `runForm` is
the outcome of `eval`, the definition, at some bound.
-/
namespace Lamedh.Skin

open Lamedh.Datum

/-- Run the machine to its end; `none` if that takes `n` steps or more. -/
def runState : Nat → State → Option Outcome
  | 0, _ => none
  | n + 1, S =>
    match S with
    | .ret o [] => some o
    | S => runState n (step S)

/-- The configuration that evaluates form `d` in `ρ`. -/
def formConfig (s : Store) (ρ : Env) (d : Datum) : Config :=
  let (v, s₁) := quoteDatum s d
  ⟨formTerm s₁ (s₁.nextFree + 1) v, ρ, s₁⟩

/-- Evaluate form `d` in `ρ`, in fewer than `n` machine steps. -/
def runForm (n : Nat) (s : Store) (ρ : Env) (d : Datum) : Option Outcome :=
  runState n (.eval (formConfig s ρ d) [])

/-- The text written so far, and the store with none. -/
def takeOutput (s : Store) : String × Store :=
  let ⟨a, m, f, o⟩ := s
  (o, ⟨a, m, f, ""⟩)

end Lamedh.Skin
