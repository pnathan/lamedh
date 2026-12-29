<p align="center"><img src="docs/assets/lamedh-mark.svg" width="132" alt="The Lamedh mark: a serif lamed whose long stroke, with a hairline leg, also reads as a lambda."></p>

# Lamedh ל

**Lamedh** is an embeddable Lisp 1.5 dialect in Rust. Its center of gravity is
reflective Lisp: classical fexprs, Kernel-style `vau` operatives, Hindley-Milner
type checking for typed islands, and a typed compilation path backed by
Cranelift when the default `jit` feature is enabled. The same language also
runs on an SBCL port, a from-scratch x86-64 compiler, and WebAssembly, held
together by one specification (`KERNEL.md`) and one conformance corpus.

```lisp
; doc-test: native
;; Fexpr: operands arrive unevaluated.
(defexpr quote-args (args) args)
(quote-args (+ 1 2) "hello")
; => ((+ 1 2) "hello")

;; VAU: operands plus the caller's environment.
(def inspect
  (vau (ops env)
    (list ops (eval (car ops) env))))

(let ((x 10))
  (inspect (+ x 5)))
; => (((+ X 5)) 15)

;; HM type checking for ordinary Lisp functions.
(defun inc (n) (+ n 1))
(check-type inc)
; => "INC : ((N int64)) -> int64 [compiled]"

;; Typed islands compile through the typed backend.
(defun-typed (sq int64) ((x int64))
  (* x x))

(sq 12)
; => 144
```

## What It Is

- **Fexpr-capable Lisp 1.5**: `DEFEXPR` creates user-defined special forms that
  receive raw operand syntax.
- **Kernel-style `vau`**: `VAU` / `$VAU` operatives receive raw operands and the
  caller environment explicitly.
- **HM typing**: `CHECK-TYPE` and `SEE-TYPE` infer and report types for ordinary
  functions, including polymorphic and list-shaped functions that are not
  compileable. Records, variants and protocols take part: nominal record types,
  row polymorphism, and protocol instances selected by inference. A second,
  portable checker written in Lamedh (`lib/46-hm-check.lisp`, `HM-SEE-TYPE`)
  gives the same verdicts on hosts without the Rust checker.
- **Typed compilation**: every `DEFUN` attempts typed compilation when it is
  defined; a function that infers to a monomorphic scalar, array or record
  signature runs as native Cranelift code (or as typed Rust closures without the
  `jit` feature), and anything else stays on the tree-walker with identical
  results. `DEFUN*` and `DEFUN-TYPED` add annotations; `EXPLAIN-COMPILE` says why
  a function did not compile. The native backend also compiles imperative loops
  (`while`/`for`/local `setq`), records, and arrays, with Core-level inlining,
  stack allocation of non-escaping aggregates, and a zero-copy `typed-array`
  membrane. `TYPED-ISLAND` (`lib/47-typed-island.lisp`) computes, in Lamedh,
  the largest group of functions that compiles together, for any host to lower.
- **Ports, codecs and networking**: binary and text I/O through `PORTS`
  (files, in-memory buffers, sockets, standard streams), UTF-8, Base64, hex,
  URL, JSON and MIME codecs, DNS/TCP/UDP, an HTTP/1.1 client and server,
  optional TLS (`net-tls` feature), regular expressions, and OS integration
  (environment, clocks, processes, signals). All of it is libraries loaded with
  `require`, and every host-facing operation is capability-gated.
- **Agent-facing tooling**: the `lamedh` binary carries `--check` (static
  verification without execution), `--fmt`/`--fmt-check` (canonical
  formatting), `--test` (a `deftest` runner), `--mcp` (a sandboxed Model
  Context Protocol server over stdio), and `--fuel` (a runaway-code step
  budget). `--check`/`--test` emit `--error-format=sexpr` for machine
  consumption.
- **Embeddable runtime**: the `lamedh` crate exposes `Environment`,
  `eval_str()`, `eval_all()`, `load_file()`, and `LispValExtension`.
