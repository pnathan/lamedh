import Lamedh.Term
import Lamedh.Value
import Lamedh.Reader

/-!
# Tests for the Core term reader (`Term.ofDatum`)

Each `#guard` parses a fixed input and converts it to a term (`check`), or
checks that reading fails (`checkErr`). `docs/core.md` does not exist yet
(#891), so the grammar examples here are the D4 text form of every `Term`
constructor, taken from #811.
-/

namespace LamedhTest

open Lamedh
open Lamedh.Datum

def termOf (input : String) : Except String Term :=
  (parse input).bind Term.ofDatum

def sameTerm (a b : Except String Term) : Bool :=
  match a, b with
  | .ok x, .ok y => x == y
  | .error x, .error y => x == y
  | _, _ => false

def checkTerm (input : String) (expected : Term) : Bool :=
  sameTerm (termOf input) (.ok expected)

def checkTermErr (input : String) : Bool :=
  match termOf input with
  | .error _ => true
  | .ok _ => false

-- variables: the D4 tagged heads
#guard checkTerm "(lex 0 0)" (.var (.lex 0 0))
#guard checkTerm "(lex 12 345)" (.var (.lex 12 345))
#guard checkTerm "(global CAR)" (.var (.global "CAR"))
#guard checkTerm "(dyn *foo*)" (.var (.dyn "*FOO*"))
-- quote: any datum, in plain reader form
#guard checkTerm "(quote 42)" (.quote (.int 42))
#guard checkTerm "(quote hello)" (.quote (.sym "HELLO"))
#guard checkTerm "(quote nil)" (.quote .nil)
#guard checkTerm "(quote \"a\\nb\")" (.quote (.str "a\nb"))
#guard checkTerm "(quote (a 1 \"x\"))" (.quote (.cons (.sym "A") (.cons (.int 1) (.cons (.str "x") .nil))))
#guard checkTerm "(quote (a . b))" (.quote (.cons (.sym "A") (.sym "B")))
-- lambda: proper and dotted parameter lists
#guard checkTerm "(lambda (x y) (lex 0 0))" (.lambda ["X", "Y"] none (.var (.lex 0 0)))
#guard checkTerm "(lambda (x . r) (lex 0 1))" (.lambda ["X"] (some "R") (.var (.lex 0 1)))
#guard checkTerm "(lambda () (quote nil))" (.lambda [] none (.quote .nil))
-- lambda: a bare symbol is a rest-only parameter list
#guard checkTerm "(lambda r (lex 0 0))" (.lambda [] (some "R") (.var (.lex 0 0)))
#guard checkTerm "(lambda args (app (global LIST) (lex 0 0)))"
  (.lambda [] (some "ARGS") (.app (.var (.global "LIST")) [.var (.lex 0 0)]))
-- vau: exactly (ops env), ops bound to the whole operand list (KERNEL.md §VI)
#guard checkTerm "(vau (x e) (quote 1))" (.vau "X" "E" (.quote (.int 1)))
#guard checkTerm "(vau (o e) (lex 0 0))" (.vau "O" "E" (.var (.lex 0 0)))
#guard checkTerm "(vau (ops env) (global CAR))" (.vau "OPS" "ENV" (.var (.global "CAR")))
-- app / opapp / dispatch (D1 keeps dispatch)
#guard checkTerm "(app (global F))" (.app (.var (.global "F")) [])
#guard checkTerm "(app (global F) (lex 0 0) (quote 1))" (.app (.var (.global "F")) [.var (.lex 0 0), .quote (.int 1)])
#guard checkTerm "(opapp (global F) A 3)" (.opapp (.var (.global "F")) [.sym "A", .int 3])
#guard checkTerm "(opapp (global F))" (.opapp (.var (.global "F")) [])
#guard checkTerm "(dispatch (lex 0 0) (quote x))" (.dispatch (.var (.lex 0 0)) [.cons (.sym "QUOTE") (.cons (.sym "X") .nil)])
-- if
#guard checkTerm "(if (prim EQ (lex 0 0) (quote 1)) (quote 1) (quote 2))"
  (.ite (.prim "EQ" [.var (.lex 0 0), .quote (.int 1)]) (.quote (.int 1)) (.quote (.int 2)))
-- let (parallel) and letrec
#guard checkTerm "(let ((x (quote 1)) (y (quote 2))) (lex 0 0))"
  (.let_ [("X", .quote (.int 1)), ("Y", .quote (.int 2))] (.var (.lex 0 0)))
#guard checkTerm "(let () (quote nil))" (.let_ [] (.quote .nil))
#guard checkTerm "(letrec ((f (lambda (x) (lex 0 0)))) (app (lex 0 0)))"
  (.letrec [("F", .lambda ["X"] none (.var (.lex 0 0)))] (.app (.var (.lex 0 0)) []))
-- set! on a variable
#guard checkTerm "(set! (global X) (quote 1))" (.set (.global "X") (.quote (.int 1)))
#guard checkTerm "(set! (lex 1 2) (app (global F) (lex 0 0)))"
  (.set (.lex 1 2) (.app (.var (.global "F")) [.var (.lex 0 0)]))
-- seq
#guard checkTerm "(seq (quote 1))" (.seq [.quote (.int 1)])
#guard checkTerm "(seq (quote 1) (set! (global X) (quote 2)))"
  (.seq [.quote (.int 1), .set (.global "X") (.quote (.int 2))])
-- dynbind
#guard checkTerm "(dynbind (((dyn X) (quote 1))) (lex 0 0))"
  (.dynbind [("X", .quote (.int 1))] (.var (.lex 0 0)))
#guard checkTerm "(dynbind () (quote nil))" (.dynbind [] (.quote .nil))
#guard checkTerm "(dynbind (((dyn A) (quote 1)) ((dyn B) (lex 0 0))) (quote nil))"
  (.dynbind [("A", .quote (.int 1)), ("B", .var (.lex 0 0))] (.quote .nil))
-- catch, throw, unwind-protect
#guard checkTerm "(catch (quote 1) (lex 0 0))" (.catch (.quote (.int 1)) (.var (.lex 0 0)))
#guard checkTerm "(throw (quote T) (quote 1))" (.throw (.quote (.sym "T")) (.quote (.int 1)))
#guard checkTerm "(unwind-protect (quote 1) (quote 2))"
  (.unwindProtect (.quote (.int 1)) (.quote (.int 2)))
-- handle: clauses of (CLASS SYM term)
#guard checkTerm "(handle (quote 1) ((ERROR E (lex 0 0))))"
  (.handle (.quote (.int 1)) [("ERROR", "E", .var (.lex 0 0))])
#guard checkTerm "(handle (quote 1) ())" (.handle (.quote (.int 1)) [])
-- fence: capabilities only, no budget (D11)
#guard checkTerm "(fence (SHELL NET) (quote 1))" (.fence ["SHELL", "NET"] (.quote (.int 1)))
#guard checkTerm "(fence () (quote 1))" (.fence [] (.quote (.int 1)))
-- prim: D3 primitive names, zero or more term arguments
#guard checkTerm "(prim + (lex 0 0) (quote 1))" (.prim "+" [.var (.lex 0 0), .quote (.int 1)])
#guard checkTerm "(prim - (lex 0 0))" (.prim "-" [.var (.lex 0 0)])
#guard checkTerm "(prim CAR (lex 0 0))" (.prim "CAR" [.var (.lex 0 0)])
#guard checkTerm "(prim THE-ENVIRONMENT)" (.prim "THE-ENVIRONMENT" [])
-- nested terms
#guard checkTerm "(let ((x (app (global F) (lex 0 0)))) (if (lex 0 0) (lex 0 1) (lex 0 2)))"
  (.let_ [("X", .app (.var (.global "F")) [.var (.lex 0 0)])]
    (.ite (.var (.lex 0 0)) (.var (.lex 0 1)) (.var (.lex 0 2))))

-- ill-formed input is rejected
#guard checkTermErr "FOO"
#guard checkTermErr "42"
#guard checkTermErr "\"str\""
#guard checkTermErr "nil"
#guard checkTermErr "()"
#guard checkTermErr "(lex 0)"
#guard checkTermErr "(lex 0 0 0)"
#guard checkTermErr "(lex -1 0)"
#guard checkTermErr "(lex x 0)"
#guard checkTermErr "(global 42)"
#guard checkTermErr "(global (a))"
#guard checkTermErr "(dyn)"
#guard checkTermErr "(dyn a b)"
#guard checkTermErr "(quote)"
#guard checkTermErr "(quote 1 2)"
#guard checkTermErr "(lambda (1) (quote 1))"
#guard checkTermErr "(lambda 1 (quote 1))"
#guard checkTermErr "(lambda \"r\" (quote 1))"
#guard checkTermErr "(lambda r)"
#guard checkTermErr "(lambda (x))"
#guard checkTermErr "(lambda (x) (quote 1) (quote 2))"
#guard checkTermErr "(vau ((x) e))"
#guard checkTermErr "(vau (a b c) (quote 1))"
#guard checkTermErr "(vau ((a) e) (quote 1))"
#guard checkTermErr "(vau ((x . r) e) (quote 1))"
#guard checkTermErr "(vau (() e) (quote 1))"
#guard checkTermErr "(vau (o) (quote 1))"
#guard checkTermErr "(vau (o . e) (quote 1))"
#guard checkTermErr "(vau o (quote 1))"
#guard checkTermErr "(vau (o 1) (quote 1))"
#guard checkTermErr "(vau (o o) (quote 1))"
#guard checkTermErr "(vau (o e) (quote 1) (quote 2))"
#guard checkTermErr "(app)"
#guard checkTermErr "(seq)"
#guard checkTermErr "(seq (quote 1) . 2)"
#guard checkTermErr "(opapp)"
#guard checkTermErr "(opapp (global F) . 2)"
#guard checkTermErr "(dispatch (lex 0 0) a . b)"
#guard checkTermErr "(if (quote 1) (quote 2))"
#guard checkTermErr "(if (quote 1) (quote 2) (quote 3) (quote 4))"
#guard checkTermErr "(set! (quote 1) (quote 2))"
#guard checkTermErr "(set! (lex 0 0))"
#guard checkTermErr "(let ((x)) (quote 1))"
#guard checkTermErr "(let (x (quote 1)) (quote 1))"
#guard checkTermErr "(let ((x (quote 1))))"
#guard checkTermErr "(letrec ((x (quote 1)) (y)) (quote 1))"
#guard checkTermErr "(dynbind (((quote 1) (quote 2))) (lex 0 0))"
#guard checkTermErr "(dynbind ((x (quote 1))) (lex 0 0))"
#guard checkTermErr "(dynbind (((lex 0 0) (quote 1))) (lex 0 0))"
#guard checkTermErr "(dynbind (((global X) (quote 1))) (lex 0 0))"
#guard checkTermErr "(dynbind (((dyn 1) (quote 1))) (lex 0 0))"
#guard checkTermErr "(dynbind (((dyn X Y) (quote 1))) (lex 0 0))"
#guard checkTermErr "(dynbind (((dyn X))) (lex 0 0))"
#guard checkTermErr "(catch (quote 1))"
#guard checkTermErr "(throw (quote 1) (quote 2) (quote 3))"
#guard checkTermErr "(unwind-protect (quote 1))"
#guard checkTermErr "(handle (quote 1) (ERROR E (lex 0 0)))"
#guard checkTermErr "(handle (quote 1) (ERROR E))"
#guard checkTermErr "(handle (quote 1) (ERROR E (lex 0 0) extra))"
#guard checkTermErr "(handle)"
#guard checkTermErr "(fence (1) (quote 1))"
#guard checkTermErr "(fence SHELL (quote 1))"
#guard checkTermErr "(fence (SHELL))"
#guard checkTermErr "(prim (quote 1) (lex 0 0))"
#guard checkTermErr "(prim)"
#guard checkTermErr "(unknown-head 1)"
#guard checkTermErr "(app nil)"
#guard checkTermErr "((lex 0 0))"

-- decidable equality: `==` and `decide` agree, both reduce in the kernel
#guard (Term.var (.lex 0 0) == .var (.lex 0 0))
#guard !(Term.var (.lex 0 0) == .var (.lex 0 1))
#guard !(Term.var (.lex 0 0) == .quote (.int 0))
#guard decide (Term.vau "O" "E" (.quote .nil) ≠ .vau "O" "F" (.quote .nil))
#guard decide (Term.lambda [] (some "R") (.var (.lex 0 0)) ≠ .lambda ["R"] none (.var (.lex 0 0)))
#guard decide (Term.app (.var (.global "F")) [.quote (.int 1)] = .app (.var (.global "F")) [.quote (.int 1)])
#guard decide (Term.app (.var (.global "F")) [.quote (.int 1)] ≠ .app (.var (.global "F")) [.quote (.int 2)])
#guard decide (Term.let_ [("X", .quote .nil)] (.quote .nil) ≠ .let_ [("Y", .quote .nil)] (.quote .nil))
#guard decide (Term.dynbind [("X", .quote .nil)] (.quote .nil) ≠ .let_ [("X", .quote .nil)] (.quote .nil))
#guard decide (Term.handle (.quote .nil) [("E", "X", .var (.lex 0 0))]
  ≠ .handle (.quote .nil) [("E", "X", .var (.lex 0 1))])
