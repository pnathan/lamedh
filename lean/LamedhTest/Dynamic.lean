import LamedhTest.Eval

/-!
# Tests for `dynbind`, `handle` and `fence` (L6, #916)

As in `LamedhTest.Eval`: each `#guard` reads a Core term, evaluates it in
the initial world and compares the printed outcome. The surface program
each term stands for, and the Rust reference's result on it
(`lamedh -s`), are noted beside each check. A dynamic variable is a
`(dyn X)` cell; `(set! (dyn X) …)` stands for the `defdynamic` that
creates it.
-/

namespace LamedhTest.Dynamic

open Lamedh
open LamedhTest.Eval

/-! ## dynbind -/

-- (defdynamic *x* 1) (let ((*x* 2)) *x*) => 2
#guard run "(seq (set! (dyn X) (quote 1)) (dynbind (((dyn X) (quote 2))) (dyn X)))" == "2"
-- (defdynamic *x* 1) (list (let ((*x* 2)) *x*) *x*) => (2 1): restored on return.
#guard run "(seq (set! (dyn X) (quote 1))
  (prim cons (dynbind (((dyn X) (quote 2))) (dyn X)) (dyn X)))" == "(2 . 1)"
-- (defdynamic *x* 1) (defun f () *x*) (list (let ((*x* 5)) (f)) (f)) => (5 1):
-- a callee sees the binding, whatever its lexical environment.
#guard run "(seq (set! (dyn X) (quote 1))
  (let ((F (lambda () (dyn X))))
    (prim cons (dynbind (((dyn X) (quote 5))) (app (lex 0 0))) (app (lex 0 0)))))" ==
  "(5 . 1)"
-- (defdynamic *x* 1) (let ((*x* (+ *x* 10)) (y *x*)) (list *x* y)) => (11 1):
-- every initializer runs before any binding is installed.
#guard run "(seq (set! (dyn X) (quote 1))
  (dynbind (((dyn X) (prim + (dyn X) (quote 10))) ((dyn Y) (dyn X)))
    (prim cons (dyn X) (dyn Y))))" == "(11 . 1)"
-- (defdynamic *x* 1) (list (let ((*x* 2)) (setq *x* 3) *x*) *x*) => (3 1):
-- an assignment inside the binding is undone by the restore.
#guard run "(seq (set! (dyn X) (quote 1))
  (prim cons (dynbind (((dyn X) (quote 2))) (seq (set! (dyn X) (quote 3)) (dyn X))) (dyn X)))" ==
  "(3 . 1)"
-- (defdynamic *x* 1) (list (let ((*x* 2) (*x* 3)) *x*) *x*) => (3 1):
-- a name bound twice ends with its original contents (LIFO restore).
#guard run "(seq (set! (dyn X) (quote 1))
  (prim cons (dynbind (((dyn X) (quote 2)) ((dyn X) (quote 3))) (dyn X)) (dyn X)))" == "(3 . 1)"
-- (defdynamic *x* 1) (list (catch 'c (let ((*x* 2)) (throw 'c *x*))) *x*) => (2 1):
-- restored on a throw.
#guard run "(seq (set! (dyn X) (quote 1))
  (prim cons (catch (quote c) (dynbind (((dyn X) (quote 2))) (throw (quote c) (dyn X))))
    (dyn X)))" == "(2 . 1)"
-- (defdynamic *x* 1) (catch 'c (let ((*x* 2)) (throw 'c 0))) *x* => 1 (KERNEL Part VI)
#guard run "(seq (set! (dyn X) (quote 1))
  (catch (quote c) (dynbind (((dyn X) (quote 2))) (throw (quote c) (quote 0))))
  (dyn X))" == "1"
-- The restore happens before an enclosing cleanup runs:
-- (defdynamic *x* 1) (setq r nil)
-- (catch 'c (unwind-protect (let ((*x* 2)) (throw 'c 0)) (setq r *x*))) r => 1
#guard run "(seq (set! (dyn X) (quote 1))
  (catch (quote c)
    (unwind-protect (dynbind (((dyn X) (quote 2))) (throw (quote c) (quote 0)))
      (set! (global R) (dyn X))))
  (global R))" == "1"