- **Sandboxed capabilities**: filesystem, shell, temp files, stdin, and
  networking (DNS/TCP/UDP) are on by default in the CLI; use `--sandbox`
  for a locked-down session, or grant individual capabilities with `-c`.
  The library API keeps them off by default; embedders call
  `env.enable_feature(...)`.  A Rust-only policy hook can scope a granted
  networking capability to specific hosts/ports.

## Quick Start

```bash
cargo build
cargo test --workspace

# Interactive REPL
cargo run

# Evaluate one or more forms and exit
cargo run -- -s "(mapcar (lambda (x) (* x x)) '(1 2 3 4 5))"
# => (1 4 9 16 25)

# Load a file before evaluating or entering the REPL
cargo run -- -i app.lisp

# Libraries load only when asked for: (require 'json) in the program, or
cargo run -- --library json -s '(json:parse "[1,2]")'
# --library all loads the whole standard library; --naked loads none of it
```

The default world is the Prelude: definitions, lists, strings, math, control
forms, conditions, `format`, the dispatch protocols and `require`. Everything else
in `lib/`, records and variants included, is a library:
`(require 'name)` or `--library name`. See
[the standard library overview](docs/standard_library.md).

The default build (above) enables the typed native backend. The
dependency-light build keeps the typed checker and closure backend but omits
Cranelift:

```bash
cargo build --no-default-features
cargo test -p lamedh --no-default-features
```

That build retains the library's `nom` parser and `smallvec` evaluator
dependencies. The default `jit` feature additionally pulls in Cranelift.

## Fexprs

`DEFEXPR` defines a function-like object whose operands are not evaluated before
the call. This is the Lisp 1.5 route to user-defined special forms.

```lisp
(defexpr first-form (args)
  (car args))

(first-form (+ 1 2) (/ 1 0))
; => (+ 1 2)
```

Because a fexpr can choose what to evaluate, it can implement control forms:

```lisp
(defexpr my-if (args)
  (if (eval (car args))
      (eval (car (cdr args)))
      (eval (car (cdr (cdr args))))))

(my-if (> 3 2) "yes" (/ 1 0))
; => "yes"
```

## VAU

`VAU` makes the caller environment explicit. That gives an operative both the
raw syntax and the exact environment in which selected forms should run.

```lisp
(def eval-first
  (vau (ops caller)
    (eval (car ops) caller)))

(let ((x 41))
  (eval-first (+ x 1)))
; => 42
```

The `$VAU` spelling is also accepted for Kernel-style code.

```lisp
(def $unless
  ($vau (ops env)
    (if (eval (car ops) env)
        nil
        (eval (car (cdr ops)) env))))

($unless nil "ran")
; => "ran"
```

## HM Typing

`CHECK-TYPE` runs the non-compiled Hindley-Milner checker over an ordinary
function. Compileable functions get concrete machine-friendly types; other
well-typed functions can still be checked.

```lisp
(defun id (x) x)
(check-type id)
; => "ID : (forall (a) (-> (a) a))"

(defun lsum (xs)
  (if (null xs)
      0
      (+ (car xs) (lsum (cdr xs)))))

(check-type lsum)
; => "LSUM : (-> ((list int64)) int64)"
```

Type errors are reported before the function has to fail at a later call site:

```lisp
(defun bad (x)
  (list (+ x 1) (concat x "!")))

(check-type bad)
; => "type error in BAD: `concat`: cannot unify int64 with string"
```

`SEE-TYPE` returns the same verdict as data, for programs to inspect:
`(TYPED signature COMPILED)`, `(CHECKED scheme)`, `(DECLARED scheme)`,
`(TYPE-ERROR message)` or `(DYNAMIC reason)`.

```lisp
(defun id (x) x)
(see-type 'id)
; => (CHECKED (FORALL (A) (-> (A) A)))
```

The portable checker in `lib/46-hm-check.lisp` is a port of the Rust checker
(`src/jit/infer.rs`, `types.rs`, `elaboration.rs`, `registry.rs`) to Lamedh,
so the SBCL port and other hosts type-check the same way. It is part of the
Prelude:

