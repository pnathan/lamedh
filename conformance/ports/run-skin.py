#!/usr/bin/env python3
"""Runs surface Lamedh programs on Lean Lamedh and compares them with Rust.

Build both sides, then run from the repo root:

    cargo build --release
    (cd lean && lake build)
    python3 conformance/ports/run-skin.py [--jobs N] [--slow] [NAME...]

Lean Lamedh is lamedh-core-ref (lean/Main.lean) with the Skin and the Prelude
files of skin/world.txt (#1017). Three sets are run:

  examples   every examples/*/main.lisp. Lean must give the stdout and the
             exit status that the Rust CLI gives.
  cases      every case of conformance/cases except 99-*. Lean must print the
             case's EXPECT for the value of the last form, or signal an error
             where EXPECT is ERROR.
  tests      every skin/tests/*.lisp, compared as an example is (ID
             `test/NAME`). These cover builtins that no case names.

A program or case that does not agree is listed in skin-known-divergences.txt as
`ID reason (#N)`, where ID is `example/NAME`, `test/NAME` or a case ID. An entry whose reason
begins with `slow` runs only under --slow (it takes longer than TIMEOUT_S).

Per item: PASS / KNOWN-FAIL / SLOW / FAIL / STALE. Exit status 1 if any item
fails and is not listed, a listed item passes (delete its line: the list may
only shrink), a line is malformed or names nothing, or the lib/ files of
skin/world.txt are not PRELUDE_SOURCES of src/lib.rs in order, or the modules of
skin/skin.lisp are not OPTIONAL_MODULES. NAME... limits the
run to the IDs that contain one of the names.
"""
import argparse
import glob
import os
import re
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

TIMEOUT_S = 300

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
KNOWN = os.path.join(HERE, 'skin-known-divergences.txt')


def read_known():
    """ID -> reason, and the malformed lines."""
    out, bad = {}, []
    for line in open(KNOWN):
        line = line.strip()
        if not line or line.startswith('#'):
            continue
        cid, _, reason = line.partition(' ')
        if cid in out or not re.search(r'\(#\d+\)$', reason):
            bad.append(line)
        out[cid] = reason.strip()
    return out, bad


def read_world():
    lines = [l.strip() for l in open(os.path.join(ROOT, 'skin/world.txt'))]
    return [l for l in lines if l and not l.startswith('#')]


def prelude_files():
    """PRELUDE_SOURCES of src/lib.rs."""
    src = open(os.path.join(ROOT, 'src/lib.rs')).read()
    body = re.search(r'const PRELUDE_SOURCES: .*?= &\[(.*?)\n\];', src, re.S).group(1)
    return ['lib/' + f for f in re.findall(r'include_str!\("\.\./lib/([^"]+)"\)', body)]


def module_files():
    """OPTIONAL_MODULES of src/lib.rs as (NAME, FILE)."""
    src = open(os.path.join(ROOT, 'src/lib.rs')).read()
    body = re.search(r'const OPTIONAL_MODULES: .*?= &\[(.*?)\n\];', src, re.S).group(1)
    return re.findall(r'\(\s*"([A-Z0-9-]+)",\s*"([^"]+\.lisp)",', body)


def skin_modules():
    """The same table of skin/skin.lisp."""
    src = open(os.path.join(ROOT, 'skin/skin.lisp')).read()
    body = re.search(r"\(def \$k-modules\n  '\((.*?)\)\)\)\n", src, re.S).group(1) + ')'
    return re.findall(r'\("([A-Z0-9-]+)" \. "([^"]+)"\)', body)


def run(cmd, timeout):
    """-> (stdout, exit status or 'timeout', stderr)."""
    try:
        r = subprocess.run(cmd, cwd=ROOT, stdin=subprocess.DEVNULL, capture_output=True,
                           timeout=timeout)
        return r.stdout, r.returncode, r.stderr.decode('utf-8', 'replace')
    except subprocess.TimeoutExpired as e:
        return e.stdout or b'', 'timeout', ''


STRING = r'"((?:[^"\\]|\\.)*)"'
CASE = re.compile(r'\(case\s+' + r'\s+'.join([STRING] * 4) + r'\s*\)', re.S)
ESCAPES = {'n': '\n', 't': '\t', 'r': '\r', '0': '\0', '\\': '\\', '"': '"'}


def read_cases():
    """(ID, SOURCE, EXPECT) of every case that is not disputed."""
    def text(s):
        return re.sub(r'\\(.)', lambda m: ESCAPES.get(m.group(1), m.group(0)), s, flags=re.S)
    out = []
    for path in sorted(glob.glob(os.path.join(ROOT, 'conformance/cases/*.lisp'))):
        if os.path.basename(path).startswith('99-'):
            continue
        src = open(path).read()
        # A case begins its line, so counting these checks the pattern.
        found = CASE.findall(src)
        if len(found) != len(re.findall(r'^\(case ', src, re.M)):
            sys.exit(f'{path}: a case is not in the documented shape')
        out += [(text(i), text(s), text(e)) for i, _, s, e in found]
    return out