-- (defdynamic *x* 1)
-- (list (handler-case (let ((*x* 2)) (error "boom" *x*)) (error (e) *x*)) *x*) => (1 1):
-- restored on an error, before the handler runs.
#guard run "(seq (set! (dyn X) (quote 1))
  (prim cons
    (handle (dynbind (((dyn X) (quote 2))) (prim error (quote \"boom\") (dyn X)))
      ((error e (dyn X))))
    (dyn X)))" == "(1 . 1)"
-- (defdynamic *x* 1)
-- (let ((*x* 2)) (handler-case (let ((*x* 3)) (error "e")) (error (e) *x*))) => 2
#guard run "(seq (set! (dyn X) (quote 1))
  (dynbind (((dyn X) (quote 2)))
    (handle (dynbind (((dyn X) (quote 3))) (prim error (quote \"e\"))) ((error e (dyn X))))))" ==
  "2"
-- An error in an initializer: nothing is installed, the error is delivered.
#guard run "(seq (set! (dyn X) (quote 1))
  (prim cons
    (handle (dynbind (((dyn X) (quote 2)) ((dyn Y) (prim car (quote 5)))) (quote 0))
      ((error e (dyn X))))
    (dyn X)))" == "(1 . 1)"
-- (let ((*x* (car 5))) 0) => Error: CAR: expected a list, got 5
#guard run "(dynbind (((dyn X) (prim car (quote 5)))) (quote 0))" ==
  "ERR: CAR: expected a list, got 5"
-- A cell with no contents before the binding has none after it.
#guard run "(seq (dynbind (((dyn Z) (quote 2))) (dyn Z)) (dyn Z))" == "ERR: unbound variable: Z"
#guard run "(dynbind (((dyn Z) (quote 2))) (dyn Z))" == "2"
-- The body is evaluated in the current lexical environment.
#guard run "(let ((A (quote 7))) (dynbind (((dyn X) (quote 2))) (prim cons (lex 0 0) (dyn X))))" ==
  "(7 . 2)"
#guard run "(dynbind () (quote 4))" == "4"

/-! ## handle -/

-- (handler-case 7 (error (e) 'no)) => 7
#guard run "(handle (quote 7) ((error e (quote no))))" == "7"
-- (handler-case (car 5) (error (e) 'caught)) => CAUGHT
#guard run "(handle (prim car (quote 5)) ((error e (quote caught))))" == "CAUGHT"
-- The handler variable is bound to the condition, in a fresh frame whose
-- parent is the handle's environment: re-signalling it delivers it unchanged.
-- (handler-case (car 5) (error (e) (error e))) => Error: CAR: expected a list, got 5
#guard run "(handle (prim car (quote 5)) ((error e (prim error (lex 0 0)))))" ==
  "ERR: CAR: expected a list, got 5"
#guard run "(let ((A (quote 3))) (handle (prim error (quote \"x\")) ((error e (lex 1 0)))))" == "3"
-- (handler-case (error "a") (error (e) (error "b"))) => Error: b
#guard run "(handle (prim error (quote \"a\")) ((error e (prim error (quote \"b\")))))" == "ERR: b"
-- (handler-case (throw 'foo 1) (error (e) 'caught)) => THROW with no matching CATCH
#guard run "(handle (throw (quote foo) (quote 1)) ((error e (quote caught))))" == "THROW FOO 1"
-- (catch 'foo (handler-case (throw 'foo 1) (error (e) 'caught))) => 1
#guard run "(catch (quote foo) (handle (throw (quote foo) (quote 1)) ((error e (quote caught)))))" ==
  "1"
-- The handler's own throw is delivered.
#guard run "(handle (prim error (quote \"a\")) ((error e (throw (quote k) (quote 2)))))" ==
  "THROW K 2"
-- D8: only class ERROR matches. The reference ignores the clause head
-- ((handler-case (error "a") (foo (e) 'x)) => X); the elaborator emits ERROR.
#guard run "(handle (prim error (quote \"a\")) ((foo e (quote x))))" == "ERR: a"
-- A throw passes a non-ERROR clause as it passes any clause:
-- (handler-case (throw 'k 1) (foo (e) 'x)) => THROW with no matching CATCH
#guard run "(handle (throw (quote k) (quote 1)) ((foo e (quote x))))" == "THROW K 1"
-- Core-only: the reference accepts exactly one clause
-- ((handler-case (error "a") (foo (e) 'x) (error (e) 'y))
--   => Error: handler-case takes an expression and one (error (var) ...) clause),
-- so a Core term with several clauses has no surface counterpart.
#guard run "(handle (prim error (quote \"a\")) ((foo e (quote x)) (error e (quote y))))" == "Y"
#guard run "(handle (prim error (quote \"a\")) ())" == "ERR: a"
-- Nested: the inner handler takes the error; the outer sees the inner's.
#guard run "(handle (handle (prim error (quote \"a\")) ((error e (prim error (quote \"b\")))))
  ((error e (prim error (lex 0 0)))))" == "ERR: b"

/-! ## fence

No D3 primitive is gated, so a Core-subset program never meets a denial:
a fence there is transparent for values, errors and throws. Its mask is
store state; the checks below read it from the delivered store and drive
the gate (`requireCap`) directly, as a gated primitive will. The
capability names used are the reference's `SHELL`, `OS-ENV` and
`NET-DNS`. -/

-- (with-capabilities '(OS-ENV) 5) => 5
#guard run "(fence (OS-ENV) (quote 5))" == "5"
-- (with-capabilities '() (error "z")) => Error: z
#guard run "(fence () (prim error (quote \"z\")))" == "ERR: z"
-- (catch 'c (with-capabilities '() (throw 'c 1))) => 1
#guard run "(catch (quote c) (fence () (throw (quote c) (quote 1))))" == "1"
-- (with-capabilities '(SHELL) (with-capabilities '(OS-ENV) (cons 1 2))) => (1 . 2)
#guard run "(fence (SHELL) (fence (OS-ENV) (prim cons (quote 1) (quote 2))))" == "(1 . 2)"

/-- The mask of the store an outcome delivers. -/
def maskOf : Outcome → Option (Option (List String))
  | .ok _ s | .err _ s | .throw _ _ s => some s.mask
  | .outOfFuel => none

def maskAfter (input : String) : Option (Option (List String)) :=
  match termOf input with
  | .ok t => maskOf (evalTop 100 t)
  | .error _ => none

-- The mask is restored on every exit: value, error, throw.
-- (list (with-capabilities '(OS-ENV) (capability-mask-allows-p 'SHELL))
--       (capability-mask-allows-p 'SHELL)) => (NIL T)
#guard maskAfter "(fence (OS-ENV) (quote 1))" == some none
-- (list (handler-case (with-capabilities '() (error "z")) (error (e) 'h))
--       (capability-mask-allows-p 'SHELL)) => (H T)
#guard maskAfter "(fence (OS-ENV) (prim error (quote \"z\")))" == some none
#guard maskAfter "(handle (fence () (prim error (quote \"z\"))) ((error e (quote 0))))" == some none
-- (list (catch 'c (with-capabilities '() (throw 'c 1))) (capability-mask-allows-p 'SHELL))
--   => (1 T)
#guard maskAfter "(fence (OS-ENV) (throw (quote c) (quote 1)))" == some none
#guard maskAfter "(fence (SHELL) (fence (OS-ENV) (quote 1)))" == some none

-- Attenuation only: an inner fence gets the intersection.
-- (with-capabilities '(OS-ENV) (with-capabilities '(SHELL) (capability-mask-allows-p 'SHELL)))
--   => NIL
#guard attenuate ["SHELL"] (attenuate ["OS-ENV"] none) == some []
-- (with-capabilities '(OS-ENV SHELL) (with-capabilities '(SHELL)
--   (list (capability-mask-allows-p 'SHELL) (capability-mask-allows-p 'OS-ENV)))) => (T NIL)
#guard attenuate ["SHELL"] (attenuate ["OS-ENV", "SHELL"] none) == some ["SHELL"]
-- A name that is not a capability is accepted: (with-capabilities '(FOO) 1) => 1
#guard attenuate ["FOO"] none == some ["FOO"]

def storeWith (m : Option (List String)) : Store := { World.init.1 with mask := m }

def gateResult (c : String) (m : Option (List String)) : String :=
  showOutcome (requireCap c (storeWith m) World.init.2 (fun s => .ok .t s))

-- With no fence everything passes the gate.
#guard gateResult "OS-ENV" none == "T"
-- (listp (with-capabilities '(OS-ENV) (with-capabilities '(OS-ENV SHELL) (os-args*)))) => T
#guard gateResult "OS-ENV" (attenuate ["OS-ENV", "SHELL"] (attenuate ["OS-ENV"] none)) == "T"
-- Denial is an ordinary error (D11).
-- (with-capabilities '() (os-args*))
--   => Error: capability denied: OS-ENV (attenuated by an enclosing fence)
#guard gateResult "OS-ENV" (some []) ==
  "ERR: capability denied: OS-ENV (attenuated by an enclosing fence)"
-- (with-capabilities '(SHELL) (with-capabilities '(OS-ENV) (os-args*))): the inner
-- fence cannot widen the outer one.
--   => Error: capability denied: OS-ENV (attenuated by an enclosing fence)
#guard gateResult "OS-ENV" (attenuate ["OS-ENV"] (attenuate ["SHELL"] none)) ==
  "ERR: capability denied: OS-ENV (attenuated by an enclosing fence)"
#guard gateResult "NET-DNS" (attenuate ["SHELL"] none) ==
  "ERR: capability denied: NET-DNS (attenuated by an enclosing fence)"

-- The body runs in a store whose mask is the attenuated one, and the
-- caller's mask comes back afterwards: the rule itself, by `rfl`.
example (n : Nat) (s : Store) (ρ : Env) (caps : List String) (b : Term) :
    eval (n + 1) s ρ (.fence caps b) =
      mapStore (fun s' => { s' with mask := s.mask, flags := s.flags })
        (eval n { s with mask := attenuate caps s.mask } ρ b) := rfl

/-! ## Running out of the bound -/

-- The body runs out: so does the form; nothing is restored or discarded.
#guard runN 200 "(dynbind (((dyn X) (quote 1)))
  (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0))))" == "OUT-OF-FUEL"
#guard runN 200 "(handle (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0)))
  ((error e (quote 0))))" == "OUT-OF-FUEL"
#guard runN 200 "(handle (prim error (quote \"a\"))
  ((error e (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0))))))" == "OUT-OF-FUEL"
#guard runN 200 "(fence () (letrec ((loop (lambda () (app (lex 1 0))))) (app (lex 0 0))))" ==
  "OUT-OF-FUEL"

end LamedhTest.Dynamic
