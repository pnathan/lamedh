import Lamedh.Reader

/-!
# Round-trip tests for the datum reader and printer

Each `#guard` parses a fixed input and checks that printing the result gives
the canonical text form (`check`), or that parsing fails (`checkErr`).
-/

namespace LamedhTest

open Lamedh.Datum

def sameResult (a b : Except String String) : Bool :=
  match a, b with
  | .ok x, .ok y => x == y
  | .error x, .error y => x == y
  | _, _ => false

def roundTrip (input : String) : Except String String :=
  (parse input).map printDatum

def check (input expected : String) : Bool :=
  sameResult (roundTrip input) (.ok expected)

def checkErr (input : String) : Bool :=
  match parse input with
  | .error _ => true
  | .ok _ => false

-- integers
#guard check "42" "42"
#guard check "-7" "-7"
#guard check "0" "0"
#guard check "9223372036854775807" "9223372036854775807"
#guard check "007" "7"
-- symbols: unconditional ASCII case folding
#guard check "hello" "HELLO"
#guard check "Foo-Bar" "FOO-BAR"
#guard check "*x*" "*X*"
#guard check ":kw" ":KW"
#guard check "module:sym" "MODULE:SYM"
#guard check "1+" "1+"
#guard check "1-" "1-"
#guard check "+" "+"
#guard check "-" "-"
#guard check "->" "->"
#guard check "nil" "NIL"
#guard check "t" "T"
-- strings: case preserved, escapes round-trip, unknown escapes keep both chars
#guard check "\"Hello World\"" "\"Hello World\""
#guard check "\"a\\nb\"" "\"a\\nb\""
#guard check "\"a\\qb\"" "\"a\\\\qb\""
#guard check "\"\"" "\"\""
-- lists and dotted pairs
#guard check "()" "NIL"
#guard check "(a)" "(A)"
#guard check "(a b c)" "(A B C)"
#guard check "(a . b)" "(A . B)"
#guard check "(a b . c)" "(A B . C)"
#guard check "(a (b c) (d . e))" "(A (B C) (D . E))"
#guard check "(1 -2 \"x\")" "(1 -2 \"x\")"
#guard check "((()))" "((NIL))"
-- whitespace and comments
#guard check "  ( a   b )  " "(A B)"
#guard check "; comment\n(a)" "(A)"
#guard check "#| blk #| nest |# |# (a)" "(A)"
#guard check "(a ; trailing\n b)" "(A B)"
-- symbol productions: operators split from following atoms
#guard check "(+ 5)" "(+ 5)"
#guard check "(+5)" "(+ 5)"
#guard check "(- foo)" "(- FOO)"
#guard check "(*foo?*)" "(* FOO?*)"
-- NIL reads as the nil value, so a dotted NIL tail is a proper list
#guard check "(a . nil)" "(A)"
#guard check "(:nil)" "(:NIL)"
-- dotted tails: no whitespace required, lists allowed as tails
#guard check "(a .b)" "(A . B)"
#guard check "(a .5)" "(A . 5)"
#guard check "(a . ())" "(A)"
#guard check "(a . (b c))" "(A B C)"
-- line comments end at CR as well as LF; NUL escape round-trips
#guard check "(a ;c\rb)" "(A B)"
#guard check "\"a\\0b\"" "\"a\\0b\""
-- general symbols: start letter | & | $ | ?; tail letter digit - * ? ! + = < > : _
-- (KERNEL.md Part II, Symbols). `&` and `$` never occur in a tail.
#guard check "(&x $y ?z)" "(&X $Y ?Z)"
#guard check "a_b" "A_B"
#guard check "(a-b* c? d! e+ f= g< h> i:j)" "(A-B* C? D! E+ F= G< H> I:J)"
#guard check "(a&b)" "(A &B)"
#guard check "(a$b)" "(A $B)"
#guard check "(a&)" "(A &)"
#guard check "(&&)" "(& &)"
#guard checkErr "_"
#guard checkErr "_a"
#guard checkErr "(a _b)"
#guard check "&" "&"
#guard check "$" "$"
-- keywords: `:` then letter | & | $; the tail excludes `:`
#guard check "(:foo:bar)" "(:FOO :BAR)"
#guard check "(:&x :$y)" "(:&X :$Y)"
#guard check ":a_b-1" ":A_B-1"
#guard checkErr ":?x"
#guard checkErr ":_a"
#guard checkErr "::a"
#guard checkErr ":1"
#guard checkErr ":"
-- earmuffs close with the character that opened them
#guard check "+foo+" "+FOO+"
#guard check "*foo*" "*FOO*"
#guard check "+a-b1+" "+A-B1+"
#guard check "(+foo*)" "(+ FOO*)"
#guard check "(*foo+)" "(* FOO+)"
#guard check "(+foo+bar+)" "(+FOO+ BAR+)"
#guard check "(*foo*bar*)" "(*FOO* BAR*)"
#guard check "(+foo)" "(+ FOO)"
#guard check "(+)" "(+)"
#guard check "(++)" "(++)"
-- integers: a Number is 64-bit; out-of-range tokens read as floats in the
-- reference, so the Core reader rejects them (never wraps or truncates)
#guard check "-9223372036854775808" "-9223372036854775808"
#guard check "(9223372036854775807 -9223372036854775808)" "(9223372036854775807 -9223372036854775808)"
#guard checkErr "9223372036854775808"
#guard checkErr "-9223372036854775809"
#guard checkErr "18446744073709551616"
#guard checkErr "99999999999999999999999999999999"
#guard checkErr "-99999999999999999999999999999999"
#guard checkErr "(1 9223372036854775808)"
-- malformed input is rejected
#guard checkErr ")"
#guard checkErr "(a"
#guard checkErr "12abc"
#guard checkErr "1-2"
#guard checkErr "5."
#guard checkErr "1+#|x|#"
#guard checkErr "a;"
#guard checkErr "a;\n"
#guard checkErr "#|#(a)"
#guard checkErr "#| unterminated"
#guard checkErr "\"unterminated"
#guard checkErr "(a . )"
#guard checkErr "(a b . c d)"
#guard checkErr "(a . (b) c)"
#guard checkErr "( . 7)"
#guard checkErr "."
#guard checkErr "a b"
#guard checkErr ""

end LamedhTest
