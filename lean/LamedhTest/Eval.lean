import Lamedh.Eval
import Lamedh.Reader

/-!
# Tests for the bounded evaluator (`Lamedh.eval`, L4, #914)

Each `#guard` reads a Core term in the D4 text form, evaluates it in the
initial world (`World.init`: the D3 primitives bound in the root frame)
within a fixed bound, and compares the printed value, or the condition's
message for an error. Expected results are those of the Rust reference on
the corresponding surface program (`lamedh -s`), noted beside each check.
-/

namespace LamedhTest.Eval

open Lamedh
open Lamedh.Datum

def termOf (input : String) : Except String Term :=
  (parse input).bind Term.ofDatum

/-- The outcome, printed: a value as the reference prints it, an error as
`ERR: message`, a throw as `THROW tag value`, exhaustion as
`OUT-OF-FUEL`. -/
def showOutcome : Outcome → String
  | .ok v s => printValue (2 * s.nextFree + 2) s v
  | .err (.loc l) s =>
    match s.cells l with
    | some (.condition m _) => "ERR: " ++ m
    | _ => "ERR"
  | .err .. => "ERR"
  | .throw tag v s =>
    "THROW " ++ printValue (2 * s.nextFree + 2) s tag ++ " " ++ printValue (2 * s.nextFree + 2) s v
  | .outOfFuel => "OUT-OF-FUEL"

/-- Evaluate `input` in the initial world within bound `n`. -/
def runN (n : Nat) (input : String) : String :=
  match termOf input with
  | .ok t => showOutcome (evalTop n t)
  | .error e => "READ: " ++ e

def run (input : String) : String := runN 100 input

/-! ## The bound -/

#guard runN 0 "(quote 1)" == "OUT-OF-FUEL"
#guard runN 1 "(quote 1)" == "1"
#guard runN 1 "(prim cons (quote 1) (quote 2))" == "OUT-OF-FUEL"
#guard runN 2 "(prim cons (quote 1) (quote 2))" == "(1 . 2)"
-- A larger bound does not change a result that did not run out.
#guard runN 50 "(prim cons (quote 1) (quote 2))" == "(1 . 2)"
-- (label loop (lambda () (loop))): never finishes, so runs out of every bound.
#guard runN 200 "(letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0)))" ==
  "OUT-OF-FUEL"

/-! ## quote -/

#guard run "(quote 42)" == "42"
#guard run "(quote -7)" == "-7"
#guard run "(quote foo)" == "FOO"
#guard run "(quote ())" == "()"
#guard run "(quote (a (b 1) . c))" == "(A (B 1) . C)"
#guard run "(quote \"hi\")" == "\"hi\""

/-! ## var: lex, global, dyn -/

#guard run "(global car)" == "<builtin>"
-- t  =>  T: the root frame binds T to itself.
#guard run "(global t)" == "T"
#guard run "(global zzz)" == "ERR: Unbound variable: ZZZ"           -- zzz
#guard run "(dyn *zzz*)" == "ERR: Unbound variable: *ZZZ*"
#guard run "(let ((x (quote 1)) (y (quote 2))) (lex 0 1))" == "2"
#guard run "(let ((x (quote 1))) (let ((y (quote 2))) (lex 1 0)))" == "1"
#guard run "(let ((x (quote 1))) (lex 0 5))" == "ERR: core error: no lexical slot (LEX 0 5)"
#guard run "(let ((x (quote 1))) (lex 3 0))" == "ERR: core error: no lexical slot (LEX 3 0)"

/-! ## lambda and app -/

#guard run "(lambda (x) (lex 0 0))" == "<lambda>"
#guard run "(app (lambda (x) (lex 0 0)) (quote 7))" == "7"
#guard run "(app (lambda (a b) (prim cons (lex 0 1) (lex 0 0))) (quote 1) (quote 2))" ==
  "(2 . 1)"
