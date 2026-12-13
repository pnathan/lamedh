#!/usr/bin/env python3
"""results/{raw,mem}.tsv -> results/summary.{md,json}. Medians throughout.

Per (implementation, workload, round) the three timed blocks are reduced to
their median ns/op; the reported figure is the median of those over rounds,
with the min..max over rounds as the spread.
"""
import json
import statistics as st
import sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent / "results")
blocks = defaultdict(list)          # (impl, wl, round) -> [ns/op]
order, impls = [], []
for line in (out / "raw.tsv").read_text().splitlines():
    impl, rnd, wl, _blk, ops, ns, _chk = line.split("\t")
    blocks[(impl, wl, rnd)].append(int(ns) / int(ops))
    if wl not in order:
        order.append(wl)
    if impl not in impls:
        impls.append(impl)
pref = [i for i in impls if i.startswith("lamedh")] + [
    i for i in ("sbcl", "chez", "rust", "rust-vec") if i in impls]
per_round = defaultdict(list)       # (impl, wl) -> [median ns/op per round]
for (impl, wl, _r), v in blocks.items():
    per_round[(impl, wl)].append(st.median(v))
res = {}
for (impl, wl), v in per_round.items():
    res.setdefault(wl, {})[impl] = {"median": st.median(v), "min": min(v), "max": max(v), "rounds": len(v)}

mem = {}
if (out / "mem.tsv").exists():
    raw = defaultdict(dict)
    for line in (out / "mem.tsv").read_text().splitlines():
        impl, n, kb, b = (line.split("\t") + [""])[:4]
        raw[impl][int(n)] = (int(kb), int(b) if b else None)
    for impl, d in raw.items():
        if 0 in d and 1000000 in d:
            (k0, b0), (k1, b1) = d[0], d[1000000]
            by_alloc = b1 is not None
            mem[impl] = {"rss0_kb": k0, "rss1m_kb": k1, "source": "allocated" if by_alloc else "rss",
                         "bytes_per_cell": (b1 - (b0 or 0)) / 1e6 if by_alloc else (k1 - k0) * 1024 / 1e6}

def fmt(x):
    return f"{x:,.0f}" if x >= 100 else f"{x:.1f}" if x >= 1 else f"{x:.2f}"

new = pref[0]
old = pref[1] if len(pref) > 1 and pref[1].startswith("lamedh") else None
lines = ["| workload | " + " | ".join(pref) + " | " +
         (f"{new} vs {old} | " if old else "") + f"{new} / sbcl | {new} / rust |",
         "|---|" + "---:|" * (len(pref) + (3 if old else 2))]
for wl in order:
    r = res[wl]
    cells = [fmt(r[i]["median"]) if i in r else "" for i in pref]
    extra = []
    if old:
        extra.append(f"{r[old]['median'] / r[new]['median']:.2f}x faster" if old in r and new in r else "")
    for peer in ("sbcl", "rust"):
        extra.append(f"{r[new]['median'] / r[peer]['median']:.0f}x" if peer in r and new in r else "")
    lines.append(f"| {wl} | " + " | ".join(cells + extra) + " |")
md = ["# Consing benchmark summary", "", "Median ns per operation (lower is better).", ""] + lines
if mem:
    md += ["", "## Peak RSS of a live 10^6-element list", "",
           "| impl | RSS, empty (KiB) | RSS, 10^6 cells (KiB) | bytes per cell | measured by |", "|---|---:|---:|---:|---|"]
    for impl in pref:
        if impl in mem:
            m = mem[impl]
            md.append(f"| {impl} | {m['rss0_kb']:,} | {m['rss1m_kb']:,} | {m['bytes_per_cell']:.0f} | {m['source']} |")
(out / "summary.md").write_text("\n".join(md) + "\n")
(out / "summary.json").write_text(json.dumps({"impls": pref, "order": order, "ns_per_op": res, "mem": mem}, indent=1))
print("\n".join(md))
