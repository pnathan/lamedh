import Lamedh.Value

/-!
# Finding the calls of macros in a form (#814)

Calls of macros are expanded when the code around them is defined: a top-level
form, and the argument of the surface `eval`, before it runs. The Skin owns macros,
so it runs the expanders; this file is the pass that finds the calls, the
primitive `$SCAN`.

`scan` copies a form with every such call replaced by a **site**, and returns
the sites in order. The Skin expands the call of each site, scans the
expansion, and writes the result into the site. `formTerm` (`Lamedh.Eval`)
translates a site to its expansion, guarded by a test that the name still has
the value that was expanded; if not, the Skin expands again.

A call gets a site when its head is a symbol that nothing around the call
binds and whose global value is one of the operatives that stand for macros
(`isMacro`). What binds a name is a form around the call (`bound`) or a frame of the
environment. Quoted data is never entered, and neither are the operands of
an operative, which receives them as they were written. The Skin's own
operatives that stand for special forms are listed in `Scan.shapes` with the
operands they evaluate.

Five records mark code. A program cannot make them, since their brands have
lower-case letters, and no value of a program contains them unless it is code.

- `site`: one field, an array of seven slots (see `mkSite`).
- `call`: a head that is a symbol, the operands as written, and the operands
  with sites. The head decides at run time which it receives.
- `computed`: one of the Skin's operatives and its operand list. It stands for
  a call whose head is computed.
- `lambda`: a `lambda` or `vau`: its head, the rest of the form as written, and
  the rest with sites. `see-source` gives the form as written.
- `callee`: the name of a head that had no value when the form was scanned,
  and the Skin's operative that signals an error if the head is one of the
  global macros when the call runs.
-/
namespace Lamedh

def siteBrand : String := "site"
def callBrand : String := "call"
def computedBrand : String := "computed"
def lambdaBrand : String := "lambda"
def calleeBrand : String := "callee"

/-- The special forms of the reference (`is_special_form`, `src/environment.rs`)
that the Skin defines as operatives. A form begins with such a name, and does
not evaluate it. -/
def skinForms : List String :=
  ["DEF", "WHILE", "FOR", "QUASIQUOTE", "BLOCK", "RETURN-FROM", "RETURN", "GO", "PROG",
   "LABEL", "DEFINE", "DEFMACRO", "MACRO", "FEXPR", "DEFEXPR", "DEFDYNAMIC", "DEFVAR", "DEFUN*",
   "DEFUN-TYPED", "DEFSTRUCT-TYPED", "DECLARE-TYPED", "JIT-OPTIMIZE", "CHECK-TYPE",
   "WITH-CAPABILITIES"]

/-- The environment parameter of an operative that stands for one of the
Skin's macros. -/
def macroEnvName : String := "$K-MACRO-ENV"

def isMacro (s : Store) : Value → Bool
  | .loc l =>
    match s.cells l with
    | some (.operative _ e _ _) => e == macroEnvName
    | _ => false
  | _ => false

/-- What the pass may allocate. -/
inductive CodeCell where
  | cons : Value → Value → CodeCell
  | record : String → List Value → CodeCell
  | array : Array Value → CodeCell

def CodeCell.cell : CodeCell → Cell
  | .cons a d => .cons a d
  | .record b vs => .record b vs
  | .array vs => .array .any vs

def allocCode (s : Store) : List CodeCell → Store
  | [] => s
  | c :: cs => allocCode (s.alloc c.cell).2 cs

namespace Scan

/-- What stays the same during a pass. -/
structure Ctx where
  s : Store
  /-- The environment the form will run in, and the root. -/
  env : Value
  root : Value
  /-- The Skin's operatives that evaluate operands: location and shape. -/
  shapes : List (Nat × String)
  /-- The Skin's operative that runs a site whose expansion is not valid. -/
  runner : Value
  /-- The Skin's operative for macros defined after the code that calls them. -/
  late : Value
  /-- The Skin's operative for a call whose head is computed: its operands are
  the head, the operands as written, and the operands with sites. -/
  computed : Value

/-- The cells allocated so far, the location of the next one, and the sites
found, last first. -/
structure St where
  next : Nat
  cells : Array CodeCell
  sites : List Value

