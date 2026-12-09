# Consing and tree-structure benchmark

Measures how Lamedh handles allocation-heavy list and tree code (cons cells,
persistent trees, symbolic rewriting, association lists vs hash tables,
string/symbol glue, and the drop cost of long lists) against reference
implementations of the same programs.

| column | what runs |
|---|---|
| `lamedh-<ver>` | `lisp/consing.lisp` on a release `lamedh` CLI, plain `DEFUN` throughout (what a user gets by default; none of these functions is typed, so the tree-walker runs them) |
| `sbcl` | the same source as Common Lisp: `sbcl/gen.sh` prepends `sbcl/prelude.lisp` (shims for `while`, `sethash`, non-destructive `sort`, ...) and spells `def` as `defparameter`. No type declarations, default policy |
| `chez` | `chez/consing.ss`, a line-for-line Chez Scheme port |
| `rust` | `rust/`, the same algorithms over a minimal dynamically typed value `V` (16 bytes; `Cons(Rc<(V, V)>)` = one 40-byte allocation per cons). The gap from Lamedh to this column is representation plus interpretation, not algorithm |
| `rust-vec` | the `Vec` / `Box` / `BTreeMap` code a Rust programmer would write instead (only where one exists) |

Every workload returns an integer checksum. `run.sh` first runs every
implementation once and fails loudly if any checksum differs from Lamedh's.

## Workloads

| workload | op = | what it stresses |
|---|---|---|
| `cons-build` | one cons | tail-recursive build of a 200k list |
| `length`, `reverse`, `append`, `mapcar`, `filter`, `fold`, `equal` | one element | stdlib list functions over a 200k list (`reverse`, `filter`, `reduce`, `equal` are Lisp-level in Lamedh's stdlib, `length`/`append`/`mapcar` are builtins) |
| `reverse-lisp` | one element | hand-written accumulator reverse |
| `nth` | one `nth` call | `(nth i l)` for i in 0..999 over a 1000 list |
| `sort`, `msort` | one element | builtin `sort` with `<`, and a hand-written merge sort, of 50k LCG integers |
| `binary-trees` | one node | Benchmarks Game binary-trees shape, max depth 12, cons-cell nodes |
| `bst-insert/lookup/fold` | one insert / lookup / node | persistent unbalanced BST, node = `(key . (left . right))`, 20k LCG keys |
| `rb-insert/lookup` | one insert / lookup | Okasaki red-black tree, node = `(color left key right)` |
| `deriv` | one derivative | Gabriel's DERIV over `(+ (* 3 x x) (* a x x) (* b x) 5)` |
| `simplify` | one simplification | constant folding and identities over n-ary `+`/`*`, input = DERIV of a larger expression |
| `alist-16/256` | one `assoc` | symbol-keyed alists |
| `hash-put/get-sym/int` | one insert / lookup | builtin hash tables, 20k symbol or integer keys |
| `lht-put/get-sym` | one insert / lookup | the pure-Lamedh `LHT` (#478), Lamedh only |
| `intern`, `numstr` | one call | `intern` of existing names; `(concat "K" (number->string i))` |
| `drop-1m` | one dropped cell | releasing a 10^6 list. Refcounted columns time the drop; `sbcl`/`chez` time a full GC after dropping it, which costs the live heap, not the dead list |

## Method

```
cd benchmarks/consing
NEW=/path/lamedh-0.5.0 NEW_LABEL=lamedh-0.5.0 \
OLD=/path/lamedh-0.4.1 OLD_LABEL=lamedh-0.4.1 ROUNDS=5 ./run.sh   # ~20 min
./profile.sh lamedh-0.5.0=/path/lamedh-0.5.0 lamedh-0.4.1=/path/lamedh-0.4.1   # ~30 min
python3 summarize.py results
```

- **Timing (`run.sh`)**: each workload is timed in-process. A block calls it
  until 100 ms have passed; three blocks follow one warm-up call. Each round
  runs every implementation once over the whole suite, in a freshly shuffled
  order, so the cloud box's drift lands on all columns alike. The reported
  figure is the median over rounds of the per-round median block, in ns per op.
  Startup and data setup are outside the timed region.
- **Memory (`run.sh`)**: bytes per live cons cell, from a program holding a
  10^6-element list. Lamedh and Rust: peak RSS difference against an empty list.
  SBCL/Chez preallocate their heap, so they report bytes allocated in-process.
- **Instructions and allocations (`profile.sh`)**: one `valgrind --tool=callgrind`
  run of the one-shot suite per build. One-shot mode precedes each workload with
  `(os-sleep* 0)`, a no-op whose `std::thread::sleep` frame is the
  `--dump-before` cut point, so each profile part holds one workload call.
  `profile_parse.py` reports Ir per op, `malloc`/`free` calls per op, and the
  top self-cost functions per workload (`results/prof/<label>/top/`).
  Instruction counts are deterministic, so they are the low-noise check on the
  timings.

Both Lamedh builds report `lamedh-cli 0.4.1` as their version: the `0.5.0`
branch had not bumped it when this suite was written; `machine.txt` records
the binaries' paths.
