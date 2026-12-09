# Benchmark Report — Lamedh 0.4.0 vs 0.4.1 vs 0.5.0 candidate

**Date:** 2026-12-09
**Builds:** v0.4.0 (6f4ca4c), v0.4.1 (b1d3819), `0.5.0` branch head 610c3c7, each `cargo build --release -p lamedh-cli`
**Machine:** cloud container, 4 vCPU Intel Xeon @ 2.30 GHz; rustc 1.97.0, node 22.23, valgrind 3.22

## Method

- The same (0.5.0) copy of every workload runs on all three binaries, so only the engine differs. Outputs are compared; the only differences are kernel step counts, random sampling and a printed type scheme.
- The box is noisy: each workload runs 5 rounds with the three versions in shuffled order, and the median is reported (`benchmarks/cross-version/drive.py`).
- Startup (stdlib load) is ~0.2–0.3 s on 0.4.1/0.5.0 and ~0.12–0.16 s on 0.4.0. Speedups use time net of each version's startup when every version runs at least 0.15 s past it; otherwise gross time.
- The container restarted mid-run onto a faster host. Every comparison is within one host; startup is subtracted with that host's value.
- Low-noise check: `valgrind --tool=cachegrind --cache-sim=no` instruction counts, net of each version's empty-script startup.
- The embedder ladder (`benchmarks/embedder/rust`) did not exist at v0.4.0; the v0.4.1 bench was back-ported with the missing-API rungs as n/a. At v0.4.0 the typed functions only reach the CLOSURE tier, so its A3/B2/B3/C1 numbers are closure-tier.
- wasm: `benchmarks/wasm/rust` (from 0.5.0) built against each version for `wasm32-wasip1`, run under node; best of 5 per run, median of 5 rounds.

## Headlines

- **Interpreter:** 0.5.0 is 1.45x faster than 0.4.1 and 1.30x faster than 0.4.0 (geomean, 11 no-compile kernels); cachegrind agrees (1.3–1.6x fewer instructions).
- **Native tier, embedder view:** whole-loop native SDF (B3) 58.8 → 3.9 → 1.6 ns/eval (pure Rust 2.1); typed f64 dot (C1) 32 → 3.0 → 0.52 ns/elem (= Rust); typed membrane call (A3) 187 → 82 → 71 ns, Value-free handle (A3.6) 11.8 ns.
- **wasm:** the 10k-element list workload traps (stack overflow in recursive `LispVal` drop) on 0.4.0/0.4.1 and runs on 0.5.0; hash and string work are 1.2–1.3x faster.

## Regressions still open in 0.5.0

1. **Startup.** Empty-script cost went 1,069M → 1,865M instructions from 0.4.0 to 0.4.1 (native stdlib load 91 → 182 ms); 0.5.0 is 1,774M / 176 ms. Every short script pays it, so most examples are slower than 0.4.0 in wall time. Tracked in #702.
2. **Self-recursive typed native code.** For identical typed IR, the scaled `defun-typed` ack/fib/tailsum kernels execute 1.2–2x more instructions since 0.4.1 (tailsum 6,602M → 12,900M net). Tracked in #704; cause is the `jit_resolve_pending_tail` FFI call after every non-leaf native call, fixed in PR #710 (not in 610c3c7).
3. **Auto-compile coverage.** The untyped `tri-impl` sieve compiled NATIVE in 0.4.0 and is interpreted since 0.4.1 (`if branches disagree: Bool vs Int64` for an `if` in statement position): 0.30 s → 9.7 s. Tracked in #699.
4. **Packaging.** `cargo build -p lamedh-cli` (and so presumably `cargo install lamedh-cli`) builds the library without `concurrency`/`parallel`; `spawn-thread` is unbound and `examples/sandbox-fuel` fails on all three versions. Not yet filed.

## Workload families (geomean speedup of 0.5.0)

| Family | Workloads | 0.5.0 vs 0.4.0 | 0.5.0 vs 0.4.1 |
|---|--:|--:|--:|
| Interpreter (no-compile) | 11 | 1.30x | 1.45x |
| Default (auto-compile) | 11 | 0.96x | 1.25x |
| Typed JIT, small | 7 | 0.61x | 1.01x |
| Typed JIT, scaled | 7 | 1.37x | 1.05x |
| Examples | 53 | 0.67x | 1.10x |
| Realistic / classic | 7 | 1.97x | 1.33x |

## Selected CLI workloads (median seconds, gross)

