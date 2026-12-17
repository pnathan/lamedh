#!/usr/bin/env python3
"""Conformance runner for lamedh-core-ref, the Lean reference of Lamedh Core.

Build both sides, emit the corpus, then run from the repo root:

    (cd lean && lake build)
    scripts/emit-core-corpus.sh target/core-corpus
    python3 conformance/ports/run-lean.py [--bin PATH] [--corpus DIR] [--verbose]

The corpus is the Core subset of conformance/cases (task X1, #920): per case a
STEM.core term (D4 text) and a STEM.expect. Each case's EXPECT is the output of
the Rust reference (the conformance suite checks it against the Rust
evaluator), so this runner compares Lean's outcome with Rust's.

Outcome of lamedh-core-ref (contract: lean/Main.lean). The first stderr line,
not stdout, decides the kind:
  stderr empty, exit 0      value: stdout is the printed value
  status: err | throw       stdout `ERROR`. An uncaught throw is a host error in
                            Rust, so it agrees with EXPECT `ERROR`. Any other
                            stdout is FAIL (contract breach, never allowlistable).
  status: out-of-fuel       INCONCLUSIVE. The Lean bound counts depth, tail
                            calls included; neither pass nor mismatch.
  status: parse-error       FAIL (also a crash or timeout): Lean refused a term the
                            elaborator emitted. Never allowlistable.

Per case: PASS / KNOWN-FAIL / INCONCLUSIVE / FAIL / STALE. Exit status:
  0  every case passes, or is listed in lean-known-divergences.txt
  1  a case fails (or is inconclusive) and is not listed, a listed case now
     passes, a listed line lacks a reason or an issue number (#N), an ID
     repeats, a file is missing, or the corpus size differs from
     EXPECTED_SUBSET / EXPECTED_TOTAL.
"""
import argparse
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

EXPECTED_SUBSET = 36
EXPECTED_TOTAL = 144
TIMEOUT_S = 120

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


def read_allowlist(path):
    """ID -> reason. Every line is `ID reason (#N)`."""
    out, bad = {}, []
    for line in open(path):
        line = line.strip()
        if not line or line.startswith('#'):
            continue
        parts = line.split(None, 1)
        if parts[0] in out:
            bad.append('duplicate ID: ' + line)
        if len(parts) < 2 or not re.search(r'#\d+', parts[1]):
            bad.append(line)
        out[parts[0]] = parts[1] if len(parts) > 1 else ''
    return out, bad


def read_manifest(corpus):
    stems = []
    for line in open(os.path.join(corpus, 'MANIFEST')):
        line = line.rstrip('\n')
        if line:
            cid, stem = line.split('\t')
            stems.append((cid, stem))
    excluded = [l for l in open(os.path.join(corpus, 'EXCLUDED')) if l.strip()]
    return stems, len(excluded)


def run_case(binary, corpus, stem):
    """-> (kind, got). kind: value | error | fuel | refused | timeout."""
    term = open(os.path.join(corpus, stem + '.core')).read()
    try:
        r = subprocess.run([binary], input=term, capture_output=True, text=True,
                           timeout=TIMEOUT_S)
    except subprocess.TimeoutExpired:
        return 'timeout', 'TIMEOUT'
    first = r.stderr.split('\n', 1)[0].strip()
    out = r.stdout.rstrip('\n')
    if r.returncode == 0 and r.stderr == '':
        return 'value', out
    if r.returncode == 0 and first in ('status: err', 'status: throw'):
        if out != 'ERROR':  # the contract prints ERROR on stdout with these statuses
            return 'refused', f'{first} without ERROR on stdout: {out!r}'
        return 'error', 'ERROR'
    if r.returncode == 0 and first == 'status: out-of-fuel':
        return 'fuel', 'OUT-OF-FUEL'
    return 'refused', f'exit {r.returncode}: {r.stderr.strip()}'


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--bin', default=os.path.join(ROOT, 'lean/.lake/build/bin/lamedh-core-ref'))
    ap.add_argument('--corpus', default=os.path.join(ROOT, 'target/core-corpus'))
    ap.add_argument('--verbose', action='store_true',
                    help='print term/want/got for known failures too')
    args = ap.parse_args()
    if not os.path.exists(args.bin):
        sys.exit(f"{args.bin} not found; run: (cd lean && lake build)")
    if not os.path.exists(os.path.join(args.corpus, 'MANIFEST')):
        sys.exit(f"{args.corpus}/MANIFEST not found; run: scripts/emit-core-corpus.sh {args.corpus}")

    allow, bad_lines = read_allowlist(os.path.join(HERE, 'lean-known-divergences.txt'))
    cases, n_excluded = read_manifest(args.corpus)
    ids = [c[0] for c in cases]
    dups = sorted({i for i in ids if ids.count(i) > 1})

    with ThreadPoolExecutor(max_workers=4) as ex:
        got = list(ex.map(lambda c: run_case(args.bin, args.corpus, c[1]), cases))

    pass_n = known = inconclusive = 0
    regress, stale = [], []
    for (cid, stem), (kind, g) in zip(cases, got):
        want = open(os.path.join(args.corpus, stem + '.expect')).read().rstrip('\n')
        listed = cid in allow
        fuel = kind == 'fuel'
        # An EXPECT of ERROR means an error outcome (the corpus convention);
        # stdout `ERROR` alone also prints the symbol ERROR as a value, so the
        # kind must match as well as the text.
        ok = kind == ('error' if want == 'ERROR' else 'value') and g == want
        hard = kind in ('refused', 'timeout')  # never allowlistable
        if ok and listed:
            stale.append(cid)
            print(f"STALE {cid} (allowlisted but now passes)")
            continue
        if ok:
            pass_n += 1
            print(f"PASS {cid}")
            continue
        if listed and not hard:
            known += 1
            inconclusive += fuel
            print(f"{'INCONCLUSIVE' if fuel else 'KNOWN-FAIL'} {cid}")
        else:
            regress.append(cid)
            print(f"{'UNEXPECTED-FUEL' if fuel else 'FAIL'} {cid}")
        if not listed or hard or args.verbose:
            print(f"  term: {open(os.path.join(args.corpus, stem + '.core')).read().strip()}\n"
                  f"  want: {want}\n  got:  {g}")
    for cid in allow:
        if cid not in ids:
            stale.append(cid)
            print(f"STALE {cid} (allowlisted but no such case)")
    for line in bad_lines:
        print(f"BAD-ALLOWLIST-LINE (needs a reason and an issue number #N): {line}")

    print(f"LEAN-CONFORMANCE subset={len(cases)} pass={pass_n} known-fail={known} "
          f"inconclusive={inconclusive} regress={len(regress)} stale={len(stale)} "
          f"excluded={n_excluded}")
    if dups:
        print("DUPLICATE IDs:", ' '.join(dups))
    size_bad = len(cases) != EXPECTED_SUBSET or len(cases) + n_excluded != EXPECTED_TOTAL
    if size_bad:
        print(f"corpus is {len(cases)} of {len(cases) + n_excluded}, "
              f"expected {EXPECTED_SUBSET} of {EXPECTED_TOTAL}")
    bad = regress or stale or dups or bad_lines or size_bad
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
