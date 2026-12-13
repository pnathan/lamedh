#!/usr/bin/env python3
"""Parse one profile.sh run: map callgrind parts to workloads, count
instructions and malloc/free calls per part, and write the top self-cost
functions of each part to top/<workload>.txt.

Output TSV: label workload ops instructions mallocs frees
"""
import re
import sys
from pathlib import Path

label, d = sys.argv[1], Path(sys.argv[2])
names = [l.split()[1:3] for l in (d / "stdout.txt").read_text().splitlines() if l.startswith("RESULT")]
(d / "top").mkdir(exist_ok=True)


def scan(path):
    """Total Ir, malloc/free call counts, and self Ir per function.

    Needs --compress-strings=no (each part self-contained). A cost line right
    after `calls=` is the callee's inclusive cost and is not self cost.
    """
    total, calls, self_ir = 0, {"malloc": 0, "free": 0}, {}
    fn, cfn, after_calls = "?", None, False
    for line in path.read_text(errors="replace").splitlines():
        if not line:
            continue
        c = line[0]
        if c.isdigit() or c in "+-*":
            parts = line.split()
            if len(parts) >= 2:
                if after_calls:
                    after_calls = False
                else:
                    self_ir[fn] = self_ir.get(fn, 0) + int(parts[1])
            continue
        if line.startswith("fn="):
            fn = line[3:]
        elif line.startswith("cfn="):
            cfn = line[4:]
        elif line.startswith("calls="):
            n = int(line[6:].split()[0])
            if cfn in ("malloc", "free"):
                calls[cfn] += n
            after_calls = True
        elif line.startswith(("summary:", "totals:")):
            total = int(line.split()[1])
    return total, calls, self_ir


for k, (name, _blk) in enumerate(names):
    part = d / f"cg.out.{k + 2}"
    if not part.exists():
        continue
    ops = int(next(l.split()[3] for l in (d / "stdout.txt").read_text().splitlines()
                   if l.startswith(f"RESULT {name} ")))
    total, calls, self_ir = scan(part)
    print(f"{label}\t{name}\t{ops}\t{total}\t{calls['malloc']}\t{calls['free']}")
    rows = sorted(self_ir.items(), key=lambda kv: -kv[1])[:40]
    (d / "top" / f"{name}.txt").write_text(
        f"{name}: {total:,} Ir total, {total / ops:,.0f} Ir/op, "
        f"{calls['malloc'] / ops:.2f} malloc/op, {calls['free'] / ops:.2f} free/op\n"
        "self Ir      %    function\n" +
        "".join(f"{v:>12,} {100 * v / max(total, 1):5.1f}  {k[:160]}\n" for k, v in rows))