```lisp
(defun lsum (xs)
  (if (null xs)
      0
      (+ (car xs) (lsum (cdr xs)))))

(hm-see-type 'lsum)
; => (CHECKED (-> ((LIST INT64)) INT64))

(hm-check-expr '(+ 1 2))
; => (CHECKED INT64)
```

Records (`defrecord`) are nominal types in the HM unifier. A function that
takes `Foo` accepts values built by `make-foo`, not a plain integer or another
record with the same fields. `let-typed` annotations use the same type names as
function signatures:

```lisp
; doc-test: no-fuel
(require 'condensation)
(defrecord Foo (n int64))

(defun-typed (foo-n-plus-one int64) ((x Foo))
  (let-typed ((local Foo x))
    (+ (foo-n local) 1)))

(foo-n-plus-one (make-foo 4))
; => 5
```

Typed protocols (`defprotocol`/`definstance`, 0.3) give one name many typed
instances selected by inference; beyond that, type agreement is HM
unification with row-polymorphic records: same type, inferred type
variable, row subsumption, or error.

## Compilation

Every function runs on one of three tiers, with the same results on each:

1. **Tree-walked**: the evaluator interprets the s-expression. Macros, fexprs,
   `vau`, `eval` and polymorphic code always run here.
2. **Typed closures**: the body type-checks to a monomorphic signature and is
   lowered to a tree of Rust closures (`src/jit/runtime.rs`). This is the tier a
   `--no-default-features` build and the WebAssembly build use.
3. **Native**: the same typed core lowered through Cranelift to machine code
   (`src/jit/native.rs`), in the default build.

A plain `defun` attempts tiers 3 and 2 when it is defined and stays on tier 1,
silently, when it cannot. `explain-compile` names the reason:

```lisp
; doc-test: native
(defun inc2 (x) (+ x 2))
(see-type 'inc2)
; => (TYPED (-> (INT64) INT64) COMPILED)

(defun square (x) (* x x))
(explain-compile 'square)
; => ((TIER . CHECKED) (SCHEME FORALL (A) (-> (A) A) (NUM A)) (BLOCKER . "`*`: cannot infer operand type"))

(defun* square* ((x int64)) (* x x))
(compiled-p 'square*)
; => NATIVE
```

Typed definitions with explicit signatures (`defun-typed`) land in the typed
registry. Under the default `jit` feature, compileable typed functions get a
native Cranelift edition; without default features they still run through the
typed closure path.

```lisp
; doc-test: no-fuel
(defun-typed (fib int64) ((n int64))
  (if (< n 2)
      n
      (+ (fib (- n 1)) (fib (- n 2)))))

(fib 10)
; => 55
```

When you want the Lisp/vau source optimizer to run before typed compilation,
use the explicit optimizer-to-compiler bridge:

```lisp
; doc-test: require optimizer-vau
; doc-test: native
(defun-typed-opt (inc int64) ((x int64))
  (+ x 0))
; optimizer rewrites the body to X, then DEFUN-TYPED performs HM checking
; and installs the compiled typed edition.
(see-type 'inc)
; => (TYPED (-> (INT64) INT64) COMPILED)
```

Ordinary functions can also be analyzed and optimized opportunistically:

```lisp
; doc-test: native
(jit-optimize
  (defun dbl (n) (+ n n)))
; => "DBL : (forall (a) (-> (a) a) (num a))  [checked, dynamic]"

(dbl 21)
; => 42
```

The decision to compile is itself portable. `typed-island` runs the
codegen-mode gate of the portable checker over a set of functions and returns
a manifest: the largest group that compiles together, each member with its
monomorphic signature and macro-expanded body, and every rejected function
with the kernel's own reason. `island-forms` writes the manifest as
`declare-typed`/`defun-typed` forms that any host can lower, and
`island-install!` hands it to this host and compares verdicts.

```lisp
; doc-test: require typed-island
(defun tri (n) (if (< n 1) 0 (+ n (tri (- n 1)))))
(defun head (xs) (car xs))
(typed-island '(tri head))
; => ((MEMBERS (TRI (-> (INT64) INT64) (LAMBDA (N) (IF (< N 1) 0 (+ N (TRI (- N 1))))) (-> (INT64) INT64))) (REJECTED (HEAD . "builtin `CAR` is not supported in compiled code")))
```

