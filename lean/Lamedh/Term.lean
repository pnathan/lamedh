import Lamedh.Datum
import Lamedh.Reader

/-!
# Core terms and their reader from datums

`Term` is the Core term language of #811 as settled by D1 and D4 (#889):
variables are the tagged heads `(lex depth index)`, `(global SYM)` and
`(dyn SYM)`; `quote`d data and the operands of `opapp`/`dispatch` are plain
datums; every other argument is a term. `dispatch` is kept as the
unknown-operator term (D1). `fence` carries capabilities only; the fuel
budget is out of scope (D11).

The Core text form of a term (symbols uppercased, plain reader datum rules):

    term    ::= (lex Nat Nat) | (global SYM) | (dyn SYM)
              | (quote datum)
              | (lambda params body) | (vau (params env) body)
              | (app term term*) | (opapp term datum*) | (dispatch term datum*)
              | (if term term term)
              | (let binds body) | (letrec binds body)
              | (set! var term) | (seq term term*)
              | (dynbind varbinds body)
              | (catch term term) | (throw term term)
              | (unwind-protect term term)
              | (handle term clauses)
              | (fence (SYM*) body)
              | (prim SYM term*)
    params    ::= (SYM* [. SYM])
    binds     ::= ((SYM term)*)
    varbinds  ::= ((var term)*)
    clauses   ::= ((SYM SYM term)*)

`Term.ofDatum` reads one datum in this form and rejects anything else.
-/
namespace Lamedh

open Lamedh.Datum

/-- A resolved Core variable (D4): a lexical slot, a global cell or a
dynamic cell. -/
inductive Var where
  | lex : Nat → Nat → Var
  | global : String → Var
  | dyn : String → Var
deriving Repr, BEq

