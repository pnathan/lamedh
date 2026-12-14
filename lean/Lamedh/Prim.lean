/-!
# The mechanized primitives (names)

The D3 primitives (#889) whose meaning is a function of their argument
values and the store alone: `cons car cdr eq atom null + - * < =` and
`error`. Their semantics is `Prim.apply` (`Lamedh.Primitives`).

The remaining D3 primitives (`eval`, `the-environment`, `make-environment`,
environment lookup and definition) read or extend the current environment
or re-enter the evaluator, so they are given with the evaluator and the
environment model (L7, #917), not here.

`Prim` is kept free of other imports so that `Value` can carry a primitive
as a first-class value (`Cell.prim`).
-/
namespace Lamedh

inductive Prim where
  | cons
  | car
  | cdr
  | eq
  | atom
  | null
  | add
  | sub
  | mul
  | lt
  | numEq
  | error
deriving Repr, BEq, DecidableEq

/-- The Core text name of a primitive (D4: symbols are uppercased). -/
def Prim.name : Prim → String
  | .cons => "CONS"
  | .car => "CAR"
  | .cdr => "CDR"
  | .eq => "EQ"
  | .atom => "ATOM"
  | .null => "NULL"
  | .add => "+"
  | .sub => "-"
  | .mul => "*"
  | .lt => "<"
  | .numEq => "="
  | .error => "ERROR"

/-- The primitive a `(prim SYM ...)` name denotes, if it is one of these. -/
def Prim.ofName : String → Option Prim
  | "CONS" => some .cons
  | "CAR" => some .car
  | "CDR" => some .cdr
  | "EQ" => some .eq
  | "ATOM" => some .atom
  | "NULL" => some .null
  | "+" => some .add
  | "-" => some .sub
  | "*" => some .mul
  | "<" => some .lt
  | "=" => some .numEq
  | "ERROR" => some .error
  | _ => none

end Lamedh