Introspection is available from Lisp:

```lisp
(describe 'fib)
(disassemble 'fib)
```

[The typed JIT chapter](docs/manual/09-jit-and-embedding.md) and
[type checking everywhere](docs/manual/16-portable-type-checking.md) cover the
tiers, verdicts, annotations and the portable checker in full.

## Ports, Codecs and Networking

Byte and text I/O goes through one port abstraction (`PORTS`): files,
in-memory buffers, TCP/TLS sockets and the standard streams all answer the
same `read-bytes!`, `read-line!`, `write-string!`, `flush!` and `close!`.
Codecs (`text`, `base64`, `hex`, `url`, `json`, `mime`) and the network stack
(`net`, `tcp`, `udp`, `tls`, `http`) are built on it in Lisp. Each is a library:

```lisp
; doc-test: require ports
; doc-test: require json
(def out (ports:open-output-bytes))
(ports:write-string! out (json:stringify (json:parse "{\"ok\": [1, 2]}")))
(text:utf8->string (ports:output-contents out))
; => "{\"ok\":[1,2]}"
```

A file, socket or process is reachable only through a granted capability
(`READ-FS`, `CREATE-FS`, `NET-DNS`, `NET-CONNECT`, `NET-LISTEN`, `OS-ENV`,
`OS-PROCESS`, ...). `examples/http-server` is an HTTP/1.1 server with
routes, path parameters, JSON bodies and middleware (request ids, an access
log, error recovery); with the `serve` argument it listens on
`127.0.0.1:8080`, and with no arguments it runs its self-check:

```bash
cargo run -- examples/http-server/main.lisp serve
curl -i localhost:8080/hello/world
```

See [Ports and Binary I/O](docs/manual/11-ports-and-io.md),
[Codecs](docs/manual/12-codecs.md), [Networking](docs/manual/13-networking.md)
and [OS Integration](docs/manual/14-os.md).

## Implementations

`KERNEL.md` specifies the language precisely enough for independent hosts,
and `conformance/` holds one implementation-neutral case corpus that each of
them runs:

| Host | Where | What it is |
|------|-------|------------|
| Rust reference | `src/`, `cli/` | The interpreter, typed JIT and CLI described here. |
| WebAssembly | `wasm/` | The reference interpreter built for `wasm32-unknown-unknown`, without the native tier. See [docs/wasm.md](docs/wasm.md). |
| SBCL | `sbcl/` | A standalone Common Lisp implementation that loads the same `lib/*.lisp` sources unmodified. See [sbcl/README.md](sbcl/README.md). |
| lamedh-asm | `lamedh-asm/` | A freestanding x86-64 compiler written in assembly: no Rust, no libc. See [lamedh-asm/README.md](lamedh-asm/README.md). |

