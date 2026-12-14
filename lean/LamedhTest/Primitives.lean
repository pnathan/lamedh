import Lamedh.Primitives

/-!
# Tests for the D3 primitives (`Prim.apply`)

Each `#guard` applies a primitive to fixed arguments and checks the value,
the signalled condition, or the store. Expected values follow KERNEL.md
Parts IV, V and VIII and the Rust reference.
-/

namespace LamedhTest

open Lamedh

def i (n : Int) : Value := .int (BitVec.ofInt 64 n)

def sym (s : String) : Value := .sym s

def okVal : Outcome → Option Value
  | .ok v _ => some v
  | _ => none

def isErr : Outcome → Bool
  | .err .. => true
  | _ => false

/-- The value of applying `p` to `args` in the empty store. -/
def run (p : Prim) (args : List Value) : Option Value :=
  okVal (Prim.apply p args Store.empty)

def fails (p : Prim) (args : List Value) : Bool :=
  isErr (Prim.apply p args Store.empty)

/-- Run `k` on the result of a successful outcome. -/
def andThen (o : Outcome) (k : Value → Store → Outcome) : Outcome :=
  match o with
  | .ok v s => k v s
  | o => o

def consIn (s : Store) (a d : Value) (k : Value → Store → Outcome) : Outcome :=
  andThen (Prim.apply .cons [a, d] s) k

/-- A value allocated as a cell, then `k`. -/
def cellIn (s : Store) (c : Cell) (k : Value → Store → Outcome) : Outcome :=
  let (n, s₁) := s.alloc c
  k (.loc n) s₁

/-- The message text and data of a signalled condition whose message is a
string. -/
def errInfo : Outcome → Option (String × Value)
  | .err (.loc c) s =>
    match s.cells c with
    | some (.condition (.loc m) d) =>
      match s.cells m with
      | some (.str msg) => some (msg, d)
      | _ => none
    | _ => none
  | _ => none

-- cons allocates exactly one fresh cell
#guard (match Prim.apply .cons [i 1, i 2] Store.empty with
  | .ok (.loc 0) s => s.nextFree == 1
  | _ => false)
#guard (match consIn Store.empty (i 1) (i 2) fun _ s =>
    consIn s (i 1) (i 2) fun _ s' => .ok .nil s' with
  | .ok _ s => s.nextFree == 2
  | _ => false)
#guard fails .cons [i 1]
#guard fails .cons [i 1, i 2, i 3]

-- car / cdr: NIL of NIL, the field of a cons, an error on any other non-cons
#guard run .car [.nil] == some .nil
#guard run .cdr [.nil] == some .nil
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s => Prim.apply .car [x] s) == some (i 1)
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s => Prim.apply .cdr [x] s) == some (i 2)
#guard fails .car [i 5]
#guard fails .cdr [sym "A"]
#guard isErr (cellIn Store.empty (.str "ab") fun x s => Prim.apply .car [x] s)
#guard fails .car []
#guard fails .car [.nil, .nil]
#guard fails .cdr []

-- eq: atoms by value
#guard run .eq [i 100000, i 100000] == some .t
#guard run .eq [i 1, i 2] == some .nil
#guard run .eq [sym "A", sym "A"] == some .t
#guard run .eq [sym "A", sym "B"] == some .nil
#guard run .eq [.nil, .nil] == some .t
#guard run .eq [.nil, sym "NIL"] == some .nil
#guard run .eq [i 0, .nil] == some .nil
#guard fails .eq [i 1]
#guard fails .eq [i 1, i 1, i 1]
-- eq: two separately allocated conses are not EQ, even with equal contents
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s =>
  consIn s (i 1) (i 2) fun y s' => Prim.apply .eq [x, y] s') == some .nil
