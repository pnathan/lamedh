# wasm32 benchmark

Times the interpreter on `wasm32`, where the Cranelift JIT is unavailable and
typed code runs on the closure tier. The same binary builds natively, so the
two can be compared on one machine.

```sh
cd benchmarks/wasm/rust
cargo build --release --target wasm32-wasip1
node --no-turbo-fast-api-calls ../run-wasi.mjs \
    target/wasm32-wasip1/release/wasm-bench.wasm 5      # best of 5
cargo build --release && ./target/release/wasm-bench 5  # native, same workloads
```

This is a timing harness. The supported wasm embedding, its conformance runs
and its stack contract live in `wasm/` (#663); this crate builds for
`wasm32-wasip1` instead so the same `main` runs under node's WASI and natively
with no JS glue.

Each line is `name ms`, the best of N runs: `prelude` and `stdlib` time a fresh
`with_prelude_fresh`/`with_stdlib_fresh`; the rest evaluate one form in a
stdlib environment. A second argument runs one workload by name.
`depth N [typed|untyped]` instead runs one non-tail recursion N deep with the
depth guards lifted, to measure how much recursion the host's stack holds (a
trap means it ran out).

`--no-turbo-fast-api-calls` works around a node 22 crash: V8 can start a
garbage collection inside the WASI `fd_write` fast call and segfault. It is
unrelated to Lamedh and only affects the harness.

## Numbers (cloud container, 4 vCPU, node 22.23, rustc 1.97, 2026-12-08)

Milliseconds, median of 3 interleaved rounds of best-of-5.

| build | prelude | stdlib | fib 22 | loop 300k | list 10k | hash 50k | size |
|---|---|---|---|---|---|---|---|
| native, LTO, 1 CGU | 13.3 | 177 | 3.1 | 8.3 | 20.5 | 49 | |
| wasm, opt 3, no LTO, 16 CGU | 21.1 | 257 | 6.5 | 17.7 | 24.0 | 60 | 3.85 MB |
| **wasm, opt 3, LTO, 1 CGU** | 17.1 | 212 | 5.8 | 17.4 | 21.1 | 49 | 3.53 MB |
| + `wasm-opt -O3` | 17.4 | 197 | 5.6 | 16.4 | 18.8 | 45 | 3.04 MB |
| + `simd128` | 17.8 | 220 | 5.7 | 17.5 | 21.8 | 52 | 3.48 MB |
| opt-level `s` | 21.9 | 253 | 6.1 | 19.9 | 25.7 | 58 | 3.23 MB |
| opt-level `z` | 33.0 | 374 | 8.5 | 21.3 | 35.6 | 76 | 3.07 MB |
| opt-level `z` + `wasm-opt -Oz` | 33.5 | 364 | 8.5 | 21.6 | 35.5 | 77 | 2.54 MB |
| talc allocator | 17.4 | 233 | 6.0 | 18.8 | 22.0 | 52 | |

- LTO with one codegen unit is worth 10 to 20% on wasm. `wasm-opt -O3`
  (binaryen 132) adds 5 to 10% and cuts the module by 14%.
- `simd128` and the `talc` allocator gave nothing measurable: the interpreter
  has no vectorizable loops, and Rust's default `dlmalloc` held its own.
- Optimizing for size costs speed: `s` is about 15% slower for 8% less size,
  `z` about 70% slower. Gzipped, the `-O3` module is 1.00 MB and the `-Oz`
  one 0.84 MB.
- wasm runs at about 0.5x native on call- and loop-heavy code and close to
  native on allocation-heavy code.

The `list` workload needs the iterative list teardown from #663: before it,
freeing the 10,000-element list trapped with `RangeError: Maximum call stack
size exceeded` under node. The numbers above were taken with an equivalent fix
(the first version of #662), which
measured neutral on every other workload.

## Recommended release settings for a `wasm32` embedder

These live in the embedder's own release profile, not in this crate:

```toml
[profile.release]
opt-level = 3
lto = true
codegen-units = 1
```

then `wasm-opt -O3` (binaryen) on the module. Against a default release
build that was 7 to 25% faster and 21% smaller under node. Prefer it over
`opt-level = "s"`/`"z"` unless size matters more than a 15% / 70% slowdown.

Stack under node 22 (`depth` mode, default 984 KB V8 stack): about 1,100
typed and 2,600 untyped self-recursive calls, before #663's lower `wasm32`
defaults and shadow-stack guard.