abbrev M := StateM St

def mk (c : CodeCell) : M Value :=
  modifyGet fun st => (.loc st.next, { st with next := st.next + 1, cells := st.cells.push c })

/-- The first binding of `x` from frame `l` up. -/
def find (s : Store) (x : String) : Nat → Nat → Option Value
  | 0, _ => none
  | k + 1, l =>
    match s.cells l with
    | some (.env bs link) =>
      match bs.find? (·.1 == x) with
      | some b => some b.2
      | none =>
        match link with
        | .child p _ => find s x k p
        | .root _ => none
    | _ => none

def valueIn (s : Store) (x : String) : Value → Option Value
  | .loc l => find s x (s.nextFree + 1) l
  | _ => none

/-- The symbols of a parameter list, a tail symbol included. -/
def symbols (s : Store) : Nat → Value → List String
  | 0, _ => []
  | k + 1, v =>
    match v with
    | .sym x => [x]
    | _ =>
      match consOf s v with
      | some (.sym x, d) => x :: symbols s k d
      | some (_, d) => symbols s k d
      | none => []

/-- The symbols of a parameter list whose items may be lists (#776): those of the
values `todo`, within `k` parts. It is not known yet that the lists are well
formed or how deep they nest, so it does not recurse on them. -/
def treeSymbols (s : Store) : Nat → List Value → List String → List String
  | 0, _, found => found
  | _, [], found => found
  | k + 1, v :: todo, found =>
    match v with
    | .sym x => treeSymbols s k todo (x :: found)
    | _ =>
      match consOf s v with
      | some (a, d) => treeSymbols s k (a :: d :: todo) found
      | none => treeSymbols s k todo found

/-- The names of the first `n` bindings `(name init)` of a `let`. -/
def letNames (s : Store) : Nat → Value → List String
  | 0, _ => []
  | n + 1, v =>
    match consOf s v with
    | some (b, d) =>
      match consOf s b with
      | some (.sym x, _) => x :: letNames s n d
      | _ => letNames s n d
    | none => []

/-- Rebuild the list `v` with `f i` applied to its `i`th element; `none` if no
element changes. -/
def walk (s : Store) (f : Nat → Value → M (Option Value)) : Nat → Nat → Value → M (Option Value)
  | 0, _, _ => pure none
  | k + 1, i, v => do
    match consOf s v with
    | some (a, d) =>
      let a' ← f i a
      let d' ← walk s f k (i + 1) d
      if a'.isNone && d'.isNone then pure none
      else some <$> mk (.cons (a'.getD a) (d'.getD d))
    | none => pure none

def mkList : List Value → M Value
  | [] => pure .nil
  | v :: vs => do mk (.cons v (← mkList vs))

/-- A site, not expanded yet. Its slots: the name in the call, the value
it had when it was expanded, the expansion, whether there is one, the call as written,
the names bound around it, and the operative that runs it otherwise. -/
def mkSite (c : Ctx) (bound : List String) (x : String) (form : Value) : M Value := do
  let names ← mkList (bound.map .sym)
  let a ← mk (.array #[.sym x, .nil, .nil, .nil, form, names, c.runner])
  let v ← mk (.record siteBrand [a])
  modify fun st => { st with sites := a :: st.sites }
  pure v

/-- The unquoted parts of a quasiquote template, found as the Skin's `$k-qq`
finds them. -/
def template (s : Store) (f : Value → M (Option Value)) : Nat → Value → M (Option Value)
  | 0, _ => pure none
  | k + 1, v => do
    match consOf s v with
    | some (.sym "UNQUOTE", d) =>
      match ← walk s (fun i e => if i = 0 then f e else pure none) k 0 d with
      | some d' => some <$> mk (.cons (.sym "UNQUOTE") d')
      | none => pure none
    | some (a, d) =>
      let a' ←
        match consOf s a with
        | some (.sym "UNQUOTE-SPLICING", e) =>
          match ← walk s (fun i e => if i = 0 then f e else pure none) k 0 e with
          | some e' => some <$> mk (.cons (.sym "UNQUOTE-SPLICING") e')
          | none => pure none
        | _ => template s f k a
      let d' ← template s f k d
      if a'.isNone && d'.isNone then pure none
      else some <$> mk (.cons (a'.getD a) (d'.getD d))
    | none => pure none

