# AGENTS.md

This file provides guidance to Codex and other coding agents when working with this repository. This is the canonical file (the name Codex reads); `CLAUDE.md` only imports it with `@AGENTS.md`, so Claude Code reads the same text. Edit `AGENTS.md`, never `CLAUDE.md`. Process rules (issues, target branch, PRs, changelog, attribution) are in `CONTRIBUTING.md`; agents must follow them too. Conduct: `CODE_OF_CONDUCT.md`. Security reports: `SECURITY.md`.

## Attribution (mandatory for agents)

Following the Linux kernel's AI-assistant rules: every commit you write or materially assist carries `Assisted-by: AGENT_NAME:MODEL_VERSION [TOOL1] [TOOL2]` (e.g. `Assisted-by: Codex:gpt-5 clippy`; list only specialized analysis tools, not git/cargo/editors). **Never add `Signed-off-by` or `Co-developed-by` for yourself**; only a human certifies the DCO. State in the PR body that it is AI-assisted, and end the body with the same `Assisted-by` trailer (and optional provenance trailers) as your commits; the PR description follows the commit-message attribution rules in full. The PR title names the issue it addresses: `type(scope): description (#N)`. Details: `CONTRIBUTING.md`.

## Choosing work

Agents take issues labeled `good bot issue` (mechanical, verifiable by `cargo test` and the gauntlet, no design choice). Do not start `rfc`, `epic` or `security` issues without a maintainer's say-so; `good first issue` is reserved for newcomers. See `CONTRIBUTING.md`.

## Branch targeting

`main` carries patch releases only. Defects not tied to a specific release line, and patch-suitable fixes, target `main`. Major/minor work targets its version branch. See `CONTRIBUTING.md`.

## Project Overview

**Lamedh** (ל, "Lamed") is an embeddable Lisp 1.5 interpreter written in Rust. It provides a reusable interpreter library, a command-line REPL/script runner, an embedded standard library, and modern extensions such as lexical closures, macros, fexprs, Kernel-style `vau` operatives, dynamic variables, sandbox capabilities, arrays, hash tables, records, variants, protocols, modules, conditions and restarts, a Hindley-Milner type checker (native in `src/jit/`, portable in `lib/46-hm-check.lisp`), a typed compiler (typed Rust closures, or Cranelift machine code under the default `jit` feature), and libraries for ports, codecs, networking (TCP/UDP/HTTP/TLS), regex and the OS. `KERNEL.md` specifies the language for every host; the Rust code is the reference host, and `sbcl/`, `lamedh-asm/` and `wasm/` are the others.

## Workspace Layout

This repository is a Cargo workspace with two primary crates:

- **`lamedh`** (repo root, `src/`): the reusable interpreter library. It owns parsing, evaluation, environments, printing, optimization, the typed JIT support, sandbox capability checks, and stdlib embedding.
- **`lamedh-cli`** (`cli/`): the CLI/REPL driver binary, named `lamedh`. It owns argument parsing, terminal line editing, capability flags, script mode, `-i` loading, and `-s` expression execution.

`default-members = [".", "cli"]`, so plain `cargo build`, `cargo test`, and `cargo run` from the repo root operate on both crates, and `cargo run` launches the `lamedh` binary. Benchmark comparison crates under `benchmarks/*/rust` are excluded from the workspace and are built directly by `benchmarks/run_benchmarks.sh`.

Outside the workspace:

