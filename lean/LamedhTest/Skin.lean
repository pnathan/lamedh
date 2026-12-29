import Lamedh.Skin.Run
import LamedhTest.CEKTail

/-! The surface reader and the form runner (#1018). -/
namespace LamedhTest.Skin

open Lamedh Lamedh.Skin

/-- What the machine loop returns, the machine reaches. -/
theorem runState_steps : ∀ {n : Nat} {S : State} {r : Outcome},
    runState n S = some r → ∃ i, steps i S = .ret r [] := by
  intro n
  induction n with
  | zero => intro S r h; cases h
  | succ n ih =>
    intro S r h
    simp only [runState] at h
    split at h
    · cases h; exact ⟨0, rfl⟩
    · obtain ⟨i, hi⟩ := ih h
      exact ⟨i + 1, hi⟩

/-- An outcome of `runForm` is the outcome of `eval` at some bound. -/
theorem runForm_sound {n : Nat} {s : Store} {ρ : Env} {d : Datum.Datum} {r : Outcome}
    (hs : s.Closed) (hρ : s.IsEnv ρ) (h : runForm n s ρ d = some r) :
    ∃ i, let c := formConfig s ρ d
      eval i c.store c.env c.term = r := by
  obtain ⟨i, hi⟩ := runState_steps h
  have g := CEK.quoteDatum_good d hs
  exact ⟨i, CEK.machineSound i _ _ _ _ ⟨g.1, g.2.isEnv hρ⟩ hi⟩

/-! ## The reader

Each comment gives the form the reference prints. -/

def shown (src : String) : String :=
  match readAll src with
  | .ok ds => String.intercalate " " (ds.map Datum.printDatum)
  | .error e => e

#guard shown "'a `(b ,c ,@d) #'e" ==
  "(QUOTE A) (QUASIQUOTE (B (UNQUOTE C) (UNQUOTE-SPLICING D))) (FUNCTION E)"
#guard shown "(quote (a . b))" == "(QUOTE (A . B))"
#guard shown "(a.b)" == "(A . B)"
#guard shown "(a . 'b)" == "(A QUOTE B)"
#guard shown "''a" == "(QUOTE (QUOTE A))"
#guard shown "nil (nil) t" == "NIL (NIL) T"
#guard shown "#xFF #b101 #o17 #x-1f" == "255 5 15 -31"
#guard shown "17Q -17q 0FFh 1FH ch" == "15 -15 255 31 CH"
#guard shown "18Q" == "parse error: malformed radix literal"
#guard shown "1+ 1- -5 - (-)" == "1+ 1- -5 - (-)"
#guard shown "+5" == "+ 5"
#guard shown "\"a\\n\\q\"" == "\"a\\n\\\\q\""
#guard shown "; c\n#| a #| b |# |# 7 ;; d" == "7"
#guard shown "#!/usr/bin/env lamedh\n7" == "7"
#guard shown "1.5 -2e3 9223372036854775808" ==
  "1.5 -2000.0 9223372036854776000.0"
#guard shown "'a' '\\n' #\\Space #\\( " ==
  "'a' '\\n' ' ' '('"
#guard shown "#(1 (2)) #()" == "#(1 (2)) #()"
#guard shown "#S(p 1 \"x\") #s(p)" == "#S(P 1 \"x\") #S(P)"
#guard shown "#S(1)" == "parse error: #S needs a record name"
#guard shown "#(1 . 2)" == "parse error: misplaced dot"
#guard shown "1. 5" == "parse error: token 1. is not a number"
#guard shown "(a" == "parse error: unexpected end of input"
#guard shown ")" == "parse error: unmatched )"
#guard shown "(. 5)" == "parse error: misplaced dot"
#guard shown "(a . b c)" == "parse error: malformed dotted tail"
#guard shown "(quote)" == "(QUOTE)"
#guard shown "(')" == "parse error: a quote has no operand"
#guard shown "(1-5)" == "parse error: token 1-5 is not a number"

end LamedhTest.Skin
