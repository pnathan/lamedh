# Cross-version CLI benchmark

Times the same workload files on several release builds of the CLI, to compare
versions on a noisy machine. Used for `../benchmark-0.5.0.md`.

```sh
# one binary per version, e.g. from worktrees of the tags
for t in v0.4.0 v0.4.1; do git worktree add --detach /tmp/wt-$t $t; \
  (cd /tmp/wt-$t && cargo build --release -p lamedh-cli) && cp /tmp/wt-$t/target/release/lamedh bin/lamedh-$t; done
cargo build --release -p lamedh-cli && cp target/release/lamedh bin/lamedh-v0.5.0
benchmarks/tri-impl/gen.sh
BIN=bin ROOT=. python3 benchmarks/cross-version/drive.py benchmarks/cross-version/workloads.tsv out.json 5
```

Each workload runs once per version to capture output (compared across
versions), then N rounds with the versions in shuffled order; the median wall
time is stored. Re-running with the same output file skips finished workloads.
Subtract the `startup-empty` row to compare work rather than stdlib load.