-- ((lambda (a . r) r) 1 2 3)  =>  (2 3)
#guard run "(app (lambda (a . r) (lex 0 1)) (quote 1) (quote 2) (quote 3))" == "(2 3)"
#guard run "(app (lambda r (lex 0 0)))" == "()"
-- Lexical scope: the closure sees its definition frame, not the caller's.
#guard run ("(let ((x (quote 1))) (let ((f (lambda () (lex 1 0)))) " ++
    "(let ((x (quote 2))) (app (lex 1 0)))))") == "1"
-- A primitive is a first-class value.
#guard run "(app (global cons) (quote 1) (quote 2))" == "(1 . 2)"
-- ((lambda (x) x))  =>  Error: lambda expected 1 arguments, got 0
#guard run "(app (lambda (x) (lex 0 0)))" == "ERR: lambda expected 1 arguments, got 0"
#guard run "(app (lambda (x) (lex 0 0)) (quote 1) (quote 2))" ==
  "ERR: lambda expected 1 arguments, got 2"
#guard run "(app (lambda (a . r) (lex 0 1)))" ==
  "ERR: lambda expected at least 1 arguments, got 0"
-- (1 2)  =>  Error: Not a function: 1
#guard run "(app (quote 1) (quote 2))" == "ERR: Not a function: 1"
-- A symbol operator: ((quote zzz) 1)  =>  Error: Not a function: the symbol ZZZ
#guard run "(app (quote zzz) (quote 1))" == "ERR: Not a function: the symbol ZZZ"
-- ((quote car) 1)  =>  ... (pass the function it names with #'CAR)
#guard run "(app (quote car) (quote 1))" ==
  "ERR: Not a function: the symbol CAR (pass the function it names with #'CAR)"
-- The name is looked up along the frame chain, as the reference's env.get:
-- (let ((f (lambda (x) x))) ((quote f) 2)) hints; (let ((f 1)) ((quote f) 2)) does not.
#guard run "(let ((f (lambda (x) (lex 0 0)))) (app (quote f) (quote 2)))" ==
  "ERR: Not a function: the symbol F (pass the function it names with #'F)"
#guard run "(let ((f (quote 1))) (app (quote f) (quote 2)))" ==
  "ERR: Not a function: the symbol F"
#guard run "(app (global car) (quote 1) (quote 2))" == "ERR: car requires exactly one argument"

/-! ## Operator first, then operands left to right (KERNEL Part VI)

Each operand assigns `x` and reads it back; the result records the order.
`(let ((x 0)) (cons (setq x 1) (setq x 2)))` is `(1 . 2)` in the reference. -/

#guard run ("(let ((x (quote 0))) (prim cons " ++
    "(set! (lex 0 0) (quote 1)) (set! (lex 0 0) (quote 2))))") == "(1 . 2)"
#guard run ("(let ((x (quote 0))) (app (global cons) " ++
    "(set! (lex 0 0) (quote 1)) (set! (lex 0 0) (quote 2))))") == "(1 . 2)"
-- Operands see the assignments of the operands before them.
#guard run ("(let ((x (quote 1))) (prim cons " ++
    "(seq (set! (lex 0 0) (prim + (lex 0 0) (quote 1))) (lex 0 0)) " ++
    "(seq (set! (lex 0 0) (prim * (lex 0 0) (quote 10))) (lex 0 0))))") == "(2 . 20)"
-- The operator is evaluated before the operands:
-- (let ((x 1)) (funcall (progn (setq x 10) (lambda (a) a)) (setq x (+ x 1))))  =>  11
#guard run ("(let ((x (quote 1))) (app (seq (set! (lex 0 0) (quote 10)) " ++
    "(lambda (a) (lex 0 0))) (set! (lex 0 0) (prim + (lex 0 0) (quote 1)))))") == "11"
-- An error in an operand stops evaluation: later operands do not run.
#guard run ("(let ((x (quote 0))) (seq (app (global cons) (prim car (quote 1)) " ++
    "(set! (lex 0 0) (quote 9))) (lex 0 0)))") == "ERR: CAR: expected a list, got 1"

