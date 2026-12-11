#!/usr/bin/env python3
"""Run lamedh (interpreter, default tier, typed tier) against Rust, C and
Fortran reference builds of the same kernels. Run ./build.sh first.

Phases:
  1. correctness: every cell once; outputs must agree with the reference
     value (the C/gcc output), numerically for float kernels.
  2. timing: ROUNDS rounds; every round runs every cell once, cells in a
     fresh random order (interleaved), each process timing REPS in-process
     calls of the kernel and reporting their median. The cell value is the
     median over rounds.
  3. instructions: cachegrind (native columns rebuilt for AVX2 in build/cg/,
     as valgrind cannot decode AVX-512), net of a setup-only run, for every cell whose
     kernel takes under CG_LIMIT seconds natively (interpreter cells skipped).

Writes results/raw.json and results/summary.md.
Usage: run.py [ROUNDS] [--no-cachegrind] [--only k1,k2]
       run.py --cachegrind-only   (resume phase 3 from results/raw.json)
       run.py --summarize
"""
import json, os, random, re, resource, statistics, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
B = os.path.join(HERE, "build")
LAMEDH = os.path.join(HERE, "..", "..", "target", "release", "lamedh")
BENCH = os.path.join(HERE, "lisp", "bench.lisp")

KERNELS = ["fib", "ack", "tailsum", "sieve", "prefix", "mandel",
           "dot64", "dot32", "saxpy64", "saxpy32", "lists", "msort"]
NO_FORTRAN = {"lists", "msort"}
LISP_COLS = ["lamedh-interp", "lamedh-default", "lamedh-typed"]
# Columns that count toward the ceiling: IEEE, no FMA contraction.
PRECISE = ["rust", "gcc", "clang", "icx", "gfortran", "ifx"]
FAST = ["icx-fast", "ifx-fast"]  # Intel default -fp-model=fast; shown, not ceiling
FORTRAN = {"gfortran", "ifx", "ifx-fast"}
# Algorithm substitutions found by reading the generated code; such a cell
# does not execute the benchmark's algorithm and is not a ceiling.
SUBST = {("fib", "icx"): "memoized (icx emits .Lfib.cached)",
         ("fib", "icx-fast"): "memoized (icx emits .Lfib.cached)"}
CLOSED_FORM_NS = 100_000  # tailsum under 0.1 ms = closed-form sum, not a loop
CG_LIMIT = 1.5

def unlimited_stack():
    resource.setrlimit(resource.RLIMIT_STACK, (resource.RLIM_INFINITY, resource.RLIM_INFINITY))

def interp_file(k):
    os.makedirs(os.path.join(B, "interp"), exist_ok=True)
    src = open(os.path.join(HERE, "lisp", "untyped", k + ".lisp")).read()
    names = re.findall(r"^\(defun (\S+)", src, re.M)
    out = os.path.join(B, "interp", k + ".lisp")
    with open(out, "w") as f:
        f.write("(declaim (no-compile %s))\n%s" % (" ".join(names), src))
    return out

def cmd(col, k, reps, extra=(), cg=False):
    reps = str(reps)
    if col == "lamedh-typed":
        f = os.path.join(HERE, "lisp", "typed", k + ".lisp")
        return [LAMEDH, "-i", BENCH, f, reps, *extra] if os.path.exists(f) else None
    if col == "lamedh-default":
        return [LAMEDH, "-i", BENCH, os.path.join(HERE, "lisp", "untyped", k + ".lisp"), reps, *extra]
    if col == "lamedh-interp":
        return [LAMEDH, "-i", BENCH, interp_file(k), reps, *extra]
    if col in FORTRAN and k in NO_FORTRAN:
        return None
    exe = os.path.join(B, "cg", col) if cg else os.path.join(B, col)
    return [exe, k, reps, *extra] if os.path.exists(exe) else None

def run(c):
    p = subprocess.run(c, capture_output=True, text=True, preexec_fn=unlimited_stack, timeout=900)
    line = [l for l in p.stdout.splitlines() if l.strip()]
    if p.returncode != 0 or not line:
        raise RuntimeError("%s failed (%d): %s %s" % (" ".join(c), p.returncode, p.stdout[-300:], p.stderr[-500:]))
    f = line[-1].split()
    return {"result": f[1], "median_ns": int(f[2]), "min_ns": int(f[3]), "tiers": f[4:]}

def num(s):
    s = s.replace("f0", "")
    try:
        return float(s)
    except ValueError:
        return s

def cachegrind_ir(c):
    p = subprocess.run(["valgrind", "--tool=cachegrind", "--cache-sim=no", "--main-stacksize=1073741824",
                        "--cachegrind-out-file=/dev/null", *c],
                       capture_output=True, text=True, preexec_fn=unlimited_stack, timeout=3600)
    m = re.search(r"I\s+refs:\s+([\d,]+)", p.stderr)
    if p.returncode != 0 or not m:
        raise RuntimeError("cachegrind failed: " + p.stderr[-400:])
    return int(m.group(1).replace(",", ""))

