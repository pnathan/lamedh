# Embedder benchmark — the "Call Me Maybe" ladder (epic #427)

Measures what a host program pays, per call, to talk to an embedded Lamedh
image — each rung an embedder can stand on today, against the pure-Rust
floor. This is the acceptance benchmark for the 0.5 release: #423 (fast-call
API) and #424 (raw native entry points) exist to collapse these rungs.

Run it:

```sh
cd benchmarks/embedder/rust
cargo build --release
./target/release/embedder-bench
```

## Numbers (i7-9750H, 2026-07-17, post #429 + #434 + #435)

**Update (#436, 2026-12-08, 4-vCPU cloud VM, best of 30):** bounds-check
hoisting and float locals in FP registers bring C1 dot from 2.42 to 0.71
ns/elem (3.5x → 1.0x Rust), the new C1f fill rung from 2.40 to 1.22 ns/elem
(2.2x → 1.1x), and B3 whole-loop SDF from 1.9x to about 1.0x Rust.

History on the A3 rung (typed membrane call): 215ns at 0.4.0 → **92ns** by
name and **41.5ns** via `JitFnHandle` (pinned id + defs-generation check,
allocation-free scalar path) — both under the 100ns target, redefinition
still picked up like a by-name call.

History on the B3 rung (whole-loop native SDF vs Rust): 3.3x at baseline →
2.8x with the Cranelift optimizer on (#434) → 2.2x with SSA locals (#435) →
**2.0x** with cold-branch overflow-flag stores. Table below reflects the
original baseline run; the ratios in the history are the current truth.

### D. Host accessor per iteration (#430, 2026-12-08, container x86-64)

| rung | mechanism | ns/iter | vs Rust |
|---|---|---|---|
| D1 | interpreted loop + untyped host builtin (the only option before #430) | 740 | 285x |
| D2 | whole-loop NATIVE `defun*` + typed host intrinsic | 3.8 | 1.5x |
| D3 | pure Rust loop | 2.6 | 1x |

A host call in a typed body used to abort compilation; with a registered
typed intrinsic the loop stays NATIVE and the call is a direct machine call.

### A. Call overhead — trivial tick fn, the game-loop pattern

| rung | mechanism | ns/call | vs Rust |
|---|---|---|---|
| A1 | `eval_str` (string + parse + eval — what embedders do today) | 1987 | 904x |
| A2 | pre-parsed form, `evaluator::eval` | 562 | 256x |
| A2.5 | `call_function` (fast-call API, #423) | 532 | 250x |
| A2.6 | `FnHandle::call` (fast-call API, pinned symbol, #423) | 481 | 226x |
| A3 | `jit_call` into a NATIVE `defun*` | 215 | 98x |
| A4 | pure Rust function | 2.2 | 1x |

`#424`'s raw entry pointer targets single-digit ns.

History on the A rung: `#423` landed `call_function`/`FnHandle` (A2.5/A2.6
above, measured 2026-07-17) — skipping the reader/printer alone drops the
trivial-tick call from ~2000ns to ~530/~480ns, a ~3.8-4.2x win over
`eval_str` with no typed signature required. That number sits right next to
A2 (pre-parsed + `evaluator::eval`, 562ns), confirming fast-call's own
overhead (name resolution + `apply`) is close to zero — the A2.5→A3 gap is
the interpreted-vs-NATIVE-compiled *callee* cost, not anything left on the
table by the fast-call API itself. `#424`'s raw entry pointer remains the
rung for closing that gap without a typed signature.

### B. Sphere-SDF kernel, 1M evaluations — where the membrane bites

| rung | mechanism | ns/eval | vs Rust |
|---|---|---|---|
| rung | mechanism | ns/eval | vs Rust |
|---|---|---|---|
| B1 | interpreted loop + interpreted kernel | 2294 | 1032x |
| B2 | Rust loop, per-sample `jit_call` into NATIVE kernel | 274 | 123x |
| B2.5 | Rust loop, per-sample **raw native entry** (#424) | 10.9 | 3.8x |
| B3 | whole loop compiled — ONE `jit_call` | 7.2 | 3.3x |
| B4 | pure Rust loop | 2.2 | 1x |

The lesson embedders need: **crossing the membrane per sample costs ~40x
more than the work itself** (B2 vs B3). Push the loop across, not the
samples — or, when you can't (a host marching-cubes loop that samples a Lisp
SDF one point at a time), extract a raw native entry point (#424): rung B2.5
calls the compiled kernel's machine code directly with no boxing, no
membrane, no dispatch. Measured 2026-07-17 (i7-9750H): **10.9 ns/eval**, a
~30x drop from the per-sample `jit_call` membrane (B2, 332 ns on that run)
and within ~1.8x of the whole-loop-native B3 (6.0 ns) — the missing per-
sample rung, at near-B3 economics, with the sum still bit-identical to Rust.

History on the B2.5 rung: introduced with #424 at 10.9 ns/eval — the raw
`fn(f64,f64,f64) -> f64` snapshot handle. The residual gap to B3 is the
per-call `Ctx` build + the indirect call the whole-loop edition amortizes
away; the gap to B4 (pure Rust, 2.8 ns on that run) is that plus Cranelift's
own codegen vs LTO'd Rust.

History on the B3.5 rung (added with #438): the whole loop native, but the
kernel is a two-sphere SDF leaf too big for the Core inliner, so every sample
is a real native→native call; B4.5 is its pure-Rust twin. #438 drops the
depth guard and pending-tail resolve around calls to leaf callees. Measured
2026-12-08 in a shared cloud container, 5 interleaved runs per binary,
medians: **10.3 → 9.6 ns/eval** (B4.5: 2.5). The remaining ~7 ns over Rust
is the call itself — stack argument buffer, entry-cell load, `call_indirect`
— not the guards. B2 did not move (112–126 ns both before and after): the
per-sample cost there is the membrane, not the guards.

### C. Dot product, 100k f64 typed arrays (zero-copy membrane)

| rung | mechanism | ns/elem | vs Rust |
|---|---|---|---|
| C1 | `defun*` NATIVE loop over typed arrays | 4.1 | 3.9x |
| C2 | Rust iterator dot | 1.1 | 1x |

### F. Parallel meshing — worlds vs one lisp-master thread (#432, 2026-12-08)

256^3 samples of a two-sphere SDF, one z-slab per work item, 4 threads on a
4-vCPU cloud VM (noisy; median of 3 runs of the binary). Setup (building each
world) is excluded from the work time and reported separately.

| rung | mechanism | ns/sample | vs F1 |
|---|---|---|---|
| F1 | one thread, one world, Lisp slab fn | 9.4 | 1x |
| F2 | `lisp-master`: N clients -> 1 world (mpsc round trip per slab) | 9.6 | 1.0x |
| F3 | world per worker thread (`with_stdlib()` on each), Lisp slab fn | 2.5 | 3.7x |
| F4 | one shared `NativeFnHandle` (`Send + Sync`), per-sample `call_f3` | 4.0 | 2.3x |
| F5 | pure Rust, same threads | 1.7 | 5.5x |

Per-worker setup for F3 is ~340-420 ms (the first `with_stdlib()` on a thread
loads the stdlib into that thread's prototype); a second `with_stdlib()` on
the same thread (a fork) is ~30 ms. Keep workers alive. See "Parallel worlds"
in `docs/embedding.md`.

### E. Sealed bulk op — sphere-SDF fill over 1M f64 (#437)

`par-fill!` over a sealed kernel (`sdf-at`, which calls the native
`sd-sphere-t`) against the best a script could do before: a NATIVE `defun*`
`while`/`aset` loop on one thread. Cloud VM, 4 vCPUs (Xeon @ 2.10GHz),
2026-12-08, `RAYON_NUM_THREADS=4`, median of three runs. "Codegen fix" is
the float peephole below.

| rung | mechanism | ns/elem, before codegen fix | after |
|---|---|---|---|
| E1 | NATIVE `defun*` fill loop, one thread | 4.0 | 2.1 |
| E2 | `par-fill! 'sdf-at` | 1.96 | 1.23 |
| E2.5 | host `run_bulk` into a reused buffer (embedding API) | 1.75 | 0.82 |
| E3 | pure Rust loop, one thread | 2.7 | 2.4 |
| E4 | pure Rust rayon fill, 4 threads | 0.89 | 0.76 |

The host-driven sealed kernel (E2.5) now runs at the parallel Rust floor
(E4). E2 over E2.5 is the result buffer the Lisp op needs so an error can
leave the array untouched. It is not zeroed, and since a follow-up it reuses
the buffer the previous bulk op on the thread replaced (up to 64 MiB kept),
so a per-frame op no longer first-touches fresh pages: E2 went from 1.23 to
about 1.1 ns/elem (median of five noisy runs; E2.5 about 1.0, E4 about 0.9
on the same runs). With one pool thread the op runs on the calling
thread at loop speed. The VM is noisy; re-run on the release reference
machine.

**Float codegen peephole (same PR).** Every native slot is an `i64` word,
so each float operation used to bit-cast its operands `i64 → f64` and its
result back, and Cranelift kept those as `vmovq` round trips between the
`xmm` and general registers on the dependency chain. It also could not
fold float arithmetic on constants hidden behind a bit-cast of an integer
constant. Native codegen now unwraps a cast of a value that was itself
just cast, and turns a constant word into an `f64` constant. On the sphere
SDF that removes eight register round trips and folds `0.5 * 0.5` and
`0.25 * 0.25` (constants after inlining): B3 went from 4.8 to 2.4 ns/eval,
level with the Rust rung B4 (2.5 ns), which is `#[inline(never)]` and so
cannot fold those constants itself. Loop-carried float accumulators (the
dot product, C1) still cross registers once per iteration, and their loop
spills come from bounds checks (#436).

Results are bit-identical to Rust in every scenario (the sums agree to the
last digit). Historical note: this benchmark is what exposed #428 — before
the fix, no float64-signature function had a native edition at all, and
activating them surfaced the pending-tail-call clobber the same hour.
