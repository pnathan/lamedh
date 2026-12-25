import Lamedh.Datum

/-!
# Reader for the Core text form

Parses the D4 text form (KERNEL.md Part II, restricted to datums): integers
(`-? digit+`, with the numeric token boundary), symbols with their ordered
productions (earmuff/keyword/general/operator, uppercased by unconditional
ASCII case folding, `NIL` read as the nil value), strings with the
`\n \t \r \\ \" \0` escapes (any other backslash-prefixed pair is kept
literally), lists and dotted pairs, `;` line comments (terminated by LF or CR,
never empty) and nested `#| |#` block comments.

The tokenizer `tok` is a single structural recursion over the input
characters; `classifyTokens` splits an atom run into tokens per the symbol
productions; `build` folds the token stream into a `Datum` with an explicit
stack of open list frames. `parse` reads exactly one datum.
-/
namespace Lamedh.Datum

inductive Token where
  | lparen | rparen | dot
  | int : Int → Token
  | sym : String → Token
  | str : String → Token

/-- KERNEL.md Part II, *Symbols*, general production: a symbol starts with a
letter, `&`, `$` or `?`. `_` and `:` never start a general symbol. -/
def isGenStart (c : Char) : Bool :=
  isLetterC c || c == '&' || c == '$' || c == '?'

/-- KERNEL.md Part II, *Symbols*, general production: the tail is
`letter | digit | - * ? ! + = < > : _`. `&` and `$` do not occur in a tail. -/
def isGenTail (c : Char) : Bool :=
  isLetterC c || isDigitC c ||
  c == '-' || c == '*' || c == '?' || c == '!' || c == '+' ||
  c == '=' || c == '<' || c == '>' || c == ':' || c == '_'

/-- KERNEL.md Part II, *Symbols*, keyword production: after the `:`, the first
character is a letter, `&` or `$` (so `:?x` is not a keyword). -/
def isKwStart (c : Char) : Bool :=
  isLetterC c || c == '&' || c == '$'

/-- KERNEL.md Part II, *Symbols*, keyword production: the tail is
`letter | digit | - * ? ! + = < > _`; unlike the general tail it excludes `:`,
so `:foo:bar` reads as `:FOO` then `:BAR`. -/
def isKwTail (c : Char) : Bool := isGenTail c && c != ':'

/-- Every character that can occur in some atom production: the union of the
general start/tail, the keyword start/tail and the operator characters. -/
def isTokenChar (c : Char) : Bool := isGenStart c || isGenTail c || isOpChar c

def digitsToNat (ds : List Char) (acc : Nat) : Nat :=
  match ds with
  | [] => acc
  | d :: rest => digitsToNat rest (acc * 10 + (d.toNat - '0'.toNat))

def boundaryOk (rest : List Char) : Bool :=
  match rest.head? with
  | none => true
  | some c => isDelimiter c

/-- KERNEL.md Part II, *Integer literals*: a `Number` is a 64-bit
two's-complement integer. -/
def inInt64Range (i : Int) : Bool :=
  decide (-(2 ^ 63 : Int) ≤ i) && decide (i < 2 ^ 63)

def isEarmuffStart (c : Char) (d : Char) : Bool :=
  (c == '*' || c == '+') && isLetterC d

def spanWhile (p : Char → Bool) : List Char → List Char × List Char
  | [] => ([], [])
  | c :: rest =>
    if p c then
      let (run, rem) := spanWhile p rest
      (c :: run, rem)
    else ([], c :: rest)

theorem spanWhile_spec (p : Char → Bool) (cs : List Char) :
    (spanWhile p cs).1 ++ (spanWhile p cs).2 = cs := by
  induction cs with
  | nil => rfl
  | cons c rest ih =>
    simp only [spanWhile]
    split
    · next _ => simp [ih]
    · rfl

