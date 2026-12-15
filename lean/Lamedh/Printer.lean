import Lamedh.Value

/-!
# The PRIN1 printer for Core values

`prin1 s v` is the text the Rust reference (`src/printer.rs`, `print`;
KERNEL Part III) prints for `v` in store `s`, for the values of the Core
subset (D5, D7):

- an integer is signed decimal; a symbol is its name; `NIL` is `()` in
  every position (top level, element, tail), never `NIL`;
- a proper list is `(a b c)`, an improper one writes its non-`NIL` tail
  after ` . `: `(A B . C)`; a `NIL` element prints `()`: `(())`;
- a string is quoted, escaping exactly `\"` `\\` `\n` `\t` `\r` `\0`, and
  every other character raw (`Datum.escapeString`);
- a condition is `#<error "MSG">`, or `#<error "MSG" DATA>` when its data
  is not `NIL`. The reference writes the message with Rust's `{:?}`
  (`debugString`), which differs from a string's escapes: it leaves `'`
  alone but writes controls as `\u{hex}`;
- closures, operatives, primitives and environments print a fixed placeholder, as the reference does:
  `<builtin>`, `<lambda>`, `<vau>`, `<environment>`.

This is the only printer; `Prim.apply`'s `error` uses it for non-string
messages (`messageText`). Depth: the `Nat` is Lean's totality measure only
(D11). Every cons and condition field of a cell built by `Store.alloc`
points to an earlier location, so a walk visits at most `s.nextFree`
locations; `printValue`/`printTail` spend up to two steps per location (the
element, then the rest of the list; a dotted tail costs two) and one on a
final atom, so `2 * s.nextFree + 2` suffices. On a store built by `alloc`
the bound is never hit; if it were, `...` marks the cut.

Not modelled: the reference's Rust `{:?}` also writes some further
non-printable Unicode (unassigned code points, combining marks) as
`\u{..}`; `debugString` covers the C0 and C1 controls, DEL, soft hyphen,
and the common format/separator characters.
-/
namespace Lamedh

/-- Does Rust's `char::escape_debug` write `c` as `\u{hex}`? Controls,
DEL, soft hyphen, zero-width and bidi marks, line/paragraph separators,
word joiner and invisible operators, and the byte-order mark. -/
def debugUnicodeEscaped (c : Char) : Bool :=
  let n := c.toNat
  n < 0x20 && n != 0x09 && n != 0x0a && n != 0x0d && n != 0 || (0x7f ≤ n && n ≤ 0x9f)
    || n == 0xad || (0x200b ≤ n && n ≤ 0x200f) || (0x2028 ≤ n && n ≤ 0x202e)
    || (0x2060 ≤ n && n ≤ 0x206f) || n == 0xfeff

/-- The characters of a message as the reference's `{:?}` writes them
(without the quotes). -/
def debugChar (c : Char) : String :=
  match c with
  | '\n' => "\\n"
  | '\t' => "\\t"
  | '\r' => "\\r"
  | '\\' => "\\\\"
  | '"' => "\\\""
  | '\x00' => "\\0"
  | c =>
    if debugUnicodeEscaped c then "\\u{" ++ (String.ofList (Nat.toDigits 16 c.toNat)) ++ "}"
    else String.singleton c

/-- A string as Rust's `{:?}` writes it, quotes included. -/
def debugString (s : String) : String :=
  "\"" ++ String.join (s.toList.map debugChar) ++ "\""

mutual
  def printValue : Nat → Store → Value → String
    | 0, _, _ => "..."
    | n + 1, s, v =>
      match v with
      | .int x => toString x.toInt
      | .sym x => x
      | .nil => "()"
      | .loc l =>
        match s.cells l with
        | some (.cons a d) => "(" ++ printValue n s a ++ printTail n s d ++ ")"
        | some (.str x) => "\"" ++ Datum.escapeString x ++ "\""
        | some (.prim _) => "<builtin>"
        | some (.closure ..) => "<lambda>"
        | some (.operative ..) => "<vau>"
        | some (.env ..) => "<environment>"
        | some (.condition m .nil) => "#<error " ++ debugString m ++ ">"
        | some (.condition m d) => "#<error " ++ debugString m ++ " " ++ printValue n s d ++ ">"
        | none => "<unallocated>"

  /-- The rest of a list after its first element: nothing for `NIL`, each
  further element after a space, ` . x` for a non-list tail. -/
  def printTail : Nat → Store → Value → String
    | 0, _, _ => " ..."
    | n + 1, s, v =>
      match v with
      | .nil => ""
      | .loc l =>
        match s.cells l with
        | some (.cons a d) => " " ++ printValue n s a ++ printTail n s d
        | _ => " . " ++ printValue n s v
      | _ => " . " ++ printValue n s v
end

/-- The PRIN1 text of `v` in `s`, with a bound that a store built by
`Store.alloc` never reaches. -/
def prin1 (s : Store) (v : Value) : String := printValue (2 * s.nextFree + 2) s v

end Lamedh
