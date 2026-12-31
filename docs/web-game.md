# Embedding Lamedh in a web game

This guide is for a Rust game that ships natively and on the web, with this
split:

- **Game logic** (rules, AI, scripting): Lisp.
- **Model logic** (skeletons, animation state, procedural geometry setup): Lisp.
- **Speed-critical work** (rendering, physics, mesh and vertex processing):
  Rust, called from Lisp, or calling Lisp with whole arrays.

The working example is `examples/wasm-game/`. It builds as a native binary and
as a `wasm-bindgen` module from one `Game` type, and CI runs its web build
under node. Read [WebAssembly](wasm.md) first: it covers the supported
configuration and the stack contract this guide relies on.

## The two builds

| | Native | Web |
|---|---|---|
| Target | your platform | `wasm32-unknown-unknown` |
| Lamedh features | default (`jit`) | `default-features = false` |
| Typed code (`defun-typed`, compiled `defun*`) | Cranelift machine code | closure tier (no code generation in WebAssembly) |
| Untyped code | tree-walking interpreter | same interpreter |
| Stack | `lamedh::with_large_stack` (2 GiB release / 1 GiB debug thread) | the engine's; lower default limits, see [WebAssembly](wasm.md) |

```toml
[features]
jit = ["lamedh/jit"]           # turn on for native builds only

[dependencies]
lamedh = { version = "0.5", default-features = false }

[target.'cfg(target_arch = "wasm32")'.dependencies]
wasm-bindgen = "0.2"
js-sys = "0.3"
```

The game code is the same on both. Only the shell differs: `src/bin/native.rs`
runs the game inside `with_large_stack`; `src/web.rs` exports it to JS.

## Measured cost of each tier

`examples/wasm-game` runs the same three per-frame workloads and the same
boundary calls on every build:

- **NPC logic:** 500 records (`defrecord Npc`), updated with `record-with` by
  untyped Lisp that calls a host builtin once per NPC.
- **Skeleton:** 64 bones in a chain, each a column-major 4x4 `float32` matrix
  multiplied onto its parent's (typed Lisp over `(array float32)`).
- **Particles:** 10,000 particles as four `float32` arrays (structure of
  arrays): gravity, integration, a bounce (typed Lisp).

Milliseconds per frame, median of 5 runs, on a 4 vCPU cloud VM (node 22.23,
Chromium 158, rustc 1.97), 2026-12-08:

| Workload | Native, JIT | Native, no JIT | Web, node | Web, Chromium | Web, Chromium Worker |
|---|---|---|---|---|---|
| NPC logic, 500 records | 2.96 | 3.22 | 4.69 | 4.93 | 3.95 |
| Skeleton, 64 bones | 0.021 | 0.26 | 0.86 | 0.69 | 0.63 |
| Particles, 10,000 | 0.052 | 0.80 | 1.99 | 1.84 | 1.65 |
| Startup (stdlib + game) | 278 ms | 260 ms | 383 ms | 470 ms | 375 ms |

(The Chromium columns are single runs.)

What this means for a game:

- **Untyped logic loses the least when it moves to the web.** The
  interpreter is the same code on every build, and WebAssembly runs it at 0.6
  to 0.8x native speed. Game rules, AI and scripting written in plain Lisp
  port to the web with little loss.
- **Typed array kernels lose the most when they move to the web, but they
  are still the fastest code on the web.** Natively they compile to machine
  code. On the web they run on the closure tier, which is 30 to 40x slower
  than the JIT and 2 to 3x slower than the same closure tier natively. It is
  still 18 to 19x faster than the interpreter (next table). The
  skeleton and particles cost about 2.5 ms of a 16.7 ms frame on the web,
  against 0.07 ms natively. Model logic that is cheap natively is the part to
  budget for.
- So: keep per-element numeric work small on the web, or move it to Rust.
  Lisp that sets up a skeleton or a mesh, and then calls a Rust function on the
  whole array, runs well on both.

### Typed versus untyped on each build

Typed code pays off on every build, the web included. The table runs the two
typed kernels next to untyped twins with identical bodies
(`examples/wasm-game/lisp/untyped.lisp`, pinned to the interpreter with
`(declare (no-compile))`). Milliseconds per frame, median of 5 runs, same VM,
2026-12-08:

| Kernel | Native, JIT | Native, no JIT | Web, node |
|---|---|---|---|
| Skeleton, typed | 0.029 | 0.25 | 0.80 |
| Skeleton, untyped | 10.4 | 10.9 | 14.2 |
| Particles, typed | 0.075 | 0.75 | 2.09 |
| Particles, untyped | 33.2 | 32.3 | 40.3 |
| **Untyped / typed** | **360 to 440x** | **43x** | **18 to 19x** |

