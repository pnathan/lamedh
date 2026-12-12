# lamedh against Rust, C and Fortran

Reference ceilings for the lamedh kernels: the same algorithms and sizes in
C, Fortran and Rust, built with the best compilers available, next to
lamedh's three tiers (interpreter, plain `defun` default tier, `defun-typed`
native tier). The ratio to the fastest correct native build is the gap list
that feeds the speed work.

## Kernels

Eight kernels are taken unchanged from `../tri-impl/kernels*` (`fib`, `ack`,
`tailsum`, `sieve`, `prefix`, `mandel`, `lists`, `msort`). Four are new:

| kernel | what it does |
|---|---|
| `dot64` / `dot32` | dot product of two 65,536-element `float64`/`float32` arrays, 100 passes, one accumulator |
| `saxpy64` / `saxpy32` | `y <- k*x + y` over 65,536 elements, one streaming pass per call, 100 calls |

The data is `a[k] = k mod 3` and `b[k] = k mod 2`. Every partial sum is then
an integer below 2^24, so the results are exact in f32 and f64 whatever the
summation order. Vectorized and reassociated builds therefore have to give
the same output as everyone else.

`lists` and `msort` exist in C (bump-arena cells freed per run, the best
case of a GC nursery) and in Rust (`Rc` cells, lamedh's own ownership
model), not in Fortran. Their typed editions use typed cons lists (#731):
cells bump-allocated in the call arena, as in the C build.

## Compilers and builds

| column | build |
|---|---|
| `gcc`, `clang` | gcc 13.3 / clang 18.1, `-O3 -march=native -ffp-contract=off` |
| `gfortran` | gfortran 13.3, same flags |
| `rust` | rustc 1.97, `-C opt-level=3 -C target-cpu=native` |
| `icx`, `ifx` | Intel oneAPI 2026.2.1, `-O3 -xHost -fp-model=precise` (no FMA) |
| `icx-fast`, `ifx-fast` | Intel defaults: `-O3 -xHost` (`-fp-model=fast`: reassociation, FMA) |
| `lamedh-*` | release CLI; interp = `(declaim (no-compile ...))` on every kernel function |

Intel oneAPI installs from Intel's apt repository
(`https://apt.repos.intel.com/oneapi`, packages
`intel-oneapi-compiler-fortran` and `intel-oneapi-compiler-dpcpp-cpp`).
`build.sh` skips the Intel columns when the compilers are missing.

Only the "precise" columns count toward the ceiling: IEEE arithmetic with
no FMA contraction, which is what lamedh implements. The Intel fast-fp
columns are shown because they are Intel's defaults, and they are the
reason "Intel Fortran is fast". They are 14x faster on `dot` (a vectorized
reassociated reduction), and on `mandel` they give a different answer
(22318 or 22320 points instead of 22358).

Cells that do not run the benchmark's algorithm are also excluded from the
ceiling and marked `*`:

- icx memoizes `fib` (the generated code calls `.Lfib.cached`).
- rust, clang and icx turn `tailsum` into a closed-form sum with no loop.
- With 100 passes inside one function, icx/ifx/gfortran interchange or
  inline the saxpy loops so that `y[i]` stays in a register. That is legal
  under strict IEEE but is no longer a streaming saxpy, so the pass is a
  separate noinline function in every language.

## Method

`./build.sh` builds everything into `build/`, plus AVX2 (`x86-64-v3`)
copies in `build/cg/`, because valgrind cannot decode AVX-512. Then
`python3 run.py [ROUNDS]`:

1. **Correctness.** Every cell runs once, and its output must equal gcc's,
   numerically for float kernels.
2. **Timing.** Five rounds by default. Each round runs every cell once, in a
   fresh random order, so the runs are interleaved. Each process times its
   kernel in-process for up to 11 calls and reports the median call. A cell
   is the median over rounds. Startup and JIT compile time are excluded,
   since lamedh compiles at `defun` time, before the timed calls.
3. **Instructions.** Cachegrind counts the instructions of one kernel call,
   net of a `setup-only` run of the same program. Interpreter cells are
   skipped.

The host is a noisy 4-vCPU cloud VM (Xeon @ 2.1 GHz with AVX-512). Expect
15–50% round-to-round spread on the shortest cells (the summary lists them);
instruction counts are the stable signal. `run.py --cachegrind-only` resumes
phase 3, and `--only k1,k2` re-measures some kernels and merges the result
into `results/raw.json`.

## Results (0.5.0 at 73b959c, 2026-12-11)

Full tables: [`results/summary.md`](results/summary.md). Best lamedh tier
divided by the ceiling:

| kernel | gap | ceiling | notes |
|---|---:|---|---|
| lists | 419x | gcc, arena | interpreted only (typed edition since #731: ~1.2x, see below); Rust with `Rc` is 23x off the ceiling |
| msort | 247x | icx, arena | interpreted only (typed edition since #731: ~2x, see below); Rust with `Rc` is 18x off |
| fib | 15.6x | gfortran | 557M vs 57–70M instructions: call overhead |
| ack | 11.4x | gfortran | C compilers ~2x off gfortran |
| tailsum | 10.5x | gcc/gfortran (SIMD loop) | ifx has no tail-call elimination: 189 ms |
| prefix | 4.3x | icx/ifx | |
| saxpy64 | 3.1x | ifx (AVX-512) | default tier: interpreted (3,000x) |
| saxpy32 | 1.9x | ifx | default tier: interpreted (7,000x) |
| sieve | 1.7x | icx | |
| mandel | 1.3x | icx | |
| dot32 / dot64 | 1.0–1.1x | clang | a strict-IEEE reduction cannot vectorize |

## 0.5.1 changes measured with this suite

From the 0.5.1 base (6e4a33c), median of 5 interleaved runs:

| | before | after |
|---|---:|---:|
| typed saxpy64 (4x-unrolled 128-bit lanes) | 4.07 ms | 2.14 ms (1.6x off ifx) |
| typed saxpy32 | 1.19 ms | 1.02 ms (1.7x off ifx) |
| plain-`defun` saxpy64 (first-call specialization) | 3.94 s | 2.30 ms |
| plain-`defun` saxpy32 | 4.37 s | 1.18 ms |

## Typed lists and msort (0.5.0 b381da2, 2026-12-11)

Three interleaved runs per column, in-process median of 5 reps (3M cells
for lists, 100,000-element merge sort for msort); identical results.

| kernel | lamedh typed | gcc (arena) | Rust (`Rc`) | lamedh untyped | typed / gcc |
|---|--:|--:|--:|--:|--:|
| lists | 18.1 ms | 14.7 ms | 166 ms | 1.96 s | 1.2x |
| msort | 40.7 ms | 20.9 ms | 273 ms | 2.60 s | 1.9x |

