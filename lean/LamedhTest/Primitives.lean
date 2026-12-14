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

/-- The message text and data of a signalled condition. -/
def errInfo : Outcome → Option (String × Value)
  | .err (.loc c) s =>
    match s.cells c with
    | some (.condition m d) => some (m, d)
    | _ => none
  | _ => none

/-- A signalled condition as a value, to continue with it. -/
def caught (o : Outcome) : Outcome :=
  match o with
  | .err c s => .ok c s
  | o => o

/-- Build a proper list of `vs` in `s`, then `k`. -/
def listIn (s : Store) : List Value → (Value → Store → Outcome) → Outcome
  | [], k => k .nil s
  | v :: vs, k => listIn s vs fun tl s₁ => consIn s₁ v tl k

/-- The message of `(error m)` for an `m` built by `build`. -/
def messageOf (build : Store → (Value → Store → Outcome) → Outcome) : Option String :=
  (errInfo (build Store.empty fun m s => Prim.apply .error [m] s)).map (·.1)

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
-- eq: operatives likewise
#guard okVal (cellIn Store.empty (.operative "O" "E" (.var (.lex 0 0)) 7) fun x s =>
  cellIn s (.operative "O" "E" (.var (.lex 0 0)) 7) fun y s' =>
  Prim.apply .eq [x, y] s') == some .t
#guard okVal (cellIn Store.empty (.operative "O" "E" (.var (.lex 0 0)) 7) fun x s =>
  cellIn s (.operative "O" "E" (.var (.lex 0 0)) 8) fun y s' =>
  Prim.apply .eq [x, y] s') == some .nil
#guard messageOf (fun s k => cellIn s (.operative "O" "E" (.var (.lex 0 0)) 0) k) == some "<vau>"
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
#guard errInfo (cellIn Store.empty (.str "boom") fun m s => Prim.apply .error [m, i 5, i 6] s)
  == some ("boom", i 5)
#guard (match Prim.apply .error [] Store.empty with
  | .err c s =>
    match Prim.apply .error [c, i 1] s with
    | .err c' s' => c' == c && s'.nextFree == s.nextFree
    | _ => false
  | _ => false)
-- the message is always a string: a non-string is printed as the reference prints it
#guard errInfo (Prim.apply .error [sym "A"] Store.empty) == some ("A", .nil)
#guard errInfo (Prim.apply .error [i 42] Store.empty) == some ("42", .nil)
#guard errInfo (Prim.apply .error [i (-9223372036854775808)] Store.empty)
  == some ("-9223372036854775808", .nil)
#guard errInfo (Prim.apply .error [.nil] Store.empty) == some ("()", .nil)
#guard messageOf (fun s k => listIn s [i 1] k) == some "(1)"
-- dotted pairs and chains in a minimal store: the printing bound does not run out
#guard messageOf (fun s k => consIn s (i 1) (i 2) k) == some "(1 . 2)"
#guard messageOf (fun s k => consIn s (i 2) (i 3) fun p s₁ => consIn s₁ (i 1) p k)
  == some "(1 2 . 3)"
#guard messageOf (fun s k => consIn s (i 3) (i 4) fun p s₁ => consIn s₁ (i 2) p fun q s₂ =>
  consIn s₂ (i 1) q k) == some "(1 2 3 . 4)"
#guard messageOf (fun s k => consIn s (i 1) (i 2) fun p s₁ => consIn s₁ p (i 3) k)
  == some "((1 . 2) . 3)"
#guard messageOf (fun s k => consIn s (i 1) (sym "B") fun p s₁ => listIn s₁ [p] k)
  == some "((1 . B))"
#guard messageOf (fun s k => consIn s (i 2) (i 3) fun p s₁ =>
  cellIn s₁ (.str "a\nb") fun str s₂ => listIn s₂ [i 1, str, sym "C", p] k)
  == some "(1 \"a\\nb\" C (2 . 3))"
#guard messageOf (fun s k => consIn s .nil .nil fun p s₁ => listIn s₁ [.nil, p] k)
  == some "(() (()))"
#guard messageOf (fun s k => cellIn s (.str "a\"b\\c\td\re") fun str s₁ => listIn s₁ [str] k)
  == some "(\"a\\\"b\\\\c\\td\\re\")"
