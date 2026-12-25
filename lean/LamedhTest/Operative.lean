import LamedhTest.Eval

/-!
# Tests for `vau`, `opapp`, `dispatch` and the environment primitives (L7, #917)

As in `LamedhTest.Eval`: each `#guard` reads a Core term, evaluates it in
the initial world and compares the printed outcome. The surface program
each term stands for, and the Rust reference's result on it
(`lamedh -s`), are noted beside each check. Surface `list` is written with
`cons`, which is in D3; `(eval '(def x v) e)` is written with
`environment-define`, the D3 name L7 gives it.

The cases mirror those #909 (R3) states for the Lisp-side `core-eval`:
`vau`, `opapp`, `dispatch` with the operator kind decided at run time
(D1), operatives reached through variables, and the environment parameter
as a full first-class environment (D9).
-/

namespace LamedhTest.Operative

open Lamedh
open LamedhTest.Eval

/-! ## vau and opapp -/

-- (vau (o e) o) => <vau>
#guard run "(vau (o e) (lex 0 0))" == "<vau>"
-- ((vau (o e) (list o (eval (car o) e))) (+ 1 2)) => (((+ 1 2)) 3)   (KERNEL Part VI)
#guard run "(opapp (vau (o e)
    (prim cons (lex 0 0) (prim cons (prim eval (prim car (lex 0 0)) (lex 0 1)) (quote nil))))
  (+ 1 2))" == "(((+ 1 2)) 3)"
-- The operands are the unevaluated data: ((vau (o e) (car o)) (a b)) => (A B)
#guard run "(opapp (vau (o e) (prim car (lex 0 0))) (a b))" == "(A B)"
-- ((vau (o e) o)) => ()
#guard run "(opapp (vau (o e) (lex 0 0)))" == "()"
-- The environment parameter is the caller's environment:
-- (let ((x 7)) ((vau (o e) (eval (car o) e)) x)) => 7
#guard run "(let ((x (quote 7)))
  (opapp (vau (o e) (prim eval (prim car (lex 0 0)) (lex 0 1))) x))" == "7"
-- The body is closed over the definition environment, not the caller's:
-- (let ((y 1)) (let ((op (vau (o e) y))) (let ((y 2)) (op)))) => 1
#guard run "(let ((y (quote 1))) (let ((op (vau (o e) (lex 1 0))))
  (let ((y (quote 2))) (opapp (lex 1 0)))))" == "1"
-- The caller's environment is a fresh child frame's parent, not the frame
-- itself: ((vau (o e) (eq e (the-environment)))) => ()
#guard run "(opapp (vau (o e) (prim eq (lex 0 1) (prim the-environment))))" == "()"
-- An operand error surfaces only when the operand is evaluated:
-- ((vau (o e) (list o (eval (car o) e))) (car . 1))
--   => Error: function call arguments must be a proper list, got tail 1
#guard run "(opapp (vau (o e) (prim eval (prim car (lex 0 0)) (lex 0 1))) (car . 1))" ==
  "ERR: function call arguments must be a proper list, got tail 1"

-- opapp asserts the operator is an operative; it has no reference counterpart
-- (the reference always decides at run time, as dispatch does).
#guard run "(opapp (global CAR) (quote (1 2)))" ==
  "ERR: core error: opapp operator is not an operative: <builtin>"
