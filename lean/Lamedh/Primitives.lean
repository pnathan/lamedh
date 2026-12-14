import Lamedh.Prim
import Lamedh.Value
import Lamedh.Outcome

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
  message and data on conditions (KERNEL Part IV). Different kinds are
  never `EQ`.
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
  ...)` has message `m` and data `d` (or `NIL`), later arguments ignored.
- A native failure (arity, type) signals a condition whose message is a
  fresh string and whose data is `NIL` (KERNEL Part VIII). Message text is
  not part of the portable surface.

Not modelled: the `OVERFLOW` flag that the reference sets on wraparound
(no D3 primitive reads it), and floats and characters (not in the D7 value
domain). Truth is "not `NIL`"; the true value returned is the symbol `T`.
-/
namespace Lamedh

def Value.t : Value := .sym "T"

def Value.ofBool (b : Bool) : Value := if b then .t else .nil

/-- Signal a native error: a condition with a fresh string message and
`NIL` data (KERNEL Part VIII). -/
def raise (msg : String) (s : Store) : Outcome :=
  let (m, s₁) := s.alloc (.str msg)
  let (c, s₂) := s₁.alloc (.condition (.loc m) .nil)
  .err (.loc c) s₂

/-- `EQ` on two locations, given the relation to use on the fields of two
conditions. Equal locations are the same object. Distinct locations are
`EQ` only for the value-compared kinds: strings, primitives, closures and
operatives (whose captured environment is a location, compared as such),
and conditions. Distinct conses, environments and dangling locations are
never `EQ`. -/
def locEq (s : Store) (fieldEq : Value → Value → Bool) (m n : Nat) : Bool :=
  if m = n then true
  else
    match s.cells m, s.cells n with
    | some (.str x), some (.str y) => x == y
    | some (.prim p), some (.prim q) => p == q
    | some c@(.closure ..), some d@(.closure ..) => c == d
    | some c@(.operative ..), some d@(.operative ..) => c == d
    | some (.condition m₁ d₁), some (.condition m₂ d₂) => fieldEq m₁ m₂ && fieldEq d₁ d₂
    | _, _ => false

/-- `EQ` with condition fields compared by `Value` equality (identity on
locations). Used for the fields of a condition, so that `eqValue` is not
recursive. -/
def eqShallow (s : Store) : Value → Value → Bool
  | .int x, .int y => x == y
  | .sym x, .sym y => x == y
  | .nil, .nil => true
  | .loc m, .loc n => locEq s (fun a b => a == b) m n
  | _, _ => false

/-- The `EQ` relation of KERNEL Part IV on Core values. Condition fields
are compared with `eqShallow`: a string message by its text, a cons datum
by identity. (The reference compares condition data with its structural
`PartialEq`, so two conditions whose data are distinct but structurally
equal conses are `EQ` there and not here; no D3 primitive builds such a
pair except `error` itself.) -/
def eqValue (s : Store) : Value → Value → Bool
  | .int x, .int y => x == y
  | .sym x, .sym y => x == y
  | .nil, .nil => true
  | .loc m, .loc n => locEq s (eqShallow s) m n
  | _, _ => false

/-- Is `v` a cons in `s`? -/
def isCons (s : Store) : Value → Bool
  | .loc n =>
    match s.cells n with
    | some (.cons ..) => true
    | _ => false
  | _ => false

/-- The integers of an operand list, or `none` if any operand is not one. -/
def intsOf : List Value → Option (List (BitVec 64))
  | [] => some []
  | .int x :: vs =>
    match intsOf vs with
    | some xs => some (x :: xs)
    | none => none
  | _ :: _ => none

/-- A comparison chain from `prev` over the remaining operands: `some b`
with the chain's truth, or `none` when a compared pair has a non-integer
operand. Stops at the first pair that fails. -/
def chainFrom (rel : BitVec 64 → BitVec 64 → Bool) (prev : Value) :
    List Value → Option Bool
  | [] => some true
  | v :: vs =>
    match prev, v with
    | .int x, .int y => if rel x y then chainFrom rel v vs else some false
    | _, _ => none

/-- A comparison primitive over two or more operands. -/
def compare (name : String) (rel : BitVec 64 → BitVec 64 → Bool)
    (args : List Value) (s : Store) : Outcome :=
  match args with
  | a :: b :: rest =>
    match chainFrom rel a (b :: rest) with
    | some r => .ok (.ofBool r) s
    | none => raise s!"{name}: expected a number" s
  | _ => raise s!"{name} requires at least two arguments" s

/-- `car` or `cdr` of one argument: `NIL` of `NIL`, the field of a cons,
an error otherwise. -/
def carCdr (name : String) (pick : Value → Value → Value)
    (args : List Value) (s : Store) : Outcome :=
  match args with
  | [.nil] => .ok .nil s
  | [.loc n] =>
    match s.cells n with
    | some (.cons a d) => .ok (pick a d) s
    | _ => raise s!"{name}: expected a list" s
  | [_] => raise s!"{name}: expected a list" s
  | _ => raise s!"{name} requires exactly one argument" s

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
  | .car, args, s => carCdr "CAR" (fun a _ => a) args s
  | .cdr, args, s => carCdr "CDR" (fun _ d => d) args s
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
    | _ => raise "null requires exactly one argument" s
  | .add, args, s =>
    match intsOf args with
    | some xs => .ok (.int (xs.foldl (· + ·) 0)) s
    | none => raise "+: expected a number" s
  | .mul, args, s =>
    match intsOf args with
    | some xs => .ok (.int (xs.foldl (· * ·) 1)) s
    | none => raise "*: expected a number" s
  | .sub, args, s =>
    match intsOf args with
    | some [] => raise "- requires at least one argument" s
    | some [x] => .ok (.int (0 - x)) s
    | some (x :: xs) => .ok (.int (xs.foldl (· - ·) x)) s
    | none => raise "-: expected a number" s
  | .lt, args, s => compare "<" (fun x y => BitVec.slt x y) args s
  | .numEq, args, s => compare "=" (fun x y => x == y) args s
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
        let (c, s₁) := s.alloc (.condition v data)
        .err (.loc c) s₁

end Lamedh
