import Lamedh.Sized
import Lamedh.Float32

/-!
# S-expression datums and their printer

The datum type of the Core text form (D4, #889): integers, uppercased
symbols, strings, conses and `NIL`. `printDatum` renders a datum in the same
text form, so `parse` and `printDatum` round-trip (see `Lamedh.Reader`).
Characters, floats, arrays and records are read from surface programs only
(`Lamedh.Skin.Reader`, #1019): the Core text form cannot write them.
-/
namespace Lamedh.Datum

inductive Datum where
  | int : Int → Datum
  | sym : String → Datum
  | str : String → Datum
  | cons : Datum → Datum → Datum
  | nil : Datum
  | char : BitVec 8 → Datum
  /-- A float. The flag marks a decimal integer outside the 64-bit range,
  which reads as a float and sets `OVERFLOW` (KERNEL Part II). -/
  | float : BitVec 64 → Bool → Datum
  | float32 : BitVec 32 → Datum
  | sized : SizedInt → Datum
  /-- `#(…)`: the list of the elements. -/
  | array : Datum → Datum
  /-- `#S(BRAND …)`: the brand and the list of the field values. -/
  | record : String → Datum → Datum
deriving Repr, DecidableEq

def isSpaceChar (c : Char) : Bool :=
  c == ' ' || c == '\t' || c == '\r' || c == '\n'

def isDigitC (c : Char) : Bool := '0' ≤ c && c ≤ '9'

def isLetterC (c : Char) : Bool := ('a' ≤ c && c ≤ 'z') || ('A' ≤ c && c ≤ 'Z')

def isOpChar (c : Char) : Bool :=
  c == '+' || c == '-' || c == '*' || c == '/' || c == '=' ||
  c == '<' || c == '>' || c == '!' || c == '~'

def isConstituent (c : Char) : Bool :=
  isLetterC c || isDigitC c || isOpChar c ||
  c == '?' || c == ':' || c == '_' || c == '&' || c == '$'

def isDelimiter (c : Char) : Bool :=
  isSpaceChar c || c == '(' || c == ')' || c == '"' || c == '\'' ||
  c == '`' || c == ',' || c == ';'

def upperChar (c : Char) : Char :=
  if 'a' ≤ c && c ≤ 'z' then Char.ofNat (c.toNat - 32) else c

def upperString (s : String) : String := String.map upperChar s

def escapeChar (c : Char) : String :=
  match c with
  | '\n' => "\\n"
  | '\t' => "\\t"
  | '\r' => "\\r"
  | '\\' => "\\\\"
  | '"' => "\\\""
  | '\x00' => "\\0"
  | c => String.singleton c

def escapeString (s : String) : String :=
  String.join (s.toList.map escapeChar)

/-- A character as a literal: `'a'`, with the escapes of the reader. -/
def charText (c : BitVec 8) : String :=
  let text := match Char.ofNat c.toNat with
    | '\n' => "\\n"
    | '\t' => "\\t"
    | '\r' => "\\r"
    | '\\' => "\\\\"
    | '\'' => "\\'"
    | '\x00' => "\\0"
    | c => String.singleton c
  "'" ++ text ++ "'"

mutual
  def printDatum : Datum → String
    | .int i => toString i
    | .sym s => s
    | .str s => "\"" ++ escapeString s ++ "\""
    | .nil => "NIL"
    | .cons a b => "(" ++ printDatum a ++ printRest b
    | .char c => charText c
    | .float x _ => F64.toText x
    | .float32 x => F32.toText x
    | .sized x => x.text
    | .array .nil => "#()"
    | .array d => "#" ++ printDatum d
    | .record b d => "#S(" ++ b ++ printRest d
  def printRest : Datum → String
    | .nil => ")"
    | .cons a b => " " ++ printDatum a ++ printRest b
    | d => " . " ++ printDatum d ++ ")"
end

end Lamedh.Datum