| Kernel | 0.4.0 s | 0.4.1 s | 0.5.0 s | vs 0.4.0 | vs 0.4.1 |
|---|--:|--:|--:|--:|--:|
| tri/rust-interp/ack | 3.453 | 4.006 | 2.507 | 1.49x | 1.68x |
| tri/rust-interp/closures | 6.443 | 7.317 | 4.572 | 1.47x | 1.64x |
| tri/rust-interp/fib | 5.626 | 6.534 | 4.537 | 1.29x | 1.47x |
| tri/rust-interp/lists | 7.572 | 8.519 | 5.607 | 1.40x | 1.55x |
| tri/rust-interp/mandel | 9.547 | 10.720 | 8.218 | 1.19x | 1.32x |
| tri/rust-interp/msort | 10.168 | 11.296 | 7.523 | 1.39x | 1.52x |
| tri/rust-interp/prefix | 9.428 | 10.552 | 8.108 | 1.19x | 1.31x |
| tri/rust-interp/sieve | 11.499 | 12.701 | 9.131 | 1.28x | 1.40x |
| tri/rust-interp/strings | 0.569 | 0.729 | 0.649 | 1.17x | 1.24x |
| tri/rust-interp/tailsum | 8.730 | 10.268 | 6.837 | 1.31x | 1.53x |
| tri/rust-interp/whileloop | 6.196 | 6.932 | 5.308 | 1.21x | 1.33x |
| tri/rust-default/fib | 5.504 | 0.375 | 0.390 | 14.11x | 0.96x |
| tri/rust-default/sieve | 0.300 | 13.431 | 9.713 | 0.03x | 1.38x |
| tri/rust-jit-scaled/ack | 2.369 | 3.140 | 3.141 | 0.78x | 1.00x |
| tri/rust-jit-scaled/fib | 1.368 | 1.823 | 1.770 | 0.82x | 1.04x |
| tri/rust-jit-scaled/mandel | n/a | 0.498 | 0.410 | n/ax | 1.21x |
| tri/rust-jit-scaled/prefix | 0.629 | 0.489 | 0.505 | 2.29x | 0.94x |
| tri/rust-jit-scaled/sieve | 0.957 | 1.084 | 0.957 | 1.21x | 1.20x |
| tri/rust-jit-scaled/tailsum | 1.067 | 1.537 | 1.641 | 0.68x | 0.92x |
| tri/rust-jit-scaled/whileloop | 2.734 | 0.795 | 0.762 | 5.57x | 1.08x |
| realistic/portable | 2.137 | 0.682 | 0.518 | 6.48x | 1.50x |
| realistic/hashtable | 0.713 | 0.722 | 0.572 | 1.62x | 1.39x |
| realistic/array | 1.816 | 0.450 | 0.372 | 10.28x | 1.41x |
| realistic/jit | 0.973 | 1.172 | 1.004 | 1.07x | 1.20x |
| realistic/optjit | 0.993 | 1.193 | 1.050 | 1.03x | 1.16x |

## Embedder ladder (ns per call / eval / element / sample)

