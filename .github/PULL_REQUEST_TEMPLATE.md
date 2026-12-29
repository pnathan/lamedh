## What and why

<!-- What changed, and the issue it closes (Fixes #N; note: only auto-closes when merged to the default branch). -->

## Verified

<!-- Commands run and results. `scripts/gauntlet.sh` is the merge gate. -->

## Checklist

- [ ] Base branch is right: `main` for patch fixes and defects tied to no release line; the version branch for major/minor work
- [ ] Title is a Conventional Commit that names the issue it addresses: `type(scope): description (#N)`
- [ ] Behavior change has a `CHANGELOG.md` entry under the topmost unreleased heading (breaking changes flagged **Breaking**), or this PR is refactor/test/CI only
- [ ] Tests added or updated
- [ ] `cargo fmt --all` and `cargo clippy --workspace --all-targets --features fuzz -- -D warnings` clean
- [ ] Bot-written or bot-assisted: every such commit has an `Assisted-by: AGENT_NAME:MODEL_VERSION [TOOLS]` trailer, and this PR body says it is AI-assisted and ends with the same trailer block (`Assisted-by`, optional `Claude-Session`)
- [ ] No `Signed-off-by` or `Co-developed-by` from a bot, in commits or in this description; the human submitter has reviewed all of it and signed off
