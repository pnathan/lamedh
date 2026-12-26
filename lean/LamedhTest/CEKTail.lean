import LamedhTest.CEKSim

/-!
# Proofs of the machine's theorems (#925)

`Lamedh.Spec.MachineComplete`, `MachineSound` and `MachineTop` are read off
the simulation (`sim`) at the empty continuation. `Lamedh.Spec.TailChainBounded`
is an induction on the chain. Its invariant: the continuation is the first
one with some saves `F` added to the restore frame on top, where the cells of
`F` are distinct, are among those the chain may bind, and have contents in
the current store. Distinct cells make `F` no longer than `D`, however long
the chain is.
-/
namespace LamedhTest.CEK

open Lamedh

/-! ## The machine and `eval` -/

theorem Unfinished.not_final {n : Nat} {S : State} (h : Unfinished n S) {r}
    (hr : steps n S = .ret r []) : False := h r hr

/-- A machine that finishes has one outcome. -/
theorem final_unique {S : State} {i j : Nat} {r r' : Outcome}
    (h₁ : steps i S = .ret r []) (h₂ : steps j S = .ret r' []) : r = r' := by
  have e₁ := steps_add i j S
  have e₂ := steps_add j i S
  rw [h₁, steps_final] at e₁
  rw [h₂, steps_final, Nat.add_comm, e₁] at e₂
  cases e₂; rfl

theorem settle_empty (r : Outcome) : settle r [] = .ret r [] := by
  simp only [settle, Kont.top, Kont.base, mapStore_nil]

theorem machineComplete : Spec.MachineComplete := by
  intro n s ρ e r h he hr
  have hs := sim n s ρ e [] h.1 h.2
  rw [he] at hs
  have R := (hs.done hr).2
  rw [settle_empty] at R; exact R

theorem machineSound : Spec.MachineSound := by
  intro i s ρ e r h hi
  have hs := sim i s ρ e [] h.1 h.2
  by_cases ho : eval i s ρ e = .outOfFuel
  · exact (hs.out ho r hi).elim
  · obtain ⟨j, hj⟩ := (hs.done ho).2
    rw [settle_empty] at hj
    exact final_unique hj hi

/-! ### Loading keeps a store closed -/

mutual
  theorem allocLits_good : ∀ (t : Term) {s : Store}, s.Closed → Good s (Term.allocLits s t).1
    | .var _, _, h => .refl h
    | .lit _, _, h => .refl h
    | .quote d, _, h => quoteDatum_good d h
    | .lambda _ _ b, _, h => allocLits_good b h
    | .vau _ _ b, _, h => allocLits_good b h
    | .app f as, _, h =>
      have h₁ := allocLits_good f h
      h₁.trans (allocLitsList_good as h₁.1)
    | .opapp f ds, _, h =>
      have h₁ := allocLits_good f h
      h₁.trans (quoteDatum_good (datumOfList ds) h₁.1)
    | .dispatch f ds, _, h =>
      have h₁ := allocLits_good f h
      h₁.trans (quoteDatum_good (datumOfList ds) h₁.1)
    | .ite c a b, _, h =>
      have h₁ := allocLits_good c h
      have h₂ := h₁.trans (allocLits_good a h₁.1)
      h₂.trans (allocLits_good b h₂.1)
    | .let_ bs b, _, h =>
      have h₁ := allocLitsPairs_good bs h
      h₁.trans (allocLits_good b h₁.1)
    | .letrec bs b, _, h =>
      have h₁ := allocLitsPairs_good bs h
      h₁.trans (allocLits_good b h₁.1)
    | .dynbind bs b, _, h =>
      have h₁ := allocLitsPairs_good bs h
      h₁.trans (allocLits_good b h₁.1)
    | .set _ e, _, h => allocLits_good e h
    | .seq ts, _, h => allocLitsList_good ts h
    | .prim _ as, _, h => allocLitsList_good as h
    | .catch a b, _, h =>
      have h₁ := allocLits_good a h
      h₁.trans (allocLits_good b h₁.1)
    | .throw a b, _, h =>
      have h₁ := allocLits_good a h
      h₁.trans (allocLits_good b h₁.1)
    | .unwindProtect a b, _, h =>
      have h₁ := allocLits_good a h
      h₁.trans (allocLits_good b h₁.1)
    | .orElse a b, _, h =>
      have h₁ := allocLits_good a h
      h₁.trans (allocLits_good b h₁.1)
    | .handle b cs, _, h =>
      have h₁ := allocLits_good b h
      h₁.trans (allocLitsClauses_good cs h₁.1)
    | .fence _ b, _, h => allocLits_good b h
    | .dispatchV _ f _, _, h => allocLits_good f h
    | .step a, _, h => allocLits_good a h
    | .withFuel a b, _, h =>
      have h₁ := allocLits_good a h
      h₁.trans (allocLits_good b h₁.1)
    | .opappV f _, _, h => allocLits_good f h
  termination_by structural t => t

  theorem allocLitsList_good : ∀ (ts : List Term) {s : Store}, s.Closed →
      Good s (Term.allocLitsList s ts).1
    | [], _, h => .refl h
    | t :: ts, _, h =>
      have h₁ := allocLits_good t h
      h₁.trans (allocLitsList_good ts h₁.1)
  termination_by structural ts => ts

  theorem allocLitsPairs_good : ∀ (bs : List (String × Term)) {s : Store}, s.Closed →
      Good s (Term.allocLitsPairs s bs).1
    | [], _, h => .refl h
    | (_, t) :: bs, _, h =>
      have h₁ := allocLits_good t h
      h₁.trans (allocLitsPairs_good bs h₁.1)
  termination_by structural bs => bs

  theorem allocLitsClauses_good : ∀ (cs : List (String × String × Term)) {s : Store}, s.Closed →
      Good s (Term.allocLitsClauses s cs).1
    | [], _, h => .refl h
    | (_, _, t) :: cs, _, h =>
      have h₁ := allocLits_good t h
      h₁.trans (allocLitsClauses_good cs h₁.1)
  termination_by structural cs => cs
end

theorem empty_closed : Store.empty.Closed :=
  ⟨fun _ _ => rfl, fun _ _ _ _ h => (nomatch h), fun _ _ _ _ _ h => (nomatch h),
    fun _ _ _ _ _ h => (nomatch h)⟩

/-- A loaded program is a configuration a run can start from. -/
theorem top_ok (t : Term) :
    Config.Ok ⟨(t.allocLits World.init.1).2, World.init.2, (t.allocLits World.init.1).1⟩ := by
  obtain ⟨g, he⟩ := makeRoot_good empty_closed none
  have g₁ := allocLits_good t (s := World.init.1) g.1
  exact ⟨g₁.1, g₁.2.isEnv he⟩

theorem machineTop : Spec.MachineTop := by
  intro t r hr
  constructor
  · rintro ⟨n, hn⟩
    exact machineComplete n _ _ _ r (top_ok t) hn hr
  · rintro ⟨i, hi⟩
    exact ⟨i, machineSound i _ _ _ r (top_ok t) hi⟩

/-! ## Evaluated subterms, as runs -/

theorem value_of {n s ρ t v s₁} (h : Store.Closed s) (hρ : s.IsEnv ρ)
    (he : eval n s ρ t = .ok v s₁) :
    Good s s₁ ∧ ∀ f K, Plain f → Reach (.eval ⟨t, ρ, s⟩ (f :: K)) (f.resume (.ok v s₁) K) := by
  have hs := fun f K => sim n s ρ t (f :: K) h hρ
  rw [he] at hs
  exact ⟨((hs .pass []).value trivial).1, fun f K hf => ((hs f K).value hf).2⟩

theorem args_of {n s ρ ts vs s₁} (h : Store.Closed s) (hρ : s.IsEnv ρ)
    (he : evalArgs (fun s t => eval n s ρ t) s ts = .ok vs s₁) :
    Good s s₁ ∧ ∀ k K, Reach (argsStep k ρ [] ts s K) (k.run ρ vs s₁ K) := by
  have key : ∀ k K, Good s s₁ ∧ Reach (argsStep k ρ [] ts s K) (k.run ρ vs s₁ K) := by
    intro k K
    rcases args_cases (sim n) k ρ K ts [] h hρ with ⟨vs', s', he', g, R⟩ | ⟨o, he', _⟩
    · rw [he] at he'; cases he'; exact ⟨g, R⟩
    · rw [he] at he'; cases he'
  exact ⟨(key (.app .nil) []).1, fun k K => (key k K).2⟩

theorem inits_of {n s f bs vs s₁} (h : Store.Closed s) (hf : s.IsEnv f)
    (he : evalInits (fun s t => eval n s f t) f 0 s bs = .ok vs s₁) :
    Good s s₁ ∧ ∀ body K, Reach (initsStep f 0 bs body s K) (.eval ⟨body, f, s₁⟩ K) := by
  have key : ∀ body K, Good s s₁ ∧
      Reach (initsStep f 0 bs body s K) (.eval ⟨body, f, s₁⟩ K) := by
    intro body K
    rcases inits_cases (sim n) f body K bs 0 h hf with ⟨vs', s', he', g, R⟩ | ⟨o, he', _⟩
    · rw [he] at he'; cases he'; exact ⟨g, R⟩
    · rw [he] at he'; cases he'
  exact ⟨(key (.seq []) []).1, fun body K => (key body K).2⟩

/-! ## One link of a chain -/

/-- `a` comes to `b` under any continuation, which gains at most the saves
`E` of cells in `D`. -/
def Enters (D : List (Env × String)) (a b : Config) : Prop :=
  Good a.store b.store ∧ b.Ok ∧ ∃ E,
    (∀ K, Reach (.eval a K) (.eval b (pushRestore E K))) ∧
    (∀ e ∈ E, e.cell ∈ D ∧ Pres b.store e.cell ∧ (e.old = none → ¬ Pres a.store e.cell)) ∧
    Later E

theorem Enters.same {D a b} (g : Good a.store b.store) (h : b.Ok)
    (R : ∀ K, Reach (.eval a K) (.eval b K)) : Enters D a b :=
  ⟨g, h, [], R, fun _ he => (nomatch he), trivial⟩

theorem dynInstall_names (ρ : Env) (bs : List (String × Value)) : ∀ (s : Store) {p},
    p ∈ (dynInstall ρ s bs).1 → p.1 ∈ bs.map Prod.fst := by
  induction bs with
  | nil => intro s p hp; simp [dynInstall] at hp
  | cons b bs ih =>
    obtain ⟨x, v⟩ := b
    intro s p hp
    simp only [dynInstall, List.mem_cons] at hp
    rcases hp with rfl | hp
    · exact List.mem_cons_self
    · exact List.mem_cons_of_mem _ (ih _ hp)

theorem into_enters {D a b} (hi : TailInto D a b) (ha : a.Ok) : Enters D a b := by
  cases hi with
  | iteThen he hv =>
    rename_i v
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    refine .same g ⟨g.1, g.2.isEnv ha.2⟩ fun K => (Reach.step _).trans ((R (.ite ..) K trivial).trans ?_)
    cases v <;> first | exact absurd rfl hv | exact .refl _
  | iteElse he =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    exact .same g ⟨g.1, g.2.isEnv ha.2⟩ fun K => (Reach.step _).trans (R (.ite ..) K trivial)
  | orElse he =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    exact .same g ⟨g.1, g.2.isEnv ha.2⟩ fun K => (Reach.step _).trans (R (.orElse ..) K trivial)
  | step hc =>
    rename_i s s₁ ρ t
    have g : Good s s₁ := by
      have : s₁ = (s.charge 1).1 := by rw [hc]
      subst this; exact charge_good ha.1 1
    refine .same g ⟨g.1, g.2.isEnv ha.2⟩ fun K => ?_
    have : step (.eval ⟨.step t, ρ, s⟩ K) = .eval ⟨t, ρ, s₁⟩ K := by
      simp only [step, evalStep, hc]
    rw [← this]; exact .step _
  | seq he =>
    rename_i t _
    have key := fun K => seq_last (sim _) _ K t _ ha.1 ha.2 he
    have g := (key []).1
    exact .same g ⟨g.1, g.2.isEnv ha.2⟩ fun K => (Reach.step _).trans (key K).2
  | let_ he =>
    obtain ⟨g, R⟩ := args_of ha.1 ha.2 he
    obtain ⟨g', hc⟩ := frame_ok g.1 (g.2.isEnv ha.2) _ _
    exact .same (g.trans g') hc fun K => (Reach.step _).trans (R (.let_ ..) K)
  | letrec hl he =>
    rename_i n s s₁ s₂ f ρ bs body vs
    obtain ⟨g, hc⟩ := frame_ok ha.1 ha.2 (bs.map (fun b => (b.1, Value.nil))) body
    simp only at g hc
    rw [hl] at g hc
    obtain ⟨g', R⟩ := inits_of hc.1 hc.2 he
    refine .same (g.trans g') ⟨g'.1, g'.2.isEnv hc.2⟩ fun K => (Reach.step _).trans ?_
    have : step (.eval ⟨.letrec bs body, ρ, s⟩ K) = initsStep f 0 bs body s₁ K := by
      simp only [step, evalStep, hl]
    rw [this]; exact R body K
  | dynbind he hD =>
    rename_i n s s₁ ρ bs body vs
    obtain ⟨g, R⟩ := args_of ha.1 ha.2 he
    have hρ := g.2.isEnv ha.2
    obtain ⟨r, hr, _⟩ := rootOf_env g.1 hρ
    obtain ⟨g', hp, hn, hL⟩ := dynInstall_spec ((bs.map Prod.fst).zip vs) g.1 hρ hr
    refine ⟨g.trans g', ⟨g'.1, g'.2.isEnv hρ⟩, _,
      fun K => (Reach.step _).trans (R (.dynbind ..) K), ?_, ?_⟩
    · simp only [savesOf, hr]
      intro e he
      refine ⟨?_, hp e he, fun ho hs => hn e he ho (g.2.pres hs)⟩
      obtain ⟨p, hm, rfl⟩ := List.mem_map.1 he
      obtain ⟨q, hq, hqp⟩ := List.mem_map.1 (dynInstall_names ρ _ _ hm)
      obtain ⟨b, hb, hbq⟩ := List.mem_map.1 (List.of_mem_zip hq).1
      have := hD r hr b hb
      rw [hbq, hqp] at this; exact this
    · simp only [savesOf, hr]; exact hL

/-- The links of a chain inside a term go to a tail subterm only. -/
theorem into_tailSub {D a b} (h : TailInto D a b) : TailSub b.term a.term := by
  cases h <;> constructor

theorem quote_of {s s₁ : Store} {d ops} (h : s.Closed) (hd : quoteDatum s d = (ops, s₁)) :
    Good s s₁ := by
  have g := quoteDatum_good d h
  rw [hd] at g; exact g

theorem values_ok {s : Store} (h : s.Closed) {fv q} (hq : operativeOf s fv = some q) (ρ vs) :
    Good s (enterOperative (allocList s vs).2 ρ q (allocList s vs).1).store ∧
      (enterOperative (allocList s vs).2 ρ q (allocList s vs).1).Ok := by
  have g₀ := allocList_good vs h
  obtain ⟨g, hc⟩ := enterOperative_ok h g₀ hq ρ (allocList s vs).1
  exact ⟨g₀.trans g, hc⟩

theorem enterApply_ok {s : Store} (h : s.Closed) {ρ fv vs b} (hρ : s.IsEnv ρ)
    (he : enterApply s ρ fv vs = some b) : Good s b.store ∧ b.Ok := by
  unfold enterApply at he
  cases hq : valuesOperative s fv with
  | some q =>
    simp only [hq] at he
    cases he
    obtain ⟨w, hw⟩ := valuesOperative_some hq
    exact values_ok h hw ρ vs
  | none =>
    simp only [hq] at he
    unfold enterPlain at he
    split at he
    · rename_i hb
      cases he
      obtain ⟨g, hc, _⟩ := enterClosure_ok h hb
      exact ⟨g, hc⟩
    · split at he
      · split at he
        · obtain ⟨_, h₂, h₃⟩ := applyPrim_eval h hρ he noEval
          exact ⟨by rw [h₂]; exact .refl h, h₃⟩
        · cases he
      · cases he

theorem enterDispatched_ok {s s' : Store} (h : s'.Closed) {ρ fv vs b} (hρ : s'.IsEnv ρ)
    (he : enterDispatched s s' ρ fv vs = some b) : Good s' b.store ∧ b.Ok := by
  unfold enterDispatched at he
  cases hw : wrappedOf s fv with
  | some q =>
    simp only [hw, Option.map_eq_some_iff] at he
    obtain ⟨p, hp, rfl⟩ := he
    exact values_ok h hp ρ vs
  | none => simp only [hw] at he; exact enterApply_ok h hρ he

/-- What the machine does with the operands' values enters the body. -/
theorem dispatched_run {s s' : Store} {ρ fv vs b}
    (he : enterDispatched s s' ρ fv vs = some b) (K) :
    ((wrappedOf s fv).elim (ArgsThen.app fv) ArgsThen.values).run ρ vs s' K = .eval b K := by
  unfold enterDispatched at he
  cases hw : wrappedOf s fv with
  | some q =>
    simp only [hw, Option.map_eq_some_iff] at he
    obtain ⟨p, hp, rfl⟩ := he
    simp only [Option.elim, ArgsThen.run, hp]
  | none =>
    simp only [hw] at he
    simp only [Option.elim, ArgsThen.run, applyStep_enter he]

theorem unwrapped_operative {s : Store} {fv} (h : isUnwrapped s fv = true) :
    operativeOf s fv = none := by
  unfold isUnwrapped at h
  split at h
  · split at h
    · rename_i hc; simp only [operativeOf, hc]
    · cases h
  · cases h

theorem call_enters {D a b} (hc : TailCall a b) (ha : a.Ok) : Enters D a b := by
  cases hc with
  | app he hv hb =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    obtain ⟨g₁, R₁⟩ := args_of g.1 (g.2.isEnv ha.2) hv
    obtain ⟨g₂, hc⟩ := enterApply_ok g₁.1 (g₁.2.isEnv (g.2.isEnv ha.2)) hb
    refine .same ((g.trans g₁).trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.appOp ..) K trivial).trans ((R₁ (.app _) K).trans ?_))
    simp only [ArgsThen.run, applyStep_enter hb]; exact .refl _
  | evalIn hp hv hl hb =>
    obtain ⟨g, R⟩ := args_of ha.1 ha.2 hv
    obtain ⟨_, h₂, h₃⟩ := applyPrim_eval g.1 (g.2.isEnv ha.2) hb noEval
    refine .same (by rw [h₂]; exact g) h₃ fun K => (Reach.step _).trans ?_
    simp only [step, evalStep, hp]
    refine (R (.prim _) K).trans ?_
    simp only [ArgsThen.run, primStep, hb, evalKont, hl, ↓reduceIte]; exact .refl _
  | opapp he hq hd =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g₁ := quote_of g.1 hd
    obtain ⟨g₂, hc⟩ := enterOperative_ok g.1 g₁ hq _ _
    refine .same ((g.trans g₁).trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.opappOp ..) K trivial).trans ?_)
    simp only [Frame.resume, hq, hd]; exact .refl _
  | opappV he hq =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    obtain ⟨g₂, hc⟩ := enterOperative_ok g.1 (.refl g.1) hq _ _
    refine .same (g.trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.opappVOp ..) K trivial).trans ?_)
    simp only [Frame.resume, hq]; exact .refl _
  | dispatchOperative he hd hq =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g₁ := quote_of g.1 hd
    obtain ⟨g₂, hc⟩ := enterOperative_ok g₁.1 (.refl g₁.1) hq _ _
    refine .same ((g.trans g₁).trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.dispatchOp ..) K trivial).trans ?_)
    simp only [Frame.resume, dispatchStep, hq, hd]; exact .refl _
  | dispatchVOperative he hp hf hq =>
    subst hp hf
    rename_i s₀ _ p _ _ _ _
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g : Good _ (s₀.payAs p) := g.congr rfl rfl
    obtain ⟨g₂, hc⟩ := enterOperative_ok g.1 (.refl g.1) hq _ _
    refine .same (g.trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.dispatchVOp ..) K trivial).trans ?_)
    simp only [Frame.resume, dispatchStep, hq]; exact .refl _
  | dispatchClosure he hd hq hu hl hv hb =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g₁ := quote_of g.1 hd
    have g₂ := g.trans g₁
    obtain ⟨g₃, R₃⟩ := args_of g₂.1 (g₂.2.isEnv ha.2) hv
    obtain ⟨g₄, hc⟩ := enterDispatched_ok g₃.1 (g₃.2.isEnv (g₂.2.isEnv ha.2)) hb
    refine .same ((g₂.trans g₃).trans g₄) hc fun K =>
      (Reach.step _).trans ((R (.dispatchOp ..) K trivial).trans ?_)
    simp only [Frame.resume, dispatchStep, hq, hd, hl, hu, Bool.false_eq_true, ↓reduceIte]
    refine (R₃ _ K).trans ?_
    rw [dispatched_run hb]; exact .refl _
  | dispatchVClosure he hp hf hq hu hl hv hb =>
    subst hp hf
    rename_i s₀ _ _ p _ _ _ _ _
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g : Good _ (s₀.payAs p) := g.congr rfl rfl
    obtain ⟨g₃, R₃⟩ := args_of g.1 (g.2.isEnv ha.2) hv
    obtain ⟨g₄, hc⟩ := enterDispatched_ok g₃.1 (g₃.2.isEnv (g.2.isEnv ha.2)) hb
    refine .same ((g.trans g₃).trans g₄) hc fun K =>
      (Reach.step _).trans ((R (.dispatchVOp ..) K trivial).trans ?_)
    simp only [Frame.resume, dispatchStep, hq, hl, hu, Bool.false_eq_true, ↓reduceIte]
    refine (R₃ _ K).trans ?_
    rw [dispatched_run hb]; exact .refl _
  | dispatchUnwrapped he hd hu hl hb =>
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g₁ := quote_of g.1 hd
    obtain ⟨g₂, hc⟩ := enterApply_ok g₁.1 (g₁.2.isEnv (g.2.isEnv ha.2)) hb
    refine .same ((g.trans g₁).trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.dispatchOp ..) K trivial).trans ?_)
    simp only [Frame.resume, dispatchStep, unwrapped_operative hu, hd, hl, hu, ↓reduceIte,
      applyStep_enter hb]
    exact .refl _
  | dispatchVUnwrapped he hp hf hu hl hb =>
    subst hp hf
    rename_i s₀ _ p _ _ _ _
    obtain ⟨g, R⟩ := value_of ha.1 ha.2 he
    have g : Good _ (s₀.payAs p) := g.congr rfl rfl
    obtain ⟨g₂, hc⟩ := enterApply_ok g.1 (g.2.isEnv ha.2) hb
    refine .same (g.trans g₂) hc fun K =>
      (Reach.step _).trans ((R (.dispatchVOp ..) K trivial).trans ?_)
    simp only [Frame.resume, dispatchStep, unwrapped_operative hu, hl, hu, ↓reduceIte,
      applyStep_enter hb]
    exact .refl _

