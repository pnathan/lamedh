import Lamedh.Eval
import Lamedh.Wrap

/-!
# A CEK machine for Core (#925)

`eval` (`Lamedh.Eval`) spends one unit of its bound on every subterm, tail
positions included, so "a tail call does not consume depth" cannot be
stated over it. This module gives the same language as an abstract machine
whose continuation is a value, a list of frames (`Kont`), so that its growth
can be measured. `Lamedh.Spec` states two things about it: the machine and
`eval` compute the same outcomes, and a chain of tail calls does not grow
the continuation (the form of Clinger, "Proper tail recursion and space
efficiency", PLDI 1998). The machine is for proof, not for speed.

## The machine

A `State` either evaluates a configuration (`Config`: control term,
environment, store) under a continuation, or delivers an outcome to one.
`step` is total; `.ret r []` is final and steps to itself. All of Core is
covered, internal terms included.

The machine specifies control only. What a variable reads, what a primitive
does, how parameters are bound, what a form means as a term, and every error
message are the functions of `Lamedh.Eval`. A helper there that may re-enter
the evaluator (`applyFn`, `applyPrim`, `dispatchOn`) is used here with the
evaluator argument `noEval`, only in the cases that do not consult it; the
correspondence proof checks that.

An `Outcome` is delivered as `eval` returns it. `outOfFuel` is never
delivered: the machine has no bound. If it were, every frame would pass it on.

## Which positions push a frame

Exactly the non-tail positions of `docs/core.md`, "Tail positions", push a
frame. A tail position is entered with the continuation of the whole term:
both branches of `if`, the last term of `seq`, the body of `let`, `letrec`
and `dynbind`, and, on a call, the body of the closure or operative. Three
points:

- `eval` of one argument, and a `handle` clause body, are non-tail there
  although nothing remains to be done after them. They get the frame `pass`,
  which does nothing: it stands for the reference's nested `eval`.
- `orElse a b` is internal and has no row there. `b` is a tail position:
  it is the image of the later clauses of a `cond`, whose bodies are tail
  (KERNEL Part VI). The same term is the image of `or`, whose operands the
  reference does not make tail; there the machine grants more than the
  reference does.
- `fence`, `catch`, `unwind-protect` and the protected term of `handle` push
  a frame each time.

## Restore frames merge

`dynbind`'s body is a tail position, yet the saved contents must be put back
when it exits. If every `dynbind` pushed its own restore frame, a loop
through `dynbind` would grow the continuation. So `pushRestore` merges into a
restore frame already on top (cf. Clements and Felleisen, "A tail-recursive
machine with stack inspection", TOPLAS 2004), and `addSave` drops a save of a
cell the frame already holds: the older save is put back last, so the newer
one would be overwritten. Without the drop, the frame count would stay
constant but the frame itself would grow. The reference does the same
(`DynamicGuardStack::absorb`, `src/evaluator/functions.rs`).

A save names its cell by root frame and name, not by the environment of the
`dynbind`, which is a new frame on each iteration. `addSave` drops only a
save with contents: a save without contents means the cell was absent, and
putting it back deletes the binding. For a cell the frame already holds, that
case does not arise in a run (an installed cell stays present until its
restore); keeping it makes the theorems hold for every continuation,
reachable or not.
-/
namespace Lamedh

/-- What the machine evaluates: a term in an environment and a store. -/
structure Config where
  term : Term
  env : Env
  store : Store

/-- The contents of the dynamic cell `name` of the root frame `root`, saved
by a `dynbind`; `none` if the cell had none. -/
structure Save where
  root : Env
  name : String
  old : Option Value

/-- The cell a save is of. -/
def Save.cell (e : Save) : Env × String := (e.root, e.name)

/-- What happens once a list of terms has been evaluated. -/
inductive ArgsThen where
  | let_ : List String → Term → ArgsThen
  | dynbind : List String → Term → ArgsThen
  | prim : Prim → ArgsThen
  | app : Value → ArgsThen
  /-- Call the operative that the operator wraps. -/
  | values : Value → ArgsThen

/-- One non-tail position being evaluated, and what its outcome is for. -/
inductive Frame where
  /-- The test of `if`: the two branches. -/
  | ite : Term → Term → Env → Frame
  /-- The first form of `orElse`: the second. -/
  | orElse : Term → Env → Frame
  /-- A term of `seq` that is not the last: the ones after it. -/
  | seq : List Term → Env → Frame
  | set : Var → Env → Frame
  /-- One of a list of operands or initializers: the values before it, the
  terms after it, and what follows. -/
  | args : List Value → List Term → Env → ArgsThen → Frame
  /-- An initializer of `letrec`: the frame, the position it is for, the
  bindings after it, and the body. -/
  | inits : Env → Nat → List (String × Term) → Term → Frame
  /-- The operator of `app`, `opapp`, `dispatch` and their internal forms. -/
  | appOp : List Term → Env → Frame
  | opappOp : List Datum.Datum → Env → Frame
  | opappVOp : Value → Env → Frame
  | dispatchOp : List Datum.Datum → Env → Frame
  | dispatchVOp : Payer → Value → Env → Frame
  /-- The budget of `withFuel`: its body. -/
  | fuelBudget : Term → Env → Frame
  /-- The body of `withFuel`: the budget outside, and what it granted. -/
  | fuelBody : Budget → Nat → Frame
  | catchTag : Term → Env → Frame
  | catchBody : Value → Frame
  | throwTag : Term → Env → Frame
  | throwVal : Value → Frame
  | unwindBody : Term → Env → Frame
  /-- The cleanup of `unwind-protect`: the outcome held back. -/
  | unwindCleanup : Outcome → Frame
  /-- The body of one or more `dynbind`s: what to put back, last first. -/
  | restore : List Save → Frame
  | handle : List (String × String × Term) → Env → Frame
  /-- The body of `fence`: the caller's mask and condition flags. -/
  | fence : Option (List String) → List String → Frame
  /-- A position that is non-tail in the reference, with nothing left to do. -/
  | pass : Frame

/-- A continuation, innermost frame first. -/
abbrev Kont := List Frame

inductive State where
  | eval : Config → Kont → State
  | ret : Outcome → Kont → State

/-! ## Restore frames -/

/-- Put one save back. The same store as `dynPut` writes from any
environment whose root is `e.root`. -/
def Save.put (e : Save) (s : Store) : Store :=
  match s.cells e.root with
  | some (.env bs p) =>
    match e.old with
    | some v => s.set e.root (.env (nameSet e.name v bs) p)
    | none => s.set e.root (.env (nameDel e.name bs) p)
  | _ => s

/-- Put saves back, the last one first (as `dynRestore`). -/
def restoreAll : List Save → Store → Store
  | [], s => s
  | e :: es, s => e.put (restoreAll es s)

/-- Add a save to those of a restore frame, unless the frame already has an
older one of the same cell. -/
def addSave (R : List Save) (e : Save) : List Save :=
  if R.any (fun d => d.cell = e.cell) && e.old.isSome then R else R ++ [e]

/-- The saves of the restore frame on top of `K`, if there is one. -/
def Kont.top : Kont → List Save
  | .restore R :: _ => R
  | _ => []

/-- `K` without the restore frame on top, if there is one. -/
def Kont.base : Kont → Kont
  | .restore _ :: K => K
  | K => K

/-- Push the saves `E`, merged into a restore frame on top. -/
def pushRestore (E : List Save) (K : Kont) : Kont :=
  if E.isEmpty then K else .restore (E.foldl addSave (Kont.top K)) :: Kont.base K

/-- The saves of `dynInstall`, each naming its cell's root frame. -/
def savesOf (s : Store) (ρ : Env) (saved : List (String × Option Value)) : List Save :=
  match rootOf s ρ with
  | some r => saved.map (fun p => ⟨r, p.1, p.2⟩)
  | none => []

/-! ## Calls -/

/-- The evaluator argument of a helper of `Lamedh.Eval` in a case that does
not evaluate anything. -/
def noEval : Store → Env → Term → Outcome := fun _ _ _ => .outOfFuel

/-- The body of the closure `fv` called with `vs`, in its new frame; `none`
if `fv` is not a closure or does not take `vs`. -/
def enterClosure (s : Store) (fv : Value) (vs : List Value) : Option Config :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.closure ps r body cenv) =>
      match bindParams s ps r vs with
      | some (bs, s₁) =>
        let (fr, s₂) := s₁.alloc (.env bs (childOf s₁ cenv))
        some ⟨body, fr, s₂⟩
      | none => none
    | _ => none
  | _ => none

/-- The body of the operative `q` (as `operativeOf` gives it) called from `ρ`
with the operand list `ops`, in its new frame (as `callOperative`). -/
def enterOperative (s : Store) (ρ : Env) (q : String × String × Term × Env) (ops : Value) :
    Config :=
  let (fr, s₁) := s.alloc (.env (operativeFrame q.1 q.2.1 ops ρ) (childOf s q.2.2.2))
  ⟨q.2.2.1, fr, s₁⟩

/-- The form the primitive `p` evaluates, if `p` is `eval` and `vs` suits. -/
def enterEval (s : Store) (ρ : Env) (p : Prim) (vs : List Value) : Option Config :=
  match p, vs with
  | .eval, [x] => some ⟨formTerm s (s.nextFree + 1) x, ρ, s⟩
  | .eval, [x, e] =>
    match envOf s e with
    | some l => some ⟨formTerm s (s.nextFree + 1) x, l, s⟩
    | none => none
  | _, _ => none

/-- The primitive a value is, if it is one. -/
def primOf (s : Store) : Value → Option Prim
  | .loc l =>
    match s.cells l with
    | some (.prim p) => some p
    | _ => none
  | _ => none

/-- Is an evaluation by `eval` of the arguments `vs` a tail call? Only with a
given environment (`docs/core.md`, #776). -/
def evalKont (vs : List Value) (K : Kont) : Kont :=
  if vs.length = 2 then K else .pass :: K

/-- Apply a primitive. -/
def primStep (ρ : Env) (p : Prim) (vs : List Value) (s : Store) (K : Kont) : State :=
  match enterEval s ρ p vs with
  | some c => .eval c (evalKont vs K)
  | none => .ret (applyPrim noEval ρ p vs s) K

/-- Is `fv` a closure that takes `n` arguments? -/
def takesArgs (s : Store) (fv : Value) (n : Nat) : Bool :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.closure ps r _ _) => if r.isSome then ps.length ≤ n else ps.length = n
    | _ => false
  | _ => false

/-- What applying the closure or primitive `fv` enters as a tail call: the body
of a closure, or the form that `eval` was given with an environment. -/
def enterPlain (s : Store) (ρ : Env) (fv : Value) (vs : List Value) : Option Config :=
  match enterClosure s fv vs with
  | some c => some c
  | none =>
    match primOf s fv with
    | some p => if vs.length = 2 then enterEval s ρ p vs else none
    | none => none

/-- What applying `fv` to values enters as a tail call: the body of the
operative it is or wraps, or `enterPlain` of what it is or was made of. -/
def enterApply (s : Store) (ρ : Env) (fv : Value) (vs : List Value) : Option Config :=
  match valuesOperative s fv with
  | some q =>
    let (ops, s₁) := allocList s vs
    some (enterOperative s₁ ρ q ops)
  | none => enterPlain s ρ (underlying s fv) vs

/-- The body that calling `fv` on operands that gave `vs` enters: `s` is the
store before the operands were evaluated, `s'` the one after. -/
def enterDispatched (s s' : Store) (ρ : Env) (fv : Value) (vs : List Value) : Option Config :=
  match wrappedOf s fv with
  | some q =>
    (operativeOf s' q).map fun p =>
      let (ops, s₁) := allocList s' vs
      enterOperative s₁ ρ p ops
  | none => enterApply s' ρ fv vs

/-- Apply the closure or primitive `fv` to `vs`: the body of a closure runs under `K` itself. The
arity is tested before the call so that `enterClosure` owns the store: were
the store still needed after it, each call would copy every cell.
`plainStep_eq` (`LamedhTest/CEKSim.lean`) says that the last case of the
inner `match` is not reached. -/
def plainStep (ρ : Env) (fv : Value) (vs : List Value) (s : Store) (K : Kont) : State :=
  if takesArgs s fv vs.length then
    match enterClosure s fv vs with
    | some c => .eval c K
    | none => .ret .outOfFuel K
  else
    match primOf s fv with
    | some p => primStep ρ p vs s K
    | none => .ret (applyPlain noEval ρ fv vs s) K

/-- Apply `fv` to `vs`: the body it enters runs under `K` itself. -/
def applyStep (ρ : Env) (fv : Value) (vs : List Value) (s : Store) (K : Kont) : State :=
  match valuesOperative s fv with
  | some q =>
    let (ops, s₁) := allocList s vs
    .eval (enterOperative s₁ ρ q ops) K
  | none => plainStep ρ (underlying s fv) vs s K

/-! ## Lists of terms -/

/-- All of the terms have been evaluated, to `vs`. -/
def ArgsThen.run (k : ArgsThen) (ρ : Env) (vs : List Value) (s : Store) (K : Kont) : State :=
  match k with
  | .let_ xs body =>
    let (f, s₁) := s.alloc (.env (xs.zip vs) (childOf s ρ))
    .eval ⟨body, f, s₁⟩ K
  | .dynbind xs body =>
    let (saved, s₁) := dynInstall ρ s (xs.zip vs)
    .eval ⟨body, ρ, s₁⟩ (pushRestore (savesOf s ρ saved) K)
  | .prim p => primStep ρ p vs s K
  | .app fv => applyStep ρ fv vs s K
  | .values q =>
    match operativeOf s q with
    | some p =>
      let (ops, s₁) := allocList s vs
      .eval (enterOperative s₁ ρ p ops) K
    | none => .ret (raise "core error: not an operative" s) K

/-- Evaluate the terms after those that gave `vs`, then go on with `k`. -/
def argsStep (k : ArgsThen) (ρ : Env) (vs : List Value) (ts : List Term) (s : Store) (K : Kont) :
    State :=
  match ts with
  | [] => k.run ρ vs s K
  | t :: ts => .eval ⟨t, ρ, s⟩ (.args vs ts ρ k :: K)

/-- Evaluate terms in order, the last under `K` itself. -/
def seqStep (ρ : Env) (ts : List Term) (s : Store) (K : Kont) : State :=
  match ts with
  | [] => .ret (.ok .nil s) K
  | [t] => .eval ⟨t, ρ, s⟩ K
  | t :: ts => .eval ⟨t, ρ, s⟩ (.seq ts ρ :: K)

/-- Evaluate the initializers of a `letrec` from position `j`, then its body
under `K` itself. -/
def initsStep (f : Env) (j : Nat) (bs : List (String × Term)) (body : Term) (s : Store)
    (K : Kont) : State :=
  match bs with
  | [] => .eval ⟨body, f, s⟩ K
  | (_, t) :: bs => .eval ⟨t, f, s⟩ (.inits f j bs body :: K)

/-- Call `fv` on operands not evaluated, its kind tested now. -/
def dispatchStep (ρ : Env) (fv ops : Value) (s : Store) (K : Kont) : State :=
  match operativeOf s fv with
  | some q => .eval (enterOperative s ρ q ops) K
  | none =>
    match properList s ops with
    | some args =>
      if isUnwrapped s fv then applyStep ρ fv args s K
      else argsStep ((wrappedOf s fv).elim (.app fv) .values) ρ [] (args.map (formTerm s (s.nextFree + 1))) s K
    | none => .ret (dispatchOn noEval ρ fv ops s) K

/-! ## The transition function -/

/-- One step from a configuration under `K`. -/
def evalStep (c : Config) (K : Kont) : State :=
  let ρ := c.env
  let s := c.store
  match c.term with
  | .var x => .ret (lookup s ρ x) K
  | .quote d =>
    let (v, s₁) := quoteDatum s d
    .ret (.ok v s₁) K
  | .lit v => .ret (.ok v s) K
  | .lambda ps r body =>
    let (l, s₁) := s.alloc (.closure ps r body ρ)
    .ret (.ok (.loc l) s₁) K
  | .vau o e body =>
    let (l, s₁) := s.alloc (.operative o e body ρ)
    .ret (.ok (.loc l) s₁) K
  | .ite t a b => .eval ⟨t, ρ, s⟩ (.ite a b ρ :: K)
  | .orElse a b => .eval ⟨a, ρ, s⟩ (.orElse b ρ :: K)
  | .seq ts => seqStep ρ ts s K
  | .set x e => .eval ⟨e, ρ, s⟩ (.set x ρ :: K)
  | .let_ bs body => argsStep (.let_ (bs.map Prod.fst) body) ρ [] (bs.map Prod.snd) s K
  | .dynbind bs body => argsStep (.dynbind (bs.map Prod.fst) body) ρ [] (bs.map Prod.snd) s K
  | .letrec bs body =>
    let (f, s₁) := s.alloc (.env (bs.map (fun b => (b.1, Value.nil))) (childOf s ρ))
    initsStep f 0 bs body s₁ K
  | .prim name args =>
    match Prim.ofName name with
    | some p => argsStep (.prim p) ρ [] args s K
    | none => .ret (raise s!"core error: unknown primitive {name}" s) K
  | .app f args => .eval ⟨f, ρ, s⟩ (.appOp args ρ :: K)
  | .opapp f ds => .eval ⟨f, ρ, s⟩ (.opappOp ds ρ :: K)
  | .opappV f ops => .eval ⟨f, ρ, s⟩ (.opappVOp ops ρ :: K)
  | .dispatch f ds => .eval ⟨f, ρ, s⟩ (.dispatchOp ds ρ :: K)
  | .dispatchV p f ops => .eval ⟨f, ρ, s⟩ (.dispatchVOp p ops ρ :: K)
  | .step t =>
    match s.charge 1 with
    | (s₁, true) => .eval ⟨t, ρ, s₁⟩ K
    | (s₁, false) => .ret (.throw s₁.budget.tag .nil s₁) K
  | .withFuel b body => .eval ⟨b, ρ, s⟩ (.fuelBudget body ρ :: K)
  | .catch tag body => .eval ⟨tag, ρ, s⟩ (.catchTag body ρ :: K)
  | .throw tag val => .eval ⟨tag, ρ, s⟩ (.throwTag val ρ :: K)
  | .unwindProtect body cleanup => .eval ⟨body, ρ, s⟩ (.unwindBody cleanup ρ :: K)
  | .handle body cs => .eval ⟨body, ρ, s⟩ (.handle cs ρ :: K)
  | .fence caps body =>
    .eval ⟨body, ρ, { s with mask := attenuate caps s.mask }⟩ (.fence s.mask s.flags :: K)

/-- Deliver the outcome `o` to the frame `f` over `K`. A frame that does not
deal with `o` passes it on. -/
def Frame.resume (f : Frame) (o : Outcome) (K : Kont) : State :=
  match f with
  | .ite a b ρ =>
    match o with
    | .ok .nil s => .eval ⟨b, ρ, s⟩ K
    | .ok _ s => .eval ⟨a, ρ, s⟩ K
    | o => .ret o K
  | .orElse b ρ =>
    match o with
    | .ok .nil s => .eval ⟨b, ρ, s⟩ K
    | o => .ret o K
  | .seq ts ρ =>
    match o with
    | .ok _ s => seqStep ρ ts s K
    | o => .ret o K
  | .set x ρ =>
    match o with
    | .ok v s => .ret (assign s ρ x v) K
    | o => .ret o K
  | .args vs ts ρ k =>
    match o with
    | .ok v s => argsStep k ρ (vs ++ [v]) ts s K
    | o => .ret o K
  | .inits f j bs body =>
    match o with
    | .ok v s =>
      match assign s f (.lex 0 j) v with
      | .ok _ s₁ => initsStep f (j + 1) bs body s₁ K
      | o => .ret o K
    | o => .ret o K
  | .appOp ts ρ =>
    match o with
    | .ok fv s => argsStep (.app fv) ρ [] ts s K
    | o => .ret o K
  | .opappOp ds ρ =>
    match o with
    | .ok fv s =>
      match operativeOf s fv with
      | some q =>
        let (ops, s₁) := quoteDatum s (datumOfList ds)
        .eval (enterOperative s₁ ρ q ops) K
      | none => .ret (raise s!"core error: opapp operator is not an operative: {errVal s fv}" s) K
    | o => .ret o K
  | .opappVOp ops ρ =>
    match o with
    | .ok fv s =>
      match operativeOf s fv with
      | some q => .eval (enterOperative s ρ q ops) K
      | none => .ret (raise s!"core error: opapp operator is not an operative: {errVal s fv}" s) K
    | o => .ret o K
  | .dispatchOp ds ρ =>
    match o with
    | .ok fv s =>
      let (ops, s₁) := quoteDatum s (datumOfList ds)
      dispatchStep ρ fv ops s₁ K
    | o => .ret o K
  | .dispatchVOp p ops ρ =>
    match o with
    | .ok fv s => dispatchStep ρ (s.priced p fv) ops (s.payAs p) K
    | o => .ret o K
  | .fuelBudget body ρ =>
    match o with
    | .ok v s =>
      match budgetOf v with
      | some u =>
        let b := s.budget
        .eval ⟨body, ρ, s.enterFence u⟩ (.fuelBody b (b.grant u) :: K)
      | none =>
        .ret (raise s!"with-fuel: budget must be a non-negative integer, got {errVal s v}" s (numberClass v)) K
    | o => .ret o K
  | .fuelBody b g => .ret (leaveFence b g o) K
  | .catchTag body ρ =>
    match o with
    | .ok tv s => .eval ⟨body, ρ, s⟩ (.catchBody tv :: K)
    | o => .ret o K
  | .catchBody tv =>
    match o with
    | .throw t v s => .ret (if valueEq (s.nextFree + 1) s tv t then .ok v s else .throw t v s) K
    | o => .ret o K
  | .throwTag val ρ =>
    match o with
    | .ok tv s => .eval ⟨val, ρ, s⟩ (.throwVal tv :: K)
    | o => .ret o K
  | .throwVal tv =>
    match o with
    | .ok v s => .ret (.throw tv v s) K
    | o => .ret o K
  | .unwindBody cleanup ρ =>
    match o with
    | .ok _ s | .err _ s | .throw _ _ s => .eval ⟨cleanup, ρ, s⟩ (.unwindCleanup o :: K)
    | .outOfFuel => .ret .outOfFuel K
  | .unwindCleanup r => .ret (afterCleanup (fun s => mapStore (fun _ => s) r) o) K
  | .restore R => .ret (mapStore (restoreAll R) o) K
  | .handle cs ρ =>
    match o with
    | .err c s =>
      match handlerFor cs with
      | some (x, h) =>
        let (f, s₁) := s.alloc (.env [(x, c)] (childOf s ρ))
        .eval ⟨h, f, s₁⟩ (.pass :: K)
      | none => .ret (.err c s) K
    | o => .ret o K
  | .fence mask flags => .ret (mapStore (fun s => { s with mask := mask, flags := flags }) o) K
  | .pass => .ret o K

/-- One transition. -/
def step : State → State
  | .eval c K => evalStep c K
  | .ret o (f :: K) => f.resume o K
  | .ret o [] => .ret o []

/-- `n` transitions. -/
def steps : Nat → State → State
  | 0, S => S
  | n + 1, S => steps n (step S)

/-- The state of `evalTop`: a closed term, loaded, in the initial world. -/
def startTop (t : Term) : State :=
  let p := t.allocLits World.init.1
  .eval ⟨p.2, World.init.2, p.1⟩ []

/-! ## The size of a continuation -/

/-- The size of a frame: one, plus every list it holds that belongs to the
run and not to the program alone. -/
def Frame.size : Frame → Nat
  | .args vs ts _ _ => 1 + vs.length + ts.length
  | .seq ts _ => 1 + ts.length
  | .inits _ _ bs _ => 1 + bs.length
  | .restore R => 1 + R.length
  | _ => 1

/-- The size of a continuation: its frames, each with what it holds. -/
def Kont.size : Kont → Nat
  | [] => 0
  | f :: K => f.size + Kont.size K

/-! ## Tail calls

Defined over the terms and `eval`, without the machine. -/

/-- `TailSub c t`: `c` is an immediate subterm of `t` in tail position. One
constructor for each tail position in the table of `docs/core.md`, "Tail
positions", and one for the internal term `orElse`. The bodies of `lambda` and `vau` are
not subterms in this sense: they run when the closure or operative is
called (`TailCall`). -/
inductive TailSub : Term → Term → Prop where
  | iteThen (c a b : Term) : TailSub a (.ite c a b)
  | iteElse (c a b : Term) : TailSub b (.ite c a b)
  | let_ (bs : List (String × Term)) (body : Term) : TailSub body (.let_ bs body)
  | letrec (bs : List (String × Term)) (body : Term) : TailSub body (.letrec bs body)
  | seq (ts : List Term) (t : Term) : TailSub t (.seq (ts ++ [t]))
  | dynbind (bs : List (String × Term)) (body : Term) : TailSub body (.dynbind bs body)
  | orElse (a b : Term) : TailSub b (.orElse a b)
  | step (t : Term) : TailSub t (.step t)

/-- `TailInto D a b`: evaluating `a` comes to its immediate tail subterm, in
the environment and store of `b`. The premises evaluate what comes before it.
`D` lists the dynamic cells (root frame and name) a `dynbind` may bind. -/
inductive TailInto (D : List (Env × String)) : Config → Config → Prop where
  | iteThen {n s s₁ ρ c a b v} : eval n s ρ c = .ok v s₁ → v ≠ .nil →
      TailInto D ⟨.ite c a b, ρ, s⟩ ⟨a, ρ, s₁⟩
  | iteElse {n s s₁ ρ c a b} : eval n s ρ c = .ok .nil s₁ →
      TailInto D ⟨.ite c a b, ρ, s⟩ ⟨b, ρ, s₁⟩
  | orElse {n s s₁ ρ a b} : eval n s ρ a = .ok .nil s₁ →
      TailInto D ⟨.orElse a b, ρ, s⟩ ⟨b, ρ, s₁⟩
  | step {s s₁ ρ t} : s.charge 1 = (s₁, true) → TailInto D ⟨.step t, ρ, s⟩ ⟨t, ρ, s₁⟩
  | seq {n s s₁ ρ ts t vs} : evalArgs (fun s t => eval n s ρ t) s ts = .ok vs s₁ →
      TailInto D ⟨.seq (ts ++ [t]), ρ, s⟩ ⟨t, ρ, s₁⟩
  | let_ {n s s₁ ρ bs body vs} :
      evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) = .ok vs s₁ →
      TailInto D ⟨.let_ bs body, ρ, s⟩
        ⟨body, (s₁.alloc (.env ((bs.map Prod.fst).zip vs) (childOf s₁ ρ))).1,
          (s₁.alloc (.env ((bs.map Prod.fst).zip vs) (childOf s₁ ρ))).2⟩
  | letrec {n s s₁ s₂ f ρ bs body vs} :
      s.alloc (.env (bs.map (fun b => (b.1, Value.nil))) (childOf s ρ)) = (f, s₁) →
      evalInits (fun s t => eval n s f t) f 0 s₁ bs = .ok vs s₂ →
      TailInto D ⟨.letrec bs body, ρ, s⟩ ⟨body, f, s₂⟩
  | dynbind {n s s₁ ρ bs body vs} :
      evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) = .ok vs s₁ →
      (∀ r, rootOf s₁ ρ = some r → ∀ b ∈ bs, (r, b.1) ∈ D) →
      TailInto D ⟨.dynbind bs body, ρ, s⟩
        ⟨body, ρ, (dynInstall ρ s₁ ((bs.map Prod.fst).zip vs)).2⟩

/-- `TailCall a b`: `a` is a call of a closure, an operative or `eval` with an
environment, and `b` is the callee's body in its new frame, or the form in that
environment. The premises evaluate the operator and
the operands. -/
inductive TailCall : Config → Config → Prop where
  | app {n s s₁ s₂ ρ f args fv vs b} : eval n s ρ f = .ok fv s₁ →
      evalArgs (fun s t => eval n s ρ t) s₁ args = .ok vs s₂ →
      enterApply s₂ ρ fv vs = some b →
      TailCall ⟨.app f args, ρ, s⟩ b
  | evalIn {n s s₁ ρ name p args vs b} : Prim.ofName name = some p →
      evalArgs (fun s t => eval n s ρ t) s args = .ok vs s₁ → vs.length = 2 →
      enterEval s₁ ρ p vs = some b →
      TailCall ⟨.prim name args, ρ, s⟩ b
  | opapp {n s s₁ s₂ ρ f ds fv q ops} : eval n s ρ f = .ok fv s₁ →
      operativeOf s₁ fv = some q → quoteDatum s₁ (datumOfList ds) = (ops, s₂) →
      TailCall ⟨.opapp f ds, ρ, s⟩ (enterOperative s₂ ρ q ops)
  | opappV {n s s₁ ρ f ops fv q} : eval n s ρ f = .ok fv s₁ → operativeOf s₁ fv = some q →
      TailCall ⟨.opappV f ops, ρ, s⟩ (enterOperative s₁ ρ q ops)
  | dispatchOperative {n s s₁ s₂ ρ f ds fv q ops} : eval n s ρ f = .ok fv s₁ →
      quoteDatum s₁ (datumOfList ds) = (ops, s₂) → operativeOf s₂ fv = some q →
      TailCall ⟨.dispatch f ds, ρ, s⟩ (enterOperative s₂ ρ q ops)
  | dispatchVOperative {n s s₀ s₁ ρ p f ops gv fv q} : eval n s ρ f = .ok gv s₀ →
      s₀.payAs p = s₁ → s₀.priced p gv = fv → operativeOf s₁ fv = some q →
      TailCall ⟨.dispatchV p f ops, ρ, s⟩ (enterOperative s₁ ρ q ops)
  | dispatchClosure {n s s₁ s₂ s₃ ρ f ds fv ops args vs b} : eval n s ρ f = .ok fv s₁ →
      quoteDatum s₁ (datumOfList ds) = (ops, s₂) →
      operativeOf s₂ fv = none → isUnwrapped s₂ fv = false → properList s₂ ops = some args →
      evalArgs (fun s t => eval n s ρ t) s₂ (args.map (formTerm s₂ (s₂.nextFree + 1))) =
        .ok vs s₃ →
      enterDispatched s₂ s₃ ρ fv vs = some b →
      TailCall ⟨.dispatch f ds, ρ, s⟩ b
  | dispatchVClosure {n s s₀ s₁ s₂ ρ p f ops gv fv args vs b} : eval n s ρ f = .ok gv s₀ →
      s₀.payAs p = s₁ → s₀.priced p gv = fv →
      operativeOf s₁ fv = none → isUnwrapped s₁ fv = false → properList s₁ ops = some args →
      evalArgs (fun s t => eval n s ρ t) s₁ (args.map (formTerm s₁ (s₁.nextFree + 1))) =
        .ok vs s₂ →
      enterDispatched s₁ s₂ ρ fv vs = some b →
      TailCall ⟨.dispatchV p f ops, ρ, s⟩ b
  | dispatchUnwrapped {n s s₁ s₂ ρ f ds fv ops args b} : eval n s ρ f = .ok fv s₁ →
      quoteDatum s₁ (datumOfList ds) = (ops, s₂) →
      isUnwrapped s₂ fv = true → properList s₂ ops = some args →
      enterApply s₂ ρ fv args = some b →
      TailCall ⟨.dispatch f ds, ρ, s⟩ b
  | dispatchVUnwrapped {n s s₀ s₁ ρ p f ops gv fv args b} : eval n s ρ f = .ok gv s₀ →
      s₀.payAs p = s₁ → s₀.priced p gv = fv → isUnwrapped s₁ fv = true → properList s₁ ops = some args →
      enterApply s₁ ρ fv args = some b →
      TailCall ⟨.dispatchV p f ops, ρ, s⟩ b

/-- `TailChain D a b`: evaluating `a` comes to `b` through tail positions
only, by any number of steps into a tail subterm or into the body of a
callee. So `b` is reached by a chain of tail calls, however long. -/
inductive TailChain (D : List (Env × String)) : Config → Config → Prop where
  | refl (a : Config) : TailChain D a a
  | into {a b c : Config} : TailChain D a b → TailInto D b c → TailChain D a c
  | call {a b c : Config} : TailChain D a b → TailCall b c → TailChain D a c

/-! ## Stores and environments of a run -/

/-- `ρ` is an environment: the location of a frame. -/
def Store.IsEnv (s : Store) (ρ : Env) : Prop := ∃ bs k, s.cells ρ = some (.env bs k)

/-- Every environment a cell of `s` refers to exists, and no cell lies at or
above `nextFree`. True of `World.init`, and kept by evaluation. Without it a
later allocation could turn a dangling location into a frame, and a merged
restore would not write the cells the separate ones do. -/
structure Store.Closed (s : Store) : Prop where
  fresh : s.Wf
  root : ∀ l bs p r, s.cells l = some (.env bs (.child p r)) → s.IsEnv r
  closure : ∀ l ps r body ρ, s.cells l = some (.closure ps r body ρ) → s.IsEnv ρ
  operative : ∀ l o e body ρ, s.cells l = some (.operative o e body ρ) → s.IsEnv ρ

/-- A configuration a run can start from. -/
def Config.Ok (c : Config) : Prop := c.store.Closed ∧ c.store.IsEnv c.env

end Lamedh
