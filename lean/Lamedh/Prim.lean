import Lamedh.KPrim

/-!
# The mechanized primitives (names)

The D3 primitives (#889). Two groups:

- `cons car cdr eq atom null + - * < =` and `error`, and the flag
  primitives `set-flag clear-flag flag-set-p clear-all-flags` (#1001),
  whose meaning is a function of their argument values and the store
  alone: `Prim.apply` (`Lamedh.Primitives`).
- `eval`, `the-environment`, `make-environment`, `environment-lookup` and
  `environment-define` (L7, #917), which read the current environment or
  re-enter the evaluator. Their meaning is `applyPrim` in `Lamedh.Eval`;
  `Prim.apply` gives them only an error, which the evaluator never reaches
  (`Prim.needsEnv`).

D3 names "env lookup/define" without fixing their symbols (`docs/core.md`).
The reference has no such builtins: its idioms are `(eval 'x e)` and
`(eval '(def x v) e)`. L7 names them `ENVIRONMENT-LOOKUP` and
`ENVIRONMENT-DEFINE`, with the argument order of `eval` (the environment
last), and avoids `ENV-…`, which the reference uses for operating-system
environment variables.

Beyond D3, `environment-set!` (#1018) assigns a variable by name, as `set!`
does by position, for a `setq` in an evaluated form; and `k` holds the
library primitives (`Lamedh.KPrim`). `feature-enabled-p` (#1021) reads the
capabilities in force, which depend on the current environment.

`Prim` is kept free of other imports so that `Value` can carry a primitive
as a first-class value (`Cell.prim`).
-/
namespace Lamedh

inductive Prim where
  | cons
  | car
  | cdr
  | eq
  | atom
  | null
  | add
  | sub
  | mul
  | lt
  | numEq
  | error
  | eval
  | theEnvironment
  | makeEnvironment
  | envLookup
  | envDefine
  | setFlag
  | clearFlag
  | flagSetP
  | clearAllFlags
  | envSet
  | featureEnabledP
  | k : KPrim → Prim
deriving Repr, DecidableEq

/-- The Core text name of a primitive (D4: symbols are uppercased). -/
def Prim.name : Prim → String
  | .cons => "CONS"
  | .car => "CAR"
  | .cdr => "CDR"
  | .eq => "EQ"
  | .atom => "ATOM"
  | .null => "NULL"
  | .add => "+"
  | .sub => "-"
  | .mul => "*"
  | .lt => "<"
  | .numEq => "="
  | .error => "ERROR"
  | .eval => "EVAL"
  | .theEnvironment => "THE-ENVIRONMENT"
  | .makeEnvironment => "MAKE-ENVIRONMENT"
  | .envLookup => "ENVIRONMENT-LOOKUP"
  | .envDefine => "ENVIRONMENT-DEFINE"
  | .setFlag => "SET-FLAG"
  | .clearFlag => "CLEAR-FLAG"
  | .flagSetP => "FLAG-SET-P"
  | .clearAllFlags => "CLEAR-ALL-FLAGS"
  | .envSet => "ENVIRONMENT-SET!"
  | .featureEnabledP => "FEATURE-ENABLED-P"
  | .k p => p.name

/-- The primitives that need the current environment or the evaluator,
applied by `applyPrim` (`Lamedh.Eval`) rather than `Prim.apply`. -/
def Prim.needsEnv : Prim → Bool
  | .eval | .theEnvironment | .makeEnvironment | .envLookup | .envDefine | .envSet
  | .featureEnabledP => true
  | _ => false

/-- The primitive a `(prim SYM ...)` name denotes, if it is one of these. The
names are compared in order, so those that translated forms use most (variable
reads and writes) come first. -/
def Prim.ofName : String → Option Prim
  | "ENVIRONMENT-LOOKUP" => some .envLookup
  | "THE-ENVIRONMENT" => some .theEnvironment
  | "ENVIRONMENT-SET!" => some .envSet
  | "ERROR" => some .error
  | "CONS" => some .cons
  | "CAR" => some .car
  | "CDR" => some .cdr
  | "EQ" => some .eq
  | "ATOM" => some .atom
  | "NULL" => some .null
  | "+" => some .add
  | "-" => some .sub
  | "*" => some .mul
  | "<" => some .lt
  | "=" => some .numEq
  | "EVAL" => some .eval
  | "MAKE-ENVIRONMENT" => some .makeEnvironment
  | "ENVIRONMENT-DEFINE" => some .envDefine
  | "SET-FLAG" => some .setFlag
  | "CLEAR-FLAG" => some .clearFlag
  | "FLAG-SET-P" => some .flagSetP
  | "CLEAR-ALL-FLAGS" => some .clearAllFlags
  | "FEATURE-ENABLED-P" => some .featureEnabledP
  | x => (KPrim.ofName x).map .k

end Lamedh
