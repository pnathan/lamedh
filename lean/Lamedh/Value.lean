import Lamedh.Prim
import Lamedh.Term

/-!
# Values, cells and the store

The value domain of Core (D7, #889) is `Value` (`Lamedh.Atom`): `BitVec 64`
integers (so 64-bit wraparound is decidable), symbols, `NIL`, and store
locations. A location addresses a `Cell` in the `Store`: cons, string, environment, closure,
operative, primitive (a D3 primitive as a first-class value) or condition
(the two-field value of KERNEL Part VIII, D8). `Store` is a total
function `Nat → Option Cell` plus the next-free counter (D7), and the
capability mask of the current dynamic extent (L6, #916), and the
condition flags of the world (#1001). The standing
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

inductive Cell where
  | cons : Value → Value → Cell
  | str : String → Cell
  /-- A frame: its bindings, by name, in position order, and its link. -/
  | env : List (String × Value) → Link → Cell
  | closure : List String → Option String → Term → Nat → Cell
  | operative : String → String → Term → Nat → Cell
  /-- An applicative made of an operative: `wrap` of an operative value
  (D10, #776). Single wrapping only: the field is always an operative
  cell. Not produced by the evaluator yet (see `Lamedh.Wrap`). -/
  | wrapped : Value → Cell
  /-- The operative form of an applicative: `unwrap` of a closure or a
  primitive (D10, #776). The field is always a closure or primitive cell. -/
  | unwrapped : Value → Cell
  /-- A primitive operation as a value; two such cells holding the same
  `Prim` are `EQ` (KERNEL Part IV, "Builtin"). -/
  | prim : Prim → Cell
  /-- A condition: message text and data (KERNEL Part VIII, D8). The
  message is always a string: `error` converts a non-string message with
  the printer, as the reference does. -/
  | condition : String → Value → Cell
deriving BEq

structure Store where
  cells : Nat → Option Cell
  nextFree : Nat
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

def Store.empty : Store := ⟨fun _ => none, 0, none, []⟩

/-- Allocate `c` at the next free location; return the location and the
extended store. Earlier cells are unchanged. -/
def Store.alloc (s : Store) (c : Cell) : Nat × Store :=
  (s.nextFree, ⟨fun n => if n = s.nextFree then some c else s.cells n, s.nextFree + 1, s.mask, s.flags⟩)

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