/-- If `cs` starts with an earmuff (`* letter (letter|digit|-)* *`, or the
`+` spelling `+ letter (letter|digit|-)* +`), return the whole earmuff token
and the remainder. The closer is the same character as the opener: `+foo+` and
`*foo*` close, `+foo*` and `*foo+` do not (KERNEL.md Part II, *Earmuff* and
*Plus-earmuff*). -/
def scanEarmuff : List Char → Option (List Char × List Char)
  | c :: l :: rest =>
    if isEarmuffStart c l then
      match spanWhile (fun x => isLetterC x || isDigitC x || x == '-') rest with
      | (run, k :: rem') => if k == c then some ((c :: l :: run) ++ [k], rem') else none
      | _ => none
    else none
  | _ => none

/-- Keyword: `: (letter|&|$) (letter|digit|- * ? ! + = < > _)*`. -/
def scanKeyword : List Char → Option (List Char × List Char)
  | ':' :: k :: rest =>
    if isKwStart k then
      match spanWhile isKwTail rest with
      | (run, rem') => some ((':' :: k :: run), rem')
    else none
  | _ => none

/-- General: `(letter|&|$|?) (letter|digit|- * ? ! + = < > : _)*`. -/
def scanGeneral : List Char → Option (List Char × List Char)
  | c :: rest =>
    if isGenStart c then
      match spanWhile isGenTail rest with
      | (run, rem') => some (c :: run, rem')
    else none
  | [] => none

/-- Operator: a maximal run of `+ - * / = < > ! ~`. -/
def scanOp : List Char → Option (List Char × List Char)
  | c :: rest =>
    if isOpChar c then
      match spanWhile isOpChar rest with
      | (run, rem') => some (c :: run, rem')
    else none
  | [] => none

/-- The symbol productions in the reference's order (earmuff and plus-earmuff,
keyword, general, operator). -/
def scanSymbol (cs : List Char) : Option (List Char × List Char) :=
  match scanEarmuff cs with
  | some r => some r
  | none =>
    match scanKeyword cs with
    | some r => some r
    | none =>
      match scanGeneral cs with
      | some r => some r
      | none => scanOp cs

theorem scanEarmuff_spec {cs w r : List Char}
    (h : scanEarmuff cs = some (w, r)) : cs = w ++ r ∧ 0 < w.length := by
  cases cs with
  | nil => simp [scanEarmuff] at h
  | cons c cs' =>
    cases cs' with
    | nil => simp [scanEarmuff] at h
    | cons l rest =>
      simp only [scanEarmuff] at h
      split at h
      · next _ =>
        have hspec := spanWhile_spec (fun x => isLetterC x || isDigitC x || x == '-') rest
        generalize spanWhile (fun x => isLetterC x || isDigitC x || x == '-') rest = p at h hspec
        obtain ⟨run, rem⟩ := p
        cases rem with
        | nil => simp at h
        | cons k rem' =>
          simp only at h
          split at h
          · simp only [Option.some.injEq, Prod.mk.injEq] at h
            obtain ⟨hw, hr⟩ := h
            subst hw; subst hr
            simp only at hspec
            rw [← hspec]
            simp
          · simp at h
      · simp at h

theorem scanKeyword_spec {cs w r : List Char}
    (h : scanKeyword cs = some (w, r)) : cs = w ++ r ∧ 0 < w.length := by
  cases cs with
  | nil => simp [scanKeyword] at h
  | cons c cs' =>
    cases cs' with
    | nil => simp [scanKeyword] at h
    | cons k rest =>
      by_cases hc : c = ':'
      · subst hc
        simp only [scanKeyword] at h
        split at h
        · have hspec := spanWhile_spec isKwTail rest
          generalize spanWhile isKwTail rest = p at h hspec
          obtain ⟨run, rem⟩ := p
          simp only [Option.some.injEq, Prod.mk.injEq] at h
          obtain ⟨hw, hr⟩ := h
          subst hw; subst hr
          simp only at hspec
          rw [← hspec]
          simp
        · simp at h
      · simp [scanKeyword, hc] at h
        all_goals (first | contradiction | skip)

theorem scanGeneral_spec {cs w r : List Char}
    (h : scanGeneral cs = some (w, r)) : cs = w ++ r ∧ 0 < w.length := by
  cases cs with
  | nil => simp [scanGeneral] at h
  | cons c rest =>
    simp only [scanGeneral] at h
    split at h
    · have hspec := spanWhile_spec isGenTail rest
      generalize spanWhile isGenTail rest = p at h hspec
      obtain ⟨run, rem⟩ := p
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨hw, hr⟩ := h
      subst hw; subst hr
      simp only at hspec
      rw [← hspec]
      simp
    · simp at h

