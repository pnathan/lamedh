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

/-! ### The bound on recursion

`runToStop` is the machine with marks in the continuation (`Lamedh.Skin.Depth`).
Without them its run is one of the machine, up to the bound. -/

def isMark (f : Frame) : Bool := (markOf f).isSome

/-- `K` without its marks. -/
def unmark (K : Kont) : Kont := K.filter (!isMark ·)

def unmarked : State → State
  | .eval c K => .eval c (unmark K)
  | .ret o K => .ret o (unmark K)

def isRestore : Frame → Bool
  | .restore _ => true
  | _ => false

theorem isRestore_eq {f : Frame} (h : isRestore f = true) : ∃ R, f = .restore R := by
  cases f <;> first | exact ⟨_, rfl⟩ | cases h

/-- No mark is directly above a restore frame, so restore frames merge as they
do without marks. -/
def Tidy : Kont → Prop
  | f :: g :: K => (isMark f = true → isRestore g = false) ∧ Tidy (g :: K)
  | _ => True

def TidyState : State → Prop
  | .eval _ K | .ret _ K => Tidy K

theorem Tidy.tail {f : Frame} {K : Kont} (h : Tidy (f :: K)) : Tidy K := by
  cases K with
  | nil => trivial
  | cons => exact h.2

theorem Tidy.push {f : Frame} {K : Kont} (hf : isMark f = false) (h : Tidy K) : Tidy (f :: K) := by
  cases K with
  | nil => trivial
  | cons => exact ⟨fun g => by simp [hf] at g, h⟩

theorem Tidy.pushAll {F K : Kont} (hF : ∀ f ∈ F, isMark f = false) (h : Tidy K) : Tidy (F ++ K) := by
  induction F with
  | nil => exact h
  | cons f F ih =>
    exact .push (hF f (by simp)) (ih fun g hg => hF g (by simp [hg]))

/-- What a step does with the continuation: it uses it as it is, puts frames
on it that are no marks, or puts a restore frame on it. -/
inductive Shape : (Kont → State) → Prop
  | ret (o : Outcome) : Shape fun K => .ret o K
  | run (c : Config) (F : Kont) (hF : ∀ f ∈ F, isMark f = false) : Shape fun K => .eval c (F ++ K)
  | bind (c : Config) (R : List Save) : Shape fun K => .eval c (pushRestore R K)

/-- Whether the top of `K` is a restore frame. -/
def restoring : Kont → Bool
  | f :: _ => isRestore f
  | [] => false

theorem base_of {K : Kont} (h : restoring K = false) : Kont.top K = [] ∧ Kont.base K = K := by
  cases K with
  | nil => exact ⟨rfl, rfl⟩
  | cons f K => cases f <;> first | exact ⟨rfl, rfl⟩ | cases h

theorem Tidy.unmark_top : ∀ {K : Kont}, Tidy K → restoring K = false → restoring (unmark K) = false
  | [], _, _ => rfl
  | f :: K, h, hf => by
    by_cases m : isMark f = true
    · have e : unmark (f :: K) = unmark K := by simp [unmark, m]
      rw [e]
      refine Tidy.unmark_top h.tail ?_
      cases K with
      | nil => rfl
      | cons => exact h.1 m
    · have e : unmark (f :: K) = f :: unmark K := by simp [unmark, m]
      rw [e]; exact hf

theorem Tidy.under {R : List Save} {K : Kont} (h : Tidy K) : Tidy (.restore R :: K) :=
  h.push rfl

theorem unmark_restore {R : List Save} {K : Kont} (h : Tidy K) :
    unmark (pushRestore R K) = pushRestore R (unmark K) ∧ Tidy (pushRestore R K) := by
  unfold pushRestore
  split
  · exact ⟨rfl, h⟩
  · by_cases hr : restoring K = true
    · cases K with
      | nil => cases hr
      | cons f K =>
        obtain ⟨R', rfl⟩ := isRestore_eq hr
        exact ⟨rfl, h.tail.under⟩
    · have hr : restoring K = false := by simpa using hr
      have b := base_of hr
      have b' := base_of (h.unmark_top hr)
      rw [b.1, b.2, b'.1, b'.2]
      exact ⟨rfl, h.under⟩