- `wasm/`: the library built for `wasm32-unknown-unknown` (no `jit`, no `concurrency`); see `docs/wasm.md`. Excluded from the workspace.
- `sbcl/`: a standalone Common Lisp implementation (its own reader, evaluator and kernel) that loads copies of `lib/*.lisp` unmodified; CI is `sbcl.yml`.
- `lamedh-asm/`: a freestanding x86-64 compiler in NASM (no Rust, no libc); CI is `lamedh-asm.yml`.
- `conformance/`: the implementation-neutral case corpus for `KERNEL.md` (`cases/*.lisp`; `99-*` are disputed) and one runner per non-Rust host under `conformance/ports/` with its known-divergence list. `tests/test_conformance.rs` runs it on the Rust host. Changing a case needs the `conformance-change` label (see Guarded paths).
- `lean/`: the Lean 4 model of the Core semantics (#812); rules in `lean/README.md`.
- `examples/`: self-checking Lisp programs, one directory each with a `main.lisp` that `tests/test_examples.rs` runs (one test per row of its manifest), plus Rust embedding examples.

## Build, Test, and Run Commands

- **Build**: `cargo build`
- **Build without the default Cranelift JIT backend**: `cargo build --no-default-features`
- **Run REPL**: `cargo run`
- **Run REPL in sandbox mode** (all capabilities off): `cargo run -- --sandbox`
- **Run REPL in sandbox mode with specific capabilities**: `cargo run -- --sandbox --capability READ-FS --capability SHELL`
- **Load file(s) or directories before REPL/batch execution**: `cargo run -- -i <file-or-dir>` (repeatable)
- **Execute s-expression(s)**: `cargo run -- -s "<expression>"`
- **Run script with arguments**: `cargo run -- path/to/script.lisp arg1 arg2`
- **Run all tests**: `cargo test`
- **Run a specific test**: `cargo test <test_name>`
- **Faster local test runs**: `cargo nextest run` (optional; process-per-test with full cross-binary parallelism, faster than `cargo test`; `.config/nextest.toml` tunes it). It does **not** run doctests — add `cargo test --doc` when those matter.
- **Ship gate (authoritative)**: `scripts/gauntlet.sh [verdict-file]` — release, default + `--no-default-features` + `--features fuzz` + clippy; a ship needs `DEFAULT-GREEN`/`NDF-GREEN`/`FUZZ-GREEN`/`CLIPPY-GREEN` in the verdict file. This, not a bare `cargo test`, is the merge gate.
- **Lint**: `cargo clippy --workspace --all-targets --features fuzz -- -D warnings` (warnings are errors, matching CI and the gauntlet; `--features fuzz` so the fuzz battery in `tests/brutal_correctness.rs` is linted too, since that file compiles under no other gate)
- **Format**: `cargo fmt --all`
- **Warnings are errors everywhere**: `.cargo/config.toml` sets `-D warnings` for every build, so a plain `cargo build`/`test`/`check` fails on any warning, in every feature and target combination (including `--no-default-features` and `wasm32`). An explicit `RUSTFLAGS` in the environment replaces it.
- **Benchmarks**: `cd benchmarks && ./run_benchmarks.sh`

Run `cargo fmt --all` and `cargo clippy --workspace --all-targets --features fuzz -- -D warnings` before every commit; clippy warnings are errors — CI and the gauntlet both enforce `-D warnings`.

## CI (GitHub Actions)

CI runs on PRs into `main` and into version branches (`[0-9]+.[0-9]+.[0-9]+`, e.g. `0.5.0`), and on pushes to both.

- **PR runs use `pull_request_target`.** GitHub runs the workflow file from the base side, never a PR's edited copy, so a workflow change takes effect only once merged (a PR cannot test its own workflow edits; run the workflow on its branch by hand). Runs need no approval. The PR's code is checked out by head SHA and is untrusted: in `rust.yml`, `sbcl.yml` and `lamedh-asm.yml`, never reference a secret, never widen `permissions` beyond `contents: read`, keep `persist-credentials: false` on every checkout (PR-head checkouts also set `allow-unsafe-pr-checkout: true`, which `actions/checkout` requires for fork code under this event and which is sound only while these rules hold), and never let a PR run save a cache (`save-if`). Release-tag runs restore no cache.

- **Fast set, every PR** (`rust.yml`): `LINT` (fmt + clippy), `wasm32`, and `DEFAULT` (release test suite). `sbcl.yml` and `lamedh-asm.yml` run only when their paths (or `lib/`, `conformance/`) change.
- **On demand, PRs only** (`rust.yml`): `NDF` (`--no-default-features`) and `FUZZ` (the `brutal_correctness` battery). Trigger by adding the **`full-ci`** label to the PR, or by running the CI workflow manually (Actions tab → CI → Run workflow, or `gh workflow run CI --ref <branch>`), which runs every job.
- **Always full:** pushes to `main` / version branches and release tags (`release.yml` gates on the whole workflow).
- Run the full gauntlet (`full-ci`) on a PR before a version branch merges to trunk.

## Architecture

### Core Rust Modules (`src/`)

1. **`reader.rs`**: `nom`-based parser for s-expressions.
   - Parses atoms, strings, integers, floats, lists, dotted pairs, quote, quasiquote, unquote, characters, comments, radix literals, and shebang lines.
   - Symbols are interned and case-normalized to uppercase.
   - Parse errors include 1-based line/column positions; incremental reader helpers are used by the REPL and file loading.

2. **`evaluator/` and `evaluator.rs`**: evaluation engine.
   - Implements special forms, application, macros, fexprs, `vau`, quasiquote, dynamic variables, non-local control flow, conditions, builtins, tail-call mechanics, and optional compilation bridges.
   - Keep special forms and builtins small and prefer Lisp-layer definitions when practical.

3. **`environment.rs`**: environment and symbol table.
   - Provides lexical parent chains, symbol interning, property lists, dynamic/special bindings, feature/capability flags, and builtin registration.
   - Use `Environment::with_stdlib()` for normal interpreter startup; use `new_with_builtins()` only when tests need a minimal kernel.
   - `with_stdlib()`/`with_prelude()` serve a deep-copy fork (`fork_world`) of a per-thread prototype — first call on a thread pays the real load, later calls cost milliseconds, and every returned environment is a fully isolated world. `with_stdlib_fresh()`/`with_prelude_fresh()` bypass the cache for one-environment processes.

4. **`printer.rs`**: readable output formatting for `LispVal` values.

5. **`optimizer.rs`** and **`lib/11-optimizer-vau.lisp`**: source-level optimization support.
   - Rust exposes kernel hooks; Lisp implements most Lisp-to-Lisp optimization passes.

6. **`jit/` and `jit.rs`**: the native type checker and the typed compiler.
   - Pipeline: `elaboration.rs` lowers a body to the typed Core and type-checks it in one pass (bidirectional, over `infer.rs`'s HM substrate and `types.rs`'s vocabulary); it has a permissive *checking* mode (`see-type`/`check-type` verdicts, polymorphism, lists) and a strict *codegen* mode (the compileable sub-lattice `int64 | float64 | bool | char | (array T) | struct`). `registry.rs` holds function cells and the struct/variant/declared-scheme/protocol tables. `runtime.rs` runs the Core as typed Rust closures (tier 2); `native.rs` lowers it through Cranelift (tier 3, `jit` feature), with `bounds.rs` (bounds-check hoisting), `closed.rs` (closed-form accumulator loops), `sealed.rs` (sealed kernels, `parallel` feature), `host.rs` (typed host intrinsics) and `entry.rs` (raw native entry points for hosts).
   - Every `defun` attempts typed compilation at definition time through `$defun-auto-compile` (`lib/00-core.lisp`); failure leaves it on the tree-walker (tier 1) silently. `see-type`, `explain-compile`, `signature`, `compiled-p` and `why-not-typed` report what happened. `(declare (no-compile))`/`declaim` opt out; while a fuel budget is armed, `jit-optimize` and `defun-typed` refuse to compile and compiled `defun` membranes take their interpreted edition (#284).
   - The default workspace build enables the `jit` feature, which pulls in Cranelift. Use `--no-default-features` for the dependency-light typed checker / closure-interpreter path.

7. **`evaluator/`**: special forms (`special_forms.rs`), application (`apply.rs`), the definition-time compile IR (`compile.rs`), native twins of hot stdlib leaves (`intrinsics.rs`), and builtin families: `builtins_ports.rs` (ports), `builtins_net.rs` (DNS/TCP/UDP), `builtins_tls.rs` (`net-tls`), `builtins_os.rs`, `builtins_regex.rs`, `builtins_concurrency.rs`/`builtins_parallel.rs`. Host-facing builtins are thin capability-checked wrappers; the protocol logic (HTTP framing, JSON, URL, MIME, Base64) is Lisp in `lib/`.

8. **Tooling modules**: `check.rs` (`--check`, static checking without execution), `fmt.rs` (`--fmt`/`--fmt-check`), `test_runner.rs` (`--test`), `teaching_errors.rs` (did-you-mean and Common-Lisp-ism hints), `boot.rs` (stdlib boot cost, library-of-origin lookup for unbound names), `convert.rs` (Rust/Lisp conversion traits for embedders), `stack.rs` (wasm32 stack headroom). `cli/src/mcp.rs` is the `--mcp` server.

### Data Model (`src/lib.rs`)

`LispVal` is the central runtime value type. It includes symbols, numbers, floats, strings, chars, cons cells, nil, builtins, lambdas, fexprs, macros, hash tables, arrays, structs/extensions, first-class errors, and typed/JIT-related values. `Environment` values are shared handles around lexical/dynamic scopes and the global symbol table.

The tree-walking evaluator uses large Rust stack frames for non-tail calls. Entry points that run user Lisp should use `lamedh::with_large_stack`, which spawns a 512 MiB stack thread; the CLI and test harness already do this.

## CLI Behavior

`cli/src/main.rs` starts with `Environment::with_core_fresh()` (one environment per process, so the per-thread prototype cache would only add overhead; identical result), enables all capabilities by default (use `--sandbox` for none), grants any additional `--capability/-c` flags, binds script arguments as `*ARGV*`, loads each `-i` path, then chooses script mode, `-s` batch mode, or the REPL.

Important CLI semantics:

- Startup world: the core (`Environment::with_core_fresh()`, `CORE_FILES` in `src/lib.rs`: Prelude + hm-check + condensation + modules + variants + types + protocols) by default; `--prelude`, `--naked` (builtins only), `--library NAME` (repeatable; `all` = `with_stdlib_fresh()`). Libraries never autoload (Paul's decision); an unbound name from an unloaded library names it in the error (`boot::defining_library`). `--test` also loads `testing`. `--mcp` keeps the full stdlib.
- `-i` accepts files or directories; directories load sorted `*.lisp` files.
- Batch modes (`script.lisp` or `-s`) exit non-zero on `-i` load failures.
- REPL mode reports `-i` load failures and continues.
- Script mode supports a leading shebang line and exposes remaining args as `*ARGV*`.
- `(exit n)` sets the process exit code.
- Tooling modes: `--check FILE...` (static check, exit 0/1/2), `--fmt`/`--fmt-check FILE...`, `--test PATH...` (`deftest` runner), `--error-format sexpr` for machine-readable findings, `--mcp` (sandboxed MCP server over stdio), `--fuel N` (per-unit step budget; disables the native JIT for that unit), `--max-depth N` (interpreted recursion ceiling, default 10000).
- Incomplete REPL input gets a continuation prompt; Ctrl-C cancels the current input; Ctrl-D exits.
- Top-level integer overflow transitions print a warning and set the `OVERFLOW` flag.

## Sandboxing and Capabilities

The CLI enables all capabilities by default (use `--sandbox` for a locked-down session).  The library API keeps them off by default; enable them explicitly in host code with `env.enable_feature(...)`:

- `READ-FS`: read-only filesystem operations.
- `CREATE-FS`: filesystem mutations.
- `TEMP-FS`: temporary file/directory creation.
- `SHELL`: shell helpers from `lib/07-shell.lisp` and related builtins.
- `IO`: stdin-consuming read operations.
- `NET-DNS`, `NET-CONNECT`, `NET-LISTEN`: name resolution, outbound and inbound sockets (`net`, `tcp`, `udp`, `tls`, `http`). A Rust-only policy hook can scope a granted networking capability to hosts and ports.
- `OS-ENV`, `OS-ENV-WRITE`, `OS-PROCESS`, `OS-SIGNAL`: environment variables, process spawning, signals (`os`).

`lamedh --help` lists the capability names the CLI accepts.

Keep new host-facing side effects capability-gated.

## Standard Library (`lib/`)

The embedded standard library is loaded by `Environment::with_stdlib()` from the compile-time `STDLIB_SOURCES` list in `src/lib.rs`; `CORE_FILES` is the subset in the default world and `OPTIONAL_MODULES` maps library names to files for `require`/`--library`. Since the rows port (#297 step 0), `20-condensation.lisp` is embedded like the rest (`21-interfaces.lisp` was removed in 0.3 — protocols are the one dispatch system).

Notable modules:

- `00-core.lisp`: `defun`, `defun*`, `prog2`, `cset`, `csetq`.
- `01-list.lisp`, `02-cxr.lisp`, `04-predicates.lisp`, `05-math.lisp`: core list, CXR, predicate, and math helpers.
- `03-meta.lisp`: `documentation`. `06-require.lisp`: `require`/`provide`, the load-once library discipline.
- `07-shell.lisp`: shell convenience layer; requires `SHELL` capability.
- `08-vau.lisp`: Kernel-style derived forms.
- `09-lisp15.lisp`: Lisp 1.5 appendix compatibility.
- `10-testing.lisp`: Lisp xUnit helpers.
- `11-optimizer-vau.lisp`: source optimizer passes.
- `12-control.lisp` through `18-format.lisp`: control, functional, strings, sets/hash, conditions, arrays, and format helpers.
- `19-call-graph.lisp`: call graph analysis.
- `20-condensation.lisp`: condensation layer — **`defrecord`**, THE record definition form (0.3): `(defrecord Name (field type)... [(:invariant ...)] [(:derive equality|printer|lens ...)])` defines a branded, checker-denotable, nominal, row-subsumable type over one runtime representation (StructObj), tier-dispatched (all-native fields compile via the internal `defstruct-typed` machinery; anything else gets dynamic constructor/accessors with lockstep-declared branded schemes). Generates `make-Name`, `Name-p`, `Name-field`, `validate-Name`; values are read generically with `record-ref` and updated with `record-with`; every record flows through row-polymorphic functions naming a subset of its fields. Also the `derive` form and the sexpr change plane (`edit!`, `condense-trace`). `defconcept` and untyped `defstruct` were removed in 0.3 (see CHANGELOG.md); `defstruct-typed` survives only as internal machinery.
- `21-cl-compat.lisp`: Common Lisp compatibility forms such as `setf`, `push`, `pop`, `incf`, `decf`, `subseq`, and `elt`.
- `22-guard.lisp`: guard fences — `with-fuel`, `with-capabilities`, `sandboxed`, capability manifests (`capabilities-needed`).
- `23-match.lisp`: structural pattern language — `pat-match`, `match`, `destructuring-bind`, `sgrep`/`sgrep-file`, `rewrite`.
- `24-rules.lisp`: the rulebook optimizer — `defrule`/`list-rules`/`apply-rules` feeding `optimize-form`.
- `25-variants.lisp` through `28-types.lisp`: sums (`defvariant`/`variant-case`, Option/Result), instrumentation (`trace`/`time`/`step-count`), modules (`defmodule`), and the declared type table.
- `29-protocols.lisp`: THE dispatch system — typed protocols (`defprotocol`/`definstance`, dispatch-position aware, fn-first HOFs like `map`) plus conformance (`implements!`/`implements-p`).
- `30-text.lisp` through `45-hashtable.lisp`: the I/O and systems libraries, each a module required by name: `text` (UTF-8), `ports` (one byte-port abstraction over files, in-memory buffers, sockets and standard streams), `base64`, `hex`, `url`, `json`, `mime`, `net` (addresses, DNS), `tcp`, `udp`, `http` (HTTP/1.1 client and serial keep-alive server, pure Lisp over `tcp`/`ports`), `os`, `os-linux`, `tls` (real only with the `net-tls` feature; otherwise every call signals `:tls-unavailable`), `regex` (RE2 semantics), `hashtable` (a hash table written in pure Lamedh over KERNEL.md primitives, for hosts without a native one). Manual chapters 11-14 document them; `examples/http-server` is a complete server.
- `46-hm-check.lisp`: the **portable Hindley-Milner checker** (#451) — the checking half of `src/jit/{infer,types,elaboration,registry}.rs` ported to Lamedh so every host runs the same checking logic instead of reimplementing it natively, plus (section 7b) the typing half of the codegen mode — the compileable-type gate — that `47-typed-island.lisp` builds on. Owns the type vocabulary, unification (row polymorphism, nominal-into-row subsumption, variant absorption), generalize/instantiate, the declaration registry, and a bidirectional elaborator over real Lamedh surface syntax. Entry points: `hm-see-type`, `hm-verdict`, `hm-check-lambda`, `hm-check-expr`, `hm-audit`. Verdicts are recomputed, never cached: a verdict is derived from the whole world (callee bodies, declared axioms, the registries) and not every definition path can be hooked, so a cache would go stale and report a confident wrong answer. **Loads early** (right after `21-cl-compat.lisp`, before `20-condensation.lisp` — `STDLIB_SOURCES`' order is explicit, not numeric) because it wraps `declare-type!`/`record-declare`/`variant-declare`/`declare-instance!`/`declare-protocol-dispatch!` so `defrecord`, `defvariant`, `definstance` and `28-types.lisp` feed the portable registry from their existing call sites. `defun`'s `$defun-auto-compile` calls its `$hm-on-defun` hook on every definition; `condense-verdict` (in `20-condensation.lisp`) is the seam that makes the whole condensation honesty machinery run off the native checker here and off this one on a host without one.
- `47-typed-island.lisp`: the **typed-island front end** (`docs/typed-island-frontend.md`), built on `46-hm-check.lisp`'s codegen-mode gate (section 7b: the portable `checking: false` elaborator plus `Infer::resolve`; section 10: `hm-compile-verdict`, `hm-compile-group`). `typed-island` takes a list of names and returns a manifest — the largest group that compiles together under the gate, every member with a monomorphic signature over the compileable lattice and a frozen (macro-expanded) body, closed under calls, with every rejection carrying the kernel's own blocker wording. `island-optimize` re-gates optimized bodies and reports type-changing optimizations instead of taking them; `island-forms` is the manifest as `declare-typed` + `defun-typed` forms; `island-install!` hands it to the host kernel and reads `see-type` back (`AGREE`/`DISAGREE`/`KERNEL-REJECTED` per member); guarded by default (a non-fitting call falls back to the dynamic closure), `'strict` binds the kernel's entry as `defun-typed` does. Author annotations (`defun-typed`, typed `defun*`) enter the group as pins. Loads last among the libraries (it needs `optimize-form` and the module system).
- `48-elaborate.lisp`: the `elaborate` library (#889): `elaborate` rewrites surface Lamedh into Lamedh Core terms (`docs/core.md`), `core-eval` evaluates them, and `core-subset-p`/`core-corpus-emit` select and emit the conformance cases Core covers. Manual chapter 15.
- `97-doc-renderer.lisp`, `98-help-system.lisp`, `99-help-data.lisp`: REPL help/documentation.

`defun*` is the recommended definition form when you want HM inference with annotations (`(defun* f ((x int64)) ...)`); it falls back silently to a plain lambda when types are ambiguous, and `why-not-typed` reports why. Plain `defun` also attempts typed compilation (see the `jit/` entry under Core Rust Modules); use `(declare (no-compile))` or `declaim` to keep a function on the interpreter.

## Optimization Philosophy

Prefer the Lisp layer; keep the Rust kernel small. If an optimization can be expressed as a Lisp-to-Lisp transform, implement it as an optimizer pass in `lib/11-optimizer-vau.lisp` rather than growing the Rust evaluator.

Kernel/Rust changes are appropriate for hot-path evaluation mechanics that have no Lisp-layer expression, such as argument collection, environment-frame allocation, value representation, stack behavior, or native-code backend integration.

## Release Process

- **Trunk (`main`) carries patch versions only.** Patch releases (`x.y.Z`) are cut from trunk.
- **Major/minor work happens on a version branch** named for the version (e.g. `0.5.0`). PRs for that work target the version branch, never trunk.
- **PR flow:** when a PR is ready it gets an Opus review, then auto-merges into the version branch.
- **Branch readiness:** before the version branch merges to trunk, evaluate its readiness and reliability (`scripts/gauntlet.sh` green: `DEFAULT`/`NDF`/`FUZZ`/`CLIPPY`-GREEN, plus a `CHANGELOG.md` entry check for every commit since the previous tag).
- Always push branches. Commits carry the `Assisted-by` trailer when a bot wrote or assisted them (see Attribution above); bots never add `Signed-off-by`. PR bodies say when the PR is AI-assisted and carry the same trailers as the commits.
- Long runs (gauntlet, full test suite, benchmarks) go to the cloud, not a local machine.

## Changelog Requirement

Every change that alters observable behavior goes in `CHANGELOG.md`, in the same PR that makes the change. This covers Lisp semantics, printer or reader output, builtins and stdlib forms, CLI flags, the Rust embedding API, feature flags, and performance characteristics that users can measure. Add the entry under the topmost unreleased version heading (if the topmost heading is already released, open a new `# vX.Y.Z — unreleased` heading first), name the issue or PR number, and flag anything breaking for Lisp programs or Rust embedders as **Breaking**. Pure refactors, test-only changes, and CI changes may skip it. A release is cut from the diff against the previous tag: before tagging, check every commit since that tag has an entry or a stated reason to skip.

## Commit Messages

Use Conventional Commits: `type(scope): description`, with types such as `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `ci`, `chore`, `revert`, and `!` after the type or scope for breaking changes (`feat(math)!: ...`). No commit-msg hook exists in the repo; the PR template checklist and review enforce the format. Every PR title must end with the issue it addresses, `type(scope): description (#N)`; if no issue exists, file one first (Dependabot PRs are exempt). Reference the issue in the body too.

## Testing Guidance

Tests live in `tests/` and module-level `#[cfg(test)]` blocks. Integration coverage includes arithmetic, lists, control flow, functions, fexprs/vau, dynamic variables, conditions, sandboxing, optimizer/compile bridge behavior, typed JIT behavior, and Lisp stdlib suites.

When changing behavior:

- Add focused Rust integration tests under `tests/` for host-visible semantics.
- Add Lisp tests when the behavior belongs to the Lisp layer or stdlib.
- Documentation examples are tests: every ```` ```lisp ```` block in `README.md`, `lamedh-manual.md`, `docs/*.md` and `docs/manual/*.md` runs in `tests/test_doc_examples.rs` and is compared with its `; =>` annotations. Directives: `; doc-test: skip`, `; doc-test: require NAME`, `; doc-test: no-fuel`, `; doc-test: native` (needs the `jit` build). A shell transcript (`$ lamedh ...`) is not run; check it by hand.
- A new `examples/<name>/main.lisp` needs a row in `tests/test_examples.rs`; the program must check itself and signal an error on failure.
- Use `cargo test <name>` for tight iteration, then run `cargo test` before finishing.
- Run `cargo fmt --all` before committing.
- Run `cargo clippy --workspace --all-targets --features fuzz -- -D warnings`; warnings are errors. Note any environment-only failures.

## Coding Conventions

- Rust edition is 2024.
- Do not wrap imports in `try`/`catch`-style blocks.
- Keep CLI concerns in `cli/`; keep interpreter logic in the library crate.
- Keep host side effects sandboxed behind explicit capability checks.
- Preserve Lisp 1.5 compatibility unless a modern extension is clearly documented.
- Prefer adding stdlib functionality in Lisp over adding Rust builtins unless performance, host integration, or representation access requires Rust.
- Keep benchmark comparison crates excluded from the workspace.

## Guarded paths and the Lean tree

`.github/workflows/guards.yml` and `lean.yml` run the **base branch's** copy of `scripts/guard/` on every PR. A PR fails if it edits a guarded path (listed in `scripts/guard/protected-paths.sh` and `.github/CODEOWNERS`: workflows, the guards, build/lint config, `KERNEL.md`, `docs/core.md`, the Lean toolchain/package/statements/manifest/audit, these instruction files) without a maintainer's `guard-change` label. It also fails if it changes or removes an existing conformance case, moves one into or out of `99-*`, or adds a known-divergence entry, unless a maintainer applies the `conformance-change` label. Agents never ask for these labels to be applied, and never work around a guard. A guard that blocks a fix is reported in the PR body. Lean rules are in `lean/README.md`. In short: no `sorry`/`axiom`/`partial`/`unsafe`/`native_decide`/`#eval`/macros/`import Lean`, no dependencies, and theorem statements live in `lean/Lamedh/Spec*`, which agents do not edit. Fuel (`with-fuel`, `kernel-fuel-*`) has no settled semantics (#809): do not file or fix defects about it.
