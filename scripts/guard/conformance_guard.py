#!/usr/bin/env python3
"""Guard the conformance corpus against edits that hide a regression (#812 CI).

    python3 -I scripts/guard/conformance_guard.py <base-tree> <head-tree>

Trusted: CI runs the base branch's copy. <base-tree> is the merge base of the
PR, <head-tree> the PR head. Fails (exit 1) when, relative to the base:
  * a case ID is removed, or its SPEC-REF, SOURCE or EXPECT changes;
  * a case moves into or out of a disputed `99-*` file;
  * an ID is duplicated in the head;
  * a known-divergence list (conformance/ports/*known-divergences*.txt) gains
    an entry. These lists may only shrink.
Adding new cases and deleting known-divergence entries are allowed.
A maintainer overrides with the `conformance-change` label (checked by the
workflow, not here).
"""
import glob
import os
import sys


def tokens(text):
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c.isspace():
            i += 1
        elif c == ";":
            while i < n and text[i] != "\n":
                i += 1
        elif c in "()":
            yield c
            i += 1
        elif c == '"':
            i += 1
            out = []
            while i < n and text[i] != '"':
                if text[i] == "\\" and i + 1 < n:
                    out.append(text[i : i + 2])
                    i += 2
                else:
                    out.append(text[i])
                    i += 1
            if i >= n:
                raise ValueError("unterminated string")
            i += 1
            yield ("str", "".join(out))
        else:
            j = i
            while j < n and not text[j].isspace() and text[j] not in '();"':
                j += 1
            yield ("atom", text[i:j])
            i = j


def forms(text):
    stack, out = [], []
    for t in tokens(text):
        if t == "(":
            stack.append([])
        elif t == ")":
            if not stack:
                raise ValueError("unbalanced )")
            f = stack.pop()
            (stack[-1] if stack else out).append(f)
        else:
            (stack[-1] if stack else out).append(t)
    if stack:
        raise ValueError("unbalanced (")
    return out


def load_cases(tree):
    cases, errors = {}, []
    for path in sorted(glob.glob(os.path.join(tree, "conformance", "cases", "*.lisp"))):
        name = os.path.basename(path)
        try:
            fs = forms(open(path, encoding="utf-8").read())
        except ValueError as e:
            errors.append(f"{name}: parse error: {e}")
            continue
        for f in fs:
            if not (isinstance(f, list) and f and f[0] == ("atom", "case")):
                continue
            if len(f) != 5 or any(not (isinstance(x, tuple) and x[0] == "str") for x in f[1:]):
                errors.append(f"{name}: malformed case form")
                continue
            cid, ref, src, exp = (x[1] for x in f[1:])
            if cid in cases:
                errors.append(f"{name}: duplicate case ID {cid}")
            cases[cid] = (name.startswith("99-"), ref, src, exp, name)
    return cases, errors


def load_divergences(tree):
    out = {}
    for path in glob.glob(os.path.join(tree, "conformance", "ports", "*known-divergences*.txt")):
        lines = set()
        for line in open(path, encoding="utf-8"):
            line = line.strip()
            if line and not line.startswith("#"):
                lines.add(line.split()[0])
        out[os.path.basename(path)] = lines
    return out


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    base, head = argv[1], argv[2]
    bc, berr = load_cases(base)
    hc, herr = load_cases(head)
    errors = list(herr)
    if berr:
        print(f"conformance-guard: note: base has {len(berr)} parse issues", file=sys.stderr)
    for cid, (bdisp, bref, bsrc, bexp, bname) in sorted(bc.items()):
        if cid not in hc:
            errors.append(f"case {cid} ({bname}) removed")
            continue
        hdisp, href, hsrc, hexp, hname = hc[cid]
        if hdisp != bdisp:
            errors.append(f"case {cid} moved {'into' if hdisp else 'out of'} a disputed 99-* file ({bname} -> {hname})")
        for field, b, h in (("SPEC-REF", bref, href), ("SOURCE", bsrc, hsrc), ("EXPECT", bexp, hexp)):
            if b != h:
                errors.append(f"case {cid}: {field} changed: {b!r} -> {h!r}")
    bd, hd = load_divergences(base), load_divergences(head)
    for fname, ids in sorted(hd.items()):
        added = sorted(ids - bd.get(fname, set()))
        for cid in added:
            errors.append(f"{fname}: entry added for {cid} (known-divergence lists may only shrink)")
    for e in errors:
        print(f"CONFORMANCE-GUARD-FAIL {e}", file=sys.stderr)
    added_cases = len(set(hc) - set(bc))
    print(f"conformance-guard: {len(bc)} base cases, {added_cases} added, {len(errors)} errors")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
