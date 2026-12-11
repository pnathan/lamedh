#!/bin/bash
# Consing / tree-structure benchmark driver. See README.md for the method.
#
#   ./run.sh                     all workloads, all implementations, 5 rounds
#   ./run.sh deriv bst-insert    only some workloads
#   ROUNDS=9 ./run.sh            more interleaved rounds
#   OLD=/path/to/old/lamedh OLD_LABEL=lamedh-0.4.1 ./run.sh   add a baseline build
#   NEW=/path/to/lamedh NEW_LABEL=lamedh-0.5.0 ./run.sh       (default: target/release/lamedh)
#   OUT=results-x ./run.sh       write somewhere else
#
# Phases: (1) one-shot correctness, every implementation must print the same
# checksum per workload; (2) ROUNDS rounds, each running every implementation
# once over the whole suite in a freshly shuffled order (interleaving spreads
# the cloud box's drift over all columns; summarize.py takes medians);
# (3) peak RSS of a live 10^6-cell list per implementation.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
OUT="${OUT:-$HERE/results}"
ROUNDS=${ROUNDS:-5}
NEW=${NEW:-$ROOT/target/release/lamedh}
NEW_LABEL=${NEW_LABEL:-lamedh}
OLD=${OLD:-}
OLD_LABEL=${OLD_LABEL:-lamedh-old}
GEN="$OUT/gen"

mkdir -p "$OUT" "$GEN" "$OUT/check"
[ -x "$NEW" ] || (cd "$ROOT" && cargo build --release -q -p lamedh-cli)
(cd "$HERE/rust" && cargo build --release -q)
"$HERE/sbcl/gen.sh" > "$GEN/consing-sbcl.lisp"

LISP="$HERE/lisp/consing.lisp"
declare -A CMD
IMPLS=("$NEW_LABEL")
CMD[$NEW_LABEL]="$NEW $LISP"
if [ -n "$OLD" ]; then IMPLS+=("$OLD_LABEL"); CMD[$OLD_LABEL]="$OLD $LISP"; fi
if command -v sbcl >/dev/null; then
  IMPLS+=(sbcl); CMD[sbcl]="sbcl --control-stack-size 500MB --script $GEN/consing-sbcl.lisp"
fi
if command -v scheme >/dev/null; then
  IMPLS+=(chez); CMD[chez]="scheme --script $HERE/chez/consing.ss"
fi
IMPLS+=(rust); CMD[rust]="$HERE/rust/target/release/consing_bench"

{
  echo "date:    $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "commit:  $(git -C "$ROOT" rev-parse HEAD)"
  echo "cpu:     $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ //')"
  echo "nproc:   $(nproc)"
  echo "rustc:   $(rustc --version)"
  echo "new:     $NEW_LABEL = $NEW ($("$NEW" --version 2>&1 | head -1))"
  [ -n "$OLD" ] && echo "old:     $OLD_LABEL = $OLD ($("$OLD" --version 2>&1 | head -1))"
  command -v sbcl >/dev/null && echo "sbcl:    $(sbcl --version)"
  command -v scheme >/dev/null && echo "chez:    $(scheme --version 2>&1)"
  echo "rounds:  $ROUNDS"
} > "$OUT/machine.txt"
cat "$OUT/machine.txt"

# ---- (1) correctness ---------------------------------------------------------
echo "== checksums"
for impl in "${IMPLS[@]}"; do
  CONSING_ONESHOT=1 ${CMD[$impl]} "$@" 2>/dev/null | awk '/^RESULT/ && !/@/ {print $2, $6}' > "$OUT/check/$impl.txt"
done
ref="$OUT/check/$NEW_LABEL.txt"
bad=0
for impl in "${IMPLS[@]}"; do
  # Peers lack the Lamedh-only rows (lht-*, build-1m); compare the rows they have.
  if ! join <(sort "$ref") <(sort "$OUT/check/$impl.txt") | awk '$2 != $3 {print; e=1} END {exit e}'; then
    echo "CHECKSUM MISMATCH: $impl"; bad=1
  fi
done
[ $bad = 0 ] && echo "all implementations agree"

# ---- (2) interleaved timing -----------------------------------------------------
echo "== timing ($ROUNDS rounds)"
RAW="$OUT/raw.tsv"
: > "$RAW"
for r in $(seq 1 "$ROUNDS"); do
  for impl in $(printf '%s\n' "${IMPLS[@]}" | shuf); do
    echo "round $r: $impl"
    ${CMD[$impl]} "$@" 2>/dev/null | awk '/^RESULT/' | while read -r _ name blk ops ns chk; do
      col=$impl
      case $name in *@vec) col=rust-vec; name=${name%@vec} ;; esac
      printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$col" "$r" "$name" "$blk" "$ops" "$ns" "$chk"
    done >> "$RAW"
  done
done

# ---- (3) peak RSS of a live 10^6-element list --------------------------------------
echo "== memory"
MEM="$OUT/mem.tsv"
: > "$MEM"
for n in 0 1000000; do
  cat > "$GEN/mem.lisp" <<LISP
(defun build (n acc) (if (= n 0) acc (build (- n 1) (cons n acc))))
(def big (build $n nil))
(print (length big))
LISP
  cat > "$GEN/mem-sbcl.lisp" <<LISP
(defun build (n acc) (if (= n 0) acc (build (- n 1) (cons n acc))))
(sb-ext:gc :full t)
(defparameter *b0* (sb-ext:get-bytes-consed))
(defparameter *big* (build $n nil))
(format t "~%BYTES ~d~%" (- (sb-ext:get-bytes-consed) *b0*))
(print (length *big*))
LISP
  cat > "$GEN/mem.ss" <<LISP
(define (build n acc) (if (= n 0) acc (build (- n 1) (cons n acc))))
(define b0 (bytes-allocated))
(define big (build $n '()))
(display "BYTES ") (display (- (bytes-allocated) b0)) (newline)
(display (length big))
LISP
  for impl in "${IMPLS[@]}"; do
    case $impl in
      sbcl) c="sbcl --script $GEN/mem-sbcl.lisp" ;;
      chez) c="scheme --script $GEN/mem.ss" ;;
      rust) c="env CONSING_MEM=$n $HERE/rust/target/release/consing_bench" ;;
      *)    c="${CMD[$impl]%% *} $GEN/mem.lisp" ;;
    esac
    # GC'd peers report bytes allocated in-process (their RSS is a preallocated
    # heap); the refcounted ones report peak RSS.
    o=$(/usr/bin/time -f 'MAXRSS %M' $c 2>&1)
    kb=$(echo "$o" | grep -o 'MAXRSS [0-9]*' | awk '{print $2}')
    bytes=$(echo "$o" | awk '/^BYTES/ {print $2}')
    printf '%s\t%s\t%s\t%s\n' "$impl" "$n" "$kb" "${bytes:-}" >> "$MEM"
  done
done
python3 "$HERE/summarize.py" "$OUT"
