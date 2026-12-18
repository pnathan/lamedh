/-!
# S-expression datums and their printer

The datum type of the Core text form (D4, #889): integers, uppercased
symbols, strings, conses and `NIL`. `printDatum` renders a datum in the same
text form, so `parse` and `printDatum` round-trip (see `Lamedh.Reader`).
-/
namespace Lamedh.Datum

inductive Datum where
  | int : Int → Datum
  | sym : String → Datum
  | str : String → Datum
  | cons : Datum → Datum → Datum
  | nil : Datum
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

mutual
  def printDatum : Datum → String
    | .int i => toString i
    | .sym s => s
    | .str s => "\"" ++ escapeString s ++ "\""
    | .nil => "NIL"
    | .cons a b => "(" ++ printDatum a ++ printRest b

  def printRest : Datum → String
    | .nil => ")"
    | .cons a b => " " ++ printDatum a ++ printRest b
    | d => " . " ++ printDatum d ++ ")"
end

end Lamedh.Datum