theorem Shape.unmarked {g : Kont → State} (hg : Shape g) {K : Kont} (h : Tidy K) :
    unmarked (g K) = g (unmark K) ∧ TidyState (g K) := by
  cases hg with
  | ret o => exact ⟨rfl, h⟩
  | run c F hF =>
    refine ⟨?_, h.pushAll hF⟩
    have : F.filter (!isMark ·) = F := List.filter_eq_self.2 fun f hf => by simp [hF f hf]
    simp [LamedhTest.Skin.unmarked, unmark, this]
  | bind c R =>
    have := unmark_restore (R := R) h
    exact ⟨congrArg _ this.1, this.2⟩

theorem Shape.eval (c : Config) : Shape (.eval c) := .run c [] (by simp)

theorem Shape.eval1 (c : Config) (f : Frame) (h : isMark f = false) :
    Shape fun K => .eval c (f :: K) := .run c [f] (by simpa using h)

theorem Shape.primStep (ρ p vs s) : Shape (primStep ρ p vs s) := by
  unfold Lamedh.primStep
  split
  · unfold evalKont
    split
    · exact .eval _
    · exact .eval1 _ _ rfl
  · exact .ret _

theorem Shape.applyStep (ρ fv vs s) : Shape (applyStep ρ fv vs s) := by
  unfold Lamedh.applyStep
  split
  · exact .eval _
  · unfold plainStep
    split
    · split
      · exact .eval _
      · exact .ret _
    · split
      · exact .primStep ..
      · exact .ret _

theorem Shape.argsRun (k : ArgsThen) (ρ vs s) : Shape (k.run ρ vs s) := by
  unfold ArgsThen.run
  split
  · exact .eval _
  · exact .bind _ _
  · exact .primStep ..
  · exact .applyStep ..
  · split
    · exact .eval _
    · exact .ret _

theorem Shape.argsStep (k ρ vs ts s) : Shape (argsStep k ρ vs ts s) := by
  unfold Lamedh.argsStep
  split
  · exact .argsRun ..
  · exact .eval1 _ _ rfl

theorem Shape.seqStep (ρ ts s) : Shape (seqStep ρ ts s) := by
  unfold Lamedh.seqStep
  split
  · exact .ret _
  · exact .eval _
  · rename_i t ts h
    refine .eval1 _ _ ?_
    cases ts with
    | nil => exact absurd rfl h
    | cons => rfl

theorem Shape.initsStep (f j bs body s) : Shape (initsStep f j bs body s) := by
  unfold Lamedh.initsStep
  split
  · exact .eval _
  · exact .eval1 _ _ rfl

theorem Shape.dispatchStep (ρ fv ops s) : Shape (dispatchStep ρ fv ops s) := by
  unfold Lamedh.dispatchStep
  split
  · exact .eval _
  · split
    · split
      · exact .applyStep ..
      · exact .argsStep ..
    · exact .ret _

theorem Shape.evalStep (c : Config) : Shape (evalStep c) := by
  unfold Lamedh.evalStep
  dsimp only
  repeat' split
  all_goals first
    | exact .ret _ | exact .eval _ | exact .eval1 _ _ rfl | exact .argsStep .. | exact .seqStep ..
    | exact .initsStep ..

theorem Shape.resume (f : Frame) (hf : isMark f = false) (o : Outcome) : Shape (f.resume o) := by
  unfold Frame.resume
  repeat' split
  all_goals first
    | exact .ret _ | exact .eval _ | exact .eval1 _ _ rfl | exact .argsStep .. | exact .seqStep ..
    | exact .initsStep .. | exact .applyStep .. | exact .dispatchStep ..

/-- A step with marks is the step without them, but where a mark is on top. -/
theorem step_unmarked {S : State} (h : TidyState S)
    (top : ∀ o f K, S = .ret o (f :: K) → isMark f = false) :
    unmarked (step S) = step (unmarked S) ∧ TidyState (step S) := by
  match S with
  | .eval c K => exact (Shape.evalStep c).unmarked h
  | .ret o [] => exact ⟨rfl, h⟩
  | .ret o (f :: K) =>
    have hf := top o f K rfl
    have e : unmark (f :: K) = f :: unmark K := by simp [unmark, hf]
    have g := (Shape.resume f hf o).unmarked (K := K) h.tail
    refine ⟨?_, g.2⟩
    show unmarked (f.resume o K) = step (.ret o (unmark (f :: K)))
    rw [e]
    exact g.1

theorem isMark_mark (b : Bool) : isMark (mark b) = true := by cases b <;> rfl