def isSymbol : Value → Bool
  | .sym _ => true
  | _ => false

/-- The scan of a form whose head is a special form of shape `shape`: which
operands `rest` are evaluated, and with which names bound (`f`). `none` if the
shape is not known. -/
def special (s : Store) (k : Nat) (f : List String → Value → M (Option Value))
    (bound : List String) (shape : String) (rest : Value) : Option (M (Option Value)) :=
  let from_ (n : Nat) (bound : List String) :=
    walk s (fun i v => if i < n then pure none else f bound v) k 0 rest
  let first : Value := ((consOf s rest).map Prod.fst).getD .nil
  match shape with
  | "QUOTE" | "GO" => some (pure none)
  | "IF" | "PROGN" | "CATCH" | "THROW" | "UNWIND-PROTECT" | "AND" | "OR" | "FUNCTION"
  | "WITH-CAPABILITIES" | "WITH-FUEL" | "ALL" => some (from_ 0 bound)
  | "REST" | "DEF" => some (from_ 1 bound)
  | "SETQ" => some (walk s (fun i v => if i % 2 = 0 then pure none else f bound v) k 0 rest)
  | "LAMBDA" => some (from_ 1 (symbols s k first ++ bound))
  | "VAU" | "$VAU" => some (from_ 1 (treeSymbols s (2 * k + 2) [first] bound))
  | "DEFMACRO" =>
    let params : Value := ((consOf s rest).bind fun p => (consOf s p.2).map Prod.fst).getD .nil
    some (from_ 2 (symbols s k params ++ bound))
  | "LABEL" => some (from_ 1 (symbols s k first ++ bound))
  | "LET" =>
    some (walk s (fun i v =>
      if i = 0 then walk s (fun _ => walk s (fun j e => if j = 1 then f bound e else pure none) k 0) k 0 v
      else f (letNames s k first ++ bound) v) k 0 rest)
  | "LET*" =>
    some (walk s (fun i v =>
      if i = 0 then
        walk s (fun n => walk s (fun j e =>
          if j = 1 then f (letNames s n first ++ bound) e else pure none) k 0) k 0 v
      else f (letNames s k first ++ bound) v) k 0 rest)
  | "COND" => some (walk s (fun _ => walk s (fun _ => f bound) k 0) k 0 rest)
  | "HANDLER-CASE" =>
    some (walk s (fun i v =>
      if i = 0 then f bound v
      else
        let var : Value :=
          match consOf s v with
          | some (_, d) => ((consOf s d).map Prod.fst).getD .nil
          | none => .nil
        walk s (fun j e => if j < 2 then pure none else f (symbols s k var ++ bound) e) k 0 v) k 0 rest)
  | "PAIRS" =>
    -- `(define '(…))`: the definitions are data.
    if ((consOf s first).map (isSymbol ·.1)).getD false then some (pure none)
    else some (walk s (fun _ => walk s (fun _ => walk s (fun j e =>
      if j = 1 then f bound e else pure none) k 0) k 0) k 0 rest)
  | "PROG" =>
    some (walk s (fun i v =>
      if i = 0 || isSymbol v then pure none else f (symbols s k first ++ bound) v) k 0 rest)
  | "FOR" =>
    let var : List String :=
      match consOf s first with
      | some (.sym x, _) => [x]
      | _ => []
    some (walk s (fun i v =>
      if i = 0 then walk s (fun j e => if j = 0 then pure none else f bound e) k 0 v
      else f (var ++ bound) v) k 0 rest)
  | "TEMPLATE" => some (walk s (fun _ => template s (f bound) k) k 0 rest)
  | _ => none

/-- What a `def` of `rest` adds to the names that are not checked as callees:
the name it defines, if it has no value yet, so that a function that calls
itself is not checked at each call. -/
def defined (c : Ctx) (shape : String) (rest : Value) : List String :=
  match shape, consOf c.s rest with
  | "DEF", some (.sym x, _) => if (valueIn c.s x c.env).isNone then [x] else []
  | _, _ => []

