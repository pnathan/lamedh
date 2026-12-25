#!/usr/bin/env bash
# Write the Core subset of the conformance corpus (#920, task X1 of #889).
#
#   scripts/emit-core-corpus.sh [out-dir]      (default: target/core-corpus)
#
# For each case of conformance/cases/*.lisp (99-* skipped) whose elaborated
# term is in the Core subset (D5 plus the datum rules; see lib/48-elaborate.lisp,
# CORE-SUBSET-REASON) the directory gets
#
#   STEM.core     the elaborated term, one line, D4 text (what lamedh-core-ref reads)
#   STEM.expect   the case's EXPECT
#   MANIFEST      one line per subset case: ID TAB STEM
#   EXCLUDED      one line per other case: ID TAB reason
#
# It prints (SUBSET . TOTAL), the case counts.  STEM is the case id with "/" written "__".  Set LAMEDH to a built binary to
# skip the cargo build.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-target/core-corpus}
bin=${LAMEDH:-}
if [ -z "$bin" ]; then
  cargo build --release -q -p lamedh-cli
  bin=target/release/lamedh
fi
mkdir -p "$out"
find "$out" -maxdepth 1 -type f \( -name '*.core' -o -name '*.expect' -o -name MANIFEST -o -name EXCLUDED \) -delete
"$bin" --library elaborate -s "(core-corpus-emit \"conformance/cases\" \"$out\")"