/-! ## The bound -/

/-- What merging saves adds to a frame: cells it did not have. -/
theorem fold_addSave (T E : List Save) : ∀ (F : List Save), Later E → (F.map Save.cell).Nodup →
    (∀ e ∈ E, e.old = none → e.cell ∉ F.map Save.cell) →
    ∃ F', E.foldl addSave (T ++ F) = T ++ F' ∧ (F'.map Save.cell).Nodup ∧
      ∀ c ∈ F'.map Save.cell, c ∈ F.map Save.cell ∨ ∃ e ∈ E, e.cell = c := by
  induction E with
  | nil => intro F _ hF _; exact ⟨F, rfl, hF, fun c hc => .inl hc⟩
  | cons e E ih =>
    intro F hL hF hn
    simp only [List.foldl_cons]
    by_cases hd : ((T ++ F).any (fun d => d.cell = e.cell) && e.old.isSome) = true
    · have : addSave (T ++ F) e = T ++ F := by unfold addSave; rw [ite_eq_left hd]
      rw [this]
      obtain ⟨F', h₁, h₂, h₃⟩ := ih F hL.2 hF (fun d hd => hn d (List.mem_cons_of_mem _ hd))
      refine ⟨F', h₁, h₂, fun c hc => ?_⟩
      rcases h₃ c hc with h | ⟨d, hd, h⟩
      · exact .inl h
      · exact .inr ⟨d, List.mem_cons_of_mem _ hd, h⟩
    · have he : addSave (T ++ F) e = T ++ (F ++ [e]) := by
        unfold addSave; rw [ite_eq_right hd, List.append_assoc]
      have hnot : e.cell ∉ F.map Save.cell := by
        intro hm
        cases ho : e.old with
        | none => exact hn e List.mem_cons_self ho hm
        | some v =>
          obtain ⟨d, hdF, hdc⟩ := List.mem_map.1 hm
          apply hd
          simp only [ho, Option.isSome_some, Bool.and_true, List.any_eq_true, decide_eq_true_eq]
          exact ⟨d, List.mem_append_right _ hdF, hdc⟩
      rw [he]
      obtain ⟨F', h₁, h₂, h₃⟩ := ih (F ++ [e]) hL.2
        (by
          rw [List.map_append, List.nodup_append]
          refine ⟨hF, by simp, ?_⟩
          intro a ha b hb
          simp only [List.map_cons, List.map_nil, List.mem_singleton] at hb
          subst hb; intro hab; subst hab; exact hnot ha)
        (by
          intro d hd ho hm
          simp only [List.map_append, List.map_cons, List.map_nil, List.mem_append,
            List.mem_singleton] at hm
          rcases hm with hm | hm
          · exact hn d (List.mem_cons_of_mem _ hd) ho hm
          · exact hL.1 d hd hm ho)
      refine ⟨F', h₁, h₂, fun c hc => ?_⟩
      rcases h₃ c hc with h | ⟨d, hd, h⟩
      · simp only [List.map_append, List.map_cons, List.map_nil, List.mem_append,
          List.mem_singleton] at h
        rcases h with h | h
        · exact .inl h
        · exact .inr ⟨e, List.mem_cons_self, h.symm⟩
      · exact .inr ⟨d, List.mem_cons_of_mem _ hd, h⟩

theorem nodup_length {α : Type} [DecidableEq α] : ∀ (l D : List α), l.Nodup → (∀ x ∈ l, x ∈ D) →
    l.length ≤ D.length := by
  intro l
  induction l with
  | nil => intros; exact Nat.zero_le _
  | cons a l ih =>
    intro D hn hs
    obtain ⟨ha, hn⟩ := List.nodup_cons.1 hn
    have hD := hs a List.mem_cons_self
    have := ih (D.erase a) hn (fun x hx =>
      (List.mem_erase_of_ne (fun h => ha (by rw [← h]; exact hx))).2 (hs x (List.mem_cons_of_mem _ hx)))
    rw [List.length_erase_of_mem hD] at this
    have := List.length_pos_of_mem hD
    simp only [List.length_cons]; omega

theorem size_parts (K : Kont) : (Kont.top K).length + Kont.size (Kont.base K) ≤ Kont.size K ∧
    Kont.size K ≤ 1 + (Kont.top K).length + Kont.size (Kont.base K) := by
  cases K with
  | nil => simp [Kont.top, Kont.base, Kont.size]
  | cons f K =>
    cases f <;> simp only [Kont.top, Kont.base, Kont.size, Frame.size, List.length_nil] <;> omega

/-- The invariant of a chain; see the head of this file. -/
theorem chain_inv {D a b} (hc : TailChain D a b) (ha : a.Ok) : b.Ok ∧ ∀ K, ∃ K' F,
    Reach (.eval a K) (.eval b K') ∧ Kont.base K' = Kont.base K ∧
    Kont.top K' = Kont.top K ++ F ∧ (F.map Save.cell).Nodup ∧
    (∀ c ∈ F.map Save.cell, c ∈ D ∧ Pres b.store c) ∧ (D = [] → K' = K) := by
  have link : ∀ {b c}, b.Ok ∧ (∀ K, ∃ K' F,
      Reach (.eval a K) (.eval b K') ∧ Kont.base K' = Kont.base K ∧
      Kont.top K' = Kont.top K ++ F ∧ (F.map Save.cell).Nodup ∧
      (∀ c ∈ F.map Save.cell, c ∈ D ∧ Pres b.store c) ∧ (D = [] → K' = K)) →
      Enters D b c → c.Ok ∧ ∀ K, ∃ K' F,
      Reach (.eval a K) (.eval c K') ∧ Kont.base K' = Kont.base K ∧
      Kont.top K' = Kont.top K ++ F ∧ (F.map Save.cell).Nodup ∧
      (∀ x ∈ F.map Save.cell, x ∈ D ∧ Pres c.store x) ∧ (D = [] → K' = K) := by
    rintro b c ⟨_, h⟩ ⟨g, hok, E, R, hE, hL⟩
    refine ⟨hok, fun K => ?_⟩
    obtain ⟨K', F, h₁, h₂, h₃, h₄, h₅, h₆⟩ := h K
    cases E with
    | nil => exact ⟨K', F, h₁.trans (R K'), h₂, h₃, h₄,
        fun x hx => ⟨(h₅ x hx).1, g.2.pres (h₅ x hx).2⟩, h₆⟩
    | cons e E =>
      obtain ⟨F', f₁, f₂, f₃⟩ := fold_addSave (Kont.top K) (e :: E) F hL h₄
        (fun d hd ho hm => (hE d hd).2.2 ho (h₅ _ hm).2)
      refine ⟨pushRestore (e :: E) K', F', h₁.trans (R K'), h₂, ?_, f₂, ?_, ?_⟩
      · rw [← h₃] at f₁; exact f₁
      · intro x hx
        rcases f₃ x hx with hx | ⟨d, hd, rfl⟩
        · exact ⟨(h₅ x hx).1, g.2.pres (h₅ x hx).2⟩
        · exact ⟨(hE d hd).1, (hE d hd).2.1⟩
      · intro hD
        have := (hE e List.mem_cons_self).1
        rw [hD] at this; cases this
  induction hc with
  | refl => exact ⟨ha, fun K => ⟨K, [], .refl _, rfl, by simp, by simp, by simp, fun _ => rfl⟩⟩
  | into _ hi ih => exact link ih (into_enters hi ih.1)
  | call _ hc ih => exact link ih (call_enters hc ih.1)

theorem tailChainBounded : Spec.TailChainBounded := by
  intro D a b K ha hc
  obtain ⟨K', F, ⟨i, hi⟩, h₂, h₃, h₄, h₅, h₆⟩ := (chain_inv hc ha).2 K
  refine ⟨i, K', hi, h₂, ?_, h₆⟩
  have hF := nodup_length _ D h₄ (fun x hx => (h₅ x hx).1)
  have p := (size_parts K).1
  have q := (size_parts K').2
  rw [h₂, h₃] at q
  simp only [List.length_map, List.length_append] at hF q
  omega

end LamedhTest.CEK
