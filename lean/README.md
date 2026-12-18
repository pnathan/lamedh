# lean/ — Lamedh Core in Lean 4 (#812)

The Core semantics (#811) as an executable, fuel-indexed Lean 4 definition,
and theorems about it. Status: scaffold only.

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
- `Main.lean` (later): the `lamedh-core-ref` executable; the only file that
  may use `IO`.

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
`with-fuel` step budget, which has no settled semantics yet (see #809).

Guarded paths (`scripts/guard/protected-paths.sh`, `.github/CODEOWNERS`)
change only with a maintainer's `guard-change` label: the toolchain, the
package files, the statements, the manifest, the audit.
