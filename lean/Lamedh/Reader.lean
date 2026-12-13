import Lamedh.Datum

/-!
# Reader for the Core text form

Parses the D4 text form (KERNEL.md Part II, restricted to datums): integers
(`-? digit+`, with the numeric token boundary), symbols uppercased by
unconditional ASCII case folding, strings with the `\n \t \r \\ \" \0`
escapes (any other backslash-prefixed pair is kept literally), lists and
dotted pairs, `;` line comments and nested `#| |#` block comments.

The tokenizer `tok` is a single structural recursion over the input
characters; `build` folds the token stream into a `Datum` with an explicit
stack of open list frames. `parse` reads exactly one datum.
-/

namespace Lamedh.Datum

inductive Token where
  | lparen | rparen | dot
  | int : Int → Token
  | sym : String → Token
  | str : String → Token

def digitsToNat (ds : List Char) (acc : Nat) : Nat :=
  match ds with
  | [] => acc
  | d :: rest => digitsToNat rest (acc * 10 + (d.toNat - '0'.toNat))

def classifyToken (tok : List Char) (rest : List Char) : Except String Token :=
  let s := String.ofList tok
  let numericBoundaryOk :=
    match rest.head? with
    | none => true
    | some c => isDelimiter c
  let digits := tok.all isDigitC
  let negDigits :=
    tok.head? == some '-' && tok.tail != [] && tok.tail.all isDigitC
  if digits then
    if numericBoundaryOk then .ok (.int (digitsToNat tok 0 : Int))
    else .error s!"parse error: token {s} is not delimited"
  else if negDigits then
    if numericBoundaryOk then .ok (.int (-(digitsToNat tok.tail 0 : Int)))
    else .error s!"parse error: token {s} is not delimited"
  else if tok == ['1', '+'] || tok == ['1', '-'] then
    .ok (.sym (upperString s))
  else if tok.head?.any isDigitC ||
      (tok.head? == some '-' && (tok.tail.head?.any isDigitC)) then
    .error s!"parse error: token {s} is not a number or symbol"
  else
    .ok (.sym (upperString s))

inductive TMode where
  | normal
  | line
  | block : Nat → TMode
  | blockHash : Nat → TMode
  | blockPipe : Nat → TMode
  | str : List Char → TMode
  | strEsc : List Char → TMode

def flushAtom (atom : List Char) (rest : List Char) (acc : List Token) : Except String (List Token) :=
  match atom.reverse with
  | [] => .ok acc
  | a =>
    match classifyToken a rest with
    | .error e => .error e
    | .ok t => .ok (t :: acc)