/-! ## if -/

#guard run "(if (quote t) (quote 1) (quote 2))" == "1"
#guard run "(if (quote ()) (quote 1) (quote 2))" == "2"
#guard run "(if (quote 0) (quote 1) (quote 2))" == "1"
-- Only the selected branch runs.
#guard run "(if (quote ()) (global zzz) (quote 2))" == "2"
#guard run "(if (global zzz) (quote 1) (quote 2))" == "ERR: Unbound variable: ZZZ"

/-! ## let is parallel

`(let ((x 1)) (let ((x 2) (y x)) y))` is `1` in the reference: every
initializer is evaluated in the outer environment. -/

#guard run "(let ((x (quote 1))) (let ((x (quote 2)) (y (lex 0 0))) (lex 0 1)))" == "1"
#guard run "(let ((x (quote 1))) (let ((x (quote 2)) (y (lex 0 0))) (lex 0 0)))" == "2"
#guard run "(let () (quote 3))" == "3"
-- Initializers run left to right, in the outer frame.
#guard run ("(let ((x (quote 0))) (let ((a (set! (lex 0 0) (quote 1))) " ++
    "(b (set! (lex 0 0) (prim + (lex 0 0) (quote 1))))) (prim cons (lex 0 0) (lex 0 1))))") ==
  "(1 . 2)"
-- `let` agrees with the application of a lambda (T2, #923).
#guard run "(let ((x (quote 1)) (y (quote 2))) (prim cons (lex 0 1) (lex 0 0)))" ==
  run "(app (lambda (x y) (prim cons (lex 0 1) (lex 0 0))) (quote 1) (quote 2))"

/-! ## letrec -/

-- (label len (lambda (l) (if (null l) 0 (+ 1 (len (cdr l))))))
#guard run ("(letrec ((len (lambda (l) (if (prim null (lex 0 0)) (quote 0) " ++
    "(prim + (quote 1) (app (lex 1 0) (prim cdr (lex 0 0)))))))) " ++
    "(app (lex 0 0) (quote (a b c d))))") == "4"
-- Mutual recursion: even/odd.
#guard run ("(letrec ((ev (lambda (n) (if (prim = (lex 0 0) (quote 0)) (quote t) " ++
    "(app (lex 1 1) (prim - (lex 0 0) (quote 1)))))) " ++
    "(od (lambda (n) (if (prim = (lex 0 0) (quote 0)) (quote ()) " ++
    "(app (lex 1 0) (prim - (lex 0 0) (quote 1))))))) " ++
    "(prim cons (app (lex 0 0) (quote 10)) (app (lex 0 1) (quote 7))))") == "(T . T)"
-- Initializers run in order, each assigned before the next one runs.
#guard run "(letrec ((a (quote 1)) (b (prim + (lex 0 0) (quote 1)))) (lex 0 1))" == "2"

/-! ## set! -/

#guard run "(let ((x (quote 1))) (seq (set! (lex 0 0) (quote 5)) (lex 0 0)))" == "5"
#guard run "(let ((x (quote 1))) (set! (lex 0 0) (quote 5)))" == "5"
-- (progn (setq qq 5) qq)  =>  5: set! of an absent global creates it.
#guard run "(seq (set! (global qq) (quote 5)) (global qq))" == "5"
#guard run "(seq (set! (global car) (quote 5)) (global car))" == "5"
-- dyn and global name the same cell.
#guard run "(seq (set! (dyn *q*) (quote 5)) (global *q*))" == "5"
-- A closure sees a later assignment to a captured variable.
#guard run ("(let ((x (quote 1))) (let ((f (lambda () (lex 1 0)))) " ++
    "(seq (set! (lex 1 0) (quote 2)) (app (lex 0 0)))))") == "2"