/-- The names that `formTerm` translates itself, whatever they are bound to. -/
def coreForms : List String :=
  ["QUOTE", "IF", "PROGN", "LAMBDA", "VAU", "$VAU", "LET", "LET*", "CATCH", "THROW",
   "UNWIND-PROTECT", "AND", "OR", "COND", "SETQ", "FUNCTION", "HANDLER-CASE",
   "WITH-CAPABILITIES", "WITH-FUEL"]

def isOperative (s : Store) : Value → Bool
  | .loc l =>
    match s.cells l with
    | some (.operative ..) | some (.unwrapped _) => true
    | _ => false
  | _ => false

/-- The scanned form, or `none` if it is `v` itself, within depth `k`. -/
def scan (c : Ctx) : Nat → List String → Value → M (Option Value)
  | 0, _, _ => pure none
  | k + 1, bound, v => do
    let s := c.s
    match consOf s v with
    | none => pure none
    | some (h, rest) =>
      let withHead (h : Value) (r : Option Value) : M (Option Value) :=
        match r with
        | some rest' => some <$> mk (.cons h rest')
        | none => pure none
      -- A call: the operands may be code or data, as the operator decides.
      let call (h' : Option Value) : M (Option Value) := do
        match ← walk s (fun _ => scan c k bound) (s.nextFree + 1) 0 rest with
        | some rest' => some <$> mk (.record callBrand [h'.getD h, rest, rest'])
        | none =>
          match h' with
          | some h' => some <$> mk (.cons h' rest)
          | none => pure none
      match h with
      | .sym x =>
        if coreForms.contains x then
          match special s (s.nextFree + 1) (scan c k) bound x rest with
          | some m =>
            match x, ← m with
            | "LAMBDA", some rest' | "VAU", some rest' | "$VAU", some rest' =>
              some <$> mk (.record lambdaBrand [h, rest, rest'])
            | _, r => withHead h r
          | none => pure none
        else if bound.contains x then call none
        else
          match valueIn s x c.env with
          | none => call (some (← mk (.record calleeBrand [.sym x, c.late])))
          | some g =>
            if isMacro s g then
              if valueIn s x c.root == some g then some <$> mkSite c bound x v else pure none
            else if isOperative s g then
              match g with
              | .loc l =>
                match (c.shapes.find? (·.1 == l)).bind fun p =>
                    special s (s.nextFree + 1) (scan c k) (defined c p.2 rest ++ bound) p.2 rest with
                | some m => withHead h (← m)
                | none => if skinForms.contains x then pure none else call none
              | _ => pure none
            else call none
      | _ =>
        match consOf s h with
        | some (.sym "LAMBDA", _) =>
          let h' ← scan c k bound h
          let rest' ← walk s (fun _ => scan c k bound) (s.nextFree + 1) 0 rest
          if h'.isNone && rest'.isNone then pure none
          else some <$> mk (.cons (h'.getD h) (rest'.getD rest))
        | some _ =>
          let h' ← scan c k bound h
          match ← walk s (fun _ => scan c k bound) (s.nextFree + 1) 0 rest with
          | some rest' =>
            some <$> mk (.record computedBrand [c.computed, ← mkList [h'.getD h, rest, rest']])
          | none =>
            match h' with
            | some h' => some <$> mk (.cons h' rest)
            | none => pure none
        -- An operator given as a value.
        | none =>
          if isMacro s h || isOperative s h then pure none
          else withHead h (← walk s (fun _ => scan c k bound) (s.nextFree + 1) 0 rest)

/-- The form `v` as it was written, without the records that a scan put into it;
`none` if it has none, within depth `k`. -/
def written (s : Store) : Nat → Value → M (Option Value)
  | 0, _ => pure none
  | k + 1, v => do
    let sub (v : Value) : M Value := return (← written s k v).getD v
    match v with
    | .loc l =>
      match s.cells l with
      | some (.cons a d) =>
        let a' ← written s k a
        let d' ← written s k d
        if a'.isNone && d'.isNone then pure none
        else some <$> mk (.cons (a'.getD a) (d'.getD d))
      | some (.record b vs) =>
        if b = siteBrand then
          match vs with
          | [.loc a] =>
            match s.cells a with
            | some (.array _ #[_, _, _, _, form, _, _]) => some <$> sub form
            | _ => pure none
          | _ => pure none
        else if b = callBrand || b = lambdaBrand then
          match vs with
          | [h, rest, _] => some <$> mk (.cons (← sub h) (← sub rest))
          | _ => pure none
        else if b = computedBrand then
          match vs with
          | [_, ops] =>
            match consOf s ops with
            | some (h, d) =>
              match consOf s d with
              | some (rest, _) => some <$> mk (.cons (← sub h) (← sub rest))
              | none => pure none
            | none => pure none
          | _ => pure none
        else if b = calleeBrand then pure vs.head?
        else pure none
      | _ => pure none
    | _ => pure none

/-- The parameters `v` in one shape: a list, its tail written `&REST x`, as are
the lists in it; within depth `k`. -/
def parameters (s : Store) : Nat → Value → M Value
  | 0, v => pure v
  | k + 1, v => do
    match v with
    | .nil => pure .nil
    | .sym x => mkList [.sym "&REST", .sym x]
    | _ =>
      match consOf s v with
      | some (a, d) =>
        let a' ← if (consOf s a).isSome then parameters s k a else pure a
        mk (.cons a' (← parameters s k d))
      | none => pure v

/-- The forms of a body, given as a list: those in it if it is one `progn`. -/
def bodyForms (s : Store) (forms : Value) : Value :=
  match consOf s forms with
  | some (form, .nil) =>
    match consOf s form with
    | some (.sym "PROGN", d) => if (listParts s (s.nextFree + 1) d).2 == .nil then d else forms
    | _ => forms
  | _ => forms

/-- What `see-source` gives for a function with the operands `ops` of its
`lambda` or `vau` form: `(head parameters . forms)`. Macros and fexprs with no
form in the body have the form `()`. -/
def source (s : Store) (head : String) (ops : Value) : List CodeCell × Value :=
  let depth := s.nextFree + 1
  let m : M Value := do
    let ops := (← written s depth ops).getD ops
    let st ← get
    let s := allocCode s st.cells.toList
    match consOf s ops with
    | some (ps, forms) =>
      let ps' ←
        if head = "VAU" then
          match consOf s ps with
          | some (o, e) => do
            let o' ← if (consOf s o).isSome then parameters s depth o else pure o
            mk (.cons o' e)
          | none => pure ps
        else parameters s depth ps
      let forms' ←
        if forms == .nil && (head = "MACRO" || head = "FEXPR") then mkList [.nil]
        else pure (bodyForms s forms)
      mk (.cons (.sym head) (← mk (.cons ps' forms')))
    | none => pure .nil
  let (v, st) := m.run ⟨s.nextFree, #[], []⟩
  (st.cells.toList, v)

/-- Element `n` of a list. -/
def nth (s : Store) : Nat → Value → Value
  | 0, v => ((consOf s v).map Prod.fst).getD .nil
  | n + 1, v => nth s n (((consOf s v).map Prod.snd).getD .nil)

/-- The operatives and shapes of an association list `((operative . SHAPE) …)`. -/
def shapesOf (s : Store) : Nat → Value → List (Nat × String)
  | 0, _ => []
  | k + 1, v =>
    match consOf s v with
    | some (p, d) =>
      match consOf s p with
      | some (.loc l, .sym x) => (l, x) :: shapesOf s k d
      | _ => shapesOf s k d
    | none => []

/-- `($scan form names env root shapes skin)`, where `skin` is the list of the
Skin's operatives `runner`, `late` and `computed` (`Ctx`): the list of the scanned form
and the slots of its sites, first site first. -/
def run (s : Store) (form names env root shapes skin : Value) : List CodeCell × Value :=
  let c : Ctx := {
    s, env, root
    shapes := shapesOf s (s.nextFree + 1) shapes
    runner := nth s 0 skin
    late := nth s 1 skin
    computed := nth s 2 skin }
  let m : M Value := do
    let r ← scan c (s.nextFree + 1) (symbols s (s.nextFree + 1) names) form
    let sites := (← get).sites.reverse
    mk (.cons (r.getD form) (← mkList sites))
  let (v, st) := m.run ⟨s.nextFree, #[], []⟩
  (st.cells.toList, v)

end Scan
end Lamedh