On the web the untyped particle step takes 40 ms, more than two whole 60 fps
frames, and the typed step takes 2 ms. The typed tier gains less on the web
than natively only because the web has no JIT. It is still the fastest way to
run Lisp in a browser. Write numeric loops over arrays as typed code
(`defun-typed`, or `defun*`), or move them to Rust.

A plain `defun` is compiled too when its types can be inferred. Use
`(declare (no-compile))` to keep a function on the interpreter. Here the
particle step infers and compiles even as a plain `defun`. The skeleton does
not infer, and runs in the interpreter as a plain `defun`. `(see-type 'name)` ends in
`COMPILED` when a function got the typed tier. `defun-typed` and `defun*` also check types.
`defrecord` fields read and write at the same speed on every tier; records are
not where time goes.

## Rust to Lisp: calling the game each frame

Resolve the functions once, then call them with values, not source text:

```rust
let tick = lamedh::fn_handle("tick", &env)?;          // once, at load
tick.call(&[LispVal::Number(frame)], &env)?;          // every frame
```

`FnHandle::call` skips the reader, the printer and the name lookup. A handle
pins the name, not the function, so reloading a script is picked up on the
next call. `lamedh::call_function` does the same with a lookup per call.
Never drive a frame through `eval_str`.

Measured per call, median of 5 (a trivial function `(defun nop (x) x)`):

| Call | Native, JIT | Native, no JIT | Web, node |
|---|---|---|---|
| Rust → Lisp, `FnHandle::call` | 193 ns | 229 ns | 353 ns |
| Rust → Lisp, `eval_str` | 1,590 ns | 1,674 ns | 3,330 ns |
| JS → wasm → Lisp (one `wasm-bindgen` call per Lisp call) | | | 472 ns |
| Lisp → Rust, untyped builtin (`register_fn`) | 582 ns | 539 ns | 970 ns |
| Typed Lisp → Rust, typed intrinsic (`register_typed_host_fn`) | 17 ns | 40 ns | 84 ns |

Arguments cross as `LispVal`s. Scalars (`Number`, `Float`, `Float32`) cost
nothing to build. A string or list allocates. An array crosses as a shared
handle (`LispVal::TypedArray(Rc<…>)`), never per element.

## Lisp to Rust: host functions

There are two kinds.

**Builtins**, for untyped code, take and return `LispVal`s. Use
`lamedh::convert` to read the arguments:

```rust
env.register_fn("HOST-NOISE", |args, _env| {
    let (x,): (f64,) = args.parse("HOST-NOISE")?;   // reports bad arguments by name and position
    Ok(LispVal::Float(noise(x)))
});
```

**Typed intrinsics**, for typed code, are plain `extern "C"` functions with
scalar parameters and results (`i64`, `f64`, `f32`, `bool`):

```rust
extern "C" fn noise_typed(x: f64) -> f64 { noise(x) }
env.register_typed_host_fn("HOST-NOISE-TYPED", noise_typed as extern "C" fn(f64) -> f64);
```

Natively, compiled code calls them directly; on the web the closure tier calls
them through a shim. Either way there is no boxing, and they are 7 to 30 times
cheaper than a builtin (table above). Register them before the typed code that
calls them is defined. Untyped code can call them too.

**Capabilities.** Registering a host function needs no capability, and Lamedh
does not gate it: it is your code. To gate one, check a capability of your own
in it:

```rust
env.register_fn("SAVE-GAME", |args, env| {
    if !env.feature_enabled("SAVE") {
        return Err(LispError::Generic("SAVE-GAME: SAVE capability is not enabled".into()));
    }
    // ...
});
env.enable_feature("SAVE");   // the host decides, per world
```

## Sharing arrays without copying

Typed arrays are the bulk-data path. A `TypedArrayObj` is a reference-counted
buffer that Rust and Lisp share: the host builds it once, passes the same handle
to Lisp every frame, and reads Lisp's writes in place.

```rust
let px = Rc::new(TypedArrayObj::new(ElemTy::Float32, 10_000));
px.with_f32_slice_mut(|xs| init(xs));                          // &mut [f32], no copy
step.call(&[LispVal::TypedArray(px.clone()), /* ... */], &env)?;
px.with_f32_slice(|xs| upload_to_gpu(xs));                    // &[f32], no copy
```

