#!/bin/bash
# Per-workload instruction counts, malloc/free calls and hottest functions for
# one or more Lamedh builds, from a single callgrind run of the one-shot suite.
#
#   ./profile.sh LABEL=/path/to/lamedh [LABEL2=/path2 ...] [-- workload...]
#   OUT=results ./profile.sh lamedh-0.5.0=../../target/release/lamedh
#
# One-shot mode puts (os-sleep* 0) before each workload; callgrind's
# --dump-before='*thread*sleep*' cuts a profile part there, so part k+1 is
# exactly workload k (stdlib load and data setup land in part 1). Instruction
# counts are deterministic, so this is the low-noise complement to run.sh.
# Builds run in parallel (one valgrind each); expect ~25 min per build.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="${OUT:-$HERE/results}"
builds=()
while [ $# -gt 0 ] && [ "$1" != "--" ]; do builds+=("$1"); shift; done
[ "${1:-}" = "--" ] && shift
for b in "${builds[@]}"; do
  label=${b%%=*}; bin=${b#*=}
  d="$OUT/prof/$label"; rm -rf "$d"; mkdir -p "$d"
  (
    cd "$d"
    CONSING_ONESHOT=1 valgrind --tool=callgrind --dump-before='*thread*sleep*' --compress-strings=no \
      --callgrind-out-file=cg.out "$bin" "$HERE/lisp/consing.lisp" "$@" > stdout.txt 2> valgrind.txt
    python3 "$HERE/profile_parse.py" "$label" "$d" > prof.tsv
  ) &
done
wait
cat "$OUT"/prof/*/prof.tsv > "$OUT/prof.tsv"
column -t "$OUT/prof.tsv"