theorem pushMark_some {b : Bool} {d d' : Depth} {K K' : Kont} (hr : restoring K = false)
    (h : Tidy K) (e : pushMark b d K = some (d', K')) : unmark K' = unmark K ∧ Tidy K' := by
  have put : ∀ {m}, pushMark.put b m d K = some (d', K') → unmark K' = unmark K ∧ Tidy K' := by
    intro m e
    unfold pushMark.put at e
    split at e
    · cases e
      refine ⟨by simp [unmark, isMark_mark], ?_⟩
      cases K with
      | nil => trivial
      | cons => exact ⟨fun _ => hr, h⟩
    · cases e
  unfold pushMark at e
  dsimp only at e
  split at e
  · exact put e
  · split at e
    · cases e; exact ⟨rfl, h⟩
    · rename_i f K₀ _ hf
      split at e
      · split at e
        · cases e
          have hf : isMark f = true := by simp [isMark, hf]
          refine ⟨by simp [unmark, hf, isMark_mark], ?_⟩
          cases K₀ with
          | nil => trivial
          | cons => exact ⟨fun _ => h.1 hf, h.2⟩
        · cases e
      · cases e; exact ⟨rfl, h⟩
    · exact put e

theorem markCall_some {b : Bool} {d d' : Depth} : ∀ {K K' : Kont}, Tidy K →
    markCall b d K = some (d', K') → unmark K' = unmark K ∧ Tidy K' := by
  intro K
  induction K with
  | nil => intro K' h e; exact pushMark_some rfl h e
  | cons f K ih =>
    intro K' h e
    by_cases hr : isRestore f = true
    · obtain ⟨R, rfl⟩ := isRestore_eq hr
      simp only [markCall, Option.map_eq_some_iff] at e
      obtain ⟨⟨d₁, K₁⟩, e₁, e₂⟩ := e
      cases e₂
      have g := ih h.tail e₁
      exact ⟨congrArg (Frame.restore R :: ·) g.1, g.2.under⟩
    · have hr : isRestore f = false := by simpa using hr
      have e' : markCall b d (f :: K) = pushMark b d (f :: K) := by
        cases f <;> first | rfl | cases hr
      exact pushMark_some hr h (e' ▸ e)

/-- There is no room for a call only at one of the two limits. -/
theorem markCall_none {b : Bool} {d : Depth} : ∀ {K : Kont}, markCall b d K = none →
    callLimit ≤ d.calls ∨ totalLimit ≤ d.total := by
  have hp : ∀ {K}, pushMark b d K = none → callLimit ≤ d.calls ∨ totalLimit ≤ d.total := by
    intro K e
    have put : ∀ {m}, m ≤ d.calls + 1 → pushMark.put b m d K = none →
        callLimit ≤ d.calls ∨ totalLimit ≤ d.total := by
      intro m hm e
      unfold pushMark.put at e
      split at e
      · cases e
      · rename_i h
        simp only [Bool.and_eq_true, decide_eq_true_eq] at h
        omega
    have more : (if b = true then d.calls + 1 else d.calls) ≤ d.calls + 1 := by split <;> omega
    unfold pushMark at e
    dsimp only at e
    split at e
    · exact put more e
    · split at e
      · cases e
      · split at e
        · split at e
          · cases e
          · rename_i h; exact .inl (Nat.le_of_not_lt h)
        · cases e
      · exact put more e
  intro K
  induction K with
  | nil => exact hp
  | cons f K ih =>
    intro e
    by_cases hr : isRestore f = true
    · obtain ⟨R, rfl⟩ := isRestore_eq hr
      exact ih (by simpa only [markCall, Option.map_eq_none_iff] using e)
    · have hr : isRestore f = false := by simpa using hr
      have e' : markCall b d (f :: K) = pushMark b d (f :: K) := by
        cases f <;> first | rfl | cases hr
      exact hp (e' ▸ e)

/-- The machine reaches, from `S` in `i` steps, what `runToStop` reports: its
end, or a `throw` of `hostTag`. -/
def Reached (i : Nat) (S : State) : Stop → Prop
  | .done o => steps i S = .ret o []
  | .request _ _ s K =>
    Tidy K ∧ ∃ v, steps i S = .ret (.ok v s) (.throwVal (.sym hostTag) :: unmark K)

/-- The machine reaches, from `S` in `i` steps, a call with no room left. -/
def Exceeded (i : Nat) (S : State) : Prop :=
  ∃ (c : Config) (b : Bool) (d : Depth) (K : Kont), steps i S = .eval c (unmark K) ∧
    markCall b d K = none

/-- So between two requests of the host, a run is the machine without a bound,
unless that comes to a call for which there is no room. -/
theorem runToStop_steps {asks : Store → Bool} : ∀ {n : Nat} {d : Depth} {S : State} {x : Stop},
    TidyState S → runToStop asks n d S = some x →
    ∃ i, Reached i (unmarked S) x ∨ Exceeded i (unmarked S) := by
  intro n
  induction n with
  | zero => intro d S x _ h; cases h
  | succ n ih =>
    intro d S x hS h
    have next : ∀ {i T}, Reached i (step T) x ∨ Exceeded i (step T) →
        Reached (i + 1) T x ∨ Exceeded (i + 1) T := by
      intro i T h
      cases x <;> exact h
    unfold runToStop at h
    split at h
    · cases h; exact ⟨0, .inl rfl⟩
    · rename_i o f K
      split at h
      · rename_i b hf
        have hf : isMark f = true := by simp [isMark, hf]
        have e : unmarked (.ret o (f :: K)) = unmarked (.ret o K) := by simp [unmarked, unmark, hf]
        rw [e]
        exact ih (S := .ret o K) hS.tail h
      · rename_i hf
        have hf : isMark f = false := by simp [isMark, hf]
        split at h
        · rename_i s hr
          cases h
          unfold runToStop.requested at hr
          split at hr
          · split at hr
            · rename_i ht
              cases hr
              simp only [Bool.and_eq_true, beq_iff_eq] at ht
              exact ⟨0, .inl ⟨hS.tail, _, by rw [← ht.1]; rfl⟩⟩
            · cases hr
          · cases hr
        · have g := step_unmarked hS (by intro _ _ _ e; cases e; exact hf)
          dsimp only at h
          generalize step (.ret o (f :: K)) = T at g h
          unfold enter at h
          split at h
          · rename_i ρ c K₁ _
            split at h
            · have ⟨i, hi⟩ := ih g.2 h
              exact ⟨i + 1, next (g.1 ▸ hi)⟩
            · split at h
              · rename_i d₁ K₂ hm
                have m := markCall_some g.2 hm
                have ⟨i, hi⟩ := ih (S := .eval c K₂) m.2 h
                have e : unmarked (.eval c K₂) = unmarked (.eval c K₁) := congrArg (State.eval c) m.1
                exact ⟨i + 1, next (g.1 ▸ e ▸ hi)⟩
              · rename_i hm
                exact ⟨1, .inr ⟨c, _, d, K₁, g.1.symm, hm⟩⟩
          · have ⟨i, hi⟩ := ih g.2 h
            exact ⟨i + 1, next (g.1 ▸ hi)⟩
    · rename_i c K
      have g := step_unmarked hS (by intro _ _ _ e; cases e)
      have ⟨i, hi⟩ := ih g.2 h
      exact ⟨i + 1, next (g.1 ▸ hi)⟩

/-- `(def f (lambda (n) (if (eq n 0) 0 BODY)))`, a function of the program or,
without `counts`, one of the Skin, called with `n`. -/
def recursion (counts : Bool) (body : Term) (n : Int) : Option Bool :=
  let test : Term := .ite (.prim "EQ" [.var (.lex 0 0), .lit (.int 0)]) (.lit (.int 0)) body
  let f : Term := .lambda ["N"] none (if counts then withSource (.sym "OPS") test else test)
  let t := Term.letrec [("F", f)] (.app (.var (.lex 0 0)) [.lit (.int n)])
  match runToStop (fun _ => false) 100000000 {} (startTop t) with
  | some (.done (.ok _ _)) => some true
  | some (.done (.err c s)) =>
    match c with
    | .loc l => match s.cells l with
      | some (.condition _ _ .resource) => some false
      | _ => none
    | _ => none
  | _ => none

/-- `(f (- n 1))`. -/
def recur : Term := .app (.var (.lex 1 0)) [.prim "-" [.var (.lex 0 0), .lit (.int 1)]]

-- `f` of 49999 is 50,000 calls.
#guard recursion true (.prim "+" [.lit (.int 1), recur]) 49999 == some true
#guard recursion true (.prim "+" [.lit (.int 1), recur]) 50000 == some false
#guard recursion true (.prim "+" [.lit (.int 1), recur]) (-1) == some false
#guard recursion true recur 60000 == some true
#guard recursion false (.prim "+" [.lit (.int 1), recur]) 60000 == some true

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
