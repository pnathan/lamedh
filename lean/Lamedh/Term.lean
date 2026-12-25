import Lamedh.Atom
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
              | (lambda params body) | (vau (SYM SYM) body)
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
    params    ::= (SYM* [. SYM]) | SYM
    binds     ::= ((SYM term)*)
    varbinds  ::= (((dyn SYM) term)*)
    clauses   ::= ((SYM SYM term)*)

`(vau (o e) body)` is Lamedh's operative (KERNEL.md §VI): exactly two
distinct symbols, `o` bound to the whole operand list and `e` to the caller's
environment. A bare symbol as a lambda parameter list is a rest-only list:
`(lambda r body)` binds `r` to every argument.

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
deriving Repr, DecidableEq

/-- The Core term language (#811, D1). -/
inductive Term where
  | var : Var → Term
  | quote : Datum → Term
  | lambda : List String → Option String → Term → Term
  | vau : String → String → Term → Term
  | app : Term → List Term → Term
  | opapp : Term → List Datum → Term
  | dispatch : Term → List Datum → Term
  | ite : Term → Term → Term → Term
  | let_ : List (String × Term) → Term → Term
  | letrec : List (String × Term) → Term → Term
  | set : Var → Term → Term
  | seq : List Term → Term
  | dynbind : List (String × Term) → Term → Term
  | catch : Term → Term → Term
  | throw : Term → Term → Term
  | unwindProtect : Term → Term → Term
  | handle : Term → List (String × String × Term) → Term
  | fence : List String → Term → Term
  | prim : String → List Term → Term
  /-- An already computed value, evaluating to itself: internal, never
  read from Core text. A form evaluated at run time (`formTerm`, L7, #917)
  is translated from the value it is, and its quoted data and
  self-evaluating atoms are these same values, not copies. -/
  | lit : Value → Term
  /-- `dispatch` whose operand list is an already computed value (a list,
  possibly dotted): internal, never read from Core text. It is the image
  of an application inside a form evaluated at run time, so that an
  operative receives the form's own operand list (L7, #917). -/
  | dispatchV : Payer → Term → Value → Term
  /-- `opapp` whose operand list is an already allocated value: internal,
  never read from Core text. It is the image of `opapp` under the literal
  pre-pass (`Term.allocLits`), so that the operand list of a site is one
  value however often the site runs (#957). -/
  | opappV : Term → Value → Term
  /-- `(or a b)` on two forms: the value of `a` unless it is `NIL`, else
the value of `b`, both in the current environment, with no frame between
(internal, never read from Core text; the image of `or` and of a
body-less `cond` clause in a form evaluated at run time, L7, #917). -/
  | orElse : Term → Term → Term
  /-- A form that costs 1 unit of the budget in force, if there is one, before
  it is evaluated (internal, never read from Core text; `docs/fuel.md`, #809).
  `formTerm` puts one around each form of a program. -/
  | step : Term → Term
  /-- `(with-fuel budget body)`: evaluate `body` under a budget of its own
  (internal, never read from Core text; `docs/fuel.md`, F5). -/
  | withFuel : Term → Term → Term

/- Decidable equality on terms, by structural recursion. Hand-written
because `deriving DecidableEq` has no handler for a type that recurses
through `List`/`Prod`. Constructors are compared first by `Term.ctorIdx`
(a `match` on `Nat.decEq`, not an `if`, so the kernel and `decide` reduce
it); the match below then needs only the same-constructor cases. `==` on `Term`
is the `BEq` this instance induces, so it is lawful. -/
mutual
  def Term.decEq (a b : Term) : Decidable (a = b) :=
    match Nat.decEq a.ctorIdx b.ctorIdx with
    | isFalse h => isFalse (fun e => h (congrArg Term.ctorIdx e))
    | isTrue h =>
      match a, b, h with
      | .var x, .var y, _ =>
        if h1 : x = y then isTrue (by subst h1; rfl)
        else isFalse (by intro e; injection e; contradiction)
      | .quote x, .quote y, _ =>
        if h1 : x = y then isTrue (by subst h1; rfl)
        else isFalse (by intro e; injection e; contradiction)
      | .lambda xs r b, .lambda xs' r' b', _ =>
        if h1 : xs = xs' then
          if h2 : r = r' then
            match Term.decEq b b' with
            | isTrue h3 => isTrue (by subst h1 h2 h3; rfl)
            | isFalse _ => isFalse (by intro e; injection e; contradiction)
          else isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .vau o e b, .vau o' e' b', _ =>
        if h1 : o = o' then
          if h2 : e = e' then
            match Term.decEq b b' with
            | isTrue h3 => isTrue (by subst h1 h2 h3; rfl)
            | isFalse _ => isFalse (by intro e; injection e; contradiction)
          else isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .app f as, .app f' as', _ =>
        match Term.decEq f f', Term.decEqList as as' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .opapp f ds, .opapp f' ds', _ =>
        if h2 : ds = ds' then
          match Term.decEq f f' with
          | isTrue h1 => isTrue (by subst h1 h2; rfl)
          | isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .dispatch f ds, .dispatch f' ds', _ =>
        if h2 : ds = ds' then
          match Term.decEq f f' with
          | isTrue h1 => isTrue (by subst h1 h2; rfl)
          | isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .ite a b c, .ite a' b' c', _ =>
        match Term.decEq a a', Term.decEq b b', Term.decEq c c' with
        | isTrue h1, isTrue h2, isTrue h3 => isTrue (by subst h1 h2 h3; rfl)
        | isFalse _, _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .let_ bs b, .let_ bs' b', _ =>
        match Term.decEqSymPairs bs bs', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .letrec bs b, .letrec bs' b', _ =>
        match Term.decEqSymPairs bs bs', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .set x t, .set x' t', _ =>
        if h1 : x = x' then
          match Term.decEq t t' with
          | isTrue h2 => isTrue (by subst h1 h2; rfl)
          | isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .seq ts, .seq ts', _ =>
        match Term.decEqList ts ts' with
        | isTrue h1 => isTrue (by subst h1; rfl)
        | isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .dynbind bs b, .dynbind bs' b', _ =>
        match Term.decEqSymPairs bs bs', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .catch a b, .catch a' b', _ =>
        match Term.decEq a a', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .throw a b, .throw a' b', _ =>
        match Term.decEq a a', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .unwindProtect a b, .unwindProtect a' b', _ =>
        match Term.decEq a a', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .handle t cs, .handle t' cs', _ =>
        match Term.decEq t t', Term.decEqClauses cs cs' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .fence cs b, .fence cs' b', _ =>
        if h1 : cs = cs' then
          match Term.decEq b b' with
          | isTrue h2 => isTrue (by subst h1 h2; rfl)
          | isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .lit v, .lit w, _ =>
        if h1 : v = w then isTrue (by subst h1; rfl)
        else isFalse (by intro e; injection e; contradiction)
      | .dispatchV p f v, .dispatchV p' f' v', _ =>
        if h2 : v = v' then
          if h3 : p = p' then
            match Term.decEq f f' with
            | isTrue h1 => isTrue (by subst h1 h2 h3; rfl)
            | isFalse _ => isFalse (by intro e; injection e; contradiction)
          else isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .opappV f v, .opappV f' v', _ =>
        if h2 : v = v' then
          match Term.decEq f f' with
          | isTrue h1 => isTrue (by subst h1 h2; rfl)
          | isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
      | .orElse a b, .orElse a' b', _ =>
        match Term.decEq a a', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .step a, .step a', _ =>
        match Term.decEq a a' with
        | isTrue h1 => isTrue (by subst h1; rfl)
        | isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .withFuel a b, .withFuel a' b', _ =>
        match Term.decEq a a', Term.decEq b b' with
        | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      | .prim p as, .prim p' as', _ =>
        if h1 : p = p' then
          match Term.decEqList as as' with
          | isTrue h2 => isTrue (by subst h1 h2; rfl)
          | isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e; contradiction)
  termination_by structural a

  def Term.decEqList : (as bs : List Term) → Decidable (as = bs)
    | [], [] => isTrue rfl
    | [], _ :: _ => isFalse (by intro e; injection e)
    | _ :: _, [] => isFalse (by intro e; injection e)
    | a :: as, b :: bs =>
      match Term.decEq a b, Term.decEqList as bs with
      | isTrue h1, isTrue h2 => isTrue (by subst h1 h2; rfl)
      | isFalse _, _ => isFalse (by intro e; injection e; contradiction)
      | _, isFalse _ => isFalse (by intro e; injection e; contradiction)

  def Term.decEqSymPairs : (as bs : List (String × Term)) → Decidable (as = bs)
    | [], [] => isTrue rfl
    | [], _ :: _ => isFalse (by intro e; injection e)
    | _ :: _, [] => isFalse (by intro e; injection e)
    | (x, a) :: as, (y, b) :: bs =>
      if h0 : x = y then
        match Term.decEq a b, Term.decEqSymPairs as bs with
        | isTrue h1, isTrue h2 => isTrue (by subst h0 h1 h2; rfl)
        | isFalse _, _ => isFalse (by intro e; injection e with e1; injection e1; contradiction)
        | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
      else isFalse (by intro e; injection e with e1; injection e1; contradiction)

  def Term.decEqClauses :
      (as bs : List (String × String × Term)) → Decidable (as = bs)
    | [], [] => isTrue rfl
    | [], _ :: _ => isFalse (by intro e; injection e)
    | _ :: _, [] => isFalse (by intro e; injection e)
    | (c, x, a) :: as, (d, y, b) :: bs =>
      if h0 : c = d then
        if h1 : x = y then
          match Term.decEq a b, Term.decEqClauses as bs with
          | isTrue h2, isTrue h3 => isTrue (by subst h0 h1 h2 h3; rfl)
          | isFalse _, _ =>
            isFalse (by intro e; injection e with e1; injection e1 with _ e2; injection e2; contradiction)
          | _, isFalse _ => isFalse (by intro e; injection e; contradiction)
        else isFalse (by intro e; injection e with e1; injection e1 with _ e2; injection e2; contradiction)
      else isFalse (by intro e; injection e with e1; injection e1; contradiction)
end

instance : DecidableEq Term := Term.decEq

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

/-- A lambda parameter list: `(x ... [. r])`, symbols with an optional
dotted tail, or a bare symbol `r`, the rest-only list `([], some r)`. -/
def paramsOfDatum (d : Datum) : Except String (List String × Option String) :=
  match d with
  | .sym r => .ok ([], some r)
  | _ =>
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

  def dynPairsOfList (d : Datum) : Except String (List (String × Term)) :=
    match d with
    | .nil => .ok []
    | .cons a t =>
      match a with
      | .cons v (.cons e .nil) =>
        match v with
        | .cons (.sym "DYN") (.cons x .nil) =>
          match symOfDatum x with
          | .error e => .error e
          | .ok s =>
            match ofDatum e with
            | .error e => .error e
            | .ok tm =>
              match dynPairsOfList t with
              | .error e => .error e
              | .ok ps => .ok ((s, tm) :: ps)
        | _ => .error "core error: dynbind binding head is not (dyn SYM)"
      | _ => .error "core error: expected a ((dyn SYM) term) binding"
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
            | .cons o (.cons env .nil) =>
              match symOfDatum o with
              | .error e => .error e
              | .ok ops =>
                match symOfDatum env with
                | .error e => .error e
                | .ok e =>
                  if ops = e then
                    .error s!"core error: duplicate parameter {e} in vau parameter list"
                  else
                    match ofDatum body with
                    | .error e => .error e
                    | .ok b => .ok (.vau ops e b)
            | _ => .error "core error: malformed (vau (SYM SYM) body)"
          | _ => .error "core error: malformed (vau (SYM SYM) body)"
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
            match dynPairsOfList bs with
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