theorem scanOp_spec {cs w r : List Char}
    (h : scanOp cs = some (w, r)) : cs = w ++ r ∧ 0 < w.length := by
  cases cs with
  | nil => simp [scanOp] at h
  | cons c rest =>
    simp only [scanOp] at h
    split at h
    · have hspec := spanWhile_spec isOpChar rest
      generalize spanWhile isOpChar rest = p at h hspec
      obtain ⟨run, rem⟩ := p
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨hw, hr⟩ := h
      subst hw; subst hr
      simp only at hspec
      rw [← hspec]
      simp
    · simp at h

theorem scanSymbol_spec {cs w r : List Char}
    (h : scanSymbol cs = some (w, r)) : cs = w ++ r ∧ 0 < w.length := by
  unfold scanSymbol at h
  cases h1 : scanEarmuff cs with
  | some p => rw [h1] at h; cases h; exact scanEarmuff_spec h1
  | none =>
    rw [h1] at h
    cases h2 : scanKeyword cs with
    | some p => rw [h2] at h; cases h; exact scanKeyword_spec h2
    | none =>
      rw [h2] at h
      cases h3 : scanGeneral cs with
      | some p => rw [h3] at h; cases h; exact scanGeneral_spec h3
      | none => rw [h3] at h; exact scanOp_spec h

