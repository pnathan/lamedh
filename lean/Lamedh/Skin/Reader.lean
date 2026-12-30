import Lamedh.Reader

/-!
# The surface reader (#1018)

Reads a whole source file of surface Lamedh into datums (KERNEL.md Part II).
`Lamedh.Reader` reads the Core text form, which has no quotes and one datum;
this module adds what surface programs need on top of its token classes:

- `'x`, `` `x ``, `,x`, `,@x` and `#'x`, read as `(QUOTE x)`,
  `(QUASIQUOTE x)`, `(UNQUOTE x)`, `(UNQUOTE-SPLICING x)`, `(FUNCTION x)`;
- the radix integers `#x1F`, `#b101`, `#o17`, and the suffixed `17Q` (octal)
  and `1FH` (hexadecimal);
- `#ignore`, the marker of `vau` for an environment it does not take (#776);
- several top-level datums, and a leading `#!` line;
- the literals of values that the Core text form lacks (#1019): decimal
  floats, an integer outside the 64-bit range (a float too), characters
  `'a'` and `#\a`, integers of a declared width `5u8` (#821), arrays `#(a b)`
  and records `#S(BRAND a b)`. Their elements are data, not evaluated, as in the reference.

`#+e form` and `#-e form` keep or discard `form` by the feature expression `e`
(KERNEL.md, "Host features"), tested against `hostFeatures`.

Not read, and an error even in a discarded form: `#ignore`.

The reader is a loop over the characters with a stack of open frames. Its
bound, one more than the number of characters, is never reached: each round
consumes a character.
-/
namespace Lamedh.Skin

open Lamedh.Datum

/-- An open form. -/
inductive Open where
  /-- `(` and the elements read so far, last first. -/
  | list : List Datum → Open
  /-- As `list`, after the dot; the tail once it is read. -/
  | dotted : List Datum → Option Datum → Open
  /-- A prefix that waits for its operand. -/
  | wrap : String → Open
  /-- `#(` and the elements read so far, last first. -/
  | array : List Datum → Open
  /-- `#S(`, likewise. -/
  | record : List Datum → Open
  /-- `#+` (`true`) or `#-`, waiting for its feature expression. -/
  | cond : Bool → Open
  /-- The same after the expression: keep or discard the next datum. -/
  | guard : Bool → Open

/-- The operating system and architecture of a target triple such as
`x86_64-unknown-linux-gnu`, by the reference's names. Only these names: the
Skin's `host-features` lists each of them. -/
def targetFeatures (triple : String) : List String :=
  let parts := triple.splitOn "-"
  let arch := match parts.head? with
    | some "x86_64" => ["X86-64"]
    | some "aarch64" | some "arm64" => ["AARCH64"]
    | some "riscv64" => ["RISCV64"]
    | _ => []
  let has (p : String) := parts.any fun q => q.startsWith p
  let os :=
    if has "linux" then ["LINUX", "UNIX"]
    else if has "darwin" || has "macos" then ["MACOS", "UNIX"]
    else if has "freebsd" then ["FREEBSD", "UNIX"]
    else if has "windows" then ["WINDOWS"]
    else []
  arch ++ os

/-- What this host is and was built with. It has no threads, sockets, TLS or
native compiler. -/
def hostFeatures : List String :=
  ["LAMEDH", "LEAN", "READER-BLOCK-COMMENTS", "READER-FLOATS", "READER-RADIX"]
    ++ targetFeatures System.Platform.target

/-- A proper list of datums, or `none`. -/
def properList : Datum → Option (List Datum)
  | .nil => some []
  | .cons a d => (properList d).map (a :: ·)
  | _ => none

/-- The truth of a feature expression: a name, `(AND e…)`, `(OR e…)` or
`(NOT e)`. A leading `:` on a name is ignored. The bound is the depth of the
expression. -/
def featureHolds : Nat → Datum → Except String Bool
  | 0, _ => .error "parse error: feature expression too deep"
  | _ + 1, .sym x =>
    let name := if x.startsWith ":" then (x.drop 1).toString else x
    .ok (hostFeatures.contains name)
  | n + 1, .cons (.sym op) rest =>
    match properList rest with
    | none => .error "parse error: feature expression list must be a proper list"
    | some es =>
      if op = "AND" then
        es.foldlM (fun acc e => if acc then featureHolds n e else pure false) true
      else if op = "OR" then
        es.foldlM (fun acc e => if acc then pure true else featureHolds n e) false
      else if op = "NOT" then
        match es with
        | [e] => (featureHolds n e).map (!·)
        | _ => .error "parse error: NOT takes exactly one feature expression"
      else .error s!"parse error: unknown feature expression operator {op}"
  | _ + 1, _ =>
    .error "parse error: a feature expression is a name or an (AND|OR|NOT …) form"

/-- A kept conditional has its form once something follows it that is not
`)` or the end of the text. A `.`, or another conditional, which may discard
all that is left, counts, as in the reference. -/
def settle : List Open → List Open
  | .guard true :: st => settle st
  | st => st

/-- `(name d)`. -/
def form1 (name : String) (d : Datum) : Datum := .cons (.sym name) (.cons d .nil)

/-- The list of `xs` reversed, ended by `tail`. -/
def closeList (xs : List Datum) (tail : Datum) : Datum :=
  xs.foldl (fun t x => .cons x t) tail

/-- Give the complete datum `d` to the innermost open form, or to the
top-level datums. -/
def deliver (d : Datum) : List Open → List Datum → Except String (List Open × List Datum)
  | [], top => .ok ([], d :: top)
  | .wrap name :: st, top => deliver (form1 name d) st top
  | .list xs :: st, top => .ok (.list (d :: xs) :: st, top)
  | .array xs :: st, top => .ok (.array (d :: xs) :: st, top)
  | .record xs :: st, top => .ok (.record (d :: xs) :: st, top)
  | .dotted xs none :: st, top => .ok (.dotted xs (some d) :: st, top)
  | .dotted _ (some _) :: _, _ => .error "parse error: malformed dotted tail"
  | .cond positive :: st, top =>
    match featureHolds 1000 d with
    | .error e => .error e
    | .ok b => .ok (.guard (b == positive) :: st, top)
  | .guard true :: st, top => deliver d st top
  | .guard false :: st, top => .ok (st, top)

def deliverAll (ds : List Datum) (st : List Open) (top : List Datum) :
    Except String (List Open × List Datum) :=
  match ds with
  | [] => .ok (st, top)
  | d :: ds =>
    match deliver d st top with
    | .error e => .error e
    | .ok (st, top) => deliverAll ds st top

/-- `digit+`, and what follows. -/
def digits1 (cs : List Char) : Option (List Char) :=
  match spanWhile isDigitC cs with
  | ([], _) => none
  | (_, rest) => some rest

/-- The exponent that all of `cs` spells: `e±digits`, or 0 if it is empty. -/
def exponentOf : List Char → Option Int
  | [] => some 0
  | c :: cs =>
    if c == 'e' || c == 'E' then
      let (neg, cs) := match cs with
        | '+' :: r => (false, r)
        | '-' :: r => (true, r)
        | r => (false, r)
      if digits1 cs == some [] then
        let n : Int := digitsToNat cs 0
        some (if neg then -n else n)
      else none
    else none

/-- The float that `digit+ (. digit+)? (e ±? digit+)?` spells, with sign
`neg`. If `loose`, as for `string->number`, the digits on one side of the
point may be missing. -/
def decimalOf (loose neg : Bool) (cs : List Char) : Option (BitVec 64) :=
  let (whole, rest) := spanWhile isDigitC cs
  let (frac, rest, point) := match rest with
    | '.' :: r => let (f, r) := spanWhile isDigitC r; (f, r, true)
    | r => ([], r, false)
  let shaped :=
    if loose then !(whole.isEmpty && frac.isEmpty)
    else !whole.isEmpty && (!point || !frac.isEmpty)
  if shaped then
    (exponentOf rest).map fun e =>
      F64.ofDecimal neg (digitsToNat (whole ++ frac) 0) (e - frac.length)
  else none

/-- The `float32` that `-?digit+(.digit+)?[fF][+-]?digit+` spells, rounded
from the decimal itself. -/
def float32Of (cs : List Char) : Option (BitVec 32) :=
  let (neg, cs) := match cs with
    | '-' :: r => (true, r)
    | r => (false, r)
  let (whole, rest) := spanWhile isDigitC cs
  let (frac, rest, point) := match rest with
    | '.' :: r => let (f, r) := spanWhile isDigitC r; (f, r, true)
    | r => ([], r, false)
  match rest with
  | f :: r =>
    if (f == 'f' || f == 'F') && !r.isEmpty && !whole.isEmpty && (!point || !frac.isEmpty) then
      (exponentOf ('e' :: r)).map fun e =>
        F32.ofDecimal neg (digitsToNat (whole ++ frac) 0) (e - frac.length)
    else none
  | [] => none

/-- The integer of a declared width that `-?digit+[suffix]` spells, the suffix
in any case; `5s64` is the plain 5. `none` for another form, an error if the
integer is out of range of the type (#821). -/
def sizedOf (cs : List Char) : Option (Except String Datum) :=
  let (neg, ds) := match cs with
    | '-' :: r => (true, r)
    | r => (false, r)
  let (ds, suffix) := spanWhile isDigitC ds
  let suffix := upperString (String.ofList suffix)
  let m : Int := digitsToNat ds 0
  let i := if neg then -m else m
  let outside (range : String) : Except String Datum :=
    .error s!"integer literal {String.ofList cs} is out of range for {range}"
  if ds.isEmpty then none
  else if suffix = "S64" then
    some (if inInt64Range i then .ok (.int i) else outside s!"S64 ({-(2 ^ 63 : Int)}..={(2 ^ 63 : Int) - 1})")
  else
    (IntTy.all.find? (·.name == suffix)).map fun t =>
      if t.contains i then .ok (.sized (t.wrap i)) else outside t.range

/-- The number a string spells, as the reference's `string->number` reads
it: a sign, then a decimal integer (a float outside the 64-bit range), a
decimal, or `inf`, `infinity` or `nan` in any case. -/
def numberOfText (cs : List Char) : Option Datum :=
  let plus := cs.head? == some '+'
  let (neg, cs) := match cs with
    | '-' :: r => (true, r)
    | '+' :: r => (false, r)
    | r => (false, r)
  let name := upperString (String.ofList cs)
  if name = "INF" ∨ name = "INFINITY" then some (.float (F64.inf neg) false)
  else if name = "NAN" then some (.float F64.nan false)
  else
    let i : Int := digitsToNat cs 0
    let i := if neg then -i else i
    if !cs.isEmpty && cs.all isDigitC && inInt64Range i then some (.int i)
    else match (if plus then none else float32Of (if neg then '-' :: cs else cs)) with
      | some x => some (.float32 x)
      | none =>
        match (if plus then none else sizedOf (if neg then '-' :: cs else cs)) with
        | some (.ok d) => some d
        | some (.error _) => none
        | none => (decimalOf true neg cs).map (.float · false)

/-- Does an atom at `cs` start like a number? -/
def startsNumber : List Char → Bool
  | '-' :: c :: _ => isDigitC c
  | c :: _ => isDigitC c
  | [] => false

/-- The value of digit `c` in base `r`. -/
def digitIn (r : Nat) (c : Char) : Option Nat :=
  let n :=
    if isDigitC c then some (c.toNat - '0'.toNat)
    else if 'a' ≤ c ∧ c ≤ 'f' then some (c.toNat - 'a'.toNat + 10)
    else if 'A' ≤ c ∧ c ≤ 'F' then some (c.toNat - 'A'.toNat + 10)
    else none
  match n with
  | some d => if d < r then some d else none
  | none => none

def radixNat (r : Nat) : List Char → Nat → Option Nat
  | [], acc => some acc
  | c :: cs, acc =>
    match digitIn r c with
    | some d => radixNat r cs (acc * r + d)
    | none => none

/-- The integer written `cs` in base `r`. -/
def radixToken (r : Nat) (cs : List Char) : Except String Datum :=
  let (neg, ds) := match cs with
    | '-' :: t => (true, t)
    | t => (false, t)
  match ds, radixNat r ds 0 with
  | _ :: _, some m =>
    let i : Int := if neg then -(m : Int) else m
    if inInt64Range i then .ok (.int i)
    else .error "parse error: a radix literal is outside the 64-bit range"
  | _, _ => .error "parse error: malformed radix literal"

/-- The datum of a token that starts like a number. `1+` and `1-` are
symbols. -/
def numberToken (cs : List Char) : Except String Datum :=
  if cs = ['1', '+'] then .ok (.sym "1+")
  else if cs = ['1', '-'] then .ok (.sym "1-")
  else
    let (neg, ds) := match cs with
      | '-' :: r => (true, r)
      | r => (false, r)
    if ds.all isDigitC then
      let m : Int := digitsToNat ds 0
      let i := if neg then -m else m
      if inInt64Range i then .ok (.int i)
      else .ok (.float (F64.ofInt i) true)
    else if cs.getLast? == some 'q' || cs.getLast? == some 'Q' then radixToken 8 cs.dropLast
    else if cs.getLast? == some 'h' || cs.getLast? == some 'H' then radixToken 16 cs.dropLast
    else if let some x := float32Of cs then .ok (.float32 x)
    else if let some d := sizedOf cs then d.mapError ("parse error: " ++ ·)
    else
      match decimalOf false neg ds with
      | some x => .ok (.float x false)
      | none => .error s!"parse error: token {String.ofList cs} is not a number"

/-- The datums of the symbol characters `cs`, by the symbol productions of
the Core reader; one run may hold several symbols (`:foo:bar`). -/
def symbolTokens (cs rest : List Char) : Except String (List Datum) :=
  match classifyTokens cs rest with
  | .error e => .error e
  | .ok ts => .ok (ts.filterMap fun
    | .sym x => some (datumOfSym x)
    | .int i => some (.int i)
    | _ => none)

/-- The escapes of a string. An unknown one keeps its backslash; the result
is reversed. -/
def escape : Char → List Char
  | 'n' => ['\n']
  | 't' => ['\t']
  | 'r' => ['\r']
  | '0' => ['\x00']
  | '\\' => ['\\']
  | '"' => ['"']
  | c => [c, '\\']

/-- The names of characters after `#\`. -/
def charNames : List (String × Nat) :=
  [("SPACE", 32), ("NEWLINE", 10), ("LINEFEED", 10), ("TAB", 9), ("RETURN", 13), ("PAGE", 12),
   ("BACKSPACE", 8), ("ESCAPE", 27), ("RUBOUT", 127), ("NUL", 0), ("NULL", 0)]

/-- A character literal; characters are bytes. -/
def charDatum (n : Nat) : Datum := .char (BitVec.ofNat 8 n)

/-- `'c'` or `'\c'` after the opening quote: the character and the rest. -/
def quotedChar : List Char → Option (Nat × List Char)
  | '\\' :: c :: '\'' :: rest =>
    let c := match c with
      | 'n' => '\n'
      | 't' => '\t'
      | 'r' => '\r'
      | '0' => '\x00'
      | c => c
    if c.toNat < 256 then some (c.toNat, rest) else none
  | c :: '\'' :: rest =>
    if c ≠ '\'' ∧ c ≠ '\\' ∧ c.toNat < 256 then some (c.toNat, rest) else none
  | _ => none

/-- The character after `#\` and the rest. -/
def hashChar : List Char → Option (Nat × List Char)
  | [] => none
  | c :: cs =>
    if isLetterC c || isDigitC c then
      match spanWhile (fun x => isLetterC x || isDigitC x) (c :: cs) with
      | ([c], rest) => some (c.toNat, rest)
      | (name, rest) =>
        match charNames.find? fun p => p.1 == upperString (String.ofList name) with
        | some p => some (p.2, rest)
        | none => none
    else if c.toNat < 256 then some (c.toNat, cs) else none

inductive Mode where
  | normal
  | block : Nat → Mode
  | str : List Char → Mode

/-- Whether `cs` begins something other than space or a comment. -/
def startsForm : List Char → Bool
  | [] => false
  | ';' :: _ | '#' :: '|' :: _ | ')' :: _ => false
  | c :: _ => !isSpaceChar c

/-- Where top-level forms begin: the number of datums before one, and the
characters left there; the last first. -/
abbrev Marks := List (Nat × Nat)

/-- The marks of the further datums of one run `t` of symbol characters, which
reads as `ds`, the run having `left` characters from its start and `count`
datums before it. A datum begins where the shortest prefix of the run that
reads as the datums before it ends. -/
def runMarks (count left : Nat) (t : List Char) (ds : List Datum) (ms : Marks) : Marks :=
  (List.range (ds.length - 1)).foldl (fun ms k =>
    let upTo (j : Nat) : Bool :=
      match symbolTokens (t.take j) [] with
      | .ok es => es == ds.take (k + 1)
      | .error _ => false
    match (List.range t.length).find? upTo with
    | some j => (count + k + 1, left - j) :: ms
    | none => ms) ms

/-- Read all datums of `cs`. With `marks`, it gets a mark where the first thing
begins, with no form open, after a given number of datums; without, no work is
done for positions. -/
def read : Option Marks → Nat → Mode → List Char → List Open → List Datum →
    Except String (List Datum × Option Marks)
  | _, 0, _, _, _, _ => .error "parse error: reader bound"
  | marks, n + 1, .block depth, cs, st, top =>
    match cs with
    | '#' :: '|' :: r => read marks n (.block (depth + 1)) r st top
    | '|' :: '#' :: r =>
      if depth ≤ 1 then read marks n .normal r st top else read marks n (.block (depth - 1)) r st top
    | _ :: r => read marks n (.block depth) r st top
    | [] => .error "parse error: unterminated block comment"
  | marks, n + 1, .str acc, cs, st, top =>
    match cs with
    | '"' :: r =>
      match deliver (.str (String.ofList acc.reverse)) st top with
      | .error e => .error e
      | .ok (st, top) => read marks n .normal r st top
    | '\\' :: c :: r => read marks n (.str (escape c ++ acc)) r st top
    | c :: r => read marks n (.str (c :: acc)) r st top
    | [] => .error "parse error: unterminated string"
  | marks, n + 1, .normal, cs, st, top =>
    -- The first mark for a datum stands: a reader conditional before it counts.
    let marks := marks.map fun ms =>
      if st.isEmpty && startsForm cs && ms.head?.map (·.1) != some top.length
      then (top.length, cs.length) :: ms else ms
    let put (ds : List Datum) (rest : List Char) :
        Except String (List Datum × Option Marks) :=
      match deliverAll ds st top with
      | .error e => .error e
      | .ok (st, top) => read marks n .normal rest st top
    let one (d : Except String Datum) (rest : List Char) : Except String (List Datum × Option Marks) :=
      match d with
      | .error e => .error e
      | .ok d => put [d] rest
    match cs with
    | [] =>
      match st with
      | [] => .ok (top.reverse, marks)
      | _ => .error "parse error: unexpected end of input"
    | ';' :: r => read marks n .normal (r.dropWhile fun c => c != '\n' && c != '\r') st top
    | '(' :: r => read marks n .normal r (.list [] :: st) top
    | ')' :: r =>
      let close (d : Datum) (st : List Open) :
          Except String (List Datum × Option Marks) :=
        match deliver d st top with
        | .error e => .error e
        | .ok (st, top) => read marks n .normal r st top
      match st with
      | .list xs :: st => close (closeList xs .nil) st
      | .dotted xs (some d) :: st => close (closeList xs d) st
      | .array xs :: st => close (.array (closeList xs .nil)) st
      | .record xs :: st =>
        match xs.reverse with
        | .sym b :: _ => close (.record b (closeList xs.dropLast .nil)) st
        | _ => .error "parse error: #S needs a record name"
      | .dotted _ none :: _ => .error "parse error: malformed dotted tail"
      | .cond _ :: _ | .guard _ :: _ => .error "parse error: a reader conditional has no form"
      | .wrap _ :: _ => .error "parse error: a quote has no operand"
      | [] => .error "parse error: unmatched )"
    | '"' :: r => read marks n (.str []) r st top
    | '\'' :: r =>
      match quotedChar r with
      | some (c, rest) => put [charDatum c] rest
      | none => read marks n .normal r (.wrap "QUOTE" :: st) top
    | '`' :: r => read marks n .normal r (.wrap "QUASIQUOTE" :: st) top
    | ',' :: '@' :: r => read marks n .normal r (.wrap "UNQUOTE-SPLICING" :: st) top
    | ',' :: r => read marks n .normal r (.wrap "UNQUOTE" :: st) top
    | '.' :: r =>
      match settle st with
      | .list (x :: xs) :: st => read marks n .normal r (.dotted (x :: xs) none :: st) top
      | _ => .error "parse error: misplaced dot"
    | '#' :: c :: r =>
      let radix (b : Nat) : Except String (List Datum × Option Marks) :=
        let (t, rest) := spanWhile (fun x => !isDelimiter x) r
        one (radixToken b t) rest
      if c == '|' then read marks n (.block 1) r st top
      else if c == '\'' then read marks n .normal r (.wrap "FUNCTION" :: st) top
      else if c == '+' || c == '-' then
        match settle st with
        -- Only space and comments may stand between a dotted tail and `)`.
        | .dotted _ (some _) :: _ => .error "parse error: malformed dotted tail"
        | st => read marks n .normal r (.cond (c == '+') :: st) top
      else if c == '(' then read marks n .normal r (.array [] :: st) top
      else if (c == 'S' || c == 's') && r.head? == some '(' then
        read marks n .normal r.tail (.record [] :: st) top
      else if c == '\\' then
        match hashChar r with
        | some (c, rest) => put [charDatum c] rest
        | none => .error "parse error: unknown character name"
      else if c == 'i' || c == 'I' then
        let (t, rest) := spanWhile (fun x => !isDelimiter x) r
        if upperString (String.ofList t) == "GNORE" then put [.sym "#IGNORE"] rest
        else .error s!"parse error: unexpected character #{c}"
      else if c == 'x' || c == 'X' then radix 16
      else if c == 'b' || c == 'B' then radix 2
      else if c == 'o' || c == 'O' then radix 8
      else .error s!"parse error: unexpected character #{c}"
    | c :: r =>
      if isSpaceChar c then read marks n .normal r st top
      else if startsNumber cs then
        let (t, rest) := spanWhile (fun x => !isDelimiter x) cs
        one (numberToken t) rest
      else
        match spanWhile isTokenChar cs with
        | ([], _) => .error s!"parse error: unexpected character {c}"
        | (t, rest) =>
          match symbolTokens t rest with
          | .error e => .error e
          | .ok ds =>
            let marks := if st.isEmpty then marks.map (runMarks top.length cs.length t ds) else marks
            match deliverAll ds st top with
            | .error e => .error e
            | .ok (st, top) => read marks n .normal rest st top

/-- The characters of a source text after a leading `#!` line. -/
def sourceChars (src : String) : List Char :=
  match src.toList with
  | '#' :: '!' :: r => r.dropWhile fun c => c != '\n'
  | cs => cs

/-- All datums of a source text, in order. -/
def readAll (src : String) : Except String (List Datum) :=
  let cs := sourceChars src
  (read none (cs.length + 1) .normal cs [] []).map (·.1)

/-- The line and column, both from 1, after `c` at `p`. -/
def advance (p : Nat × Nat) (c : Char) : Nat × Nat :=
  if c == '\n' then (p.1 + 1, 1) else (p.1, p.2 + 1)

/-- Each datum of `ds`, numbered from `i`, with the position of the last mark
at or before its number. `ms` are the marks to come, in order of reading;
`cs` is what follows the position `p`, `left` characters. -/
def place : List Datum → Nat → Marks → List Char → Nat → Nat × Nat →
    List (Datum × Nat × Nat)
  | [], _, _, _, _, _ => []
  | d :: ds, i, ms, cs, left, p =>
    let due := ms.takeWhile (·.1 ≤ i)
    let later := ms.dropWhile (·.1 ≤ i)
    let there := (due.getLast?.map (·.2)).getD left
    let p := (cs.take (left - there)).foldl advance p
    (d, p) :: place ds (i + 1) later (cs.drop (left - there)) there p

/-- All datums of a source text, each with the line and column it begins at. -/
def readPositioned (src : String) : Except String (List (Datum × Nat × Nat)) :=
  let cs := sourceChars src
  (read (some []) (cs.length + 1) .normal cs [] []).map fun (ds, marks) =>
    place ds 0 (marks.getD []).reverse cs cs.length (1, 1)

end Lamedh.Skin