-- A counter: two calls of one closure share its frame.
#guard run ("(let ((n (quote 0))) (let ((inc (lambda () (set! (lex 1 0) " ++
    "(prim + (lex 1 0) (quote 1)))))) (seq (app (lex 0 0)) (app (lex 0 0)) (lex 1 0))))") ==
  "2"
-- A global set! inside a closure writes the root frame.
#guard run "(seq (app (lambda () (set! (global g) (quote 3)))) (global g))" == "3"
#guard run "(let ((x (quote 1))) (set! (lex 0 4) (quote 5)))" ==
  "ERR: core error: no lexical slot (LEX 0 4)"

/-! ## seq -/

#guard run "(seq (quote 1) (quote 2) (quote 3))" == "3"
#guard run "(seq (prim car (quote 1)) (quote 2))" == "ERR: CAR: expected a list, got 1"

/-! ## prim -/

#guard run "(prim + (quote 1) (quote 2) (quote 3))" == "6"
#guard run "(prim car (quote (a b)))" == "A"
#guard run "(prim eq (quote a) (quote a))" == "T"
#guard run "(prim error (quote \"boom\"))" == "ERR: boom"
#guard run "(prim frob (quote 1))" == "ERR: core error: unknown primitive FROB"
-- The 64-bit wrap of D3.
#guard run "(prim + (quote 9223372036854775807) (quote 1))" == "-9223372036854775808"

/-! ## catch and throw (L5, #915)

Reference programs (`lamedh -s`) beside each check. -/