/-- Split a maximal run of token characters into tokens, following the
ordered symbol productions: `1+`/`1-`, numbers, then `scanSymbol`. A decimal
token outside the 64-bit range is a parse error: the reference reads it as a
float (KERNEL.md Part II, *Decimal*), and `Datum` has no float, so the Core
reader rejects it rather than wrapping or truncating. -/
def classifyTokens (tok : List Char) (rest : List Char) : Except String (List Token) :=
  match tok with
  | [] => .ok []
  | ['1', '+'] =>
    if boundaryOk rest then .ok [.sym "1+"]
    else .error "parse error: token 1+ is not delimited"
  | ['1', '-'] =>
    if boundaryOk rest then .ok [.sym "1-"]
    else .error "parse error: token 1- is not delimited"
  | c :: rem =>
    if isDigitC c then
      if rem.all isDigitC && boundaryOk rest then
        if inInt64Range (digitsToNat (c :: rem) 0 : Int) then
          .ok [.int (digitsToNat (c :: rem) 0 : Int)]
        else .error s!"parse error: integer {String.ofList (c :: rem)} is outside the 64-bit range"
      else .error s!"parse error: token {String.ofList (c :: rem)} is not a number"
    else if c == '-' && (rem.head?.any isDigitC) then
      if rem.all isDigitC && boundaryOk rest then
        if inInt64Range (-(digitsToNat rem 0 : Int)) then
          .ok [.int (-(digitsToNat rem 0 : Int))]
        else .error s!"parse error: integer {String.ofList (c :: rem)} is outside the 64-bit range"
      else .error s!"parse error: token {String.ofList (c :: rem)} is not a number"
    else
      match h : scanSymbol (c :: rem) with
      | none => .error s!"parse error: unexpected character {c}"
      | some (whole, rem') =>
        have hspec := scanSymbol_spec h
        have hlen : rem.length + 1 = whole.length + rem'.length := by
          have := congrArg List.length hspec.1
          simpa [List.length_append] using this
        have hpos : 0 < whole.length := hspec.2
        match rem' with
        | [] => .ok [.sym (upperString (String.ofList whole))]
        | _ =>
          match classifyTokens rem' rest with
          | .error e => .error e
          | .ok ts => .ok (.sym (upperString (String.ofList whole)) :: ts)
termination_by tok.length
decreasing_by
  all_goals
    first
    | assumption
    | (simp only [List.length_cons] at hlen ⊢; omega)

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
    match classifyTokens a rest with
    | .error e => .error e
    | .ok ts => .ok (ts.reverse ++ acc)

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
      if c == '\n' || c == '\r' then tok rest .normal atom acc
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
      | '0' => tok rest (.str ('\x00' :: sacc)) atom acc
      | e => tok rest (.str (e :: '\\' :: sacc)) atom acc
    | .normal =>
      if isTokenChar c then tok rest .normal (c :: atom) acc
      else
        match flushAtom atom (c :: rest) acc with
        | .error e => .error e
        | .ok acc' =>
          if isSpaceChar c then tok rest .normal [] acc'
          else if c == ';' then
            match rest.head? with
            | none => .error "parse error: empty line comment"
            | some e =>
              if e == '\n' || e == '\r' then .error "parse error: empty line comment"
              else tok rest .line [] acc'
          else if c == '#' then
            match rest with
            | '|' :: r => tok r (.block 1) [] acc'
            -- The marker `#ignore` (#776), as the printer writes it.
            | 'I' :: 'G' :: 'N' :: 'O' :: 'R' :: 'E' :: r =>
              if r.head?.any isTokenChar then .error s!"parse error: unexpected character {c}"
              else tok r .normal [] (.sym "#IGNORE" :: acc')
            | _ => .error s!"parse error: unexpected character {c}"
          else if c == '(' then tok rest .normal [] (.lparen :: acc')
          else if c == ')' then tok rest .normal [] (.rparen :: acc')
          else if c == '"' then tok rest (.str []) [] acc'
          else if c == '.' then tok rest .normal [] (.dot :: acc')
          else .error s!"parse error: unexpected character {c}"

inductive Frame where
  | list : List Datum → Frame
  | dotted : List Datum → Frame

def datumOfSym (s : String) : Datum :=
  if s == "NIL" then .nil else .sym s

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
    let d := acc.foldl (fun tail x => Datum.cons x tail) .nil
    match ss with
    | [] => .ok (d, rest)
    | .dotted dacc :: ss' =>
      match rest with
      | .rparen :: rest' =>
        let d' := dacc.foldl (fun tail x => Datum.cons x tail) d
        match ss' with
        | [] => .ok (d', rest')
        | _ => build rest' (pushDatum d' ss')
      | _ => .error "parse error: malformed dotted tail"
    | .list _ :: _ => build rest (pushDatum d ss)
  | .rparen :: _, .dotted _ :: _ => .error "parse error: malformed dotted tail"
  | .rparen :: _, [] => .error "parse error: unmatched )"
  | .dot :: _, .list [] :: _ => .error "parse error: misplaced dot"
  | .dot :: rest, .list acc :: ss => build rest (.dotted acc :: ss)
  | .dot :: _, _ => .error "parse error: misplaced dot"
  | .int i :: rest, [] => .ok (.int i, rest)
  | .sym s :: rest, [] => .ok (datumOfSym s, rest)
  | .str s :: rest, [] => .ok (.str s, rest)
  | .int i :: rest, .list acc :: ss => build rest (.list (Datum.int i :: acc) :: ss)
  | .sym s :: rest, .list acc :: ss => build rest (.list (datumOfSym s :: acc) :: ss)
  | .str s :: rest, .list acc :: ss => build rest (.list (Datum.str s :: acc) :: ss)
  | .int i :: rest, .dotted acc :: ss =>
    match rest with
    | .rparen :: rest' =>
      let d := acc.foldl (fun tail x => Datum.cons x tail) (.int i)
      match ss with
      | [] => .ok (d, rest')
      | _ => build rest' (pushDatum d ss)
    | _ => .error "parse error: malformed dotted tail"
  | .sym s :: rest, .dotted acc :: ss =>
    match rest with
    | .rparen :: rest' =>
      let d := acc.foldl (fun tail x => Datum.cons x tail) (datumOfSym s)
      match ss with
      | [] => .ok (d, rest')
      | _ => build rest' (pushDatum d ss)
    | _ => .error "parse error: malformed dotted tail"
  | .str s :: rest, .dotted acc :: ss =>
    match rest with
    | .rparen :: rest' =>
      let d := acc.foldl (fun tail x => Datum.cons x tail) (.str s)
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
