import Lamedh.Skin.Depth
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

/-- The tag of the throw by which the Skin asks its host for something. -/
def hostTag : String := "$K-HOST"

/-- Why the machine stopped. -/
inductive Stop where
  /-- It came to its end. -/
  | done (o : Outcome)
  /-- It is about to throw `hostTag`, with `n` steps left at the depth `d`. The host answers in
  the store `s` and the machine goes on by `resume`. -/
  | request (n : Nat) (d : Depth) (s : Store) (K : Kont)

/-- Run the machine to its end or to a request, with the bound on recursion of
`Lamedh.Skin.Depth`; `none` if that takes `n` steps
or more. A throw of `hostTag` is a request only if `asks` holds of the store:
a program can throw the tag too. -/
def runToStop (asks : Store → Bool) : Nat → Depth → State → Option Stop
  | 0, _, _ => none
  | n + 1, d, S =>
    match S with
    | .ret o [] => some (.done o)
    | .ret o (f :: K) =>
      match markOf f with
      | some counts => runToStop asks n (d.leave counts) (.ret o K)
      | none =>
        match requested asks o f with
        | some s => some (.request n d s K)
        | none =>
          let S : State := .ret o (f :: K)
          let ρ := callerOf S
          let (d, S) := enter ρ d (step S)
          runToStop asks n d S
    | .eval c K => runToStop asks n d (step (.eval c K))
where
  requested (asks : Store → Bool) (o : Outcome) (f : Frame) : Option Store :=
    match o, f with
    | .ok _ s, .throwVal (.sym t) => if t == hostTag && asks s then some s else none
    | _, _ => none

/-- The state after a request that was answered in `s`: the `throw` returns. -/
def resume (s : Store) (K : Kont) : State := .ret (.ok .nil s) K

/-- The form that runs `d` as a top-level form: `d` itself until the Skin
defines `$k-top`, and then `($k-top 'd)`, which expands the macros in `d`
before it runs (#814). -/
def topForm (s : Store) (ρ : Env) (d : Datum) : Datum :=
  match s.cells ρ with
  | some (.env bs _) =>
    if bs.any (·.1 == "$K-TOP") then
      .cons (.sym "$K-TOP") (.cons (.cons (.sym "QUOTE") (.cons d .nil)) .nil)
    else d
  | _ => d

/-- The text written so far, and the store with none. -/
def takeOutput (s : Store) : String × Store :=
  let ⟨a, m, f, o, b, p⟩ := s
  (o, ⟨a, m, f, "", b, p⟩)

end Lamedh.Skin