def main():
    args = sys.argv[1:]
    rounds = int(args[0]) if args and args[0].isdigit() else 5
    do_cg = "--no-cachegrind" not in args
    kernels = KERNELS
    if "--only" in args:
        kernels = args[args.index("--only") + 1].split(",")
    cols = LISP_COLS + PRECISE + FAST
    cells = [(k, c) for k in kernels for c in cols if cmd(c, k, 1)]
    path = os.path.join(HERE, "results", "raw.json")
    old = json.load(open(path)) if "--only" in args and os.path.exists(path) else None
    partial = path + ".partial" if old else path
    raw = {"cells": {}, "host": subprocess.run(["lscpu"], capture_output=True, text=True).stdout,
           "compilers": open(os.path.join(B, "compilers.txt")).read(), "rounds": rounds}

    # 1. correctness + rep calibration
    ref = {}
    for k, c in cells:
        t = time.time()
        r = run(cmd(c, k, 1))
        wall = time.time() - t
        reps = max(1, min(11, int(1.5e9 / max(r["median_ns"], 1))))
        raw["cells"]["%s/%s" % (k, c)] = {"kernel": k, "col": c, "result": r["result"],
                                          "tiers": r["tiers"], "reps": reps, "rounds": [],
                                          "first_wall_s": wall}
        if c == "gcc":
            ref[k] = r["result"]
        print("check %-8s %-15s %-16s %s" % (k, c, r["result"], " ".join(r["tiers"])), flush=True)
    for cell in raw["cells"].values():
        cell["ok"] = num(cell["result"]) == num(ref[cell["kernel"]])

    # 2. interleaved timing
    for rd in range(rounds):
        order = cells[:]
        random.shuffle(order)
        for k, c in order:
            cell = raw["cells"]["%s/%s" % (k, c)]
            r = run(cmd(c, k, cell["reps"]))
            cell["rounds"].append(r["median_ns"])
        print("round %d/%d done" % (rd + 1, rounds), flush=True)
        json.dump(raw, open(partial, "w"), indent=1)
    for cell in raw["cells"].values():
        cell["median_ns"] = statistics.median(cell["rounds"])
        cell["spread"] = (max(cell["rounds"]) - min(cell["rounds"])) / cell["median_ns"] if cell["median_ns"] else 0

    # 3. cachegrind, net of setup-only
    if do_cg:
        for (k, c) in cells:
            cell = raw["cells"]["%s/%s" % (k, c)]
            if c == "lamedh-interp" or cell["median_ns"] > CG_LIMIT * 1e9:
                continue
            full = cachegrind_ir(cmd(c, k, 2, cg=True))
            base = cachegrind_ir(cmd(c, k, 2, ("setup-only",), cg=True))
            cell["ir"] = (full - base) // 2
            print("ir %-8s %-15s %d" % (k, c, cell["ir"]), flush=True)
            json.dump(raw, open(partial, "w"), indent=1)
    if old:
        old["cells"].update(raw["cells"])
        raw = old
        kernels = sorted({c["kernel"] for c in raw["cells"].values()}, key=KERNELS.index)
    json.dump(raw, open(os.path.join(HERE, "results", "raw.json"), "w"), indent=1)
    summarize(raw, kernels)

def fmt_t(ns):
    if ns >= 1e9: return "%.2f s" % (ns / 1e9)
    if ns >= 1e6: return "%.2f ms" % (ns / 1e6)
    return "%.1f µs" % (ns / 1e3)

def fmt_ir(ir):
    if ir is None: return ""
    if ir >= 1e9: return "%.2fG" % (ir / 1e9)
    if ir >= 1e6: return "%.1fM" % (ir / 1e6)
    return "%.0fK" % (ir / 1e3)

