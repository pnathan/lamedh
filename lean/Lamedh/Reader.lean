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

def isGenConstituent (c : Char) : Bool :=
  isLetterC c || isDigitC c ||
  c == '-' || c == '*' || c == '?' || c == '!' || c == '+' ||
  c == '=' || c == '<' || c == '>' || c == ':' || c == '_' ||
  c == '&' || c == '$'

def isTokenChar (c : Char) : Bool := isGenConstituent c || c == '/' || c == '~'

def digitsToNat (ds : List Char) (acc : Nat) : Nat :=
  match ds with
  | [] => acc
  | d :: rest => digitsToNat rest (acc * 10 + (d.toNat - '0'.toNat))

def boundaryOk (rest : List Char) : Bool :=
  match rest.head? with
  | none => true
  | some c => isDelimiter c

def isEarmuffStart (c : Char) (d : Char) : Bool :=
  (c == '*' || c == '+') && isLetterC d

def spanEarmuffTail : List Char → List Char × List Char
  | [] => ([], [])
  | c :: rest =>
    if isLetterC c || isDigitC c || c == '-' then
      let (run, rem) := spanEarmuffTail rest
      (c :: run, rem)
    else ([], c :: rest)

theorem spanEarmuffTail_spec (cs : List Char) :
    (spanEarmuffTail cs).1 ++ (spanEarmuffTail cs).2 = cs := by
  induction cs with
  | nil => rfl
  | cons c rest ih =>
    simp only [spanEarmuffTail]
    split
    · next _ => simp [ih]
    · rfl

/-- If `cs` starts with an earmuff (`* letter (letter|digit|-)* *` or the `+`
spelling), return the whole earmuff token and the remainder. -/
def scanEarmuff : List Char → Option (List Char × List Char)
  | c :: l :: rest =>
    if isEarmuffStart c l then
      match spanEarmuffTail rest with
      | (run, '*' :: rem') => some ((c :: l :: run) ++ ['*'], rem')
      | _ => none
    else none
  | _ => none

theorem scanEarmuff_some_spec {cs whole rem' : List Char}
    (h : scanEarmuff cs = some (whole, rem')) : cs = whole ++ rem' ∧ 3 ≤ whole.length := by
  cases cs with
  | nil => simp [scanEarmuff] at h
  | cons c cs' =>
    cases cs' with
    | nil => simp [scanEarmuff] at h
    | cons l rest =>
      simp only [scanEarmuff] at h
      split at h
      · next _ =>
        cases hspan : spanEarmuffTail rest
        case mk run rem =>
          rw [hspan] at h
          split at h
          · next hstar =>
            simp only [Option.some.injEq, Prod.mk.injEq] at h
            rcases h with ⟨hw, hr⟩
            subst hw; subst hr
            have hspec := spanEarmuffTail_spec rest
            rw [hspan] at hspec
            simp only at hspec
            injection hstar with hrun hr'
            subst hrun; subst hr'
            constructor
            · rw [← hspec]; simp [List.append_assoc]
            · simp
          · simp at h
      · simp at h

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

theorem spanWhile_snd_lt (p : Char → Bool) (cs : List Char) (hne : (spanWhile p cs).1 != []) :
    (spanWhile p cs).2.length < cs.length := by
  have hspec := spanWhile_spec p cs
  have hlen : cs.length = (spanWhile p cs).1.length + (spanWhile p cs).2.length := by
    have h := congrArg List.length hspec
    simpa [List.length_append] using h.symm
  have hpos : 0 < (spanWhile p cs).1.length := by
    cases h : (spanWhile p cs).1 with
    | nil => simp [h] at hne
    | cons _ _ => simp
  omega

/-- Split a maximal run of token characters into tokens, following the
ordered symbol productions: `1+`/`1-`, numbers, earmuffs, operator runs,
then general-symbol runs. -/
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
        .ok [.int (digitsToNat (c :: rem) 0 : Int)]
      else .error s!"parse error: token {String.ofList (c :: rem)} is not a number"
    else if c == '-' && (rem.head?.any isDigitC) then
      if rem.all isDigitC && boundaryOk rest then
        .ok [.int (-(digitsToNat rem 0 : Int))]
      else .error s!"parse error: token {String.ofList (c :: rem)} is not a number"
    else if isEarmuffStart c (rem.head?.getD ' ') then
      match h : scanEarmuff (c :: rem) with
      | some (whole, rem') =>
        have hspec := scanEarmuff_some_spec h
        have hlen : rem.length + 1 = whole.length + rem'.length := by
          rw [← List.length_cons, hspec.1, List.length_append]
        have hpos : 3 ≤ whole.length := hspec.2
        have hc : (c :: rem).length = rem.length + 1 := rfl
        match rem' with
        | [] => .ok [.sym (upperString (String.ofList whole))]
        | _ =>
          match classifyTokens rem' rest with
          | .error e => .error e
          | .ok ts => .ok (.sym (upperString (String.ofList whole)) :: ts)
      | none =>
        if hOp : isOpChar c then
          match hsw : spanWhile isOpChar (c :: rem) with
          | (run, rem') =>
            have hlt : rem'.length < (c :: rem).length := by
              have h := spanWhile_snd_lt isOpChar (c :: rem) (by simp [spanWhile, hOp])
              rwa [hsw] at h
            match rem' with
            | [] => .ok [.sym (upperString (String.ofList run))]
            | _ =>
              match classifyTokens rem' rest with
              | .error e => .error e
              | .ok ts => .ok (.sym (upperString (String.ofList run)) :: ts)
        else if hGen : isGenConstituent c then
          match hsw : spanWhile isGenConstituent (c :: rem) with
          | (run, rem') =>
            have hlt : rem'.length < (c :: rem).length := by
              have h := spanWhile_snd_lt isGenConstituent (c :: rem) (by simp [spanWhile, hGen])
              rwa [hsw] at h
            match rem' with
            | [] => .ok [.sym (upperString (String.ofList run))]
            | _ =>
              match classifyTokens rem' rest with
              | .error e => .error e
              | .ok ts => .ok (.sym (upperString (String.ofList run)) :: ts)
        else .error s!"parse error: unexpected character {c}"
    else if hOp : isOpChar c then
      match hsw : spanWhile isOpChar (c :: rem) with
      | (run, rem') =>
        have hlt : rem'.length < (c :: rem).length := by
          have h := spanWhile_snd_lt isOpChar (c :: rem) (by simp [spanWhile, hOp])
          rwa [hsw] at h
        match rem' with
        | [] => .ok [.sym (upperString (String.ofList run))]
        | _ =>
          match classifyTokens rem' rest with
          | .error e => .error e
          | .ok ts => .ok (.sym (upperString (String.ofList run)) :: ts)
    else if hGen : isGenConstituent c then
      match hsw : spanWhile isGenConstituent (c :: rem) with
      | (run, rem') =>
        have hlt : rem'.length < (c :: rem).length := by
          have h := spanWhile_snd_lt isGenConstituent (c :: rem) (by simp [spanWhile, hGen])
          rwa [hsw] at h
        match rem' with
        | [] => .ok [.sym (upperString (String.ofList run))]
        | _ =>
          match classifyTokens rem' rest with
          | .error e => .error e
          | .ok ts => .ok (.sym (upperString (String.ofList run)) :: ts)
    else .error s!"parse error: unexpected character {c}"
termination_by tok.length
decreasing_by
  all_goals
    first
    | assumption
    | (have _h : (c :: rem).length = rem.length + 1 := rfl; omega)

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
