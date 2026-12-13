# Benchmark Report — Lamedh 0.4.0 vs 0.4.1 vs 0.5.0

**Date:** 2026-12-11 (third run, on `0.5.0` head e967b83 after the 0.5.1 fold; supersedes the 8d7b49a and 610c3c7 runs)
**Builds:** v0.4.0 (6f4ca4c), v0.4.1 (b1d3819), `0.5.0` head e967b83, each a whole-workspace `cargo build --release`
**Machine:** cloud container, 4 vCPU Intel Xeon @ 2.30 GHz; rustc 1.97.0, gcc/gfortran 13.3, clang 18.1, node 22.23, valgrind 3.22. One host for the whole run.

## Method

- The same (0.5.0) copy of every workload runs on all three binaries, so only the engine differs. Outputs are compared; the only differences are kernel step counts, random sampling and a printed type scheme. `tri-impl` mandel's typed edition does not compile on 0.4.0.
- Each workload runs 5 rounds with the three versions in shuffled order; the median is reported (`benchmarks/cross-version/drive.py`).
- Startup (empty script) is 0.113 s on 0.4.0, 0.213 s on 0.4.1 and **0.029 s** on 0.5.0. Speedups use time net of each version's startup when every version runs at least 0.15 s past it; otherwise gross time. Most examples and small typed kernels are therefore startup comparisons.
- Low-noise check: `valgrind --tool=cachegrind --cache-sim=no` instruction counts, net of each version's empty-script startup.
- The embedder ladder (`benchmarks/embedder/rust`) did not exist at v0.4.0; the v0.4.1 bench was back-ported with the missing-API rungs as n/a. At v0.4.0 typed functions reach only the CLOSURE tier.
- wasm: `benchmarks/wasm/rust` built against each version for `wasm32-wasip1`, run under node; best of 5 per run, median of 5 rounds.
- New in this run: the consing suite (`benchmarks/consing`, 0.4.1 vs 0.5.0; 0.4.0 lacks LHT) and the C/Fortran reference suite (`benchmarks/reference-c-fortran`, 0.5.0 only). Both harnesses now `require` the libraries the smaller default boot (#723) no longer loads.

## Headlines

- **Startup:** 207M instructions for an empty script (0.4.0 1,070M, 0.4.1 1,867M); 0.029 s wall. The full stdlib, loaded explicitly, takes 63 ms native (0.4.0 91 ms, 0.4.1 181 ms).
- **Interpreter:** 2.2x faster than 0.4.0 and 2.3x faster than 0.4.1 (geomean, 11 no-compile kernels). Interpreted ack 2.5x, closures 2.9x, msort 2.7x vs 0.4.1.
- **Typed JIT recursion** is now ahead of 0.4.0: ack 6,621M vs 9,571M instructions (1.45x), fib 6,012M vs 9,743M (1.62x). Typed tailsum is a closed form (≈1M instructions; was 12,902M at 8d7b49a).
- **Realistic workloads:** 2.6x faster than 0.4.1, 3.7x than 0.4.0 (geomean of 7).
- **Consing:** 0.5.0 is 2–3x faster than 0.4.1 on most of 31 list/tree/hash workloads; `equal` 1,489 → 5.7 ns, `reverse` 1,441 → 37 ns, `fold` 1,767 → 115 ns, `numstr` 6,992 → 571 ns.
- **Against C/Fortran:** typed dot64/dot32 match the best native build (1.0x); sieve 1.1x; mandel, saxpy64 and saxpy32 1.3x; prefix 2.2x; fib 8.5x and ack 6.1x (vs gfortran; 5.9x and 2.8x vs gcc).
- **wasm:** stdlib load 70 ms (0.4.1 213 ms); hash and string 2.1x faster than 0.4.1; the list workload runs (traps on 0.4.x).

## Regressions since 8d7b49a (bisected)

**Status (0.5.0 baed817): all three are fixed.** #737 gates the loop reclaim check on whether the loop can allocate (typed while-loop 36 → 30 instructions per iteration, B3 2.1 → 1.6 ns). #738 boxes the typed-list bookkeeping in `Ctx` on first use (raw native call 152 → 131 instructions; B2.5 8.9 → 7.6 ns, F4 2.79 → 2.26 ns, A3.5 26.4 → 24.4 ns; pre-#731 7.1 / 2.24 / 23.5). #739 gives `LispVal` a `#[repr(u64)]` tag: the 1-byte tag with payloads at odd offsets made every copy two overlapping unaligned loads that stalled store forwarding, which instruction counts do not show (A2.6 177 → 125 ns, B1 1,054 → 655 ns, D1 434 → 272 ns, all below their pre-#732 values). The tables below are the e967b83 measurements; they predate these fixes.

Bisected by building every commit between 8d7b49a and e967b83 (the 0.5.1 line before its squash fold), cachegrind for the CLI loop and 5 interleaved embedder rounds over 7 builds.

1. **Typed while-loop, +16% instructions** (31 → 36 per iteration; `jit-scaled-whileloop` 6,205M → 7,202M, now 0.86x of 0.4.1). Cause: #731 (typed cons lists) emits a per-iteration arena reclaim check (load, compare, branch) on every loop `loop_reclaimable` admits, including pure-scalar loops that cannot allocate. #735 adds one more instruction. The same check makes embedder B3 (whole-loop native SDF) 1.6 → 2.1 ns/eval. Fix direction: emit the reclaim only when the loop body can allocate.
2. **Typed membrane calls, +14–32%** from #731: A3.5 23.5 → 26.8 ns, A3.6 11.1 → 13.3, B2.5 7.1 → 9.4, F4 2.25 → 2.72. Likely cause (not profiled): `Ctx` gained three `RefCell<Vec>` and four cell fields that every call builds and drops.
3. **Interpreted embedder calls, +14–28%** from #732 (16-byte `LispVal`, O(1) globals, one-allocation records/cons): A2 252 → 289 ns, A2.6 144 → 177, B1 (interpreted SDF loop) 807 → 1,007 ns/eval, D1 339 → 433 ns/iter. The CLI interpreter suite did not regress (it improved overall), so the cost is specific to the embedding call path or float-heavy interpreted loops. Not yet profiled.

Embedder medians, ns (columns: 8d7b49a; ae09234 and b9c2fca bracket #732 on the 0.5.0 line; 3c53695 and 72ce047 bracket #731 on the 0.5.1 line):

| Rung | 8d7b49a | before #732 | after #732 | before #731 | after #731 | e967b83 |
|---|--:|--:|--:|--:|--:|--:|
| A2 | 255.40 | 252.10 | 288.50 | 254.80 | 254.60 | 287.20 |
| A2.5 | 175.20 | 175.20 | 205.70 | 180.20 | 173.30 | 205.70 |
| A2.6 | 142.20 | 144.10 | 177.30 | 142.50 | 141.90 | 174.70 |
| A3.5 | 22.90 | 23.50 | 23.70 | 23.50 | 26.80 | 26.30 |
| A3.6 | 11.40 | 11.00 | 11.60 | 11.10 | 13.30 | 13.30 |
| B1 | 766.10 | 807.00 | 1006.50 | 764.00 | 761.20 | 1006.70 |
| B2.5 | 6.90 | 7.10 | 7.10 | 7.10 | 9.40 | 8.90 |
| B3 | 1.60 | 1.60 | 1.60 | 1.60 | 2.10 | 2.10 |
| D1 | 331.70 | 338.90 | 433.10 | 328.10 | 328.10 | 421.60 |
| F4 | 2.01 | 2.21 | 2.19 | 2.25 | 2.72 | 2.80 |

## Workload families (geomean speedup of 0.5.0)

| Family | Workloads | 0.5.0 vs 0.4.0 | 0.5.0 vs 0.4.1 |
|---|--:|--:|--:|
| Interpreter (no-compile) | 11 | 2.18x | 2.27x |
| Default (auto-compile) | 11 | 4.73x | 6.02x |
| Typed JIT, small | 7 | 3.53x | 5.83x |
| Typed JIT, scaled | 7 | 3.33x | 2.86x |
| Realistic / classic | 7 | 3.69x | 2.58x |
| Examples | 53 | 3.81x | 6.31x |

Default, typed-small and examples are dominated by startup (gross time). Typed-scaled includes tailsum, which is now a closed form; without it the scaled geomean is lower. The typed `lists` and `msort` kernels (#731) run only on 0.5.0: 0.070 s and 0.098 s gross.

## Selected CLI workloads (median seconds, gross; speedup on the basis above)

| Workload | 0.4.0 s | 0.4.1 s | 0.5.0 s | vs 0.4.0 | vs 0.4.1 |
|---|--:|--:|--:|--:|--:|
| tri/rust-interp/ack | 2.496 | 2.663 | 1.006 | 2.44x | 2.51x |
| tri/rust-interp/closures | 4.507 | 4.884 | 1.657 | 2.70x | 2.87x |
| tri/rust-interp/fib | 3.921 | 4.141 | 2.104 | 1.83x | 1.89x |
| tri/rust-interp/lists | 5.554 | 5.785 | 2.239 | 2.46x | 2.52x |
| tri/rust-interp/mandel | 6.815 | 6.876 | 3.176 | 2.13x | 2.12x |
| tri/rust-interp/msort | 7.348 | 7.519 | 2.710 | 2.70x | 2.72x |
| tri/rust-interp/prefix | 6.232 | 6.567 | 3.302 | 1.87x | 1.94x |
| tri/rust-interp/sieve | 8.277 | 8.214 | 4.617 | 1.78x | 1.74x |
| tri/rust-interp/tailsum | 6.343 | 6.537 | 3.022 | 2.08x | 2.11x |
| tri/rust-interp/whileloop | 4.306 | 4.491 | 2.342 | 1.81x | 1.85x |
| tri/rust-default/fib | 4.106 | 0.254 | 0.055 | 74.22x | 4.60x |
| tri/rust-default/sieve | 0.167 | 8.251 | 0.061 | 2.76x | 136.32x |
| tri/rust-jit-scaled/ack | 0.744 | 1.038 | 0.460 | 1.46x | 1.91x |
| tri/rust-jit-scaled/fib | 0.852 | 0.983 | 0.494 | 1.59x | 1.65x |
| tri/rust-jit-scaled/mandel | n/a | 0.337 | 0.087 | n/a | 3.89x |
| tri/rust-jit-scaled/prefix | 0.406 | 0.344 | 0.097 | 4.17x | 3.53x |
| tri/rust-jit-scaled/sieve | 0.643 | 0.731 | 0.307 | 1.90x | 1.86x |
| tri/rust-jit-scaled/tailsum | 0.398 | 0.739 | 0.029 | 13.81x | 25.66x |
| tri/rust-jit-scaled/whileloop | 2.022 | 0.481 | 0.385 | 5.35x | 0.75x |
| tri/rust-jit/lists | n/a | n/a | 0.070 | n/a | n/a |
| tri/rust-jit/msort | n/a | n/a | 0.098 | n/a | n/a |
| realistic/portable | 2.101 | 0.639 | 0.174 | 12.09x | 3.68x |
| realistic/hashtable | 0.728 | 0.644 | 0.255 | 2.72x | 1.90x |
| realistic/array | 1.810 | 0.450 | 0.081 | 22.48x | 5.59x |
| realistic/jit | 0.997 | 1.111 | 0.508 | 1.85x | 1.87x |
| realistic/optjit | 0.991 | 1.124 | 0.518 | 1.79x | 1.86x |
| fib-sum-25 | 0.402 | 0.507 | 0.183 | 1.88x | 1.91x |
| ex/n-queens | 2.357 | 2.507 | 0.565 | 4.19x | 4.28x |
| ex/lamed-nebula | 1.322 | 1.404 | 0.464 | 2.78x | 2.74x |
The scaled whileloop is faster than 0.4.1 in gross time (startup) but 0.75x in net time; see Regressions.

## Embedder ladder (ns per call / eval / element / sample)

| Rung | Mechanism | 0.4.0 | 0.4.1 | 0.5.0 | 0.5.0 vs Rust |
|---|---|--:|--:|--:|--:|
| A1 | eval_str (string+parse+eval — the game today) | 1260.30 | 1291.40 | 851.20 | 405.33x |
| A2 | pre-parsed form, evaluator::eval | 441.10 | 451.70 | 291.90 | 139.00x |
| A2.5 | call_function (fast-call API, name lookup + apply) | n/a | 389.00 | 208.80 | 99.43x |
| A2.6 | FnHandle::call (fast-call API, pinned symbol) | n/a | 352.00 | 175.80 | 83.71x |
| A3 | typed registry jit_call (NATIVE defun*) | 189.40 | 81.00 | 62.40 | 29.71x |
| A3.5 | JitFnHandle (pinned id, scalar fast path) | n/a | 35.20 | 27.00 | 12.86x |
| A3.6 | JitFnHandle words (Value-free, #427) | n/a | n/a | 13.50 | 6.43x |
| A4 | pure Rust fn | 2.10 | 2.10 | 2.10 | 1.00x |
| B1 | interpreted lisp loop + interpreted kernel | 1881.80 | 1872.50 | 1018.10 | 484.81x |
| B2 | per-sample jit_call into NATIVE defun* | 242.70 | 100.40 | 74.60 | 35.52x |
| B2.5 | per-sample raw native entry (#424) | n/a | 7.90 | 9.10 | 4.33x |
| B3 | whole loop NATIVE (one jit_call) | 54.80 | 3.90 | 2.10 | 1.00x |
| B3.5 | whole loop NATIVE, non-inlined leaf call (#438) | n/a | n/a | 3.40 | 1.62x |
| B4 | pure Rust loop | 2.10 | 2.10 | 2.10 | 1.00x |
| C1 | defun* NATIVE dot over typed arrays | 28.10 | 2.80 | 0.54 | 1.02x |
| C2 | pure Rust iterator dot | 1.00 | 1.00 | 0.53 | 1.00x |
| C3 | NATIVE dot over float32 arrays | n/a | n/a | 0.52 | 0.98x |
| C4 | pure Rust sequential f32 dot | n/a | n/a | 0.51 | 0.96x |
| D1 | interpreted loop + untyped host builtin | n/a | n/a | 446.80 | 171.85x |
| D2 | whole loop NATIVE + typed host intrinsic (#430) | n/a | n/a | 2.20 | 0.85x |
| D3 | pure Rust loop | n/a | n/a | 2.60 | 1.00x |
| E1 | NATIVE defun* fill loop, one thread (before) | n/a | n/a | 1.73 | 0.89x |
| E2 | par-fill! over sealed SDF-AT (after) | n/a | n/a | 0.68 | 0.35x |
| E3 | pure Rust fill loop, one thread | n/a | n/a | 1.95 | 1.00x |
| E4 | pure Rust rayon fill, 4 thread(s) | n/a | n/a | 0.72 | 0.37x |
| F1 | one thread, one world, Lisp slab fn | n/a | n/a | 6.83 | 6.50x |
| F3 | world per worker thread, Lisp slab fn | n/a | n/a | 1.74 | 1.66x |
| F4 | shared NativeFnHandle, per-sample call_f3 | n/a | n/a | 3.14 | 2.99x |
| F5 | pure Rust, same threads | n/a | n/a | 1.05 | 1.00x |
## Instruction counts (cachegrind, millions, net of startup; the startup row is gross)

| Workload | 0.4.0 M | 0.4.1 M | 0.5.0 M | vs 0.4.0 | vs 0.4.1 |
|---|--:|--:|--:|--:|--:|
| startup | 1,070 | 1,867 | 207 | 5.18x | 9.04x |
| interp-fib22 | 364 | 395 | 184 | 1.98x | 2.15x |
| interp-closures6 | 5,170 | 5,532 | 1,830 | 2.82x | 3.02x |
| realistic-portable-3 | 2,277 | 495 | 171 | 13.35x | 2.90x |
| realistic-array-3 | 1,989 | 267 | 64 | 31.16x | 4.19x |
| realistic-hashtable-6 | 736 | 548 | 250 | 2.95x | 2.19x |
| fib-sum-18 | 108 | 119 | 55 | 1.96x | 2.15x |
| ex-binary-search-tree | 1,705 | 1,411 | 78 | 21.89x | 18.12x |
| ex-text-stats | 7,601 | 4,592 | 1,356 | 5.60x | 3.39x |
| ex-brainfuck | 688 | 710 | 255 | 2.70x | 2.79x |
| interp-ack36 | 1,426 | 1,533 | 609 | 2.34x | 2.52x |
| jit-scaled-ack | 9,571 | 13,152 | 6,621 | 1.45x | 1.99x |
| jit-scaled-fib | 9,743 | 11,642 | 6,012 | 1.62x | 1.94x |
| jit-scaled-tailsum | 6,600 | 12,904 | 1 | 5461.33x | 10677.20x |
| jit-scaled-sieve | 3,946 | 2,439 | 1,798 | 2.19x | 1.36x |
| jit-scaled-whileloop | 11,801 | 6,205 | 7,202 | 1.64x | 0.86x |
| default-sieve | 400 | 93,165 | 180 | 2.22x | 517.61x |
## wasm32 (node WASI) and native interpreter harness (ms)

| Target | Workload | 0.4.0 ms | 0.4.1 ms | 0.5.0 ms |
|---|---|--:|--:|--:|
| native | fib | 30.94 | 3.09 | 3.13 |
| native | hash | 49.39 | 48.74 | 23.42 |
| native | list | 20.28 | 20.70 | 5.52 |
| native | loop | 8.24 | 8.32 | 0.00 |
| native | prelude | 11.15 | 13.18 | 6.94 |
| native | stdlib | 91.21 | 180.55 | 62.86 |
| native | string | 2.42 | 2.38 | 1.19 |
| wasm | fib | 32.88 | 5.82 | 5.83 |
| wasm | hash | 48.95 | 49.64 | 23.14 |
| wasm | list | n/a | n/a | 5.35 |
| wasm | loop | 17.45 | 17.56 | 0.00 |
| wasm | prelude | 14.56 | 17.09 | 9.08 |
| wasm | stdlib | 107.98 | 212.62 | 70.45 |
| wasm | string | 2.64 | 2.84 | 1.31 |
`loop` is 0.00 ms on 0.5.0 because the closed-form pass (#730) removes the loop. wasm `list` traps on 0.4.x (recursive `LispVal` drop, fixed by #663).

## Consing suite (ns per operation, median of 5 interleaved rounds)

| Workload | 0.4.1 | 0.5.0 | Rust (dynamic values) | 0.5.0 vs 0.4.1 |
|---|--:|--:|--:|--:|
| cons-build | 869 | 345 | 41.5 | 2.5x |
| length | 7.1 | 3.9 | 4.7 | 1.8x |
| reverse | 1,441 | 37.4 | 44.0 | 38.5x |
| reverse-lisp | 1,627 | 406 | 43.2 | 4.0x |
| append | 106 | 56.3 | 102 | 1.9x |
| mapcar | 345 | 155 | 91.2 | 2.2x |
| filter | 2,700 | 704 | 42.4 | 3.8x |
| fold | 1,767 | 115 | 3.5 | 15.4x |
| nth | 1,581 | 1,137 | 646 | 1.4x |
| sort | 2,012 | 549 | 62.1 | 3.7x |
| msort | 71,113 | 24,438 | 2,934 | 2.9x |
| equal | 1,489 | 5.7 | 5.6 | 261.2x |
| binary-trees | 1,638 | 688 | 35.3 | 2.4x |
| bst-insert | 52,968 | 17,880 | 1,757 | 3.0x |
| bst-lookup | 30,131 | 10,142 | 276 | 3.0x |
| bst-fold | 2,777 | 784 | 39.8 | 3.5x |
| rb-insert | 168,883 | 59,913 | 3,708 | 2.8x |
| rb-lookup | 37,610 | 10,083 | 582 | 3.7x |
| deriv | 122,579 | 45,408 | 1,802 | 2.7x |
| simplify | 579,921 | 224,868 | 7,085 | 2.6x |
| alist-16 | 1,340 | 581 | 23.3 | 2.3x |
| alist-256 | 1,565 | 810 | 217 | 1.9x |
| hash-put-sym | 1,357 | 587 | 28.1 | 2.3x |
| hash-get-sym | 1,251 | 503 | 9.1 | 2.5x |
| hash-put-int | 1,294 | 529 | 30.6 | 2.4x |
| hash-get-int | 1,202 | 480 | 11.2 | 2.5x |
| intern | 1,329 | 675 | 31.9 | 2.0x |
| numstr | 6,992 | 571 | 43.8 | 12.2x |
| drop-1m | 174 | 23.4 | 30.1 | 7.4x |
| lht-put-sym | 37,954 | 14,646 | n/a | 2.6x |
| lht-get-sym | 10,007 | 4,558 | n/a | 2.2x |

The builtin `reverse` and `drop-1m` now beat the dynamic-value Rust column. 0.4.0 has no LHT, so it is not in this suite.

## C/Fortran reference suite (0.5.0 only; median kernel time)

Ceiling = fastest precise native build that runs the algorithm (gcc, clang, gfortran, rust). Intel compilers are not installed on this box.

| Kernel | lamedh interp | lamedh default | lamedh typed | rust | gcc | clang | gfortran | best lamedh / ceiling |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| fib | 2.07 s | 25.38 ms | 25.16 ms | 4.98 ms | 4.30 ms | 4.94 ms | 2.97 ms | 8.5× |
| ack | 990.73 ms | 5.68 ms | 5.75 ms | 2.11 ms | 2.05 ms | 2.09 ms | 936.0 µs | 6.1× |
| tailsum | 2.99 s | 0.9 µs | 0.8 µs | 0.1 µs* | 748.5 µs | 0.1 µs* | 746.5 µs | 0.0× |
| sieve | 4.59 s | 26.45 ms | 27.44 ms | 24.80 ms | 24.47 ms | 25.32 ms | 24.48 ms | 1.1× |
| prefix | 3.23 s | 6.45 ms | 6.47 ms | 8.77 ms | 3.10 ms | 2.95 ms | 3.07 ms | 2.2× |
| mandel | 3.17 s | 7.79 ms | 7.78 ms | 6.00 ms | 7.13 ms | 6.90 ms | 7.15 ms | 1.3× |
| dot64 | 3.57 s | 3.58 ms | 3.54 ms | 3.46 ms | 3.48 ms | 3.49 ms | 3.55 ms | 1.0× |
| dot32 | 3.89 s | 3.48 ms | 3.49 ms | 3.50 ms | 3.61 ms | 3.46 ms | 3.52 ms | 1.0× |
| saxpy64 | 3.90 s | 1.91 ms | 1.78 ms | 1.45 ms | 1.42 ms | 1.41 ms | 1.57 ms | 1.3× |
| saxpy32 | 4.31 s | 980.8 µs | 879.9 µs | 720.3 µs | 734.7 µs | 701.6 µs | 759.6 µs | 1.3× |
| lists | 2.19 s | 2.22 s | — | 142.24 ms | 7.04 ms | 8.34 ms | — | 311× |
| msort | 2.71 s | 2.65 s | — | 245.18 ms | 16.12 ms | 16.24 ms | — | 164× |

tailsum is a closed form in lamedh (#730), clang and rust. This suite has no typed edition of lists and msort, so they run interpreted; the typed (#731) editions are in the CLI table above. fib and ack call overhead remains the largest gap among compiled kernels (334.9M vs gcc 57.0M instructions per fib call).
