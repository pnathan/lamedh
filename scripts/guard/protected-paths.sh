#!/usr/bin/env bash
# Fail a PR that edits a guarded path without the maintainer label (#812 CI).
#
#   scripts/guard/protected-paths.sh <repo-dir> <base-sha> <head-sha>
#   env PR_LABELS: JSON array of the PR's label names
#
# Trusted: CI runs the base branch's copy. Only users with triage access can
# label a PR, so the label is a maintainer's sign-off. Guarded paths are the
# ones that decide what CI checks or what counts as correct: workflows, the
# guards themselves, build/lint configuration, the Lean toolchain, package
# file, theorem statements and manifest, and the specification.
set -euo pipefail
repo=${1:?repo}; base=${2:?base}; head=${3:?head}
label=guard-change
guarded='^(\.github/|scripts/guard/|scripts/gauntlet\.sh$|\.cargo/|\.config/|rustfmt\.toml$|clippy\.toml$|rust-toolchain(\.toml)?$|lean/lean-toolchain$|lean/lakefile\.|lean/lake-manifest\.json$|conformance/ports/run-|tests/test_conformance\.rs$|tests/test_conformance_core\.rs$|conformance/ports/core-known-divergences\.txt$|lean/scripts/|lean/theorems\.txt$|lean/Lamedh/Spec(\.lean$|/)|KERNEL\.md$|docs/core\.md$|AGENTS\.md$|CLAUDE\.md$|CONTRIBUTING\.md$)'
mb=$(git -C "$repo" merge-base "$base" "$head")
hits=$(git -C "$repo" diff --name-only "$mb" "$head" | grep -E "$guarded" || true)
if [ -z "$hits" ]; then echo "protected-paths: no guarded path changed"; exit 0; fi
if python3 -I -c 'import json,os,sys; sys.exit(0 if sys.argv[1] in json.loads(os.environ.get("PR_LABELS") or "[]") else 1)' "$label"; then
  echo "protected-paths: guarded paths changed, '$label' label present:"; echo "$hits"; exit 0
fi
echo "PROTECTED-PATH-FAIL this PR changes guarded paths; a maintainer must review and apply the '$label' label:" >&2
echo "$hits" | sed 's/^/  /' >&2
exit 1
