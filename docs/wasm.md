# WebAssembly (`wasm32`)

Lamedh runs in WebAssembly as an interpreter: the tree-walker, the closure tier
behind `defun*`/`defun-typed`, and the portable type checker. The Cranelift
native tier does not exist there. This page is the supported configuration
(#618) and the stack contract an embedder must follow (#619).
[Embedding in a web game](web-game.md) (#620) builds on it.

## Supported configuration

| | |
|---|---|
| Target | `wasm32-unknown-unknown` |
| Features | `--no-default-features` (no `jit`, no `concurrency`) |
| Threads | one; run Lamedh on the thread that called into the module |
| Checked in CI | the library builds; the conformance corpus passes under node; no builtin traps |

```toml
[dependencies]
lamedh = { version = "0.5", default-features = false }
```

Not supported:

- **The `jit` feature** (on by default). `cranelift-jit` does not build for
  `wasm32`, Cranelift has no WebAssembly backend, and a WebAssembly module
  cannot execute machine code generated at run time. Typed code runs on the
  closure tier instead, and `defun*` still type-checks with the portable
  checker (`lib/46-hm-check.lisp`), as in any `--no-default-features` build.
- **The `concurrency` feature.** It compiles, but `spawn-thread` needs threads.
  Without the feature, `make-channel`, `spawn-thread` and `clone-interpreter`
  are unbound.
- **`net-tls`.** Not built or tested for `wasm32`.
- **`wasm32-wasip1`.** Not built in CI. It has a clock and `proc_exit`, so the
  builtins listed below as unavailable may work there; nothing here has been
  measured on it.

### Builtins

`wasm/measure/builtin-sweep.mjs` calls every kernel builtin (330) with seven
argument shapes, every capability granted, and fails if any call traps the
instance. None does. Builtins that need something the target
lacks signal an ordinary Lisp error:

| Builtin | On `wasm32-unknown-unknown` |
|---|---|
| `exit` | error: there is no process; the host decides when to stop |
| `monotonic-micros`, `os-monotonic-nanos*`, `os-now*`, `os-sleep*` | error: no clock. `time` uses `monotonic-micros`, so it errors too |
| `make-temp-file`, `make-temp-directory` | error: no temp directory |
| `os-pid*`, `os-env-list*`, `os-env-set*`, `os-env-unset*` | error: no process environment. `os-env-get*` returns `()` |
| `random` | works, from a fixed seed, so the sequence repeats per instance. Seed it from the host: `(random-seed! n)` |
| Files, `directory-files`, `shell`, sockets | error from the platform ("operation not supported on this platform") once the capability is granted |
| Everything else | as on native |

Capabilities stay off by default for library embedders on every target. The
WebAssembly sandbox adds nothing to them: a capability you grant reaches only
what the host imports into the module, which for `wasm32-unknown-unknown` is
nothing.

### What CI covers

`NDF-GREEN` in `scripts/gauntlet.sh` is the native gate for the language a
WebAssembly build runs: the whole test suite without default features. The
`wasm` job in `.github/workflows/rust.yml` adds, on the real target:

- `cargo check` of the library for `wasm32-unknown-unknown`;
- the conformance corpus (`conformance/`) under node, through the harness in
  `wasm/` (`node conformance/ports/run-wasm.mjs`);
- the builtin sweep above.

The Rust test suite itself does not run on `wasm32`.

## Stack contract

### Two stacks

A `wasm32` module runs on two stacks, neither of which Lamedh can size:

- **The shadow stack**, in the module's linear memory. Rust keeps its frames'
  locals there. Its size is fixed at link time (1 MiB unless the final binary
  is linked with `-C link-arg=-zstack-size=N`).
- **The engine's stack**, which holds the WebAssembly call frames themselves.
  The embedder does not control it: in a browser no linker flag or API raises
  it, and it is smaller in a Worker than on the main thread.

Overflowing either one is a **trap**, and a trap is fatal to the instance.
WebAssembly cannot unwind, so `RefCell` borrows held at the trap are never
released, and the next call panics with `already borrowed`. The only recovery
is to drop the instance and instantiate the module again.

### What Lamedh does about it

- **Depth limits.** Every recursive path in the interpreter is bounded by a
  frame count, with lower defaults on `wasm32`:

  | Limit | Native default | `wasm32` default | Set with |
  |---|---|---|---|
  | pending non-tail calls, interpreted | 50,000 release / 4,000 debug | 500 | `lamedh::set_eval_depth_limit` |
  | pending non-tail calls, compiled | same one limit as interpreted (native) | a budget of 200 calls beyond the entry depth (separate) | `lamedh::set_typed_call_depth_limit` (alias of the eval setter on native) |
  | reader nesting (stdlib/prelude worlds) | 50,000 | 512 | `Environment::set_reader_depth_limit` |

  The limits are per thread, and the reader limit is per world. Set them
  whenever you like: creating a world does not reset them.
- **A shadow-stack guard.** Each `eval` frame, typed call and reader nesting
  level checks the shadow-stack pointer and signals
  `stack exhausted: recursion too deep for the host stack` with 128 KiB left
  (`lamedh::stack`). Recursion shapes that use a lot of shadow stack per frame
  stop there before any frame limit.
- **Constant-stack data structures.** Freeing a list (`Drop for LispVal`) and
  printing one take constant native stack whatever the list's length or
  nesting depth. Before 0.5, freeing a 10,000-element list trapped the
  instance.

The engine's stack cannot be read from inside the module, so the frame limits
are what protect it. They are sized for the smallest stack measured, a Chromium
Worker, with about 2x headroom.

### Measured depths

`wasm/measure/depth.mjs` (node) and `wasm/measure/browser.mjs` (Chromium, main
thread and a module Worker) run each recursion shape against the release
harness in `wasm/`. For each it reports the deepest `n` that succeeds with the
defaults, what happens at `n` = 200,000 with the defaults, and the first `n`
that traps once the `eval` and typed limits are lifted ("none": the guards turn
every overflow into an error).

With the defaults, every shape below returns an error, never a trap, on all
three hosts. Measured on node 22 and Chromium 159, 2026-12-30:

| Shape | Deepest `n` with defaults | First trap, limits lifted: node / Chromium / Chromium Worker |
|---|---|---|
| `defun` self-recursion (compiles to the typed tier) | 198 | 1,089 / 1,185 / 561 |
| `defun-typed` self-recursion | 198 | 1,089 / 1,089 / 697 |
| `let`/`cond` recursion (typed tier) | 198 | 977 / 1,041 / 609 |
| recursion through `funcall` | 132 | none / none / none |
| recursion through `mapcar` and a lambda | 121 | none / none / none |
| `equal` on a nested list (Lisp-level recursion) | 752 | none / none / none |
| reading a nested list | 508 | none (reader limit) |
| printing a nested list | over 2,000,000 | none |
| freeing a long list | over 2,000,000 | none |

Firefox, Safari and wasmtime were not measured. Their stacks differ; run
`wasm/measure/browser.mjs` (adapt it to Playwright's `firefox` or `webkit`) on
every engine you ship to before raising a limit.

### Rules for an embedder

1. Call Lamedh directly. `lamedh::with_large_stack` spawns a thread, which
   `wasm32-unknown-unknown` cannot do.
2. Keep the default limits unless you have measured your engines. Lower them
   if your own host functions recurse into Lamedh.
3. Treat a trap as fatal to the instance: catch it (`WebAssembly.RuntimeError`,
   or a `RangeError` from the engine's stack), drop the instance, and
   instantiate the module again. `wasm/lamedh.mjs` does exactly this.
4. Linking with a larger shadow stack (`-zstack-size`) lets the shadow-stack
   guard allow deeper recursion, but the engine's stack does not grow with it,
   so it does not raise any frame limit's safe value.
5. `wasm32-wasip1-threads` does not lift the engine's frame limit, and in a
   browser shared memory needs cross-origin isolation (COOP/COEP).

## The harness in `wasm/`

`wasm/` is a standalone crate (excluded from the workspace) that exposes
Lamedh to any WebAssembly host through a small C ABI with no imports:
allocate a buffer, write UTF-8 source into it, call `lamedh_eval` or
`lamedh_eval_fresh`, read the printed result back. `wasm/lamedh.mjs` is its
loader for node and browsers. It exists for the conformance runner and the
measurements on this page; it is not an embedding API.

```sh
rustup target add wasm32-unknown-unknown
(cd wasm && cargo build --release --target wasm32-unknown-unknown)
node conformance/ports/run-wasm.mjs     # conformance corpus
node wasm/measure/builtin-sweep.mjs     # no builtin traps
node wasm/measure/depth.mjs             # depth table, node
node wasm/measure/browser.mjs           # depth table, Chromium (needs Playwright)
```

The release harness is 3.6 MB without `wasm-opt`. Loading the standard library
takes about 0.45 s under node on a cloud VM; later worlds on the same instance
are forks of that one and take about 80 to 90 ms.
