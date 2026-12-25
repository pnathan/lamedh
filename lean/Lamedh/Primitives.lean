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

Integer `+`, `-` and `*` fold left over their operands. A step whose exact
result is outside the signed 64-bit range wraps and sets the `OVERFLOW`
flag (`Store.flags`, #1001), as the reference's `checked_*`/`wrapping_*`
fold does; unary `-` of the minimum sets it too. A non-integer operand
signals at its position, so a flag set by an earlier step stays set in the
error's store. The flag primitives take one symbol or string (none for
`clear-all-flags`) and return `T`, or `T`/`NIL` for `flag-set-p`.

Not modelled: floats and characters (not in the D7 value domain). Truth is "not `NIL`"; the true value returned is the symbol `T`.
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
and operatives, brand and fields on records, identity on environments,
arrays and hash tables. Different kinds are never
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
  | v :: _, s => raise s!"{name}: expected a number, got {errVal s v}" s

/-- The flag name an argument denotes: a symbol's name or a string's text.
`NAME: expected a symbol or string, got X` otherwise. -/
def flagName (upper : String) (s : Store) (v : Value) : Except String String :=
  match v with
  | .sym x => .ok x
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
    | .error m => raise m s
  | _ => raise s!"{lower} requires exactly one argument" s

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

/-! ## The library primitives (#1018)

A library primitive reads the store and answers with a `KOut`, one of the few
ways it may act; `KOut.run` is the only place that acts. So what holds of
every such action (it adds no frame, it changes no frame and no immutable
cell) is proved once, for `KOut.run`, not once for each primitive.

Arities and messages are the reference's, checked against it by
`conformance/ports/run-skin.py` and the `#guard`s of `LamedhTest/KPrim.lean`. -/

/-- What a library primitive does. -/
inductive KOut where
  /-- Return a value; the store is unchanged. -/
  | val : Value → KOut
  /-- Return a value and set the `OVERFLOW` flag. -/
  | wrapped : Value → KOut
  /-- Allocate an array, a hash table, a string, a record or a condition. -/
  | newArray : Array Value → KOut
  | newTable : KOut
  | newStr : String → KOut
  | newRecord : String → List Value → KOut
  | newCondition : String → Value → KOut
  /-- Allocate a proper list. -/
  | list : List Value → KOut
  /-- Replace the contents of the array or hash table at a location, and
  return the value. -/
  | setArray : Nat → Array Value → Value → KOut
  | setTable : Nat → List (Value × Value) → Value → KOut
  /-- Append to the output, and return `NIL`. -/
  | write : String → KOut
  /-- Signal an error. -/
  | fail : String → KOut

/-- Replace the cell at `l`. Every other location, and `nextFree`, is
unchanged, and so is the capability mask. -/
def Store.set (s : Store) (l : Nat) (c : Cell) : Store :=
  let ⟨a, m, f, o⟩ := s
  ⟨a.setIfInBounds l c, m, f, o⟩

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

/-- Carry out what a library primitive does. A replacement is refused where
the location holds no array or hash table; `KPrim.out` asks for none. -/
def KOut.run (r : KOut) (s : Store) : Outcome :=
  match r with
  | .val v => .ok v s
  | .wrapped v => .ok v (s.setFlag "OVERFLOW")
  | .newArray vs => let (l, s₁) := s.alloc (.array vs); .ok (.loc l) s₁
  | .newTable => let (l, s₁) := s.alloc (.table []); .ok (.loc l) s₁
  | .newStr x => let (l, s₁) := s.alloc (.str x); .ok (.loc l) s₁
  | .newRecord b vs => let (l, s₁) := s.alloc (.record b vs); .ok (.loc l) s₁
  | .newCondition m d => let (l, s₁) := s.alloc (.condition m d); .ok (.loc l) s₁
  | .list vs => let (v, s₁) := allocList s vs; .ok v s₁
  | .setArray l vs v =>
    match s.cells l with
    | some (.array _) => .ok v (s.set l (.array vs))
    | _ => raise "core error: not an array" s
  | .setTable l t v =>
    match s.cells l with
    | some (.table _) => .ok v (s.set l (.table t))
    | _ => raise "core error: not a hash table" s
  | .write x => .ok .nil (s.write x)
  | .fail m => raise m s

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

def arrayOf (s : Store) : Value → Option (Nat × Array Value)
  | .loc l =>
    match s.cells l with
    | some (.array vs) => some (l, vs)
    | _ => none
  | _ => none