-- (catch 'a (throw 'a 1)) => 1
#guard run "(catch (quote a) (throw (quote a) (quote 1)))" == "1"
-- (catch 'a 5) => 5
#guard run "(catch (quote a) (quote 5))" == "5"
-- Tags compare by EQUAL: (catch '(a b) (throw (list 'a 'b) 2)) => 2
#guard run "(catch (quote (a b))
  (throw (prim cons (quote a) (prim cons (quote b) (quote ()))) (quote 2)))" == "2"
-- (catch "s" (throw "s" 3)) => 3; each quote allocates its own string.
#guard run "(catch (quote \"s\") (throw (quote \"s\") (quote 3)))" == "3"
-- (catch 1 (throw 1 2)) => 2
#guard run "(catch (quote 1) (throw (quote 1) (quote 2)))" == "2"
-- (catch (lambda (x) x) (throw (lambda (x) x) 1)) => 1: closures with the
-- same parameters, body and environment are equal.
#guard run "(catch (lambda (X) (lex 0 0)) (throw (lambda (X) (lex 0 0)) (quote 1)))" == "1"
-- A non-matching catch passes the throw on: (catch 'a (catch 'b (throw 'a 4))) => 4
#guard run "(catch (quote a) (catch (quote b) (throw (quote a) (quote 4))))" == "4"
-- The innermost matching catch takes it: (catch 'b (cons 1 (catch 'b (throw 'b 2)))) => (1 . 2)
#guard run "(catch (quote b) (prim cons (quote 1) (catch (quote b) (throw (quote b) (quote 2)))))" ==
  "(1 . 2)"
-- Dynamic extent, through a call:
-- (let ((f (lambda () (throw 'k 9)))) (catch 'k (funcall f))) => 9
#guard run "(let ((F (lambda () (throw (quote k) (quote 9))))) (catch (quote k) (app (lex 0 0))))" ==
  "9"
-- An unmatched throw is not a condition; it reaches the top level.
-- (catch 'a (throw 'b 6)) => THROW with no matching CATCH
#guard run "(catch (quote a) (throw (quote b) (quote 6)))" == "THROW B 6"
#guard run "(throw (quote a) (quote (1 2)))" == "THROW A (1 2)"
-- Errors pass through catch: (handler-case (catch 'a (error "e")) (error (e) 'caught)) => CAUGHT
#guard run "(catch (quote a) (prim error (quote \"e\")))" == "ERR: e"
-- An error in the tag, or in either operand of throw, is delivered as is.
-- (catch (error "t") 1) => Error: t
#guard run "(catch (prim error (quote \"t\")) (quote 1))" == "ERR: t"
-- (throw 'a (error "v")) => Error: v
#guard run "(throw (quote a) (prim error (quote \"v\")))" == "ERR: v"
-- (catch 'a (throw (error "t") 1)) => Error: t
#guard run "(catch (quote a) (throw (prim error (quote \"t\")) (quote 1)))" == "ERR: t"
-- The tag is evaluated before the body:
-- (let ((x 0)) (catch 'a (catch (progn (setq x 1) 'a) (throw 'a x)))) => 1
#guard run "(let ((X (quote 0)))
  (catch (quote a) (catch (seq (set! (lex 0 0) (quote 1)) (quote a)) (throw (quote a) (lex 0 0)))))" ==
  "1"

/-! ## unwind-protect (L5, #915) -/

-- Cleanup on a value: (let ((x 0)) (cons (unwind-protect (setq x 1) (setq x 2)) x)) => (1 . 2)
#guard run "(let ((X (quote 0)))
  (prim cons (unwind-protect (set! (lex 0 0) (quote 1)) (set! (lex 0 0) (quote 2))) (lex 0 0)))" ==
  "(1 . 2)"
-- Cleanup on a throw: (let ((x 0)) (catch 'a (unwind-protect (throw 'a 1) (setq x 5))) x) => 5
#guard run "(let ((X (quote 0)))
  (seq (catch (quote a) (unwind-protect (throw (quote a) (quote 1)) (set! (lex 0 0) (quote 5))))
       (lex 0 0)))" == "5"
-- A cleanup's value is never returned, and its throw or error is discarded.
-- (unwind-protect 9 (error "boom")) => 9
#guard run "(unwind-protect (quote 9) (prim error (quote \"boom\")))" == "9"
-- (catch 'b (unwind-protect 1 (throw 'b 2))) => 1
#guard run "(catch (quote b) (unwind-protect (quote 1) (throw (quote b) (quote 2))))" == "1"
-- (catch 'b (unwind-protect (throw 'b 7) (throw 'b 8))) => 7
#guard run "(catch (quote b) (unwind-protect (throw (quote b) (quote 7)) (throw (quote b) (quote 8))))" ==
  "7"
-- (catch 'b (catch 'a (unwind-protect (throw 'a 1) (throw 'b 2)))) => 1
#guard run "(catch (quote b)
  (catch (quote a) (unwind-protect (throw (quote a) (quote 1)) (throw (quote b) (quote 2)))))" == "1"
-- (handler-case (unwind-protect (error "one") (error "two")) (error (e) (error-message e))) => "one"
#guard run "(unwind-protect (prim error (quote \"one\")) (prim error (quote \"two\")))" == "ERR: one"
-- The effects of a cleanup that fails part-way remain:
-- (let ((x 0)) (catch 'k (unwind-protect (throw 'k 0)
--   (progn (setq x 1) (error "two") (setq x 2)))) x) => 1
#guard run "(let ((X (quote 0)))
  (seq (catch (quote k)
         (unwind-protect (throw (quote k) (quote 0))
           (seq (set! (lex 0 0) (quote 1)) (prim error (quote \"two\")) (set! (lex 0 0) (quote 2)))))
       (lex 0 0)))" == "1"
-- Cleanups run innermost first:
-- (let ((x ())) (catch 'k (unwind-protect (unwind-protect (throw 'k 0)
--   (setq x (cons 1 x))) (setq x (cons 2 x)))) x) => (2 1)
#guard run "(let ((X (quote ())))
  (seq (catch (quote k)
         (unwind-protect
           (unwind-protect (throw (quote k) (quote 0))
             (set! (lex 0 0) (prim cons (quote 1) (lex 0 0))))
           (set! (lex 0 0) (prim cons (quote 2) (lex 0 0)))))
       (lex 0 0)))" == "(2 1)"

/-- The global `x` in the store an outcome leaves, read in the initial
world's root frame. -/
def globalAfter (x : String) : Outcome → String
  | .ok _ s | .err _ s | .throw _ _ s =>
    match lookup s World.init.2 (.global x) with
    | .ok v s₁ => printValue (2 * s₁.nextFree + 2) s₁ v
    | _ => "UNBOUND"
  | .outOfFuel => "OUT-OF-FUEL"

def runGlobal (x : String) (input : String) : String :=
  match termOf input with
  | .ok t => globalAfter x (evalTop 100 t)
  | .error e => "READ: " ++ e

-- Cleanup on an error, whose store is the one the cleanup left:
-- (progn (setq gx 0) (handler-case (unwind-protect (error "one") (setq gx 7)) (error (e) gx))) => 7
#guard run "(seq (set! (global GX) (quote 0))
  (unwind-protect (prim error (quote \"one\")) (set! (global GX) (quote 7))))" == "ERR: one"
#guard runGlobal "GX" "(seq (set! (global GX) (quote 0))
  (unwind-protect (prim error (quote \"one\")) (set! (global GX) (quote 7))))" == "7"

/-! ## unwind-protect and the bound

If the protected term runs out, the cleanup is not run and the form runs
out. If the cleanup runs out, the form runs out: that outcome is not
discarded like a cleanup's value, error or throw (see `eval`). -/

-- Body and cleanup are each evaluated one level down.
#guard runN 1 "(unwind-protect (quote 1) (quote 2))" == "OUT-OF-FUEL"
#guard runN 2 "(unwind-protect (quote 1) (quote 2))" == "1"
#guard runN 1 "(catch (quote a) (quote 1))" == "OUT-OF-FUEL"
#guard runN 2 "(catch (quote a) (quote 1))" == "1"
#guard runN 2 "(throw (quote a) (quote 1))" == "THROW A 1"
-- The body runs out: the form runs out.
#guard runN 200 "(unwind-protect
  (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0)))
  (quote 2))" == "OUT-OF-FUEL"
-- The cleanup runs out: the form runs out, whatever the body delivered.
#guard runN 200 "(unwind-protect (quote 1)
  (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0))))" == "OUT-OF-FUEL"
#guard runN 200 "(catch (quote a) (unwind-protect (throw (quote a) (quote 1))
  (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0)))))" == "OUT-OF-FUEL"
