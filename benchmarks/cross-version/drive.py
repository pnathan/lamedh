#!/usr/bin/env python3
"""Interleaved cross-version CLI benchmark driver.

usage: drive.py workloads.tsv out.json [rounds]
workloads.tsv: name<TAB>args, args separated by "|" ({ROOT} = $ROOT)
Env: BIN (dir of lamedh-<ver> binaries), VERSIONS, ROOT, TIMEOUT.
For each workload: one correctness run per version (output captured), then
`rounds` rounds, each running every version once in a shuffled order.
"""
import json, os, random, statistics, subprocess, sys, time

BIN = os.environ.get("BIN", "bin")  # holds lamedh-<version> binaries
VERS = os.environ.get("VERSIONS", "v0.4.0 v0.4.1 v0.5.0").split()
ROOT = os.environ.get("ROOT", ".")  # worktree whose workload files are used
TIMEOUT = float(os.environ.get("TIMEOUT", "180"))


def run(ver, args):
    cmd = [f"{BIN}/lamedh-{ver}"] + args
    t0 = time.perf_counter()
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=TIMEOUT, cwd=ROOT)
    except subprocess.TimeoutExpired:
        return None, "TIMEOUT", -9
    dt = time.perf_counter() - t0
    return dt, p.stdout + ("\n[stderr] " + p.stderr[-400:] if p.returncode else ""), p.returncode


def main():
    wl_file, out_file = sys.argv[1], sys.argv[2]
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 5
    results = json.load(open(out_file)) if os.path.exists(out_file) else {}
    for line in open(wl_file):
        line = line.rstrip("\n")
        if not line or line.startswith("#"):
            continue
        name, argstr = line.split("\t", 1)
        if name in results:
            continue
        args = [a.replace("{ROOT}", ROOT) for a in argstr.split("|") if a]
        rec = {"args": argstr, "out": {}, "rc": {}, "times": {v: [] for v in VERS}}
        for v in VERS:
            dt, out, rc = run(v, args)
            rec["out"][v] = out[-2000:]
            rec["rc"][v] = rc
        ok = [v for v in VERS if rec["rc"][v] == 0]
        for _ in range(rounds):
            order = ok[:]
            random.shuffle(order)
            for v in order:
                dt, out, rc = run(v, args)
                if rc == 0:
                    rec["times"][v].append(dt)
        rec["median"] = {v: (statistics.median(t) if t else None) for v, t in rec["times"].items()}
        outs = {rec["out"][v].strip() for v in ok}
        rec["agree"] = len(outs) <= 1
        results[name] = rec
        json.dump(results, open(out_file, "w"), indent=1)
        m = rec["median"]
        fmt = lambda x: f"{x:8.3f}" if x is not None else "     n/a"
        print(f"{name:34s} " + " ".join(fmt(m[v]) for v in VERS) + ("" if rec["agree"] else "  OUTPUT-DIFFERS"), flush=True)


main()
