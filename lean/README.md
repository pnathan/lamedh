# lean/ — Lamedh Core in Lean 4 (#812)

The Core semantics (#811) as an executable, fuel-indexed Lean 4 definition,
and theorems about it. With the Skin (`skin/`, #1017) it also runs surface
Lamedh programs.

## What is proved, tested and missing

- **Proved** (`theorems.txt`, checked by the audit): 33 statements about the
  Core evaluator. 23 are in `Lamedh/Spec.lean`, among them that the abstract
  machine that runs programs gives exactly the outcomes of `eval`
  (`MachineSound`, `MachineComplete`). `runForm_sound` in
  `LamedhTest/Skin.lean` applies that to each top-level form of a program.
  The rest are in `Lamedh/Spec/Rewrite.lean` and are about rewrites of
  `src/optimizer.rs` and the Lisp passes, with the condition each needs.
  Where a rewrite removes an allocation (a `let` frame, a cons), the statement
  gives the store that results; none says the extra cell cannot be observed.
- **Tested** against the Rust reference: the primitives, the surface reader
  and the Skin. `conformance/ports/run-lean.py` runs the 39 conformance cases
  that elaborate to Core; `conformance/ports/run-skin.py` runs the 55 programs
  of `examples/` and the 145 conformance cases from source.
- **Missing**: every program or case on which Lean and Rust differ is a line
  of `conformance/ports/skin-known-divergences.txt` with its issue: the native
  compiler (#1021), sockets (#1024) and threads (#1112), an optional layer. Of the host
  builtins there are `read`, `monotonic-micros`, `file-exists-p`, `read-file`,
  `write-file`, `directory-p`, `directory-files`, `create-directory` and
  `delete-file`: nothing loads a file, renames one, runs a shell or calls the
  operating system in other ways. The text of a failed file operation is Lean's,
  not Rust's.
- **Recursion bound** (#820): a running program may have 50,000 calls pending;
  one more is a `RESOURCE-EXHAUSTED` condition. A call of any function written
  in Lamedh counts, the library's included; a tail call takes the place of its
  caller, and a function of the Skin, native in Rust, costs nothing. A second
  bound of 1,000,000 calls of any kind ends a runaway recursion inside the
  Skin. The runner has the bounds (`Lamedh/Skin/Depth.lean`, where
  `countsAsCall` is the rule), not `eval` or the machine: the theorems are
  about evaluation without a bound. `runToStop_steps` (`LamedhTest/Skin.lean`)
  says that a run is one of the machine until a call finds no room.
- **Differences that no case shows**: case mapping outside ASCII (#1019);
  an error message names `lambda` where Rust
  names the function, and has no "did you mean"; `funcall` of a symbol sees global definitions only; a `vau`
  parameter is never bound dynamically, except the names in a parameter tree, and a `def` of a dynamic name
  inside a form shadows it there. A form is translated when it runs, so a
  `let` outside a call argument does not see a `defdynamic` in the same
  top-level form, and a binding form inside a call argument of older code does
  see a later one (#1020). A name that is a function when a call of it is
  defined, and later becomes a macro, is not an error at that call, which runs
  the macro (#814); an expansion that never ends runs until memory ends. A
  library function or special form written in the Skin is a closure or an
  operative, bare or wrapped, and prints as one: `funcall` is `<wrapped
  <vau>>`, so `(wrap (unwrap funcall))` needs `:read`, and `def` and `defexpr`
  have values, which `funcall` accepts. A fexpr prints as `<vau>`. A program
  that redefines a primitive that the Skin calls, such as `atom` or `not`,
  changes what the Skin does and pays for it. If it puts an operative there,
  that receives the Skin's environment, and with it the means to run without
  paying, so a fuel fence here does not hold a program that sets out to escape
  it (#1080). `see-source`
  gives a `defun` or `defun*` that Rust compiles as a plain `lambda` with its
  body spliced; Rust gives the form its compiler recorded, `(defun* ...)` or a
  `lambda` whose body is one `progn`. Two macros or fexprs made by separate
  forms with equal text are not `equal`. `hash-code` gives other numbers than Rust (equal values still
  hash alike); the whole-array operations are
  slow (`array-add!` on 100,000 elements takes half a minute); `array-fma!` rounds twice on floats; `defun*` and
  `defun-typed` always make an interpreted lambda and do not check its type annotations; a `read-string` or `read-all-positioned` parse error has
  no position. A call with the wrong number of arguments says `lambda:` where
  Rust says the name, or `fexpr:`. An error about a malformed special
  form often has no class where Rust gives `TYPE-ERROR` or `ARITY-ERROR` (#815),
  and its text says `core error: malformed`; `(function nosuch)` has the class
  `UNBOUND-VARIABLE`, where Rust gives none. `(let* ((x 1) (x 2)) ...)` makes two variables, not one.
  A symbol from `gensym` is one whose name starts with the hidden text
  `gensym `, so `implode` can build a symbol `eq` to it. `def`, `boundp` and `defrecord`
  treat it as itself, where Rust goes by its printed name. A form that asks `read` for a line is evaluated again with it:
  an `unwind-protect` cleanup also runs in the abandoned attempt, and many
  lines read in one form take quadratic time. `exit` is refused inside a
  fence, but a program that throws the runner's own tag `$k-exit` still ends
  the run from there. Names of the reference that are unbound here include
  `last-backtrace`, `eval-depth-limit`, `set-eval-depth-limit!`, and what
  introspects the compiler. `describe` calls a typed function a lambda, as
  nothing is compiled, and `current-environment` also lists those helper
  functions of the Skin whose names do not start with `$K`. Redefining a
  function that the Skin calls, such as `concat`, breaks `describe`. `sin`,
  `cos`, `tan`, `exp`, `log` and `expt` with a float exponent call the host's
  C library, as Rust does; Lean cannot reduce them in proofs. A NaN here has
  no sign or payload of its own, so `float-equal` says `t` for NaNs that Rust
  tells apart. Regular expressions are a subset: POSIX and Unicode classes,
  class set operations, the `x` flag, and `\d`, `\w`, `\b` or `(?i)` on a
  character outside ASCII are errors; a compiled regex prints as a record, and
  the message for a bad pattern differs after its first colon. Two compiled
  from one pattern are not `equal`, `{0}` over a group is refused, and
  matching takes about a millisecond a character. Under a fuel budget (#809),
  these counts can differ from Rust: a symbol of more than 32 bytes given to a
  builtin is not charged for its name, unless the price is `T`; reading a
  variable of an environment from `make-environment` costs only the step; a
  call whose operands arm a budget with `kernel-fuel-set!` does not pay for
  its sizes; `defrecord`, `defvariant`, `derive` and `describe` cost a little
  more or less, because native types are missing here; `require`
  costs a few units more; a `defun` costs up to 20 units less than in Rust
  once the program has redefined a function that `defun` uses. A program that
  has redefined a function that the checker (`lib/46-hm-check.lisp`) uses,
  such as `null` or `assoc`, pays for the work of `check-type` and
  `defstruct-typed`. A helper function of the Skin (`$k-...`) that a program
  calls by name costs only the call. Printing an array that contains itself
  does not end, with a budget or without.
- **Slow**: this is a definition that runs, not an implementation. Loading
  the world takes about 2 s, and a program can take some hundred times as
  long as in Rust (`examples/n-queens`: 35 s against 0.5 s, #1022).

## Running a program

    skin/lamedh examples/quicksort/main.lisp
    skin/lamedh examples/wordcount/main.lisp README.md 5

The arguments after the program are its `*ARGV*`. The program has every
capability; the files it reads and the library files it `require`s are
supplied as it asks for them (`docs/core.md`, "Files").

`skin/world.txt` lists what is loaded first: `skin/skin.lisp`, which defines
the surface forms and builtins over Core, then the files of the default Rust
world (`CORE_FILES`) unmodified.

## Build

Toolchain: `lean-toolchain` (with elan installed, `lake` picks it up).

    cd lean
    lake build
    lake env lean --run scripts/Audit.lean theorems.txt
    ../scripts/guard/lean-source-guard.sh .

No dependencies: no Mathlib, no other package (`lakefile.toml` has no
`[[require]]`).

## Layout

- `Lamedh/Core.lean` (and modules under `Lamedh/`): definitions.
- `Lamedh/Spec.lean`, `Lamedh/Spec/`: theorem **statements**, each a
  `def NAME : Prop`. Guarded.
- `LamedhTest/`: `#guard` checks and proofs.
- `theorems.txt`: the required theorems, `<proof> <statement>`. Guarded.
- `scripts/Audit.lean`: the post-build audit. Guarded.
- `Lamedh/KPrim.lean`, `Lamedh/Primitives.lean`: the primitives.
- `Lamedh/ParamTree.lean`: the parameter trees of `vau` (#776), which
  `formTerm` translates to the two-symbol `vau` of Core.
- `Lamedh/Skin/`: the surface reader and the runner of top-level forms.
- `Main.lean`: the `lamedh-core-ref` executable; the only file that may use
  `IO`.

## Rules CI enforces (`.github/workflows/lean.yml`)

Before the build, from the base branch's copy of
`scripts/guard/lean-source-guard.sh`. These words are banned in any Lean
source, comments included: `sorry`, `admit`, `axiom`, `partial`, `unsafe`,
`opaque`, `implemented_by`, `extern`, `native_decide`, `#eval`, `#exit`,
`run_cmd`/`run_elab`/`run_meta`, `initialize`, `macro`, `syntax`, `elab`,
`set_option`, `import Lean`/`Lake`/`Std`. `IO` is banned outside
`Main.lean`, and so are `lakefile.lean` and dependencies.

After the build, from the base branch's copy of `scripts/Audit.lean`:

- no constant in a `Lamedh*` module depends on an axiom other than
  `propext`, `Classical.choice` and `Quot.sound`;
- no such constant is an axiom, opaque or unsafe, except the
  `T.ctorIdx._impl` that Lean generates for every multi-constructor
  inductive `T` (checked to be exactly that shape);
- every proof listed in `theorems.txt` has exactly the type of its statement.

Lean termination is by structural recursion on an explicit fuel argument.
That fuel is the evaluator's totality measure. It is **not** Lamedh's
`with-fuel` step budget (`docs/fuel.md`, #809), which is a counter in the store:
`Term.step` takes a unit from it, `Term.withFuel` is the fence, and exhaustion is
a throw to a cell that no program can name.

A program pays for its own code, not for the Skin's. `Store.payer` says whose
code is translated next: the translation of a program's forms has a `Term.step`
around each, that of a Skin function none. An operative of the Skin that
evaluates its caller's forms says who pays with `$pay-as`, so a new one must do
so too: `($k-eval form ($pay-as 'program e))`. A Skin function must not call a
global that a library redefines, such as `null` or `consp`; it uses `$k-null` and
`$k-consp`.

What a builtin costs beyond its step is in `skin/prices.lisp`, a table from an
operator to one that charges and then runs it. `Store.priced` reads the table
when a program makes a call under a budget, so a call that the Skin makes, and a
call without a budget, cost nothing. A new builtin needs a line there if
`docs/fuel.md` gives it a price; the measures are those of `$size`
(`Lamedh/Primitives.lean`). `$k-aside` runs what a program does not pay for,
such as the library's `defun` and the checker, on a large budget of its own (F10).
Code of a program must never run there. So `$k-aside` and whatever else gives
free work is held in closures, `skin/library.lisp` unbinds the names at the end,
and `$k-checker-uses` lists the functions that turn the free work off when a
program redefines them.

Guarded paths (`scripts/guard/protected-paths.sh`, `.github/CODEOWNERS`)
change only with a maintainer's `guard-change` label: the toolchain, the
package files, the statements, the manifest, the audit.