def tok (cs : List Char) (mode : TMode) (atom : List Char) (acc : List Token) : Except String (List Token) :=
  match cs with
  | [] =>
    match mode with
    | .normal => (flushAtom atom [] acc).map List.reverse
    | .line => .ok acc.reverse
    | .block _ | .blockHash _ | .blockPipe _ => .error "parse error: unterminated block comment"
    | .str _ | .strEsc _ => .error "parse error: unterminated string"
  | c :: rest =>
    match mode with
    | .line =>
      if c == '\n' then tok rest .normal atom acc
      else tok rest .line atom acc
    | .block depth =>
      if c == '#' then tok rest (.blockHash depth) atom acc
      else if c == '|' then tok rest (.blockPipe depth) atom acc
      else tok rest (.block depth) atom acc
    | .blockHash depth =>
      if c == '|' then tok rest (.block (depth + 1)) atom acc
      else if c == '#' then tok rest (.blockHash depth) atom acc
      else tok rest (.block depth) atom acc
    | .blockPipe depth =>
      if c == '#' then
        if depth == 1 then tok rest .normal atom acc
        else tok rest (.block (depth - 1)) atom acc
      else if c == '|' then tok rest (.blockPipe depth) atom acc
      else tok rest (.block depth) atom acc
    | .str sacc =>
      if c == '"' then tok rest .normal [] (.str (String.ofList sacc.reverse) :: acc)
      else if c == '\\' then tok rest (.strEsc sacc) atom acc
      else tok rest (.str (c :: sacc)) atom acc
    | .strEsc sacc =>
      match c with
      | 'n' => tok rest (.str ('\n' :: sacc)) atom acc
      | 't' => tok rest (.str ('\t' :: sacc)) atom acc
      | 'r' => tok rest (.str ('\r' :: sacc)) atom acc
      | '\\' => tok rest (.str ('\\' :: sacc)) atom acc
      | '"' => tok rest (.str ('"' :: sacc)) atom acc
      | '\x00' => tok rest (.str ('\x00' :: sacc)) atom acc
      | e => tok rest (.str (e :: '\\' :: sacc)) atom acc
    | .normal =>
      if isConstituent c then tok rest .normal (c :: atom) acc
      else
        match flushAtom atom (c :: rest) acc with
        | .error e => .error e
        | .ok acc' =>
          if isSpaceChar c then tok rest .normal [] acc'
          else if c == ';' then tok rest .line [] acc'
          else if c == '#' && rest.head? == some '|' then tok rest (.block 1) [] acc'
          else if c == '(' then tok rest .normal [] (.lparen :: acc')
          else if c == ')' then tok rest .normal [] (.rparen :: acc')
          else if c == '"' then tok rest (.str []) [] acc'
          else if c == '.' && !(rest.head?.any isConstituent) then tok rest .normal [] (.dot :: acc')
          else .error s!"parse error: unexpected character {c}"

inductive Frame where
  | list : List Datum → Frame
  | dotted : List Datum → Frame

def pushDatum (d : Datum) (stack : List Frame) : List Frame :=
  match stack with
  | .list acc :: ss => .list (d :: acc) :: ss
  | other => other

def build (ts : List Token) (stack : List Frame) : Except String (Datum × List Token) :=
  match ts, stack with
  | [], [] => .error "parse error: empty input"
  | [], _ => .error "parse error: unterminated list"
  | .lparen :: rest, _ => build rest (.list [] :: stack)
  | .rparen :: rest, .list acc :: ss =>
    let d := acc.foldl (fun tail d => Datum.cons d tail) .nil
    match ss with
    | [] => .ok (d, rest)
    | _ => build rest (pushDatum d ss)
  | .rparen :: _, .dotted _ :: _ => .error "parse error: malformed dotted tail"
  | .rparen :: _, [] => .error "parse error: unmatched )"
  | .dot :: rest, .list acc :: ss => build rest (.dotted acc :: ss)
  | .dot :: _, _ => .error "parse error: misplaced dot"
  | .int i :: rest, [] => .ok (.int i, rest)
  | .sym s :: rest, [] => .ok (.sym s, rest)
  | .str s :: rest, [] => .ok (.str s, rest)
  | .int i :: rest, .list acc :: ss => build rest (.list (Datum.int i :: acc) :: ss)
  | .sym s :: rest, .list acc :: ss => build rest (.list (Datum.sym s :: acc) :: ss)
  | .str s :: rest, .list acc :: ss => build rest (.list (Datum.str s :: acc) :: ss)
  | .int i :: rest, .dotted acc :: ss =>
    match rest with
    | .rparen :: rest' =>
      let d := acc.foldl (fun tail d => Datum.cons d tail) (.int i)
      match ss with
      | [] => .ok (d, rest')
      | _ => build rest' (pushDatum d ss)
    | _ => .error "parse error: malformed dotted tail"
  | .sym s :: rest, .dotted acc :: ss =>
    match rest with
    | .rparen :: rest' =>
      let d := acc.foldl (fun tail d => Datum.cons d tail) (.sym s)
      match ss with
      | [] => .ok (d, rest')
      | _ => build rest' (pushDatum d ss)
    | _ => .error "parse error: malformed dotted tail"
  | .str s :: rest, .dotted acc :: ss =>
    match rest with
    | .rparen :: rest' =>
      let d := acc.foldl (fun tail d => Datum.cons d tail) (.str s)
      match ss with
      | [] => .ok (d, rest')
      | _ => build rest' (pushDatum d ss)
    | _ => .error "parse error: malformed dotted tail"

def parse (input : String) : Except String Datum :=
  match tok input.toList .normal [] [] with
  | .error e => .error e
  | .ok tokens =>
    match build tokens [] with
    | .error e => .error e
    | .ok (d, rest) =>
      match rest with
      | [] => .ok d
      | _ => .error "parse error: trailing input"

end Lamedh.Datum
