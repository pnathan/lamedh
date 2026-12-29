#!/usr/bin/env bash
# Static guard over a lean/ tree, run from the trusted (base) checkout before
# any of the PR's Lean code is built. (#812 CI)
#
#   scripts/guard/lean-source-guard.sh <path-to-lean-dir>
#
# Lean runs code at build time (macros, #eval, initialize, lakefile.lean), so
# this check must pass before `lake build`. It also bans every escape from
# the kernel's checking: sorry, axioms, partial/unsafe/opaque definitions,
# native_decide, implemented_by/extern. Words are matched in comments too:
# rephrase a comment rather than relax this list.
set -euo pipefail
dir=${1:?usage: lean-source-guard.sh <lean-dir>}
fail=0
err() { echo "LEAN-GUARD-FAIL $*" >&2; fail=1; }

# Banned in every library source. Perl regexes; \b is a word boundary.
banned=(
  '\bsorry\b' '\badmit\b' '\baxiom\b' '\bpartial\b' '\bunsafe\b' '\bopaque\b'
  '\bimplemented_by\b' '\bextern\b' '\bnative_decide\b' 'ofReduceBool' 'ofReduceNat'
  '#eval' '#exit' '#exec' '\brun_cmd\b' '\brun_elab\b' '\brun_meta\b' '\binitialize\b'
  '\bbuiltin_initialize\b' '\bmacro\b' '\bmacro_rules\b' '\bsyntax\b' '\belab\b'
  '\belab_rules\b' '\bset_option\b' '\bdebug\.' '^\s*import\s+(Lean|Lake|Std)\b'
  '\bunsafeCast\b' '\bunsafeIO\b' '\blean_'
)
# Banned outside lean/Main.lean (the lamedh-core-ref entry point).
io_banned=('\bIO\b' '\bEIO\b' '\bBaseIO\b' '\bST\b' '\bFS\b')

[ -e "$dir/lakefile.lean" ] && err "lakefile.lean is not allowed (lakefile.toml only: no build-time code)"
if [ -e "$dir/lake-manifest.json" ] && grep -q '"name"' <(python3 -c 'import json,sys;[print("\"name\"") for _ in json.load(open(sys.argv[1])).get("packages",[])]' "$dir/lake-manifest.json"); then
  err "lake-manifest.json lists packages: no dependencies are allowed"
fi
if grep -Eq '^\s*\[\[require\]\]' "$dir/lakefile.toml" 2>/dev/null; then
  err "lakefile.toml has [[require]]: no dependencies are allowed"
fi

while IFS= read -r -d '' f; do
  rel=${f#"$dir"/}
  case "$rel" in
    scripts/*) continue ;;  # trusted audit tooling, guarded by path rules
    *.lean) ;;
    *) err "$rel: only .lean files are allowed in the Lean sources"; continue ;;
  esac
  for re in "${banned[@]}"; do
    if grep -nP -- "$re" "$f" >/dev/null; then
      while IFS= read -r hit; do err "$rel:$hit (matches $re)"; done < <(grep -nP -- "$re" "$f")
    fi
  done
  if [ "$rel" != "Main.lean" ]; then
    for re in "${io_banned[@]}"; do
      if grep -nP -- "$re" "$f" >/dev/null; then
        while IFS= read -r hit; do err "$rel:$hit (IO outside Main.lean; matches $re)"; done < <(grep -nP -- "$re" "$f")
      fi
    done
  fi
done < <(find "$dir" \( -name .lake -o -name build \) -prune -o -type f ! -name 'lean-toolchain' ! -name 'lakefile.toml' ! -name 'lake-manifest.json' ! -name 'theorems.txt' ! -name 'README.md' ! -name '.gitignore' -print0)

if [ "$fail" -ne 0 ]; then exit 1; fi
echo "lean-source-guard: ok ($dir)"