/-- The kind of a value, as a symbol's name. The Skin defines the type
predicates from it. -/
def kindOf (s : Store) : Value → String
  | .int _ => "INTEGER"
  | .sym _ => "SYMBOL"
  | .nil => "NULL"
  | .loc l =>
    match s.cells l with
    | some (.cons ..) => "CONS"
    | some (.str _) => "STRING"
    | some (.env ..) => "ENVIRONMENT"
    | some (.closure ..) | some (.prim _) | some (.wrapped _) => "FUNCTION"
    | some (.operative ..) | some (.unwrapped _) => "OPERATIVE"
    | some (.condition ..) => "CONDITION"
    | some (.array _) => "ARRAY"
    | some (.table _) => "HASH-TABLE"
    | some (.record ..) => "RECORD"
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
  | [x, y] => .fail s!"{name}: expected {kind}, got {errVal s x} and {errVal s y}"
  | _ => .fail s!"{name.map Char.toLower} requires exactly two arguments"

/-- An integer division; `f` is the exact operation. -/
def division (name kind : String) (s : Store) (f : Int → Int → Int) : List Value → KOut :=
  int2 name kind s fun x y => if y = 0 then .fail "Division by zero" else .ofInt (f x.toInt y.toInt)

/-- A bitwise fold. -/
def bitFold (name : String) (s : Store) (op : BitVec 64 → BitVec 64 → BitVec 64)
    (acc : BitVec 64) : List Value → KOut
  | [] => .val (.int acc)
  | .int x :: vs => bitFold name s op (op acc x) vs
  | v :: _ => .fail s!"{name}: expected integer arguments, got {errVal s v}"

/-- `(ash x k)`: `x * 2^k` for `k ≥ 0`, exact value wrapped; the arithmetic
right shift otherwise. A shift of 64 or more is computed at 64, which has
the same wrapped result and the same overflow. -/
def ashOut (x k : BitVec 64) : KOut :=
  let i := k.toInt
  if 0 ≤ i then .ofInt (x.toInt * 2 ^ min i.toNat 64)
  else .val (.int (x.sshiftRight (min (-i).toNat 64)))

/-- `(substring str start [end])`, by character; an `end` past the string is
its length. -/
def substringOut (s : Store) (str start : Value) (stop : Option Value) : KOut :=
  match strOf s str with
  | none => .fail s!"SUBSTRING: expected a string, got {errVal s str}"
  | some x =>
    match start with
    | .int a =>
      if a.toInt < 0 then
        .fail s!"SUBSTRING: start must be a non-negative integer, got {errVal s start}"
      else
        match stop with
        | none => .newStr (String.ofList (x.toList.drop a.toNat))
        | some (.int b) =>
          if b.toInt < 0 then
            .fail s!"SUBSTRING: end must be a non-negative integer, got {errVal s (.int b)}"
          else if b.toNat < a.toNat then .fail "substring start must not exceed end"
          else .newStr (String.ofList ((x.toList.drop a.toNat).take (b.toNat - a.toNat)))
        | some v => .fail s!"SUBSTRING: end must be a non-negative integer, got {errVal s v}"
    | v => .fail s!"SUBSTRING: start must be a non-negative integer, got {errVal s v}"

