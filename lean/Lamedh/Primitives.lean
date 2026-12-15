import Lamedh.Prim
import Lamedh.Value
import Lamedh.Outcome
import Lamedh.Printer

/-!
# Semantics of the mechanized primitives

`Prim.apply p args s` is the outcome of applying primitive `p` to the
already evaluated `args` in store `s` (D3, D7, D8; KERNEL Parts IV, V,
VIII; the Rust reference `src/evaluator/builtins_core.rs`, `apply.rs`,
`builtins_extra.rs`, `intrinsics.rs`).

- `cons` allocates a fresh cell; `car`/`cdr` of `NIL` is `NIL`, of any
  other non-cons an error. Every arity is exact (`cons` 2, the rest 1).
- `eq` is identity on cons cells (two separately allocated conses are not
  `EQ`) and on environments; value equality on integers, symbols and
  strings; equality of the operation on primitives; parameter lists, body
  and the identical captured environment on closures and operatives;
  message text and data, structurally and recursively, on conditions
  (KERNEL Part IV). Different kinds are never `EQ`.
- `+ - *` are on 64-bit two's complement integers and wrap modulo 2^64
  (KERNEL Part V); `(+)` is 0, `(*)` is 1, `(- a)` negates, `(- a b ...)`
  folds left, `(-)` is an error. Every operand is checked before the
  result is computed, so any non-integer operand is an error.
- `<` and `=` take two or more operands and are chains over adjacent
  pairs, left to right, stopping at the first pair that fails; a pair with
  a non-integer operand is an error, a later one is never examined.
  `<` is signed.
- `error` signals a condition: `(error)` has message `"Error"` and data
  `NIL`; `(error c)` with `c` a condition re-signals `c`; `(error m [d]
  ...)` has data `d` (or `NIL`), later arguments ignored, and message `m`
  if `m` is a string, otherwise the printed text of `m` (always a string,
  D8).
