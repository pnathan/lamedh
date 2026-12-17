import Lamedh.Wrap
import LamedhTest.Eval

/-!
# Tests for `wrap`, `unwrap` and application to values (#776, #924)

The values are built by evaluating a Core term in the initial world; the
specified operations of `Lamedh.Wrap` then act on that store. Nothing
here compares with the reference, which has no `wrap` yet; the expected
results are those of decisions 1 and 2 of #776 and the laws of
`Lamedh.Spec`.
-/

namespace LamedhTest.Wrap

open Lamedh
open Lamedh.Datum
open LamedhTest.Eval

/-- An operative `q` = `(vau (o e) o)` and a closure `c` =
`(lambda (a b) (cons b a))`, with the store that holds them. -/
def setup : Option (Value × Value × Store) :=
  match termOf
      "(prim cons (vau (o e) (lex 0 0))
        (prim cons (lambda (a b) (prim cons (lex 0 1) (lex 0 0))) (quote nil)))" with
  | .ok t =>
    match evalTop 100 t with
    | .ok v s =>
      match properList s v with
      | some [q, c] => some (q, c, s)
      | _ => none
    | _ => none
  | .error _ => none

def ev : Store → Env → Term → Outcome := fun s ρ t => eval 100 s ρ t

def root : Env := World.init.2

/-- The printed outcome of applying `f` to the printed list `vals`
(read as data, so its elements are values) with `applyW`. -/
def applyOn (pick : Value → Value → Store → Option (Value × Store)) (vals : String) : String :=
  match setup, parse vals with
  | some (q, c, s), .ok d =>
    match pick q c s with
    | some (f, s₁) =>
      let (l, s₂) := quoteDatum s₁ d
      match properList s₂ l with
      | some vs => showOutcome (applyW ev root f vs s₂)
      | none => "NOT A LIST"
    | none => "PICK FAILED"
  | _, _ => "SETUP FAILED"

def dispatchOn' (pick : Value → Value → Store → Option (Value × Store)) (ops : String) : String :=
  match setup, parse ops with
  | some (q, c, s), .ok d =>
    match pick q c s with
    | some (f, s₁) =>
      let (l, s₂) := quoteDatum s₁ d
      showOutcome (dispatchW ev root f l s₂)
    | none => "PICK FAILED"
  | _, _ => "SETUP FAILED"

def bare (q _c : Value) (s : Store) : Option (Value × Store) := some (q, s)
def closure (_q c : Value) (s : Store) : Option (Value × Store) := some (c, s)
def wrapped (q _c : Value) (s : Store) : Option (Value × Store) := wrapValue s q
def unwrappedC (_q c : Value) (s : Store) : Option (Value × Store) := unwrapValue s c

/-! ## The laws on values -/

-- unwrap (wrap q) is q itself (`eq`)
#guard match setup with
  | some (q, _, s) =>
    match wrapValue s q with
    | some (w, s₁) => (unwrapValue s₁ w).map (·.1) == some q
    | none => false
  | none => false
-- wrap (unwrap c) is c itself
#guard match setup with
  | some (_, c, s) =>
    match unwrapValue s c with
    | some (u, s₁) => (wrapValue s₁ u).map (·.1) == some c
    | none => false
  | none => false
-- single wrapping: wrap of a closure, of a wrapped value, unwrap of an operative
#guard match setup with
  | some (q, c, s) =>
    (wrapValue s c).isNone && (unwrapValue s q).isNone &&
      match wrapValue s q with
      | some (w, s₁) => (wrapValue s₁ w).isNone
      | none => false
  | none => false
-- a wrapped value prints as an applicative, an unwrapped one as an operative
#guard match setup with
  | some (q, c, s) =>
    match wrapValue s q, unwrapValue s c with
    | some (w, s₁), some (u, s₂) =>
      printValue 10 s₁ w == "<lambda>" && printValue 10 s₂ u == "<vau>"
    | _, _ => false
  | none => false

/-! ## Decision 2: a bare operative applied to values does not error -/

#guard applyOn bare "(1 2)" == "(1 2)"
#guard applyOn wrapped "(1 2)" == "(1 2)"
#guard applyOn closure "(1 2)" == "(2 . 1)"
#guard applyOn unwrappedC "(1 2)" == "(2 . 1)"
-- the reference today: `applyFn` still rejects a bare operative
#guard match setup with
  | some (q, _, s) =>
    showOutcome (applyFn ev root q [] s) ==
      "ERR: Not a function: <vau> (an operative receives unevaluated operands and cannot be applied)"
  | none => false

/-! ## Called with unevaluated operands -/

-- a bare operative receives the operands as written
#guard dispatchOn' bare "((+ 1 2) 4)" == "((+ 1 2) 4)"
-- its wrap evaluates them first: (wrap q) called as (f (+ 1 2) 4) => (3 4)
#guard dispatchOn' wrapped "((+ 1 2) 4)" == "(3 4)"
-- a closure evaluates them
#guard dispatchOn' closure "(1 2)" == "(2 . 1)"
-- its unwrap receives them as written and applies the closure to them
#guard dispatchOn' unwrappedC "(1 2)" == "(2 . 1)"
#guard dispatchOn' unwrappedC "((+ 1 2) 4)" == "(4 + 1 2)"

end LamedhTest.Wrap