/-- What library primitive `p` does on the evaluated `args`. -/
def KPrim.out (p : KPrim) (args : List Value) (s : Store) : KOut :=
  let one (name : String) (k : Value → KOut) : KOut :=
    match args with
    | [v] => k v
    | _ => .fail s!"{name} requires exactly one argument"
  match p with
  | .intern =>
    one "intern" fun v =>
      match v, strOf s v with
      | .sym x, _ => .val (.sym x)
      | _, some x =>
        -- `(intern "nil")` is a symbol, not the empty list, as in the reference.
        .val (.sym (Datum.upperString x))
      | _, none => .fail s!"INTERN: expected a string or symbol, got {errVal s v}"
  | .kindOf => one "$kind-of" fun v => .val (.sym (Lamedh.kindOf s v))
  | .concat =>
    match args.find? (fun v => (strOf s v).isNone) with
    | some v => .fail s!"CONCAT: expected strings, got {errVal s v}"
    | none => .newStr (String.join (args.filterMap (strOf s)))
  | .substring =>
    match args with
    | [x, a] => substringOut s x a none
    | [x, a, b] => substringOut s x a (some b)
    | _ => .fail "substring takes 2 or 3 arguments: (substring s start [end])"
  | .stringLength =>
    one "string-length*" fun v =>
      match strOf s v with
      | some x => .val (.int (BitVec.ofNat 64 x.length))
      | none => .fail s!"STRING-LENGTH*: expected a string, got {errVal s v}"
  | .stringCodes =>
    one "string->codes" fun v =>
      match strOf s v with
      | some x => .list (x.toList.map fun c => .int (BitVec.ofNat 64 c.toNat))
      | none => .fail s!"STRING->CODES: expected a string, got {errVal s v}"
  | .codesString =>
    one "codes->string" fun v =>
      match charsOf s (s.nextFree + 1) v with
      | some cs => .newStr (String.ofList cs)
      | none => .fail s!"CODES->STRING: expected a list of code points, got {errVal s v}"
  | .princText => one "princ-to-string" fun v => .newStr (messageText s v)
  | .prin1Text => one "prin1-to-string" fun v => .newStr (prin1 s v)
  | .quotient =>
    match args with
    | [.int _, y] | [y, _] =>
      match args, y with
      | [.int _, .int _], _ => division "/" "" s Int.tdiv args
      | _, _ => .fail s!"/: expected a number, got {errVal s y}"
    | _ => .fail "/ requires exactly two arguments"
  | .mod => division "MOD" "integer arguments" s Int.emod args
  | .remainder =>
    -- The reference sets the flag for the one quotient that overflows.
    match args with
    | [.int x, .int y] =>
      if x = BitVec.intMin 64 ∧ y = -1 then .wrapped (.int 0)
      else division "REMAINDER" "numbers" s Int.tmod args
    | _ => division "REMAINDER" "numbers" s Int.tmod args
  | .gt =>
    match args with
    | a :: b :: rest =>
      match chainFrom (fun x y => BitVec.slt y x) a (b :: rest) with
      | .ok r => .val (.ofBool r)
      | .error q => .fail s!"GREATERP: expected a number, got {errVal s (badOf q)}"
    | _ => .fail "greaterp requires at least 2 args"
  | .logand => bitFold "LOGAND" s (· &&& ·) (BitVec.allOnes 64) args
  | .logior => bitFold "LOGIOR" s (· ||| ·) 0 args
  | .logxor => bitFold "LOGXOR" s (· ^^^ ·) 0 args
  | .ash => int2 "ASH" "integer arguments" s ashOut args
  | .makeTable =>
    match args with
    | [] => .newTable
    | _ => .fail "make-hash-table takes no arguments"
  | .gethash =>
    match args with
    | [h, key] =>
      match tableOf s h with
      | some (_, t) => .val ((tableGet s key t).getD .nil)
      | none =>
        .fail s!"GETHASH: first argument must be the hash table (collection first), got {errVal s h}"
    | _ => .fail "gethash takes exactly two arguments: table key"
  | .sethash =>
    match args with
    | [h, key, v] =>
      match tableOf s h with
      | some (l, t) => .setTable l (tablePut s key v t) .t
      | none =>
        .fail s!"SETHASH/SET-BANG: expected a hash table as its first argument, got {errVal s h}"
    | _ => .fail "sethash/set-bang takes exactly three arguments"
  | .remhash =>
    match args with
    | [h, key] =>
      match tableOf s h with
      | some (l, t) =>
        .setTable l (t.filter fun e => !valueEq (s.nextFree + 1) s e.1 key) .t
      | none =>
        .fail s!"REMHASH: first argument must be the hash table (collection first), got {errVal s h}"
    | _ => .fail "remhash takes exactly two arguments: table key"
  | .keys =>
    one "keys" fun h =>
      match tableOf s h with
      | some (_, t) => .list (t.map Prod.fst)
      | none => .fail s!"KEYS: expected a hash table as its first argument, got {errVal s h}"
  | .array =>
    match args with
    | [.int n] =>
      if n.toInt < 0 then
        .fail s!"ARRAY: size must be a non-negative integer, got {errVal s (.int n)}"
      else .newArray (Array.replicate n.toNat .nil)
    | [v] => .fail s!"ARRAY: size must be a non-negative integer, got {errVal s v}"
    | _ => .fail "array takes exactly one argument"
  | .fetch =>
    match args with
    | [a, i] =>
      match arrayOf s a, i with
      | none, _ => .fail s!"AREF/FETCH: first argument must be an array, got {errVal s a}"
      | some (_, vs), .int j =>
        if j.toInt < 0 then
          .fail s!"AREF/FETCH: index must be a non-negative integer, got {errVal s i}"
        else
          match vs[j.toNat]? with
          | some v => .val v
          | none => .fail s!"aref/fetch: index {j.toNat} out of bounds (length {vs.size})"
      | some _, _ => .fail s!"AREF/FETCH: index must be a non-negative integer, got {errVal s i}"
    | _ => .fail "aref/fetch requires exactly two arguments"
  | .store =>
    match args with
    | [a, i, v] =>
      match arrayOf s a, i with
      | none, _ => .fail s!"STORE: first argument must be an array, got {errVal s a}"
      | some (l, vs), .int j =>
        if j.toInt < 0 then
          .fail s!"STORE: index must be a non-negative integer, got {errVal s i}"
        else if j.toNat < vs.size then .setArray l (vs.setIfInBounds j.toNat v) v
        else .fail s!"store: index {j.toNat} out of bounds (length {vs.size})"
      | some _, _ => .fail s!"STORE: index must be a non-negative integer, got {errVal s i}"
    | _ => .fail "store requires exactly three arguments"
  | .arrayLength =>
    one "array-length*" fun a =>
      match arrayOf s a with
      | some (_, vs) => .val (.int (BitVec.ofNat 64 vs.size))
      | none => .fail s!"ARRAY-LENGTH*: argument must be an array, got {errVal s a}"
  | .recordNew =>
    match args with
    | .sym b :: vs => .newRecord b vs
    | _ => .fail "$record-new requires a brand"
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
        | _ => .fail s!"RECORD-FIELDS: not a record value, got {errVal s v}"
      | _ => .fail s!"RECORD-FIELDS: not a record value, got {errVal s v}"
  | .makeError =>
    match args with
    | m :: rest => .newCondition (messageText s m) (rest.headD .nil)
    | [] => .fail "make-error requires a message"
  | .errorMessage =>
    one "error-message" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.condition m _) => .newStr m
        | _ => .fail s!"ERROR-MESSAGE: expected an error value, got {errVal s v}"
      | _ => .fail s!"ERROR-MESSAGE: expected an error value, got {errVal s v}"
  | .errorData =>
    one "error-data" fun v =>
      match v with
      | .loc l =>
        match s.cells l with
        | some (.condition _ d) => .val d
        | _ => .fail s!"ERROR-DATA: expected an error value, got {errVal s v}"
      | _ => .fail s!"ERROR-DATA: expected an error value, got {errVal s v}"
  | .write =>
    one "$write-string" fun v =>
      match strOf s v with
      | some x => .write x
      | none => .fail s!"$WRITE-STRING: expected a string, got {errVal s v}"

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
  | .add, args, s => arithFold "+" (· + ·) (· + ·) 0 args s
  | .mul, args, s => arithFold "*" (· * ·) (· * ·) 1 args s
  | .sub, args, s =>
    match args with
    | [] => raise "- requires at least one argument" s
    | [.int x] =>
      let s₁ := if stepOverflows (· - ·) (· - ·) 0 x then s.setFlag "OVERFLOW" else s
      .ok (.int (0 - x)) s₁
    | .int x :: vs => arithFold "-" (· - ·) (· - ·) x vs s
    | v :: _ => raise s!"-: expected a number, got {errVal s v}" s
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
  | .setFlag, args, s => flagOp "set-flag" "SET-FLAG" (fun s f => .ok .t (s.setFlag f)) args s
  | .clearFlag, args, s =>
    flagOp "clear-flag" "CLEAR-FLAG" (fun s f => .ok .t (s.clearFlag f)) args s
  | .flagSetP, args, s =>
    flagOp "flag-set-p" "FLAG-SET-P" (fun s f => .ok (.ofBool (s.flagSet f)) s) args s
  | .clearAllFlags, args, s =>
    match args with
    | [] => .ok .t { s with flags := [] }
    | _ => raise "clear-all-flags takes no arguments" s
  -- The environment primitives (`Prim.needsEnv`) are applied by
  -- `applyPrim` (`Lamedh.Eval`), which has the current environment and the
  -- evaluator; the evaluator never calls `Prim.apply` on them.
  | p@.eval, _, s | p@.theEnvironment, _, s | p@.makeEnvironment, _, s
  | p@.envLookup, _, s | p@.envDefine, _, s | p@.envSet, _, s =>
    raise s!"core error: {p.name} needs the current environment" s
  | .k p, args, s => p.apply args s

end Lamedh