UNBOUND = 'unbound variable: '
# How Lean says that it lacks something.
LACKS = (UNBOUND, 'Function not found: ', 'core error: ')
# A form that Core refuses, which is an error in Rust too.
MALFORMED = re.compile('core error: malformed ')


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--bin', default=os.path.join(ROOT, 'lean/.lake/build/bin/lamedh-core-ref'))
    ap.add_argument('--rust', default=os.path.join(ROOT, 'target/release/lamedh'))
    ap.add_argument('--jobs', type=int, default=os.cpu_count() or 1)
    ap.add_argument('--timeout', type=int, default=TIMEOUT_S)
    ap.add_argument('--slow', action='store_true', help='run the entries marked slow too')
    ap.add_argument('names', nargs='*')
    args = ap.parse_args()
    args.bin, args.rust = os.path.abspath(args.bin), os.path.abspath(args.rust)
    for b, how in ((args.bin, '(cd lean && lake build)'), (args.rust, 'cargo build --release')):
        if not os.path.exists(b):
            sys.exit(f'{b} not found; run: {how}')

    world = read_world()
    problems = []
    if [f for f in world if f.startswith('lib/')] != prelude_files():
        problems.append('skin/world.txt: its lib/ files are not PRELUDE_SOURCES of src/lib.rs')
    if skin_modules() != module_files():
        problems.append('skin/skin.lisp: $k-modules is not OPTIONAL_MODULES of src/lib.rs')
    known, bad = read_known()
    problems += [f'skin-known-divergences.txt: malformed or repeated line: {l}' for l in bad]

    def wanted(cid):
        return not args.names or any(n in cid for n in args.names)

    def program(path):
        """-> (difference or None, seconds)."""
        want_out, want_rc, _ = run([args.rust, path], args.timeout)
        t = time.monotonic()
        out, rc, err = run([args.bin, '--run', *world, path], args.timeout)
        dt = time.monotonic() - t
        if rc == 'timeout':
            return 'timeout', dt
        if rc != want_rc:
            return f'exit {rc}, Rust {want_rc}: {err.strip()[:200]}', dt
        if out != want_out:
            pairs = zip(out.split(b'\n') + [b'<end>'], want_out.split(b'\n') + [b'<end>'])
            got, want = next((p for p in pairs if p[0] != p[1]), (b'', b''))
            return f'stdout: got {got[:100]!r}, Rust {want[:100]!r}', dt
        return None, dt

    def cases(chunk):
        """Run cases in one process, each in its own copy of the world."""
        with tempfile.TemporaryDirectory() as tmp:
            paths = []
            for k, (_, source, _) in enumerate(chunk):
                paths.append(os.path.join(tmp, f'{k}.lisp'))
                open(paths[-1], 'w').write(source)
            out, rc, err = run([args.bin, '--run', *world, '--each', *paths], 4 * args.timeout)
        got = out.decode('utf-8', 'replace').split('\x1e')[:-1]
        why = err.split('\x1e')[:-1]
        missing = f'no result, exit {rc}: {err.strip()[-200:]}'
        got += [missing] * (len(chunk) - len(got))
        why += [''] * (len(chunk) - len(why))

        def judge(case, g, reason):
            _, source, want = case
            if g != want:
                return f'got {g[:200]}, want {want}'
            # An ERROR because Lean lacks a name is no agreement.
            if g == 'ERROR' and reason.startswith(LACKS) and not MALFORMED.match(reason):
                _, _, rust = run([args.rust, '--sandbox', '-s', source], args.timeout)
                if UNBOUND not in rust and 'Function not found: ' not in rust:
                    return reason
            return None
        return [judge(c, g, w) for c, g, w in zip(chunk, got, why)]

    names = sorted(os.path.basename(os.path.dirname(p))
                   for p in glob.glob(os.path.join(ROOT, 'examples/*/main.lisp')))
    programs = {'example/' + n: f'examples/{n}/main.lisp' for n in names}
    programs.update({'test/' + os.path.basename(p)[:-5]: os.path.relpath(p, ROOT)
                     for p in sorted(glob.glob(os.path.join(ROOT, 'skin/tests/*.lisp')))})
    all_cases = read_cases()
    ids = list(programs) + [c[0] for c in all_cases]
    if not any(map(wanted, ids)):
        sys.exit('no program or case has such a name')
    problems += [f'skin-known-divergences.txt: no such item: {k}' for k in known if k not in ids]

    def skipped(cid):
        return known.get(cid, '').startswith('slow') and not args.slow

    counts = {}

    def report(cid, diff, note=''):
        if diff is None:
            kind = 'STALE' if cid in known and not known[cid].startswith('slow') else 'PASS'
        else:
            kind = 'KNOWN-FAIL' if cid in known else 'FAIL'
        counts[kind] = counts.get(kind, 0) + 1
        if kind == 'STALE':
            problems.append(f'{cid} passes: delete its line in skin-known-divergences.txt')
        if kind == 'FAIL':
            problems.append(f'{cid}: {diff}')
        print(f'{kind:10} {cid}{note}' + (f'  {diff}' if diff else ''), flush=True)

    with ThreadPoolExecutor(max_workers=args.jobs) as ex:
        todo = [c for c in all_cases if wanted(c[0]) and not skipped(c[0])]
        size = max(1, -(-len(todo) // args.jobs))
        chunks = [todo[i:i + size] for i in range(0, len(todo), size)]
        case_runs = [ex.submit(cases, c) for c in chunks]
        program_runs = [(cid, ex.submit(program, path)) for cid, path in programs.items()
                        if wanted(cid) and not skipped(cid)]
        for cid, f in program_runs:
            diff, dt = f.result()
            report(cid, diff, f' ({dt:.1f} s)')
        for chunk, f in zip(chunks, case_runs):
            for c, diff in zip(chunk, f.result()):
                report(c[0], diff)
    for cid in ids:
        if wanted(cid) and skipped(cid):
            counts['SLOW'] = counts.get('SLOW', 0) + 1
            print(f'SLOW       {cid}  {known[cid]}')

    print(', '.join(f'{v} {k}' for k, v in sorted(counts.items())))
    for p in problems:
        print('ERROR: ' + p, file=sys.stderr)
    sys.exit(1 if problems else 0)


if __name__ == '__main__':
    main()