- A native failure (arity, type) signals a condition with a message and
  `NIL` data (KERNEL Part VIII). The message is the reference's text
  exactly, case and irritant included, checked by the `#guard`s in
  `LamedhTest/Primitives.lean`: an arity error is `car requires exactly one
  argument` (the primitive's lower-case name; `lessp requires at least 2
  args` for `<`; `lambda expected 1 arguments, got N` for `null`, which the
  reference defines as a one-parameter lambda); a type error is `CAR:
  expected a list, got X` and `+: expected a number, got X` (`LESSP` for
  `<`), with `X` the offending operand printed by the reference's `err_val`
  (`errVal`: the PRIN1 text, cut to 57 characters and `...` when it is
  longer than 60); `=` on exactly two operands says `=: expected numeric
  arguments, got X and Y`, on more it names the first bad operand of the
  failing pair as `=: expected a number, got X`.

Not modelled: the `OVERFLOW` flag that the reference sets on wraparound
(no D3 primitive reads it), and floats and characters (not in the D7 value
domain). Truth is "not `NIL`"; the true value returned is the symbol `T`.
-/
namespace Lamedh

def Value.t : Value := .sym "T"

def Value.ofBool (b : Bool) : Value := if b then .t else .nil

/-- Signal a native error: a condition with message `msg` and `NIL` data
(KERNEL Part VIII). -/
def raise (msg : String) (s : Store) : Outcome :=
  let (c, s₁) := s.alloc (.condition msg .nil)
  .err (.loc c) s₁

/-! ## Equality

Every cons and condition field of a cell built by `Store.alloc` points to an
earlier location, and no D3 primitive mutates a cell, so a path through
fields from a location visits at most `s.nextFree` locations. The `Nat`
arguments below bound that walk: Lean's totality measure only (D11), never
Lamedh fuel. `valueEq` spends one step per location and one on the final
atom, so `s.nextFree + 1` suffices. `printValue`/`printTail` spend up to two
per location (the element and the rest of the list) and one on a final
atom, so `2 * s.nextFree + 2` suffices. On a store built by `alloc` neither
runs out; if one does, equality answers `false` and printing writes
`...`. -/

/-- The reference's value equality (`PartialEq for LispVal`, KERNEL Part
IV): structural on conses and on conditions (message text and data),
value equality on integers, symbols and strings, operation on primitives,
parameter lists, body and the identical captured environment on closures
and operatives, identity on environments. Different kinds are never
equal. It is `EQUAL` on Core values, and `EQ` everywhere except on two
conses. -/
def valueEq : Nat → Store → Value → Value → Bool
  | 0, _, _, _ => false
  | n + 1, s, a, b =>
    match a, b with
    | .int x, .int y => x == y
    | .sym x, .sym y => x == y
    | .nil, .nil => true
    | .loc m, .loc k =>
      if m = k then true
      else
        match s.cells m, s.cells k with
        | some (.cons a₁ d₁), some (.cons a₂ d₂) => valueEq n s a₁ a₂ && valueEq n s d₁ d₂
        | some (.str x), some (.str y) => x == y
        | some (.prim p), some (.prim q) => p == q
        | some c@(.closure ..), some d@(.closure ..) => c == d
        | some c@(.operative ..), some d@(.operative ..) => c == d
        | some (.condition m₁ d₁), some (.condition m₂ d₂) => m₁ == m₂ && valueEq n s d₁ d₂
        | _, _ => false
    | _, _ => false

/-- Is `v` a cons in `s`? -/
def isCons (s : Store) : Value → Bool
  | .loc n =>
    match s.cells n with
    | some (.cons ..) => true
    | _ => false
  | _ => false

/-- The `EQ` relation of KERNEL Part IV on Core values: identity on two
conses (so two separately allocated conses are never `EQ`), `valueEq`
otherwise, so conditions compare structurally and recursively, their
cons data by structure. -/
def eqValue (s : Store) (a b : Value) : Bool :=
  match a, b with
  | .loc m, .loc k => if isCons s a && isCons s b then m = k else valueEq (s.nextFree + 1) s a b
  | _, _ => valueEq 1 s a b

/-! ## Printing a condition message

`(error m ...)` with a non-string `m` takes as its message the reference's
printed text of `m`: `prin1` in `Lamedh/Printer.lean`, the one printer. -/

/-- The message text of `(error m ...)`: a string's own text, otherwise the
printed value. -/
def messageText (s : Store) (m : Value) : String :=
  match m with
  | .loc l =>
    match s.cells l with
    | some (.str x) => x
    | _ => prin1 s m
  | _ => printValue 1 s m

/-- The reference's `err_val`: the PRIN1 text of an irritant, cut to its
first 57 characters and `...` when longer than 60 characters. -/
def errVal (s : Store) (v : Value) : String :=
  let t := prin1 s v
  if t.length > 60 then String.ofList (t.toList.take 57) ++ "..." else t

/-- The first operand that is not an integer, if any. -/
def firstNonInt : List Value → Option Value
  | [] => none
  | .int _ :: vs => firstNonInt vs
  | v :: _ => some v

/-- The integers of an operand list, or `none` if any operand is not one. -/
def intsOf : List Value → Option (List (BitVec 64))
  | [] => some []
  | .int x :: vs =>
    match intsOf vs with
    | some xs => some (x :: xs)
    | none => none
  | _ :: _ => none

/-- A comparison chain from `prev` over the remaining operands: `ok b`
with the chain's truth, or `error (x, y)` with the first compared pair that
has a non-integer operand. Stops at the first pair that fails. -/
def chainFrom (rel : BitVec 64 → BitVec 64 → Bool) (prev : Value) :
    List Value → Except (Value × Value) Bool
  | [] => .ok true
  | v :: vs =>
    match prev, v with
    | .int x, .int y => if rel x y then chainFrom rel v vs else .ok false
    | _, _ => .error (prev, v)

/-- The operand of a failing pair that the reference reports: the left one
unless it is an integer. -/
def badOf : Value × Value → Value
  | (.int _, y) => y
  | (x, _) => x

/-- `<`: arity text `lessp requires at least 2 args`, type text
`LESSP: expected a number, got X`. -/
def lessChain (args : List Value) (s : Store) : Outcome :=
  match args with
  | a :: b :: rest =>
    match chainFrom (fun x y => BitVec.slt x y) a (b :: rest) with
    | .ok r => .ok (.ofBool r) s
    | .error p => raise s!"LESSP: expected a number, got {errVal s (badOf p)}" s
  | _ => raise "lessp requires at least 2 args" s

/-- `=`: two operands that fail say `=: expected numeric arguments, got X
and Y`; longer chains name the failing pair's first bad operand. -/
def numEqChain (args : List Value) (s : Store) : Outcome :=
  match args with
  | a :: b :: rest =>
    match chainFrom (fun x y => x == y) a (b :: rest) with
    | .ok r => .ok (.ofBool r) s
    | .error p =>
      match rest with
      | [] => raise s!"=: expected numeric arguments, got {errVal s p.1} and {errVal s p.2}" s
      | _ => raise s!"=: expected a number, got {errVal s (badOf p)}" s
  | _ => raise "= requires at least two arguments" s

/-- `car` or `cdr` of one argument: `NIL` of `NIL`, the field of a cons,
an error otherwise. `lower` names the primitive in the arity text, `upper`
in the type text. -/
def carCdr (lower upper : String) (pick : Value → Value → Value)
    (args : List Value) (s : Store) : Outcome :=
  match args with
  | [.nil] => .ok .nil s
  | [v] =>
    match v with
    | .loc n =>
      match s.cells n with
      | some (.cons a d) => .ok (pick a d) s
      | _ => raise s!"{upper}: expected a list, got {errVal s v}" s
    | _ => raise s!"{upper}: expected a list, got {errVal s v}" s
  | _ => raise s!"{lower} requires exactly one argument" s

/-- Is `v` a condition in `s`? -/
def isCondition (s : Store) : Value → Bool
  | .loc n =>
    match s.cells n with
    | some (.condition ..) => true
    | _ => false
  | _ => false

/-- Apply a primitive to its evaluated arguments (D3). -/
def Prim.apply : Prim → List Value → Store → Outcome
  | .cons, args, s =>
    match args with
    | [a, d] =>
      let (n, s₁) := s.alloc (.cons a d)
      .ok (.loc n) s₁
    | _ => raise "cons requires exactly two arguments" s
  | .car, args, s => carCdr "car" "CAR" (fun a _ => a) args s
  | .cdr, args, s => carCdr "cdr" "CDR" (fun _ d => d) args s
  | .eq, args, s =>
    match args with
    | [a, b] => .ok (.ofBool (eqValue s a b)) s
    | _ => raise "eq requires exactly two arguments" s
  | .atom, args, s =>
    match args with
    | [v] => .ok (.ofBool !(isCons s v)) s
    | _ => raise "atom requires exactly one argument" s
  | .null, args, s =>
    match args with
    | [.nil] => .ok .t s
    | [_] => .ok .nil s
    | _ => raise s!"lambda expected 1 arguments, got {args.length}" s
  | .add, args, s =>
    match intsOf args with
    | some xs => .ok (.int (xs.foldl (· + ·) 0)) s
    | none => raise s!"+: expected a number, got {errVal s ((firstNonInt args).getD .nil)}" s
  | .mul, args, s =>
    match intsOf args with
    | some xs => .ok (.int (xs.foldl (· * ·) 1)) s
    | none => raise s!"*: expected a number, got {errVal s ((firstNonInt args).getD .nil)}" s
  | .sub, args, s =>
    match intsOf args with
    | some [] => raise "- requires at least one argument" s
    | some [x] => .ok (.int (0 - x)) s
    | some (x :: xs) => .ok (.int (xs.foldl (· - ·) x)) s
    | none => raise s!"-: expected a number, got {errVal s ((firstNonInt args).getD .nil)}" s
  | .lt, args, s => lessChain args s
  | .numEq, args, s => numEqChain args s
  | .error, args, s =>
    match args with
    | [] => raise "Error" s
    | v :: rest =>
      if isCondition s v then .err v s
      else
        let data :=
          match rest with
          | d :: _ => d
          | [] => .nil
        let (c, s₁) := s.alloc (.condition (messageText s v) data)
        .err (.loc c) s₁
  -- The environment primitives (`Prim.needsEnv`) are applied by
  -- `applyPrim` (`Lamedh.Eval`), which has the current environment and the
  -- evaluator; the evaluator never calls `Prim.apply` on them.
  | p@.eval, _, s | p@.theEnvironment, _, s | p@.makeEnvironment, _, s
  | p@.envLookup, _, s | p@.envDefine, _, s =>
    raise s!"core error: {p.name} needs the current environment" s

end Lamedh
