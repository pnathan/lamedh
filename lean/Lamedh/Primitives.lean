import Lamedh.Prim
import Lamedh.Value
import Lamedh.Outcome
import Lamedh.Expand
import Lamedh.ParamTree
import Lamedh.Printer
import Lamedh.Skin.Reader

/-!
# Semantics of the mechanized primitives

`Prim.apply p args s` is the outcome of applying primitive `p` to the
already evaluated `args` in store `s` (D3, D7, D8; KERNEL Parts IV, V,
VIII; the Rust reference `src/evaluator/builtins_core.rs`, `apply.rs`,
`builtins_extra.rs`, `intrinsics.rs`).

- `cons` allocates a fresh cell; `car`/`cdr` of `NIL` is `NIL`, of any
  other non-cons an error. Every arity is exact (`cons` 2, the rest 1).
- `eq` is identity (KERNEL Part IV, #816): the same location on every value
  in the store, the same value on numbers, characters and symbols, the same
  operation on primitives. Different kinds are never `EQ`.
- `+ - *` are on 64-bit two's complement integers and wrap modulo 2^64
  (KERNEL Part V); `(+)` is 0, `(*)` is 1, `(- a)` negates, `(- a b ...)`
  folds left, `(-)` is an error. Every operand is checked before the
  result is computed, so any non-integer operand is an error.
- `<` and `=` take two or more operands and are chains over adjacent
  pairs, left to right, stopping at the first pair that fails; a pair with
  a non-integer operand is an error, a later one is never examined.
  `<` is signed.
- `error` signals a condition: `(error)` has message `"Error"` and data
  `NIL`; `(error c)` with `c` a condition or a record signals `c`; `(error m [d]
  ...)` has data `d` (or `NIL`), later arguments ignored, and message `m`
  if `m` is a string, otherwise the printed text of `m` (always a string,
  D8).
- A native failure (arity, type) signals a condition with a message and
  `NIL` data (KERNEL Part VIII). The message is the reference's text
  exactly, case and irritant included, checked by the `#guard`s in
  `LamedhTest/Primitives.lean`: an arity error is `car requires exactly one
  argument` (the primitive's lower-case name; `lessp requires at least 2
  args` for `<`; `NULL: expected 1 argument, got N` for `null`, which the
  reference defines as a one-parameter lambda); a type error is `CAR:
  expected a list, got X` and `+: expected a number, got X` (`LESSP` for
  `<`), with `X` the offending operand printed by the reference's `err_val`
  (`errVal`: the PRIN1 text, cut to 57 characters and `...` when it is
  longer than 60); `=` on exactly two operands says `=: expected numeric
  arguments, got X and Y`, on more it names the first bad operand of the
  failing pair as `=: expected a number, got X`.

Integer `+`, `-` and `*` fold left over their operands. A step whose exact
result is outside the signed 64-bit range wraps and sets the `OVERFLOW`
flag (`Store.flags`, #1001), as the reference's `checked_*`/`wrapping_*`
fold does; unary `-` of the minimum sets it too. A non-integer operand
signals at its position, so a flag set by an earlier step stays set in the
error's store. The flag primitives take one symbol or string (none for
`clear-all-flags`) and return `T`, or `T`/`NIL` for `flag-set-p`.

A character is taken as its code by the arithmetic and comparison primitives
(#1019). If any operand of `+ - * /` is a float, all are converted to floats
first and the operation is `Lamedh.Float64`'s; comparisons never convert, so
`(= 9007199254740993 9007199254740992.0)` is false.

Not modelled: the transcendental functions. Truth is "not `NIL`"; the true value returned is the symbol `T`.
-/
namespace Lamedh

def Value.t : Value := .sym "T"

def Value.ofBool (b : Bool) : Value := if b then .t else .nil

/-- Signal a native error: a condition with message `msg`, `NIL` data and a
class (KERNEL Part VIII). -/
def raise (msg : String) (s : Store) (cls : ErrorClass := .none) : Outcome :=
  let (c, s₁) := s.alloc (.condition msg .nil cls)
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

/-- The bodies as written of two functions that were made in one environment
with the same parameters: they are `EQUAL` if those are. A body of one `progn`
is like its forms, unless it holds one form (as in the reference, where a body
of several forms is one `progn`). Only a function of a program holds what was
written. -/
def alikeSources (s : Store) (a b : Cell) : Option (Value × Value) :=
  let forms (x y : Value) : Option (Value × Value) :=
    match consOf s x, consOf s y with
    | some (ps, x), some (qs, y) =>
      -- A dynamic parameter is not in the cell.
      let names (v : Value) := (Scan.symbols s (s.nextFree + 1) v).filter (· ≠ "&REST")
      let body (v : Value) :=
        let forms := bodyForms s v
        if (listParts s (s.nextFree + 1) forms).1.length = 1 then v else forms
      if names ps = names qs then some (body x, body y) else none
    | _, _ => none
  match a, b with
  | .closure ps r t e, .closure qs r' t' e' =>
    if e = e' && ps = qs && r = r' then
      match sourceOf t, sourceOf t' with
      | some x, some y => forms x y
      | _, _ => none
    else none
  | .operative o x t e, .operative o' x' t' e' =>
    if e = e' && o = o' && x = x' && ParamTree.ofBody t == ParamTree.ofBody t' then
      match sourceOf t, sourceOf t' with
      | some x, some y => forms x y
      | _, _ => none
    else none
  | _, _ => none

/-- The reference's value equality (`PartialEq for LispVal`, KERNEL Part
IV): structural on conses and on conditions (message text and data),
value equality on integers, characters, symbols and strings, numeric equality
on floats with NaN equal to itself (`F64.same`), type and value on integers of a
declared width, operation on primitives,
parameter lists, body and the identical captured environment on closures
and operatives, brand and fields on records, what they were made of on wrapped and unwrapped
values, identity on environments,
arrays and hash tables. Different kinds are never
equal. It is `EQUAL` on Core values. -/
def valueEq : Nat → Store → Value → Value → Bool
  | 0, _, _, _ => false
  | n + 1, s, a, b =>
    match a, b with
    | .int x, .int y => x == y
    | .char x, .char y => x == y
    | .float x, .float y => F64.same x y
    | .float32 x, .float32 y => F64.same (F32.widen x) (F32.widen y)
    | .sized x, .sized y => x == y
    | .sym x, .sym y => x == y
    | .nil, .nil => true
    | .loc m, .loc k =>
      if m = k then true
      else
        match s.cells m, s.cells k with
        | some (.cons a₁ d₁), some (.cons a₂ d₂) => valueEq n s a₁ a₂ && valueEq n s d₁ d₂
        | some (.str x), some (.str y) => x == y
        | some (.prim p), some (.prim q) => p == q
        | some c@(.closure ..), some d@(.closure ..)
        | some c@(.operative ..), some d@(.operative ..) =>
          c == d ||
            match alikeSources s c d with
            | some (x, y) => valueEq n s x y
            | none => false
        | some (.wrapped x), some (.wrapped y) => valueEq n s x y
        | some (.unwrapped x), some (.unwrapped y) => valueEq n s x y
        | some (.condition m₁ d₁ _), some (.condition m₂ d₂ _) => m₁ == m₂ && valueEq n s d₁ d₂
        | some (.record b₁ vs₁), some (.record b₂ vs₂) =>
          b₁ == b₂ && vs₁.length == vs₂.length &&
            (vs₁.zip vs₂).all fun p => valueEq n s p.1 p.2
        | _, _ => false
    | _, _ => false

/-- Is `v` a cons in `s`? -/
def isCons (s : Store) : Value → Bool
  | .loc n =>
    match s.cells n with
    | some (.cons ..) => true
    | _ => false
  | _ => false

/-- The `EQ` relation of KERNEL Part IV on Core values: two locations are `EQ`
if they are the same, or hold the same primitive (the reference has one
object for each); other values by `valueEq`. -/
def eqValue (s : Store) (a b : Value) : Bool :=
  match a, b with
  | .loc m, .loc k =>
    m = k ||
      match s.cells m, s.cells k with
      | some (.prim p), some (.prim q) => p == q
      | _, _ => false
  | _, _ => valueEq 1 s a b

/-- The atom case of `EQUAL` (`$atom-equal`): `valueEq`, except that two conses
are compared by identity. -/
def atomValueEq (s : Store) (a b : Value) : Bool :=
  if isCons s a && isCons s b then a == b else valueEq (s.nextFree + 1) s a b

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

/-- The number a value is, a character by its code. -/
def numOf : Value → Option F64.Num
  | .int x => some (.fin (x.toInt < 0) x.toInt.natAbs 0)
  | .char c => some (.fin false c.toNat 0)
  | .float x => some (F64.decode x)
  | .float32 x => some (F32.decode x)
  | _ => none

/-- The exact order of two numbers, `none` inside if one is a NaN; `none` if
one of the values is not a number. Two integers need no conversion. -/
def orderOf : Value → Value → Option (Option Ordering)
  | .int x, .int y => some (some (compare x.toInt y.toInt))
  | a, b =>
    match numOf a, numOf b with
    | some x, some y => some (x.cmp y)
    | _, _ => none

/-- A comparison chain from `prev` over the remaining operands: `ok b`
with the chain's truth, or `error (x, y)` with the first compared pair that
has an operand that is not a number. Stops at the first pair that is not in
the order `want`. -/
def chainFrom (want : Ordering) (prev : Value) :
    List Value → Except (Value × Value) Bool
  | [] => .ok true
  | v :: vs =>
    match orderOf prev v with
    | some o => if o == some want then chainFrom want v vs else .ok false
    | none => .error (prev, v)

/-- The operand of a failing pair that the reference reports: the left one
unless it is a number. -/
def badOf (p : Value × Value) : Value := if (numOf p.1).isSome then p.2 else p.1

def isFloat32 : Value → Bool
  | .float32 _ => true
  | _ => false

def isFloat : Value → Bool
  | .float _ => true
  | _ => false

/-! ### Integers of a declared width (#821)

If an operand is one, the operation is on its type. A plain integer among the operands
is taken as one of that type; it is an error if it is out of range, except in a
comparison, which is by value. A second such type, or any other value, is an
error. All operands are checked before anything is computed. -/

def isSized : Value → Bool
  | .sized _ => true
  | _ => false

/-- The integer that an operand of an operation on type `t` stands for. -/
def sizedOperand (t : IntTy) : Value → Option Int
  | .sized x => if x.ty = t then some x.toInt else none
  | .int x => some x.toInt
  | _ => none

/-- The type of an operation and what its operands stand for, or a message;
`args` has an integer of a declared width. -/
def sizedOperands (name : String) (s : Store) (args : List Value) :
    Except String (IntTy × List Int) :=
  let types := args.filterMap fun
    | .sized x => some x.ty
    | _ => none
  match types with
  | [] => .error s!"{name}: expected a sized integer"
  | t :: ts =>
    match ts.find? (· ≠ t), args.find? fun v => (sizedOperand t v).isNone with
    | some u, _ => .error s!"{name}: cannot mix {t.name} and {u.name}"
    | none, some v => .error s!"{name}: expected an integer of type {t.name}, got {errVal s v}"
    | none, none => .ok (t, args.filterMap (sizedOperand t))

/-- As `sizedOperands`, with an error for one that is out of range. -/
def sizedInRange (name : String) (s : Store) (args : List Value) :
    Except (String × ErrorClass) (IntTy × List Int) :=
  match sizedOperands name s args with
  | .error m => .error (m, .type)
  | .ok (t, xs) =>
    match xs.find? fun x => !t.contains x with
    | some x => .error (s!"{name}: {x} is out of range for {t.range}", .range)
    | none => .ok (t, xs)

/-- Is each of the integers in the order `want` to the next? -/
def inOrder (want : Ordering) : List Int → Bool
  | x :: y :: xs => compare x y == want && inOrder want (y :: xs)
  | _ => true

def sizedCompare (name : String) (want : Ordering) (s : Store) (args : List Value) :
    Except String Bool :=
  (sizedOperands name s args).map fun (_, xs) => inOrder want xs

/-- An arithmetic operation: `f` gives its result and whether it overflowed. -/
def sizedArith (name : String) (f : IntTy → List Int → SizedInt × Bool)
    (args : List Value) (s : Store) : Outcome :=
  match sizedInRange name s args with
  | .error (m, c) => raise m s c
  | .ok (t, xs) =>
    let (r, over) := f t xs
    .ok (.sized r) (if over then s.setFlag "OVERFLOW" else s)

/-- `(- a b ...)`. -/
def subSized (t : IntTy) : List Int → SizedInt × Bool
  | [x] => (t.wrap (-x), !t.contains (-x))
  | x :: xs => t.fold (· - ·) x false xs
  | [] => (t.wrap 0, false)

/-- `<`: arity text `lessp requires at least 2 args`, type text
`LESSP: expected a number, got X`. -/
def lessChain (args : List Value) (s : Store) : Outcome :=
  match args with
  | a :: b :: rest =>
    if args.any isSized then
      match sizedCompare "lessp" .lt s args with
      | .ok r => .ok (.ofBool r) s
      | .error m => raise m s .type
    else match chainFrom .lt a (b :: rest) with
    | .ok r => .ok (.ofBool r) s
    | .error p => raise s!"LESSP: expected a number, got {errVal s (badOf p)}" s .type
  | _ => raise "lessp requires at least 2 args" s .arity

/-- `=`: two operands that fail say `=: expected numeric arguments, got X
and Y`; longer chains, and a pair with a float, name the failing pair's first bad operand. -/
def numEqChain (args : List Value) (s : Store) : Outcome :=
  match args with
  | a :: b :: rest =>
    if args.any isSized then
      match sizedCompare "=" .eq s args with
      | .ok r => .ok (.ofBool r) s
      | .error m => raise m s .type
    else match chainFrom .eq a (b :: rest) with
    | .ok r => .ok (.ofBool r) s
    | .error p =>
      match rest with
      | [] =>
        if isFloat p.1 || isFloat p.2 || isFloat32 p.1 || isFloat32 p.2 then raise s!"=: expected a number, got {errVal s (badOf p)}" s .type
        else raise s!"=: expected numeric arguments, got {errVal s p.1} and {errVal s p.2}" s .type
      | _ => raise s!"=: expected a number, got {errVal s (badOf p)}" s .type
  | _ => raise "= requires at least two arguments" s .arity

/-- Does the step `op x y` overflow? Its exact result `exact x y`, over
`Int`, is not the signed value of the wrapped result. -/
def stepOverflows (op : BitVec 64 → BitVec 64 → BitVec 64)
    (exact : Int → Int → Int) (x y : BitVec 64) : Bool :=
  exact x.toInt y.toInt != (op x y).toInt

/-- An integer fold from `acc` over the remaining operands: each step
applies `op`, and sets `OVERFLOW` when it overflows; a non-integer operand
signals `NAME: expected a number, got X` in the store reached so far. -/
def arithFold (name : String) (op : BitVec 64 → BitVec 64 → BitVec 64)
    (exact : Int → Int → Int) (acc : BitVec 64) : List Value → Store → Outcome
  | [], s => .ok (.int acc) s
  | .int x :: vs, s =>
    let s₁ := if stepOverflows op exact acc x then s.setFlag "OVERFLOW" else s
    arithFold name op exact (op acc x) vs s₁
  | v :: _, s => raise s!"{name}: expected a number, got {errVal s v}" s .type

/-- A character as its code; any other value as it is. -/
def uncharacter : Value → Value
  | .char c => .int (c.setWidth 64)
  | v => v

/-- The float a number is converted to. An integer of a declared width is none
here: only `float` and `float32` convert it. -/
def toFloat : Value → Option (BitVec 64)
  | .int x => some (F64.ofInt x.toInt)
  | .char c => some (F64.ofInt c.toNat)
  | .float x => some x
  | .float32 x => some (F32.widen x)
  | _ => none

/-- The `float32` a number is rounded to, an integer once. -/
def toFloat32 : Value → Option (BitVec 32)
  | .int x => some (F32.ofInt x.toInt)
  | .char c => some (F32.ofInt c.toNat)
  | .float x => some (F32.narrow x)
  | .float32 x => some x
  | .sized x => some (F32.ofInt x.toInt)
  | _ => none

def toFloats32 : List Value → Except Value (List (BitVec 32))
  | [] => .ok []
  | v :: vs =>
    match toFloat32 v, toFloats32 vs with
    | none, _ => .error v
    | some _, .error w => .error w
    | some x, .ok xs => .ok (x :: xs)

/-- The function of the host's C library that `$libm` names: what the reference
calls, so the two agree to the last bit. Lean cannot reduce its `Float`
in proofs, so nothing can be proved about these results. -/
def hostLibm (op : String) (x y : BitVec 64) : Option (BitVec 64) :=
  let f (b : BitVec 64) := Float.ofBits (UInt64.ofNat b.toNat)
  let r : Option Float := match op with
    | "SIN" => some (f x).sin
    | "COS" => some (f x).cos
    | "TAN" => some (f x).tan
    | "EXP" => some (f x).exp
    | "LOG" => some (f x).log
    | "EXPT" => some ((f x).pow (f y))
    | "SAME-BITS" => some (if x = y then 1.0 else 0.0)
    | _ => none
  r.map fun r => BitVec.ofNat 64 r.toBits.toNat

/-- The operands as floats, or the first that is not a number. -/
def toFloats : List Value → Except Value (List (BitVec 64))
  | [] => .ok []
  | v :: vs =>
    match toFloat v, toFloats vs with
    | none, _ => .error v
    | some _, .error w => .error w
    | some x, .ok xs => .ok (x :: xs)

/-- An arithmetic primitive: `z` if an operand is an integer of a declared
width, else `k` on the operands as floats if one of them is
a float, else `k32` on them as `float32`s if one of them is a `float32`,
otherwise `i` on them with characters as their codes. -/
def arith (name : String) (k : List (BitVec 64) → BitVec 64)
    (k32 : List (BitVec 32) → BitVec 32) (z : IntTy → List Int → SizedInt × Bool)
    (i : List Value → Store → Outcome) (args : List Value) (s : Store) : Outcome :=
  if args.any isSized then sizedArith name z args s
  else if args.any isFloat then
    match toFloats args with
    | .ok xs => .ok (.float (k xs)) s
    | .error v => raise s!"{name}: expected a number, got {errVal s v}" s .type
  else if args.any isFloat32 then
    match toFloats32 args with
    | .ok xs => .ok (.float32 (k32 xs)) s
    | .error v => raise s!"{name}: expected a number, got {errVal s v}" s .type
  else i (args.map uncharacter) s

/-- `(- a b ...)` on integers. -/
def subInts (args : List Value) (s : Store) : Outcome :=
  match args with
  | [] => raise "- requires at least one argument" s .arity
  | [.int x] =>
    let s₁ := if stepOverflows (· - ·) (· - ·) 0 x then s.setFlag "OVERFLOW" else s
    .ok (.int (0 - x)) s₁
  | .int x :: vs => arithFold "-" (· - ·) (· - ·) x vs s
  | v :: _ => raise s!"-: expected a number, got {errVal s v}" s .type

/-- `(- a b ...)` on floats. -/
def subFloats : List (BitVec 64) → BitVec 64
  | [] => F64.nan
  | [x] => F64.neg x
  | x :: xs => xs.foldl F64.sub x

def subFloats32 : List (BitVec 32) → BitVec 32
  | [] => F32.nan
  | [x] => F32.neg x
  | x :: xs => xs.foldl F32.sub x

/-- The flag name an argument denotes: a symbol's name or a string's text.
`NAME: expected a symbol or string, got X` otherwise. -/
def flagName (upper : String) (s : Store) (v : Value) : Except String String :=
  match v with
  | .sym x => .ok (symbolText x)
  | .loc l =>
    match s.cells l with
    | some (.str x) => .ok x
    | _ => .error s!"{upper}: expected a symbol or string, got {errVal s v}"
  | _ => .error s!"{upper}: expected a symbol or string, got {errVal s v}"

/-- A flag primitive of one argument: `lower` names it in the arity text,
`upper` in the type text; `k` acts on the flag name. -/
def flagOp (lower upper : String) (k : Store → String → Outcome)
    (args : List Value) (s : Store) : Outcome :=
  match args with
  | [v] =>
    match flagName upper s v with
    | .ok f => k s f
    | .error m => raise m s .type
  | _ => raise s!"{lower} requires exactly one argument" s .arity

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
      | _ => raise s!"{upper}: expected a list, got {errVal s v}" s .type
    | _ => raise s!"{upper}: expected a list, got {errVal s v}" s .type
  | _ => raise s!"{lower} requires exactly one argument" s .arity

/-- Is `v` a condition in `s`? -/
def isCondition (s : Store) : Value → Bool
  | .loc n =>
    match s.cells n with
    | some (.condition ..) => true
    | _ => false
  | _ => false

/-- Is `v` a record in `s`? A record can be signalled as it is (#815). -/
def isRecord (s : Store) : Value → Bool
  | .loc n =>
    match s.cells n with
    | some (.record ..) => true
    | _ => false
  | _ => false

/-! ## The library primitives (#1018)

A library primitive reads the store and answers with a `KOut`, one of the few
ways it may act; `KOut.run` is the only place that acts. So what holds of
every such action (it adds no frame, it changes no frame and no immutable
cell) is proved once, for `KOut.run`, not once for each primitive.

Arities and messages are the reference's, checked against it by
`conformance/ports/run-skin.py` and the `#guard`s of `LamedhTest/KPrim.lean`. -/

/-- The environment view an applicative made by `wrap` declares (#776,
decision 1): `ignore` (the default) sees no caller environment; `read` (the
explicit `:read`) may see it. -/
inductive EnvView where
  | ignore
  | read
deriving Repr, DecidableEq

/-- Whether `view` admits an operative whose environment parameter is `e`. -/
def EnvView.admits : EnvView → String → Bool
  | .ignore, e => e == ignoreName
  | .read, _ => true

/-- What a library primitive does. -/
inductive KOut where
  /-- Return a value; the store is unchanged. -/
  | val : Value → KOut
  /-- Return a value and set the `OVERFLOW` flag. -/
  | wrapped : Value → KOut
  /-- Allocate an array, a hash table, a string, a record or a condition. -/
  | newArray : ElemTy → Array Value → KOut
  | newTable : List (Value × Value) → KOut
  | newStr : String → KOut
  | newRecord : String → List Value → KOut
  | newCondition : String → Value → ErrorClass → KOut
  /-- Allocate the applicative of an operative, or the operative of an
  applicative (`wrap`, `unwrap`). -/
  | newWrapped : Value → KOut
  | newUnwrapped : Value → KOut
  /-- Allocate the operative at a location again, its operands parameter named
  otherwise. -/
  | renamed : Nat → String → KOut
  /-- Allocate a proper list. -/
  | list : List Value → KOut
  /-- Replace the contents of the array or hash table at a location, and
  return the value. -/
  | setArray : Nat → Array Value → Value → KOut
  | setTable : Nat → List (Value × Value) → Value → KOut
  /-- Allocate a datum. -/
  | datum : Datum.Datum → KOut
  /-- Allocate the cells of a scanned form (`Lamedh.Expand`). -/
  | code : List CodeCell → Value → KOut
  /-- Append to the output, and return `NIL`. -/
  | write : String → KOut
  /-- Set the budget in force to `n` units, or disarm it, and return the value.
  A budget the program armed itself is a new one. -/
  | fuel : Option Nat → Value → KOut
  /-- Say whose code is translated next, and return the value. -/
  | payer : Payer → Value → KOut
  /-- Charge a number of units, and return `NIL`. -/
  | charge : Nat → KOut
  /-- Set the operators that charge a price (`Budget.prices`), and return `NIL`. -/
  | prices : Value → KOut
  /-- Put the budget in force aside for one of `n` units. The value is the cell
  that holds it, which is also what the exhaustion of the new one throws to. -/
  | budgetEnter : Nat → KOut
  /-- Put back a budget that was set aside, and return `NIL`. -/
  | budgetLeave : Budget → KOut
  /-- Signal an error. -/
  | fail (message : String) (cls : ErrorClass := .none) : KOut

/-- Replace the cell at `l`. Every other location, and `nextFree`, is
unchanged, and so is the capability mask. -/
def Store.set (s : Store) (l : Nat) (c : Cell) : Store :=
  let ⟨a, m, f, o, b, p⟩ := s
  ⟨a.setIfInBounds l c, m, f, o, b, p⟩

theorem Store.set_nextFree (s : Store) (l : Nat) (c : Cell) :
    (s.set l c).nextFree = s.nextFree := by
  simp [Store.set, Store.nextFree]

theorem Store.set_cells (s : Store) {l : Nat} (c : Cell) (n : Nat) (h : l < s.nextFree) :
    (s.set l c).cells n = if n = l then some c else s.cells n := by
  simp only [Store.nextFree] at h
  simp only [Store.set, Store.cells, Array.getElem?_setIfInBounds]
  by_cases he : n = l
  · subst he; simp [h]
  · simp [he, Ne.symm he]

theorem Store.lt_of_cells {s : Store} {l : Nat} {d : Cell} (h : s.cells l = some d) :
    l < s.nextFree := by
  refine Nat.lt_of_not_le fun hge => ?_
  rw [s.cells_ge hge] at h; cases h

theorem Store.set_cells_ne (s : Store) {l n : Nat} (c : Cell) (h : n ≠ l) :
    (s.set l c).cells n = s.cells n := by
  simp [Store.set, Store.cells, Ne.symm h]

theorem Store.set_cells_self {s : Store} {l : Nat} {d : Cell} (h : s.cells l = some d)
    (c : Cell) : (s.set l c).cells l = some c := by
  rw [s.set_cells c l (Store.lt_of_cells h)]; simp

theorem Store.set_set (s : Store) (l : Nat) (c d : Cell) :
    (s.set l c).set l d = s.set l d := by
  simp [Store.set]

theorem Store.set_comm (s : Store) {l m : Nat} (h : l ≠ m) (c d : Cell) :
    (s.set l c).set m d = (s.set m d).set l c := by
  simp [Store.set, Array.setIfInBounds_comm _ _ h]

/-- Allocate a fresh proper list of `vs`, last cons first. -/
def allocList (s : Store) : List Value → Value × Store
  | [] => (.nil, s)
  | v :: vs =>
    let (tl, s₁) := allocList s vs
    let (c, s₂) := s₁.alloc (.cons v tl)
    (.loc c, s₂)

/-- The value of a quoted datum: integers as 64-bit words (the reader
admits only the 64-bit range), symbols as symbols, `NIL` as `NIL`, and a
fresh string, cons, array or record cell for each string, cons, array or
record, allocated left to right. An integer literal too large for 64 bits is
a float and sets `OVERFLOW`, as the reference's reader does. The elements of
an array or record are first allocated as a list, which nothing reaches
afterwards. -/
def quoteDatum (s : Store) : Datum.Datum → Value × Store
  | .int i => (.int (BitVec.ofInt 64 i), s)
  | .sym x => (.sym x, s)
  | .nil => (.nil, s)
  | .str x =>
    let (l, s₁) := s.alloc (.str x)
    (.loc l, s₁)
  | .cons a d =>
    let (va, s₁) := quoteDatum s a
    let (vd, s₂) := quoteDatum s₁ d
    let (l, s₃) := s₂.alloc (.cons va vd)
    (.loc l, s₃)
  | .char c => (.char c, s)
  | .float x wide => (.float x, if wide then s.setFlag "OVERFLOW" else s)
  | .float32 x => (.float32 x, s)
  | .sized x => (.sized x, s)
  | .array d =>
    let (v, s₁) := quoteDatum s d
    let (l, s₂) := s₁.alloc (.array .any (listParts s₁ (s₁.nextFree + 1) v).1.toArray)
    (.loc l, s₂)
  | .record b d =>
    let (v, s₁) := quoteDatum s d
    let (l, s₂) := s₁.alloc (.record b (listParts s₁ (s₁.nextFree + 1) v).1)
    (.loc l, s₂)

/-- The form that `see-source` gives for a function of a program; for macros and
fexprs, by the function that the Skin made them of; `NIL` for any other value. -/
def sourceForm (s : Store) (v : Value) : List CodeCell × Value :=
  let none : List CodeCell × Value := ([], .nil)
  let made (head : String) (t : Term) : List CodeCell × Value :=
    match sourceOf t with
    | some ops => Scan.source s head ops
    | .none => none
  let inner (head name : String) (n : Nat) : List CodeCell × Value :=
    match s.cells n with
    | some (.env bs _) =>
      match (bs.find? (·.1 == name)).map Prod.snd with
      | some (.loc l) =>
        match s.cells l with
        | some (.closure _ _ b _) => made head b
        | some (.unwrapped (.loc m)) =>
          match s.cells m with
          | some (.closure _ _ b _) => made head b
          | _ => none
        | _ => none
      | _ => none
    | _ => none
  match v with
  | .loc l =>
    match s.cells l with
    | some (.closure _ _ b _) => made "LAMBDA" b
    | some (.operative o e b n) =>
      if e == macroEnvName then inner "MACRO" "EXPANDER" n
      else if o == "$K-FEXPR-ARGS" then inner "FEXPR" "F" n
      else made "VAU" b
    | _ => none
  | _ => none

/-- What a function value is made of, as a flat list that starts with its
kind: `CLOSURE`, the rest parameter or `NIL`, then the parameters;
`OPERATIVE`, the operands parameter (`NIL` for a tree, which `$OPERANDS-TREE`
gives) and the environment parameter, and what a Skin operative
keeps for `describe`, `EXPANDER` or `PS`; `WRAPPED` or
`UNWRAPPED` and what is inside; `PRIM`. Empty for any other value. The
environment of a function is not given: the Skin keeps there what a program must
not reach (`skin/library.lisp`, #809). -/
def hostFunctionInfo (s : Store) : Value → List Value
  | .loc l =>
    match s.cells l with
    | some (.closure ps r _ _) =>
      .sym "CLOSURE" :: ((r.map Value.sym).getD .nil) :: ps.map .sym
    | some (.operative o e _ n) =>
      let kept (x : String) : Value :=
        match s.cells n with
        | some (.env bs _) => ((bs.find? (·.1 == x)).map Prod.snd).getD .nil
        | _ => .nil
      [.sym "OPERATIVE", if o.startsWith ParamTree.hidden then .nil else .sym o, .sym e,
        if e == macroEnvName then kept "EXPANDER"
        else if o == "$K-FEXPR-ARGS" then kept "PS" else .nil]
    | some (.wrapped v) => [.sym "WRAPPED", v]
    | some (.unwrapped v) => [.sym "UNWRAPPED", v]
    | some (.prim _) => [.sym "PRIM"]
    | _ => []
  | _ => []

/-- The bindings of the frame at `l` and of its ancestors, innermost first, as
names and values in turn. A name may occur in several frames. The bound is
never reached: a parent is older than its child. -/
def hostEnvBindings (s : Store) : Nat → Nat → List Value
  | 0, _ => []
  | n + 1, l =>
    match s.cells l with
    | some (.env bs link) =>
      let here := bs.flatMap fun (x, v) =>
        if x.startsWith ParamTree.hidden then [] else [.sym x, v]
      match link with
      | .root _ => here
      | .child p _ => here ++ hostEnvBindings s n p
    | _ => []

/-- Sorted pairs without the later ones of a run that has one name. -/
def hostFirstOfName : List (String × Value) → List (String × Value)
  | [] => []
  | x :: t => x :: hostFirstOfName (t.dropWhile (·.1 == x.1))
termination_by l => l.length
decreasing_by exact Nat.lt_succ_of_le (List.dropWhile_sublist _).length_le

/-- The entries of a table of what the frame at `l` and its ancestors bind,
ordered by name, with the innermost value of a name. A name that `skip` maps
to the value it has, or to `skip` itself, is left out. -/
def hostEnvTable (s : Store) (l : Nat) (self : Value) (skip : List (Value × Value)) :
    List (Value × Value) :=
  let rec pairs : List Value → List (String × Value)
    | .sym x :: v :: t => (x, v) :: pairs t
    | _ => []
  let sorted := (pairs (hostEnvBindings s s.nextFree l)).mergeSort
    fun a b => decide (a.1 ≤ b.1)
  (hostFirstOfName sorted).filterMap fun (x, v) =>
    match skip.find? (fun e => valueEq (s.nextFree + 1) s e.1 (.sym x)) with
    | some (_, w) =>
      if valueEq (s.nextFree + 1) s w self || valueEq (s.nextFree + 1) s w v then none
      else some (.sym x, v)
    | none => some (.sym x, v)

/-- Carry out what a library primitive does. A replacement is refused where
the location holds no array or hash table; `KPrim.out` asks for none. -/
def KOut.run (r : KOut) (s : Store) : Outcome :=
  match r with
  | .val v => .ok v s
  | .wrapped v => .ok v (s.setFlag "OVERFLOW")
  | .newArray t vs => let (l, s₁) := s.alloc (.array t vs); .ok (.loc l) s₁
  | .newTable t => let (l, s₁) := s.alloc (.table t); .ok (.loc l) s₁
  | .newStr x => let (l, s₁) := s.alloc (.str x); .ok (.loc l) s₁
  | .newRecord b vs => let (l, s₁) := s.alloc (.record b vs); .ok (.loc l) s₁
  | .newCondition m d c => let (l, s₁) := s.alloc (.condition m d c); .ok (.loc l) s₁
  | .newWrapped v => let (l, s₁) := s.alloc (.wrapped v); .ok (.loc l) s₁
  | .newUnwrapped v => let (l, s₁) := s.alloc (.unwrapped v); .ok (.loc l) s₁
  | .renamed l x =>
    match s.cells l with
    | some (.operative _ e b n) => let (l, s₁) := s.alloc (.operative x e b n); .ok (.loc l) s₁
    | _ => raise "core error: not an operative" s
  | .list vs => let (v, s₁) := allocList s vs; .ok v s₁
  | .setArray l vs v =>
    match s.cells l with
    | some (.array t _) => .ok v (s.set l (.array t vs))
    | _ => raise "core error: not an array" s
  | .setTable l t v =>
    match s.cells l with
    | some (.table _) => .ok v (s.set l (.table t))
    | _ => raise "core error: not a hash table" s
  | .datum d => let (v, s₁) := quoteDatum s d; .ok v s₁
  | .code cs v => .ok v (allocCode s cs)
  | .write x => .ok .nil (s.write x)
  | .fuel .none v => .ok v (s.withBudget { Budget.none with prices := s.budget.prices })
  | .fuel (some n) v =>
    let b := s.budget
    if b.own then
      let (l, s₁) := s.alloc .exhaustion
      .ok v (s₁.withBudget { b with left := some n, allowance := 256, spent := false, tag := .loc l })
    else .ok v (s.withBudget { b with left := some n })
  | .payer p v => .ok v (s.payAs p)
  | .charge n =>
    match s.charge n with
    | (s₁, true) => .ok .nil s₁
    | (s₁, false) => .throw s₁.budget.tag .nil s₁
  | .prices v => .ok .nil (s.withBudget { s.budget with prices := v })
  | .budgetEnter n =>
    let b := s.budget
    let (l, s₁) := s.alloc (.array .any b.fields.toArray)
    .ok (.loc l) (s₁.withBudget (b.aside n (.loc l)))
  | .budgetLeave b => .ok .nil (s.withBudget b)
  | .fail m c => raise m s c

/-- The text of a string value. -/
def strOf (s : Store) : Value → Option String
  | .loc l =>
    match s.cells l with
    | some (.str x) => some x
    | _ => none
  | _ => none

def tableOf (s : Store) : Value → Option (Nat × List (Value × Value))
  | .loc l =>
    match s.cells l with
    | some (.table t) => some (l, t)
    | _ => none
  | _ => none

def arrayOf (s : Store) : Value → Option (Nat × ElemTy × Array Value)
  | .loc l =>
    match s.cells l with
    | some (.array t vs) => some (l, t, vs)
    | _ => none
  | _ => none

/-- The kind of a value, as a symbol's name; for an integer of a declared width,
its type. The Skin defines the type
predicates from it. -/
def kindOf (s : Store) : Value → String
  | .int _ => "INTEGER"
  | .char _ => "CHARACTER"
  | .float _ => "FLOAT"
  | .float32 _ => "FLOAT32"
  | .sized x => x.ty.name
  | .sym _ => "SYMBOL"
  | .nil => "NULL"
  | .loc l =>
    match s.cells l with
    | some (.cons ..) => "CONS"
    | some (.str _) => "STRING"
    | some (.env ..) => "ENVIRONMENT"
    | some (.closure ..) | some (.prim _) => "FUNCTION"
    | some (.wrapped _) => "WRAPPED"
    | some (.operative _ e _ _) => if e == macroEnvName then "MACRO" else "OPERATIVE"
    | some (.unwrapped _) => "OPERATIVE"
    | some (.condition ..) => "CONDITION"
    | some (.array .any _) => "ARRAY"
    | some (.array ..) => "TYPED-ARRAY"
    | some (.table _) => "HASH-TABLE"
    | some (.record b _) => if b == siteBrand then "SITE" else "RECORD"
    | none => "UNALLOCATED"

/-- The value of key `k`: keys are compared by `valueEq`, so two equal lists
are one key, as in the reference. -/
def tableGet (s : Store) (k : Value) : List (Value × Value) → Option Value
  | [] => none
  | (a, v) :: t => if valueEq (s.nextFree + 1) s a k then some v else tableGet s k t

def tablePut (s : Store) (k v : Value) : List (Value × Value) → List (Value × Value)
  | [] => [(k, v)]
  | (a, w) :: t => if valueEq (s.nextFree + 1) s a k then (a, v) :: t else (a, w) :: tablePut s k v t

/-- The characters of a list of code points, within `n` links; `none` if it
is not a proper list of Unicode scalar values. -/
def charsOf (s : Store) : Nat → Value → Option (List Char)
  | _, .nil => some []
  | n + 1, .loc l =>
    match s.cells l with
    | some (.cons (.int c) d) =>
      if c.toNat.isValidChar then (charsOf s n d).map (Char.ofNat c.toNat :: ·) else none
    | _ => none
  | _, _ => none

/-- An integer result of exact value `i`: wrapped to 64 bits, with
`OVERFLOW` set when that changes it. -/
def KOut.ofInt (i : Int) : KOut :=
  let w := BitVec.ofInt 64 i
  if w.toInt = i then .val (.int w) else .wrapped (.int w)

/-- A primitive of two integers; `kind` is what its message asks for. -/
def int2 (name kind : String) (s : Store) (k : BitVec 64 → BitVec 64 → KOut) :
    List Value → KOut
  | [.int x, .int y] => k x y
  | [x, y] => .fail s!"{name}: expected {kind}, got {errVal s x} and {errVal s y}" .type
  | _ => .fail s!"{name.map Char.toLower} requires exactly two arguments" .arity

/-- A result of type `t` or an error, for an operation on integers of a declared
width. -/
def KOut.ofSized (name : String) (s : Store) (args : List Value)
    (f : IntTy → List Int → KOut) : KOut :=
  match sizedInRange name s args with
  | .error (m, c) => .fail m c
  | .ok (t, xs) => f t xs

/-- A result and whether it overflowed. -/
def KOut.ofPair (r : SizedInt × Bool) : KOut :=
  if r.2 then .wrapped (.sized r.1) else .val (.sized r.1)

/-- An integer division on a declared width; `f` is the exact operation. -/
def sizedDivision (name : String) (s : Store) (f : Int → Int → Int) (args : List Value) : KOut :=
  .ofSized name s args fun t xs =>
    match xs with
    | [_, 0] => .fail "Division by zero" .arithmetic
    | [x, y] => .ofPair (t.wrap (f x y), !t.contains (f x y))
    | _ => .fail s!"{name} requires exactly two arguments" .arity

/-- An integer division; `f` is the exact operation. -/
def division (name kind : String) (s : Store) (f : Int → Int → Int) : List Value → KOut :=
  int2 name kind s fun x y => if y = 0 then .fail "Division by zero" .arithmetic else .ofInt (f x.toInt y.toInt)

/-- A bitwise fold on a declared width. -/
def sizedBits (name : String) (s : Store) (op : (n : Nat) → BitVec n → BitVec n → BitVec n)
    (acc : Int) (args : List Value) : KOut :=
  .ofSized name s args fun t xs =>
    .val (.sized ⟨t, xs.foldl (fun a x => op t.width a (.ofInt t.width x)) (.ofInt t.width acc)⟩)

/-- What `ash` and `rot` say of an operand that they do not take. -/
def badShift (name : String) (s : Store) (v k : Value) : KOut :=
  .fail s!"{name}: expected an integer and a plain integer count, got {errVal s v} and {errVal s k}" .type

/-- A bitwise fold. -/
def bitFold (name : String) (s : Store) (op : BitVec 64 → BitVec 64 → BitVec 64)
    (acc : BitVec 64) : List Value → KOut
  | [] => .val (.int acc)
  | .int x :: vs => bitFold name s op (op acc x) vs
  | v :: _ => .fail s!"{name}: expected integer arguments, got {errVal s v}" .type

/-- `(ash x k)`: `x * 2^k` for `k ≥ 0`, exact value wrapped; the arithmetic
right shift otherwise. A shift of 64 or more is computed at 64, which has
the same wrapped result and the same overflow. -/
def ashOut (x k : BitVec 64) : KOut :=
  let i := k.toInt
  if 0 ≤ i then .ofInt (x.toInt * 2 ^ min i.toNat 64)
  else .val (.int (x.sshiftRight (min (-i).toNat 64)))

/-- `(substring str start [end])`, by character; a bound past the string is
its length, and the bounds are compared after that. -/
def substringOut (s : Store) (str start : Value) (stop : Option Value) : KOut :=
  match strOf s str with
  | none => .fail s!"SUBSTRING: expected a string, got {errVal s str}" .type
  | some x =>
    match start with
    | .int a =>
      if a.toInt < 0 then
        .fail s!"SUBSTRING: start must be a non-negative integer, got {errVal s start}" (numberClass start)
      else
        match stop with
        | none => .newStr (String.ofList (x.toList.drop a.toNat))
        | some (.int b) =>
          if b.toInt < 0 then
            .fail s!"SUBSTRING: end must be a non-negative integer, got {errVal s (.int b)}" (numberClass (.int b))
          else if min b.toNat x.length < min a.toNat x.length then .fail "substring start must not exceed end" .range
          else .newStr (String.ofList ((x.toList.drop a.toNat).take (b.toNat - a.toNat)))
        | some v => .fail s!"SUBSTRING: end must be a non-negative integer, got {errVal s v}" (numberClass v)
    | v => .fail s!"SUBSTRING: start must be a non-negative integer, got {errVal s v}" (numberClass v)

/-- What a cell of an array of type `t` holds after `v` is stored: a float
array takes an integer and converts it, and one of a declared width takes a
plain integer in its range. `none` if it does not take `v`. -/
def elemOf : ElemTy → Value → Option Value
  | .any, v => some v
  | .int64, .int x => some (.int x)
  | .float64, .int x => some (.float (F64.ofInt x.toInt))
  | .float64, .float x => some (.float x)
  | .float64, .float32 x => some (.float (F32.widen x))
  | .float32, .int x => some (.float32 (F32.ofInt x.toInt))
  | .float32, .float x => some (.float32 (F32.narrow x))
  | .float32, .float32 x => some (.float32 x)
  | .sized t, .sized x => if x.ty = t then some (.sized x) else none
  | .sized t, .int x => if t.contains x.toInt then some (.sized (t.wrap x.toInt)) else none
  | _, _ => none

/-- The error of a store of `v`, which an array of type `t` does not take. -/
def storeError (s : Store) (t : ElemTy) (v : Value) : KOut :=
  match t, v with
  | .sized w, .int x =>
    .fail s!"typed array of {t.name}: {x.toInt} is out of range for {w.range}" .range
  | _, _ => .fail s!"typed array of {t.name}: cannot store {errVal s v}" .type

/-- `(wrap v)` under `view`: `v`'s own applicative when `v` was unwrapped, else
a new applicative over the operative `v`, if the view admits it. -/
def wrapOut (s : Store) (view : EnvView) (v : Value) : KOut :=
  let no := KOut.fail s!"WRAP: expected an operative, got {errVal s v}" .type
  match v with
  | .loc l =>
    match s.cells l with
    | some (.operative _ e _ _) =>
      if view.admits e then .newWrapped v
      else .fail ("WRAP: this operative receives its caller's environment; name its " ++
        "environment parameter #ignore, or allow it with (wrap operative :read)")
    | some (.unwrapped f) => .val f
    | _ => no
  | _ => no

/-- `(unwrap f)`: the operative `f` was made of, or a new one that applies the
closure or primitive `f` to its operands as they are. -/
def unwrapOut (s : Store) (f : Value) : KOut :=
  let no := KOut.fail s!"UNWRAP: expected an applicative, got {errVal s f}" .type
  match f with
  | .loc l =>
    match s.cells l with
    | some (.wrapped q) => .val q
    | some (.closure ..) | some (.prim _) => .newUnwrapped f
    | some (.record b _) =>
      if b = "SOME" || b = "NONE" then
        .fail (s!"UNWRAP: expected an applicative, got {errVal s f} (use unwrap-option for " ++
          "the value in an Option)")
      else no
    | _ => no
  | _ => no

/-! ## Sizes (`docs/fuel.md`, "Size"; #809)

Each walk stops once it has cost more than `limit`, the units that are left, so
a value whose shared parts make it exponentially large as a tree is safe to
measure. The first argument of each loop is a bound for Lean's termination: an
item costs a unit or has no parts, so four for each unit are enough. -/

/-- `B` of `n` bytes. -/
def blocks (n : Nat) : Nat := (n + 31) / 32

/-- What is measured: `T`, `H`, `L`, `B` of the text of a string or symbol, or
its bytes. -/
inductive Measure where
  | tree | hash | list | text | bytes
deriving DecidableEq

def Measure.ofName : String → Option Measure
  | "T" => some .tree
  | "H" => some .hash
  | "L" => some .list
  | "B" => some .text
  | "BYTES" => some .bytes
  | _ => none

/-- The bytes of the text that `v` names or holds, 0 for anything else. -/
def textBytes (s : Store) (v : Value) : Nat :=
  match v with
  | .sym x => (symbolText x).utf8ByteSize
  | .loc l =>
    match s.cells l with
    | some (.str x) => x.utf8ByteSize
    | _ => 0
  | _ => 0

/-- `L`: the conses of a list. -/
def listLoop (s : Store) (limit : Nat) : Nat → Value → Nat → Nat
  | 0, _, n => n
  | k + 1, v, n =>
    if limit < n then n
    else match v with
      | .loc l =>
        match s.cells l with
        | some (.cons _ d) => listLoop s limit k d (n + 1)
        | _ => n
      | _ => n

/-- `T` of the values on the list, or `H` if not `tree`. `.inr l` marks the end of the
parts of the array at `l`; `inside` has the arrays that are being visited. -/
def treeLoop (s : Store) (limit : Nat) (tree : Bool) :
    Nat → List (Value ⊕ Nat) → List Nat → Nat → Nat
  | 0, _, _, n => n
  | _, [], _, n => n
  | k + 1, .inr l :: todo, inside, n => treeLoop s limit tree k todo (inside.erase l) n
  | k + 1, .inl v :: todo, inside, n =>
    if limit < n then n
    else match v with
      | .sym x =>
        treeLoop s limit tree k todo inside (if tree then n + (blocks (symbolText x).utf8ByteSize - 1) else n)
      | .loc l =>
        match s.cells l with
        | some (.cons a d) => treeLoop s limit tree k (.inl a :: .inl d :: todo) inside (n + 1)
        | some (.str x) => treeLoop s limit tree k todo inside (n + blocks x.utf8ByteSize)
        | some (.record _ vs) =>
          treeLoop s limit tree k (vs.map .inl ++ todo) inside (n + vs.length)
        | some (.condition m d _) =>
          treeLoop s limit tree k (.inl d :: todo) inside (n + 2 + blocks m.utf8ByteSize)
        | some (.array t vs) =>
          if !tree || inside.contains l then treeLoop s limit tree k todo inside n
          else if t == .any && n + vs.size ≤ limit then
            treeLoop s limit tree k (vs.toList.map .inl ++ .inr l :: todo) (l :: inside)
              (n + vs.size)
          else treeLoop s limit tree k todo inside (n + vs.size)
        | _ => treeLoop s limit tree k todo inside n
      | _ => treeLoop s limit tree k todo inside n

/-- `C` of two functions at `l` and `m`: `same` is the price if their parameters
and environments are alike, to which `go` adds that of the bodies; else `n`. -/
def compareBodies (s : Store) (go : List (Bool × Value × Value) → Nat → Nat) (l m : Nat)
    (todo : List (Bool × Value × Value)) (n same : Nat) : Nat :=
  match s.cells l, s.cells m with
  | some a, some b =>
    match alikeSources s a b with
    | some (x, y) =>
      match consOf s x, consOf s y with
      | some (x, .nil), some (y, .nil) => go ((false, x, y) :: todo) same
      | _, _ => go ((false, x, y) :: todo) (same + 1)
    | none => n
  | _, _ => n

/-- `C`: what comparing the pairs on the list costs, up to the first difference.
A pair marked `true` holds two fields of records, and costs 1 more. -/
def compareLoop (s : Store) (limit : Nat) : Nat → List (Bool × Value × Value) → Nat → Nat
  | 0, _, n => n
  | _, [], n => n
  | k + 1, (field, a, b) :: todo, n =>
    let n := if field then n + 1 else n
    if limit < n then n
    else match a, b with
      | .loc l, .loc m =>
        match s.cells l, s.cells m with
        | some (.str x), some (.str y) =>
          if x.utf8ByteSize ≠ y.utf8ByteSize then n
          else
            let n := n + blocks x.utf8ByteSize
            if x = y then compareLoop s limit k todo n else n
        | some (.closure ps _ _ _), some (.closure ..) =>
          if l = m then compareLoop s limit k todo (n + 1 + ps.length)
          else compareBodies s (compareLoop s limit k) l m todo n (n + 1 + ps.length)
        | some (.operative ..), some (.operative ..) =>
          if l = m then compareLoop s limit k todo (n + 1)
          else compareBodies s (compareLoop s limit k) l m todo n (n + 1)
        | some (.wrapped x), some (.wrapped y) | some (.unwrapped x), some (.unwrapped y) =>
          compareLoop s limit k ((false, x, y) :: todo) n
        | some (.cons a₁ d₁), some (.cons a₂ d₂) =>
          if l = m then compareLoop s limit k todo n
          else compareLoop s limit k ((false, a₁, a₂) :: (false, d₁, d₂) :: todo) (n + 1)
        | some (.record x vs), some (.record y ws) =>
          if l = m then compareLoop s limit k todo n
          else if x ≠ y then n
          else if vs.length ≠ ws.length then n + 1
          else compareLoop s limit k ((vs.zip ws).map (fun p => (true, p.1, p.2)) ++ todo) (n + 1)
        | some (.condition x d _), some (.condition y e _) =>
          if l = m then compareLoop s limit k todo n
          else if x.utf8ByteSize ≠ y.utf8ByteSize then n + 1
          else
            let n := n + 1 + blocks x.utf8ByteSize
            if x = y then compareLoop s limit k ((false, d, e) :: todo) n else n
        | _, _ => if valueEq 1 s a b then compareLoop s limit k todo n else n
      | _, _ => if valueEq 1 s a b then compareLoop s limit k todo n else n

def comparePrice (s : Store) (limit : Nat) (a b : Value) : Nat :=
  compareLoop s limit (4 * limit + 8) [(false, a, b)] 0

/-- `C(a, b)` added to `n`, and whether they are equal. Past the limit they
are not compared. -/
def compared (s : Store) (limit n : Nat) (a b : Value) : Nat × Bool :=
  let n := n + comparePrice s (limit - n) a b
  (n, n ≤ limit && valueEq (s.nextFree + 1) s a b)

/-- The price of a search in an association list: 1 for each element examined,
and `C` for each key. -/
def assocLoop (s : Store) (limit : Nat) (key : Value) : Nat → Value → Nat → Nat
  | 0, _, n => n
  | k + 1, al, n =>
    if limit < n then n
    else match consOf s al with
      | some (entry, rest) =>
        match consOf s entry with
        | some (x, _) =>
          let (n, same) := compared s limit (n + 1) key x
          if same then n else assocLoop s limit key k rest n
        | none => assocLoop s limit key k rest (n + 1)
      | none => n

/-- The price of taking the first `x` out of a list: 1 for each element
examined, `C` for each comparison, and 1 for each cons built. -/
def effaceLoop (s : Store) (limit : Nat) (x : Value) : Nat → Value → Bool → Nat → Nat
  | 0, _, _, n => n
  | k + 1, xs, found, n =>
    if limit < n then n
    else match consOf s xs with
      | some (y, rest) =>
        if found then effaceLoop s limit x k rest true (n + 1)
        else
          let (n, same) := compared s limit (n + 1) x y
          effaceLoop s limit x k rest same (if same then n else n + 1)
      | none => n

/-- The price of rebuilding a tree: 1 for each part visited and 1 for each cons
built. A part that `old` equals is not entered; without `old`, each part that is
no cons is looked up in `al`. -/
def substLoop (s : Store) (limit : Nat) (old : Option Value) (al : Value) :
    Nat → List Value → Nat → Nat
  | 0, _, n => n
  | _, [], n => n
  | k + 1, x :: todo, n =>
    if limit < n then n
    else
      let (n, same) := match old with
        | some o => compared s limit (n + 1) o x
        | none => (n + 1, false)
      if same then substLoop s limit old al k todo n
      else match consOf s x, old with
        | some (a, d), _ => substLoop s limit old al k (a :: d :: todo) (n + 1)
        | none, none => substLoop s limit old al k todo (assocLoop s limit x (limit + 2) al n)
        | none, some _ => substLoop s limit old al k todo n

/-- The price of finding `key` in a hash table: `H(key)`, and `C` of the key
with the stored one if it is there. -/
def keyPrice (s : Store) (limit : Nat) (table key : Value) : Nat :=
  match table with
  | .loc l =>
    match s.cells l with
    | some (.table kvs) =>
      let n := treeLoop s limit false (4 * limit + 8) [.inl key] [] 0
      if limit < n then n
      else match kvs.find? fun p => valueEq (s.nextFree + 1) s p.1 key with
        | some p => (compared s limit n key p.1).1
        | none => n
    | _ => 0
  | _ => 0

/-- What a primitive that searches costs, from its name and arguments. -/
def searchPrice (s : Store) (limit : Nat) (name : String) (args : List Value) : Option Nat :=
  match name, args with
  | "C", [a, b] => some (comparePrice s limit a b)
  | "KEY", [table, key] => some (keyPrice s limit table key)
  | "ASSOC", [key, al] => some (assocLoop s limit key (limit + 2) al 0)
  | "EFFACE", [x, xs] => some (effaceLoop s limit x (limit + 2) xs false 0)
  | "SUBST", [old, tree] => some (substLoop s limit (some old) .nil (4 * limit + 8) [tree] 0)
  | "SUBLIS", [al, tree] => some (substLoop s limit none al (4 * limit + 8) [tree] 0)
  | _, _ => none

/-- The size `m` of `v`, or more than `limit`. -/
def measure (s : Store) (limit : Nat) (m : Measure) (v : Value) : Nat :=
  match m with
  | .tree => treeLoop s limit true (4 * limit + 8) [.inl v] [] 0
  | .hash => treeLoop s limit false (4 * limit + 8) [.inl v] [] 0
  | .list => listLoop s limit (limit + 2) v 0
  | .text => blocks (textBytes s v)
  | .bytes => textBytes s v

/-- What library primitive `p` does on the evaluated `args`. -/
def KPrim.out (p : KPrim) (args : List Value) (s : Store) : KOut :=
  let one (name : String) (k : Value → KOut) : KOut :=
    match args with
    | [v] => k v
    | _ => .fail s!"{name} requires exactly one argument" .arity
  let sized := args.any isSized
  match p with
  | .intern =>
    one "intern" fun v =>
      match v, strOf s v with
      | .sym x, _ => .val (.sym (symbolText x))
      | _, some x =>
        -- `(intern "nil")` is a symbol, not the empty list, as in the reference.
        .val (.sym (Datum.upperString x))
      | _, none => .fail s!"INTERN: expected a string or symbol, got {errVal s v}" .type
  | .kindOf => one "$kind-of" fun v => .val (.sym (Lamedh.kindOf s v))
  | .wrap =>
    match args with
    | [v] | [v, .sym ":IGNORE"] => wrapOut s .ignore v
    | [v, .sym ":READ"] => wrapOut s .read v
    | [_, w] => .fail s!"WRAP: the environment view must be :ignore or :read, got {errVal s w}"
    | _ => .fail "wrap takes an operative and an optional environment view"
  | .unwrap => one "unwrap" (unwrapOut s)
  | .scan =>
    match args with
    | [form, names, env, root, shapes, skin] =>
      let (cs, v) := Scan.run s form names env root shapes skin
      .code cs v
    | _ => .fail "$scan takes 6 arguments" .arity
  | .late =>
    match args with
    | [.sym x, v, root] => .val (.ofBool (isMacro s v && Scan.valueIn s x root == some v))
    | _ => .fail "$late-p takes 3 arguments" .arity
  | .takesForms =>
    one "$takes-forms-p" fun v => .val (.ofBool (Scan.isOperative s v))
  | .operator =>
    match args with
    | [.sym x, env] =>
      match Scan.valueIn s x env with
      | some (.loc l) =>
        match s.cells l with
        | some (.operative o ..) =>
          if o == ParamTree.hidden then .renamed l (o ++ x) else .val (.loc l)
        | _ => .val (.loc l)
      | some v => .val v
      | none => .fail s!"unbound variable: {symbolText x}" .unbound
    | _ => .fail "$operator takes a symbol and an environment" .arity
  | .matchOperands =>
    match args with
    | [t, .loc l] =>
      match ParamTree.matchFrame s t l with
      | .ok vs => .newArray .any vs.toArray
      | .error (m, c) => .fail m c
    | _ => .fail "$match-operands takes a tree and an environment" .arity
  | .atomEqual =>
    match args with
    | [a, b] => .val (.ofBool (atomValueEq s a b))
    | _ => .fail "$atom-equal requires exactly two arguments" .arity
  | .source =>
    one "$source" fun v => let (cs, r) := sourceForm s v; .code cs r
  | .operandsTree =>
    match args with
    | [.loc l] =>
      match s.cells l with
      | some (.operative _ _ b _) =>
        match ParamTree.ofBody b with
        | some d => .datum d
        | none => .fail "$operands-tree: not an operative with a parameter tree"
      | _ => .fail "$operands-tree: not an operative with a parameter tree"
    | _ => .fail "$operands-tree takes an operative" .arity
  | .concat =>
    match args.find? (fun v => (strOf s v).isNone) with
    | some v => .fail s!"CONCAT: expected strings, got {errVal s v}" .type
    | none => .newStr (String.join (args.filterMap (strOf s)))
  | .substring =>
    match args with
    | [x, a] => substringOut s x a none
    | [x, a, b] => substringOut s x a (some b)
    | _ => .fail "substring takes 2 or 3 arguments: (substring s start [end])" .arity
  | .stringLength =>
    one "string-length*" fun v =>
      match strOf s v with
      | some x => .val (.int (BitVec.ofNat 64 x.length))
      | none => .fail s!"STRING-LENGTH*: expected a string, got {errVal s v}" .type
  | .stringCodes =>
    one "string->codes" fun v =>
      match strOf s v with
      | some x => .list (x.toList.map fun c => .int (BitVec.ofNat 64 c.toNat))
      | none => .fail s!"STRING->CODES: expected a string, got {errVal s v}" .type
  | .codesString =>
    one "codes->string" fun v =>
      match charsOf s (s.nextFree + 1) v with
      | some cs => .newStr (String.ofList cs)
      | none => .fail s!"CODES->STRING: expected a list of code points, got {errVal s v}" .type
  | .princText => one "princ-to-string" fun v => if (strOf s v).isSome then .val v else .newStr (messageText s v)
  | .prin1Text => one "prin1-to-string" fun v => .newStr (prin1 s v)
  | .quotient =>
    if sized then sizedDivision "/" s Int.tdiv args
    else match args.map uncharacter, toFloats args with
    | [.int x, .int y], _ => division "/" "" s Int.tdiv [.int x, .int y]
    | [a, b], .ok [x, y] =>
      -- A `float32` quotient unless a float64 takes part.
      if !isFloat a && !isFloat b && (isFloat32 a || isFloat32 b) then
        match toFloat32 a, toFloat32 b with
        | some x, some y => .val (.float32 (F32.div x y))
        | _, _ => .fail "/: expected a number" .type
      else .val (.float (F64.div x y))
    | [_, _], .error v => .fail s!"/: expected a number, got {errVal s v}" .type
    | _, _ => .fail "/ requires exactly two arguments" .arity
  | .mod =>
    match args with
    | [_, _] =>
      if sized then sizedDivision "MOD" s Int.emod args
      else division "MOD" "integer arguments" s Int.emod args
    | _ => division "MOD" "integer arguments" s Int.emod args
  | .remainder =>
    -- The reference sets the flag for the one quotient that overflows.
    match args with
    | [.int x, .int y] =>
      if x = BitVec.intMin 64 ∧ y = -1 then .wrapped (.int 0)
      else division "REMAINDER" "numbers" s Int.tmod args
    | [_, _] =>
      if sized then sizedDivision "REMAINDER" s Int.tmod args
      else division "REMAINDER" "numbers" s Int.tmod args
    | _ => division "REMAINDER" "numbers" s Int.tmod args
  | .gt =>
    match args with
    | a :: b :: rest =>
      if sized then
        match sizedCompare "greaterp" .gt s args with
        | .ok r => .val (.ofBool r)
        | .error m => .fail m .type
      else match chainFrom .gt a (b :: rest) with
      | .ok r => .val (.ofBool r)
      | .error q => .fail s!"GREATERP: expected a number, got {errVal s (badOf q)}" .type
    | _ => .fail "greaterp requires at least 2 args" .arity
  | .logand =>
    if sized then sizedBits "LOGAND" s (fun _ => (· &&& ·)) (-1) args
    else bitFold "LOGAND" s (· &&& ·) (BitVec.allOnes 64) args
  | .logior =>
    if sized then sizedBits "LOGOR" s (fun _ => (· ||| ·)) 0 args
    else bitFold "LOGOR" s (· ||| ·) 0 args
  | .logxor =>
    if sized then sizedBits "LOGXOR" s (fun _ => (· ^^^ ·)) 0 args
    else bitFold "LOGXOR" s (· ^^^ ·) 0 args
  | .ash =>
    match args with
    | [.sized x, .int k] => .ofPair (x.shift k.toInt)
    | [.sized x, k] => badShift "ASH" s (.sized x) k
    | _ => int2 "ASH" "integer arguments" s ashOut args
  | .lognot =>
    one "lognot" fun v =>
      match v with
      | .int x => .val (.int (~~~x))
      | .sized x => .val (.sized ⟨x.ty, ~~~x.bits⟩)
      | _ => .fail s!"LOGNOT: expected an integer argument, got {errVal s v}" .type
  | .rot =>
    -- To the left, by the count modulo the width.
    match args with
    | [.sized x, .int k] =>
      .val (.sized ⟨x.ty, x.bits.rotateLeft (k.toInt.emod x.ty.width).toNat⟩)
    | [.sized x, k] => badShift "ROT" s (.sized x) k
    | _ =>
      int2 "ROT" "integer arguments" s (fun x k => .val (.int (x.rotateLeft (k.toInt.emod 64).toNat))) args
  | .makeTable =>
    match args with
    | [] => .newTable []
    | _ => .fail "make-hash-table takes no arguments" .arity
  | .gethash =>
    match args with
    | [h, key] =>
      match tableOf s h with
      | some (_, t) => .val ((tableGet s key t).getD .nil)
      | none =>
        .fail s!"GETHASH: first argument must be the hash table (collection first), got {errVal s h}" .type
    | _ => .fail "gethash takes exactly two arguments: table key" .arity
  | .sethash =>
    match args with
    | [h, key, v] =>
      match tableOf s h with
      | some (l, t) => .setTable l (tablePut s key v t) .t
      | none =>
        .fail s!"SETHASH/SET-BANG: expected a hash table as its first argument, got {errVal s h}" .type
    | _ => .fail "sethash/set-bang takes exactly three arguments" .arity
  | .remhash =>
    match args with
    | [h, key] =>
      match tableOf s h with
      | some (l, t) =>
        .setTable l (t.filter fun e => !valueEq (s.nextFree + 1) s e.1 key) .t
      | none =>
        .fail s!"REMHASH: first argument must be the hash table (collection first), got {errVal s h}" .type
    | _ => .fail "remhash takes exactly two arguments: table key" .arity
  | .keys =>
    one "keys" fun h =>
      match tableOf s h with
      | some (_, t) => .list (t.map Prod.fst)
      | none => .fail s!"KEYS: expected a hash table as its first argument, got {errVal s h}" .type
  | .array =>
    match args with
    | [.int n] =>
      if n.toInt < 0 then
        .fail s!"ARRAY: size must be a non-negative integer, got {errVal s (.int n)}" (numberClass (.int n))
      else .newArray .any (Array.replicate n.toNat .nil)
    | [v] => .fail s!"ARRAY: size must be a non-negative integer, got {errVal s v}" (numberClass v)
    | _ => .fail "array takes exactly one argument" .arity
  | .fetch =>
    match args with
    | [a, i] =>
      match arrayOf s a, i with
      | none, _ => .fail s!"AREF/FETCH: first argument must be an array, got {errVal s a}" .type
      | some (_, _, vs), .int j =>
        if j.toInt < 0 then
          .fail s!"AREF/FETCH: index must be a non-negative integer, got {errVal s i}" (numberClass i)
        else
          match vs[j.toNat]? with
          | some v => .val v
          | none => .fail s!"aref/fetch: index {j.toNat} out of bounds (length {vs.size})" .range
      | some _, _ => .fail s!"AREF/FETCH: index must be a non-negative integer, got {errVal s i}" (numberClass i)
    | _ => .fail "aref/fetch requires exactly two arguments" .arity
  | .store =>
    match args with
    | [a, i, v] =>
      match arrayOf s a, i with
      | none, _ => .fail s!"STORE: first argument must be an array, got {errVal s a}" .type
      | some (l, t, vs), .int j =>
        if j.toInt < 0 then
          .fail s!"STORE: index must be a non-negative integer, got {errVal s i}" (numberClass i)
        else
          -- What the array does not take is an error before the index is.
          match elemOf t v with
          | none => storeError s t v
          | some w =>
            if j.toNat < vs.size then .setArray l (vs.setIfInBounds j.toNat w) v
            else
              let who := if t = .any then "store" else "typed array"
              .fail s!"{who}: index {j.toNat} out of bounds (length {vs.size})" .range
      | some _, _ => .fail s!"STORE: index must be a non-negative integer, got {errVal s i}" (numberClass i)
    | _ => .fail "store requires exactly three arguments" .arity
  | .arrayLength =>
    one "array-length*" fun a =>
      match arrayOf s a with
      | some (_, _, vs) => .val (.int (BitVec.ofNat 64 vs.size))
      | none => .fail s!"ARRAY-LENGTH*: argument must be an array, got {errVal s a}" .type
  | .recordNew =>
    match args with
    | .sym b :: vs => .newRecord b vs
    | _ => .fail "$record-new requires a brand" .arity
  | .recordBrand =>
    one "record-brand" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.record b _) => .val (.sym b)
        | _ => .val .nil
      | _ => .val .nil
  | .recordFields =>
    one "record-fields" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.record _ vs) => .list vs
        | _ => .fail s!"RECORD-FIELDS: not a record value, got {errVal s v}" .type
      | _ => .fail s!"RECORD-FIELDS: not a record value, got {errVal s v}" .type
  | .makeError =>
    match args with
    | m :: rest => .newCondition (messageText s m) (rest.headD .nil) .user
    | [] => .fail "make-error requires a message" .arity
  | .errorMessage =>
    one "error-message" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.condition m _ _) => .newStr m
        | some (.record ..) => .newStr (prin1 s v)
        | _ => .fail s!"ERROR-MESSAGE: expected an error value, got {errVal s v}" .type
      | _ => .fail s!"ERROR-MESSAGE: expected an error value, got {errVal s v}" .type
  | .errorClass =>
    match args with
    | v :: _ =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.condition _ _ c) => .val c.name
        | some (.record ..) => .val .nil
        | _ => .fail s!"ERROR-CLASS: expected an error value, got {errVal s v}" .type
      | _ => .fail s!"ERROR-CLASS: expected an error value, got {errVal s v}" .type
    | [] => .fail "error-class requires an error value" .type
  | .makeNativeError =>
    match args with
    | [c, m] =>
      match ErrorClass.ofName c, strOf s m with
      | some c, some m => .newCondition m .nil c
      | none, _ =>
        .fail s!"$MAKE-NATIVE-ERROR: expected a class name or nil, got {errVal s c}" .type
      | _, none =>
        .fail s!"$MAKE-NATIVE-ERROR: expected a string, got {errVal s m}" .type
    | _ => .fail "$make-native-error requires a class and a message" .arity
  | .errorData =>
    one "error-data" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.condition _ d _) => .val d
        | some (.record ..) => .val v
        | _ => .fail s!"ERROR-DATA: expected an error value, got {errVal s v}" .type
      | _ => .fail s!"ERROR-DATA: expected an error value, got {errVal s v}" .type
  | .write =>
    one "$write-string" fun v =>
      match strOf s v with
      | some x => .write x
      | none => .fail s!"$WRITE-STRING: expected a string, got {errVal s v}" .type
  | .round =>
    match args with
    | [.sym m, v] =>
      let mode : Option F64.Mode := match m with
        | "FLOOR" => some .floor
        | "CEILING" => some .ceiling
        | "ROUND" => some .round
        | "TRUNCATE" => some .truncate
        | _ => none
      match mode, toFloat v with
      | some mode, some x => .val (.int (BitVec.ofInt 64 (F64.toInt mode x)))
      | some _, none => .fail s!"{m}: expected a number, got {errVal s v}" .type
      | none, _ => .fail "$round requires a rounding mode" .arity
    | _ => .fail "$round requires a rounding mode and a number" .arity
  | .sqrt =>
    one "sqrt" fun v =>
      match toFloat v with
      | some x =>
        if isFloat32 v then .val (.float32 (F32.narrow (F64.sqrt x))) else .val (.float (F64.sqrt x))
      | none => .fail s!"SQRT: expected a number, got {errVal s v}" .type
  | .libm =>
    -- `($libm 'NAME x)`; `($libm 'EXPT x y)` and `($libm 'SAME-BITS x y)`,
    -- which answers 1.0 or 0.0, take two numbers.
    let run (op : String) (v w : Value) :=
      match toFloat v, toFloat w with
      | some x, some y =>
        match hostLibm op x y with
        | some r => KOut.val (.float r)
        | none => .fail s!"$LIBM: no function {op}"
      | none, _ => .fail s!"{op}: expected a number, got {errVal s v}" .type
      | _, none => .fail s!"{op}: expected a number, got {errVal s w}" .type
    match args with
    | [.sym op, v] =>
      if op == "EXPT" || op == "SAME-BITS" then .fail s!"$LIBM: {op} takes two numbers" .arity
      else run op v v
    | [.sym op, v, w] =>
      if op == "EXPT" || op == "SAME-BITS" then run op v w
      else .fail s!"$LIBM: {op} takes one number" .arity
    | _ => .fail "$libm requires a name and numbers" .arity
  | .functionInfo =>
    one "$function-info" fun v => .list (hostFunctionInfo s v)
  | .envBindings =>
    one "$env-bindings" fun v =>
      match v with
      | .loc l => .list (hostEnvBindings s s.nextFree l)
      | _ => .fail s!"$ENV-BINDINGS: expected an environment, got {errVal s v}" .type
  | .envTable =>
    match args with
    | [.loc l, skip] =>
      match tableOf s skip with
      | some (_, t) => .newTable (hostEnvTable s l skip t)
      | none => .fail s!"$ENV-TABLE: expected a hash table, got {errVal s skip}" .type
    | _ => .fail "$env-table takes an environment and a hash table" .arity
  | .float =>
    match args with
    | [.sized x] => .val (.float (F64.ofInt x.toInt))
    | [v] =>
      match toFloat v with
      | some x => .val (.float x)
      | none => .fail s!"FLOAT: expected a number, got {errVal s v}" .type
    | _ => .fail "float requires exactly 1 argument(s)" .arity
  | .convert =>
    -- `($int-convert 'TO 'U8 args)` is the call `(to-u8 . args)`.
    match args with
    | [.sym how, .sym ty, xs] =>
      let name := how ++ "-" ++ ty
      let t := IntTy.all.find? (·.name == ty)
      let least : Int := (t.map IntTy.least).getD (-(2 ^ 63))
      let greatest : Int := (t.map IntTy.greatest).getD (2 ^ 63 - 1)
      let run (i : Int) : KOut :=
        if how = "TO" ∧ ¬(least ≤ i ∧ i ≤ greatest) then
          .fail s!"{name}: {i} is out of range for {ty} ({least}..={greatest})" .range
        else
          let i := if how = "SATURATE" then max least (min greatest i) else i
          .val (match t with
            | some t => .sized (t.wrap i)
            | none => .int (BitVec.ofInt 64 i))
      match (listParts s (s.nextFree + 1) xs).1 with
      | [.int x] => run x.toInt
      | [.sized x] => run x.toInt
      | [v] => .fail s!"{name}: expected an integer, got {errVal s v}" .type
      | _ => .fail s!"{name} requires exactly one argument" .arity
    | _ => .fail "$int-convert takes a conversion, a type and the arguments" .arity
  | .float32 =>
    match args with
    | [v] =>
      match toFloat32 v with
      | some x => .val (.float32 x)
      | none => .fail s!"FLOAT32: expected a number, got {errVal s v}" .type
    | _ => .fail "float32 requires exactly 1 argument(s)" .arity
  | .makeChar =>
    one "make-char" fun v =>
      match v with
      | .int n =>
        if 0 ≤ n.toInt ∧ n.toInt ≤ 255 then .val (.char (n.setWidth 8))
        else .fail s!"make-char: {n.toInt} out of range 0–255" .range
      | _ => .fail s!"MAKE-CHAR: expected a non-negative integer, got {errVal s v}" (numberClass v)
  | .stringNumber =>
    one "string->number" fun v =>
      match strOf s v with
      | none => .fail s!"STRING->NUMBER: expected a string, got {errVal s v}" .type
      | some x =>
        let blank (c : Char) : Bool := c.isWhitespace || c == '\x0b' || c == '\x0c'
        let cs := ((x.toList.dropWhile blank).reverse.dropWhile blank).reverse
        match Skin.numberOfText cs with
        | some (.int i) => .val (.int (BitVec.ofInt 64 i))
        | some (.float x _) => .val (.float x)
        | some (.float32 x) => .val (.float32 x)
        | some (.sized x) => .val (.sized x)
        | _ => .val .nil
  | .readString =>
    one "read-from-string" fun v =>
      match strOf s v with
      | none => .fail s!"READ-FROM-STRING: expected a string, got {errVal s v}" .type
      | some x =>
        match Skin.readAll x with
        | .ok [d] => .datum d
        | .ok [] => .fail "empty input"
        | .ok _ => .fail "parse error: unexpected trailing input" .type
        | .error e => .fail e
  | .readAll =>
    one "$read-all" fun v =>
      match strOf s v with
      | none => .fail s!"READ-STRING: expected a string, got {errVal s v}" .type
      | some x =>
        match Skin.readAll x with
        | .ok ds => .datum (ds.foldr .cons .nil)
        | .error e => .fail e
  | .readPositioned =>
    one "$read-positioned" fun v =>
      match strOf s v with
      | none => .fail s!"READ-ALL-POSITIONED: expected a string, got {errVal s v}" .type
      | some x =>
        match Skin.readPositioned x with
        | .ok ds =>
          let triple := fun (d, line, col) =>
            Datum.Datum.cons d (.cons (.int line) (.cons (.int col) .nil))
          .datum (ds.foldr (fun t rest => .cons (triple t) rest) .nil)
        | .error e => .fail e
  | .fencedP =>
    match args with
    | [] => .val (.ofBool (s.mask.isSome || !s.budget.own))
    | _ => .fail "$fenced-p takes no arguments" .arity
  | .maskAllows =>
    match args with
    | [.sym c] =>
      .val (.ofBool (match s.mask with
        | none => true
        | some m => m.contains (Datum.upperString c)))
    | [_] => .fail "CAPABILITY-MASK-ALLOWS-P: argument must be a symbol" .type
    | _ => .fail "capability-mask-allows-p takes exactly one argument" .arity
  | .fuelSet =>
    match args with
    | [v] =>
      let old := match s.budget.left with
        | none => Value.nil
        | some n => .int (BitVec.ofNat 64 n)
      let set (n : Option Nat) : KOut :=
        let ok := s.budget.own || match n, s.budget.left with
          | some n, some r => n ≤ r
          | _, _ => false
        if ok then .fuel n old
        else .fail "kernel-fuel-set!: cannot widen or disarm inside a fuel fence"
      match v with
      | .nil => set none
      | .int n =>
        if n.toInt < 0 then
          .fail s!"KERNEL-FUEL-SET!: expected a non-negative integer or nil, got {errVal s v}" (numberClass v)
        else set (some n.toNat)
      | _ => .fail s!"KERNEL-FUEL-SET!: expected a non-negative integer or nil, got {errVal s v}" (numberClass v)
    | _ =>
      .fail "kernel-fuel-set! takes exactly one argument (a non-negative integer or nil)" .type
  | .fuelRemaining =>
    match args with
    | [] =>
      .val (match s.budget.left with
        | none => .nil
        | some n => .int (BitVec.ofNat 64 n))
    | _ => .fail "kernel-fuel-remaining takes no arguments" .arity
  | .payer =>
    match args with
    | [.sym "PROGRAM", v] => .payer .program v
    | [.sym "PARTS", v] => .payer .parts v
    | [.sym "OPERANDS", v] => .payer .operands v
    | _ => .fail "$pay-as: expected PROGRAM, PARTS or OPERANDS, and a value" .type
  | .charge =>
    match args with
    | [.int n] => .charge n.toInt.toNat
    | _ => .fail "$charge: expected an integer" .type
  | .prices => one "$prices!" .prices
  | .budgetEnter =>
    match args with
    | [.int n] => .budgetEnter n.toInt.toNat
    | _ => .fail "$budget-enter: expected an integer" .type
  | .budgetLeave =>
    one "$budget-leave" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.array _ fs) => .budgetLeave (.ofFields fs.toList)
        | _ => .fail "$budget-leave: expected a budget" .type
      | _ => .fail "$budget-leave: expected a budget" .type
  | .size =>
    match s.budget.left, args with
    | none, _ => .val (.int 0)
    | some left, [.sym m, v] =>
      match Measure.ofName m with
      | some m => .val (.int (BitVec.ofNat 64 (measure s left m v)))
      | none => .fail "$size: unknown measure"
    | some left, .sym m :: vs =>
      match searchPrice s left m vs with
      | some n => .val (.int (BitVec.ofNat 64 n))
      | none => .fail "$size: expected a measure and its values" .type
    | _, _ => .fail "$size: expected a measure and its values" .type
  | .internExact =>
    -- The name as it is, for EXPLODE and IMPLODE, which keep its case.
    one "$intern-exact" fun v =>
      match strOf s v with
      | some x => .val (.sym x)
      | none => .fail s!"$INTERN-EXACT: expected a string, got {errVal s v}" .type
  | .typedArray =>
    match args with
    | [.int n, .sym t] =>
      if n.toInt < 0 then
        .fail s!"TYPED-ARRAY: size must be a non-negative integer, got {errVal s (.int n)}" (numberClass (.int n))
      else
        match t with
        | "INT64" | "S64" => .newArray .int64 (Array.replicate n.toNat (.int 0))
        | "FLOAT64" => .newArray .float64 (Array.replicate n.toNat (.float (F64.zero false)))
        | "FLOAT32" => .newArray .float32 (Array.replicate n.toNat (.float32 (F32.zero false)))
        | _ =>
          match IntTy.all.find? (·.name == t) with
          | some w => .newArray (.sized w) (Array.replicate n.toNat (.sized (w.wrap 0)))
          | none => .fail (s!"TYPED-ARRAY: unknown element type '{symbolText t}', expected 'int64, " ++
              "'float64, 'float32 or a declared width ('s8 .. 'u64)") .type
    | [.int n, v] =>
      if n.toInt < 0 then
        .fail s!"TYPED-ARRAY: size must be a non-negative integer, got {errVal s (.int n)}" (numberClass (.int n))
      else .fail s!"TYPED-ARRAY: element type must be a symbol, got {errVal s v}" .type
    | [v, _] => .fail s!"TYPED-ARRAY: size must be a non-negative integer, got {errVal s v}" (numberClass v)
    | _ => .fail "typed-array takes exactly two arguments (n elem-type)" .arity

