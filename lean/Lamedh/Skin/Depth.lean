import Lamedh.CEK

/-!
# The recursion bound of a running program (#820)

The evaluator and the machine of `Lamedh.CEK` have no bound on recursion, and
the theorems are about them. A running program has one (KERNEL.md,
Part VI): the runner (`runToStop`) counts the calls that are pending and lets
one more end in a condition.

To count them it puts a mark into the continuation below each call that is not
a tail call. The machine never sees a mark: the runner removes it when an
outcome reaches it. A call whose continuation has a mark on top is a tail call
of the marked one and gets no mark. A mark goes below a restore frame, whose
body is a tail position, so restore frames merge as they do without marks.
`runToStop_steps` (`LamedhTest/Skin.lean`) says that without its marks a run is
a run of the machine up to the bound.
-/
namespace Lamedh.Skin

/-- Does a call that runs `body` count against the bound? A call of a function
or an operative written in Lamedh does, the program's own and the library's
alike, as in Rust. One of the Skin does not: in Rust what the Skin defines is
native, and a native function costs nothing. The bodies of the Skin are those
that hold no source. This is the only place that says what counts. -/
def countsAsCall (body : Term) : Bool := (sourceOf body).isSome

/-- The bound: how many calls that count may be pending. -/
def callLimit : Nat := 50000

/-- How many calls of any kind may be pending. The bound does not see a
recursion of the Skin in itself; this ends one before memory does. -/
def totalLimit : Nat := 1000000

/-- The calls that are pending. -/
structure Depth where
  /-- Those that count. -/
  calls : Nat := 0
  /-- All. -/
  total : Nat := 0

/-- The mark of a call: a frame that the machine never makes. The one of a
call that counts is the cleanup of an outcome that no cleanup follows; the
other is a sequence with nothing left. -/
def mark (counts : Bool) : Frame := if counts then .unwindCleanup .outOfFuel else .seq [] 0

/-- Whether `f` is a mark, and of a call that counts. -/
def markOf : Frame → Option Bool
  | .unwindCleanup .outOfFuel => some true
  | .seq [] _ => some false
  | _ => none

/-- The depth once the call with the mark `counts` has ended. -/
def Depth.leave (d : Depth) (counts : Bool) : Depth :=
  ⟨if counts then d.calls - 1 else d.calls, d.total - 1⟩

/-- The environment from which the state may be about to make a call. -/
def callerOf : State → Option Env
  | .ret (.ok _ _) (.args _ [] ρ (.app _) :: _)
  | .ret (.ok _ _) (.args _ [] ρ (.values _) :: _)
  | .ret (.ok _ _) (.args _ [] ρ (.prim _) :: _)
  | .ret (.ok _ _) (.appOp _ ρ :: _)
  | .ret (.ok _ _) (.opappOp _ ρ :: _)
  | .ret (.ok _ _) (.opappVOp _ ρ :: _)
  | .ret (.ok _ _) (.dispatchOp _ ρ :: _)
  | .ret (.ok _ _) (.dispatchVOp _ _ ρ :: _) => some ρ
  | _ => none

/-- `K` with the mark of a call, and the depth; `none` at the bound. -/
def pushMark (counts : Bool) (d : Depth) (K : Kont) : Option (Depth × Kont) :=
  let more := if counts then d.calls + 1 else d.calls
  match K with
  | [] => put more d K
  | f :: K' =>
    match markOf f with
    -- A tail call: it takes the place of the one before it.
    | some true => some (d, K)
    | some false =>
      if counts then
        if d.calls < callLimit then some (⟨d.calls + 1, d.total⟩, mark true :: K') else none
      else some (d, K)
    | none => put more d K
where
  put (more : Nat) (d : Depth) (K : Kont) : Option (Depth × Kont) :=
    if more ≤ callLimit && d.total < totalLimit then some (⟨more, d.total + 1⟩, mark counts :: K)
    else none

/-- `pushMark`, below the restore frames on top. -/
def markCall (counts : Bool) (d : Depth) (K : Kont) : Option (Depth × Kont) :=
  match K with
  | .restore R :: K => (markCall counts d K).map fun (d, K) => (d, .restore R :: K)
  | K => pushMark counts d K

def limitText (d : Depth) : String :=
  let n := if d.calls < callLimit then totalLimit else callLimit
  s!"recursion limit exceeded ({n} pending calls); rewrite as a tail call or iteratively"

/-- What the machine's step from a state with the caller `ρ` came to, `S`, with
the call marked; or the condition, if that is one call too many. -/
def enter (ρ : Option Env) (d : Depth) (S : State) : Depth × State :=
  match ρ, S with
  | some ρ, .eval c K =>
    -- An operand is evaluated in the caller's environment, a body in another.
    if c.env = ρ then (d, .eval c K)
    else
      match markCall (countsAsCall c.term) d K with
      | some (d, K) => (d, .eval c K)
      | none => (d, .ret (raise (limitText d) c.store .resource) K)
  | _, S => (d, S)

end Lamedh.Skin
