import Lamedh.Prim
import Lamedh.Term

/-!
# Values, cells and the store

The value domain of Core (D7, #889) is `Value` (`Lamedh.Atom`): `BitVec 64`
integers (so 64-bit wraparound is decidable), characters, floats, symbols,
`NIL`, and store locations. A location addresses a `Cell` in the `Store`: cons, string, environment, closure,
operative, primitive (a primitive as a first-class value), condition
(the two-field value of KERNEL Part VIII, D8), array, hash table or record.
`Store` holds the cells (D7), the
capability mask of the current dynamic extent (L6, #916), the
condition flags of the world (#1001) and the text written so far (#1018). The standing
capability grant is not in the store's own fields: it belongs to an
environment's root frame (`Link.root`, L7, #917).
-/
namespace Lamedh

/-- Where a frame sits in its environment (L7, #917). A root frame holds
the global cells and the **standing capability grant** of its world
(KERNEL Part IX): `none` grants every capability (the CLI default, which
`World.init` stands for), `some cs` exactly the names `cs`
(`(make-environment)` with no argument has `some []`). The grant is
shared by every frame under the root and nothing in Core widens or
narrows it. Any other frame records its parent and its root, so the root
(and with it the globals, the dynamic cells and the grant) is found
without walking the chain. -/
inductive Link where
  | root : Option (List String) → Link
  | child : Nat → Nat → Link
deriving Repr, DecidableEq, BEq

/-- The class of a condition (KERNEL Part VIII, #815); `none` for a condition
without one. -/
inductive ErrorClass where
  | none | type | arity | unbound | range | arithmetic | capability | resource | user
  deriving DecidableEq, BEq, Repr, Inhabited

/-- The symbol that names a class, `NIL` for none. -/
def ErrorClass.name : ErrorClass → Value
  | .none => .nil
  | .type => .sym "TYPE-ERROR"
  | .arity => .sym "ARITY-ERROR"
  | .unbound => .sym "UNBOUND-VARIABLE"
  | .range => .sym "RANGE-ERROR"
  | .arithmetic => .sym "ARITHMETIC-ERROR"
  | .capability => .sym "CAPABILITY-DENIED"
  | .resource => .sym "RESOURCE-EXHAUSTED"
  | .user => .sym "USER-ERROR"

/-- The class a value names; a symbol that names none gives `.none`. -/
def ErrorClass.ofName : Value → Option ErrorClass
  | .nil => some .none
  | .sym x => some <|
    ([.type, .arity, .unbound, .range, .arithmetic, .capability, .resource, .user].find?
      fun c => c.name == .sym x).getD .none
  | _ => Option.none

/-- An error about a number that must not be negative, or be within a bound: the
range of an integer, the type of anything else. -/
def numberClass : Value → ErrorClass
  | .int _ => .range
  | _ => .type

/-- What an array holds: any value, or unboxed numbers of one type. -/
inductive ElemTy where
  | any | int64 | float64 | float32
  /-- Integers of a declared width (#821). -/
  | sized (t : IntTy)
deriving Repr, DecidableEq

def ElemTy.name : ElemTy → String
  | .any => "any"
  | .int64 => "int64"
  | .float64 => "float64"
  | .float32 => "float32"
  | .sized t => t.suffix

inductive Cell where
  | cons : Value → Value → Cell
  | str : String → Cell
  /-- A frame: its bindings, by name, in position order, and its link. -/
  | env : List (String × Value) → Link → Cell
  | closure : List String → Option String → Term → Nat → Cell
  | operative : String → String → Term → Nat → Cell
  /-- An applicative made of an operative: `wrap` of an operative value
  (D10, #776). Single wrapping only: the field is always an operative
  cell. -/
  | wrapped : Value → Cell
  /-- The operative form of an applicative: `unwrap` of a closure or a
  primitive (D10, #776). The field is always a closure or primitive cell. -/
  | unwrapped : Value → Cell
  /-- A primitive operation as a value; two such cells holding the same
  `Prim` are `EQ` (KERNEL Part IV, "Builtin"). -/
  | prim : Prim → Cell
  /-- A condition: message text and data (KERNEL Part VIII, D8). The
  message is always a string: `error` converts a non-string message with
  the printer, as the reference does. The class is no part of its text or of
  equality; only `error-class` and a `handler-case` clause see it (#815). -/
  | condition : String → Value → ErrorClass → Cell
  /-- A mutable array of fixed length (KERNEL Part IV); a typed array holds
  only numbers of its type. -/
  | array : ElemTy → Array Value → Cell
  /-- A mutable hash table: the keys, distinct under `valueEq`, with their
  values, in the order the keys were first added. The reference leaves the
  order unspecified. -/
  | table : List (Value × Value) → Cell
  /-- An immutable record: its brand and its field values in order. The names
  of the fields belong to the Skin. -/
  | record : String → List Value → Cell
deriving BEq

/-- The cell that the exhaustion of a budget is thrown to. It is an array, as
`catch` compares two of those by identity: no tag that a program makes equals
it. -/
def Cell.exhaustion : Cell := .array .any #[.sym "$K-EXHAUSTION"]


/-- Can the contents of this cell change? Every other cell is written once,
when it is allocated. -/
def Cell.isMutable : Cell → Bool
  | .env .. | .array .. | .table _ => true
  | _ => false

/-- The step budget in force (`docs/fuel.md`, F4 to F6; #809). -/
structure Budget where
  /-- The units left; after exhaustion, what is left of the cleanup allowance.
  `none` when nothing is metered. -/
  left : Option Nat
  /-- The program armed it with `kernel-fuel-set!` where nothing else had, so it
  may also raise or disarm it. -/
  own : Bool
  /-- What cleanup forms may use once the budget is spent (F6). -/
  allowance : Nat
  /-- The budget is spent. -/
  spent : Bool
  /-- What exhaustion throws to: a cell made with the budget, which no program
  can reach, so that no `catch` inside takes it. -/
  tag : Value
  /-- A hash table of the Skin: for an operator with a price of its own, the
  operator that charges it (`Store.priced`). -/
  prices : Value
deriving Repr, DecidableEq

/-- No budget. -/
def Budget.none : Budget := ⟨Option.none, true, 0, false, .nil, .nil⟩

/-- The cells are an array, so that a read takes constant time however many
writes came before; `Store.cells` reads it as the function `Nat → Option Cell`
of D7, and the semantics uses only that. -/
structure Store where
  arr : Array Cell
  /-- The capability attenuation mask of the current dynamic extent (KERNEL
  Part IX): `none` when no `fence` is active, otherwise the names an
  operation may still use. It lives in the store, not in an environment,
  because it follows the call, not the lexical scope: a closure created
  inside a fence and called outside it runs unmasked. Only `fence` (L6,
  #916) changes it, and only by narrowing. It has no default, so every
  construction of a store names it and none can drop a fence silently. -/
  mask : Option (List String)
  /-- The condition flags of the world (KERNEL Part V; #1001): the names of
  the flags that are set, each name once. A flag is named by a symbol's
  name or a string's text. Every program can read them, like a CPU FLAGS
  word (decision of 2026-12-17 on #813). A `fence` puts the caller's flags
  back on every exit, so no flag change inside it leaks out (#1001). Integer `+`, `-` and `*` set
  `OVERFLOW` when they wrap; `set-flag`, `clear-flag`, `flag-set-p` and
  `clear-all-flags` write and read them. No default, as for `mask`. -/
  flags : List String
  /-- The text written so far (#1018): the world's output. A primitive only
  appends to it, and nothing in Core reads it, but the user does, so it is
  observable (`Lamedh.Observe`). Nothing puts it back: not a `fence`, not an
  error or a throw. No default, as for `mask`. -/
  out : String
  /-- The step budget in force. No default, as for `mask`. -/
  budget : Budget
  /-- Whose code is translated next: `formTerm` reads it, and only it. Each call
  sets it for its own operands (`Term.dispatchV`). No default, as for `mask`. -/
  payer : Payer

/-- The cell at location `n`, if one was allocated. -/
def Store.cells (s : Store) (n : Nat) : Option Cell := s.arr[n]?

/-- The next free location: the number of cells allocated. -/
def Store.nextFree (s : Store) : Nat := s.arr.size

def Store.empty : Store := ⟨#[], none, [], "", .none, .host⟩

/-- Allocate `c` at the next free location; return the location and the
extended store. Earlier cells are unchanged. -/
def Store.alloc (s : Store) (c : Cell) : Nat × Store :=
  let ⟨a, m, f, o, b, p⟩ := s
  (a.size, ⟨a.push c, m, f, o, b, p⟩)

/-- Append `x` to the output. -/
def Store.write (s : Store) (x : String) : Store :=
  let ⟨a, m, f, o, b, p⟩ := s
  ⟨a, m, f, o ++ x, b, p⟩

/-- Say whose code is translated next. -/
def Store.payAs (s : Store) (p : Payer) : Store :=
  let ⟨a, m, f, o, b, _⟩ := s
  ⟨a, m, f, o, b, p⟩

/-- Replace the budget. -/
def Store.withBudget (s : Store) (b : Budget) : Store :=
  let ⟨a, m, f, o, _, p⟩ := s
  ⟨a, m, f, o, b, p⟩

/-- The budget after a charge of `n` units, and whether it could pay (F2). If it
cannot, it is spent: it then holds its cleanup allowance, granted once. -/
def Budget.charge (b : Budget) (n : Nat) : Budget × Bool :=
  match b.left with
  | .none => (b, true)
  | some r =>
    if n ≤ r then ({ b with left := some (r - n) }, true)
    else if b.spent then ({ b with left := some 0 }, false)
    else ({ b with left := some b.allowance, spent := true }, false)

/-- The store after a charge of `n` units, and whether the budget could pay. -/
def Store.charge (s : Store) (n : Nat) : Store × Bool :=
  let ⟨a, m, f, o, b, p⟩ := s
  let (b', ok) := b.charge n
  (⟨a, m, f, o, b', p⟩, ok)

/-- What a nested fence that asks for `n` units is granted: at most all but
1/64 of what is left here (F5). -/
def Budget.grant (b : Budget) (n : Nat) : Nat :=
  match b.left with
  | .none => n
  | some r => min n (r - r / 64)

/-- The budget of a fence inside `b` with the grant `g` and the tag `t`. What
`b` keeps limits the cleanup allowance (F6). -/
def Budget.nested (b : Budget) (g : Nat) (t : Value) : Budget :=
  let allowance := match b.left with
    | .none => 256
    | some r => min 256 ((r - g) / 2)
  ⟨some g, false, allowance, false, t, b.prices⟩

/-- The budget `b` again, after the fence that it granted `g` units ended with
the budget `inner`. A spent fence has used its grant and what cleanup used of
the allowance. -/
def Budget.resume (b : Budget) (g : Nat) (inner : Budget) : Budget :=
  match b.left with
  | .none => b
  | some r =>
    let left := inner.left.getD 0
    let kept := r - g
    { b with left := some (if inner.spent then kept - (inner.allowance - left) else kept + left) }

/-- The operator that runs when a program that `p` pays for calls `f`: under a
budget, the one that charges the price of `f`, if it has one. -/
def Store.priced (s : Store) (p : Payer) (f : Value) : Value :=
  match p, s.budget.left, s.budget.prices with
  | .host, _, _ => f
  | _, some _, .loc l =>
    match s.cells l with
    | some (.table kvs) => ((kvs.find? (·.1 == f)).map (·.2)).getD f
    | _ => f
  | _, _, _ => f

/-- A budget of `n` units for work that nobody pays for (F10), with the tag `t`. -/
def Budget.aside (b : Budget) (n : Nat) (t : Value) : Budget :=
  ⟨some n, false, 0, false, t, b.prices⟩

/-- The budget `b` as fields of a cell, which `Budget.ofFields` reads. -/
def Budget.fields (b : Budget) : List Value :=
  let nat (n : Nat) : Value := .int (BitVec.ofNat 64 n)
  let bool (x : Bool) : Value := if x then .sym "T" else .nil
  [match b.left with | .none => .nil | some n => nat n, bool b.own, nat b.allowance,
   bool b.spent, b.tag, b.prices]

def Budget.ofFields : List Value → Budget
  | [l, o, .int a, s, t, ps] =>
    ⟨match l with | .int n => some n.toNat | _ => .none, o != .nil, a.toNat, s != .nil, t, ps⟩
  | _ => .none

/-- The body `t` of a function of a program, made to hold the operands `ops` of
its `lambda` or `vau` form, for `see-source` and `equal`. The test is a cons, so
the value is that of `t`, in tail position. -/
def withSource (ops : Value) (t : Term) : Term := .ite (.lit ops) t (.lit (.sym "source"))

/-- The operands that `withSource` put into the body of a function, if it did:
inside what binds the dynamic parameters or the names of a parameter tree. -/
def sourceOf : Term → Option Value
  | .ite (.lit ops) _ (.lit (.sym "source")) => some ops
  | .dynbind _ t | .let_ _ t => sourceOf t
  | _ => none

/-- The two fields of a cons. -/
def consOf (s : Store) : Value → Option (Value × Value)
  | .loc l =>
    match s.cells l with
    | some (.cons a d) => some (a, d)
    | _ => none
  | _ => none

/-- The elements of a list value, within `k` links, and its tail: the tail
is `NIL` exactly for a proper list. Every cons field points to an earlier
location (see `valueEq`), so `s.nextFree + 1` links suffice. -/
def listParts (s : Store) : Nat → Value → List Value × Value
  | 0, v => ([], v)
  | k + 1, v =>
    match v with
    | .loc l =>
      match s.cells l with
      | some (.cons a d) =>
        let (vs, t) := listParts s k d
        (a :: vs, t)
      | _ => ([], v)
    | _ => ([], v)

/-- The forms of a body, given as a list: those in it if it is one `progn`. -/
def bodyForms (s : Store) (forms : Value) : Value :=
  match consOf s forms with
  | some (form, .nil) =>
    match consOf s form with
    | some (.sym "PROGN", d) => if (listParts s (s.nextFree + 1) d).2 == .nil then d else forms
    | _ => forms
  | _ => forms

theorem Store.alloc_fst (s : Store) (c : Cell) : (s.alloc c).1 = s.nextFree := rfl

theorem Store.alloc_nextFree (s : Store) (c : Cell) :
    (s.alloc c).2.nextFree = s.nextFree + 1 := by
  simp [Store.alloc, Store.nextFree]

theorem Store.alloc_cells (s : Store) (c : Cell) (n : Nat) :
    (s.alloc c).2.cells n = if n = s.nextFree then some c else s.cells n := by
  by_cases h : n = s.arr.size <;>
    simp [Store.alloc, Store.nextFree, Store.cells, Array.getElem?_push, h]

/-- No cell lies at or above `nextFree`. -/
theorem Store.cells_ge (s : Store) {n : Nat} (h : s.nextFree ≤ n) : s.cells n = none := by
  simp only [Store.nextFree] at h
  simp [Store.cells, h]

/-- Set flag `f`. A flag already set stays set once. -/
def Store.setFlag (s : Store) (f : String) : Store :=
  if f ∈ s.flags then s else { s with flags := f :: s.flags }

/-- Clear flag `f`. -/
def Store.clearFlag (s : Store) (f : String) : Store :=
  { s with flags := s.flags.filter (· ≠ f) }

/-- Is flag `f` set? -/
def Store.flagSet (s : Store) (f : String) : Bool :=
  decide (f ∈ s.flags)

end Lamedh
