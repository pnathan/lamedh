# Contributing to Lamedh

Participation is governed by the [Code of Conduct](CODE_OF_CONDUCT.md). Security problems go through [SECURITY.md](SECURITY.md), not the public tracker. Build, test, lint and architecture details live in [`AGENTS.md`](AGENTS.md) (`CLAUDE.md` imports it); this file covers process. Humans and coding agents follow the same rules.

## Build, test and lint

Full commands are in [`AGENTS.md`](AGENTS.md). The short version:

```bash
cargo build                                   # default build (Cranelift JIT)
cargo build --no-default-features             # dependency-light build
cargo test --test NAME                        # one integration test file
cargo test NAME                               # tests matching a name
cargo nextest run                             # faster full run (no doctests; add `cargo test --doc`)
cargo test --release                          # release-mode suite, as CI's DEFAULT job runs it
cargo fmt --all
cargo clippy --workspace --all-targets --features fuzz -- -D warnings
```

A plain debug `cargo test --workspace` is slow (about 17 minutes on 4 cores); prefer `cargo nextest run` or a targeted test while iterating. `scripts/gauntlet.sh` is the authoritative merge gate; long runs belong in the cloud. The commit-msg format is not enforced by a hook; the PR template and review enforce it.

## Filing an issue

1. Search open and closed issues first.
2. Use the issue form. A defect report needs:
   - `lamedh --version` (or the crate version and commit);
   - the build: default, `--no-default-features`, or `wasm32`;
   - the smallest program that reproduces it (`lamedh -s '...'` is ideal);
   - expected versus actual output.
3. One defect per issue.

## Choosing an issue

Labels say who an issue is for:

- **`good first issue`**: work a newcomer can finish in about a day without knowing the evaluator, the JIT or the type checker. The fix stays within one or two files. The issue names the file and line, gives a reproduction (`lamedh -s '…'`), and states acceptance criteria, with no design question left open.
- **`good bot issue`**: work an automated agent can take from start to finish. The change may touch many call sites, but it is mechanical, `cargo test` and the gauntlet can verify its acceptance criteria, and it needs no choice between designs.
- **`rfc`** and **`epic`**: neither of the above. They need a maintainer decision first; do not start them unprompted.
- **`security`**: needs maintainer review, however small. Report new vulnerabilities privately (see [SECURITY.md](SECURITY.md)), never as public issues.

Difficulty labels estimate effort:

| Label | Effort |
|---|---|
| `difficulty: low` | under a day |
| `difficulty: medium` | a few days |
| `difficulty: high` | about a week |
| `difficulty: very-high` | open-ended |

## Which branch a change targets

- **`main` (trunk) carries patch releases only.** A defect that is not tied to a specific release line, and any fix suitable for a patch release, targets `main`.
- **Major and minor work** happens on a version branch named for the version (e.g. `0.6.0`). Its PRs target that branch, never `main`.
- A defect specific to a version branch is filed and fixed against that branch, and its issue says so.

Note: GitHub closes `Fixes #N` issues only when the PR merges into the default branch. For PRs into a version branch, close the issue by hand when the branch ships.

## Pull requests

- **Every PR title names the issue (defect) it addresses**, in the title line: `type(scope): description (#N)`, e.g. `fix(reader): reject unterminated radix literal (#612)`. If no issue exists, file one first. The merge appends the PR's own number, giving the history's `... (#612) (#850)` form. Exempt: Dependabot PRs.
- Titles and commits otherwise use Conventional Commits: `type(scope): description` (`feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `ci`, `chore`, `revert`; `!` for breaking changes).
- Fill in the PR template. Run `cargo fmt --all` and `cargo clippy --workspace --all-targets --features fuzz -- -D warnings` first; `scripts/gauntlet.sh` is the merge gate.
- Add tests with the change.
- Add the `full-ci` label before a version branch merges to trunk.
- Open PRs as drafts until they are ready for review.

### Changelog

Every change that alters observable behavior (Lisp semantics, printer/reader output, builtins and stdlib, CLI flags, the Rust embedding API, feature flags, measurable performance) gets a `CHANGELOG.md` entry **in the same PR**, naming the issue or PR and flagging **Breaking** changes. Refactor-, test- and CI-only changes may skip it.

The entry goes under the topmost heading that is not yet released. If the topmost heading is already dated and released, the first PR after the release opens a new `# vX.Y.Z — unreleased` heading (next patch on `main`; next minor/major on a version branch). A fix on `main` therefore lands under the next patch heading.

## Attribution of AI-assisted work

Project policy follows the Linux kernel's rules for AI coding assistants (`Documentation/process/coding-assistants.rst`). **Code written or materially assisted by a bot must say so.**

- Add an `Assisted-by` trailer to every commit it touched:

  ```
  Assisted-by: AGENT_NAME:MODEL_VERSION [TOOL1] [TOOL2]
  ```

  `AGENT_NAME` is the agent or product, `MODEL_VERSION` the model, and the optional `TOOL` names (brackets mean optional; do not type them) are specialized analysis tools used (for example `clippy`, `cargo-nextest`). Do not list ordinary tools (git, cargo, editors). Example:

  ```
  Assisted-by: Claude:claude-sonnet-5-5 clippy cargo-nextest
  ```

- **Bots never add `Signed-off-by`** and never use `Co-developed-by` for themselves. Only a human can certify the [Developer Certificate of Origin](https://developercertificate.org/). The human submitter reviews every line, adds their own `Signed-off-by`, and is responsible for the contribution, its license (AGPL-3.0-only), and any defects.
- **PR descriptions follow the same rules as commit messages.** The PR body says in one line that the PR is AI-assisted, and ends with the same trailer block: the `Assisted-by` trailer above, plus any optional provenance trailer such as `Claude-Session: <url>`. A bot never puts `Signed-off-by` or `Co-developed-by` for itself in a PR body either. Do not hide it.
- Optional provenance trailers, such as `Claude-Session: <url>`, are allowed in addition, never instead.
