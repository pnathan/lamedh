import LamedhTest.Eval

/-!
# Tests for the condition flags (#1001)

As in `LamedhTest.Eval`: each `#guard` reads a Core term, evaluates it in
the initial world and compares the printed outcome. The surface program
each term stands for, and the Rust reference's result on it
(`lamedh -s`), are noted beside each check. The initial world has no flag
set, so a term needs no `clear-all-flags` first; the reference cases do.
-/

namespace LamedhTest.Flags

open LamedhTest.Eval

/-! ## Arithmetic sets `OVERFLOW` -/

-- (clear-all-flags) (+ 9223372036854775807 1) (flag-set-p 'OVERFLOW) => T
#guard run "(seq (prim + (quote 9223372036854775807) (quote 1))
  (prim flag-set-p (quote OVERFLOW)))" == "T"
-- (clear-all-flags) (+ 1 2) (flag-set-p 'OVERFLOW) => ()
#guard run "(seq (prim + (quote 1) (quote 2)) (prim flag-set-p (quote OVERFLOW)))" == "()"
-- (clear-all-flags) (+ 9223372036854775807 1 -1) => 9223372036854775807:
-- the fold wraps at the second step and back at the third.
#guard run "(prim + (quote 9223372036854775807) (quote 1) (quote -1))" == "9223372036854775807"
#guard run "(seq (prim + (quote 9223372036854775807) (quote 1) (quote -1))
  (prim flag-set-p (quote OVERFLOW)))" == "T"
-- (clear-all-flags) (- -9223372036854775807 1) => -9223372036854775808, no wrap.
#guard run "(seq (prim - (quote -9223372036854775807) (quote 1))
  (prim flag-set-p (quote OVERFLOW)))" == "()"
-- (clear-all-flags) (- (- -9223372036854775807 1)) (flag-set-p 'OVERFLOW) => T:
-- unary minus of the minimum wraps.
#guard run "(seq (prim - (prim - (quote -9223372036854775807) (quote 1)))
  (prim flag-set-p (quote OVERFLOW)))" == "T"
-- (- 5) does not wrap.
#guard run "(seq (prim - (quote 5)) (prim flag-set-p (quote OVERFLOW)))" == "()"
-- (clear-all-flags) (* 4611686018427387904 2) (flag-set-p "OVERFLOW") => T
#guard run "(seq (prim * (quote 4611686018427387904) (quote 2))
  (prim flag-set-p (quote \"OVERFLOW\")))" == "T"
-- (clear-all-flags) (handler-case (+ 9223372036854775807 1 'a)
--   (error (e) (flag-set-p 'OVERFLOW))) => T: a step before the bad operand
-- has already set the flag.
#guard run "(handle (prim + (quote 9223372036854775807) (quote 1) (quote A))
  ((error e (prim flag-set-p (quote OVERFLOW)))))" == "T"
#guard run "(prim + (quote 9223372036854775807) (quote 1) (quote A))" ==
  "ERR: +: expected a number, got A"

/-! ## The flag primitives -/

-- (clear-all-flags) (+ 9223372036854775807 1) (clear-flag 'OVERFLOW)
-- (flag-set-p 'OVERFLOW) => ()
#guard run "(seq (prim + (quote 9223372036854775807) (quote 1))
  (prim clear-flag (quote OVERFLOW)) (prim flag-set-p (quote OVERFLOW)))" == "()"
-- (clear-all-flags) (set-flag "mine") (list (flag-set-p "mine") (flag-set-p 'mine))
-- => (T ()): a string names a flag by its text, a symbol by its name. The
-- term conses the two results, so it prints (T).
#guard run "(seq (prim set-flag (quote \"mine\"))
  (prim cons (prim flag-set-p (quote \"mine\")) (prim flag-set-p (quote MINE))))" == "(T)"
-- (set-flag 'x) => T; clear-all-flags clears it.
#guard run "(prim set-flag (quote X))" == "T"
#guard run "(seq (prim set-flag (quote X)) (prim clear-all-flags) (prim flag-set-p (quote X)))" ==
  "()"
-- Errors, as the reference words them.
#guard run "(prim set-flag (quote 1))" == "ERR: SET-FLAG: expected a symbol or string, got 1"
#guard run "(prim set-flag (quote ()))" == "ERR: SET-FLAG: expected a symbol or string, got ()"
#guard run "(prim clear-all-flags (quote 1))" == "ERR: clear-all-flags takes no arguments"
#guard run "(prim flag-set-p)" == "ERR: flag-set-p requires exactly one argument"

/-! ## A fence puts the caller's flags back on every exit -/

-- (clear-all-flags) (with-capabilities () (+ 9223372036854775807 1))
-- (flag-set-p 'OVERFLOW) => ()
#guard run "(seq (fence () (prim + (quote 9223372036854775807) (quote 1)))
  (prim flag-set-p (quote OVERFLOW)))" == "()"
-- (clear-all-flags) (with-capabilities () (+ 9223372036854775807 1)
--   (flag-set-p 'OVERFLOW)) => T: inside the fence the flag is set.
#guard run "(fence () (seq (prim + (quote 9223372036854775807) (quote 1))
  (prim flag-set-p (quote OVERFLOW))))" == "T"
-- (clear-all-flags) (set-flag 'mark) (with-capabilities () (flag-set-p 'mark)) => T:
-- the body sees the caller's flags.
#guard run "(seq (prim set-flag (quote MARK)) (fence () (prim flag-set-p (quote MARK))))" == "T"
-- (clear-all-flags) (set-flag 'mark) (with-capabilities () (clear-flag 'mark))
-- (flag-set-p 'mark) => T
#guard run "(seq (prim set-flag (quote MARK)) (fence () (prim clear-flag (quote MARK)))
  (prim flag-set-p (quote MARK)))" == "T"
-- (clear-all-flags) (handler-case (with-capabilities () (+ 9223372036854775807 1)
--   (error "x")) (error (e) (flag-set-p 'OVERFLOW))) => (): restored on an error.
#guard run "(handle (fence () (seq (prim + (quote 9223372036854775807) (quote 1))
  (prim error (quote \"x\")))) ((error e (prim flag-set-p (quote OVERFLOW)))))" == "()"
-- (clear-all-flags) (catch 'k (with-capabilities () (+ 9223372036854775807 1)
--   (throw 'k 1))) (flag-set-p 'OVERFLOW) => (): restored on a throw.
#guard run "(seq (catch (quote K) (fence () (seq (prim + (quote 9223372036854775807) (quote 1))
  (throw (quote K) (quote 1))))) (prim flag-set-p (quote OVERFLOW)))" == "()"

end LamedhTest.Flags
