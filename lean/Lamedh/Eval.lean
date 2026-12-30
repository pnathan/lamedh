import Lamedh.Outcome
import Lamedh.Primitives

/-!
# The bounded evaluator (L4–L7, #914–#917)

`eval : Nat → Store → Env → Term → Outcome` gives the meaning of the Core
terms `var`, `quote`, `lambda`, `app`, `if`, `let`, `letrec`, `set!`, `seq`
and `prim` (#811, D1, D3, D4); from L5 (#915), `catch`, `throw` and
`unwind-protect`; from L6 (#916), `dynbind`, `handle` and `fence`; and
from L7 (#917), `vau`, `opapp`, `dispatch` and the environment primitives
`eval`, `the-environment`, `make-environment`, `environment-lookup` and
`environment-define`. Every constructor of `Term` now has a meaning.

## The bound

The `Nat` is Lean's totality measure only. It asserts nothing about
Lamedh's `with-fuel` step budget, which the store holds (#809).
`eval 0 … = .outOfFuel`, and that is the only place the bound is inspected:
`eval (n + 1)` evaluates every subterm, and every closure body it enters,
at `n`. No other branch looks at the bound's value, so the evaluator-bound
monotonicity of T1 (#922) is a plain induction on `n`.

The helpers `evalArgs`, `evalSeq` and `evalInits` take the evaluator one
level down as a function argument (`ev = eval n · ρ`) and recurse on the
list; `applyPrim`, `applyFn`, `evalValue` and `callOperative` take it with
the environment still open (`ev = eval n`), because `eval` (the primitive),
a closure body and an operative body run in another environment. `eval`
itself is structurally recursive on the bound alone (`Nat.brecOn`), with no
mutual block and no well-founded recursion, so it unfolds by `simp [eval]`
or `rfl` on concrete inputs. The primitive `eval` re-enters the evaluator
inside that same recursion: its form is evaluated at `n`, the level its
arguments were evaluated at, exactly as a closure body is.

## Environments, globals and dynamic cells

An environment `Env` is a store location holding a frame, a
`Cell.env bindings link` (`Lamedh.Value`). Frames live in the store, not
in the term or the argument, for three reasons:

- a closure captures its environment as a location (`Cell.closure`), and
  `set!` on a captured variable must be seen by every closure sharing the
  frame, so frames are mutable cells;
- an environment is a first-class value (D9): `the-environment`,
  `make-environment`, `environment-lookup` and `environment-define` (L7,
  #917) need an environment to be a `Value`, and it is one, `.loc ρ`;
- `letrec` needs a frame that exists before its initializers run.

A `(lex depth index)` variable walks `depth` parent links from the current
frame and selects the binding at position `index` of that frame. Frames
keep their names (`List (String × Value)`), which `lex` does not use, so
that first-class environments can be searched and extended by name:
`environment-lookup`, `environment-define`, and the symbols of a form
evaluated at run time (`formTerm`), read by name.
Positions are the parameters in order, then the rest parameter, for a
closure frame, and the bindings in order for `let` and `letrec`.

The **root frame** of an environment is the frame reached by following
parent links until there is none. Every other frame records its root as
well as its parent (`Link.child parent root`), so `rootOf` reads it
without a walk. The root holds the global cells: `(global X)`
reads and writes the binding of `X` in the root frame of the current
environment, as the reference's root frame *is* the symbol's value cell
(KERNEL Part VI, "Variable resolution"). Reading an absent global is an
error; `set!` of an absent global creates it at the end of the root frame,
so earlier positions do not move (KERNEL Part VI, `SETQ` rule 3).

A `(dyn X)` variable denotes the **same** cell as `(global X)`: the
reference has one value cell per symbol, and a dynamic variable is that
cell under shallow binding (KERNEL Part VI, "Dynamic variables"). Whether
a name is dynamic is decided by the elaborator (cross-cutting question 1
of `docs/core-inventory.md`), so no registry is kept here. (The reference
runs an operative's body with the caller's dynamic registry,
`new_child_with_dynamic`; with no registry, there is nothing to pass.) `dynbind` (L6,
#916) is then save, write, evaluate, restore on every outcome, on this
same cell, and needs no new component of `Env`.

## Capabilities

`fence`'s attenuation mask (KERNEL Part IX) is `Store.mask`, not part of
`Env`: it follows the call, not the lexical scope, so a closure created
inside a fence and called outside it runs unmasked, and a callee whose
environment has another root is still masked. Threading it through the
store keeps `eval`'s signature `Nat → Store → Env → Term → Outcome`.

The **standing grant** (KERNEL Part IX) belongs to an environment, not to
the dynamic extent: it is recorded in the root frame (`Link.root`), shared
by every frame under it, `(make-environment e)` included, and is empty for
`(make-environment)`. `World.init` grants everything, the CLI's default.
A gated operation (`requireCap`) proceeds only when the grant of the
current environment and the mask both allow it.

## Choices within the pure fragment

- `app` evaluates the operator, then the operands left to right, each
  once (KERNEL Part VI), and applies the value to the results (`applyFn`).
- `let` evaluates every initializer in the outer environment, left to
  right, then allocates one frame (parallel `let`, KERNEL Part VI).
- `letrec` allocates its frame first, with every name bound to `NIL`,
  then evaluates the initializers in order in that frame, assigning each
  before the next runs. Reading a name before its initializer has run
  yields `NIL`, not an error: a frame slot has no unbound state. The
  elaborator emits `letrec` for `label` (#899), whose initializer is a
  lambda, so no Core-subset program observes the difference.
- `set!` returns the value assigned, as `SETQ` does.
- `quote` is evaluated by `eval` only on a term that has not been loaded:
  it allocates a fresh cell for each cons and string of the datum. A
  loaded term (`evalTop`, `Term.allocLits`) has no `quote`: its literals
  were allocated once, so a quoted list or string is the same value at
  every evaluation, as in the reference (#957).

## Operatives and run-time evaluation (L7)

- `(vau (o e) body)` allocates an operative over the current environment.
- `(opapp f d…)` evaluates `f`, which must be an operative (the
  elaborator's claim; a non-operative is an error, with no reference
  counterpart), and calls it (`callOperative`): a fresh child of its
  definition environment binds `o` to the site's operand list (allocated
  once at load, `Term.opappV`, #957) and `e` to the caller's environment, a full first-class environment
  (D9; attenuation is #777), and the body runs there.
- `(dispatch f d…)` evaluates `f` and tests its kind at run time (D1,
  `dispatchOn`): an operative is called as by `opapp`; anything else is
  applied as by `app` to the operands evaluated left to right in the
  current environment, each as the form it is (`formTerm`).
- A form given as data, the argument of `eval` or an operand of an
  applicative reached by `dispatch`, is evaluated as `formTerm` of it: a
  Core term translated from the value itself, which reads its symbols by
  name in the environment it runs in, keeps quoted data and
  self-evaluating atoms as the very values in the form (`Term.lit`), and
  applies by `dispatchV` with the form's own operand list. `quote`, `if`,
  `progn`, `lambda`, `vau`, `let`, `let*`, `catch`, `throw`,
  `unwind-protect`, `and`, `or` and `cond` are translated; any other
  special form, and any library form such as `when`, needs the
  elaborator (the Lisp layer, #811) and is outside the Core subset here.
- `Term.lit`, `Term.dispatchV`, `Term.opappV`, `Term.orElse`, `Term.step` and
  `Term.withFuel` are internal:
  Core text never contains them (`Term.ofDatum` does not produce them);
  only `formTerm` and `Term.allocLits` do.
- `wrap` and `unwrap` (D10, #776) are primitives. `applyFn` gives an
  operative, bare or wrapped, the values as its operands; `dispatchOn`
  evaluates the operands of a wrapped operative first, and hands those of an
  unwrapped applicative over as they are. `Lamedh.Spec` states the laws.

A walk along the frame chain by name (`nameLookup`) is bounded by
`s.nextFree + 1`, not by the evaluator bound: a frame's parent is always
allocated before the frame, so a chain visits at most `s.nextFree`
locations. The bound never runs out on a store built by `Store.alloc`; if
it did, the name would read as unbound.
-/
namespace Lamedh

/-- An environment: the store location of its innermost frame. -/
abbrev Env := Nat

/-- The results of evaluating a list of terms in order: every value and
the final store, or the first outcome that was not a value. -/
inductive Outcomes where
  | ok : List Value → Store → Outcomes
  | stop : Outcome → Outcomes

/-! ## Store updates -/

/-! ## Frames -/

/-- The binding at position `j` of a frame. -/
def slotGet : List (String × Value) → Nat → Option Value
  | [], _ => none
  | (_, v) :: _, 0 => some v
  | _ :: bs, j + 1 => slotGet bs j

/-- Replace the value at position `j` of a frame; `none` if there is no
such position. -/
def slotSet : List (String × Value) → Nat → Value → Option (List (String × Value))
  | [], _, _ => none
  | (x, _) :: bs, 0, v => some ((x, v) :: bs)
  | b :: bs, j + 1, v =>
    match slotSet bs j v with
    | some bs' => some (b :: bs')
    | none => none

/-- The first binding of `x` in a frame. -/
def nameGet (x : String) : List (String × Value) → Option Value
  | [] => none
  | (y, v) :: bs => if x = y then some v else nameGet x bs

/-- Overwrite the first binding of `x` in a frame, or add `(x, v)` at the
end if there is none. -/
def nameSet (x : String) (v : Value) : List (String × Value) → List (String × Value)
  | [] => [(x, v)]
  | (y, w) :: bs => if x = y then (y, v) :: bs else (y, w) :: nameSet x v bs

/-- The frame `d` parent links out from `ρ`. -/
def frameAt (s : Store) : Nat → Env → Option Env
  | 0, ρ =>
    match s.cells ρ with
    | some (.env ..) => some ρ
    | _ => none
  | d + 1, ρ =>
    match s.cells ρ with
    | some (.env _ (.child p _)) => frameAt s d p
    | _ => none

/-- The root frame of `ρ`: it holds the global (and dynamic) cells and the
standing capability grant. A frame records its root (`Link`), so no chain
is walked. -/
def rootOf (s : Store) (ρ : Env) : Option Env :=
  match s.cells ρ with
  | some (.env _ (.root _)) => some ρ
  | some (.env _ (.child _ r)) => some r
  | _ => none

/-- The link of a new frame whose parent is `ρ`: `ρ` and `ρ`'s root. Every
frame the evaluator allocates has an environment as its parent, so the
fallback (`ρ` as its own root) is never taken from `World.init`. -/
def childOf (s : Store) (ρ : Env) : Link :=
  .child ρ ((rootOf s ρ).getD ρ)

/-- The name a variable refers to, for messages. -/
def Var.name : Var → String
  | .lex d i => s!"(LEX {d} {i})"
  | .global x => x
  | .dyn x => x

/-- Read a variable in `ρ`. -/
def lookup (s : Store) (ρ : Env) (x : Var) : Outcome :=
  match x with
  | .lex d i =>
    match frameAt s d ρ with
    | some f =>
      match s.cells f with
      | some (.env bs _) =>
        match slotGet bs i with
        | some v => .ok v s
        | none => raise s!"core error: no lexical slot {x.name}" s
      | _ => raise s!"core error: no lexical slot {x.name}" s
    | none => raise s!"core error: no lexical slot {x.name}" s
  | .global n | .dyn n =>
    match rootOf s ρ with
    | some r =>
      match s.cells r with
      | some (.env bs _) =>
        match nameGet n bs with
        | some v => .ok v s
        | none => raise s!"unbound variable: {symbolText n}" s .unbound
      | _ => raise s!"unbound variable: {symbolText n}" s .unbound
    | none => raise s!"unbound variable: {symbolText n}" s .unbound

/-- Write `v` to a variable in `ρ` and return `v`. A global or dynamic
cell that does not exist yet is created in the root frame. -/
def assign (s : Store) (ρ : Env) (x : Var) (v : Value) : Outcome :=
  match x with
  | .lex d i =>
    match frameAt s d ρ with
    | some f =>
      match s.cells f with
      | some (.env bs p) =>
        match slotSet bs i v with
        | some bs' => .ok v (s.set f (.env bs' p))
        | none => raise s!"core error: no lexical slot {x.name}" s
      | _ => raise s!"core error: no lexical slot {x.name}" s
    | none => raise s!"core error: no lexical slot {x.name}" s
  | .global n | .dyn n =>
    match rootOf s ρ with
    | some r =>
      match s.cells r with
      | some (.env bs p) => .ok v (s.set r (.env (nameSet n v bs) p))
      | _ => raise "core error: no root environment" s
    | none => raise "core error: no root environment" s

/-! ## Application -/

/-- The frame of a closure call: each parameter bound to its argument and
the rest parameter, if any, to a fresh list of the surplus; `none` on an
arity mismatch. -/
def bindParams (s : Store) : List String → Option String → List Value →
    Option (List (String × Value) × Store)
  | [], none, [] => some ([], s)
  | [], none, _ :: _ => none
  | [], some r, vs =>
    let (l, s₁) := allocList s vs
    some ([(r, l)], s₁)
  | _ :: _, _, [] => none
  | x :: xs, r, v :: vs =>
    match bindParams s xs r vs with
    | some (bs, s₁) => some ((x, v) :: bs, s₁)
    | none => none

/-- `n` arguments, in words. -/
def argumentCount (n : Nat) : String := s!"{n} argument{if n = 1 then "" else "s"}"

/-- The reference's arity message (`lambda: expected …`). -/
def arityMessage (ps : List String) (r : Option String) (vs : List Value) : String :=
  match r with
  | none => s!"lambda: expected {argumentCount ps.length}, got {vs.length}"
  | some _ => s!"lambda: expected at least {argumentCount ps.length}, got {vs.length}"

/-- The first binding of `x` along the frame chain from `ρ`, within `k`
links. -/
def nameLookup (s : Store) (x : String) : Nat → Env → Option Value
  | 0, _ => none
  | k + 1, ρ =>
    match s.cells ρ with
    | some (.env bs p) =>
      match nameGet x bs with
      | some v => some v
      | none =>
        match p with
        | .child q _ => nameLookup s x k q
        | .root _ => none
    | _ => none

/-- The first frame along the chain from `ρ` that binds `x`, within `k`
links. -/
def frameOf (s : Store) (x : String) : Nat → Env → Option Env
  | 0, _ => none
  | k + 1, ρ =>
    match s.cells ρ with
    | some (.env bs p) =>
      match nameGet x bs with
      | some _ => some ρ
      | none =>
        match p with
        | .child q _ => frameOf s x k q
        | .root _ => none
    | _ => none

/-- Write `v` to the variable `x` seen from `ρ` by name and return `v`; a
name bound nowhere is bound in `ρ` itself. -/
def assignByName (s : Store) (x : String) (v : Value) (ρ : Env) : Outcome :=
  match frameOf s x (s.nextFree + 1) ρ with
  | some f =>
    match s.cells f with
    | some (.env bs p) => .ok v (s.set f (.env (nameSet x v bs) p))
    | _ => raise "core error: no such frame" s
  | none =>
    match s.cells ρ with
    | some (.env bs p) => .ok v (s.set ρ (.env (nameSet x v bs) p))
    | _ => raise "core error: no such frame" s

/-- The reference's message for applying a non-function in `ρ`
(`not_a_function`, `src/evaluator/apply.rs`): a symbol operator says what its
name is bound to along the frame chain, so the fix (`#'NAME`) is visible. -/
def notAFunction (s : Store) (ρ : Env) (v : Value) : String :=
  match v with
  | .sym x =>
    let bound :=
      match nameLookup s x (s.nextFree + 1) ρ with
      | some (.loc l) => s.cells l
      | _ => none
    match bound with
    | some (.closure ..) | some (.prim _) | some (.operative ..) | some (.wrapped _)
    | some (.unwrapped _) =>
      s!"Not a function: the symbol {symbolText x} (pass the function it names with #'{symbolText x})"
    | _ => s!"Not a function: the symbol {symbolText x}"
  | _ => "Not a function: " ++ printValue (2 * s.nextFree + 2) s v

/-! ## Lists of terms

Each helper takes `ev`, the evaluator one level down with the environment
fixed, and recurses on the list only. -/

/-- Evaluate terms left to right, each in the store the previous one left. -/
def evalArgs (ev : Store → Term → Outcome) (s : Store) : List Term → Outcomes
  | [] => .ok [] s
  | t :: ts =>
    match ev s t with
    | .ok v s₁ =>
      match evalArgs ev s₁ ts with
      | .ok vs s₂ => .ok (v :: vs) s₂
      | .stop o => .stop o
    | o => .stop o

/-- Evaluate terms in order and deliver the last one's outcome; `NIL` for
none. -/
def evalSeq (ev : Store → Term → Outcome) (s : Store) : List Term → Outcome
  | [] => .ok .nil s
  | [t] => ev s t
  | t :: ts =>
    match ev s t with
    | .ok _ s₁ => evalSeq ev s₁ ts
    | o => o

/-- The initializers of a `letrec` over frame `f`: each is evaluated in
order (in `f`, through `ev`) and written to its position `j`, `j + 1`, …
before the next one runs. -/
def evalInits (ev : Store → Term → Outcome) (f : Env) (j : Nat) (s : Store) :
    List (String × Term) → Outcomes
  | [] => .ok [] s
  | (_, t) :: bs =>
    match ev s t with
    | .ok v s₁ =>
      match assign s₁ f (.lex 0 j) v with
      | .ok _ s₂ => evalInits ev f (j + 1) s₂ bs
      | o => .stop o
    | o => .stop o

/-! ## Non-local exits -/

/-- Is a throw to `t` the exhaustion of a budget, in force or not? -/
def Store.isExhaustion (s : Store) (t : Value) : Bool :=
  match t with
  | .loc l => s.cells l == some .exhaustion
  | _ => false

/-- The outcome of `unwind-protect` once its cleanup has produced `c`:
the body's outcome `k`, completed with the store the cleanup left. The
cleanup's own value, condition or throw is discarded; only its effects on
the store remain. The exhaustion of a budget is not discarded: it ends the
fence (docs/fuel.md, F4). A cleanup that runs out of the bound makes the
whole form run out (see `eval`). -/
def afterCleanup (k : Store → Outcome) : Outcome → Outcome
  | .ok _ s | .err _ s => k s
  | .throw t v s => if s.isExhaustion t then .throw t v s else k s
  | .outOfFuel => .outOfFuel

/-! ## Dynamic bindings, handlers and fences (L6, #916) -/

/-- Deliver `o` with its store replaced by `f` of it: a value, an error
or a throw keeps its payload; running out stays running out (there is no
store to change, and nothing is discarded). -/
def mapStore (f : Store → Store) : Outcome → Outcome
  | .ok v s => .ok v (f s)
  | .err c s => .err c (f s)
  | .throw t v s => .throw t v (f s)
  | .outOfFuel => .outOfFuel

/-- The contents of the dynamic cell `x` seen from `ρ`: the binding of
`x` in the root frame, or `none` if the cell has none. -/
def dynGet (s : Store) (ρ : Env) (x : String) : Option Value :=
  match rootOf s ρ with
  | some r =>
    match s.cells r with
    | some (.env bs _) => nameGet x bs
    | _ => none
  | none => none

/-- Remove the first binding of `x` from a frame. -/
def nameDel (x : String) : List (String × Value) → List (String × Value)
  | [] => []
  | (y, w) :: bs => if x = y then bs else (y, w) :: nameDel x bs

/-- Write the dynamic cell `x` seen from `ρ`: `some v` stores `v` (as
`assign` does for `(dyn x)`), `none` empties the cell again. Without a
root frame the store is unchanged; a store built from `World.init` always
has one. -/
def dynPut (s : Store) (ρ : Env) (x : String) (v : Option Value) : Store :=
  match rootOf s ρ with
  | some r =>
    match s.cells r with
    | some (.env bs p) =>
      match v with
      | some v => s.set r (.env (nameSet x v bs) p)
      | none => s.set r (.env (nameDel x bs) p)
    | _ => s
  | none => s

/-- Install dynamic bindings in order, each by saving the cell's contents
and then writing the new value; return what was saved, in installation
order, and the store. -/
def dynInstall (ρ : Env) : Store → List (String × Value) →
    List (String × Option Value) × Store
  | s, [] => ([], s)
  | s, (x, v) :: bs =>
    let old := dynGet s ρ x
    let (saved, s₁) := dynInstall ρ (dynPut s ρ x (some v)) bs
    ((x, old) :: saved, s₁)

/-- Put back what `dynInstall` saved, the last binding installed first
(LIFO, so a name bound twice ends with its original contents). -/
def dynRestore (ρ : Env) : List (String × Option Value) → Store → Store
  | [], s => s
  | (x, old) :: saved, s => dynPut (dynRestore ρ saved s) ρ x old

/-- The handler of a clause list (D8): the variable and body of the first
clause whose class is `ERROR`. A clause of any other class never matches. -/
def handlerFor : List (String × String × Term) → Option (String × Term)
  | [] => none
  | (c, x, h) :: cs => if c = "ERROR" then some (x, h) else handlerFor cs

/-- The mask inside `(fence caps …)` (KERNEL Part IX): `caps` when no fence
is active, otherwise the names of `caps` the enclosing mask also allows,
so a fence can only narrow. -/
def attenuate (caps : List String) : Option (List String) → Option (List String)
  | none => some caps
  | some m => some (caps.filter (fun c => m.contains c))

/-- Whether a grant or mask (`none`: everything) allows capability `c`. -/
def capsAllow (g : Option (List String)) (c : String) : Bool :=
  match g with
  | none => true
  | some m => m.contains c

/-- The standing capability grant of `ρ`'s world (KERNEL Part IX): the
grant recorded in its root frame. An environment without a root frame
has no grant. -/
def grantOf (s : Store) (ρ : Env) : Option (List String) :=
  match rootOf s ρ with
  | some r =>
    match s.cells r with
    | some (.env _ (.root g)) => g
    | _ => some []
  | none => some []

/-- Whether capability `c` may be used in `ρ`: the standing grant of `ρ`'s
world allows it **and** the current mask does (KERNEL Part IX: "an
operation proceeds only when the standing grant permits it and the mask
(if any) permits it"). `World.init` grants everything, the CLI's default;
`(make-environment)` grants nothing. -/
def capAllowed (s : Store) (ρ : Env) (c : String) : Bool :=
  capsAllow (grantOf s ρ) c && capsAllow s.mask c

/-- The capability gate (KERNEL Part IX) a gated primitive calls before
acting: continue with `k` if `c` is allowed in `ρ`, otherwise signal an
ordinary error (D11: denial is `err`) with the reference's message, which
distinguishes "never granted" from "granted but attenuated by an
enclosing fence" (`require_*`, `src/evaluator/builtins_core.rs`). No
primitive is gated, so no Core-subset program reaches a denial;
`feature-enabled-p` only asks. -/
def requireCap (c : String) (s : Store) (ρ : Env) (k : Store → Outcome) : Outcome :=
  if capAllowed s ρ c then k s
  else if capsAllow (grantOf s ρ) c then
    raise s!"capability denied: {c} (attenuated by an enclosing fence)" s .capability
  else
    raise s!"{c} capability is not enabled (grant it via --capability {c} or the host API)" s .capability

/-! ## The step budget (`docs/fuel.md`, F4 to F6; #809) -/

/-- The number of units a budget form asks for. -/
def budgetOf : Value → Option Nat
  | .int u => if u.toInt < 0 then none else some u.toNat
  | _ => none

/-- The store inside a fence that asks for `u` units: its budget is new, with
a new tag. -/
def Store.enterFence (s : Store) (u : Nat) : Store :=
  let b := s.budget
  let (l, s₁) := s.alloc .exhaustion
  s₁.withBudget (b.nested (b.grant u) (.loc l))

/-- The store after the fence that `b` granted `g` units. -/
def Store.leaveFence (s : Store) (b : Budget) (g : Nat) : Store :=
  let inner := s.budget
  s.withBudget (b.resume g inner)

/-- The message of exhaustion. -/
def exhaustedText : String := "fuel exhausted (kernel step budget)"

/-- Leave the fence that `b` granted `g` units with the outcome of its body.
Exhaustion becomes an error for the code outside (F4). -/
def leaveFence (b : Budget) (g : Nat) : Outcome → Outcome
  | .throw t v s =>
    if s.budget.spent && t == s.budget.tag then
      raise "fuel exhausted (kernel step budget)" (s.leaveFence b g) .resource
    else .throw t v (s.leaveFence b g)
  | o => mapStore (·.leaveFence b g) o

/-! ## Operatives, first-class environments and run-time evaluation (L7, #917) -/

/-- The D3 primitives, in a fixed order: those of `Prim.apply`, then the
environment primitives, then the flag primitives (#1001), then
`environment-set!` and the library primitives (#1018). -/
def Prim.all : List Prim :=
  [.cons, .car, .cdr, .eq, .atom, .null, .add, .sub, .mul, .lt, .numEq, .error,
   .eval, .theEnvironment, .makeEnvironment, .envLookup, .envDefine,
   .setFlag, .clearFlag, .flagSetP, .clearAllFlags, .envSet,
   .featureEnabledP] ++ KPrim.all.map .k

/-- Allocate one primitive cell per name, returning the root bindings. -/
def allocPrims (s : Store) : List Prim → List (String × Value) × Store
  | [] => ([], s)
  | p :: ps =>
    let (l, s₁) := s.alloc (.prim p)
    let (bs, s₂) := allocPrims s₁ ps
    ((p.name, .loc l) :: bs, s₂)

/-- The root binding that lists the dynamic names (#1020): a list of symbols.
`defdynamic` of the Skin extends it, and `formTerm` reads it when it
translates a form. -/
def dynamicsName : String := "$K-DYNAMICS"

/-- A fresh world: one primitive cell per D3 primitive, then a root frame
binding each primitive's name to its cell and `T` to the symbol `T`, with
standing capability grant `g`. This is the reference's
`Environment::new_with_builtins` restricted to Core: a fresh root holds the
builtins and `T` (KERNEL Part IV), and nothing of the world it was made
from. -/
def makeRoot (s : Store) (g : Option (List String)) : Env × Store :=
  let (bs, s₁) := allocPrims s Prim.all
  s₁.alloc (.env ((dynamicsName, Value.nil) :: bs ++ [("T", Value.t)]) (.root g))

/-- The environment a value denotes, if it is one. -/
def envOf (s : Store) : Value → Option Env
  | .loc l =>
    match s.cells l with
    | some (.env ..) => some l
    | _ => none
  | _ => none

/-- The operative a value denotes, if it is one: operand and environment
parameters, body and definition environment. -/
def operativeOf (s : Store) : Value → Option (String × String × Term × Env)
  | .loc l =>
    match s.cells l with
    | some (.operative o e body cenv) => some (o, e, body, cenv)
    | _ => none
  | _ => none

/-- The operative that `fv` calls when it is applied to values: `fv` itself,
or the one it wraps. -/
def valuesOperative (s : Store) (fv : Value) : Option (String × String × Term × Env) :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.wrapped q) => operativeOf s q
    | _ => operativeOf s fv
  | _ => none

/-- The operative that a wrapped applicative was made of. -/
def wrappedOf (s : Store) (fv : Value) : Option Value :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.wrapped q) => some q
    | _ => none
  | _ => none

/-- The applicative that an unwrapped value was made of; any other value is
itself. -/
def underlying (s : Store) (fv : Value) : Value :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.unwrapped g) => g
    | _ => fv
  | _ => fv

/-- Is `fv` an unwrapped applicative? -/
def isUnwrapped (s : Store) (fv : Value) : Bool :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.unwrapped _) => true
    | _ => false
  | _ => false

/-- The datum `ds` as one proper list. -/
def datumOfList : List Datum.Datum → Datum.Datum
  | [] => .nil
  | d :: ds => .cons d (datumOfList ds)

/-- The elements of a proper list value. -/
def properList (s : Store) (v : Value) : Option (List Value) :=
  match listParts s (s.nextFree + 1) v with
  | (vs, .nil) => some vs
  | _ => none

/-- The names of a list of symbol values. -/
def symsOf : List Value → Option (List String)
  | [] => some []
  | .sym x :: vs => (symsOf vs).map (x :: ·)
  | _ => none

/-- A parameter list written `(a b &rest r)`: the fixed names and the rest
name, if any (KERNEL Part VI: `&REST` followed by exactly one symbol, and no
other `&` marker). -/
def restSplit : List String → Option (List String × Option String)
  | [] => some ([], none)
  | ["&REST", r] => if r = "&REST" then none else some ([], some r)
  | "&REST" :: _ => none
  | x :: xs =>
    if x.startsWith "&" then none else (restSplit xs).map fun (ps, r) => (x :: ps, r)

/-- A lambda parameter list given as a value: a bare symbol (rest only),
a proper list of symbols with at most one `&REST`, or a dotted list of
symbols. -/
def paramsOf (s : Store) (v : Value) : Option (List String × Option String) :=
  match v with
  | .sym x => some ([], some x)
  | _ =>
    match listParts s (s.nextFree + 1) v with
    | (es, .nil) => (symsOf es).bind restSplit
    | (es, .sym r) =>
      match symsOf es with
      | some xs => if xs.contains "&REST" then none else some (xs, some r)
      | none => none
    | _ => none

/-- A term that signals `msg` when evaluated. -/
def errTerm (msg : String) (cls : ErrorClass := .none) : Term :=
  let name : Datum.Datum :=
    match cls.name with
    | .sym x => .sym x
    | _ => .nil
  .prim "ERROR" [.prim "$MAKE-NATIVE-ERROR" [.quote name, .quote (.str msg)]]

/-- The variable `x` read by name in the current environment, when the
term runs: `(prim ENVIRONMENT-LOOKUP (quote x) (prim THE-ENVIRONMENT))`. -/
def lookupTerm (x : String) : Term :=
  .prim "ENVIRONMENT-LOOKUP" [.quote (.sym x), .prim "THE-ENVIRONMENT" []]

/-- The variable `x` as the operator of a call: its value, but an operative with
a parameter tree is told the name it is called by, for its error message
(#776). -/
def operatorTerm (x : String) : Term :=
  .prim "$OPERATOR" [.quote (.sym x), .prim "THE-ENVIRONMENT" []]

/-- The error for a special form of the wrong shape in an evaluated form. -/
def malformed (x : String) (cls : ErrorClass := .none) : Term :=
  errTerm s!"core error: malformed {x} in an evaluated form" cls

/-- `(and f…)`, the forms already translated. -/
def andTerm : List Term → Term
  | [] => .lit Value.t
  | [t] => t
  | t :: ts => .ite t (andTerm ts) (.lit .nil)

/-- `(or f…)`, the forms already translated: each is evaluated once, in
the current environment (`Term.orElse`). -/
def orTerm : List Term → Term
  | [] => .lit .nil
  | [t] => t
  | t :: ts => .orElse t (orTerm ts)

/-- `(cond clause…)`, each clause already split into its test and body
(`none` for a clause that is not a non-empty proper list). -/
def condTerm : List (Option (Term × List Term)) → Term
  | [] => .lit .nil
  | none :: _ => malformed "COND" .type
  | some (t, []) :: cs => .orElse t (condTerm cs)
  | some (t, body) :: cs => .ite t (.seq body) (condTerm cs)

/-- The root frame of the program's world. The list of dynamic names is read
from it, whichever environment a form is evaluated in. -/
def mainRoot : Env := (makeRoot Store.empty none).1

/-- The names declared dynamic so far (`dynamicsName` in `mainRoot`, its first
binding). -/
def dynamicNames (s : Store) : List String :=
  match s.cells mainRoot with
  | some (.env bs _) =>
    match nameGet dynamicsName bs with
    | some v => (symsOf (listParts s (s.nextFree + 1) v).1).getD []
    | none => []
  | _ => []

/-- A frame name that no surface symbol can have, for the value of the `i`th
binder of a list until `dynbind` installs it. -/
def shadowName (i : Nat) : String := s!" DYN{i}"

/-- The bindings of `binds` whose names are in `dyns`, each from the frame slot
`shadowName` of its position. -/
def dynBinds (dyns : List String) (i : Nat) : List String → List (String × Term)
  | [] => []
  | x :: xs =>
    if dyns.contains x then (x, lookupTerm (shadowName i)) :: dynBinds dyns (i + 1) xs
    else dynBinds dyns (i + 1) xs

/-- The frame names for the binders `xs`: a dynamic one is hidden under
`shadowName` of its position, so it is never visible lexically. -/
def frameNames (dyns : List String) (i : Nat) : List String → List String
  | [] => []
  | x :: xs =>
    (if dyns.contains x then shadowName i else x) :: frameNames dyns (i + 1) xs

/-- A parallel `let` (#1020): `let` when no binder is dynamic; `dynbind` when
all are, around an empty frame so that a `def` in the body stays local;
otherwise one frame for every initializer, then `dynbind` of the dynamic
ones. Either way all initializers run before any name is bound. -/
def bindTerm (dyns : List String) (binds : List (String × Term)) (body : Term) : Term :=
  let names := binds.map Prod.fst
  if names.all (fun x => !dyns.contains x) then .let_ binds body
  else if names.all dyns.contains then .dynbind binds (.let_ [] body)
  else .let_ ((frameNames dyns 0 names).zip (binds.map Prod.snd))
    (.dynbind (dynBinds dyns 0 names) body)

/-- The bindings of a `let` in which a name is bound twice: the later one is
seen, so an earlier one that is not dynamic gets a name that nothing reads. -/
def laterWins (dyns : List String) : List (String × Term) → List (String × Term)
  | [] => []
  | (x, e) :: bs =>
    let twice := !dyns.contains x && bs.any (·.1 == x)
    (if twice then ParamTree.hidden ++ x else x, e) :: laterWins dyns bs

/-- A `lambda` (#1020): a dynamic parameter, rest parameter included, takes its
argument in a hidden slot and the body runs inside `dynbind` of it. -/
def lambdaTerm (dyns : List String) (xs : List String) (r : Option String) (body : Term) :
    Term :=
  let names := xs ++ r.toList
  if names.all (fun x => !dyns.contains x) then .lambda xs r body
  else .lambda (frameNames dyns 0 xs) (r.map fun x => (frameNames dyns xs.length [x]).headD x)
    (.dynbind (dynBinds dyns 0 names) body)

/-- `(let* ((x e)…) body)`: one `let` per binding. -/
def letStarTerm (dyns : List String) (body : Term) : List (String × Term) → Term
  | [] => .let_ [] body
  | [b] => bindTerm dyns [b] body
  | b :: bs => bindTerm dyns [b] (letStarTerm dyns body bs)

/-- `(vau (TREE e) body)` (#776): a Core `vau` that matches its operands
against the tree, all of them before anything is bound, then binds the symbols
of the tree around `body`. A name declared dynamic is bound dynamically, as by
`let`. -/
def treeTerm (dyns : List String) (tree : Datum.Datum) (e : String) (body : Term) : Term :=
  let value (i : Nat) : Term :=
    .prim "FETCH" [lookupTerm ParamTree.matchedName, .quote (.int i)]
  .vau ParamTree.hidden e
    (.let_ [(ParamTree.matchedName,
        .prim "$MATCH-OPERANDS" [.quote tree, .prim "THE-ENVIRONMENT" []])]
      (bindTerm dyns ((ParamTree.binders tree).zipIdx.map fun (x, i) => (x, value i)) body))

/-- `(vau (ps e) body)`, where `ps` is a symbol or a parameter tree. The
messages are the reference's. -/
def vauTerm (s : Store) (ps e : Value) (body : Term) : Term :=
  let name (what : String) : Value → Except String String
    | .sym x => match ParamTree.refused x with
      | some m => .error m
      | none => .ok x
    | _ => .error s!"vau {what}"
  let distinct (xs : List String) (t : Term) : Term :=
    match ParamTree.duplicate [] (xs.filter (· ≠ ignoreName)) with
    | some x => errTerm s!"duplicate parameter {symbolText x} in vau parameter list"
    | none => t
  let made : Except String Term :=
    if ps matches .sym _ || !(ps == .nil || (consOf s ps).isSome) then do
      let o ← name "operands parameter must be a symbol or a parameter list" ps
      let e ← name "environment parameter must be a symbol" e
      return distinct [o, e] (.vau o e body)
    else do
      let tree ← ParamTree.parse s ParamTree.maxDepth ps
      let e ← name "environment parameter must be a symbol" e
      return distinct (ParamTree.binders tree ++ [e]) (treeTerm (dynamicNames s) tree e body)
  match made with
  | .ok t => t
  | .error m => errTerm m

/-- The bindings of `let`/`let*`, each a two-element list `(name init)`,
the inits translated by `tr`. -/
def bindingsOf (s : Store) (tr : Value → Term) (bs : List Value) :
    Option (List (String × Term)) :=
  match bs with
  | [] => some []
  | b :: rest =>
    match properList s b with
    | some [.sym x, init] => (bindingsOf s tr rest).map ((x, tr init) :: ·)
    | _ => none

/-- The bindings of the form `who`; the initializer of a name that it may not
bind is the error for that, so the ones before it are still evaluated. -/
def allowedBinds (who : String) (binds : List (String × Term)) : List (String × Term) :=
  binds.map fun (x, e) =>
    match ParamTree.constant who x with
    | some m => (x, errTerm m)
    | none => (x, e)

/-- `(setq x e …)`: one assignment by name for each pair, left to right. -/
def setqTerm (x : String) (tr : Value → Term) (args : List Value) : Term :=
  match args with
  | [] => .lit .nil
  | [.sym y, e] => assignTerm y (tr e)
  | .sym y :: e :: rest => .seq [assignTerm y (tr e), setqTerm x tr rest]
  | _ => malformed x
where
  assignTerm (y : String) (e : Term) : Term :=
    match ParamTree.constant x y with
    | some m => errTerm m
    | none => .prim "ENVIRONMENT-SET!" [.lit (.sym y), e, .prim "THE-ENVIRONMENT" []]

/-- Who pays for the forms in a form that `p` pays for. -/
def Payer.inner : Payer → Payer
  | .host => .host
  | _ => .program

/-- As `p`, but the form itself costs nothing. -/
def Payer.free : Payer → Payer
  | .host => .host
  | _ => .parts

/-- The term `t` of a form that `p` pays for: 1 unit if it is a program's. -/
def Payer.pay (p : Payer) (t : Term) : Term :=
  match p with
  | .program => .step t
  | _ => t

/-- The term `t` of a form that `p` pays for and that binds `n` names without
evaluating anything for them: 1 unit for each 8. -/
def Payer.names (p : Payer) (n : Nat) (t : Term) : Term := (n / 8).repeat p.pay t

/-- The body `t` of a function that `p` pays for: with a rest parameter `r`, each
call costs 1 for each element of the rest list. -/
def Payer.restBody (p : Payer) (r : Option String) (t : Term) : Term :=
  match p, r with
  | .host, _ | _, none => t
  | _, some x =>
    .seq [.prim "$CHARGE" [.prim "$SIZE" [.lit (.sym "L"), lookupTerm x]], t]

/-- The heads of a `handler-case` clause that match every condition. -/
def matchesAll (head : Value) : Bool :=
  head == .sym "ERROR" || head == .sym "CONDITION" || head == .sym "T"

/-- The variable of a clause with the variable list `vars`, `""` if it has none. -/
def clauseVar (vars : List Value) : String :=
  match vars with
  | .sym y :: _ => y
  | _ => ""

/-- The clauses of a `handler-case` as one term, run where `ParamTree.hidden ++
"condition"` holds the condition: the body of the first that matches it, and
otherwise the same condition signalled again (KERNEL Part VIII, #815). The Skin's
`$K-CLAUSE-P` decides for a head that names a type or a protocol. The shape of a
clause matters only when it is reached. -/
def clauseTerms (s : Store) (tr : Value → Term) (condition : Term) : List Value → Term
  | [] => .prim "ERROR" [condition]
  | c :: cs =>
    match properList s c with
    | some (head :: vars :: body) =>
      let run : Term :=
        match properList s vars with
        | some vs => .let_ [(clauseVar vs, condition)] (.seq (body.map tr))
        | none => malformed "HANDLER-CASE"
      if matchesAll head then run
      else
        match head with
        | .sym _ =>
          .ite (.app (.prim "ENVIRONMENT-LOOKUP" [.quote (.sym "$K-CLAUSE-P"), .lit (.loc mainRoot)])
            [.lit head, condition]) run (clauseTerms s tr condition cs)
        | _ => clauseTerms s tr condition cs
    | some _ => errTerm "handler-case clause must be (head (var) body...)"
    | none => malformed "HANDLER-CASE"

/-- The one clause of Core's `handle` for the clauses of a `handler-case`. A first
clause that matches everything is that clause itself. -/
def handlerClause (s : Store) (tr : Value → Term) (clauses : List Value) : String × String × Term :=
  let all := (ParamTree.hidden ++ "condition")
  let chain := ("ERROR", all, clauseTerms s tr (lookupTerm all) clauses)
  match clauses with
  | c :: _ =>
    match properList s c with
    | some (head :: vars :: body) =>
      match matchesAll head, properList s vars with
      | true, some vs => ("ERROR", clauseVar vs, .seq (body.map tr))
      | _, _ => chain
    | _ => chain
  | [] => chain

/-- The term of a special form `x` applied to the operands `args` (a proper
list, as written `ops`), sub-forms translated by `tr`, or by `free` where a form costs nothing;
`rest` says whether a call of a `lambda` pays for its rest list, which the
function that expands a call (`formTermFor` with `parts`) does not;
`none` if `x` is not a special form.
Translated: `quote`, `if`, `progn`, `lambda`, `vau`, `let`, `let*`,
`catch`, `throw`, `unwind-protect`, `and`, `or`, `cond`, `setq`, `function`,
`handler-case`, `with-fuel`, and `with-capabilities` of a quoted list (the names of
Core's `fence` are part of the term): the forms with a direct Core term.
`with-capabilities` of a computed list is an ordinary operator, which the
Skin defines. Any other name is an
ordinary operator, so the Skin can bind a surface form (`def`, `while`,
`defmacro`, …) to an operative (#1017). -/
def specialTerm (s : Store) (p : Payer) (rest : Bool) (tr free : Value → Term) (x : String)
    (ops : Value) (args : List Value) : Option Term :=
  let body (forms : List Value) : Term :=
    if forms.length < 2 then .seq (forms.map tr) else p.pay (.seq (forms.map tr))
  let sourced (t : Term) : Term :=
    match p with
    | .host => t
    | _ => withSource ops t
  match x with
  | "QUOTE" =>
    match args with
    | [d] => some (.lit d)
    | _ => some (errTerm "quote takes exactly one argument" .arity)
  | "IF" =>
    match args with
    | [c, a, b] => some (.ite (tr c) (tr a) (tr b))
    | _ => some (errTerm
        "IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS" .arity)
  | "PROGN" => some (.seq (args.map tr))
  | "LAMBDA" =>
    match args with
    | ps :: forms =>
      match paramsOf s ps with
      | some (xs, r) =>
        some (p.names (listParts s (s.nextFree + 1) ps).1.length
          (match (xs ++ r.toList).findSome? (ParamTree.constant "lambda"),
              ParamTree.duplicate [] (xs ++ r.toList) with
          | some m, _ => errTerm m
          | none, some x => errTerm s!"duplicate parameter {symbolText x} in lambda parameter list"
          | none, none => lambdaTerm (dynamicNames s) xs r
              (sourced (if rest then p.restBody r (body forms) else body forms))))
      | none => some (malformed "LAMBDA")
    | [] => some (malformed "LAMBDA")
  | "VAU" | "$VAU" =>
    match args with
    | ps :: forms =>
      match properList s ps with
      | some [o, e] => some (vauTerm s o e (sourced (body forms)))
      | _ => some (errTerm
          "vau parameter list must have exactly two symbols: (operands-param env-param)")
    | [] => some (errTerm "vau requires at least a parameter list" .arity)
  | "LET" | "LET*" =>
    match args with
    | bs :: b :: forms =>
      match (properList s bs).bind (bindingsOf s tr) with
      | some written =>
        let binds := allowedBinds x written
        let bodyT := body (b :: forms)
        if x = "LET" then
          let dyns := dynamicNames s
          some (bindTerm dyns (laterWins dyns binds) bodyT)
        else some (letStarTerm (dynamicNames s) bodyT binds)
      | none => some (malformed x)
    | _ => some (malformed x .arity)
  | "CATCH" =>
    match args with
    | tag :: body => some (.catch (tr tag) (.seq (body.map tr)))
    | [] => some (malformed "CATCH")
  | "THROW" =>
    match args with
    | [tag, v] => some (.throw (tr tag) (tr v))
    | _ => some (malformed "THROW")
  | "UNWIND-PROTECT" =>
    match args with
    | [e] => some (.unwindProtect (tr e) (.seq []))
    -- One term for each cleanup form: an error in one does not stop the next.
    | e :: cleanup => some ((cleanup.map tr).foldl .unwindProtect (tr e))
    | [] => some (malformed "UNWIND-PROTECT" .arity)
  | "AND" => some (andTerm (args.map tr))
  | "OR" => some (orTerm (args.map tr))
  | "COND" =>
    some (condTerm (args.map fun c =>
      match properList s c with
      | some (t :: body) => some (tr t, body.map tr)
      | _ => none))
  | "SETQ" =>
    if args.length % 2 = 1 then some (errTerm "SETQ requires an even number of arguments" .arity)
    else some (setqTerm x tr args)
  | "FUNCTION" =>
    match args with
    | [f] => some (free f)
    | _ => some (errTerm "function takes exactly one argument" .arity)
  | "HANDLER-CASE" =>
    match args with
    | e :: clause :: clauses => some (.handle (tr e) [handlerClause s tr (clause :: clauses)])
    | _ => some (errTerm
        "handler-case takes an expression and one or more (head (var) ...) clauses")
  | "WITH-FUEL" =>
    match args with
    | budget :: body => some (.withFuel (tr budget) (.seq (body.map tr)))
    | _ => some (errTerm "with-fuel requires a budget and body" .arity)
  | "WITH-CAPABILITIES" =>
    match args with
    | caps :: body =>
      match (properList s caps).getD [] with
      | [.sym "QUOTE", names] =>
        match (properList s names).bind symsOf with
        | some cs => some (p.pay (.fence cs (.seq (body.map tr))))
        | none => some (malformed x)
      | _ => none
    | [] => some (malformed x)
  | _ => none

/-- The operator `h` of a call that `p` pays for: a form like any other
(translated by `tr`), but a symbol is an `operatorTerm`, and the name of a
special form costs nothing. -/
def operator (p : Payer) (tr : Value → Term) (h : Value) : Term :=
  match h with
  | .sym x =>
    if x.startsWith ":" then tr h
    else if skinForms.contains x then operatorTerm x
    else p.pay (operatorTerm x)
  | _ => tr h

/-- The term of a record that marks code (#814, `Lamedh.Expand`), its forms
translated by `tr`, or by `free` where a form costs nothing; `none` for any other
record. The calls in it are `p`'s.

- A site whose expansion is there is that expansion, as long as the name still
  has the value that was expanded; otherwise the Skin's operative in the site
  runs it, and expands again.
- A call that contains sites gives an operator that takes forms the operands
  as written, and any other operator those with the sites. The head is a
  symbol, so to evaluate it twice has no effect.
- A `lambda` or `vau` is the special form with the sites, and holds what was
  written (`withSource`).
- A computed call is handed to one of the Skin's operatives.
- A callee is its variable, unless `$LATE-P` finds that it names one of the
  global macros: then the Skin's operative in the record signals the error. -/
def codeTerm (s : Store) (p : Payer) (rest : Bool) (tr free : Value → Term) (b : String) (vs : List Value) :
    Option Term :=
  if b = siteBrand then
    match vs with
    | [.loc a] =>
      match s.cells a with
      | some (.array _ #[.sym x, m, form, valid, _, _, runner]) =>
        let run := Term.dispatchV p (.lit runner) (.loc a)
        some (match valid with
          | .nil => run
          | _ =>
            .ite (.prim "EQ" [lookupTerm x, .lit m])
              (tr form) run)
      | _ => none
    | _ => none
  else if b = callBrand then
    match vs with
    | [h, written, scanned] =>
      some (.ite (.prim "$TAKES-FORMS-P" [operator p tr h]) (.dispatchV p (operator .host free h) written)
        (.dispatchV p (free h) scanned))
    | _ => none
  else if b = lambdaBrand then
    match vs with
    | [.sym x, written, scanned] =>
      (properList s scanned).bind (specialTerm s p rest tr free x written)
    | _ => none
  else if b = computedBrand then
    match vs with
    | [op, ops] => some (.dispatchV p (.lit op) ops)
    | _ => none
  else if b = calleeBrand then
    match vs with
    | [.sym x, late] =>
      some (.ite (.prim "$LATE-P" [.lit (.sym x), lookupTerm x, .lit (.loc mainRoot)])
        (.dispatchV p (.lit late) (.sym x)) (operatorTerm x))
    | _ => none
  else none

/-- The Core term that evaluates the form `v`, a value, within depth `k`, paid
for by `p` (`docs/fuel.md`, "Step price"; #809):
the meaning of `eval` on a form, and of each operand of an applicative
reached by `dispatch`. It is the run-time counterpart of the elaborator,
for the forms that need no static context, and it is translated from the
value itself, so a quoted datum or a self-evaluating atom in the form is
that very value (`Term.lit`), not a copy:

- a symbol is read **by name** in the environment the term runs in
  (`lookupTerm`), along the frame chain to the root, where the globals
  are; this is why frames keep their names. A keyword (a symbol whose name
  starts with `:`) evaluates to itself (KERNEL Part VI);
- every other atom (an integer, `NIL`, a string, and a closure, operative,
  primitive, environment or condition) evaluates to itself;
- a cons whose head is a special form is translated by `specialTerm`, and a
  record that marks code by `codeTerm`;
- any other cons is an application whose operator kind is unknown:
  `dispatchV` of the operator's form and the form's own operand list.

Variables in a translated `lambda`, `vau` or `let` are read by name too,
so their frames' names (`Cell.env`) are what binds them. A `let`, `let*` or
`lambda` whose binder was declared dynamic by the time the form is
translated (`dynamicNames`, #1020) uses `dynbind`. No frame then holds the
name, so reading and assigning it by name reach its root cell. A closure or
body translated before the declaration keeps its lexical binding (#819). `or` and a body-less `cond` clause use `orElse`, so
no frame is added and `the-environment` inside them is the caller's.
`formTerm` is total and
allocates nothing, so a form's errors are signalled in evaluation order.
Every cons field points to an earlier location, so depth
`s.nextFree + 1` suffices. -/
def formTermFor (s : Store) : Nat → Payer → Value → Term
  | 0, _, _ => errTerm "core error: form nested too deeply"
  | k + 1, p, v =>
    let inner := p.inner
    let tr := formTermFor s k inner
    let free := formTermFor s k p.free
    p.pay <| match v with
    | .sym x => if x.startsWith ":" then .lit v else lookupTerm x
    | .loc l =>
      match s.cells l with
      | some (.cons h rest) =>
        match h with
        | .sym x =>
          match properList s rest with
          | some args =>
            match specialTerm s inner (p ≠ .parts) tr free x rest args with
            | some t => t
            | none => .dispatchV inner (operator inner tr h) rest
          | none =>
            .dispatchV inner (operator inner tr h) rest
        | _ => .dispatchV inner (if p = .operands then free h else tr h) rest
      | some (.record b vs) => (codeTerm s inner (p ≠ .parts) tr free b vs).getD (.lit v)
      | _ => .lit v
    | _ => .lit v

/-- `formTermFor` whoever the store says pays (`Store.payer`). -/
def formTerm (s : Store) (k : Nat) (v : Value) : Term := formTermFor s k s.payer v

/-- `eval` of the value `x` in `ρ`, through `ev`: the term `formTerm` of it. -/
def evalValue (ev : Store → Env → Term → Outcome) (ρ : Env) (x : Value) (s : Store) :
    Outcome :=
  ev s ρ (formTerm s (s.nextFree + 1) x)

/-- Apply a D3 primitive in `ρ`, through `ev` for `eval` (KERNEL Part VI,
Part XI; `src/evaluator/apply.rs`). The environment primitives are given
here, the others by `Prim.apply`:

- `(eval x)` evaluates `x` in `ρ`, `(eval x e)` in `e` (`evalValue`); the
  form is evaluated at the evaluator's current bound, as one more `eval`
  step. Like the reference, this is not a tail call.
- `(the-environment)` is `ρ` itself, so two calls in one frame are `EQ`.
- `(make-environment)` is a fresh world (`makeRoot`) whose standing grant
  is empty (KERNEL Part IX); `(make-environment e)` a fresh, empty child
  frame of `e`, sharing `e`'s root, globals and grant.
- `(environment-lookup sym e)` is the first binding of `sym` along `e`'s
  frame chain, the root included: `(eval 'sym e)` in the reference.
- `(environment-set! sym v e)` assigns `v` to the first binding of `sym`
  along `e`'s frame chain, or binds it in `e`'s own frame when there is
  none, and returns `v`: `(eval '(setq sym v) e)` in the reference.
- `(feature-enabled-p name)` is whether `ρ`'s standing grant and the fences
  in force both allow the capability `name`. Core has no list of capability
  names; the Skin restricts it to the reference's.
- `(environment-define sym v e)` binds `sym` to `v` in `e`'s own frame,
  overwriting a binding there or adding one after the others (so lexical
  positions do not move), and returns `sym`: `(eval '(def sym v) e)` in
  the reference, or `(define ((sym v)))` in a child frame.

Arity and type messages are the reference's for `eval`,
`the-environment` and `make-environment`; the reference has no
`environment-lookup`/`environment-define`, so theirs follow its wording. -/
def applyPrim (ev : Store → Env → Term → Outcome) (ρ : Env) (p : Prim) (vs : List Value)
    (s : Store) : Outcome :=
  match p with
  | .eval =>
    match vs with
    | [x] => evalValue ev ρ x s
    | [x, e] =>
      match envOf s e with
      | some l => evalValue ev l x s
      | none => raise s!"EVAL: second argument must be an environment, got {errVal s e}" s .type
    | _ => raise "eval takes 1 or 2 arguments" s .arity
  | .theEnvironment =>
    match vs with
    | [] => .ok (.loc ρ) s
    | _ => raise "the-environment takes no arguments" s .arity
  | .makeEnvironment =>
    match vs with
    | [] =>
      let (r, s₁) := makeRoot s (some [])
      .ok (.loc r) s₁
    | [e] =>
      match envOf s e with
      | some l =>
        let (f, s₁) := s.alloc (.env [] (childOf s l))
        .ok (.loc f) s₁
      | none => raise s!"MAKE-ENVIRONMENT: argument must be an environment, got {errVal s e}" s .type
    | _ => raise "make-environment takes 0 or 1 arguments" s .arity
  | .envLookup =>
    match vs with
    | [.sym x, e] =>
      match envOf s e with
      | some l =>
        match nameLookup s x (s.nextFree + 1) l with
        | some v => .ok v s
        | none => raise s!"unbound variable: {symbolText x}" s .unbound
      | none => raise s!"ENVIRONMENT-LOOKUP: expected an environment, got {errVal s e}" s .type
    | [x, _] => raise s!"ENVIRONMENT-LOOKUP: expected a symbol, got {errVal s x}" s .type
    | _ => raise "environment-lookup requires exactly 2 arguments" s .arity
  | .envDefine =>
    match vs with
    | [.sym x, v, e] =>
      match envOf s e with
      | some l =>
        match s.cells l with
        | some (.env bs k) => .ok (.sym x) (s.set l (.env (nameSet x v bs) k))
        | _ => raise s!"ENVIRONMENT-DEFINE: expected an environment, got {errVal s e}" s .type
      | none => raise s!"ENVIRONMENT-DEFINE: expected an environment, got {errVal s e}" s .type
    | [x, _, _] => raise s!"ENVIRONMENT-DEFINE: expected a symbol, got {errVal s x}" s .type
    | _ => raise "environment-define requires exactly 3 arguments" s .arity
  | .envSet =>
    match vs with
    | [.sym x, v, e] =>
      match envOf s e with
      | some l => assignByName s x v l
      | none => raise s!"ENVIRONMENT-SET!: expected an environment, got {errVal s e}" s .type
    | [x, _, _] => raise s!"ENVIRONMENT-SET!: expected a symbol, got {errVal s x}" s .type
    | _ => raise "environment-set! requires exactly 3 arguments" s .arity
  | .featureEnabledP =>
    match vs with
    | [v] =>
      match flagName "FEATURE-ENABLED-P" s v with
      | .ok c =>
        .ok (.ofBool (capAllowed s ρ (Datum.upperString c))) s
      | .error m => raise m s .type
    | _ => raise "feature-enabled-p requires exactly one argument" s .arity
  | p => p.apply vs s

/-- Apply the closure or primitive `fv` to evaluated arguments `vs`, called
from `ρ`, through `ev`: a closure binds its parameters in a fresh child of
its captured environment and runs its body there; a primitive is
`applyPrim`; anything else is "not a function" (KERNEL Part VI). -/
def applyPlain (ev : Store → Env → Term → Outcome) (ρ : Env) (fv : Value) (vs : List Value)
    (s : Store) : Outcome :=
  match fv with
  | .loc l =>
    match s.cells l with
    | some (.closure ps r body cenv) =>
      match bindParams s ps r vs with
      | some (bs, s₁) =>
        let (fr, s₂) := s₁.alloc (.env bs (childOf s₁ cenv))
        ev s₂ fr body
      | none => raise (arityMessage ps r vs) s .arity
    | some (.prim p) => applyPrim ev ρ p vs s
    | _ => raise (notAFunction s ρ fv) s .type
  | _ => raise (notAFunction s ρ fv) s .type

/-- The bindings of an operative's frame. The marker `#ignore` binds nothing. -/
def operativeFrame (o e : String) (ops : Value) (ρ : Env) : List (String × Value) :=
  if e = ignoreName then [(o, ops)] else [(o, ops), (e, .loc ρ)]

/-- Call an operative (KERNEL Part VI, `vau`): a fresh child of its
definition environment `cenv` binds `o` (position 0) to the operand list
`ops` and `e` (position 1) to the caller's environment `ρ` as a
first-class value (D9: the full environment, no attenuation, #777), unless
`e` is the marker `#ignore`; the body runs there, through `ev`. From `opapp` and `dispatch`, `ops` is a
fresh list built from the operand data on every call when `eval` is given
an unloaded `opapp`/`dispatch`; a loaded term (`Term.allocLits`) carries one
operand list per site (`opappV`, `dispatchV`), the same at every call
(#957). From a form evaluated at run time (`dispatchV`), `ops` is the
form's own operand list. -/
def callOperative (ev : Store → Env → Term → Outcome) (ρ : Env) (o e : String) (body : Term)
    (cenv : Env) (ops : Value) (s : Store) : Outcome :=
  let (fr, s₁) := s.alloc (.env (operativeFrame o e ops ρ) (childOf s cenv))
  ev s₁ fr body

/-- Call the operative `q` with the evaluated values `vs` as its operand
list, from `ρ`. -/
def callWithValues (ev : Store → Env → Term → Outcome) (ρ : Env) (q : Value) (vs : List Value)
    (s : Store) : Outcome :=
  match operativeOf s q with
  | some (o, e, body, cenv) =>
    let (ops, s₁) := allocList s vs
    callOperative ev ρ o e body cenv ops s₁
  | none => raise "core error: not an operative" s

/-- Apply `fv` to evaluated arguments `vs`, called from `ρ` (#776): an
operative, bare or wrapped, is called with the values as its operand list; an
unwrapped applicative is its closure or primitive; the rest is `applyPlain`. -/
def applyFn (ev : Store → Env → Term → Outcome) (ρ : Env) (fv : Value) (vs : List Value)
    (s : Store) : Outcome :=
  match valuesOperative s fv with
  | some (o, e, body, cenv) =>
    let (ops, s₁) := allocList s vs
    callOperative ev ρ o e body cenv ops s₁
  | none => applyPlain ev ρ (underlying s fv) vs s

/-- Apply the operator value `fv` to the operand list `ops`, called from
`ρ`, the kind tested at run time (D1): an operative receives `ops`
unevaluated (`callOperative`); an unwrapped applicative applies its closure
or primitive to the operands as they are; anything else is applied (`applyFn`) to the
operands evaluated left to right in `ρ`, each as the form it is
(`formTerm`). The operand list of an applicative must be proper. -/
def dispatchOn (ev : Store → Env → Term → Outcome) (ρ : Env) (fv ops : Value) (s : Store) :
    Outcome :=
  match operativeOf s fv with
  | some (o, e, body, cenv) => callOperative ev ρ o e body cenv ops s
  | none =>
    match listParts s (s.nextFree + 1) ops with
    | (args, .nil) =>
      if isUnwrapped s fv then applyFn ev ρ fv args s
      else match evalArgs (fun s t => ev s ρ t) s (args.map (formTerm s (s.nextFree + 1))) with
      | .ok vs s₁ =>
        match wrappedOf s fv with
        | some q => callWithValues ev ρ q vs s₁
        | none => applyFn ev ρ fv vs s₁
      | .stop o => o
    | (_, t) => raise s!"function call arguments must be a proper list, got tail {errVal s t}" s .type

/-! ## Literals are allocated once (#957)

The reference reads a quoted datum once, when the form is loaded, so every
evaluation of that `quote` yields the same value: `(progn (defun f () '(a))
(eq (f) (f)))` is `T`, for conses and strings alike, and an operative
called from one site receives the same operand list at each call.
`Term.allocLits s t` is the load step: it allocates, left to right and in
term order, the datum of every `quote` and the operand list of every
`opapp` and `dispatch`, and returns the term with those sites replaced by
`Term.lit v`, `Term.opappV f ops` and `Term.dispatchV f ops`. `evalTop`
runs it before `eval`, so evaluation of a loaded term never allocates a
literal. It runs once, before any bound is chosen, so it does not touch
the bound's monotonicity (T1, #922). -/

mutual
  /-- Allocate the literals of `t` in `s`; see "Literals are allocated
  once". -/
  def Term.allocLits (s : Store) : Term → Store × Term
    | .var x => (s, .var x)
    | .quote d =>
      let (v, s₁) := quoteDatum s d
      (s₁, .lit v)
    | .lambda ps r b =>
      let (s₁, b') := Term.allocLits s b
      (s₁, .lambda ps r b')
    | .vau o e b =>
      let (s₁, b') := Term.allocLits s b
      (s₁, .vau o e b')
    | .app f as =>
      let (s₁, f') := Term.allocLits s f
      let (s₂, as') := Term.allocLitsList s₁ as
      (s₂, .app f' as')
    | .opapp f ds =>
      let (s₁, f') := Term.allocLits s f
      let (ops, s₂) := quoteDatum s₁ (datumOfList ds)
      (s₂, .opappV f' ops)
    | .dispatch f ds =>
      let (s₁, f') := Term.allocLits s f
      let (ops, s₂) := quoteDatum s₁ (datumOfList ds)
      (s₂, .dispatchV .host f' ops)
    | .ite c a b =>
      let (s₁, c') := Term.allocLits s c
      let (s₂, a') := Term.allocLits s₁ a
      let (s₃, b') := Term.allocLits s₂ b
      (s₃, .ite c' a' b')
    | .let_ bs b =>
      let (s₁, bs') := Term.allocLitsPairs s bs
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .let_ bs' b')
    | .letrec bs b =>
      let (s₁, bs') := Term.allocLitsPairs s bs
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .letrec bs' b')
    | .set x e =>
      let (s₁, e') := Term.allocLits s e
      (s₁, .set x e')
    | .seq ts =>
      let (s₁, ts') := Term.allocLitsList s ts
      (s₁, .seq ts')
    | .dynbind bs b =>
      let (s₁, bs') := Term.allocLitsPairs s bs
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .dynbind bs' b')
    | .catch a b =>
      let (s₁, a') := Term.allocLits s a
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .catch a' b')
    | .throw a b =>
      let (s₁, a') := Term.allocLits s a
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .throw a' b')
    | .unwindProtect a b =>
      let (s₁, a') := Term.allocLits s a
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .unwindProtect a' b')
    | .handle b cs =>
      let (s₁, b') := Term.allocLits s b
      let (s₂, cs') := Term.allocLitsClauses s₁ cs
      (s₂, .handle b' cs')
    | .fence caps b =>
      let (s₁, b') := Term.allocLits s b
      (s₁, .fence caps b')
    | .prim p as =>
      let (s₁, as') := Term.allocLitsList s as
      (s₁, .prim p as')
    | .lit v => (s, .lit v)
    | .dispatchV p f ops =>
      let (s₁, f') := Term.allocLits s f
      (s₁, .dispatchV p f' ops)
    | .opappV f ops =>
      let (s₁, f') := Term.allocLits s f
      (s₁, .opappV f' ops)
    | .orElse a b =>
      let (s₁, a') := Term.allocLits s a
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .orElse a' b')
    | .step a =>
      let (s₁, a') := Term.allocLits s a
      (s₁, .step a')
    | .withFuel a b =>
      let (s₁, a') := Term.allocLits s a
      let (s₂, b') := Term.allocLits s₁ b
      (s₂, .withFuel a' b')
  termination_by structural t => t

  def Term.allocLitsList (s : Store) : List Term → Store × List Term
    | [] => (s, [])
    | t :: ts =>
      let (s₁, t') := Term.allocLits s t
      let (s₂, ts') := Term.allocLitsList s₁ ts
      (s₂, t' :: ts')

  def Term.allocLitsPairs (s : Store) : List (String × Term) → Store × List (String × Term)
    | [] => (s, [])
    | (x, t) :: bs =>
      let (s₁, t') := Term.allocLits s t
      let (s₂, bs') := Term.allocLitsPairs s₁ bs
      (s₂, (x, t') :: bs')

  def Term.allocLitsClauses (s : Store) :
      List (String × String × Term) → Store × List (String × String × Term)
    | [] => (s, [])
    | (c, x, t) :: bs =>
      let (s₁, t') := Term.allocLits s t
      let (s₂, bs') := Term.allocLitsClauses s₁ bs
      (s₂, (c, x, t') :: bs')
end

/-! ## The evaluator -/

/-- Evaluate `t` in environment `ρ` and store `s`, within bound `n`.

`catch`, `throw` and `unwind-protect` (L5, #915) evaluate every subterm at
`n`, like the rest:

- `(catch tag e)` evaluates `tag`, then `e`. A throw out of `e` whose tag
  is `valueEq` (`EQUAL`, KERNEL Part VI) to the catch's tag value yields
  the thrown value; any other throw, and every error, passes on. An error
  or throw while evaluating `tag` passes on and `e` is not evaluated.
- `(throw tag e)` evaluates `tag`, then `e`, and delivers
  `.throw tagValue value`. An unmatched throw reaches the top level as a
  `.throw` outcome, not a condition (KERNEL Part VIII).
- `(unwind-protect e cleanup)` evaluates `e`; if that delivers a value, an
  error or a throw, it evaluates `cleanup` in the store `e` left, discards
  the cleanup's value, error or throw, and delivers `e`'s outcome with the
  store the cleanup left (`afterCleanup`). A throw or error out of the
  cleanup does not replace the pending outcome (KERNEL Part VI), except
  the exhaustion of a budget (docs/fuel.md, F4), as in the reference.

**Running out of the bound.** If `e` runs out, the cleanup is not run and
the form runs out: an `outOfFuel` outcome carries no store to run it in.
If the cleanup runs out, the form runs out too, rather than discarding
that outcome like the others: discarding it would make the delivered
store depend on the bound (a larger bound would complete the cleanup's
effects), which would break bound monotonicity (T1, #922). `outOfFuel` is
Lean's totality measure, not a Lamedh outcome (D11), so neither choice is
observable in Lamedh.

`dynbind`, `handle` and `fence` (L6, #916) also evaluate every subterm at
`n`, and pass an `outOfFuel` on unchanged (`mapStore`), never replacing or
discarding it:

- `(dynbind ((x e)…) body)` evaluates every initializer in order in `ρ`
  (non-tail; an error or throw there installs nothing and passes on),
  then installs the bindings in order on the dynamic cells, each by saving
  the cell's contents and writing the new value (`dynInstall`), evaluates
  `body` in `ρ`, and delivers its value, error or throw with the saved
  contents put back, last binding first (`dynRestore`). A cell that had
  no contents has none again. KERNEL Part VI: restored "when the form
  exits by any path"; an assignment to the cell inside the body is undone
  too. `body` is a tail position in the reference (#811); with a bound
  instead of a stack, tail position is not observable here.
- `(handle e clauses)` evaluates `e`. A value or throw passes on: throws
  are not conditions (KERNEL Part VIII). An error is handled by the first
  clause of class `ERROR` (D8; a clause of another class never matches;
  `clauseTerms` puts the other heads of `handler-case` into its body): its body is evaluated, non-tail,
  in a fresh frame whose parent is `ρ` and whose one binding is the
  clause's variable, bound to the condition value. With no such clause the
  error passes on.
- `(fence caps body)` evaluates `body` in `ρ` with the mask narrowed to
  `attenuate caps` of the current one (D11: capabilities only, no step
  budget; a fence never widens), and delivers its outcome with the
  caller's mask and the caller's condition flags put back (#1001: no flag
  change inside a fence leaks out, whether the body returns, errors or
  throws; the body sees the caller's flags). A gated operation consults the mask through
  `requireCap`, and a denial is an ordinary error (D11). No D3 primitive is
  gated, so within the Core subset a fence is transparent: the mask is
  observable only through `requireCap`, which a later gated primitive
  calls, and which also consults the standing grant of the current
  environment's root.

`step` and `withFuel` (#809) are internal, the images of the forms of a program
and of `with-fuel`. A step is charged before its form runs; if the budget cannot
pay, the form does not run and the outcome is a throw to the budget's tag, which
the cleanup forms of `unwind-protect` see and no `handle` does. The body of
`withFuel` is not a tail position.

`vau`, `opapp` and `dispatch` (L7, #917) evaluate the operator at `n` and
the operative's body, or the applicative's operands and body, at `n`; see
"Operatives and run-time evaluation" above. -/
def eval : Nat → Store → Env → Term → Outcome
  | 0, _, _, _ => .outOfFuel
  | n + 1, s, ρ, t =>
    match t with
    | .var x => lookup s ρ x
    | .quote d =>
      let (v, s₁) := quoteDatum s d
      .ok v s₁
    | .lambda ps r body =>
      let (l, s₁) := s.alloc (.closure ps r body ρ)
      .ok (.loc l) s₁
    | .ite c a b =>
      match eval n s ρ c with
      | .ok .nil s₁ => eval n s₁ ρ b
      | .ok _ s₁ => eval n s₁ ρ a
      | o => o
    | .seq ts => evalSeq (fun s t => eval n s ρ t) s ts
    | .set x e =>
      match eval n s ρ e with
      | .ok v s₁ => assign s₁ ρ x v
      | o => o
    | .let_ bs body =>
      match evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) with
      | .ok vs s₁ =>
        let (f, s₂) := s₁.alloc (.env (bs.map Prod.fst |>.zip vs) (childOf s₁ ρ))
        eval n s₂ f body
      | .stop o => o
    | .letrec bs body =>
      let (f, s₁) := s.alloc (.env (bs.map (fun b => (b.1, Value.nil))) (childOf s ρ))
      match evalInits (fun s t => eval n s f t) f 0 s₁ bs with
      | .ok _ s₂ => eval n s₂ f body
      | .stop o => o
    | .prim name args =>
      match Prim.ofName name with
      | some p =>
        match evalArgs (fun s t => eval n s ρ t) s args with
        | .ok vs s₁ => applyPrim (fun s ρ t => eval n s ρ t) ρ p vs s₁
        | .stop o => o
      | none => raise s!"core error: unknown primitive {name}" s
    | .app f args =>
      match eval n s ρ f with
      | .ok fv s₁ =>
        match evalArgs (fun s t => eval n s ρ t) s₁ args with
        | .ok vs s₂ => applyFn (fun s ρ t => eval n s ρ t) ρ fv vs s₂
        | .stop o => o
      | o => o
    | .vau o e body =>
      let (l, s₁) := s.alloc (.operative o e body ρ)
      .ok (.loc l) s₁
    | .opapp f ds =>
      match eval n s ρ f with
      | .ok fv s₁ =>
        match operativeOf s₁ fv with
        | some (o, e, body, cenv) =>
          let (ops, s₂) := quoteDatum s₁ (datumOfList ds)
          callOperative (fun s ρ t => eval n s ρ t) ρ o e body cenv ops s₂
        | none => raise s!"core error: opapp operator is not an operative: {errVal s₁ fv}" s₁
      | o => o
    | .dispatch f ds =>
      match eval n s ρ f with
      | .ok fv s₁ =>
        let (ops, s₂) := quoteDatum s₁ (datumOfList ds)
        dispatchOn (fun s ρ t => eval n s ρ t) ρ fv ops s₂
      | o => o
    | .opappV f ops =>
      match eval n s ρ f with
      | .ok fv s₁ =>
        match operativeOf s₁ fv with
        | some (o, e, body, cenv) =>
          callOperative (fun s ρ t => eval n s ρ t) ρ o e body cenv ops s₁
        | none => raise s!"core error: opapp operator is not an operative: {errVal s₁ fv}" s₁
      | o => o
    | .dispatchV p f ops =>
      match eval n s ρ f with
      | .ok fv s₁ => dispatchOn (fun s ρ t => eval n s ρ t) ρ (s₁.priced p fv) ops (s₁.payAs p)
      | o => o
    | .lit v => .ok v s
    | .orElse a b =>
      match eval n s ρ a with
      | .ok .nil s₁ => eval n s₁ ρ b
      | o => o
    | .step a =>
      match s.charge 1 with
      | (s₁, true) => eval n s₁ ρ a
      | (s₁, false) => .throw s₁.budget.tag .nil s₁
    | .withFuel a b =>
      match eval n s ρ a with
      | .ok v s₁ =>
        match budgetOf v with
        | some u => leaveFence s₁.budget (s₁.budget.grant u) (eval n (s₁.enterFence u) ρ b)
        | none => raise s!"with-fuel: budget must be a non-negative integer, got {errVal s₁ v}" s₁ (numberClass v)
      | o => o
    | .catch tag body =>
      match eval n s ρ tag with
      | .ok tv s₁ =>
        match eval n s₁ ρ body with
        | .throw t v s₂ => if valueEq (s₂.nextFree + 1) s₂ tv t then .ok v s₂ else .throw t v s₂
        | o => o
      | o => o
    | .throw tag val =>
      match eval n s ρ tag with
      | .ok tv s₁ =>
        match eval n s₁ ρ val with
        | .ok v s₂ => .throw tv v s₂
        | o => o
      | o => o
    | .unwindProtect body cleanup =>
      match eval n s ρ body with
      | .ok v s₁ => afterCleanup (.ok v) (eval n s₁ ρ cleanup)
      | .err c s₁ => afterCleanup (.err c) (eval n s₁ ρ cleanup)
      | .throw t v s₁ => afterCleanup (.throw t v) (eval n s₁ ρ cleanup)
      | .outOfFuel => .outOfFuel
    | .dynbind bs body =>
      match evalArgs (fun s t => eval n s ρ t) s (bs.map Prod.snd) with
      | .ok vs s₁ =>
        let (saved, s₂) := dynInstall ρ s₁ (bs.map Prod.fst |>.zip vs)
        mapStore (dynRestore ρ saved) (eval n s₂ ρ body)
      | .stop o => o
    | .handle body cs =>
      match eval n s ρ body with
      | .err c s₁ =>
        match handlerFor cs with
        | some (x, h) =>
          let (f, s₂) := s₁.alloc (.env [(x, c)] (childOf s₁ ρ))
          eval n s₂ f h
        | none => .err c s₁
      | o => o
    | .fence caps body =>
      mapStore (fun s' => { s' with mask := s.mask, flags := s.flags })
        (eval n { s with mask := attenuate caps s.mask } ρ body)

/-! ## The initial world -/

/-- The initial world: one primitive cell per D3 primitive (locations `0`
to `16`) and a root frame (location `17`) binding each primitive's name to
its cell and `T` to the symbol `T`, as the reference does, with every
capability granted (the CLI's default; `makeRoot`). -/
def World.init : Store × Env :=
  let (r, s) := makeRoot Store.empty none
  (s, r)

/-- Evaluate a closed term in the initial world within bound `n`. -/
def evalTop (n : Nat) (t : Term) : Outcome :=
  let p := t.allocLits World.init.1
  eval n p.1 World.init.2 p.2

end Lamedh
