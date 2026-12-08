# Design study: a WebAssembly tier for typed code (#672)

Status: design study with a working prototype (feature `wasm-tier`, off by
default). Measured 2026-12-08 on a 4 vCPU cloud VM, node 22.23, rustc 1.97.

## Problem

On `wasm32` typed code runs on the closure tier. #670/#676 measured typed
array kernels 25 to 40x slower on the web than under the native Cranelift JIT.
WebAssembly cannot run machine code generated at run time, so Cranelift is
not an option there. Two routes remain: generate Rust ahead of time and let
rustc compile it into the embedder's module, or generate WebAssembly at run
time and have the host instantiate it.

## Result

The prototype lowers a typed function's inlined Core (the same body the
closure tier and Cranelift consume) to a small WebAssembly module, which the
host instantiates against the interpreter's own memory and function table.
`TypedFn::invoke_once` then calls it through the native edition's ABI,
`(args_ptr, ctx_ptr) -> word`.

ns per element, 100,000 elements, median of 5 runs, each run best of 15:

| Kernel | Closure tier (wasm) | **Emitted wasm tier** | AOT Rust stand-in (wasm) | Native JIT |
|---|---|---|---|---|
| `fill-t`, 2 x f64 | 65.3 | **0.75** | 0.76 | 1.10 |
| `dot-t`, f64 | 73.1 | **0.70** | 0.70 | 0.67 |
| `fill32`, 2 x f32 (`dotimes`) | 40.0 | **0.74** | 0.69 | 1.56 |
| `dot32`, f32 (`dotimes`) | 41.0 | **0.63** | 0.63 | 2.44 |

The #670 game kernels (`examples/wasm-game/lisp/game.lisp`, unchanged), ms per
call, median of 5:

| Kernel | Closure tier (wasm) | **Emitted wasm tier** | Native JIT |
|---|---|---|---|
| `particles-step!`, 10,000 particles | 1.76 | **0.018** | 0.049 |
| `pose-skeleton!`, 64 bones (`sin`/`cos`) | 0.71 | **0.030** | 0.021 |

- The emitted tier is 25 to 100x faster than the closure tier and level with
  the native JIT. It is ahead of native on the `float32` kernels only because
  native #436 bounds-check hoisting does not cover packed `float32` arrays yet
  (see "Findings").
- The AOT stand-in (the same kernels hand-written in Rust, compiled into the
  harness by rustc/LLVM, installed through the same table slot) is no faster
  than the emitted code: both are compiled to machine code by the same engine
  (V8's optimizing tier), and the kernels have no reordering freedom LLVM
  could use under bit-identical float semantics.
- Every tier returns the same printed values and leaves bit-identical array
  state, including the game kernels' full state after 50 calls (sha256 of the
  printed state agrees across closure tier, wasm tier and native JIT). Index
  errors, division by zero and int64 overflow report identically.
- Cost: modules are 0.4 to 6.6 KB; emit + compile + instantiate takes 0.4 to
  1.3 ms per function on node. The feature adds about 80 KB (uncompressed) to
  the harness module.

Reproduce: `(cd wasm && cargo build --release --target wasm32-unknown-unknown
--features wasm-tier) && node wasm/measure/typed-tier.mjs`.

## The routes compared

| | (a) AOT Rust from the island manifest | (b) Runtime wasm emission from Core | (c) Hybrid |
|---|---|---|---|
| Speed | rustc/LLVM, then V8: measured equal to (b) | V8 compiles it: measured equal to (a) | as (b) |
| Semantics | a third lowering of Core semantics, in Rust source, plus rustc's own float/int rules to pin down | a sibling of `native.rs` over the same Core; reuses `bounds.rs` plans and `float_slots` | as (b) |
| Live editing | none: a redefinition needs a rebuild; the shipped Lisp and the compiled module can drift | redefinition retires the edition; re-emit on demand | as (b) |
| Toolchain | rustc in the embedder's build loop; generated source per game | none | (b), plus an optional build step that writes the bytes |
| Host requirements | none beyond today | export the table, make it growable; about 30 lines of JS (or wasmtime) glue | as (b) |
| Startup | none | about 0.5 to 1.5 ms per function, async-compilable | pre-emitted bytes skip emission; compile/instantiate remain |
| Bundle | grows per kernel | emitter (~80 KB prototype, larger at full coverage) | as (b) |
| Non-browser wasm hosts | yes | wasmtime: yes (Table::grow/set in the same Store); plain WASI without a host hook: no, stays on the closure tier | as (b) |

### Recommendation: (b), runtime emission from Core

