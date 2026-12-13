#!/usr/bin/env python3
"""Source-level what-if for fix #1 in the report: rewrite calls to the
stdlib's interpreted leaf functions into the builtins they wrap, i.e. what a
compile-time inliner (or making them builtins) would hand the evaluator.

  (null x)  -> (eq x nil)
  (cadr x)  -> (car (cdr x))     ... every c[ad]{2,4}r

Usage: inline_leaves.py in.lisp > out.lisp  (comments are dropped)
"""
import re
import sys

src = sys.argv[1]
text = open(src).read()
toks = re.findall(r'"(?:\\.|[^"\\])*"|;[^\n]*|[()\']|[^\s()\']+', text)
toks = [t for t in toks if not t.startswith(";")]
pos = 0


def read():
    global pos
    t = toks[pos]
    pos += 1
    if t == "(":
        out = []
        while toks[pos] != ")":
            out.append(read())
        pos += 1
        return out
    if t == "'":
        return ["quote", read()]
    return t


CXR = re.compile(r"^c([ad]{2,4})r$", re.I)


def rw(e):
    if not isinstance(e, list) or not e:
        return e
    if isinstance(e[0], str) and e[0].lower() == "quote":
        return e
    e = [rw(x) for x in e]
    head = e[0].lower() if isinstance(e[0], str) else None
    if head == "null" and len(e) == 2:
        return ["eq", e[1], "nil"]
    if head and CXR.match(head) and len(e) == 2:
        x = e[1]
        for op in reversed(CXR.match(head).group(1)):
            x = ["car" if op == "a" else "cdr", x]
        return x
    return e


def show(e):
    if isinstance(e, list):
        if len(e) == 2 and e[0] == "quote":
            return "'" + show(e[1])
        return "(" + " ".join(show(x) for x in e) + ")"
    return e


forms = []
while pos < len(toks):
    forms.append(read())
print("\n".join(show(rw(f)) for f in forms))
