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

/-- The machine reaches, from `S` in `i` steps, what `runToStop` reports: its
end, or a `throw` of `hostTag`. -/
def Reached (i : Nat) (S : State) : Stop → Prop
  | .done o => steps i S = .ret o []
  | .request _ s K => ∃ v, steps i S = .ret (.ok v s) (.throwVal (.sym hostTag) :: K)

theorem Reached.step {i : Nat} {S : State} {x : Stop} (h : Reached i (step S) x) :
    Reached (i + 1) S x := by
  cases x <;> exact h

/-- So between two requests of the host, a run is the machine. -/
theorem runToStop_steps {asks : Store → Bool} : ∀ {n : Nat} {S : State} {x : Stop},
    runToStop asks n S = some x → ∃ i, Reached i S x := by
  intro n
  induction n with
  | zero => intro S x h; cases h
  | succ n ih =>
    intro S x h
    have next : ∀ {T : State}, runToStop asks n (step T) = some x → ∃ i, Reached i T x :=
      fun h => have ⟨i, hi⟩ := ih h; ⟨i + 1, hi.step⟩
    simp only [runToStop] at h
    split at h
    · cases h; exact ⟨0, rfl⟩
    · split at h
      · rename_i ht
        cases h
        simp only [Bool.and_eq_true, beq_iff_eq] at ht
        exact ⟨0, _, by rw [← ht.1]; rfl⟩
      · exact next h
    · exact next h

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