It is as fast as the AOT route, keeps one source of truth (Core, which every
tier already shares), supports the REPL and hot reload, and adds no build
step. The host glue is small and the fallback (closure tier) is automatic.
#672's original recommendation (AOT Rust) is withdrawn: its advantage was
LLVM, and on the web LLVM's output is recompiled by the same engine that
compiles emitted code.

(c) is a later option, not a different design: the emitter's bytes can be
written at build time and instantiated at startup for hosts that want no
run-time emission cost, keyed by a hash of the Core they came from.

## Design points

**ABI and linking.** The generated module imports `env.memory` and
`env.table` (the interpreter's `__indirect_function_table`, exported with
`--export-table --growable-table`). It exports `f : (i32 args, i32 ctx) ->
i64`. The host grows the table by one, stores `f`, and passes the index to
`Environment::wasm_tier_install`. A Rust function pointer on `wasm32` is a
table index, so the interpreter calls the edition with an ordinary indirect
call and generated code reaches runtime services (index-error reporting, the
libm trampoline, and later typed host intrinsics) the same way, with no JS in
the path.

**Semantics.** Values are Core words; float slots live in `f64`/`f32` locals
and convert bit-exactly. Integer `+ - *` set the `OVERFLOW` flag and wrap,
`/ mod rem` follow `native.rs` (`DIV-BY-ZERO`, MIN/-1), `fetch`/`store`
bounds-check and record the evaluator's own error. `for` and `while` reuse
#436's loop versioning. `float32` is genuine `f32` arithmetic; conversions
are the IEEE operations `ConvOp::apply_word` names (WebAssembly's
`f32.demote_f64`, `f32.convert_i64_s` and `f64.promote_f32` compute the same
roundings).

**Determinism.** WebAssembly `+ - * /`, `sqrt`, `floor`/`ceil`/`trunc` and the
conversions are exactly rounded, so they equal the interpreter on the same
engine. The transcendentals call `FUnOp::apply_word` through the table, the
function the closure tier uses, so they are bit-identical to it by
construction. Two caveats: NaN payload bits are non-deterministic in the
WebAssembly spec (true of the interpreter on `wasm32` already), and there is
no deterministic scalar FMA in WebAssembly, so `Fma` must call the soft
`mul_add` the closure tier uses. Relaxed SIMD must never be emitted.

**Host intrinsics (#430/#431).** `HostFn`'s address is a table index on
`wasm32`; a `HostCall` lowers to `call_indirect` with the function's
signature. No boxing, no JS hop.

**Sealed kernels and `par-*` (#437).** WebAssembly threads need shared memory,
COOP/COEP and an atomics build of std; the supported configuration is single
threaded. A wasm edition can be sealed by the same `NativeFacts` analysis and
`par-map!`/`par-fill!` run it on the calling thread. Worker parallelism is out
of scope until the wasm build itself supports threads.

**Browser constraints.** Compiling any module, including Lamedh itself,
already needs `'wasm-unsafe-eval'` under a strict CSP, so emission adds no
new CSP requirement. Chromium's old 4 KB limit on synchronous compilation on
the main thread has been raised to 8 MB; emission should still use
`WebAssembly.compile` and install when ready, leaving the call on the closure
tier meanwhile. V8 runs a new module on its baseline tier first and tiers up
hot functions.

**Lifecycle.** Any recompile or deoptimization of the function clears its
edition (prototype: `compile_now`/`deoptimize`), so a redefinition or a
redefined inlined callee falls back to the closure tier until re-emitted.
Table slots need a free list; forked worlds start without editions.

## Findings outside the wasm tier

- **Native bounds-check hoisting skips `float32` arrays.** `bounds.rs` only
  recognizes `ArrayGet`/`ArraySet`, so loops over `(array float32)` keep a
  check per access under the native JIT (`dot32` 2.44 ns/elem native against
  0.63 in the wasm tier; `particles-step!` 0.049 against 0.018 ms). The
  prototype's `plan_while_with(.., f32: true)` is the fix on the recognizer
  side; `native.rs` needs `proven()` in its `ArrayGetF32`/`ArraySetF32` arms.

## Prototype scope and limits

Leaf functions over `int64`/`float64`/`float32` scalars and flat typed
arrays: literals, locals, arithmetic, comparisons, `if`/`and`/`or`/`not`,
`let`/`setq`/sequences, `while` and literal-step `for`, `fetch`/`store`/
`array-length*`, `float32` conversions, `sqrt`, `floor`/`ceiling`/`truncate`
and the libm intrinsics. Anything else (calls, tail calls, allocation,
structs, boxed values, bulk array ops, host calls, `FBinary`) returns an
error naming the node and the function stays on the closure tier. Emission is
manual (the host asks for it); the AOT stand-ins skip error reporting.