| Rung | Mechanism | 0.4.0 | 0.4.1 | 0.5.0 | 0.5.0 vs Rust |
|---|---|--:|--:|--:|--:|
| A1 | eval_str (string+parse+eval — the game today) | 1274.90 | 1307.30 | 1211.90 | 577.10x |
| A2 | pre-parsed form, evaluator::eval | 440.10 | 454.90 | 340.60 | 162.19x |
| A2.5 | call_function (fast-call API, name lookup + apply) | n/a | 445.00 | 244.80 | 116.57x |
| A2.6 | FnHandle::call (fast-call API, pinned symbol) | n/a | 362.10 | 216.90 | 103.29x |
| A3 | typed registry jit_call (NATIVE defun*) | 186.60 | 82.40 | 71.40 | 34.00x |
| A3.5 | JitFnHandle (pinned id, scalar fast path) | n/a | 35.70 | 23.40 | 11.14x |
| A3.6 | JitFnHandle words (Value-free, #427) | n/a | n/a | 11.80 | 5.62x |
| A4 | pure Rust fn | 2.10 | 2.10 | 2.10 | 1.00x |
| B1 | interpreted lisp loop + interpreted kernel | 1937.60 | 2053.20 | 1347.30 | 641.57x |
| B2 | per-sample jit_call into NATIVE defun* | 273.10 | 104.20 | 85.20 | 40.57x |
| B2.5 | per-sample raw native entry (#424) | n/a | 8.00 | 6.60 | 3.14x |
| B3 | whole loop NATIVE (one jit_call) | 58.80 | 3.90 | 1.60 | 0.76x |
| B3.5 | whole loop NATIVE, non-inlined leaf call (#438) | n/a | n/a | 3.40 | 1.62x |
| B4 | pure Rust loop | 2.20 | 2.10 | 2.10 | 1.00x |
| C1 | defun* NATIVE dot over typed arrays | 32.00 | 3.00 | 0.52 | 1.00x |
| C2 | pure Rust iterator dot | 1.00 | 0.90 | 0.52 | 1.00x |
| C3 | NATIVE dot over float32 arrays | n/a | n/a | 0.56 | 1.08x |
| C4 | pure Rust sequential f32 dot | n/a | n/a | 0.51 | 0.98x |
| D1 | interpreted loop + untyped host builtin | n/a | n/a | 540.70 | 207.96x |
| D2 | whole loop NATIVE + typed host intrinsic (#430) | n/a | n/a | 2.10 | 0.81x |
| D3 | pure Rust loop | n/a | n/a | 2.60 | 1.00x |
| E1 | NATIVE defun* fill loop, one thread (before) | n/a | n/a | 1.68 | 0.83x |
| E2 | par-fill! over sealed SDF-AT (after) | n/a | n/a | 0.85 | 0.42x |
| E3 | pure Rust fill loop, one thread | n/a | n/a | 2.03 | 1.00x |
| E4 | pure Rust rayon fill, 4 thread(s) | n/a | n/a | 0.78 | 0.38x |
| F1 | one thread, one world, Lisp slab fn | n/a | n/a | 7.47 | 5.57x |
| F3 | world per worker thread, Lisp slab fn | n/a | n/a | 1.84 | 1.37x |
| F4 | shared NativeFnHandle, per-sample call_f3 | n/a | n/a | 2.63 | 1.96x |
| F5 | pure Rust, same threads | n/a | n/a | 1.34 | 1.00x |

## Instruction counts (cachegrind, millions, net of startup)

| Workload | 0.4.0 M | 0.4.1 M | 0.5.0 M | vs 0.4.0 | vs 0.4.1 |
|---|--:|--:|--:|--:|--:|
| startup | 1,069 | 1,865 | 1,774 | 0.60x | 1.05x |
| interp-fib22 | 365 | 403 | 267 | 1.37x | 1.51x |
| interp-closures6 | 5,169 | 5,621 | 3,441 | 1.50x | 1.63x |
| realistic-portable-3 | 2,278 | 503 | 378 | 6.02x | 1.33x |
| realistic-array-3 | 1,987 | 271 | 203 | 9.78x | 1.33x |
| realistic-hashtable-6 | 736 | 557 | 453 | 1.63x | 1.23x |
| fib-sum-18 | 109 | 121 | 82 | 1.33x | 1.48x |
| ex-binary-search-tree | 1,704 | 1,427 | 974 | 1.75x | 1.47x |
| ex-text-stats | 6,951 | 4,221 | 3,347 | 2.08x | 1.26x |
| ex-brainfuck | 687 | 720 | 518 | 1.32x | 1.39x |
| jit-scaled-ack | 9,573 | 13,152 | 13,150 | 0.73x | 1.00x |
| jit-scaled-fib | 9,744 | 11,643 | 11,640 | 0.84x | 1.00x |
| jit-scaled-tailsum | 6,602 | 12,904 | 12,901 | 0.51x | 1.00x |

## wasm32 (node WASI) and native interpreter harness (ms)

| Target | Workload | 0.4.0 ms | 0.4.1 ms | 0.5.0 ms |
|---|---|--:|--:|--:|
| native | fib | 31.00 | 3.13 | 3.10 |
| native | hash | 52.40 | 51.50 | 37.23 |
| native | list | 21.41 | 21.53 | 14.60 |
| native | loop | 8.12 | 8.30 | 8.28 |
| native | prelude | 11.19 | 13.30 | 13.06 |
| native | stdlib | 91.09 | 181.55 | 176.08 |
| native | string | 2.44 | 2.39 | 1.76 |
| wasm | fib | 31.64 | 5.68 | 5.79 |
| wasm | hash | 49.36 | 50.02 | 42.26 |
| wasm | list | n/a | n/a | 16.47 |
| wasm | loop | 17.33 | 17.34 | 17.57 |
| wasm | prelude | 14.94 | 17.31 | 17.21 |
| wasm | stdlib | 106.59 | 214.51 | 211.51 |
| wasm | string | 2.75 | 2.81 | 2.15 |
