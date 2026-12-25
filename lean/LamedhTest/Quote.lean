import LamedhTest.Eval

/-!
# Tests for the identity of quoted literals (#957)

Each `#guard` reads a Core term and evaluates it in the initial world with
`run` (`evalTop`, which allocates the term's literals once). The surface
program and the Rust reference's result (`lamedh -s`) are noted beside
each check. A quoted list, a string literal and the operand list of an
operative call are one value per site: `eq` of two evaluations of the same
site is `T`; two different sites are different values.
-/

namespace LamedhTest.Quote

open Lamedh
open LamedhTest.Eval

-- (progn (defun f () '(a)) (eq (f) (f))) => T
#guard run "(let ((f (lambda () (quote (a))))) (prim eq (app (lex 0 0)) (app (lex 0 0))))" == "T"
-- (progn (defun f () "s") (eq (f) (f))) => T
#guard run "(let ((f (lambda () (quote \"s\")))) (prim eq (app (lex 0 0)) (app (lex 0 0))))" == "T"
-- (progn (defun f () ((vau (o e) o) a b)) (eq (f) (f))) => T
#guard run "(let ((f (lambda () (opapp (vau (o e) (lex 0 0)) a b))))
  (prim eq (app (lex 0 0)) (app (lex 0 0))))" == "T"
-- The same, with the operator decided at run time (dispatch): => T
#guard run "(let ((f (lambda () (dispatch (vau (o e) (lex 0 0)) a b))))
  (prim eq (app (lex 0 0)) (app (lex 0 0))))" == "T"
-- A quote inside a recursive loop: both iterations see one list:
-- (let ((r nil) (i 0)) (while (< i 2) (setq r (cons '(a) r)) (setq i (+ i 1)))
--   (eq (car r) (cadr r))) => T
#guard run "(letrec ((go (lambda (n acc)
    (if (prim = (lex 0 0) (quote 2)) (lex 0 1)
      (app (lex 1 0) (prim + (lex 0 0) (quote 1)) (prim cons (quote (a)) (lex 0 1)))))))
  (let ((r (app (lex 0 0) (quote 0) (quote ()))))
    (prim eq (prim car (lex 0 0)) (prim car (prim cdr (lex 0 0))))))" == "T"
-- (let ((x '(a b))) x) in a function called twice: => T
#guard run "(let ((f (lambda () (let ((x (quote (a b)))) (lex 0 0)))))
  (prim eq (app (lex 0 0)) (app (lex 0 0))))" == "T"
-- A nested quoted element is one value too: => T
#guard run "(let ((f (lambda () (prim car (quote ((a)))))))
  (prim eq (app (lex 0 0)) (app (lex 0 0))))" == "T"

-- Different sites are different values:
-- (progn (defun g () '(a)) (eq (g) '(a))) => ()   and   (eq '(a) '(a)) => ()
#guard run "(let ((g (lambda () (quote (a))))) (prim eq (app (lex 0 0)) (quote (a))))" == "()"
#guard run "(prim eq (quote (a)) (quote (a)))" == "()"
-- `eq` compares strings by content in the reference: (eq "s" "s") => T
#guard run "(prim eq (quote \"s\") (quote \"s\"))" == "T"
-- Atoms are values: (eq 'a 'a) => T, (eq 1 1) => T
#guard run "(prim eq (quote a) (quote a))" == "T"
#guard run "(prim eq (quote 1) (quote 1))" == "T"

-- Quoted data is still the datum: ((vau (o e) o) a b) => (A B)
#guard run "(opapp (vau (o e) (lex 0 0)) a b)" == "(A B)"
-- ... and its tail is one cons across calls: (eq (cdr (f)) (cdr (f))) => T
#guard run "(let ((f (lambda () (opapp (vau (o e) (lex 0 0)) a b))))
  (prim eq (prim cdr (app (lex 0 0))) (prim cdr (app (lex 0 0)))))" == "T"

-- The pre-pass leaves no `quote` in a loaded term: it allocates, in order,
-- the datum of each quote and each operand list.
#guard (Term.allocLits Store.empty (.quote (.str "s"))).2 == .lit (.loc 0)
#guard (Term.allocLits Store.empty (.opapp (.quote .nil) [.sym "A"])).2 ==
  .opappV (.lit .nil) (.loc 0)
#guard (Term.allocLits Store.empty (.dispatch (.quote .nil) [])).2 == .dispatchV .host (.lit .nil) .nil

end LamedhTest.Quote