#guard runN 200 "(unwind-protect (prim error (quote \"one\"))
  (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0))))" == "OUT-OF-FUEL"

/-! ## Terms of later stages -/

#guard run "(dynbind (((dyn X) (quote 1))) (dyn X))" ==
  "ERR: core error: term not in the evaluated fragment (L6-L7)"

/-! ## Reduction by the kernel

The evaluator unfolds by `rfl` and `decide`, not only under `#guard`. -/

def okValue : Outcome → Option Value
  | .ok v _ => some v
  | _ => none

example : okValue (eval 1 Store.empty 0 (.quote (.int 3))) = some (.int 3) := rfl

example : eval 0 Store.empty 0 (.quote .nil) = .outOfFuel := rfl

example :
    okValue (evalTop 5 (.let_ [("X", .quote (.int 1))]
      (.let_ [("X", .quote (.int 2)), ("Y", .var (.lex 0 0))] (.var (.lex 0 1))))) =
      some (.int 1) := by decide

example :
    okValue (evalTop 5 (.app (.lambda ["A"] none (.var (.lex 0 0))) [.quote (.sym "K")])) =
      some (.sym "K") := by decide

example :
    okValue (evalTop 5 (.catch (.quote (.sym "A"))
      (.unwindProtect (.throw (.quote (.sym "A")) (.quote (.int 1))) (.quote (.int 2))))) =
      some (.int 1) := by decide

example (s : Store) (ρ : Env) (d : Datum) (n : Nat) :
    eval (n + 1) s ρ (.quote d) = .ok (quoteDatum s d).1 (quoteDatum s d).2 := by
  simp [eval]

end LamedhTest.Eval