#guard run "(opapp (quote 1))" == "ERR: core error: opapp operator is not an operative: 1"
-- Through app an operative receives the list of the values (#776):
-- (funcall (vau (o e) o) 1 2) => (1 2)
#guard run "(app (vau (o e) (lex 0 0)) (quote 1) (quote 2))" == "(1 2)"
-- (funcall (unwrap (lambda (a b) (cons b a))) 1 2) => (2 . 1)
#guard run "(app (prim unwrap (lambda (a b) (prim cons (lex 0 1) (lex 0 0)))) (quote 1) (quote 2))"
  == "(2 . 1)"
-- ((wrap (vau (o e) o) :read) (+ 1 2) 4) => (3 4)
#guard run "(dispatch (prim wrap (vau (o e) (lex 0 0)) (quote :read)) (+ 1 2) 4)" == "(3 4)"
#guard run "(dispatch (prim unwrap (global CONS)) (+ 1 2) x)" == "((+ 1 2) . X)"

/-! ## dispatch: the operator kind is tested at run time (D1) -/

-- An operative through a variable: (let ((f (vau (o e) o))) (f a b)) => (A B)
#guard run "(let ((f (vau (o e) (lex 0 0)))) (dispatch (lex 0 0) a b))" == "(A B)"
-- Through a parameter: (defun g (op) (op 1 2)) (g (vau (o e) o)) => (1 2)
#guard run "(app (lambda (op) (dispatch (lex 0 0) 1 2)) (vau (o e) (lex 0 0)))" == "(1 2)"
-- Through a global: (setq f (vau (o e) o)) (f 1 2) => (1 2)
#guard run "(seq (set! (global F) (vau (o e) (lex 0 0))) (dispatch (global F) 1 2))" == "(1 2)"
-- An applicative through a variable: (let ((f car)) (f '(1 2))) => 1
#guard run "(let ((f (global CAR))) (dispatch (lex 0 0) (quote (1 2))))" == "1"
-- Its operands are evaluated, by name, in the caller's environment:
-- ((lambda (f x) (f x x)) cons 5) => (5 . 5)
#guard run "(app (lambda (f x) (dispatch (lex 0 0) x x)) (global CONS) (quote 5))" == "(5 . 5)"
-- A closure through a variable:
-- (let ((k (lambda (a b) (cons b a)))) (k 1 2)) => (2 . 1)
#guard run "(let ((k (lambda (a b) (prim cons (lex 0 1) (lex 0 0))))) (dispatch (lex 0 0) 1 2))" ==
  "(2 . 1)"
-- Neither: (let ((f 1)) (f 2)) => Error: Not a function: 1
#guard run "(let ((f (quote 1))) (dispatch (lex 0 0) 2))" == "ERR: Not a function: 1"
-- Operands of an applicative are evaluated left to right, stopping at the
-- first error: ((lambda (f) (f (car 1) (nosuch))) cons) => Error: CAR: expected a list, got 1
#guard run "(app (lambda (f) (dispatch (lex 0 0) (car 1) (nosuch))) (global CONS))" ==
  "ERR: CAR: expected a list, got 1"
-- An unbound operand: ((lambda (f) (f zz)) car) => Error: unbound variable: ZZ
#guard run "(app (lambda (f) (dispatch (lex 0 0) zz)) (global CAR))" ==
  "ERR: unbound variable: ZZ"
-- Arity of a closure reached by dispatch: ((lambda (k) (k 1)) (lambda (a b) a))
--   => Error: lambda: expected 2 arguments, got 1
#guard run "(app (lambda (k) (dispatch (lex 0 0) 1)) (lambda (a b) (lex 0 0)))" ==
  "ERR: lambda: expected 2 arguments, got 1"

/-! ## eval -/

-- (eval '(+ 1 2)) => 3
#guard run "(prim eval (quote (+ 1 2)))" == "3"
-- (eval 5) => 5;  (eval "s") => "s";  (eval nil) => ()
#guard run "(prim eval (quote 5))" == "5"
#guard run "(prim eval (quote \"s\"))" == "\"s\""
#guard run "(prim eval (quote nil))" == "()"
-- (eval ''x) => X
#guard run "(prim eval (quote (quote x)))" == "X"
-- (eval '(if t 1 2)) => 1
#guard run "(prim eval (quote (if t 1 2)))" == "1"
#guard run "(prim eval (quote (if nil 1 (car (quote (2 3))))))" == "2"
-- A non-datum value is self-evaluating: (eval car) => <builtin>
#guard run "(prim eval (global CAR))" == "<builtin>"
-- One-argument eval uses the current environment: (let ((x 3)) (eval 'x)) => 3
#guard run "(let ((x (quote 3))) (prim eval (quote x)))" == "3"
-- Through a variable, as a value: (let ((x 3)) (funcall 'eval 'x)) => 3
#guard run "(let ((x (quote 3))) (app (global EVAL) (quote x)))" == "3"
-- Nested: (eval '(eval '(car '(1 2)))) => 1
#guard run "(prim eval (quote (eval (quote (car (quote (1 2)))))))" == "1"
-- An operative reached by name from an evaluated form:
-- (let ((f (vau (o e) o))) (eval '(f 1 2))) => (1 2)
#guard run "(let ((f (vau (o e) (lex 0 0)))) (prim eval (quote (f 1 2))))" == "(1 2)"

-- Errors, as the reference words them.
-- (eval) => Error: eval takes 1 or 2 arguments
#guard run "(prim eval)" == "ERR: eval takes 1 or 2 arguments"
-- (eval 1 2) => Error: EVAL: second argument must be an environment, got 2
#guard run "(prim eval (quote 1) (quote 2))" ==
  "ERR: EVAL: second argument must be an environment, got 2"
-- (eval '(quote 1 2)) => Error: quote takes exactly one argument
#guard run "(prim eval (quote (quote 1 2)))" == "ERR: quote takes exactly one argument"
-- (eval '(if 1 2)) => Error: IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS
#guard run "(prim eval (quote (if 1 2)))" ==
  "ERR: IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS"
-- (eval '(car . 1)) => Error: function call arguments must be a proper list, got tail 1
#guard run "(prim eval (quote (car . 1)))" ==
  "ERR: function call arguments must be a proper list, got tail 1"
-- (eval '(1 2)) => Error: Not a function: 1
#guard run "(prim eval (quote (1 2)))" == "ERR: Not a function: 1"
-- (eval '(nosuch 1)) => Error: unbound variable: NOSUCH
#guard run "(prim eval (quote (nosuch 1)))" == "ERR: unbound variable: NOSUCH"
-- A head that is a keyword: (eval '(:k 1)) => Error: Not a function: the symbol :K
#guard run "(prim eval (quote (:k 1)))" == "ERR: Not a function: the symbol :K"
-- A non-datum value inside a form: (eval (list car ''(1 2))) => 1
#guard run "(prim eval (prim cons (global CAR) (quote ((quote (1 2))))))" == "1"

/-! ### Keywords evaluate to themselves -/

-- (eval :foo) => :FOO
#guard run "(prim eval (quote :foo))" == ":FOO"
-- (defun g (f) (f :k)) (g (lambda (x) x)) => :K
#guard run "(app (lambda (f) (dispatch (lex 0 0) :k)) (lambda (x) (lex 0 0)))" == ":K"

/-! ### eval does not copy its argument

The form is translated from the value itself: a quoted datum and a
self-evaluating atom are the very values in the form. -/

-- (let ((d '(quote (1 2)))) (eq (eval d) (car (cdr d)))) => T
#guard run "(let ((d (quote (quote (1 2)))))
  (prim eq (prim eval (lex 0 0)) (prim car (prim cdr (lex 0 0)))))" == "T"
-- (let ((s "ab")) (eq (eval s) s)) => T
#guard run "(let ((s (quote \"ab\"))) (prim eq (prim eval (lex 0 0)) (lex 0 0)))" == "T"
-- An operative reached from an evaluated form receives the form's own operand list:
-- (let ((f (vau (o e) o)) (ops '(a b))) (eq (eval (cons f ops)) ops)) => T
#guard run "(let ((f (vau (o e) (lex 0 0))) (ops (quote (a b))))
  (prim eq (prim eval (prim cons (lex 0 0) (lex 0 1))) (lex 0 1)))" == "T"

/-! ### Special forms in an evaluated form

`quote`, `if`, `progn`, `lambda`, `vau`, `let`, `let*`, `catch`, `throw`,
`unwind-protect`, `and`, `or` and `cond` are translated; their variables
are read by name. -/

-- (eval '(let ((x 1)) x)) => 1
#guard run "(prim eval (quote (let ((x 1)) x)))" == "1"
-- (eval '(let ((x 1)) (let ((y 2)) (cons x y)))) => (1 . 2)
#guard run "(prim eval (quote (let ((x 1)) (let ((y 2)) (cons x y)))))" == "(1 . 2)"
-- (eval '(let* ((a 1) (b (cons a a))) b)) => (1 . 1)
#guard run "(prim eval (quote (let* ((a 1) (b (cons a a))) b)))" == "(1 . 1)"
-- (eval '((lambda (a &rest r) (cons a r)) 1 2 3)) => (1 2 3)
#guard run "(prim eval (quote ((lambda (a &rest r) (cons a r)) 1 2 3)))" == "(1 2 3)"
-- (eval '((lambda (a . r) r) 1 2 3)) => (2 3)
#guard run "(prim eval (quote ((lambda (a . r) r) 1 2 3)))" == "(2 3)"
-- (eval '((lambda r r) 1 2)) => (1 2)
#guard run "(prim eval (quote ((lambda r r) 1 2)))" == "(1 2)"
-- (eval '((vau (o e) o) a b)) => (A B)
#guard run "(prim eval (quote ((vau (o e) o) a b)))" == "(A B)"
-- (eval '(progn 1 2)) => 2;  (eval '(progn)) => ()
#guard run "(prim eval (quote (progn 1 2)))" == "2"
#guard run "(prim eval (quote (progn)))" == "()"
-- (eval '(catch 'k (throw 'k 5))) => 5;  (eval '(unwind-protect 1 2)) => 1
#guard run "(prim eval (quote (catch (quote k) (throw (quote k) 5))))" == "5"
#guard run "(prim eval (quote (unwind-protect 1 2)))" == "1"
-- (eval '(and)) => T;  (eval '(and 1 2)) => 2;  (eval '(and 1 nil 2)) => ()
#guard run "(prim eval (quote (and)))" == "T"
#guard run "(prim eval (quote (and 1 2)))" == "2"
#guard run "(prim eval (quote (and 1 nil 2)))" == "()"
-- (eval '(or)) => ();  (eval '(or nil 3)) => 3
#guard run "(prim eval (quote (or)))" == "()"
#guard run "(prim eval (quote (or nil 3)))" == "3"
-- (eval '(cond (nil 1) (2))) => 2;  (eval '(cond (nil 1) (t 2 3))) => 3;
-- (eval '(cond (nil 1))) => ()
#guard run "(prim eval (quote (cond (nil 1) (2))))" == "2"
#guard run "(prim eval (quote (cond (nil 1) (t 2 3))))" == "3"
#guard run "(prim eval (quote (cond (nil 1))))" == "()"
-- or and a body-less cond clause add no frame: the remaining forms run in
-- the caller's environment.
-- (eq (the-environment) (eval '(or nil (the-environment)))) => T
#guard run "(prim eq (prim the-environment) (prim eval (quote (or nil (the-environment)))))" == "T"
-- (eq (the-environment) (eval '(cond (nil) (t (the-environment))))) => T
#guard run "(prim eq (prim the-environment)
  (prim eval (quote (cond (nil) (t (the-environment))))))" == "T"
-- (eval '(or nil nil)) => ();  (eval '(or 1 (car 1))) => 1 (the rest is not evaluated)
#guard run "(prim eval (quote (or nil nil)))" == "()"
#guard run "(prim eval (quote (or 1 (car 1))))" == "1"
-- (eval '(setq x 1)) => 1: by name, since the form is not elaborated (#1018)
#guard run "(prim eval (quote (setq x 1)))" == "1"
-- (eval '(progn (setq x 1 y 2) (cons x y))) => (1 . 2)
#guard run "(prim eval (quote (progn (setq x 1 y 2) (cons x y))))" == "(1 . 2)"
-- (eval '(progn (let ((x 1)) (setq x 2) x))) => 2: the nearest binding is written
#guard run "(prim eval (quote (let ((x 1)) (setq x 2) x)))" == "2"
#guard run "(prim eval (quote (progn (setq x 1) (let ((x 5)) (setq x 2)) x)))" == "1"
-- a name that is no special form of Core is an ordinary operator, so the
-- Skin can bind it (#1017)
#guard run "(prim eval (quote (while t 1)))" == "ERR: unbound variable: WHILE"
-- A library form (WHEN) needs the elaborator too. The reference gives 1 for (eval '(when t 1));
-- here WHEN is an unbound name. The X1 subset rule excludes such cases (PR #963).
#guard run "(prim eval (quote (when t 1)))" == "ERR: unbound variable: WHEN"
-- So does a library form as an operand of an applicative reached by dispatch:
-- ((lambda (f) (f (when t 1))) car) => 1 in the reference.
#guard run "(app (lambda (f) (dispatch (lex 0 0) (when t 1))) (global CAR))" ==
  "ERR: unbound variable: WHEN"
#guard run "(prim eval (quote (lambda)))" ==
  "ERR: core error: malformed LAMBDA in an evaluated form"
#guard run "(prim eval (quote (let ())))" == "ERR: core error: malformed LET in an evaluated form"

/-! ## First-class environments -/

-- (eq (the-environment) (the-environment)) => T
#guard run "(prim eq (prim the-environment) (prim the-environment))" == "T"
-- (the-environment 1) => Error: the-environment takes no arguments
#guard run "(prim the-environment (quote 1))" == "ERR: the-environment takes no arguments"
-- (make-environment) => <environment>
#guard run "(prim make-environment)" == "<environment>"
-- (make-environment 1) => Error: MAKE-ENVIRONMENT: argument must be an environment, got 1
#guard run "(prim make-environment (quote 1))" ==
  "ERR: MAKE-ENVIRONMENT: argument must be an environment, got 1"
-- (make-environment 1 2) => Error: make-environment takes 0 or 1 arguments
#guard run "(prim make-environment (quote 1) (quote 2))" ==
  "ERR: make-environment takes 0 or 1 arguments"
-- Two fresh environments are not EQ:
-- (eq (make-environment) (make-environment)) => ()
#guard run "(prim eq (prim make-environment) (prim make-environment))" == "()"

-- A fresh world holds the builtins and T:
-- (eval '(+ 1 2) (make-environment)) => 3
#guard run "(prim eval (quote (+ 1 2)) (prim make-environment))" == "3"
-- (let ((e (make-environment))) (eval 't e)) => T;  (eval 'car e) => <builtin>
#guard run "(prim eval (quote t) (prim make-environment))" == "T"
#guard run "(prim eval (quote car) (prim make-environment))" == "<builtin>"
-- A fresh world sees nothing of the caller's:
-- (let ((x 1)) (eval 'x (make-environment))) => Error: unbound variable: X
#guard run "(let ((x (quote 1))) (prim eval (quote x) (prim make-environment)))" ==
  "ERR: unbound variable: X"
-- A definition in a fresh world does not leak:
-- (let ((e (make-environment))) (eval '(def zz 5) e) (eval 'zz e)) => 5
-- (let ((e (make-environment))) (eval '(def zz 5) e) zz) => Error: unbound variable: ZZ
#guard run "(let ((e (prim make-environment)))
  (seq (prim environment-define (quote zz) (quote 5) (lex 0 0))
       (prim eval (quote zz) (lex 0 0))))" == "5"
#guard run "(let ((e (prim make-environment)))
  (seq (prim environment-define (quote zz) (quote 5) (lex 0 0)) (global ZZ)))" ==
  "ERR: unbound variable: ZZ"
-- (eval '(def qq 3) e) returns the symbol: => QQ
#guard run "(prim environment-define (quote qq) (quote 3) (prim make-environment))" == "QQ"

-- A child environment sees its parent:
-- (let ((x 1)) (eval 'x (make-environment (the-environment)))) => 1
#guard run "(let ((x (quote 1))) (prim eval (quote x) (prim make-environment (prim the-environment))))" ==
  "1"
-- A definition in the child shadows without touching the parent:
-- (let ((x 1)) (let ((e (make-environment (the-environment))))
--   (eval '(def x 5) e) (list x (eval 'x e)))) => (1 5)
#guard run "(let ((x (quote 1))) (let ((e (prim make-environment (prim the-environment))))
  (seq (prim environment-define (quote x) (quote 5) (lex 0 0))
       (prim cons (lex 1 0) (prim cons (prim eval (quote x) (lex 0 0)) (quote nil))))))" ==
  "(1 5)"
-- Lookup by name along the chain, the root included.
#guard run "(let ((x (quote 1))) (prim environment-lookup (quote x) (prim the-environment)))" == "1"
#guard run "(prim environment-lookup (quote car) (prim the-environment))" == "<builtin>"
#guard run "(prim environment-lookup (quote zz) (prim the-environment))" ==
  "ERR: unbound variable: ZZ"
#guard run "(prim environment-lookup (quote 1) (prim the-environment))" ==
  "ERR: ENVIRONMENT-LOOKUP: expected a symbol, got 1"
#guard run "(prim environment-lookup (quote x) (quote 1))" ==
  "ERR: ENVIRONMENT-LOOKUP: expected an environment, got 1"
#guard run "(prim environment-lookup (quote x))" ==
  "ERR: environment-lookup requires exactly 2 arguments"
#guard run "(prim environment-define (quote x) (quote 1) (quote 2))" ==
  "ERR: ENVIRONMENT-DEFINE: expected an environment, got 2"
#guard run "(prim environment-define (quote 1) (quote 1) (prim the-environment))" ==
  "ERR: ENVIRONMENT-DEFINE: expected a symbol, got 1"
-- A definition in the current frame is seen by a lex reference to an earlier
-- slot unchanged: positions do not move.
#guard run "(let ((a (quote 1)))
  (seq (prim environment-define (quote b) (quote 2) (prim the-environment))
       (prim cons (lex 0 0) (prim environment-lookup (quote b) (prim the-environment)))))" ==
  "(1 . 2)"
-- environment-define overwrites the frame's own binding, seen by lex:
#guard run "(let ((a (quote 1)))
  (seq (prim environment-define (quote a) (quote 9) (prim the-environment)) (lex 0 0)))" == "9"
-- Through an operative's environment parameter (D9: the full environment):
-- (let ((x 1)) ((vau (o e) (eval '(def x 2) e)))) x) => 2
#guard run "(let ((x (quote 1)))
  (seq (opapp (vau (o e) (prim environment-define (quote x) (quote 2) (lex 0 1)))) (lex 0 0)))" ==
  "2"

/-! ## The standing capability grant (KERNEL Part IX)

It lives in the root frame. The initial world grants everything (the
CLI's default); `(make-environment)` grants nothing; a child shares its
parent's grant. No D3 primitive is gated, so the gate is driven directly. -/

/-- The gate `requireCap c` in the environment and store that `input`
delivers as its value. -/
def gateIn (c : String) (input : String) : String :=
  match termOf input with
  | .ok t =>
    match evalTop 100 t with
    | .ok (.loc e) s => showOutcome (requireCap c s e (fun s => .ok .t s))
    | o => showOutcome o
  | .error e => "READ: " ++ e

#guard gateIn "OS-ENV" "(prim the-environment)" == "T"
-- (eval '(os-args*) (make-environment))
--   => Error: OS-ENV capability is not enabled (grant it via --capability OS-ENV or the host API)
#guard gateIn "OS-ENV" "(prim make-environment)" ==
  "ERR: OS-ENV capability is not enabled (grant it via --capability OS-ENV or the host API)"
-- (let ((e (make-environment (make-environment)))) (eval '(os-args*) e)) => the same
#guard gateIn "OS-ENV" "(prim make-environment (prim make-environment))" ==
  "ERR: OS-ENV capability is not enabled (grant it via --capability OS-ENV or the host API)"
-- A child of the initial world keeps its grant.
#guard gateIn "OS-ENV" "(prim make-environment (prim the-environment))" == "T"
#guard gateIn "OS-ENV" "(let ((x (quote 1))) (prim the-environment))" == "T"

/-! ## The bound

Operator, operands and body are each evaluated one level down; `eval`
evaluates its form at the level its arguments were evaluated at, like a
closure body. -/

#guard runN 1 "(vau (o e) (lex 0 0))" == "<vau>"
#guard runN 1 "(opapp (vau (o e) (lex 0 0)) 1)" == "OUT-OF-FUEL"
#guard runN 2 "(opapp (vau (o e) (lex 0 0)) 1)" == "(1)"
#guard runN 50 "(opapp (vau (o e) (lex 0 0)) 1)" == "(1)"
#guard runN 1 "(prim eval (quote (quote 1)))" == "OUT-OF-FUEL"
#guard runN 2 "(prim eval (quote (quote 1)))" == "1"
-- A vau that loops runs out of every bound.
#guard runN 200 "(letrec ((f (vau (o e) (dispatch (lex 1 0))))) (dispatch (lex 0 0)))" ==
  "OUT-OF-FUEL"

/-! ## The rules, by `rfl` -/

example (n : Nat) (s : Store) (ρ : Env) (o e : String) (b : Term) :
    eval (n + 1) s ρ (.vau o e b) = .ok (.loc s.nextFree) (s.alloc (.operative o e b ρ)).2 :=
  rfl

example (n : Nat) (s : Store) (ρ : Env) (f : Term) (ds : List Datum.Datum) :
    eval (n + 1) s ρ (.dispatch f ds) =
      match eval n s ρ f with
      | .ok fv s₁ =>
        let (ops, s₂) := quoteDatum s₁ (datumOfList ds)
        dispatchOn (fun s ρ t => eval n s ρ t) ρ fv ops s₂
      | o => o := rfl

example (n : Nat) (s : Store) (ρ : Env) (v : Value) : eval (n + 1) s ρ (.lit v) = .ok v s := rfl

end LamedhTest.Operative