def summarize(raw, kernels):
    C = raw["cells"]
    cols = LISP_COLS + PRECISE + FAST
    def flag(k, c):
        cell = C.get("%s/%s" % (k, c))
        if not cell: return None
        if not cell["ok"]: return "wrong result " + cell["result"]
        if (k, c) in SUBST: return SUBST[(k, c)]
        if k == "tailsum" and cell["median_ns"] < CLOSED_FORM_NS and not c.startswith("lamedh"):
            return "closed form (no loop)"
        return None
    out = ["# lamedh vs Rust, C and Fortran: results", "",
           "Generated by `run.py` (%d interleaved rounds; cell = median over rounds of the in-process median)." % raw["rounds"], "",
           "Compilers:", "", "```", raw["compilers"].strip(), "```", ""]
    # ceiling
    ceil = {}
    for k in kernels:
        best = None
        for c in PRECISE:
            cell = C.get("%s/%s" % (k, c))
            if cell and not flag(k, c) and (best is None or cell["median_ns"] < best[1]):
                best = (c, cell["median_ns"])
        ceil[k] = best
    out += ["## Kernel time (median)", "",
            "`*` = excluded from the ceiling (see notes). Ceiling = fastest precise native column that runs the algorithm.", "",
            "| kernel | " + " | ".join(cols) + " | ceiling |", "|---|" + "---:|" * (len(cols) + 1)]
    notes = []
    for k in kernels:
        row = []
        for c in cols:
            cell = C.get("%s/%s" % (k, c))
            if not cell:
                row.append("—"); continue
            f = flag(k, c)
            s = fmt_t(cell["median_ns"]) + ("*" if f else "")
            if f: notes.append("- %s / %s: %s" % (k, c, f))
            if c.startswith("lamedh") and cell["tiers"] and any(t != "NATIVE" for t in cell["tiers"]):
                if c != "lamedh-interp": s += " (" + ",".join(t.lower() if t != "()" else "interp" for t in cell["tiers"]) + ")"
            row.append(s)
        row.append("%s (%s)" % (fmt_t(ceil[k][1]), ceil[k][0]) if ceil[k] else "—")
        out.append("| %s | %s |" % (k, " | ".join(row)))
    out += [""] + sorted(set(notes)) + [""]
    # ratios
    out += ["## lamedh / ceiling (time ratio; 1.0 = matches the best precise native build)", "",
            "| kernel | interp | default | typed | best lamedh | Rust / ceiling | Intel fast-fp / ceiling |",
            "|---|---:|---:|---:|---:|---:|---:|"]
    gaps = []
    for k in kernels:
        if not ceil[k]: continue
        cv = ceil[k][1]
        r = {}
        for c in LISP_COLS:
            cell = C.get("%s/%s" % (k, c))
            r[c] = cell["median_ns"] / cv if cell else None
        best = min(v for v in r.values() if v)
        rust = C.get("%s/rust" % k)
        fast = [C.get("%s/%s" % (k, c)) for c in FAST]
        fast = [x for x in fast if x and x["ok"] and (k, x["col"]) not in SUBST]
        f = lambda v: "—" if v is None else ("%.1f×" % v if v < 100 else "%.0f×" % v)
        out.append("| %s | %s | %s | %s | **%s** | %s | %s |" % (
            k, f(r["lamedh-interp"]), f(r["lamedh-default"]), f(r["lamedh-typed"]), f(best),
            f(rust["median_ns"] / cv) if rust and not flag(k, "rust") else "*",
            f(min(x["median_ns"] for x in fast) / cv) if fast else "*"))
        gaps.append((best, k))
    out += ["", "## Ranked gap (best lamedh tier / ceiling, largest first)", ""]
    for g, k in sorted(gaps, reverse=True):
        out.append("- %s: %.1f×" % (k, g))
    # instructions
    out += ["", "## Instructions per kernel call (cachegrind, net of a setup-only run)", "",
            "| kernel | " + " | ".join(c for c in cols if c != "lamedh-interp") + " |",
            "|---|" + "---:|" * (len(cols) - 1)]
    for k in kernels:
        row = []
        for c in cols:
            if c == "lamedh-interp": continue
            cell = C.get("%s/%s" % (k, c))
            row.append(fmt_ir(cell.get("ir")) if cell else "—")
        out.append("| %s | %s |" % (k, " | ".join(row)))
    out += ["", "## Round-to-round spread ((max-min)/median), cells above 15%", ""]
    for key, cell in sorted(C.items()):
        if cell.get("spread", 0) > 0.15:
            out.append("- %s: %.0f%%" % (key, 100 * cell["spread"]))
    open(os.path.join(HERE, "results", "summary.md"), "w").write("\n".join(out) + "\n")
    print("\n".join(out))

def cachegrind_only():
    """Resume phase 3 from results/raw.json (cells that already have "ir" are kept)."""
    path = os.path.join(HERE, "results", "raw.json")
    raw = json.load(open(path))
    for cell in raw["cells"].values():
        k, c = cell["kernel"], cell["col"]
        if (cell.get("ir", -1) > 1000) or c == "lamedh-interp" or cell["median_ns"] > CG_LIMIT * 1e9:
            continue
        try:
            full = cachegrind_ir(cmd(c, k, 2, cg=True))
            base = cachegrind_ir(cmd(c, k, 2, ("setup-only",), cg=True))
        except RuntimeError as e:
            print("ir %-8s %-15s FAILED %s" % (k, c, str(e)[-200:]), flush=True)
            continue
        cell["ir"] = (full - base) // 2
        print("ir %-8s %-15s %d" % (k, c, cell["ir"]), flush=True)
        json.dump(raw, open(path, "w"), indent=1)
    summarize(raw, sorted({c["kernel"] for c in raw["cells"].values()}, key=KERNELS.index))

if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--cachegrind-only":
        cachegrind_only()
    elif len(sys.argv) > 1 and sys.argv[1] == "--summarize":
        raw = json.load(open(os.path.join(HERE, "results", "raw.json")))
        summarize(raw, sorted({c["kernel"] for c in raw["cells"].values()}, key=KERNELS.index))
    else:
        main()