-- eq: a cons is EQ to itself, also when reached by another path
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s => Prim.apply .eq [x, x] s) == some .t
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s =>
  consIn s (i 0) x fun y s' =>
  andThen (Prim.apply .cdr [y] s') fun z s'' => Prim.apply .eq [x, z] s'') == some .t
-- eq: strings by value
#guard okVal (cellIn Store.empty (.str "ab") fun x s =>
  cellIn s (.str "ab") fun y s' => Prim.apply .eq [x, y] s') == some .t
#guard okVal (cellIn Store.empty (.str "ab") fun x s =>
  cellIn s (.str "ba") fun y s' => Prim.apply .eq [x, y] s') == some .nil
-- eq: primitives by operation
#guard okVal (cellIn Store.empty (.prim .car) fun x s =>
  cellIn s (.prim .car) fun y s' => Prim.apply .eq [x, y] s') == some .t
#guard okVal (cellIn Store.empty (.prim .car) fun x s =>
  cellIn s (.prim .cdr) fun y s' => Prim.apply .eq [x, y] s') == some .nil
-- eq: closures by parameters, body and the identical captured environment
#guard okVal (cellIn Store.empty (.closure ["X"] none (.var (.lex 0 0)) 7) fun x s =>
  cellIn s (.closure ["X"] none (.var (.lex 0 0)) 7) fun y s' =>
  Prim.apply .eq [x, y] s') == some .t
#guard okVal (cellIn Store.empty (.closure ["X"] none (.var (.lex 0 0)) 7) fun x s =>
  cellIn s (.closure ["X"] none (.var (.lex 0 0)) 8) fun y s' =>
  Prim.apply .eq [x, y] s') == some .nil
-- eq: environments by identity
#guard okVal (cellIn Store.empty (.env [] none) fun x s =>
  cellIn s (.env [] none) fun y s' => Prim.apply .eq [x, y] s') == some .nil
#guard okVal (cellIn Store.empty (.env [] none) fun x s => Prim.apply .eq [x, x] s) == some .t
-- eq: different kinds are never EQ
#guard okVal (cellIn Store.empty (.str "A") fun x s => Prim.apply .eq [x, sym "A"] s) == some .nil
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s =>
  cellIn s (.str "A") fun y s' => Prim.apply .eq [x, y] s') == some .nil

-- atom and null
#guard run .atom [.nil] == some .t
#guard run .atom [i 5] == some .t
#guard run .atom [sym "A"] == some .t
#guard okVal (consIn Store.empty (i 1) (i 2) fun x s => Prim.apply .atom [x] s) == some .nil
#guard okVal (cellIn Store.empty (.str "") fun x s => Prim.apply .atom [x] s) == some .t
#guard fails .atom []
#guard fails .atom [i 1, i 2]
#guard run .null [.nil] == some .t
#guard run .null [i 0] == some .nil
#guard run .null [sym "T"] == some .nil
#guard okVal (consIn Store.empty .nil .nil fun x s => Prim.apply .null [x] s) == some .nil
#guard fails .null []
#guard fails .null [.nil, .nil]

-- + - *: identities, left fold, 64-bit wraparound
#guard run .add [] == some (i 0)
#guard run .mul [] == some (i 1)
#guard run .add [i 1, i 2, i 3] == some (i 6)
#guard run .mul [i 2, i 3, i 7] == some (i 42)
#guard run .sub [i 5] == some (i (-5))
#guard run .sub [i 10, i 3, i 2] == some (i 5)
#guard run .add [i 9223372036854775807, i 1] == some (i (-9223372036854775808))
#guard run .sub [i (-9223372036854775808), i 1] == some (i 9223372036854775807)
#guard run .sub [i (-9223372036854775808)] == some (i (-9223372036854775808))
#guard run .mul [i 4611686018427387904, i 2] == some (i (-9223372036854775808))
#guard run .mul [i 9223372036854775807, i 9223372036854775807] == some (i 1)
#guard run .add [i (-1), i (-1)] == some (i (-2))
#guard fails .sub []
#guard fails .add [i 1, sym "A"]
#guard fails .add [i 1, .nil]
#guard fails .mul [sym "A"]
#guard fails .sub [i 1, .nil]
#guard isErr (cellIn Store.empty (.str "1") fun x s => Prim.apply .add [i 1, x] s)

