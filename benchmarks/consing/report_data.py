#!/usr/bin/env python3
"""results/ -> results/report/*.csv, the tables the published report draws.

timings.csv  one row per workload: median ns/op per implementation, ratios
profile.csv  callgrind Ir/op and malloc/op per workload and Lamedh build
memory.csv   bytes per live cons cell per implementation
whatif.csv   Ir/op before and after inlining stdlib leaf calls (if run)
"""
import csv
import json
import math
from collections import defaultdict
from pathlib import Path

R = Path(__file__).parent / "results"
OUT = R / "report"
OUT.mkdir(exist_ok=True)
s = json.loads((R / "summary.json").read_text())
GROUP = {}
for g, ws in {
    "lists": "cons-build length reverse reverse-lisp append mapcar filter fold nth sort msort equal",
    "trees": "binary-trees bst-insert bst-lookup bst-fold rb-insert rb-lookup",
    "symbolic": "deriv simplify",
    "maps": "alist-16 alist-256 hash-put-sym hash-get-sym hash-put-int hash-get-int lht-put-sym lht-get-sym",
    "strings": "intern numstr",
    "memory": "drop-1m",
}.items():
    for w in ws.split():
        GROUP[w] = g
cols = ["lamedh-0.5.0", "lamedh-0.4.1", "sbcl", "chez", "rust", "rust-vec"]


def med(w, i):
    if w.startswith("lht-") and not i.startswith("lamedh"):
        return None  # peers run LHT as their native table via shims: no peer
    v = s["ns_per_op"][w].get(i)
    return v["median"] if v else None


def r(x, nd=1):
    return "" if x is None else round(x, nd)


with open(OUT / "timings.csv", "w", newline="") as f:
    wr = csv.writer(f)
    wr.writerow(["workload", "group"] + [c.replace("-", "_").replace(".", "") for c in cols]
                + ["x_sbcl", "x_rust", "speedup_vs_041"])
    for w in s["order"]:
        m = {c: med(w, c) for c in cols}
        n = m["lamedh-0.5.0"]
        wr.writerow([w, GROUP.get(w, "")] + [r(m[c], 2 if (m[c] or 0) < 10 else 1) for c in cols] + [
            r(n / m["sbcl"]) if m["sbcl"] else "",
            r(n / m["rust"]) if m["rust"] else "",
            r(m["lamedh-0.4.1"] / n, 2) if m["lamedh-0.4.1"] else ""])

prof = defaultdict(dict)
for line in (R / "prof.tsv").read_text().splitlines():
    label, w, ops, ir, mal, fre = line.split("\t")
    prof[w][label] = (int(ir) / int(ops), int(mal) / int(ops), int(fre) / int(ops))
with open(OUT / "profile.csv", "w", newline="") as f:
    wr = csv.writer(f)
    wr.writerow(["workload", "group", "ir_per_op_050", "malloc_per_op_050", "free_per_op_050",
                 "ir_per_op_041", "malloc_per_op_041"])
    for w in s["order"] + ["build-1m"]:
        a = prof[w].get("lamedh-0.5.0")
        b = prof[w].get("lamedh-0.4.1")
        if not a:
            continue
        wr.writerow([w, GROUP.get(w, "memory"), round(a[0]), round(a[1], 2), round(a[2], 2),
                     round(b[0]) if b else "", round(b[1], 2) if b else ""])

with open(OUT / "memory.csv", "w", newline="") as f:
    wr = csv.writer(f)
    wr.writerow(["impl", "bytes_per_cell", "measured_by"])
    for i in s["impls"]:
        if i in s["mem"]:
            wr.writerow([i, round(s["mem"][i]["bytes_per_cell"]), s["mem"][i]["source"]])

wi = R / "prof"
if (wi / "whatif-orig" / "prof.tsv").exists() and (wi / "whatif-inl" / "prof.tsv").exists():
    def load(p):
        return {l.split("\t")[1]: int(l.split("\t")[3]) / int(l.split("\t")[2])
                for l in p.read_text().splitlines()}
    o, i = load(wi / "whatif-orig" / "prof.tsv"), load(wi / "whatif-inl" / "prof.tsv")
    with open(OUT / "whatif.csv", "w", newline="") as f:
        wr = csv.writer(f)
        wr.writerow(["workload", "ir_per_op_stdlib_calls", "ir_per_op_inlined", "reduction"])
        for w in o:
            if w in i:
                wr.writerow([w, round(o[w]), round(i[w]), round(o[w] / i[w], 2)])

geo = lambda xs: math.exp(sum(map(math.log, xs)) / len(xs))
pairs = [(med(w, "lamedh-0.5.0"), med(w, "sbcl"), med(w, "lamedh-0.4.1"), med(w, "rust"))
         for w in s["order"] if med(w, "sbcl") and w != "drop-1m"]
with open(OUT / "headline.csv", "w", newline="") as f:
    wr = csv.writer(f)
    wr.writerow(["metric", "value"])
    wr.writerow(["geomean_x_sbcl", round(geo([a / b for a, b, _, _ in pairs]))])
    wr.writerow(["geomean_x_rust", round(geo([a / d for a, _, _, d in pairs]))])
    wr.writerow(["geomean_speedup_vs_041", round(geo([c / a for a, _, c, _ in pairs]), 2)])
    wr.writerow(["workloads_compared", len(pairs)])
for p in sorted(OUT.iterdir()):
    print(p.name)
    print(p.read_text())
