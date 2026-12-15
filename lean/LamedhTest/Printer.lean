import Lamedh.Printer
import Lamedh.Primitives

/-!
# Tests for the PRIN1 printer (`prin1`)

Expected strings are the Rust reference's output (`src/printer.rs`; checked
with `lamedh -s '(print ...)'`) and the conformance cases of
`conformance/cases/60-printer.lisp` whose values are in the Core subset:
`print/nil-is-empty-list`, `print/string-quote-escape`,
`print/improper-list`, and the printed list of
`print/read-print-roundtrip` (its float element is outside Core, D7).
The float, char, array, record and infinity/NaN cases are outside the Core
value domain and have no Lean counterpart.
-/

namespace LamedhTest

open Lamedh

def pi (n : Int) : Value := .int (BitVec.ofInt 64 n)

/-- Allocate `c`, returning its location as a value. -/
def mk (c : Cell) : StateM Store Value := fun s =>
  let (n, s₁) := s.alloc c
  (.loc n, s₁)

def mkStr (x : String) : StateM Store Value := mk (.str x)

def mkCons (a d : Value) : StateM Store Value := mk (.cons a d)

/-- Build a proper list. -/
def mkList : List Value → StateM Store Value
  | [] => pure .nil
  | v :: vs => do
    let r ← mkList vs
    mkCons v r

/-- Print the value built by `m` from the empty store. -/
def show' (m : StateM Store Value) : String :=
  let (v, s) := m.run Store.empty
  prin1 s v

/-! Atoms and `NIL` in every position (conformance `print/nil-is-empty-list`). -/
#guard prin1 Store.empty .nil == "()"
#guard prin1 Store.empty (pi 42) == "42"
#guard prin1 Store.empty (pi (-3)) == "-3"
#guard prin1 Store.empty (pi (-9223372036854775808)) == "-9223372036854775808"
#guard prin1 Store.empty (pi 9223372036854775807) == "9223372036854775807"
#guard prin1 Store.empty (.sym "FOO") == "FOO"
#guard prin1 Store.empty (.sym "T") == "T"
#guard show' (mkList [.nil]) == "(())"
#guard show' (mkCons (pi 1) .nil) == "(1)"
#guard show' (mkCons .nil .nil) == "(())"
#guard show' (mkList [.nil, .nil]) == "(() ())"
#guard show' (mkList [pi 1, .nil, pi 2]) == "(1 () 2)"

/-! Lists (`print/improper-list`; the reference prints `(1 (2) ())`,
`(A . B)`, `(1 2 . 3)`). -/
#guard show' (mkCons (.sym "A") (.sym "B")) == "(A . B)"
#guard show' (do let t ← mkCons (pi 2) (pi 3); mkCons (pi 1) t) == "(1 2 . 3)"
#guard show' (do let i ← mkList [pi 2]; mkList [pi 1, i, .nil]) == "(1 (2) ())"
#guard show' (mkCons .nil (.sym "B")) == "(() . B)"
#guard show' (do let i ← mkCons (.sym "B") (.sym "C"); mkList [.sym "A", i]) == "(A (B . C))"

/- `(a (b . c) "s" -3)`, the list of `print/read-print-roundtrip` minus its
float: the reference prints `(A (B . C) "s" -3)`. -/
#guard show' (do
  let bc ← mkCons (.sym "B") (.sym "C")
  let s ← mkStr "s"
  mkList [.sym "A", bc, s, pi (-3)]) == "(A (B . C) \"s\" -3)"

/-! Strings (`print/string-quote-escape`: `"a\"b"` prints as itself). -/
#guard show' (mkStr "hi") == "\"hi\""
#guard show' (mkStr "a\"b") == "\"a\\\"b\""
#guard show' (mkStr "") == "\"\""
#guard show' (mkStr "a\\b\n\t\r\x00z") == "\"a\\\\b\\n\\t\\r\\0z\""
/- `'` and non-ASCII print raw; other controls print raw in a string. -/
#guard show' (mkStr "it's é\x01") == "\"it's é\x01\""
/- `print/prin1-to-string-quotes-string`: the string whose text is `"hi"`
(quotes included) prints as `"\"hi\""`. -/
#guard show' (mkStr "\"hi\"") == "\"\\\"hi\\\"\""

/-! Closures, operatives, primitives, environments: the reference placeholders. -/
#guard show' (mk (.prim .car)) == "<builtin>"
#guard show' (mk (.closure ["X"] none (.quote .nil) 0)) == "<lambda>"
#guard show' (mk (.operative "X" "E" (.quote .nil) 0)) == "<vau>"
#guard show' (mk (.env [] none)) == "<environment>"
#guard show' (do let c ← mk (.prim .cons); mkList [c]) == "(<builtin>)"

/-! Conditions: `#<error "msg">`, plus the printed data when it is not `NIL`;
the message is written as Rust's `{:?}`. -/
#guard show' (mk (.condition "m" .nil)) == "#<error \"m\">"
#guard show' (do let d ← mkList [pi 1, pi 2]; mk (.condition "m" d)) == "#<error \"m\" (1 2)>"
#guard show' (do let x ← mkStr "x"; let d ← mkList [pi 1, x]; mk (.condition "m" d))
    == "#<error \"m\" (1 \"x\")>"
#guard show' (mk (.condition "a\"b\n'é" .nil)) == "#<error \"a\\\"b\\n'é\">"
#guard show' (mk (.condition "q\x01r\x7f" .nil)) == "#<error \"q\\u{1}r\\u{7f}\">"
#guard show' (mk (.condition "a\x00b" (.sym "D"))) == "#<error \"a\\0b\" D>"

/-! An unallocated location and the bound. -/
#guard prin1 Store.empty (.loc 7) == "<unallocated>"
#guard printValue 0 Store.empty .nil == "..."
#guard printValue 1 Store.empty .nil == "()"

/-! A long list is printed in full under the default bound. -/
#guard show' (mkList ((List.range 50).map fun n => pi (Int.ofNat n)))
    == "(" ++ " ".intercalate ((List.range 50).map toString) ++ ")"

/-! `error` with a non-string message converts it with the printer. -/
#guard (match Prim.apply .error [.sym "BOOM"] Store.empty with
  | .err (.loc n) s => s.cells n == some (.condition "BOOM" .nil)
  | _ => false)

end LamedhTest