`conformance/ports/` has the runner for each non-Rust host and its list of
known divergences. Below the surface language sits **Lamedh Core**, a
nineteen-term language every surface form elaborates to
([docs/core.md](docs/core.md), [manual chapter
15](docs/manual/15-lamedh-core.md)). It has two executable readings that are
checked against each other on the Core subset of the corpus: `core-eval` in the
`elaborate` library and `lamedh-core-ref`, the Lean 4 model in `lean/` (#812).

## Files

Rust hosts can load a file directly with `load_file()`. Lisp source files can
include other files at top level with a C-style source directive:

```lisp
;; app.lisp
(include "lib/math.lisp")

(defun main () (sq 12))
```

Relative include paths resolve from the file containing the include, and include
cycles are reported as errors.

## Local Benchmark Note

The current Fibonacci comparison is best-of-5 on one machine, so treat
it as a machine-local snapshot rather than a portable claim.
For `n=30`, the warm typed native path measured about 18 ms for
`Lamedh-JIT` and 22 ms for `Lamedh-OptJIT`, compared with 2 ms C,
6 ms Rust, 12 ms SBCL, 80 ms Ruby, and 226 ms Python. The local
toolchain versions were GCC 13.3.0, Rust 1.96.0, SBCL 2.2.9,
Ruby 3.0.1, Python 3.10.10, and Lamedh 0.3.1. See
`benchmarks/benchmark-0.3.1.md` for the full multi-workload report.

`Lamedh-OptJIT` uses `defun-typed-opt`: Lisp/vau source optimization first,
then HM checking and native compilation. On this recursive Fibonacci workload,
the source optimizer has little to simplify, so the two Lamedh rows are best
read as the same performance tier within run noise.

## Embedding

`LispVal` holds an `Rc` internally, so it isn't `Send` — and
`with_large_stack` requires its closure's return type to be
`Send + 'static` because it runs on a spawned thread. Do the Lisp-side
work (creating the environment, evaluating, and reading back the result)
entirely inside the closure, and return a plain `Send` type such as
`String`:

```rust
use lamedh::{LispVal, environment::Environment, eval_str};

fn run_script(src: String) -> Result<String, String> {
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();

        env.register_fn("rust-add", |args, _env| {
            let a = args[0].as_number()?;
            let b = args[1].as_number()?;
            Ok(LispVal::from(a + b))
        });

        eval_str(&src, &env)
            .map(|v| lamedh::printer::print(&v))
            .map_err(|e| e.to_string())
    })
}
```

Grant capabilities explicitly when scripts need I/O:

```rust
env.enable_feature("READ-FS");
env.enable_feature("SHELL");
env.enable_feature("IO");
```

## Project Layout

```text
lamedh/
  src/          interpreter library: reader, evaluator, printer, optimizer,
                typed checker and JIT (src/jit/), ports/net/OS builtins
  cli/          CLI and REPL driver, MCP server
  lib/          embedded Lisp standard library (core and libraries)
  tests/        Rust and Lisp integration tests
  docs/         manual (docs/manual/) and topic documentation
  examples/     Lisp programs (each self-checking) and embedding examples
  benchmarks/   benchmark harnesses and comparison programs
  conformance/  implementation-neutral conformance cases and host runners
  wasm/         WebAssembly build
  sbcl/         SBCL implementation
  lamedh-asm/   x86-64 assembly implementation
  lean/         Lean 4 model of the Core semantics, and the evaluator that runs it
  skin/         surface Lamedh over Lean Core (runs examples/ in Lean)
  scripts/      gauntlet, doc generators, CI guards
  KERNEL.md     language specification
```

## Development

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --features fuzz -- -D warnings
cargo test --workspace
cargo test -p lamedh --no-default-features
cargo doc --workspace --no-deps
```

The generated reference docs come from `lib/99-help-data.lisp`:

```bash
./scripts/generate-docs.sh
```

## Releases and Contributing

- `main` (trunk) carries patch versions only.
- Major/minor work lives on a version branch (e.g. `0.5.0`); PRs for that work target the branch.
- A ready PR gets a review and then auto-merges into the version branch. The branch's readiness and reliability are evaluated (see `scripts/gauntlet.sh`) before it merges to trunk.
- User-visible changes need a `CHANGELOG.md` entry in the same PR.
- Defects not tied to a specific release line are fixed on `main`.
- See [CONTRIBUTING.md](CONTRIBUTING.md) (issues, PRs, AI-assistance attribution), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) and [SECURITY.md](SECURITY.md).

## Documentation

- [The Manual](docs/manual/index.md) (chapters on the language, records and
  types, the typed JIT, modules, ports, codecs, networking and the OS)
- [Reference Manual](lamedh-manual.md) (single-file reference)
- [Topic Docs](docs/index.md)
- [Architecture](docs/architecture.md) and [KERNEL.md](KERNEL.md)
- [1.0 Roadmap](docs/roadmap_1_0.md)
- [Typed JIT Design](docs/typed-jit-design.md)
- Tooling: [`--check`](docs/check.md), [`--fmt`](docs/fmt.md),
  [`--test`](docs/testing-cli.md), [`--mcp`](docs/mcp.md),
  [`llms.txt`](docs/llms.md)

## License

AGPL-3.0. See [LICENSE](LICENSE).