/-- Apply library primitive `p` to its evaluated arguments. The store is read
first and then acted on, so that the action owns it (no copy). -/
def KPrim.apply (p : KPrim) (args : List Value) (s : Store) : Outcome :=
  let r := p.out args s
  r.run s

/-- Apply a primitive to its evaluated arguments (D3; the library primitives, #1018). -/
def Prim.apply : Prim → List Value → Store → Outcome
  | .cons, args, s =>
    match args with
    | [a, d] =>
      let (n, s₁) := s.alloc (.cons a d)
      .ok (.loc n) s₁
    | _ => raise "cons requires exactly two arguments" s .arity
  | .car, args, s => carCdr "car" "CAR" (fun a _ => a) args s
  | .cdr, args, s => carCdr "cdr" "CDR" (fun _ d => d) args s
  | .eq, args, s =>
    match args with
    | [a, b] => .ok (.ofBool (eqValue s a b)) s
    | _ => raise "eq requires exactly two arguments" s .arity
  | .atom, args, s =>
    match args with
    | [v] => .ok (.ofBool !(isCons s v)) s
    | _ => raise "atom requires exactly one argument" s .arity
  | .null, args, s =>
    match args with
    | [.nil] => .ok .t s
    | [_] => .ok .nil s
    | _ => raise s!"NULL: expected 1 argument, got {args.length}" s .arity
  -- The sum of no floats is -0.0, the unit of float addition.
  | .add, args, s =>
    arith "+" (·.foldl F64.add (F64.zero true)) (·.foldl F32.add (F32.zero true))
      (·.fold (· + ·) 0 false)
      (arithFold "+" (· + ·) (· + ·) 0) args s
  | .mul, args, s =>
    arith "*" (·.foldl F64.mul F64.one) (·.foldl F32.mul (F32.narrow F64.one))
      (·.fold (· * ·) 1 false)
      (arithFold "*" (· * ·) (· * ·) 1) args s
  | .sub, args, s => arith "-" subFloats subFloats32 subSized subInts args s
  | .lt, args, s => lessChain args s
  | .numEq, args, s => numEqChain args s
  | .error, args, s =>
    match args with
    | [] => raise "Error" s .user
    | v :: rest =>
      if isCondition s v || isRecord s v then .err v s
      else
        let data :=
          match rest with
          | d :: _ => d
          | [] => .nil
        let (c, s₁) := s.alloc (.condition (messageText s v) data .user)
        .err (.loc c) s₁
  | .setFlag, args, s => flagOp "set-flag" "SET-FLAG" (fun s f => .ok .t (s.setFlag f)) args s
  | .clearFlag, args, s =>
    flagOp "clear-flag" "CLEAR-FLAG" (fun s f => .ok .t (s.clearFlag f)) args s
  | .flagSetP, args, s =>
    flagOp "flag-set-p" "FLAG-SET-P" (fun s f => .ok (.ofBool (s.flagSet f)) s) args s
  | .clearAllFlags, args, s =>
    match args with
    | [] => .ok .t { s with flags := [] }
    | _ => raise "clear-all-flags takes no arguments" s .arity
  -- The environment primitives (`Prim.needsEnv`) are applied by
  -- `applyPrim` (`Lamedh.Eval`), which has the current environment and the
  -- evaluator; the evaluator never calls `Prim.apply` on them.
  | p@.eval, _, s | p@.theEnvironment, _, s | p@.makeEnvironment, _, s
  | p@.envLookup, _, s | p@.envDefine, _, s | p@.envSet, _, s
  | p@.featureEnabledP, _, s =>
    raise s!"core error: {p.name} needs the current environment" s
  | .k p, args, s => p.apply args s

end Lamedh
