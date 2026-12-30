import Lamedh.Datum
import Lamedh.Printer

/-!
# Parameter trees of `vau` (#776)

KERNEL.md Part VI: the operands parameter of a `vau` is a symbol or a
**parameter tree**, which takes the operand list apart. Core's `vau` binds two
symbols and stays as it is; `formTerm` (`Lamedh.Eval`) translates a `vau` with
a tree to a Core `vau` whose body matches the operands first.

- `parse` checks a tree when the `vau` form is evaluated, and gives it as a
  datum in one shape: a tail is always written `&REST s`.
- `matchTree` matches a whole operand list and gives the values to bind, or
  the message of the reference (`src/evaluator/vau_tree.rs`). Nothing is bound
  before all of it has matched.

The operand list is bound under a name that no symbol of a program is, since it
has lower-case letters: `hidden`, followed by the name the operative was
called by, if there was one (`$OPERATOR`). A mismatch reports that name.
-/
namespace Lamedh

/-- The marker `#ignore` in a parameter position: it binds nothing. -/
def ignoreName : String := "#IGNORE"

namespace ParamTree

open Lamedh.Datum

/-- What the name of a hidden binding starts with, and the name of the operand
list in an operative that was not called by a name. -/
def hidden : String := "tree "

/-- The binding that holds the matched values. -/
def matchedName : String := hidden ++ "values"

/-- How deep a tree may nest, as in the reference. -/
def maxDepth : Nat := 1000

/-- Why the form `who` may not bind or set `x`, if it may not. -/
def constant (who x : String) : Option String :=
  if x = "T" then some s!"{who}: cannot rebind the constant T"
  else if x.startsWith ":" then some s!"{who}: cannot bind the keyword {x}"
  else none

/-- Why `x` may not be a parameter of a `vau`, if it may not. -/
def refused (x : String) : Option String :=
  if x.startsWith "&" then
    some s!"{x} is not supported in vau parameter lists (only &REST is)"
  else constant "vau" x

def restMessage : String :=
  "vau operands parameter: &rest must be followed by exactly one symbol, ending its list"

/-- A symbol in a tree. -/
def leaf (x : String) : Except String Datum :=
  if x = "&REST" then .error restMessage
  else match refused x with
    | some m => .error m
    | none => .ok (.sym x)

/-- The tail `x` of a list. -/
def tail (x : String) : Except String Datum := do
  return .cons (.sym "&REST") (.cons (← leaf x) .nil)

/-- The elements `vs` of a list in a tree and what ends it, each element read by
`sub`. -/
def items (s : Store) (sub : Value → Except String Datum) :
    List Value → Value → Except String Datum
  | [], .nil => .ok .nil
  | [], .sym x => tail x
  | [], v => .error
      s!"vau operands parameter: a dotted tail must be a symbol, found {prin1 s v}"
  | .sym "&REST" :: rest, last =>
    match rest, last with
    | [.sym x], .nil => tail x
    | [v], .nil => .error
        s!"vau operands parameter: &rest must be followed by a symbol, found {prin1 s v}"
    | _, _ => .error restMessage
  | v :: vs, last => do
    let a ← sub v
    return .cons a (← items s sub vs last)

/-- Read a tree that may nest `k` deep. -/
def parse (s : Store) : Nat → Value → Except String Datum
  | _, .sym x => leaf x
  | k, v =>
    if v != .nil && (consOf s v).isNone then
      .error s!"vau operands parameter must be a symbol or a parameter list, found {prin1 s v}"
    else match k with
      | 0 => .error s!"vau operands parameter: nested more than {maxDepth} deep"
      | k + 1 =>
        let (vs, last) := listParts s (s.nextFree + 1) v
        items s (parse s k) vs last

/-- The names a tree binds, in order. -/
def binders : Datum → List String
  | .sym x => if x = "&REST" || x = ignoreName then [] else [x]
  | .cons a d => binders a ++ binders d
  | _ => []

/-- The first name that occurs a second time. -/
def duplicate (seen : List String) : List String → Option String
  | [] => none
  | x :: xs => if seen.contains x then some x else duplicate (x :: seen) xs

/-- The number of items of a list in a tree, and whether it has a tail. -/
def shape (s : Store) (t : Value) : Nat × Bool :=
  let vs := (listParts s (s.nextFree + 1) t).1
  if vs.contains (.sym "&REST") then (vs.length - 2, true) else (vs.length, false)

/-- A list of the tree that is being matched, the operands it meets, and
whether it is the whole tree. -/
structure Whole where
  tree : Value
  operands : Value
  top : Bool

/-- How a message names the operands that `w` is to match. -/
def Whole.what (s : Store) (w : Whole) : String :=
  if w.top then "operands" else s!"operand {prin1 s w.tree}"

def Whole.countError (s : Store) (w : Whole) (callee : String) : String × ErrorClass :=
  let (want, more) := shape s w.tree
  let atLeast := if more then "at least " else ""
  let plural := if want = 1 then "" else "s"
  let got := (listParts s (s.nextFree + 1) w.operands).1.length
  let what := if w.top then "" else w.what s ++ " "
  (s!"{callee}: {what}expected {atLeast}{want} argument{plural}, got {got}", .arity)

/-- Match the operands `v` against the tree `t`: the values of its symbols in
order, without those of `#ignore`. If `part` is given, `t` is what is left of
that list and `v` what is left of its operands. The bound `k` is never reached:
a cons is newer than its fields. -/
def matchTree (s : Store) (callee : String) :
    Nat → Option Whole → Bool → Value → Value → Except (String × ErrorClass) (List Value)
  | 0, _, _, _, _ => .error ("core error: parameter tree nested too deeply", .none)
  | k + 1, part, top, t, v =>
    match part, t with
    | none, .sym x => .ok (if x = ignoreName then [] else [v])
    | _, _ => do
      let w := part.getD ⟨t, v, top⟩
      if part.isNone && v != .nil && (consOf s v).isNone then
        throw (s!"{callee}: {w.what s} must be a list, found {prin1 s v}", .type)
      match consOf s t with
      | some (.sym "&REST", rest) =>
        matchTree s callee k none false (((consOf s rest).map Prod.fst).getD .nil) v
      | some (a, d) =>
        match consOf s v with
        | some (va, vd) =>
          let here ← matchTree s callee k none false a va
          return here ++ (← matchTree s callee k (some w) false d vd)
        | none => throw (w.countError s callee)
      | none =>
        if v == .nil then return []
        else if (consOf s v).isSome then throw (w.countError s callee)
        else throw (s!"{callee}: {w.what s} must be a proper list, found a dotted tail {prin1 s v}", .type)

/-- The values that the operands in the frame at `l` give the tree `t`. The
operand list is the first binding of the frame. -/
def matchFrame (s : Store) (t : Value) (l : Nat) :
    Except (String × ErrorClass) (List Value) :=
  match s.cells l with
  | some (.env ((x, v) :: _) _) =>
    let name := symbolText (x.drop hidden.length).toString
    matchTree s (if name = "" then "vau" else name) (s.nextFree + 1) none true t v
  | _ => .error ("core error: no operands to match", .none)

/-- The tree of an operative made from one, out of the body that `vauTerm`
(`Lamedh.Eval`) gave it. -/
def ofBody : Term → Option Datum
  | .let_ [(_, .prim "$MATCH-OPERANDS" (.quote d :: _))] _ => some d
  | _ => none

end ParamTree
end Lamedh