/-- The Core term language (#811, D1). -/
inductive Term where
  | var : Var → Term
  | quote : Datum → Term
  | lambda : List String → Option String → Term → Term
  | vau : List String → Option String → String → Term → Term
  | app : Term → List Term → Term
  | opapp : Term → List Datum → Term
  | dispatch : Term → List Datum → Term
  | ite : Term → Term → Term → Term
  | let_ : List (String × Term) → Term → Term
  | letrec : List (String × Term) → Term → Term
  | set : Var → Term → Term
  | seq : List Term → Term
  | dynbind : List (Var × Term) → Term → Term
  | catch : Term → Term → Term
  | throw : Term → Term → Term
  | unwindProtect : Term → Term → Term
  | handle : Term → List (String × String × Term) → Term
  | fence : List String → Term → Term
  | prim : String → List Term → Term

/- Structural equality on terms. Hand-written (not `deriving BEq`) because
the derive handler emits a constant the trusted audit rejects for a type
that recurses through `List`/`Prod`. -/
mutual
  def Term.beq : Term → Term → Bool
    | .var x, .var y => x == y
    | .quote a, .quote b => a == b
    | .lambda xs r b, .lambda xs' r' b' => xs == xs' && r == r' && Term.beq b b'
    | .vau xs r e b, .vau xs' r' e' b' => xs == xs' && r == r' && e == e' && Term.beq b b'
    | .app f as, .app f' as' => Term.beq f f' && beqTermList as as'
    | .opapp f ds, .opapp f' ds' => Term.beq f f' && ds == ds'
    | .dispatch f ds, .dispatch f' ds' => Term.beq f f' && ds == ds'
    | .ite a b c, .ite a' b' c' => Term.beq a a' && Term.beq b b' && Term.beq c c'
    | .let_ bs b, .let_ bs' b' => beqSymPairs bs bs' && Term.beq b b'
    | .letrec bs b, .letrec bs' b' => beqSymPairs bs bs' && Term.beq b b'
    | .set x e, .set x' e' => x == x' && Term.beq e e'
    | .seq ts, .seq ts' => beqTermList ts ts'
    | .dynbind bs b, .dynbind bs' b' => beqVarPairs bs bs' && Term.beq b b'
    | .catch a b, .catch a' b' => Term.beq a a' && Term.beq b b'
    | .throw a b, .throw a' b' => Term.beq a a' && Term.beq b b'
    | .unwindProtect a b, .unwindProtect a' b' => Term.beq a a' && Term.beq b b'
    | .handle e cs, .handle e' cs' => Term.beq e e' && beqClauses cs cs'
    | .fence cs b, .fence cs' b' => cs == cs' && Term.beq b b'
    | .prim p as, .prim p' as' => p == p' && beqTermList as as'
    | _, _ => false

  def beqTermList : List Term → List Term → Bool
    | [], [] => true
    | a :: as, b :: bs => Term.beq a b && beqTermList as bs
    | _, _ => false

  def beqSymPairs : List (String × Term) → List (String × Term) → Bool
    | [], [] => true
    | (x, a) :: xs, (y, b) :: ys => x == y && Term.beq a b && beqSymPairs xs ys
    | _, _ => false

  def beqVarPairs : List (Var × Term) → List (Var × Term) → Bool
    | [], [] => true
    | (x, a) :: xs, (y, b) :: ys => x == y && Term.beq a b && beqVarPairs xs ys
    | _, _ => false

  def beqClauses : List (String × String × Term) → List (String × String × Term) → Bool
    | [], [] => true
    | (c, x, a) :: cs, (d, y, b) :: ds =>
      c == d && x == y && Term.beq a b && beqClauses cs ds
    | _, _ => false
end

instance : BEq Term := ⟨Term.beq⟩

def symOfDatum (d : Datum) : Except String String :=
  match d with
  | .sym s => .ok s
  | _ => .error "core error: expected a symbol"

def natOfDatum (d : Datum) : Except String Nat :=
  match d with
  | .int i =>
    if 0 ≤ i then .ok i.toNat
    else .error "core error: expected a nonnegative integer"
  | _ => .error "core error: expected an integer"

/-- Split a datum into a list spine and an optional dotted tail. -/
def datumsOfList (d : Datum) : Except String (List Datum × Option Datum) :=
  match d with
  | .nil => .ok ([], none)
  | .cons a t =>
    match t with
    | .nil => .ok ([a], none)
    | .cons _ _ =>
      match datumsOfList t with
      | .error e => .error e
      | .ok (ds, tail) => .ok (a :: ds, tail)
    | other => .ok ([a], some other)
  | _ => .error "core error: expected a list"

def symsOfDatums : List Datum → Except String (List String)
  | [] => .ok []
  | d :: ds =>
    match symOfDatum d with
    | .error e => .error e
    | .ok s =>
      match symsOfDatums ds with
      | .error e => .error e
      | .ok ss => .ok (s :: ss)

/-- A parameter list `(x ... [. r])`: symbols with an optional dotted tail. -/
def paramsOfDatum (d : Datum) : Except String (List String × Option String) :=
  match datumsOfList d with
  | .error e => .error e
  | .ok (ds, tail) =>
    match symsOfDatums ds with
    | .error e => .error e
    | .ok ss =>
      match tail with
      | none => .ok (ss, none)
      | some t =>
        match symOfDatum t with
        | .error e => .error e
        | .ok s => .ok (ss, some s)

namespace Term

mutual
  def termsOfList (d : Datum) : Except String (List Term) :=
    match d with
    | .nil => .ok []
    | .cons a t =>
      match ofDatum a with
      | .error e => .error e
      | .ok tm =>
        match termsOfList t with
        | .error e => .error e
        | .ok ts => .ok (tm :: ts)
    | _ => .error "core error: expected a list of terms"

  def symPairsOfList (d : Datum) : Except String (List (String × Term)) :=
    match d with
    | .nil => .ok []
    | .cons a t =>
      match a with
      | .cons s (.cons e .nil) =>
        match symOfDatum s with
        | .error e => .error e
        | .ok x =>
          match ofDatum e with
          | .error e => .error e
          | .ok tm =>
            match symPairsOfList t with
            | .error e => .error e
            | .ok ps => .ok ((x, tm) :: ps)
      | _ => .error "core error: expected a (SYM term) binding"
    | _ => .error "core error: expected a list of bindings"

  def varPairsOfList (d : Datum) : Except String (List (Var × Term)) :=
    match d with
    | .nil => .ok []
    | .cons a t =>
      match a with
      | .cons v (.cons e .nil) =>
        match ofDatum v with
        | .error e => .error e
        | .ok (.var x) =>
          match ofDatum e with
          | .error e => .error e
          | .ok tm =>
            match varPairsOfList t with
            | .error e => .error e
            | .ok ps => .ok ((x, tm) :: ps)
        | .ok _ => .error "core error: dynbind binding head is not a variable"
      | _ => .error "core error: expected a (var term) binding"
    | _ => .error "core error: expected a list of bindings"

  def clauseListOfDatum (d : Datum) : Except String (List (String × String × Term)) :=
    match d with
    | .nil => .ok []
    | .cons a t =>
      match a with
      | .cons c (.cons x (.cons b .nil)) =>
        match symOfDatum c with
        | .error e => .error e
        | .ok cl =>
          match symOfDatum x with
          | .error e => .error e
          | .ok v =>
            match ofDatum b with
            | .error e => .error e
            | .ok tm =>
              match clauseListOfDatum t with
              | .error e => .error e
              | .ok cs => .ok ((cl, v, tm) :: cs)
      | _ => .error "core error: expected a (CLASS SYM term) clause"
    | _ => .error "core error: expected a list of handler clauses"

  /-- Read one datum in the Core text form (D4) as a `Term`. -/
  def ofDatum (d : Datum) : Except String Term :=
    match d with
    | .cons h t =>
      match h with
      | .sym s =>
        match s with
        | "LEX" =>
          match t with
          | .cons i (.cons j .nil) =>
            match natOfDatum i with
            | .error e => .error e
            | .ok a =>
              match natOfDatum j with
              | .error e => .error e
              | .ok b => .ok (.var (.lex a b))
          | _ => .error "core error: malformed (lex depth index)"
        | "GLOBAL" =>
          match t with
          | .cons x .nil =>
            match symOfDatum x with
            | .error e => .error e
            | .ok v => .ok (.var (.global v))
          | _ => .error "core error: malformed (global SYM)"
        | "DYN" =>
          match t with
          | .cons x .nil =>
            match symOfDatum x with
            | .error e => .error e
            | .ok v => .ok (.var (.dyn v))
          | _ => .error "core error: malformed (dyn SYM)"
        | "QUOTE" =>
          match t with
          | .cons q .nil => .ok (.quote q)
          | _ => .error "core error: malformed (quote datum)"
        | "LAMBDA" =>
          match t with
          | .cons ps (.cons body .nil) =>
            match paramsOfDatum ps with
            | .error e => .error e
            | .ok (args, rest) =>
              match ofDatum body with
              | .error e => .error e
              | .ok b => .ok (.lambda args rest b)
          | _ => .error "core error: malformed (lambda params body)"
        | "VAU" =>
          match t with
          | .cons pe (.cons body .nil) =>
            match pe with
            | .cons ps (.cons env .nil) =>
              match paramsOfDatum ps with
              | .error e => .error e
              | .ok (args, rest) =>
                match symOfDatum env with
                | .error e => .error e
                | .ok e =>
                  match ofDatum body with
                  | .error e => .error e
                  | .ok b => .ok (.vau args rest e b)
            | _ => .error "core error: malformed (vau (params env) body)"
          | _ => .error "core error: malformed (vau (params env) body)"
        | "APP" =>
          match t with
          | .cons op rest =>
            match ofDatum op with
            | .error e => .error e
            | .ok o =>
              match termsOfList rest with
              | .error e => .error e
              | .ok args => .ok (.app o args)
          | _ => .error "core error: malformed (app term term*)"
        | "OPAPP" | "DISPATCH" =>
          match t with
          | .cons op rest =>
            match ofDatum op with
            | .error e => .error e
            | .ok o =>
              match datumsOfList rest with
              | .error e => .error e
              | .ok (ds, tail) =>
                match tail with
                | some _ => .error s!"core error: malformed ({s} term datum*)"
                | none =>
                  if s == "OPAPP" then .ok (.opapp o ds)
                  else .ok (.dispatch o ds)
          | _ => .error s!"core error: malformed ({s} term datum*)"
        | "IF" =>
          match t with
          | .cons a (.cons b (.cons c .nil)) =>
            match ofDatum a with
            | .error e => .error e
            | .ok ta =>
              match ofDatum b with
              | .error e => .error e
              | .ok tb =>
                match ofDatum c with
                | .error e => .error e
                | .ok tc => .ok (.ite ta tb tc)
          | _ => .error "core error: malformed (if term term term)"
        | "LET" | "LETREC" =>
          match t with
          | .cons bs (.cons body .nil) =>
            match symPairsOfList bs with
            | .error e => .error e
            | .ok binds =>
              match ofDatum body with
              | .error e => .error e
              | .ok b =>
                if s == "LET" then .ok (.let_ binds b)
                else .ok (.letrec binds b)
          | _ => .error s!"core error: malformed ({s} binds body)"
        | "SET!" =>
          match t with
          | .cons v (.cons e .nil) =>
            match ofDatum v with
            | .error e => .error e
            | .ok (.var x) =>
              match ofDatum e with
              | .error e => .error e
              | .ok tm => .ok (.set x tm)
            | .ok _ => .error "core error: set! target is not a variable"
          | _ => .error "core error: malformed (set! var term)"
        | "SEQ" =>
          match t with
          | .cons a rest =>
            match ofDatum a with
            | .error e => .error e
            | .ok hd =>
              match termsOfList rest with
              | .error e => .error e
              | .ok ts => .ok (.seq (hd :: ts))
          | _ => .error "core error: malformed (seq term term*)"
        | "DYNBIND" =>
          match t with
          | .cons bs (.cons body .nil) =>
            match varPairsOfList bs with
            | .error e => .error e
            | .ok binds =>
              match ofDatum body with
              | .error e => .error e
              | .ok b => .ok (.dynbind binds b)
          | _ => .error "core error: malformed (dynbind binds body)"
        | "CATCH" | "THROW" | "UNWIND-PROTECT" =>
          match t with
          | .cons a (.cons b .nil) =>
            match ofDatum a with
            | .error e => .error e
            | .ok ta =>
              match ofDatum b with
              | .error e => .error e
              | .ok tb =>
                if s == "CATCH" then .ok (.catch ta tb)
                else if s == "THROW" then .ok (.throw ta tb)
                else .ok (.unwindProtect ta tb)
          | _ => .error s!"core error: malformed ({s} term term)"
        | "HANDLE" =>
          match t with
          | .cons e (.cons cs .nil) =>
            match ofDatum e with
            | .error e => .error e
            | .ok tm =>
              match clauseListOfDatum cs with
              | .error e => .error e
              | .ok cls => .ok (.handle tm cls)
          | _ => .error "core error: malformed (handle term clauses)"
        | "FENCE" =>
          match t with
          | .cons caps (.cons body .nil) =>
            match datumsOfList caps with
            | .error e => .error e
            | .ok (ds, tail) =>
              match tail with
              | some _ => .error "core error: malformed capability list"
              | none =>
                match symsOfDatums ds with
                | .error e => .error e
                | .ok cs =>
                  match ofDatum body with
                  | .error e => .error e
                  | .ok b => .ok (.fence cs b)
          | _ => .error "core error: malformed (fence caps body)"
        | "PRIM" =>
          match t with
          | .cons p rest =>
            match symOfDatum p with
            | .error e => .error e
            | .ok name =>
              match termsOfList rest with
              | .error e => .error e
              | .ok args => .ok (.prim name args)
          | _ => .error "core error: malformed (prim SYM term*)"
        | _ => .error s!"core error: unknown Core head {s}"
      | _ => .error "core error: expected a (HEAD ...) term"
    | _ => .error "core error: not a Core term"
end

end Term

end Lamedh
