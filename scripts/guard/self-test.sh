#!/usr/bin/env bash
# Self-test of the guards: each fixture must be rejected, the clean tree accepted,
# and the conformance guard must reject an edited EXPECT and an added known failure.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
n=0
for fx in "$here"/fixtures/*.lean.txt; do
  name=$(basename "$fx" .lean.txt)
  mkdir -p "$tmp/$name/Lamedh"
  cp "$fx" "$tmp/$name/Lamedh/X.lean"
  if "$here/lean-source-guard.sh" "$tmp/$name" 2>/dev/null; then
    echo "SELF-TEST-FAIL lean-source-guard accepted fixture $name" >&2; exit 1
  fi
  n=$((n+1))
done
mkdir -p "$tmp/lakefile/Lamedh"; echo 'def x := 1' > "$tmp/lakefile/lakefile.lean"
if "$here/lean-source-guard.sh" "$tmp/lakefile" 2>/dev/null; then
  echo "SELF-TEST-FAIL lean-source-guard accepted lakefile.lean" >&2; exit 1
fi
mkdir -p "$tmp/ok/Lamedh"; echo 'theorem t : 1 + 1 = 2 := rfl' > "$tmp/ok/Lamedh/X.lean"
"$here/lean-source-guard.sh" "$tmp/ok" >/dev/null

# Conformance guard.
mk() { mkdir -p "$1/conformance/cases" "$1/conformance/ports"; }
mk "$tmp/base"; mk "$tmp/edit"; mk "$tmp/kf"; mk "$tmp/add"
c1='(case "a/one" "Part I" "(+ 1 1)" "2")'
c2='(case "a/two" "Part I" "\"x\"" "\"x\"")'
printf '%s\n%s\n' "$c1" "$c2" > "$tmp/base/conformance/cases/10-a.lisp"
echo 'a/zzz reason' > "$tmp/base/conformance/ports/x-known-divergences.txt"
for d in edit kf add; do cp -r "$tmp/base/conformance" "$tmp/$d/"; done
sed -i 's/"2")/"3")/' "$tmp/edit/conformance/cases/10-a.lisp"
echo 'a/one hides a regression' >> "$tmp/kf/conformance/ports/x-known-divergences.txt"
echo '(case "a/three" "Part I" "3" "3")' >> "$tmp/add/conformance/cases/10-a.lisp"
: > "$tmp/add/conformance/ports/x-known-divergences.txt"
for d in edit kf; do
  if python3 -I "$here/conformance_guard.py" "$tmp/base" "$tmp/$d" >/dev/null 2>&1; then
    echo "SELF-TEST-FAIL conformance guard accepted $d" >&2; exit 1
  fi
done
python3 -I "$here/conformance_guard.py" "$tmp/base" "$tmp/add" >/dev/null
echo "guard self-test: ok ($n lean fixtures rejected)"
