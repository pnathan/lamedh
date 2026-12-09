# Benchmark Report — Lamedh 0.4.0 vs 0.4.1 vs 0.5.0

**Date:** 2026-12-09 (rerun after all 0.5.0 PRs merged; supersedes the 610c3c7 run)
**Builds:** v0.4.0 (6f4ca4c), v0.4.1 (b1d3819), `0.5.0` head 8d7b49a, each a whole-workspace `cargo build --release` (all three with the library's `concurrency`/`parallel` features)
**Machine:** cloud container, 4 vCPU Intel Xeon @ 2.30 GHz; rustc 1.97.0, node 22.23, valgrind 3.22. One host for the whole run.

## Method

- The same (0.5.0) copy of every workload runs on all three binaries, so only the engine differs. Outputs are compared; the only differences are kernel step counts, random sampling and a printed type scheme, plus `tri-impl` mandel, whose typed edition does not compile on 0.4.0.
- The box is noisy: each workload runs 5 rounds with the three versions in shuffled order, and the median is reported (`benchmarks/cross-version/drive.py`).
- Startup (stdlib load) is ~0.12 s on 0.4.0, ~0.22 s on 0.4.1 and ~0.19 s on 0.5.0. Speedups use time net of each version's startup when every version runs at least 0.15 s past it; otherwise gross time.
- Low-noise check: `valgrind --tool=cachegrind --cache-sim=no` instruction counts, net of each version's empty-script startup.
- The embedder ladder (`benchmarks/embedder/rust`) did not exist at v0.4.0; the v0.4.1 bench was back-ported with the missing-API rungs as n/a. At v0.4.0 the typed functions only reach the CLOSURE tier, so its A3/B2/B3/C1 numbers are closure-tier.
- wasm: `benchmarks/wasm/rust` (from 0.5.0) built against each version for `wasm32-wasip1`, run under node; best of 5 per run, median of 5 rounds.

## Headlines

- **Interpreter:** 0.5.0 is 2.1x faster than both 0.4.0 and 0.4.1 (geomean, 11 no-compile kernels, ack included); cachegrind agrees (1.8–2.1x fewer instructions).
- **Realistic workloads:** 1.8x faster than 0.4.1 (geomean of 7); the portable realistic suite 2.7x.
- **Embedding:** interpreted `FnHandle::call` (A2.6) 358 → 151 ns; typed membrane call (A3) 205 → 83 → 71 ns; Value-free handle (A3.6) 11.5 ns; whole-loop native SDF (B3) 58.4 → 3.9 → 1.6 ns/eval (pure Rust 2.1); typed f64 dot (C1) 30.7 → 3.1 → 0.56 ns/elem (= Rust).
- **wasm:** the 10k-element list workload traps (stack overflow in recursive `LispVal` drop) on 0.4.0/0.4.1 and runs on 0.5.0; hash and string work are about 2x faster than 0.4.1.

## Fixed since the first run

- Auto-compile coverage (#699): the untyped `tri-impl` sieve compiles NATIVE again (9.7 s on 0.4.1, 0.27 s now).
- Typed recursion (#704, PR #710): typed fib is back to 0.4.0's instruction count (9,996M vs 9,743M).
- CLI features (#717): a package-only CLI build now has `concurrency` and `parallel`.

## Still behind 0.4.0

1. **Startup** (#702): 1,464M instructions for an empty script, vs 1,867M in 0.4.1 and 1,070M in 0.4.0 (native stdlib load 157 ms vs 91 ms). Most examples are therefore still slower than 0.4.0 in wall time although their work past startup is faster.
2. **Typed self tail-calls and ack:** the scaled `defun-typed` tailsum kernel runs 12,902M instructions vs 6,602M on 0.4.0 (unchanged by #710), and ack 11,899M vs 9,572M.

## Workload families (geomean speedup of 0.5.0)

| Family | Workloads | 0.5.0 vs 0.4.0 | 0.5.0 vs 0.4.1 |
|---|--:|--:|--:|
| Interpreter (no-compile) | 11 | 2.10x | 2.09x |
| Default (auto-compile) | 11 | 1.60x | 1.99x |
| Typed JIT, small | 7 | 0.73x | 1.10x |
| Typed JIT, scaled | 7 | 1.32x | 1.10x |
| Realistic / classic | 7 | 2.69x | 1.82x |
| Examples | 53 | 0.78x | 1.27x |

## Selected CLI workloads (median seconds, gross)

| Workload | 0.4.0 s | 0.4.1 s | 0.5.0 s | vs 0.4.0 | vs 0.4.1 |
|---|--:|--:|--:|--:|--:|
| tri/rust-interp/ack | 2.888 | 3.105 | 1.240 | 2.64x | 2.75x |
| tri/rust-interp/closures | 5.278 | 5.380 | 2.471 | 2.26x | 2.26x |
| tri/rust-interp/fib | 4.129 | 4.364 | 2.049 | 2.16x | 2.23x |
| tri/rust-interp/lists | 6.227 | 6.511 | 3.247 | 2.00x | 2.06x |
| tri/rust-interp/mandel | 7.799 | 7.774 | 3.298 | 2.47x | 2.43x |
| tri/rust-interp/msort | 8.470 | 8.883 | 4.452 | 1.96x | 2.03x |
| tri/rust-interp/prefix | 6.830 | 6.856 | 3.433 | 2.07x | 2.05x |
| tri/rust-interp/sieve | 9.842 | 8.915 | 4.437 | 2.29x | 2.05x |
| tri/rust-interp/strings | 0.486 | 0.592 | 0.495 | 1.21x | 1.23x |
| tri/rust-interp/tailsum | 7.279 | 7.512 | 3.258 | 2.33x | 2.38x |
| tri/rust-interp/whileloop | 5.001 | 4.787 | 2.531 | 2.09x | 1.95x |
| tri/rust-default/fib | 4.341 | 0.264 | 0.256 | 16.97x | 1.03x |
| tri/rust-default/sieve | 0.178 | 9.717 | 0.266 | 0.67x | 36.54x |
| tri/rust-jit-scaled/ack | 0.775 | 1.102 | 1.040 | 0.77x | 1.04x |
| tri/rust-jit-scaled/fib | 0.904 | 1.154 | 0.980 | 1.00x | 1.19x |
| tri/rust-jit-scaled/mandel | n/a | 0.487 | 0.276 | n/ax | 1.76x |
| tri/rust-jit-scaled/prefix | 0.437 | 0.368 | 0.341 | 2.12x | 1.00x |
| tri/rust-jit-scaled/sieve | 0.644 | 0.766 | 0.618 | 1.23x | 1.28x |
| tri/rust-jit-scaled/tailsum | 0.419 | 0.812 | 0.867 | 0.45x | 0.88x |
| tri/rust-jit-scaled/whileloop | 2.066 | 0.472 | 0.518 | 5.95x | 0.78x |
| realistic/portable | 2.262 | 0.698 | 0.370 | 11.98x | 2.69x |
| realistic/hashtable | 0.813 | 0.726 | 0.443 | 2.75x | 2.02x |
| realistic/array | 1.871 | 0.446 | 0.265 | 7.07x | 1.69x |
| realistic/jit | 1.007 | 1.164 | 0.724 | 1.67x | 1.78x |
| realistic/optjit | 1.115 | 1.341 | 0.781 | 1.69x | 1.91x |
| fib-sum-25 | 0.411 | 0.514 | 0.355 | 1.79x | 1.81x |

## Embedder ladder (ns per call / eval / element / sample)

| Rung | Mechanism | 0.4.0 | 0.4.1 | 0.5.0 | 0.5.0 vs Rust |
|---|---|--:|--:|--:|--:|
| A1 | eval_str (string+parse+eval — the game today) | 1500.00 | 1316.70 | 1057.50 | 480.68x |
| A2 | pre-parsed form, evaluator::eval | 474.70 | 454.10 | 257.60 | 117.09x |
| A2.5 | call_function (fast-call API, name lookup + apply) | n/a | 403.80 | 176.50 | 80.23x |
| A2.6 | FnHandle::call (fast-call API, pinned symbol) | n/a | 357.60 | 150.90 | 68.59x |
| A3 | typed registry jit_call (NATIVE defun*) | 204.90 | 82.60 | 71.20 | 32.36x |
| A3.5 | JitFnHandle (pinned id, scalar fast path) | n/a | 38.90 | 23.30 | 10.59x |
| A3.6 | JitFnHandle words (Value-free, #427) | n/a | n/a | 11.50 | 5.23x |
| A4 | pure Rust fn | 2.10 | 2.10 | 2.20 | 1.00x |
| B1 | interpreted lisp loop + interpreted kernel | 1923.70 | 1980.70 | 821.60 | 391.24x |
| B2 | per-sample jit_call into NATIVE defun* | 282.10 | 99.20 | 84.90 | 40.43x |
| B2.5 | per-sample raw native entry (#424) | n/a | 7.90 | 7.90 | 3.76x |
| B3 | whole loop NATIVE (one jit_call) | 58.40 | 3.90 | 1.60 | 0.76x |
| B3.5 | whole loop NATIVE, non-inlined leaf call (#438) | n/a | n/a | 3.50 | 1.67x |
| B4 | pure Rust loop | 2.10 | 2.10 | 2.10 | 1.00x |
| C1 | defun* NATIVE dot over typed arrays | 30.70 | 3.10 | 0.56 | 1.02x |
| C2 | pure Rust iterator dot | 1.20 | 1.00 | 0.55 | 1.00x |
| C3 | NATIVE dot over float32 arrays | n/a | n/a | 0.52 | 0.95x |
| C4 | pure Rust sequential f32 dot | n/a | n/a | 0.51 | 0.93x |
| D1 | interpreted loop + untyped host builtin | n/a | n/a | 345.30 | 132.81x |
| D2 | whole loop NATIVE + typed host intrinsic (#430) | n/a | n/a | 2.10 | 0.81x |
| D3 | pure Rust loop | n/a | n/a | 2.60 | 1.00x |
| E1 | NATIVE defun* fill loop, one thread (before) | n/a | n/a | 1.71 | 0.85x |
| E2 | par-fill! over sealed SDF-AT (after) | n/a | n/a | 0.88 | 0.44x |
| E3 | pure Rust fill loop, one thread | n/a | n/a | 2.02 | 1.00x |
| E4 | pure Rust rayon fill, 4 thread(s) | n/a | n/a | 0.85 | 0.42x |
| F1 | one thread, one world, Lisp slab fn | n/a | n/a | 7.14 | 6.61x |
| F3 | world per worker thread, Lisp slab fn | n/a | n/a | 1.78 | 1.65x |
| F4 | shared NativeFnHandle, per-sample call_f3 | n/a | n/a | 2.46 | 2.28x |
| F5 | pure Rust, same threads | n/a | n/a | 1.08 | 1.00x |

## Instruction counts (cachegrind, millions, net of startup)

| Workload | 0.4.0 M | 0.4.1 M | 0.5.0 M | vs 0.4.0 | vs 0.4.1 |
|---|--:|--:|--:|--:|--:|
| startup | 1,070 | 1,867 | 1,464 | 0.73x | 1.27x |
| interp-fib22 | 363 | 394 | 203 | 1.79x | 1.94x |
| interp-closures6 | 5,169 | 5,530 | 2,721 | 1.90x | 2.03x |
| realistic-portable-3 | 2,276 | 495 | 241 | 9.44x | 2.05x |
| realistic-array-3 | 1,993 | 269 | 87 | 22.84x | 3.08x |
| realistic-hashtable-6 | 736 | 545 | 320 | 2.30x | 1.71x |
| fib-sum-18 | 107 | 118 | 63 | 1.71x | 1.88x |
| ex-binary-search-tree | 1,705 | 1,410 | 218 | 7.82x | 6.47x |
| ex-text-stats | 6,988 | 4,177 | 2,866 | 2.44x | 1.46x |
| ex-brainfuck | 685 | 713 | 343 | 2.00x | 2.08x |
| interp-ack36 | 1,426 | 1,536 | 747 | 1.91x | 2.06x |
| jit-scaled-ack | 9,572 | 13,153 | 11,899 | 0.80x | 1.10x |
| jit-scaled-fib | 9,743 | 11,645 | 9,996 | 0.97x | 1.17x |
| jit-scaled-tailsum | 6,602 | 12,904 | 12,902 | 0.51x | 1.00x |
| jit-scaled-sieve | 3,945 | 2,439 | 1,564 | 2.52x | 1.56x |
| jit-scaled-whileloop | 11,801 | 6,203 | 6,202 | 1.90x | 1.00x |
| default-sieve | 401 | 93,164 | 165 | 2.42x | 563.14x |

## wasm32 (node WASI) and native interpreter harness (ms)

| Target | Workload | 0.4.0 ms | 0.4.1 ms | 0.5.0 ms |
|---|---|--:|--:|--:|
| native | fib | 31.05 | 3.09 | 3.10 |
| native | hash | 51.65 | 50.51 | 21.34 |
| native | list | 20.59 | 20.78 | 9.54 |
| native | loop | 8.28 | 8.30 | 8.38 |
| native | prelude | 11.34 | 13.32 | 13.11 |
| native | stdlib | 91.28 | 179.08 | 157.10 |
| native | string | 2.45 | 2.38 | 1.17 |
| wasm | fib | 31.68 | 5.96 | 7.56 |
| wasm | hash | 49.23 | 49.30 | 23.41 |
| wasm | list | n/a | n/a | 10.57 |
| wasm | loop | 17.86 | 17.52 | 17.73 |
| wasm | prelude | 15.15 | 17.78 | 17.44 |
| wasm | stdlib | 107.29 | 231.96 | 187.96 |
| wasm | string | 2.76 | 2.84 | 1.52 |

The wasm fib timing in 0.5.0 is bimodal between runs (about 5.7 or 8 ms); its median is not a reliable comparison.
