import LamedhTest.Eval

/-! The library primitives and the forms of `formTerm` added with them
(#1018). Each expected text is what the reference prints for the form
(`lamedh --naked -s FORM`); an error is `ERR: ` and its message. -/
namespace LamedhTest.KPrim

open Lamedh LamedhTest.Eval

/-- Evaluate a form by name in the initial world. -/
def form (src : String) : String := run ("(prim eval (quote " ++ src ++ "))")

#guard form "(concat \"a\" \"b\")" == "\"ab\""
#guard form "(concat \"a\" 5)" == "ERR: CONCAT: expected strings, got 5"
#guard form "(concat)" == "\"\""
#guard form "(substring \"hello\" 1 3)" == "\"el\""
#guard form "(substring \"abc\" 1)" == "\"bc\""
#guard form "(substring \"abc\" 5 9)" == "\"\""
#guard form "(substring \"abc\" 2 1)" == "ERR: substring start must not exceed end"
#guard form "(substring \"abc\" -1 2)" ==
  "ERR: SUBSTRING: start must be a non-negative integer, got -1"
#guard form "(substring 5 0 1)" == "ERR: SUBSTRING: expected a string, got 5"
#guard form "(substring)" == "ERR: substring takes 2 or 3 arguments: (substring s start [end])"
#guard form "(string-length* \"aλ\")" == "2"
#guard form "(string-length* 5)" == "ERR: STRING-LENGTH*: expected a string, got 5"
#guard form "(intern \"foo\")" == "FOO"
#guard form "(intern \"nil\")" == "NIL"
#guard form "(intern (quote a))" == "A"
#guard form "(intern 5)" == "ERR: INTERN: expected a string or symbol, got 5"
#guard form "(princ-to-string (quote (\"a\" \"b\")))" == "\"(\\\"a\\\" \\\"b\\\")\""
#guard form "(princ-to-string \"a\")" == "\"a\""
#guard form "(princ-to-string)" == "ERR: princ-to-string requires exactly one argument"
#guard form "(prin1-to-string \"a\")" == "\"\\\"a\\\"\""
#guard form "(/ 7 2)" == "3"
#guard form "(/ -7 2)" == "-3"
#guard form "(/ 1 0)" == "ERR: Division by zero"
#guard form "(/ (quote a) 1)" == "ERR: /: expected a number, got A"
#guard form "(/ 1 (quote a))" == "ERR: /: expected a number, got A"
#guard form "(/ 1 2 3)" == "ERR: / requires exactly two arguments"
#guard form "(mod -7 2)" == "1"
#guard form "(mod 7 -2)" == "1"
#guard form "(mod 1 0)" == "ERR: Division by zero"
#guard form "(mod (quote a) 1)" == "ERR: MOD: expected integer arguments, got A and 1"
#guard form "(mod 1)" == "ERR: mod requires exactly two arguments"
#guard form "(remainder -7 2)" == "-1"
#guard form "(remainder 1 0)" == "ERR: Division by zero"
#guard form "(remainder (quote a) 2)" == "ERR: REMAINDER: expected numbers, got A and 2"
#guard form "(> 3 2 1)" == "T"
#guard form "(> 3 1 2)" == "()"
#guard form "(> 1)" == "ERR: greaterp requires at least 2 args"
#guard form "(> (quote a) 1)" == "ERR: GREATERP: expected a number, got A"
#guard form "(> 3 (quote a))" == "ERR: GREATERP: expected a number, got A"
#guard form "(logand 12 10)" == "8"
#guard form "(logand)" == "-1"
#guard form "(logand (quote a))" == "ERR: LOGAND: expected integer arguments, got A"
#guard form "(logior 12 10)" == "14"
#guard form "(logxor 12 10)" == "6"
#guard form "(ash 1 63)" == "-9223372036854775808"
#guard form "(ash 3 63)" == "-9223372036854775808"
#guard form "(ash 1 64)" == "0"
#guard form "(ash -1 -200)" == "-1"
#guard form "(ash 1 -70)" == "0"
#guard form "(ash 5 -1)" == "2"
#guard form "(ash (quote a) 1)" == "ERR: ASH: expected integer arguments, got A and 1"
#guard form "(ash 1)" == "ERR: ash requires exactly two arguments"
#guard form "(progn (/ -9223372036854775808 -1) (flag-set-p (quote overflow)))" == "T"
#guard form "(progn (remainder -9223372036854775808 -1) (flag-set-p (quote overflow)))" == "T"
#guard form "(progn (mod -9223372036854775808 -1) (flag-set-p (quote overflow)))" == "()"
#guard form "(progn (ash 1 64) (flag-set-p (quote overflow)))" == "T"
#guard form "(progn (ash 1 -64) (flag-set-p (quote overflow)))" == "()"
#guard form "(array 2)" == "#(() ())"
#guard form "(array -1)" == "ERR: ARRAY: size must be a non-negative integer, got -1"
#guard form "(array (quote a))" == "ERR: ARRAY: size must be a non-negative integer, got A"
#guard form "(array 1 2)" == "ERR: array takes exactly one argument"
#guard form "(fetch (array 2) 1)" == "()"
#guard form "(fetch (array 2) 5)" == "ERR: aref/fetch: index 5 out of bounds (length 2)"
#guard form "(fetch (array 2) -1)" ==
  "ERR: AREF/FETCH: index must be a non-negative integer, got -1"
#guard form "(fetch 5 0)" == "ERR: AREF/FETCH: first argument must be an array, got 5"
#guard form "(store (array 2) 5 1)" == "ERR: store: index 5 out of bounds (length 2)"
#guard form "(store (array 2) 1 7)" == "7"
#guard form "(store 5 0 1)" == "ERR: STORE: first argument must be an array, got 5"
#guard form "(let ((a (array 2))) (store a 0 7) a)" == "#(7 ())"
#guard form "(let ((a (array 2))) (eq a a))" == "T"
#guard form "(eq (array 1) (array 1))" == "()"
#guard form "(array-length* (array 3))" == "3"
#guard form "(array-length* 5)" == "ERR: ARRAY-LENGTH*: argument must be an array, got 5"
#guard form "(make-hash-table)" == "<hash-table>"
#guard form "(let ((h (make-hash-table))) (sethash h (quote (1)) 2) (gethash h (quote (1))))" == "2"
#guard form "(let ((h (make-hash-table))) (sethash h (quote a) 1) (sethash h (quote a) 2) (gethash h (quote a)))" ==
  "2"
#guard form "(let ((h (make-hash-table))) (gethash h (quote a)))" == "()"
#guard form "(let ((h (make-hash-table))) (sethash h (quote a) 1) (sethash h (quote b) 2) (keys h))" ==
  "(A B)"
#guard form "(let ((h (make-hash-table))) (sethash h (quote a) 1) (remhash h (quote a)) (keys h))" ==
  "()"
#guard form "(sethash (make-hash-table) (quote a) 1)" == "T"
#guard form "(gethash 5 1)" ==
  "ERR: GETHASH: first argument must be the hash table (collection first), got 5"
#guard form "(gethash 5)" == "ERR: gethash takes exactly two arguments: table key"
#guard form "(sethash 5 1 1)" ==
  "ERR: SETHASH/SET-BANG: expected a hash table as its first argument, got 5"
#guard form "(keys 5)" == "ERR: KEYS: expected a hash table as its first argument, got 5"
#guard form "(remhash 5 1)" ==
  "ERR: REMHASH: first argument must be the hash table (collection first), got 5"
#guard form "(make-error \"m\" 5)" == "#<error \"m\" 5>"
#guard form "(make-error)" == "ERR: make-error requires a message"
#guard form "(error-message (make-error \"m\" 5))" == "\"m\""
#guard form "(error-message 5)" == "ERR: ERROR-MESSAGE: expected an error value, got 5"
#guard form "(error-data (make-error \"m\" 5))" == "5"
#guard form "(error-data (make-error \"m\"))" == "()"
#guard form "(error-data 5)" == "ERR: ERROR-DATA: expected an error value, got 5"
#guard form "(record-brand 5)" == "()"
#guard form "(record-fields 5)" == "ERR: RECORD-FIELDS: not a record value, got 5"
#guard form "(handler-case (car 1) (error (e) (error-message e)))" ==
  "\"CAR: expected a list, got 1\""
#guard form "(let ((x 1)) (setq x 2) x)" == "2"
#guard form "(setq x 1 y)" == "ERR: SETQ requires an even number of arguments"
#guard form "((function car) (quote (1 2)))" == "1"
-- The reference: &OPTIONAL is not supported in lambda parameter lists (only &REST is)
#guard form "(lambda (&optional x) x)" == "ERR: core error: malformed LAMBDA in an evaluated form"

/-! The primitives that the Skin alone uses, which the reference does not have. -/

#guard form "($kind-of (quote (1)))" == "CONS"
#guard form "($kind-of ())" == "NULL"
#guard form "($kind-of (vau (o e) o))" == "OPERATIVE"
#guard form "(string->codes \"aλ\")" == "(97 955)"
#guard form "(codes->string (cons 97 (cons 955 ())))" == "\"aλ\""
#guard form "(codes->string (quote (55296)))" ==
  "ERR: CODES->STRING: expected a list of code points, got (55296)"
#guard form "($record-new (quote p) 1 \"a\")" == "#S(P 1 \"a\")"
#guard form "(record-fields ($record-new (quote p) 1 2))" == "(1 2)"
#guard form "(record-brand ($record-new (quote p) 1 2))" == "P"
#guard form "(eq ($record-new (quote p) 1 \"a\") ($record-new (quote p) 1 \"a\"))" == "()"
#guard form "($atom-equal ($record-new (quote p) 1 \"a\") ($record-new (quote p) 1 \"a\"))" == "T"
#guard form "($atom-equal ($record-new (quote p) 1) ($record-new (quote q) 1))" == "()"
#guard form "($write-string 5)" == "ERR: $WRITE-STRING: expected a string, got 5"

/-! Floats, characters and typed arrays (#1019, #1021). Core terms have no
float datum, so the reader makes the floats. -/

/-- Read a surface expression and evaluate it. -/
def read (src : String) : String := form ("(eval (read-from-string \"" ++ src ++ "\"))")

#guard read "1.5" == "1.5"
#guard read "3.0" == "3.0"
#guard read "1e21" == "1000000000000000000000.0"
#guard read "(+ 0.1 0.2)" == "0.30000000000000004"
#guard read "(+ 1 0.5)" == "1.5"
#guard read "(- 0.0 0.0)" == "0.0"
#guard read "(* 1e200 1e200)" == "inf"
#guard read "(/ 1.0 3)" == "0.3333333333333333"
#guard read "(< 1 1.5 2)" == "T"
#guard read "(= 1 1.0)" == "T"
#guard read "(eq 1 1.0)" == "()"
#guard read "(sqrt 2)" == "1.4142135623730951"
#guard read "($round 'floor -1.5)" == "-2"
#guard read "($round 'round 2.5)" == "3"
#guard read "($round 'truncate -1.5)" == "-1"
#guard read "($kind-of (make-char 97))" == "CHARACTER"
#guard form "(make-char 97)" == "'a'"
#guard form "(string->number \"2.50\")" == "2.5"
#guard form "(string->number \"x\")" == "()"
#guard form "(array-length* (typed-array 3 (quote int64)))" == "3"
#guard form "(fetch (typed-array 3 (quote float64)) 0)" == "0.0"
#guard form "(store (typed-array 3 (quote int64)) 0 (quote a))" ==
  "ERR: typed array of int64: cannot store A"

/-! Integers of a declared width (#821). -/

#guard read "(+ 255u8 1)" == "0u8"
#guard read "(+ 100s8 100s8 -100)" == "100s8"
#guard read "(- 0u64 1)" == "18446744073709551615u64"
#guard read "(* 18446744073709551615u64 18446744073709551615u64 3)" == "3u64"
#guard read "(/ -128s8 -1)" == "-128s8"
#guard read "(/ 1u8 0)" == "ERR: Division by zero"
#guard read "(+ 1u8 300)" == "ERR: +: 300 is out of range for U8 (0..=255)"
#guard read "(+ 1u8 1s8)" == "ERR: +: cannot mix U8 and S8"
#guard read "(< 1u8 300)" == "T"
#guard read "(eq 1u8 1)" == "()"
#guard read "($kind-of 5u8)" == "U8"
#guard read "(ash 1u8 8)" == "0u8"
#guard read "(rot 129u8 1)" == "3u8"
#guard read "($int-convert 'to 'u8 '(256))" == "ERR: TO-U8: 256 is out of range for U8 (0..=255)"
#guard read "($int-convert 'wrap 'u8 '(256))" == "0u8"
#guard read "($int-convert 'saturate 's64 '(18446744073709551615u64))" == "9223372036854775807"
#guard form "(string->number \"256u8\")" == "()"

/-- The text a term writes. -/
def written (src : String) : String :=
  match (Datum.parse src).bind Term.ofDatum with
  | .ok t =>
    match evalTop 1000 t with
    | .ok _ s | .err _ s | .throw _ _ s => s.out
    | .outOfFuel => "OUT-OF-FUEL"
  | .error e => e

-- What was written before an error stays written.
#guard written "(seq (prim $write-string (quote \"a\")) (prim $write-string (quote \"b\"))
  (prim car (quote 1)))" == "ab"

/-! Parameter trees of `vau` (#776). -/

#guard form "((vau ((a (b &rest c)) e) (cons a (cons b c))) 1 (2 3 4))" == "(1 2 3 4)"
#guard form "((vau ((a . b) e) (cons b a)) 1 2 3)" == "((2 3) . 1)"
#guard form "((vau (() e) 42))" == "42"
#guard form "((vau ((a b) e) a) 1)" == "ERR: vau: expected 2 arguments, got 1"
#guard form "((vau (((a b)) e) a) 1)" == "ERR: vau: operand (A B) must be a list, found 1"
#guard form "(let ((f (vau (((a b)) e) a))) (f (1)))" ==
  "ERR: F: operand (A B) expected 2 arguments, got 1"
#guard form "(vau ((a (b a)) e) 1)" == "ERR: duplicate parameter A in vau parameter list"
#guard form "(vau ((a) a) 1)" == "ERR: duplicate parameter A in vau parameter list"
#guard form "(vau ((a &rest b c) e) 1)" ==
  "ERR: vau operands parameter: &rest must be followed by exactly one symbol, ending its list"
#guard form "(vau ((t) e) 1)" == "ERR: vau: cannot rebind the constant T"

end LamedhTest.KPrim