`float32` arrays store packed `f32`s (half the memory of `float64`), so the
slice can go straight to a GPU buffer, a `glam` type or a physics engine.
`float64` and `int64` arrays store one word per element; the host reads them
through `get`/`set` or the raw `data` words.

On the web, the same slice can reach JS without a copy, as a `Float32Array`
view on wasm memory (`src/web.rs`, `with_positions`):

```rust
px.with_f32_slice(|xs| {
    let view = unsafe { js_sys::Float32Array::view(xs) };   // valid only during this call
    callback.call1(&JsValue::NULL, &view)
});
```

The view is invalid as soon as wasm memory grows, so pass it to a JS callback
that uses it at once (`gl.bufferSubData`, a canvas draw) and never keep it.

## Granularity

Each crossing costs a few hundred nanoseconds on the web (table above). A
frame budget of 16.7 ms holds tens of thousands of them, but not per vertex.

- Few coarse calls per frame: one call per system (`think`, `pose-skeleton!`,
  `particles-step!`), each over whole arrays.
- Inside typed Lisp, call Rust through typed intrinsics (under 100 ns on the
  web), not builtins.
- Do per-vertex or per-pixel work in Rust over the shared array, and let Lisp
  decide what to do, not do it.

## Startup

Loading the standard library dominates startup: about 0.27 s natively and 0.4
to 0.5 s on the web (table above). In a
browser, every page load pays it again: `fork_world` makes a second world on
the same instance cheap, but nothing carries over between instances.

A **build-time snapshot** removes it. [wizer](https://github.com/bytecodealliance/wizer)
runs an initializer at build time and writes the initialized memory into the
module. The example has one (`wizer_init` in `src/web.rs`):

```sh
cargo build --release --target wasm32-unknown-unknown --lib
wizer --init-func wizer_init target/wasm32-unknown-unknown/release/wasm_game.wasm -o game.wasm
wasm-bindgen --target web --out-dir pkg game.wasm
```

```js
const game = WebGame.from_snapshot();   // the world wizer built; no stdlib load
```

Measured under node: the game is ready in 0.5 ms instead of about 600 ms, with
the same checksum after 30 frames. The cost is size: the snapshot holds the
loaded heap, so the module grows from 3.4 MB to 13.6 MB (1.0 MB to 3.7 MB
gzipped). Over a slow connection that can cost more than it saves; measure
both for your audience.

Rules for the initializer: it may not call any import (building a `Game` calls
none), and it runs once, at build time. Anything that must differ per page
load, such as a random seed, goes after `from_snapshot`.

## Size

From the example and `benchmarks/wasm/README.md` (#662):

| Build | Module | Gzipped |
|---|---|---|
| `opt-level = 3`, LTO, 1 codegen unit | 3.43 MB | 1.03 MB |
| + `wasm-opt -O3` (binaryen 132) | 3.00 MB | 0.98 MB |
| + wizer snapshot (no `wasm-opt`) | 13.6 MB | 3.7 MB |

Use the release profile in the first row and `wasm-opt -O3`. `opt-level = "s"`
or `"z"` saves little and costs 15 to 70% in speed (#662).

## Determinism across builds

The native and web builds of the example agree on every value that does not
pass through a transcendental function, and differ in the last bits of those
that do: `sin`, `cos`, `exp` and `log` come from the platform's math library
natively and from Rust's portable implementation on `wasm32`
(`(exp 1.7)` is `5.4739473917272` natively, `5.473947391727199` on the web).
The example's checksum differs in the sixth significant digit after 60 frames
for that reason. A lockstep multiplayer game that must agree bit for bit
across platforms should do transcendental math in a host function backed by
one implementation (the `libm` crate) on every build.

## Running the example

```sh
cd examples/wasm-game

# native
cargo run --release --bin native                 # no JIT
cargo run --release --bin native --features jit  # with the Cranelift tier

# web
cargo build --release --target wasm32-unknown-unknown --lib
wasm-bindgen --target nodejs --out-dir pkg-node target/wasm32-unknown-unknown/release/wasm_game.wasm
wasm-bindgen --target web    --out-dir pkg-web  target/wasm32-unknown-unknown/release/wasm_game.wasm
node js/node.mjs              # smoke test (what CI runs)
node js/node.mjs bench        # the measurements above
node js/browser.mjs shot.png  # Chromium, main thread and Worker, plus a screenshot (needs Playwright)
```

`web/index.html` is a canvas demo: serve `examples/wasm-game/` over HTTP and
open `/web/index.html`. The `wasm-bindgen` CLI version must match the crate
(`0.2.130` in the example's `Cargo.toml`).