#guard decide (Value.loc 3 = .loc 3)
#guard decide (Value.int 1 ≠ .int 2)
#guard decide (Var.dyn "X" ≠ .global "X")
example : LawfulBEq Term := inferInstance
-- kernel reduction (`#guard` runs compiled code; these do not)
example : Term.var (.lex 0 0) ≠ .quote .nil := by decide
example : Term.seq [] ≠ .prim "X" [] := by decide
example : Term.seq [.quote .nil] ≠ .seq [.var (.lex 0 0)] := by decide
example : Term.let_ [("X", .quote .nil)] (.quote .nil)
    ≠ .let_ [("X", .var (.lex 0 0))] (.quote .nil) := by decide
example : Term.handle (.quote .nil) [("E", "X", .seq [])]
    ≠ .handle (.quote .nil) [("E", "X", .prim "P" [])] := by decide
example : Term.vau "O" "E" (.app (.var (.global "F")) [.quote (.int 1)])
    = .vau "O" "E" (.app (.var (.global "F")) [.quote (.int 1)]) := by decide
example : (Term.var (.lex 0 0) == .quote .nil) = false := rfl
example : (Term.app (.var (.lex 0 0)) [] == .app (.var (.lex 0 0)) [.quote .nil]) = false := rfl
example : (Term.seq [.quote .nil] == .seq [.quote .nil]) = true := rfl
example : (Term.seq [.quote .nil] = .seq [.quote .nil]) := by decide

end LamedhTest