-- < and =: chains over adjacent pairs, signed, stop at the first failing pair
#guard run .lt [i 1, i 2] == some .t
#guard run .lt [i 2, i 1] == some .nil
#guard run .lt [i 1, i 1] == some .nil
#guard run .lt [i (-1), i 0] == some .t
#guard run .lt [i (-9223372036854775808), i 9223372036854775807] == some .t
#guard run .lt [i 1, i 2, i 3] == some .t
#guard run .lt [i 1, i 3, i 2] == some .nil
#guard run .lt [i 2, i 1, sym "A"] == some .nil
#guard fails .lt [i 1, i 2, sym "A"]
#guard fails .lt [sym "A", i 1]
#guard fails .lt [i 1]
#guard fails .lt []
#guard run .numEq [i 5, i 5] == some .t
#guard run .numEq [i 5, i 6] == some .nil
#guard run .numEq [i 1, i 1, i 1] == some .t
#guard run .numEq [i 1, i 2, sym "A"] == some .nil
#guard run .numEq [i (-1), i 18446744073709551615] == some .t
#guard fails .numEq [i 1, i 1, sym "A"]
#guard fails .numEq [.nil, .nil]
#guard fails .numEq [i 5]

-- error: (error), (error m [d] ...), (error c) re-signals c
#guard errInfo (Prim.apply .error [] Store.empty) == some ("Error", .nil)
#guard (match cellIn Store.empty (.str "boom") fun m s => Prim.apply .error [m, i 5, i 6] s with
  | .err (.loc c) s =>
    match s.cells c with
    | some (.condition (.loc 0) d) => d == i 5
    | _ => false
  | _ => false)
#guard (match Prim.apply .error [sym "OOPS"] Store.empty with
  | .err (.loc c) s =>
    match s.cells c with
    | some (.condition m d) => m == sym "OOPS" && d == .nil
    | _ => false
  | _ => false)
#guard (match Prim.apply .error [] Store.empty with
  | .err c s =>
    match Prim.apply .error [c, i 1] s with
    | .err c' s' => c' == c && s'.nextFree == s.nextFree
    | _ => false
  | _ => false)
-- native failures signal a condition with a string message and NIL data
#guard (match errInfo (Prim.apply .car [i 5] Store.empty) with
  | some (_, d) => d == .nil
  | none => false)
#guard (match errInfo (Prim.apply .add [sym "A"] Store.empty) with
  | some (_, d) => d == .nil
  | none => false)
-- conditions are EQ by message text and data
#guard okVal (cellIn Store.empty (.str "m") fun m s =>
  andThen (match Prim.apply .error [m, i 1] s with | .err c s' => .ok c s' | o => o) fun x s₁ =>
  cellIn s₁ (.str "m") fun m' s₂ =>
  andThen (match Prim.apply .error [m', i 1] s₂ with | .err c s' => .ok c s' | o => o) fun y s₃ =>
  Prim.apply .eq [x, y] s₃) == some .t
#guard okVal (cellIn Store.empty (.str "m") fun m s =>
  andThen (match Prim.apply .error [m, i 1] s with | .err c s' => .ok c s' | o => o) fun x s₁ =>
  andThen (match Prim.apply .error [m, i 2] s₁ with | .err c s' => .ok c s' | o => o) fun y s₂ =>
  Prim.apply .eq [x, y] s₂) == some .nil

-- primitive names round-trip
#guard [Prim.cons, .car, .cdr, .eq, .atom, .null, .add, .sub, .mul, .lt, .numEq, .error].all
  fun p => Prim.ofName p.name == some p
#guard Prim.ofName "EVAL" == none
#guard Prim.ofName "car" == none

end LamedhTest