#guard messageOf (fun s k => cellIn s (.prim .car) k) == some "<builtin>"
#guard messageOf (fun s k => cellIn s (.closure ["X"] none (.var (.lex 0 0)) 0) k) == some "<lambda>"
#guard messageOf (fun s k => cellIn s (.env [] none) k) == some "<environment>"
#guard messageOf (fun s k => cellIn s (.condition "z" (i 5)) fun c s₁ =>
  cellIn s₁ (.condition "q" .nil) fun c' s₂ => listIn s₂ [c, c'] k)
  == some "(#<error \"z\" 5> #<error \"q\">)"
-- native failures signal a condition with NIL data
#guard (match errInfo (Prim.apply .car [i 5] Store.empty) with
  | some (_, d) => d == .nil
  | none => false)
#guard (match errInfo (Prim.apply .add [sym "A"] Store.empty) with
  | some (_, d) => d == .nil
  | none => false)
-- conditions are EQ structurally and recursively: message text and data
#guard okVal (andThen (caught (Prim.apply .error [sym "A"] Store.empty)) fun x s =>
  cellIn s (.str "A") fun m s₁ =>
  andThen (caught (Prim.apply .error [m] s₁)) fun y s₂ => Prim.apply .eq [x, y] s₂) == some .t
#guard okVal (cellIn Store.empty (.str "m") fun m s =>
  andThen (caught (Prim.apply .error [m, i 1] s)) fun x s₁ =>
  andThen (caught (Prim.apply .error [m, i 2] s₁)) fun y s₂ =>
  Prim.apply .eq [x, y] s₂) == some .nil
-- cons data compare by structure, not identity
#guard okVal (cellIn Store.empty (.str "m") fun m s =>
  consIn s (i 1) (i 2) fun p s₁ =>
  andThen (caught (Prim.apply .error [m, p] s₁)) fun x s₂ =>
  consIn s₂ (i 1) (i 2) fun q s₃ =>
  andThen (caught (Prim.apply .error [m, q] s₃)) fun y s₄ =>
  Prim.apply .eq [x, y] s₄) == some .t
#guard okVal (cellIn Store.empty (.str "m") fun m s =>
  consIn s (i 1) (i 2) fun p s₁ =>
  andThen (caught (Prim.apply .error [m, p] s₁)) fun x s₂ =>
  consIn s₂ (i 1) (i 3) fun q s₃ =>
  andThen (caught (Prim.apply .error [m, q] s₃)) fun y s₄ =>
  Prim.apply .eq [x, y] s₄) == some .nil
-- a long list as data: the depth bound does not run out
#guard okVal (cellIn Store.empty (.str "m") fun m s =>
  listIn s ((List.range 60).map fun n => i (Int.ofNat n)) fun p s₁ =>
  andThen (caught (Prim.apply .error [m, p] s₁)) fun x s₂ =>
  listIn s₂ ((List.range 60).map fun n => i (Int.ofNat n)) fun q s₃ =>
  andThen (caught (Prim.apply .error [m, q] s₃)) fun y s₄ =>
  Prim.apply .eq [x, y] s₄) == some .t
-- nested conditions
#guard okVal (cellIn Store.empty (.str "n") fun n s =>
  andThen (caught (Prim.apply .error [n] s)) fun inner s₁ =>
  andThen (caught (Prim.apply .error [n] s₁)) fun inner' s₂ =>
  cellIn s₂ (.str "m") fun m s₃ =>
  andThen (caught (Prim.apply .error [m, inner] s₃)) fun x s₄ =>
  andThen (caught (Prim.apply .error [m, inner'] s₄)) fun y s₅ =>
  Prim.apply .eq [x, y] s₅) == some .t
#guard okVal (cellIn Store.empty (.condition "n" .nil) fun inner s =>
  cellIn s (.condition "o" .nil) fun inner' s₁ =>
  cellIn s₁ (.condition "m" inner) fun x s₂ =>
  cellIn s₂ (.condition "m" inner') fun y s₃ =>
  Prim.apply .eq [x, y] s₃) == some .nil

-- primitive names round-trip
#guard [Prim.cons, .car, .cdr, .eq, .atom, .null, .add, .sub, .mul, .lt, .numEq, .error].all
  fun p => Prim.ofName p.name == some p
#guard Prim.ofName "EVAL" == none
#guard Prim.ofName "car" == none

end LamedhTest
