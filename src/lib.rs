//! # Lamedh — an embeddable Lisp 1.5 interpreter
//!
//! Lamedh (Hebrew: ל, "Lamed") is a complete, embeddable Lisp 1.5 interpreter
//! written in Rust.  It provides:
//!
//! - A tree-walking evaluator with trampolining tail-call optimisation (TCO)
//! - Lexical closures, macros, fexprs, and Kernel-style vau operatives
//! - Both lexical and dynamic (special) variable scoping
//! - An extensible type system via [`LispValExtension`]
//! - A capability-gated sandbox (filesystem, shell, stdin — all off by default)
//! - A full standard library embedded in the binary (no `.lisp` files needed)
//!
//! ## Quick start
//!
//! Add to `Cargo.toml`:
//!
//! ```toml
//! [dependencies]
//! lamedh = "0.2"
//! ```
//!
//! Evaluate Lisp expressions from Rust:
//!
//! ```rust,ignore
//! use lamedh::{eval_str, LispVal};
//! use lamedh::environment::Environment;
//!
//! lamedh::with_large_stack(|| {
//!     let env = Environment::with_stdlib();
//!
//!     // Evaluate a simple expression
//!     let val = eval_str("(+ 1 2 3)", &env).unwrap();
//!     assert_eq!(val, LispVal::Number(6));
//!
//!     // Define a function and call it
//!     eval_str("(defun factorial (n) (if (zerop n) 1 (* n (factorial (sub1 n)))))", &env).unwrap();
//!     let result = eval_str("(factorial 10)", &env).unwrap();
//!     assert_eq!(result, LispVal::Number(3628800));
//! });
//! ```
//!
//! ## Stack size
//!
//! The tree-walking evaluator recurses in Rust for non-tail calls.  The default
//! system thread stack (2–8 MiB) overflows before the recursion-depth guard
//! fires.  Always wrap the interpreter entry point in [`with_large_stack`], which
//! spawns a large thread ([`INTERPRETER_STACK_SIZE`]: 2 GiB in release builds,
//! 1 GiB in debug builds).  Because [`LispVal`] and [`environment::Environment`]"
//! are `!Send`, create the environment *inside* the closure.
//!
//! ## Embedding pattern
//!
//! ```rust,ignore
//! use lamedh::{eval_str, LispError, LispVal};
//! use lamedh::environment::Environment;
//!
//! fn run_script(src: &str) -> Result<LispVal, LispError> {
//!     lamedh::with_large_stack(move || {
//!         let env = Environment::with_stdlib();
//!
//!         // Register a host function
//!         env.register_fn("greet", |args, _env| {
//!             let name = args[0].as_str_val()?;
//!             Ok(LispVal::from(format!("Hello, {name}!")))
//!         });
//!
//!         eval_str(src, &env)
//!     })
//! }
//! ```
//!
//! ## Sandboxing
//!
//! All potentially dangerous capabilities are disabled by default.  Use
//! [`environment::Environment::enable_feature`] to opt in:
//!
//! ```rust,ignore
//! // Allow scripts to call (shell "ls")
//! env.enable_feature("SHELL");
//!
//! // Allow read-only filesystem access: read-file, file-exists-p, directory-files, …
//! env.enable_feature("READ-FS");
//!
//! // Allow filesystem mutations: write-file, chmod, create-directory, delete-file, rename-file
//! env.enable_feature("CREATE-FS");
//!
//! // Allow temp-file creation: make-temp-file, make-temp-directory
//! env.enable_feature("TEMP-FS");
//!
//! // Allow (read) to consume stdin
//! env.enable_feature("IO");
//! ```
//!
//! ## Module structure
//!
//! | Module | Role |
//! |--------|------|
//! | [`environment`] | Variable binding, symbol interning, dynamic scoping |
//! | [`reader`] | nom-based s-expression parser |
//! | [`evaluator`] | Core eval loop with TCO, special forms, 100+ builtins |
//! | [`printer`] | Format [`LispVal`] back to readable text |
//! | [`optimizer`] | Constant-folding source-level optimizer |
//!
//! ## Language overview
//!
//! Lamedh is a Lisp 1.5 dialect with modern extensions:
//!
//! | Feature | Lisp form |
//! |---------|-----------|
//! | Variable binding | `(def x 42)`, `(setq x 99)` |
//! | Function definition | `(defun square (n) (* n n))` |
//! | Conditionals | `(if p a b)`, `(cond (p1 e1) (p2 e2))` |
//! | Local scope | `(let ((x 1) (y 2)) (+ x y))` |
//! | Closures | `(lambda (x) (* x x))` |
//! | Tail-recursive loops | `(defun loop (n) (if (zerop n) t (loop (sub1 n))))` |
//! | Macros | `(defmacro when (p &rest b) \`(if ,p (progn ,@b) nil))` |
//! | Fexprs | `(defexpr my-quote (args) (car args))` |
//! | Kernel vau | `(vau (ops e) (eval (car ops) e))` |
//! | Hash tables | `(let ((h (make-hash-table))) (set-bang h 'x 1) (gethash h 'x))` |
//! | Arrays | `(let ((a (array 5))) (store a 0 99) (fetch a 0))` |
//! | Property lists | `(putp 'foo "doc" "A foo.") (getp 'foo "doc")` |
//! | Records | `(defrecord point (x int64) (y int64)) (make-point 1 2)` |
//!
//! ## Cargo manifest
//!
//! ```toml
//! [package]
//! name        = "lamedh"
//! version     = "0.2.0"
//! edition     = "2024"
//! description = "An embeddable Lisp 1.5 interpreter written in Rust"
//! license     = "AGPL-3.0"
//!
//! [lib]
//! name = "lamedh"
//! path = "src/lib.rs"
//!
//! [dependencies]
//! nom = "=7.1.3"   # pinned reader dependency
//!
//! # Default typed-JIT backend. Disable default features for the
//! # dependency-light typed checker / closure interpreter path.
//! cranelift-jit      = { version = "0.133", optional = true }
//! cranelift-module   = { version = "0.133", optional = true }
//! cranelift-codegen  = { version = "0.133", optional = true }
//! cranelift-frontend = { version = "0.133", optional = true }
//!
//! [features]
//! default = ["jit"]
//! jit = [
//!     "dep:cranelift-jit",
//!     "dep:cranelift-module",
//!     "dep:cranelift-codegen",
//!     "dep:cranelift-frontend",
//! ]
//!
//! [workspace]
//! members         = ["cli"]
//! default-members = [".", "cli"]
//! # Benchmark comparison crates (benchmarks/*/rust) are excluded from the
//! # workspace and built directly by benchmarks/run_benchmarks.sh.
//! ```
//!
//! The dependency-light library build uses `nom` (parser combinators for the
//! reader). The default 0.2.x build also enables the typed JIT's Cranelift
//! backend; use `--no-default-features` to omit it. All I/O is gated behind
//! capability flags so embedders get a sandboxed interpreter by default.
//!
//! The companion binary crate `lamedh-cli` (in `cli/`) adds `rustyline` (REPL
//! line-editing) and `clap` (argument parsing) but does not affect the library.
//!
//! ## Standard library: Prelude vs. optional modules
//!
//! [`environment::Environment::with_stdlib`] loads every file below, in
//! order, all embedded in the binary at compile time (no `.lisp` files are
//! needed at runtime) — unchanged since before issue #256.
//! [`environment::Environment::with_prelude`] is a lighter alternative that
//! loads only the **Prelude** rows; pull in an **optional** row by name with
//! `(require 'name)` (see `lib/06-require.lisp`) once you have either kind
//! of environment. `with_stdlib` is defined as Prelude plus every optional
//! module, so it remains fully source- and behavior-compatible.
//!
//! | File | Tier | Requirable as | Key functions |
//! |------|------|---------------|--------------|
//! | `00-core.lisp` | Prelude | — | `DEFUN`, `PROG2`, `CSET`, `CSETQ` |
//! | `01-list.lisp` | Prelude | — | `APPEND`, `MEMBER`, `LENGTH`, `REVERSE`, `PAIRLIS`, `NULL`, `COPY`, `SASSOC`, `MAPC`, `MAPCON` |
//! | `02-cxr.lisp` | Prelude | — | All 30 CAR/CDR compositions `CAAR`…`CDDDDR` |
//! | `03-meta.lisp` | Prelude | — | `DOCUMENTATION` |
//! | `04-predicates.lisp` | Prelude | — | `EQUAL` (structural equality) |
//! | `05-math.lisp` | Prelude | — | `ONEP`, `MINUSP`, `ADD1`, `SUB1`, `MAX`, `MIN`, `ABS` |
//! | `06-require.lisp` | Prelude | — | `REQUIRE`, `PROVIDE`, `REQUIRE-RELOAD`, `LOADED-MODULES`, `MODULE-INFO` |
//! | `07-shell.lisp` | optional | `shell` | `SH`, `SHELL-STDOUT`, `SHELL-STDERR`, `SHELL-EXIT-CODE`, `SHELL-OK-P` |
//! | `08-vau.lisp` | Prelude | — | Kernel-style derived forms: `$IF`, `$AND`, `$OR`, `$SEQUENCE` |
//! | `09-lisp15.lisp` | optional | `lisp15` | Lisp 1.5 appendix A: `PAIR`, `PROP`, `FLAG`, `REMFLAG`, `MAP`, `SEARCH`, `RECIP`, `SELECT`, `TRACE` |
//! | `10-testing.lisp` | optional | `testing` | xUnit framework: `DEFTEST`, `ASSERT-EQUAL`, `ASSERT-TRUE`, `ASSERT-FALSE`, `ASSERT-NIL`, `RUN-TESTS`, `CLEAR-TESTS` |
//! | `11-optimizer-vau.lisp` | optional | `optimizer-vau` | Source optimizer: `OPTIMIZE-FORM`, `$OPT` |
//! | `12-control.lisp` … `18-format.lisp` | Prelude | — | Control flow, functional helpers, strings, sets/hash, conditions, arrays, `FORMAT` |
//! | `19-call-graph.lisp` | optional | `call-graph` | Call-graph analysis: `$CALL-GRAPH`, `CALL-GRAPH-CALLEES`, `CALL-GRAPH-CALLERS` |
//! | `20-condensation.lisp` | optional | `condensation` | Condensation: `DEFRECORD`/`DERIVE`, branded field access, sexpr change plane (`CONDENSE-DIFF`, `SEXPR-PATCH`, `EDIT!`) |
//! | `21-cl-compat.lisp` | Prelude | — | Common Lisp compat: `SETF`, `PUSH`/`POP`, `INCF`/`DECF`, `REMOVE`, `SUBSEQ`, `ELT`, `DEFPARAMETER`, ... |
//! | `22-guard.lisp` | optional | `guard` | Guard fences (#284) + capability processes (#140): `WITH-FUEL`, `WITH-CAPABILITIES`, `SANDBOXED`, `CAPABILITIES-NEEDED`, `SPAWN`/`SPAWN*`/`AWAIT` |
//! | `23-match.lisp` | optional | `match` | Structural pattern language: `PAT-MATCH`, `MATCH`, `DESTRUCTURING-BIND`, `SGREP`/`SGREP-FN` (issue #171), `REWRITE`, `INSTANTIATE` |
//! | `24-rules.lisp` | optional | `rules` | Rulebook optimizer: `DEFRULE`/`UNDEFRULE`/`LIST-RULES`/`APPLY-RULES` — optimization passes as pattern-language data |
//! | `25-variants.lisp` | optional | `variants` | Sum types: `DEFVARIANT`, exhaustive `VARIANT-CASE`, Option, Result |
//! | `26-instrument.lisp` | optional | `instrument` | `TRACE`/`UNTRACE`/`TIME`/`STEP-COUNT` (steps = the WITH-FUEL unit) |
//! | `27-modules.lisp` | optional | `modules` | Namespacing: `DEFMODULE`/`WITH-MODULE`/`IMPORT`, `MODULE:SYMBOL` names, custom capabilities |
//! | `28-types.lisp` | optional | `types` | The type table: verified declared schemes for builtins and stdlib functions |
//! | `29-protocols.lisp` | prelude | `protocols` | THE dispatch system: typed protocols (`DEFPROTOCOL`/`DEFINSTANCE`, inference-selected instances) + conformance (`IMPLEMENTS!`/`IMPLEMENTS-P`) |
//! | `30-text.lisp` | optional | `text` | Explicit String ↔ UTF-8 dense `u8` array boundary: `TEXT:STRING->UTF8`, `TEXT:UTF8->STRING` |
//! | `31-ports.lisp` | optional | `ports` | Synchronous binary ports: `PORTS:OPEN-INPUT`/`OPEN-OUTPUT`/`OPEN-APPEND`, `READ-BYTE!`/`READ-BYTES!`/`WRITE-BYTE!`/`WRITE-BYTES!`, `WITH-OPEN-PORT` |
//! | `32-base64.lisp` | optional | `base64` | `BASE64:ENCODE`/`DECODE`: `u8`-array bytes <-> Base64 `String`, `:STANDARD`/`:URL` alphabets, explicit padding |
//! | `33-hex.lisp` | optional | `hex` | `HEX:ENCODE`/`DECODE`: `u8`-array bytes <-> hexadecimal `String`, predictable-case encode, case-insensitive decode |
//! | `34-url.lisp` | optional | `url` | `URL:ENCODE-PATH-SEGMENT`/`ENCODE-QUERY-COMPONENT`/`DECODE`, `URL:PARSE`/`BUILD`, `URL:PARSE-QUERY`/`BUILD-QUERY` |
//! | `35-json.lisp` | optional | `json` | `JSON:PARSE`/`STRINGIFY`: object<->hash table, array<->`Array`, `true`/`false`/`null`<->`T`/`NIL`/`:NULL`, `JSON:NULL-P` |
//! | `36-mime.lisp` | optional | `mime` | `MIME:HEADERS-GET`/`GET-ALL`/`ADD`/`SET`/`REMOVE`/`NAMES` (case-insensitive, multi-value-safe), `MIME:PARSE-CONTENT-TYPE`/`BUILD-CONTENT-TYPE` |
//! | `44-regex.lisp` | optional | `regex` | `REGEX:COMPILE`/`MATCH-P`/`FIND`/`FIND-ALL`/`GROUPS`/`NAMED-GROUPS`/`REPLACE`/`REPLACE-ALL`/`SPLIT`/`ESCAPE` |
//! | `45-hashtable.lisp` | optional | `hashtable` | A hash table built from scratch in pure Lamedh (issue #458): open addressing over `TYPED-ARRAY`/`ARRAY`, not the native `HASH-TABLE` builtin -- `MAKE-LHT`/`LHT-GET`/`LHT-PUT!`/`LHT-REMOVE!`/`LHT-KEYS`/`LHT-EACH` |
//! | `46-hm-check.lisp` | core | — | The portable Hindley-Milner checker (issue #451): the type vocabulary, unification with row polymorphism and nominal subsumption, the declaration registry, and the bidirectional elaborator over real Lamedh surface syntax — `HM-SEE-TYPE`, `HM-CHECK-LAMBDA`, `HM-CHECK-EXPR`, `HM-VERDICT`, `HM-AUDIT`. Loads before `20-condensation.lisp` so its declaration-plane wrappers see every `declare-type!`/`record-declare`/`variant-declare`/`declare-instance!` the stdlib makes |
//! | `47-typed-island.lisp` | core | — | The typed-island front end: freeze (global macros expanded to a fixpoint), the portable compileable-type gate run over a GROUP, and the hand-off to the host kernel with read-back — `TYPED-ISLAND`, `ISLAND-OPTIMIZE`, `ISLAND-FORMS`, `ISLAND-INSTALL!`, `ISLAND-AGREEMENT` |
//! | `48-elaborate.lisp` | optional | `elaborate` | The elaborator to Lamedh Core (#889): `CORE-TERM-P`, the well-formedness predicate over the D4 Core term syntax (the same language `lean/Lamedh/Term.lean` reads), and `ELABORATE`, a stub that signals `elaborate: unsupported form` until the elaboration passes land |
//! | `49-host.lisp` | optional | `host` | Choosing code by host (#1049): `HOST-CASE`, `HOST-FEATURE-P` over `(HOST-FEATURES)` |
//! | `97-doc-renderer.lisp` | optional | `doc-renderer` | REPL documentation renderer |
//! | `98-help-system.lisp` | optional | `help-system` | `(HELP)`, `(HELP 'fn)`, `(HELP 'categories)` |
//! | `99-help-data.lisp` | optional | `help-data` | Structured documentation database for all built-ins |
//!
//! Shell helpers (`07-shell.lisp`) require the `SHELL` capability to be granted
//! by the host (`env.enable_feature("SHELL")`) or CLI (`--capability SHELL`)
//! — independent of, and in addition to, whatever loads the file itself. The
//! testing framework (`10-testing.lisp`) is automatically available when you
//! call [`environment::Environment::with_stdlib`], or via `(require 'testing)`
//! on a lighter [`environment::Environment::with_prelude`] environment.
//!
//! Embedders can also register their own optional libraries — see
//! [`environment::Environment::register_module`] — and, with the `READ-FS`
//! capability, a host can configure disk directories `require` searches as a
//! last resort (see [`environment::Environment::add_module_search_path`]).

pub mod boot;
pub mod check;
pub mod convert;
pub mod environment;
pub mod evaluator;
// Named `formatter`, not `fmt`, to avoid colliding with the bare `fmt`
// binding from `use std::fmt;` a few lines up (used throughout this file for
// `Display`/`Debug` impls) — the file itself is still `src/fmt.rs`.
#[path = "fmt.rs"]
pub mod formatter;
pub(crate) mod fxhash;
mod host_stdout;
pub mod jit;
pub mod lispstr;
pub mod optimizer;
pub mod ordered;
pub mod printer;
pub mod reader;
pub mod sized;
pub mod stack;
pub mod teaching_errors;
pub mod test_runner;

pub use evaluator::{DEFAULT_EVAL_DEPTH_LIMIT, eval_depth_limit, set_eval_depth_limit};
pub use host_stdout::is_stdout_broken_pipe;
pub use jit::{DEFAULT_TYPED_CALL_DEPTH_LIMIT, set_typed_call_depth_limit, typed_call_depth_limit};

/// Stack size used by [`with_large_stack`]. The tree-walking interpreter uses
/// large stack frames, so deep recursion needs substantial headroom (the
/// recursion-depth guard fires before this is exhausted; see issue #61).
///
/// Profile-dependent on native targets (#820 part 3), matching
/// [`DEFAULT_EVAL_DEPTH_LIMIT`]: release frames cost ~15 KB for the most
/// expensive measured recursion shape (through `mapcar`), so 50,000 pending
/// calls need ~735 MiB and the release stack is 2 GiB (~2.9x headroom); debug
/// frames cost ~130 KB for the same shape, so the debug default limit is
/// 4,000 and the debug stack 1 GiB (~2x headroom) — reaching 50,000 in a
/// debug build would touch ~6.5 GiB of real memory. `wasm32` keeps 512 MiB
/// (no `with_large_stack` thread exists there; the value is unused).
#[cfg(all(not(target_arch = "wasm32"), not(debug_assertions)))]
pub const INTERPRETER_STACK_SIZE: usize = 2 * 1024 * 1024 * 1024;
/// See the release constant of the same name.
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
pub const INTERPRETER_STACK_SIZE: usize = 1024 * 1024 * 1024;
/// See the non-wasm32 constants of the same name.
#[cfg(target_arch = "wasm32")]
pub const INTERPRETER_STACK_SIZE: usize = 512 * 1024 * 1024;

/// Run `f` on a freshly spawned thread with a large stack ([`INTERPRETER_STACK_SIZE`]).
///
/// The default thread stack (often 2–8 MiB) is too small for the interpreter's
/// large frames to recurse meaningfully. The CLI and the test harness use this;
/// embedders running the interpreter from a small-stack thread should too (or
/// lower [`set_eval_depth_limit`]). Because `LispVal`/`Environment` are `!Send`,
/// create the environment *inside* `f`.
/// Lane count of the float `array-sum`/`array-dot` reduction.
///
/// Float reductions follow Fortran's `SUM`: the result is a
/// processor-dependent approximation of the mathematical sum, and the order
/// of the additions is unspecified. Every tier of this implementation uses
/// the same shape: [`F64_REDUCE_LANES`] strided accumulators, a balanced
/// combine, then the tail added in order. That shape is what the native
/// backend's SIMD loop computes, so the tiers agree bit for bit here, but
/// that is an implementation property, not the language contract. Callers
/// and other implementations may not rely on it.
pub(crate) const F64_REDUCE_LANES: usize = 8;

/// Sum `get(0) .. get(n-1)` in the float reduction shape described on
/// [`F64_REDUCE_LANES`]: lane `j` accumulates the elements with index
/// `≡ j (mod 8)` over the largest multiple of 8, the lanes combine as
/// `((l0+l2)+(l4+l6)) + ((l1+l3)+(l5+l7))`, and the remaining `n mod 8`
/// elements are then added left to right.
pub(crate) fn f64_reduce_by(n: usize, get: impl Fn(usize) -> f64) -> f64 {
    let mut l = [0.0f64; F64_REDUCE_LANES];
    let body = n - n % F64_REDUCE_LANES;
    let mut i = 0;
    while i < body {
        for (j, lane) in l.iter_mut().enumerate() {
            *lane += get(i + j);
        }
        i += F64_REDUCE_LANES;
    }
    let mut acc = ((l[0] + l[2]) + (l[4] + l[6])) + ((l[1] + l[3]) + (l[5] + l[7]));
    for k in body..n {
        acc += get(k);
    }
    acc
}

/// Lane count of the `float32` `array-sum`/`array-dot` reduction (issue
/// #425): four 4-lane `F32X4` accumulators. Same Fortran `SUM` contract as
/// [`F64_REDUCE_LANES`] — addition order unspecified — and the same
/// "every tier uses one shape" implementation property.
pub(crate) const F32_REDUCE_LANES: usize = 16;

/// Sum `get(0) .. get(n-1)` in `f32` arithmetic (every partial sum rounds to
/// `f32`), in the shape the native backend's `F32X4` loop computes: lane `j`
/// accumulates the elements with index `≡ j (mod 16)` over the largest
/// multiple of 16; the lanes combine as `t[m] = (l[m]+l[4+m]) +
/// (l[8+m]+l[12+m])` (the vector sum `(acc0+acc1)+(acc2+acc3)`), then
/// `(t0+t2)+(t1+t3)`; the remaining `n mod 16` elements are added left to
/// right.
pub(crate) fn f32_reduce_by(n: usize, get: impl Fn(usize) -> f32) -> f32 {
    let mut l = [0.0f32; F32_REDUCE_LANES];
    let body = n - n % F32_REDUCE_LANES;
    let mut i = 0;
    while i < body {
        for (j, lane) in l.iter_mut().enumerate() {
            *lane += get(i + j);
        }
        i += F32_REDUCE_LANES;
    }
    let t: [f32; 4] = std::array::from_fn(|m| (l[m] + l[4 + m]) + (l[8 + m] + l[12 + m]));
    let mut acc = (t[0] + t[2]) + (t[1] + t[3]);
    for k in body..n {
        acc += get(k);
    }
    acc
}

pub fn with_large_stack<F, T>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .stack_size(INTERPRETER_STACK_SIZE)
        .spawn(move || {
            crate::stack::note_stack(INTERPRETER_STACK_SIZE);
            f()
        })
        .expect("failed to spawn interpreter thread")
        .join()
        .expect("interpreter thread panicked")
}

use environment::Environment;
use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// ── Shared reference-counting and interior-mutability type aliases ─────────
//
// When the `arc-val` feature is enabled, reference-counted shared pointers
// become `Arc` and interior mutable cells become a thin `RwLock`-backed
// newtype with a `RefCell`-compatible API (`borrow` / `borrow_mut`).
// The default single-threaded build uses `Rc`/`RefCell` and is unchanged.
//
// Note: enabling `arc-val` provides atomic reference counts but does NOT
// automatically make `LispVal: Send + Sync` because `SharedState` still
// contains `Cell<bool>`.  This feature is a stepping stone toward full
// thread safety, not a complete solution on its own.

/// A reference-counted shared pointer.
///
/// `Rc<T>` by default; `Arc<T>` with the `arc-val` Cargo feature.
/// Use `Shared::new(v)`, `Shared::ptr_eq(a, b)`, and `.as_ptr()` so
/// the same code compiles under both builds.
#[cfg(not(feature = "arc-val"))]
pub type Shared<T> = std::rc::Rc<T>;
#[cfg(not(feature = "arc-val"))]
pub(crate) type SharedWeak<T> = std::rc::Weak<T>;
#[cfg(feature = "arc-val")]
pub type Shared<T> = std::sync::Arc<T>;
#[cfg(feature = "arc-val")]
pub(crate) type SharedWeak<T> = std::sync::Weak<T>;

/// An interior-mutable cell with a `RefCell`-compatible API.
///
/// `RefCell<T>` by default; a thin `RwLock<T>` wrapper with the `arc-val`
/// feature.  Both variants expose `.borrow()` and `.borrow_mut()`.
#[cfg(not(feature = "arc-val"))]
pub type SharedCell<T> = std::cell::RefCell<T>;

/// `RwLock`-backed interior-mutable cell with a `RefCell`-compatible API.
/// Only present with the `arc-val` Cargo feature.
#[cfg(feature = "arc-val")]
pub struct SharedCell<T>(std::sync::RwLock<T>);

#[cfg(feature = "arc-val")]
impl<T> SharedCell<T> {
    /// Create a new cell wrapping `value`.  Mirrors `RefCell::new`.
    #[inline]
    pub fn new(value: T) -> Self {
        SharedCell(std::sync::RwLock::new(value))
    }
    /// Acquire a shared read lock.  Mirrors `RefCell::borrow`.  Panics if
    /// the lock is poisoned.
    #[inline]
    pub fn borrow(&self) -> std::sync::RwLockReadGuard<'_, T> {
        self.0.read().unwrap()
    }
    /// Acquire an exclusive write lock.  Mirrors `RefCell::borrow_mut`.
    /// Panics if the lock is poisoned.
    #[inline]
    pub fn borrow_mut(&self) -> std::sync::RwLockWriteGuard<'_, T> {
        self.0.write().unwrap()
    }
}

#[cfg(feature = "arc-val")]
impl<T: std::fmt::Debug> std::fmt::Debug for SharedCell<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.read() {
            Ok(g) => write!(f, "SharedCell({:?})", *g),
            Err(_) => write!(f, "SharedCell(<poisoned>)"),
        }
    }
}

#[cfg(feature = "arc-val")]
impl<T: Clone> Clone for SharedCell<T> {
    fn clone(&self) -> Self {
        SharedCell::new(self.0.read().unwrap().clone())
    }
}

#[cfg(feature = "arc-val")]
impl<T: PartialEq> PartialEq for SharedCell<T> {
    fn eq(&self, other: &Self) -> bool {
        *self.0.read().unwrap() == *other.0.read().unwrap()
    }
}

/// Trait for host-defined value types that can participate in the Lisp system.
///
/// Implement this trait on your Rust type and wrap it with
/// `LispVal::ext(value)` to make it available to Lisp code.
///
/// ```rust,ignore
/// use lamedh::{LispVal, LispValExtension, LispError};
///
/// struct MyPoint { x: f64, y: f64 }
///
/// impl LispValExtension for MyPoint {
///     fn type_name(&self) -> &str { "point" }
///     fn display(&self) -> String { format!("#<point {},{}>", self.x, self.y) }
///     fn eq_ext(&self, other: &dyn LispValExtension) -> bool {
///         other.as_any().downcast_ref::<MyPoint>()
///             .map_or(false, |p| p.x == self.x && p.y == self.y)
///     }
///     fn hash_ext(&self, state: &mut dyn std::hash::Hasher) {
///         self.x.to_bits().hash(state);
///         self.y.to_bits().hash(state);
///     }
///     fn as_any(&self) -> &dyn std::any::Any { self }
/// }
///
/// let pt = LispVal::ext(MyPoint { x: 1.0, y: 2.0 });
/// ```
pub trait LispValExtension: fmt::Debug {
    /// Short type tag shown in error messages and the printer.
    fn type_name(&self) -> &str;
    /// Human-readable representation (used by PRINT/PRIN1).
    fn display(&self) -> String;
    /// Value equality with another extension value.
    fn eq_ext(&self, other: &dyn LispValExtension) -> bool;
    /// Hash for use as a hash-table key.
    fn hash_ext(&self, state: &mut dyn Hasher);
    /// Downcast support — return `self` as `Any`.
    fn as_any(&self) -> &dyn std::any::Any;
}

/// `NAME: expected N argument(s), got M`, the text of every arity error.
pub(crate) fn arity_message(callee: &str, want: usize, at_least: bool, got: usize) -> String {
    let at_least = if at_least { "at least " } else { "" };
    let plural = if want == 1 { "" } else { "s" };
    format!("{callee}: expected {at_least}{want} argument{plural}, got {got}")
}

/// A type error (#815): class `TYPE-ERROR`.
pub(crate) fn type_error(message: impl Into<String>) -> LispError {
    LispError::native(ConditionClass::TypeError, message)
}

/// A call with the wrong number of arguments (#815).
pub(crate) fn argument_count_error(message: impl Into<String>) -> LispError {
    LispError::native(ConditionClass::ArityError, message)
}

/// A number, index or size outside the allowed range (#815).
pub(crate) fn range_error(message: impl Into<String>) -> LispError {
    LispError::native(ConditionClass::RangeError, message)
}

/// A name without a value or function (#815).
pub(crate) fn unbound_error(message: impl Into<String>) -> LispError {
    LispError::native(ConditionClass::UnboundVariable, message)
}

/// An arithmetic failure (#815).
pub(crate) fn arithmetic_error(message: impl Into<String>) -> LispError {
    LispError::native(ConditionClass::ArithmeticError, message)
}

/// A resource that has run out (#815).
pub(crate) fn resource_error(message: impl Into<String>) -> LispError {
    LispError::native(ConditionClass::ResourceExhausted, message)
}

/// `value` is not the number an operation needs: a number outside the range,
/// or a value that is not an integer at all (#815).
pub(crate) fn number_error(value: &LispVal, message: impl Into<String>) -> LispError {
    match value {
        LispVal::Number(_) => range_error(message),
        _ => type_error(message),
    }
}

/// The class of an error the kernel raises (#815). `handler-case` clause
/// heads naming one of these (`TYPE-ERROR`, `ARITY-ERROR`, ...) match any
/// condition of that class, and `(error-class c)` returns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionClass {
    TypeError,
    ArityError,
    UnboundVariable,
    RangeError,
    ArithmeticError,
    CapabilityDenied,
    ResourceExhausted,
    UserError,
}

impl ConditionClass {
    /// The Lisp name of the class (`TYPE-ERROR`, ...), as an interned-name
    /// string (symbols are case-normalized to uppercase).
    pub fn lisp_name(self) -> &'static str {
        match self {
            ConditionClass::TypeError => "TYPE-ERROR",
            ConditionClass::ArityError => "ARITY-ERROR",
            ConditionClass::UnboundVariable => "UNBOUND-VARIABLE",
            ConditionClass::RangeError => "RANGE-ERROR",
            ConditionClass::ArithmeticError => "ARITHMETIC-ERROR",
            ConditionClass::CapabilityDenied => "CAPABILITY-DENIED",
            ConditionClass::ResourceExhausted => "RESOURCE-EXHAUSTED",
            ConditionClass::UserError => "USER-ERROR",
        }
    }

    /// The class named by a Lisp symbol/string name, if any.
    pub fn from_lisp_name(name: &str) -> Option<ConditionClass> {
        Some(match name {
            "TYPE-ERROR" => ConditionClass::TypeError,
            "ARITY-ERROR" => ConditionClass::ArityError,
            "UNBOUND-VARIABLE" => ConditionClass::UnboundVariable,
            "RANGE-ERROR" => ConditionClass::RangeError,
            "ARITHMETIC-ERROR" => ConditionClass::ArithmeticError,
            "CAPABILITY-DENIED" => ConditionClass::CapabilityDenied,
            "RESOURCE-EXHAUSTED" => ConditionClass::ResourceExhausted,
            "USER-ERROR" => ConditionClass::UserError,
            _ => return None,
        })
    }
}

/// A kernel-raised error with a [`ConditionClass`] (#815). Carried by
/// [`LispError::Native`]; prints exactly like [`LispError::Generic`] with the
/// same message.
#[derive(Debug, Clone)]
pub struct NativeError {
    pub class: ConditionClass,
    pub message: String,
}

/// Runtime error type for the Lisp interpreter.
///
/// Most user-visible errors are [`LispError::Generic`] ("unclassified");
/// kernel-raised errors that carry a class are [`LispError::Native`].  The
/// other variants are internal control-flow signals used by
/// `PROG`/`RETURN`/`GO` and should never escape a top-level [`eval_str`] call
/// under normal circumstances; if they do, treat them as bugs.
#[derive(Debug, Clone)]
pub enum LispError {
    /// A runtime error with a human-readable message and no class.
    Generic(String),
    /// A kernel-raised error carrying a [`ConditionClass`] (#815).
    Native(Box<NativeError>),
    /// Carries a value out of a `PROG` form via `(RETURN val)`.
    /// Not a true error; caught by the `PROG` evaluator.
    Return(Box<LispVal>),
    /// Carries a label name out of a `PROG` form via `(GO label)`.
    /// Not a true error; caught by the `PROG` evaluator.
    Go(String),
    /// Carries a value out of a `CATCH` form via `(THROW tag value)`.
    /// Not a true error; caught by the matching `CATCH` (compared by tag value).
    Throw {
        tag: Box<LispVal>,
        value: Box<LispVal>,
    },
    /// Carries a value out of a `BLOCK` via `(RETURN-FROM name value)`.
    /// Not a true error; caught by the matching named `BLOCK`.
    ReturnFrom { name: String, value: Box<LispVal> },
    /// A signalled first-class condition value (typically a [`LispVal::Error`]).
    /// Raised by `(error ...)`; trapped by `ERRORSET` (→ NIL) and bound by the
    /// handler variable in `HANDLER-CASE`.
    Signaled(Box<LispVal>),
    /// Kernel-fuel exhaustion (issue #457), riding the same "not really an
    /// error" propagation path as `Return`/`Go`/`Throw`/`ReturnFrom`: ordinary
    /// guest `HANDLER-CASE` does **not** intercept this variant, so code
    /// positioned *inside* the exhausted `WITH-FUEL` fence cannot catch its
    /// own exhaustion signal and loop past it. Only the owning `WITH-FUEL`
    /// special form (the fence whose armed budget hit zero) converts this
    /// back into an ordinary catchable [`LispError::Generic`] for code
    /// outside the fence; Rust-level `UNWIND-PROTECT`/`CATCH`/`BLOCK` frames
    /// still see it and run cleanup, funded by a small fixed non-renewable
    /// grace allowance (`charge_kernel_fuel` in `evaluator/core.rs`) rather
    /// than an unconditional disarm.
    FuelExhausted,
}

impl LispError {
    /// A kernel-raised error of `class` with `message` (#815).
    pub fn native(class: ConditionClass, message: impl Into<String>) -> LispError {
        LispError::Native(Box::new(NativeError {
            class,
            message: message.into(),
        }))
    }

    /// An unclassified error with a human-readable message.
    pub fn generic(message: impl Into<String>) -> LispError {
        LispError::Generic(message.into())
    }

    /// The error's class, when it carries one (#815).
    pub fn class(&self) -> Option<ConditionClass> {
        match self {
            LispError::Native(n) => Some(n.class),
            LispError::FuelExhausted => Some(ConditionClass::ResourceExhausted),
            LispError::Signaled(v) => match v.as_ref() {
                LispVal::Error(e) => e.class,
                _ => None,
            },
            _ => None,
        }
    }

    /// The same error with its text passed through `f`; it keeps its class.
    /// Anything but a [`LispError::Generic`] or [`LispError::Native`] is
    /// returned as it is.
    fn map_message(self, f: impl FnOnce(String) -> String) -> LispError {
        match self {
            LispError::Generic(m) => LispError::Generic(f(m)),
            LispError::Native(n) => LispError::native(n.class, f(n.message)),
            other => other,
        }
    }

    /// The error's plain message text, without the `"Error: "` prefix.
    pub fn message(&self) -> String {
        match self {
            LispError::Generic(s) => s.clone(),
            LispError::Native(n) => n.message.clone(),
            other => other
                .to_string()
                .strip_prefix("Error: ")
                .map_or_else(|| other.to_string(), |rest| rest.to_string()),
        }
    }
}

impl PartialEq for LispError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (LispError::Generic(a), LispError::Generic(b)) => a == b,
            (LispError::Native(a), LispError::Native(b)) => {
                a.class == b.class && a.message == b.message
            }
            (LispError::Go(a), LispError::Go(b)) => a == b,
            (LispError::Return(v1), LispError::Return(v2)) => v1 == v2,
            (LispError::Signaled(a), LispError::Signaled(b)) => a == b,
            (LispError::FuelExhausted, LispError::FuelExhausted) => true,
            _ => false,
        }
    }
}

impl fmt::Display for LispError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            LispError::Generic(s) => write!(f, "Error: {s}"),
            LispError::Native(n) => write!(f, "Error: {}", n.message),
            LispError::Return(_) => write!(f, "Internal LispError: RETURN used outside of PROG."),
            LispError::Go(_) => write!(f, "Internal LispError: GO used outside of PROG."),
            LispError::Throw { .. } => {
                write!(f, "Internal LispError: THROW with no matching CATCH.")
            }
            LispError::ReturnFrom { .. } => {
                write!(f, "Internal LispError: RETURN-FROM with no matching BLOCK.")
            }
            LispError::Signaled(v) => match v.as_ref() {
                LispVal::Error(e) => write!(f, "Error: {}", e.message),
                other => write!(f, "Error: {}", crate::printer::print(other)),
            },
            // Displayed only when no owning WITH-FUEL frame converted this
            // first (e.g. a host driver that arms fuel directly, outside any
            // Lisp WITH-FUEL fence): keep the exact legacy wording so
            // top-level CLI/host output is unchanged by issue #457's fix.
            LispError::FuelExhausted => write!(f, "Error: fuel exhausted (kernel step budget)"),
        }
    }
}

/// Discriminants for the built-in primitive functions.
///
/// Each variant corresponds to a Lisp function registered in
/// [`environment::Environment::new_with_builtins`].  The mapping from Lisp name
/// to variant is defined there; the actual implementation lives in
/// `evaluator::apply_builtin`.
///
/// You do not normally construct `BuiltinFunc` values directly — they are
/// created by the environment initialiser and stored as [`LispVal::Builtin`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BuiltinFunc {
    Plus,
    Minus,
    Multiply,
    Divide,
    Car,
    Cdr,
    Cons,
    Concat,
    Index,
    Eval,
    Eq,
    /// `($atom-equal a b)` (issue #816): like `eq`, but the atom case never
    /// depends on `eq`'s, so `equal` can use it while `eq` is redefined to
    /// pointer identity. Two conses compare by pointer identity, exactly as
    /// `BuiltinFunc::Eq` does.
    AtomEqual,
    HashCode,
    Not,
    NumericEquals,
    MakeHashTable,
    Get,
    Set,
    DeleteKey,
    CurrentEnvironment,
    Keys,
    Atom,
    Print,
    GetP,
    PutP,
    Stringp,
    Apply,
    LoadFile,
    Lessp,
    Greaterp,
    Zerop,
    Remainder,
    Expt,
    Numberp,
    // I/O functions
    Read,
    Prin1,
    Princ,
    Terpri,
    // Process control: (exit [code]) terminates the process
    Exit,
    // Error handling
    Error,
    Errorset,
    // List processing
    Subst,
    Sublis,
    Assoc,
    Maplist,
    Mapcar,
    // Bitwise operations
    Logor,
    Logand,
    Logxor,
    Leftshift,
    // Property list functions
    Remprop,
    Deflist,
    // Type predicates
    Fixp,
    Floatp,
    /// `(float32p x)` (issue #425): true exactly for a `float32`.
    Float32p,
    Charp,
    HashTablep,
    Symbolp,
    Boundp,
    Functionp,
    Macrop,
    // List functions
    List,
    Last,
    Nth,
    Nthcdr,
    Efface,
    // Numeric functions
    Mod,
    Plusp,
    Evenp,
    Oddp,
    Add1,
    Sub1,
    Random,
    RandomSeed,
    // Bitwise
    Ash,
    Lognot,
    Rot,
    // Function operations
    Funcall,
    Wrap,
    Unwrap,
    Macroexpand,
    // String/Symbol functions
    Explode,
    Implode,
    Maknam,
    Gensym,
    Intern,
    Plist,
    // Float comparisons
    FloatEqual,
    FloatLessp,
    FloatGreaterp,
    // Condition flags
    SetFlag,
    ClearFlag,
    FlagSetP,
    ClearAllFlags,
    // Branded-rows field primitives (issue #308): representation-generic
    // record field access — the runtime half of the row type language.
    RecordRef,
    RecordWith,
    RecordDeclare,
    RecordNew,
    RecordBrand,
    RecordCompiledP,
    RecordFields,
    VariantDeclare,
    LastBacktrace,
    MonotonicMicros,
    EvalDepthLimit,
    SetEvalDepthLimit,
    ExplainCompile,
    SetValue,
    CapMaskAllowsP,
    RequireCapability,
    Append,
    DeclareInstance,
    DeclareProtocolDispatch,
    // Introspective typing surface (rows port, #297 step 0): structured
    // checker verdicts, pure string->forms parsing, and declared schemes.
    SeeType,
    ReadString,
    DeclareType,
    // Loud type inference (#134/#162 follow-up): make `defun*`'s silent
    // typed/untyped fallback observable — the inferred signature, the
    // execution tier that will actually run, and (for a `defun*` that fell
    // back) the concrete inference-failure reason.
    Signature,
    CompiledP,
    WhyNotTyped,
    // Sealed kernels + sealed bulk ops (issue #437): `sealed-p`,
    // `why-not-sealed`, `par-map!`, `par-fill!`.
    SealedP,
    WhyNotSealed,
    ParMap,
    ParFill,
    // Kernel fuel (issue #284 Phase 2): per-thread step budget backstop.
    KernelFuelSet,
    KernelFuelRemaining,
    // Positioned reading (issue #171 phase 2a): parse a whole source string
    // into (form line col) triples for file:line tooling like SGREP-FILE.
    ReadAllPositioned,
    // Capabilities / features (read-only from Lisp; grant/revoke only from the host)
    FeatureEnabledP,
    /// `(host-features)`: the names `#+`/`#-` test (#1049).
    HostFeatures,
    Features,
    // Shell (gated behind the SHELL feature)
    Shell,
    // First-class environments
    MakeEnvironment,
    TheEnvironment,
    // Source optimizer
    Optimize,
    // Lisp 1.5 EVLIS
    Evlis,
    // Arrays (Lisp 1.5 Appendix A)
    MakeArray,
    ArrayFetch,
    ArrayStore,
    ArrayLength,
    // Elementwise SIMD-in-the-typed-JIT array ops (out-param, wrapping):
    // the interpreter-side / tree-walker reference for `Core::ArrayMap2`.
    ArrayAddBang,
    ArraySubBang,
    ArrayMulBang,
    // The rest of the elementwise family (#394): tree-walker references for
    // `Core::ArrayOp`.
    ArrayDivBang,
    ArrayScaleBang,
    ArrayFmaBang,
    ArrayNegBang,
    // SIMD-in-the-typed-JIT integer array reductions (wrapping, int64-only):
    // the interpreter-side / tree-walker reference for `Core::ArraySum`/
    // `Core::ArrayDot`.
    ArraySum,
    ArrayDot,
    Length,
    ListToArray,
    ArrayToList,
    Arrayp,
    // Flat typed arrays (issue: JIT zero-copy array membrane): a
    // `LispVal::TypedArray` stores its elements as raw `u64` words from the
    // start, in the same header-prefixed layout as the JIT's call-arena
    // buffers, so a typed function can take the pointer directly instead of
    // copying element-by-element on every call.
    MakeTypedArray,
    TypedArrayp,
    Extensionp,
    ExtensionTypeName,
    // Lisp 1.5 EVCON
    Evcon,
    // I/O
    Spaces,
    // File I/O (gated behind READ-FS / CREATE-FS capability)
    ReadFile,
    ReadFileByte,
    ReadFileSection,
    ReadFileSectionLossy,
    ReadFileSectionBytes,
    WriteFile,
    // File metadata predicates (gated behind READ-FS capability)
    FileExistsP,
    DirectoryP,
    FileP,
    FileReadableP,
    FileWritableP,
    FileExecutableP,
    FileSize,
    DirectoryFiles,
    FileNewerP,
    // File mutation (gated behind CREATE-FS capability)
    Chmod,
    CreateDirectory,
    DeleteFile,
    RenameFile,
    // Temp filesystem (gated behind TEMP-FS capability)
    MakeTempFile,
    MakeTempDirectory,
    // Sorting (stable, non-destructive; takes a comparator predicate)
    Sort,
    // Math library (f64 transcendentals, float->int rounding, i64 integer math)
    Sqrt,
    /// `(float x)` — int→float conversion (identity on a float). The explicit
    /// crossing the strict typed island needs, since `+`/`-`/… don't coerce.
    Float,
    /// `(float32 x)` (issue #425) — round a number to the nearest `f32`
    /// (ties to even); identity on a `float32`. The only way into `float32`
    /// besides a `1.5f0` literal or a `float32` typed array.
    Float32,
    /// `(to-T n)` / `(wrap-T n)` / `(saturate-T n)` (issue #821) for T in
    /// s8 u8 s16 u16 s32 u32 s64 u64: convert any integer to the declared
    /// width — erroring (`To`), wrapping (`Wrap`) or clamping (`Saturate`)
    /// when out of range. One variant with parameters, not 24. `s64`
    /// returns a plain [`LispVal::Number`].
    IntConvert(sized::IntConvKind, sized::IntConvTarget),
    /// `(integer-type x)` (issue #821): `S8` … `U64` for a sized integer,
    /// `S64` for a plain `Number`, `()` for anything else.
    IntegerType,
    Sin,
    Cos,
    Tan,
    Log,
    Exp,
    Floor,
    Ceiling,
    Round,
    Truncate,
    Gcd,
    Lcm,
    Isqrt,
    Signum,
    // String operations (kernel primitives not expressible in pure Lisp)
    StringLength,
    Substring,
    CharCode,
    CodeChar,
    MakeChar,
    StringToNumber,
    NumberToString,
    // Unicode-aware, locale-independent case fold (issue #254); backs the
    // case-insensitive string comparison family in lib/14-strings.lisp.
    StringCasefold,
    // Unicode full case mapping (issue #519); back STRING-UPCASE and
    // STRING-DOWNCASE (and, one character at a time, CHAR-UPCASE and
    // CHAR-DOWNCASE) in lib/14-strings.lisp.
    StringUpcase,
    StringDowncase,
    // Unicode character classes over a code point (issue #519); back the
    // ALPHA-P/ALPHANUMERIC-P/CHAR-UPPER-P/CHAR-LOWER-P family.
    CharAlphabetic,
    CharNumeric,
    CharUppercase,
    CharLowercase,
    // Linear-time whole-string walks (issue #510): a Lisp loop over
    // SUBSTRING rescans the UTF-8 string from the start on every character
    // index, so these back STRING->LIST, STRING-SPLIT and STRING-JOIN in
    // lib/14-strings.lisp.
    StringToList,
    StringSplit,
    StringJoin,
    // Explicit String <-> UTF-8 byte array boundary (issue #254); wrapped by
    // the TEXT module in lib/30-text.lisp.
    StringToUtf8,
    Utf8ToString,
    Utf8ToStringLossy,
    // Parse one s-expression from a string via the reader
    ReadFromString,
    // Value -> string rendering (backs FORMAT and friends)
    Prin1ToString,
    PrincToString,
    // First-class error/condition values
    MakeError,
    ErrorP,
    ErrorMessage,
    ErrorData,
    /// `(error-class c)` (#815): the class symbol of a condition value.
    ErrorClass,
    /// `($make-native-error class message)` (#815): an error value of a
    /// given class — internal, used by `await` to re-signal a spawned
    /// child's error with its class intact.
    MakeNativeError,
    // Introspection
    Describe,
    SeeSource,
    Disassemble,
    // REQUIRE/PROVIDE module registry kernel support (issue #256): source
    // resolution (host-registered, then embedded) and evaluating an
    // in-memory module source string at the environment root. See
    // lib/06-require.lisp for the Lisp-layer policy these back.
    ModuleSourceLookup,
    ModuleSearchPaths,
    AvailableModuleNames,
    EvalModuleSource,
    // Binary ports (issue #255, epic #253): kernel substrate wrapped by the
    // PORTS module in lib/31-ports.lisp. Capability-gated construction
    // (READ-FS/CREATE-FS/IO); the binary operations below work uniformly
    // across every port kind once you have one.
    PortOpenInputFile,
    PortOpenOutputFile,
    PortOpenAppendFile,
    PortOpenInputBytes,
    PortOpenOutputBytes,
    PortOutputContents,
    PortStdin,
    PortStdout,
    PortStderr,
    PortReadByte,
    PortReadBytes,
    PortWriteByte,
    PortWriteBytes,
    PortFlush,
    PortClose,
    PortOpenP,
    PortInputP,
    PortOutputP,
    PortSeekableP,
    PortPosition,
    PortSeek,
    PortP,
    PortName,
    PortKind,
    // Networking (issue #258, epic #253): DNS/address, TCP, and UDP kernel
    // substrate wrapped by the NET/TCP/UDP modules (lib/37-net.lisp,
    // lib/38-tcp.lisp, lib/39-udp.lisp). Capability-gated construction
    // (NET-DNS/NET-CONNECT/NET-LISTEN) plus a host policy hook
    // (`Environment::set_net_policy`); see `src/evaluator/builtins_net.rs`.
    // A connected TCP stream is an ordinary Port (PortOpen*/PortRead*/...
    // above work on it unchanged); listeners and UDP sockets are
    // `LispVal::NetHandle`.
    NetResolve,
    NetLocalAddr,
    NetPeerAddr,
    TcpConnect,
    TcpListen,
    TcpAccept,
    TcpShutdown,
    TcpSetReadTimeout,
    TcpSetWriteTimeout,
    NetHandleClose,
    NetHandleOpenP,
    NetHandleP,
    NetHandleKind,
    NetHandleName,
    UdpBind,
    UdpConnect,
    UdpSendTo,
    UdpSend,
    UdpReceiveFrom,
    UdpSetTimeout,
    // TLS (issue #365, epic #253): kernel substrate wrapped by the TLS
    // module in lib/43-tls.lisp, behind the off-by-default `net-tls` cargo
    // feature (src/evaluator/builtins_tls.rs). These variants are ALWAYS
    // registered, unlike the `concurrency`-gated variants below -- with
    // `net-tls` compiled out, calling any of them (other than
    // `TlsAvailableP`) signals a structured `:category :tls-unavailable`
    // error instead of being an unbound-variable error, so `(require 'tls)`
    // and every `tls:*` name always resolve regardless of how the crate was
    // built. A TLS stream reuses `LispVal::Port` (new `PortState` variants
    // gated by the same feature), so every `PORTS`/`TCP` operation
    // (read/write/close/shutdown/timeouts/peer-addr) keeps working on it
    // unchanged -- see `PortObj::tls_wrap_client`/`tls_wrap_server` in
    // `src/lib.rs`.
    TlsAvailableP,
    TlsWrapClient,
    TlsWrapClientInsecure,
    TlsWrapServer,
    TlsAlpnProtocol,
    TlsPeerCertificates,
    TlsPeerCertificateSummary,
    TlsSniHostname,
    // OS integration (issue #260, epic #253): kernel substrate wrapped by
    // the OS/OS-LINUX modules in lib/41-os.lisp, lib/42-os-linux.lisp.
    OsArgs,
    OsExecutablePath,
    OsCwd,
    OsChdir,
    OsEnvGet,
    OsEnvList,
    OsEnvSet,
    OsEnvUnset,
    OsPid,
    OsPpid,
    OsHostname,
    OsNow,
    OsMonotonicNanos,
    OsSleep,
    OsPrngStep,
    OsRandomBytes,
    OsSpawn,
    OsProcessWait,
    OsProcessTryWait,
    OsProcessId,
    OsProcessKill,
    OsProcessTerminate,
    OsProcessOpenP,
    OsProcessP,
    OsSignal,
    OsLinuxStat,
    OsLinuxReadlink,
    // Concurrency primitives (gated behind the `concurrency` feature)
    #[cfg(feature = "concurrency")]
    MakeChannel,
    #[cfg(feature = "concurrency")]
    SpawnProcess,
    #[cfg(feature = "concurrency")]
    ChannelSend,
    #[cfg(feature = "concurrency")]
    ChannelRecv,
    #[cfg(feature = "concurrency")]
    ChannelRecvTimeout,
    /// `(sexpr-rename form table)` — structural symbol renaming: rebuild
    /// `form` with every unqualified symbol that appears as a key in the
    /// hash `table` replaced by its mapped value, leaving `(quote …)` /
    /// `(quasiquote …)` forms untouched. The kernel edition of the module
    /// system's rename walk (`lib/27-modules.lisp`): the transform is purely
    /// mechanical and runs over every AST node of every `with-module` body,
    /// which made the interpreted walk the dominant cost of loading large
    /// module files.
    // Regex primitives (lib/44-regex.lisp)
    RegexCompile,
    RegexP,
    RegexPattern,
    RegexEscape,
    RegexIsMatch,
    RegexFind,
    RegexFindAll,
    RegexCaptures,
    RegexCapturesNamed,
    RegexReplace,
    RegexReplaceAll,
    RegexSplit,
    SexprRename,
    #[cfg(feature = "concurrency")]
    CloneInterpreter,
}

/// Precomputed tag for special-form dispatch in `eval_step`.
///
/// Stored in [`Symbol::special_form`] and set **once** at intern time by
/// [`environment::SymbolTable::intern`].  The common case (ordinary function
/// calls) stores `None` and skips the entire string-compare match.  Each
/// variant corresponds to exactly one (or more aliased) arm in the special-form
/// match inside `eval_step`.
///
/// `Copy + Eq` so the tag can be read from `s.borrow().special_form` and
/// the borrow dropped before the arm body executes — avoiding the re-borrow
/// hazard from issue #156.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialForm {
    /// `QUOTE`
    Quote,
    /// `QUASIQUOTE`
    Quasiquote,
    /// `COND`
    Cond,
    /// `IF`
    If,
    /// `AND`
    And,
    /// `OR`
    Or,
    /// `UNWIND-PROTECT`
    UnwindProtect,
    /// `CATCH`
    Catch,
    /// `THROW`
    Throw,
    /// `BLOCK`
    Block,
    /// `RETURN-FROM`
    ReturnFrom,
    /// `HANDLER-CASE`
    HandlerCase,
    /// `DEF`
    Def,
    /// `DEFDYNAMIC` and its alias `DEFVAR`
    Defdynamic,
    /// `LAMBDA`
    Lambda,
    /// `FUNCTION`
    Function,
    /// `LABEL`
    Label,
    /// `DEFINE`
    Define,
    /// `DEFEXPR`
    Defexpr,
    /// `DEFMACRO`
    Defmacro,
    /// `DEFUN-TYPED`
    DefunTyped,
    /// `WITH-FUEL` — kernel-armed step budget with RAII restore (#320/#284)
    WithFuel,
    /// `WITH-CAPABILITIES` — dynamic-extent capability mask (#320)
    WithCapabilities,
    /// `DEFUN*`
    DefunStar,
    /// `JIT-OPTIMIZE`
    JitOptimize,
    /// `CHECK-TYPE`
    CheckType,
    /// `DEFSTRUCT-TYPED`
    DefstructTyped,
    /// `DECLARE-TYPED`
    DeclareTyped,
    /// `PROGN`
    Progn,
    /// `SETQ`
    Setq,
    /// `PROG`
    Prog,
    /// `RETURN`
    Return,
    /// `GO`
    Go,
    /// `FOR`
    For,
    /// `WHILE`
    While,
    /// `LET`
    Let,
    /// `LET*`
    LetStar,
    /// `MACRO` (anonymous macro constructor)
    Macro,
    /// `FEXPR` (anonymous fexpr constructor)
    Fexpr,
    /// `VAU` and its alias `$VAU`
    Vau,
}

/// An interned Lisp symbol.
///
/// Symbols are the atomic identifiers of Lisp programs — names like `FOO`,
/// `+`, `CAR`, or `*MY-VAR*`.  Every distinct name is stored exactly once in
/// the [`environment::SymbolTable`]; two occurrences of the same name share the
/// same `Rc<RefCell<Symbol>>` allocation, making [`LispVal`] `EQ` comparison
/// a pointer-equality test.
///
/// Each symbol carries a **property list** (`plist`) — an [`OrderedMap`](ordered::OrderedMap) of
/// indicator→value pairs.  The standard library uses `"docstring"` to store
/// documentation accessible via `(documentation 'sym)`.  You can store
/// arbitrary metadata from Rust via [`environment::Environment::intern_symbol`]
/// and then mutate `sym.borrow_mut().plist`.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    /// Uppercased canonical name.
    pub name: String,
    /// Arbitrary key/value metadata attached to this symbol.
    pub plist: ordered::OrderedMap<String, LispVal>,
    /// Global value cell (the canonical-namespace binding for this symbol).
    ///
    /// Root-level (global) bindings live here rather than in a `HashMap` on the
    /// root environment frame, so a global/function reference resolves by reading
    /// the cell on the symbol the AST already holds — O(1), no hash, no chain
    /// walk. Local bindings (params, `let`, `prog`, loop vars) still live in
    /// their frame's map. Because each interpreter chain has its own
    /// `SymbolTable`, these cells are naturally scoped per global namespace, so
    /// independent `make-environment` namespaces stay isolated.
    pub value: Option<LispVal>,
    /// Monotonic id assigned by [`environment::SymbolTable::intern`] or
    /// [`environment::SymbolTable::gensym`].  Used as the key in local
    /// environment frames (`HashMap<u32, LispVal>`) so that binding and lookup
    /// use integer hashing instead of string hashing/cloning.
    pub id: u32,
    /// Cached flag: `true` iff `name.starts_with(':')`.  Set once at intern
    /// time so the hot `eval_step` symbol arm avoids a string scan on every
    /// variable reference.
    pub is_keyword: bool,
    /// Cached flag: `true` once this symbol has been marked as a dynamic
    /// (special) variable via [`environment::Environment::mark_dynamic`].  Set
    /// via `borrow_mut()` in `mark_dynamic`; read via `borrow()` in
    /// `Environment::resolve`, replacing the `dynamic_vars` set probe on the
    /// hot evaluation path.
    pub is_dynamic: bool,
    /// The proclamation number that made this symbol dynamic, counted from 1;
    /// 0 while it is lexical. Code elaborated before that number treats the
    /// symbol as lexical (#819).
    pub proclaimed_at: u32,
    /// Precomputed special-form tag.  `None` for ordinary symbols (the
    /// overwhelmingly common case — every user-defined function call pays zero
    /// cost for this field).  Set once at [`environment::SymbolTable::intern`]
    /// time; never changes afterwards.
    pub special_form: Option<SpecialForm>,
}

/// A `setq` target in compiled code: the symbol, plus its compile-time
/// resolution when the compiler resolved the reference to a slot frame
/// (issue #800, #819 — see [`Code::SetVar`]).
#[derive(Debug)]
pub struct SetTarget {
    pub sym: Shared<SharedCell<Symbol>>,
    /// `(depth, slot)` when an enclosing form binds the target lexically;
    /// `None` for targets that are free, or dynamic at elaboration.
    pub slot: Option<(u16, u16)>,
}

/// Compiled intermediate representation for a lambda body (Milestone 1).
///
/// [`Code`] is produced by `evaluator::compile::compile` at lambda-creation
/// time and stored in [`Lambda::compiled`].  `evaluator::compile::exec` runs
/// it with an internal TCO trampoline.  Any form that the compiler does not
/// yet handle is wrapped in [`Code::Interp`], which falls back to the
/// tree-walking evaluator transparently.
///
/// ## Variants handled (M1 + M2)
///
/// | Variant         | Lisp form |
/// |-----------------|-----------|
/// | `Const`         | literals, `(quote datum)` |
/// | `Var`           | symbol references |
/// | `If`            | `(if cond then [else])` |
/// | `Seq`           | `(progn f1 … fn)` |
/// | `Let`           | `(let ((v e) …) body…)` with lexical variables only |
/// | `Call`          | ordinary function calls (fixed-arity and `&rest`) |
/// | `SetVar`        | `(setq v1 e1 …)` |
/// | `UnwindProtect` | `(unwind-protect body cleanup…)` |
/// | `While`         | `(while cond body…)` |
/// | `For`           | `(for (var start end [step]) body…)` |
///
/// Dynamic-variable `let`, `catch`/`throw`, `block`/`return-from`, and
/// `prog`/`go`/`return` are deliberately left as `Code::Interp`: the
/// tree-walker fallback already handles them correctly (with full TCO, since
/// the M1' unified trampoline), and the payoff of compiling them is low
/// relative to the correctness risk (`prog`/`go` in particular doesn't map
/// onto this tree-shaped IR without a larger, M3-scale redesign).
/// | `MacroCall` | a macro call and its expansion (#814) |
/// | `Interp`| fallback to tree-walker |
#[derive(Debug)]
pub enum Code {
    /// A constant value — number, string, char, nil, or a quoted datum.
    Const(LispVal),
    /// A variable reference: resolve the symbol in the current environment.
    Var(Shared<SharedCell<Symbol>>),
    /// A compile-time-resolved lexical parameter read (issue #200 M3):
    /// `depth` frames up the parent chain, then `slots[slot]` — no symbol
    /// resolution, no hashing. `sym` is the soundness fallback: when the
    /// frame at `depth` carries no routing (a binding path not yet
    /// slot-converted, e.g. a tree-walker `apply`), execution falls back to
    /// reading the frames' maps, then to full resolution — coverage affects
    /// speed, never correctness.
    ///
    /// The slot read itself is final: the binding was resolved lexically at
    /// compile time, and under the elaboration-time rule for special
    /// declarations (#800, #819) a later `defdynamic`/`defvar` of the same
    /// name does not redirect an already-elaborated reference to the dynamic
    /// cell. When that slot does not exist, the nearest frame binding from
    /// `depth` outward is read: the frame may keep the binding in its map (a
    /// tree-walker `apply` call path), or be a `LET*` frame that has not
    /// bound the variable yet. Only when no frame binds the symbol does
    /// execution fall back to full resolution, which reads the symbol cell.
    /// A reference elaborated while the symbol is dynamic is a [`Code::Var`].
    LocalGet {
        depth: u16,
        slot: u16,
        sym: Shared<SharedCell<Symbol>>,
    },
    /// `(if cond then else)`.  The else branch is `Const(Nil)` when absent.
    If(Shared<Code>, Shared<Code>, Shared<Code>),
    /// `(cond (test body…) …)`: every clause test runs in ONE step, as in
    /// the tree-walker's COND, so both tiers charge the same fuel. The
    /// first truthy test's body runs (non-last forms non-tail, the last in
    /// tail position). When no test is truthy, `otherwise` runs in the same
    /// step: `Const(NIL)` for an exhausted clause list, or `Interp` of the
    /// remaining clauses when one cannot be compiled (a `(test)` clause).
    Cond {
        clauses: Vec<(Shared<Code>, Vec<Shared<Code>>)>,
        otherwise: Shared<Code>,
    },
    /// `(progn f1 … fn)` — evaluate all, return the last.
    Seq(Vec<Shared<Code>>),
    /// `(let ((v1 e1) …) body…)` with only lexical (non-dynamic) bindings.
    ///
    /// Each init expression is evaluated in the *outer* environment and then
    /// bound in a fresh child environment, matching standard `let` semantics.
    /// Any clause that involves a dynamic variable falls back to `Code::Interp`
    /// at compile time so that `DynamicBinding` RAII guards are handled
    /// correctly by the tree-walking evaluator.
    Let {
        /// `(symbol_id, init_code)` pairs, evaluated in the outer env.
        bindings: Vec<(u32, Shared<Code>)>,
        /// Slot routing for the child frame (issue #200 M3 slice 2): the
        /// binder ids, one shared table per LET form so frame creation
        /// does not allocate it. Present iff the binders are distinct —
        /// degenerate duplicate-binder LETs keep the map path.
        routing: Option<Shared<Vec<u32>>>,
        /// Body evaluated in the child env (tail position).
        body: Shared<Code>,
    },
    /// `(let* ((v1 e1) …) body…)` with only lexical (non-dynamic) bindings.
    ///
    /// Sequential binding in ONE child frame, exactly like the tree-walker's
    /// `LET*`: each init runs in that frame (so it sees the binders before
    /// it, and a closure it creates captures the frame), then its value is
    /// written into the frame. With distinct binders the frame is a slot
    /// frame whose slots fill in order (`Environment::push_slot`); a routed
    /// id whose slot is not yet filled is unbound on that frame, so an init
    /// never observes a later binder early. Dynamic or unbindable binders
    /// fall back to `Code::Interp` at compile time.
    LetStar {
        /// `(symbol_id, init_code)` pairs, evaluated in order in the child.
        bindings: Vec<(u32, Shared<Code>)>,
        /// Slot routing for the child frame, present iff binders are distinct.
        routing: Option<Shared<Vec<u32>>>,
        /// Body evaluated in the child env (tail position).
        body: Shared<Code>,
    },
    /// `(and f1 … fn)`: evaluate left to right; the first NIL returns NIL
    /// without evaluating the rest; otherwise the last value (`T` when
    /// empty). Every operand is a non-tail evaluation, as in the
    /// tree-walker's `AND`.
    And(Vec<Shared<Code>>),
    /// `(or f1 … fn)`: evaluate left to right; the first non-NIL value is
    /// returned without evaluating the rest; otherwise NIL. Every operand
    /// is a non-tail evaluation, as in the tree-walker's `OR`.
    Or(Vec<Shared<Code>>),
    /// A function call: evaluate callee and all args, then apply.
    ///
    /// `original` is the raw AST form.  It is used as a transparent fallback
    /// when the callee turns out to be a macro, fexpr, or vau operative at
    /// runtime — those forms need their arguments *unevaluated* and must be
    /// re-routed through the tree-walking `eval`.
    Call {
        callee: Shared<Code>,
        args: Vec<Shared<Code>>,
        /// Original AST form for the macro/fexpr/vau fallback path.
        original: LispVal,
    },
    /// A call of a macro named by a global symbol, expanded when the code
    /// around it was elaborated (#814).
    MacroCall {
        /// The macro's name.
        sym: Shared<SharedCell<Symbol>>,
        /// The call as written, for expanding it again.
        original: LispVal,
        /// The macro that was expanded and the code of its expansion.
        site: SharedCell<MacroSite>,
    },
    /// `(setq v1 e1 v2 e2 …)` — evaluate each `ei` in order and store it into
    /// `vi` (created in the current environment if not already bound,
    /// matching the tree-walker). Returns the last value assigned.
    ///
    /// Each target carries its compile-time resolution (#800, #819): a
    /// target the compiler resolved to a slot frame writes that slot
    /// directly — or the nearest frame binding when that slot does not exist
    /// at run time — so a later proclamation of the name does not
    /// divert the write to the dynamic cell while the function's reads stay
    /// lexical. Targets left unresolved (free, or dynamic at elaboration),
    /// and resolved targets that no frame binds, go through
    /// [`Environment::update_sym`], exactly as before.
    SetVar(Vec<(SetTarget, Shared<Code>)>),
    /// `(unwind-protect body cleanup…)` — evaluate `body`, then always
    /// evaluate every `cleanup` form (even if `body` errored or performed a
    /// non-local exit), then propagate `body`'s result.
    UnwindProtect {
        body: Shared<Code>,
        cleanups: Vec<Shared<Code>>,
    },
    /// `(while cond body…)` — re-test `cond` before each iteration; body runs
    /// in the current environment (no per-iteration frame). Yields `NIL`.
    While {
        cond: Shared<Code>,
        body: Vec<Shared<Code>>,
    },
    /// `(for (var start end [step]) body…)` — inclusive integer range, one
    /// reused child frame, in-place counter mutation. Yields `NIL`.
    For {
        var_id: u32,
        start: Shared<Code>,
        end: Shared<Code>,
        step: Option<Shared<Code>>,
        body: Vec<Shared<Code>>,
    },
    /// A `(lambda (params…) body…)` literal appearing inside a compiled body.
    ///
    /// The body is compiled **once**, at the enclosing definition's compile
    /// time; each execution only constructs the [`Lambda`] value — capturing
    /// the current environment and interning the parameter ids — and reuses
    /// this pre-compiled body instead of recompiling it on every call
    /// (issue #233).
    MakeLambda {
        /// Raw parameter list form (e.g. `(x y &REST z)`), parsed at
        /// construction time against the running environment.
        params: LispVal,
        /// The lambda body as one form: the expression, or a `PROGN` of them.
        body: LispVal,
        /// The body pre-compiled once at enclosing-compile time.
        compiled_body: Shared<Code>,
        /// The proclamation number at enclosing-compile time.
        elaborated_at: u32,
    },
    /// Fallback: call the tree-walking `eval` on the original AST form.
    Interp(LispVal),
    /// A form that makes or defines a macro, a fexpr or a vau. The tree-walker
    /// runs it, with the body that was compiled with the code around it.
    MakeOperative {
        /// The form as written.
        form: LispVal,
        /// The body pre-compiled once at enclosing-compile time.
        compiled_body: Shared<Code>,
        /// The proclamation number at enclosing-compile time.
        elaborated_at: u32,
    },
    /// A form nested too deeply to be compiled with the code around it. It is
    /// compiled when it first runs.
    Deferred {
        /// The form as written.
        form: LispVal,
        /// Its code, once it has run.
        code: SharedCell<Option<Shared<Code>>>,
    },
}

/// A lexical closure created by `(lambda (params…) body…)` or `defun`.
///
/// When called, a new child environment is created whose lexical parent is
/// `env` (the definition site) and whose dynamic parent is the caller's
/// environment (so dynamic/special variables propagate correctly).  Parameters
/// are bound in this child env before `body` is evaluated.
///
/// If `rest_param` is `Some(name)`, any arguments beyond the fixed `params`
/// are collected into a list and bound to that name (the `&REST` convention).
#[derive(Debug, Clone)]
pub struct Lambda {
    /// Fixed parameter names, in order.
    pub params: Vec<String>,
    /// Optional variadic parameter name (`&REST rest`).
    pub rest_param: Option<String>,
    /// Body expression (typically `(PROGN ...)` for multi-form bodies).
    pub body: Box<LispVal>,
    /// Captured lexical environment (definition site).
    pub env: Shared<Environment>,
    /// Symbol ids for the fixed parameters (parallel to `params`).  Used as
    /// the binding key in local environment frames instead of cloning Strings.
    pub param_ids: Vec<u32>,
    /// Symbol id for the `&REST` parameter, if any.
    pub rest_param_id: Option<u32>,
    /// Shared slot-routing table for call frames (issue #200 M3): the
    /// fixed parameter ids, one `Rc` reused by every call so frame
    /// creation does not allocate a table. Derived artefact like
    /// `compiled` — excluded from `PartialEq`.
    pub param_routing: Shared<Vec<u32>>,
    /// Pre-compiled body for the fast execute path (Milestone 1).
    ///
    /// Set by `make_lambda` at definition time.  `None` for lambdas
    /// constructed outside the evaluator (tests, embedders).  Excluded from
    /// [`PartialEq`] and hash so that two otherwise-identical lambdas are
    /// still considered equal regardless of whether they carry a compiled body.
    pub compiled: Option<Shared<Code>>,
    /// Ids of the parameters that were dynamic when this closure was
    /// elaborated. Only these bind dynamically; a later proclamation changes
    /// nothing here (#800, #819). Excluded from [`PartialEq`].
    pub dynamic_params: Shared<Vec<u32>>,
    /// The proclamation number when the body was elaborated: a symbol
    /// proclaimed after it is lexical in this body. Excluded from
    /// [`PartialEq`].
    pub elaborated_at: u32,
}

impl PartialEq for Lambda {
    fn eq(&self, other: &Self) -> bool {
        self.params == other.params
            && self.rest_param == other.rest_param
            && self.body == other.body
            && Shared::ptr_eq(&self.env, &other.env)
        // `compiled` is intentionally excluded — it is a derived artefact and
        // does not affect the semantic identity of the closure.
    }
}

/// A fexpr ("function expression") created by `(defexpr name (args-sym) body…)`.
///
/// Unlike a lambda, a fexpr receives its arguments **unevaluated** — the
/// entire argument list is passed as a single `LispVal` list bound to the
/// name in `params[0]`.  The fexpr body can then selectively call `(eval …)`
/// on whichever arguments it chooses.
///
/// Fexprs are the classic Lisp mechanism for user-defined special forms.
/// They differ from macros in that they compute a *value* directly rather
/// than returning code to be evaluated.
#[derive(Debug, Clone)]
pub struct Fexpr {
    /// Single-element vec containing the name for the unevaluated arg list.
    pub params: Vec<String>,
    /// Body expression.
    pub body: Box<LispVal>,
    /// Captured lexical environment.
    pub env: Shared<Environment>,
    /// Symbol ids for the parameters (parallel to `params`).
    pub param_ids: Vec<u32>,
    /// Pre-compiled body, set by `make_fexpr` at definition time so the
    /// body keeps the bindings and references resolved then (#800, #819)
    /// instead of re-deciding them from the live dynamic flags at call
    /// time. `None` for fexprs constructed outside the evaluator.
    /// Excluded from `PartialEq`.
    pub compiled: Option<Shared<Code>>,
    /// Ids of the parameters that were dynamic when this fexpr was
    /// elaborated. Only these bind dynamically; a later proclamation changes
    /// nothing here (#800, #819). Excluded from [`PartialEq`].
    pub dynamic_params: Shared<Vec<u32>>,
    /// The proclamation number when the body was elaborated: a symbol
    /// proclaimed after it is lexical in this body. Excluded from
    /// [`PartialEq`].
    pub elaborated_at: u32,
}

impl PartialEq for Fexpr {
    fn eq(&self, other: &Self) -> bool {
        self.params == other.params
            && self.body == other.body
            && Shared::ptr_eq(&self.env, &other.env)
    }
}

/// A macro created by `(defmacro name (params…) body…)`.
///
/// Macros receive their arguments **unevaluated** and return a Lisp form
/// (the *expansion*) which is then evaluated in the caller's environment.
/// This two-phase design (expand-then-eval) distinguishes macros from fexprs.
///
/// Supports `&REST` for variadic parameter lists, enabling patterns like
/// `(defmacro when (test &rest body) \`(if ,test (progn ,@body) nil))`.
#[derive(Debug, Clone)]
pub struct Macro {
    /// Fixed parameter names.
    pub params: Vec<String>,
    /// Optional `&REST` parameter for remaining arguments.
    pub rest_param: Option<String>,
    /// Body expression; evaluating it must produce a valid Lisp form.
    pub body: Box<LispVal>,
    /// Captured lexical environment (definition site).
    pub env: Shared<Environment>,
    /// Symbol ids for the fixed parameters (parallel to `params`).
    pub param_ids: Vec<u32>,
    /// Symbol id for the `&REST` parameter, if any.
    pub rest_param_id: Option<u32>,
    /// Pre-compiled body, set by `make_macro` at definition time so the
    /// body keeps the bindings and references resolved then (#800, #819)
    /// instead of re-deciding them from the live dynamic flags at expansion
    /// time. `None` for macros constructed outside the evaluator.
    /// Excluded from `PartialEq`.
    pub compiled: Option<Shared<Code>>,
    /// Ids of the parameters that were dynamic when this macro was
    /// elaborated. Only these bind dynamically; a later proclamation changes
    /// nothing here (#800, #819). Excluded from [`PartialEq`].
    pub dynamic_params: Shared<Vec<u32>>,
    /// The proclamation number when the body was elaborated: a symbol
    /// proclaimed after it is lexical in this body. Excluded from
    /// [`PartialEq`].
    pub elaborated_at: u32,
}

impl PartialEq for Macro {
    fn eq(&self, other: &Self) -> bool {
        self.params == other.params
            && self.rest_param == other.rest_param
            && self.body == other.body
            && Shared::ptr_eq(&self.env, &other.env)
    }
}

/// What a [`Code::MacroCall`] was expanded to, and from which macro.
///
/// The code is valid while the name still has that macro as its value,
/// compared by identity (`Shared::ptr_eq`). Redefining the macro makes a new
/// `Shared<Macro>`, so the next call expands again.
#[derive(Debug, Clone)]
pub struct MacroSite {
    /// The macro that was expanded; `None` when the name was no macro any more
    /// and `code` is a function call.
    pub expanded: Option<Shared<Macro>>,
    /// The compiled expansion. `None` when expanding signalled an error: the
    /// call expands again and signals it.
    pub code: Option<Shared<Code>>,
}

/// The function signature for host-registered (native) Lisp callables.
pub type NativeFn = dyn Fn(&[LispVal], &Shared<Environment>) -> Result<LispVal, LispError>;

/// An operands parameter tree of a vau operative (#776).
///
/// `(vau (TREE ENV) body...)` matches the unevaluated operand list against
/// TREE. A [`ParamTree::Leaf`] binds the whole value it meets. A
/// [`ParamTree::List`] matches a list of operands item by item; its `tail`,
/// written `&rest s` or as a dotted tail, binds whatever operands remain
/// (possibly none). `()` is a list with no items and no tail, so it matches
/// exactly no operands. A leaf named [`IGNORE_MARKER`] (`#ignore`) matches
/// anything and binds nothing.
///
/// Parsed and matched by the evaluator's `vau_tree` module. The symbol form of
/// the operands parameter has no tree.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamTree {
    /// A symbol: its name and its canonical binder id.
    Leaf { name: String, id: u32 },
    /// A list of sub-trees, with an optional tail leaf that takes the rest.
    List {
        items: Vec<ParamTree>,
        tail: Option<Box<ParamTree>>,
    },
}

/// A Kernel-style vau operative closure.
///
/// When called, `operands_param` is bound to the **unevaluated** operand list
/// and `env_param` is bound to the **caller's lexical environment** as a
/// `LispVal::Environment`.  The body is then evaluated in the extended closure
/// env, which gives full access to both.
#[derive(Debug, Clone)]
pub struct Vau {
    pub operands_param: String,
    pub env_param: String,
    pub body: Box<LispVal>,
    pub env: Shared<Environment>,
    /// Symbol id for the operands parameter.
    pub operands_param_id: u32,
    /// The operands parameter as a tree (#776). `None` for the symbol form,
    /// which uses `operands_param` and `operands_param_id`. For a tree those
    /// two hold `""` and `u32::MAX`, and bind nothing.
    pub operands_tree: Option<Shared<ParamTree>>,
    /// Symbol id for the environment parameter.
    pub env_param_id: u32,
    /// Pre-compiled body, set at definition time so the body keeps the
    /// bindings and references resolved then (#800, #819) instead of
    /// re-deciding them from the live dynamic flags at call time. `None`
    /// for vaus constructed outside the evaluator. Excluded from
    /// `PartialEq`.
    pub compiled: Option<Shared<Code>>,
    /// Ids of the parameters that were dynamic when this operative was
    /// elaborated. Only these bind dynamically; a later proclamation changes
    /// nothing here (#800, #819). Excluded from [`PartialEq`].
    pub dynamic_params: Shared<Vec<u32>>,
    /// The proclamation number when the body was elaborated: a symbol
    /// proclaimed after it is lexical in this body. Excluded from
    /// [`PartialEq`].
    pub elaborated_at: u32,
}

/// The name that an environment parameter written `#ignore` has. An operative
/// with it does not receive its caller's environment (#776).
pub const IGNORE_MARKER: &str = "#IGNORE";

impl Vau {
    /// Does this operative receive its caller's environment? Not when its
    /// environment parameter is `#ignore`.
    pub fn receives_environment(&self) -> bool {
        self.env_param != IGNORE_MARKER
    }
}

impl PartialEq for Vau {
    fn eq(&self, other: &Self) -> bool {
        self.operands_param == other.operands_param
            && self.operands_tree == other.operands_tree
            && self.env_param == other.env_param
            && self.body == other.body
            && Shared::ptr_eq(&self.env, &other.env)
    }
}

// NOTE: the crate-level doc block is at the very top of this file (//! lines).
// Additional sections are appended here so that rustdoc renders them in order.

/// The universal value type of the Lamedh Lisp interpreter.
///
/// Every Lisp object — numbers, strings, lists, functions, hash tables — is
/// represented as a `LispVal`.  The variants map directly to the types defined
/// in the Lisp 1.5 manual, extended with modern additions.
///
/// ## Memory model
///
/// - **Cons cells** are one `Rc` allocation holding both children
///   ([`ConsCell`]), so sharing a list head is an O(1) refcount bump.  Cons
///   cells are immutable: no operation changes the car or cdr of an existing
///   cell.
/// - **Symbols** are interned: two occurrences of `FOO` share one
///   `Rc<RefCell<Symbol>>`.  [`LispVal::eq`] for symbols uses pointer equality,
///   matching the Lisp `EQ` predicate.
/// - **Hash tables**, **arrays**, **environments**, and **natives** all use `Rc`
///   for shared ownership.
///
/// ## Truthiness
///
/// [`LispVal::Nil`] is the only falsy value.  Everything else — including `0`,
/// `""`, and empty string — is truthy.  Use [`LispVal::is_truthy`] in Rust code
/// and `(not x)` in Lisp code.
///
/// ## Conversion
///
/// Use the `From<T>` impls for Rust→Lisp conversion and `TryFrom<LispVal>` for
/// Lisp→Rust:
///
/// ```rust,ignore
/// let n: LispVal = LispVal::from(42i64);         // Number(42)
/// let s: LispVal = LispVal::from("hello");        // String("hello")
/// let lst = LispVal::list([1i64, 2, 3]);          // (1 2 3)
///
/// let x: i64 = i64::try_from(n)?;                // 42
/// let v: Vec<LispVal> = Vec::try_from(lst)?;     // [Number(1), Number(2), Number(3)]
/// ```
// `repr(u64)`: the tag fills the whole first word, so every variant's payload
// sits in the second word and a `LispVal` copy is two aligned 8-byte moves.
// With the default 1-byte tag, `Char`/`Float32`/`Builtin` payloads sat in
// bytes 1..7, so every copy of any `LispVal` also moved those seven bytes as
// two overlapping unaligned 4-byte loads (bytes 1..4 and 4..7) that read
// across the narrower stores which wrote them, a store-forwarding stall on
// x86 on nearly every value move. Instruction counts barely change; the
// interpreter was 20-30% slower in wall time (#427). The tag's unused values
// stay a niche, so `Option<LispVal>` is still 16 bytes.
#[repr(u64)]
pub enum LispVal {
    /// An interned symbol such as `FOO`, `+`, or `*MY-VAR*`.
    Symbol(Shared<SharedCell<Symbol>>),
    /// A 64-bit signed integer.
    Number(i64),
    /// A single byte (character, 0–255). Produced by char literals (`'a'` →
    /// `Char(97)`). Coerces to `Number` in arithmetic, like C integer
    /// promotion. Distinct from `Number`: `charp` tests for this type;
    /// `fixp` does not match it.
    Char(u8),
    /// A 64-bit IEEE 754 floating-point number.
    Float(f64),
    /// A 32-bit IEEE 754 floating-point number (issue #425): `float32`.
    /// Read as `1.5f0` (the Common Lisp single-float exponent marker),
    /// produced by `(float32 x)` and by `aref` on a `float32` typed array.
    /// Arithmetic between two `float32`s (or a `float32` and an integer)
    /// rounds to `f32` after every operation; any `float64` operand widens
    /// the whole operation to `float64` (exact widening, then `f64` math).
    /// An unqualified "float" always means `float64`.
    Float32(f32),
    /// An integer of a declared width of at most 32 bits (issue #821): read
    /// as `5s32`, `-3s8` or `255u8`, produced by the `to-T`/`wrap-T`/
    /// `saturate-T` conversions and by arithmetic on such values. Build one
    /// with [`LispVal::sized`]; read any width with [`LispVal::as_sized`].
    Sized(sized::SizedInt),
    /// An unsigned 64-bit integer (issue #821): `18446744073709551615u64`.
    /// Apart from `Sized`, because type and value together would not fit
    /// the 8-byte payload that keeps a `LispVal` at 16 bytes.
    U64(u64),
    /// A UTF-8 string.
    ///
    /// Behind a [`Shared`] pointer (a thin, one-word handle): cloning a
    /// string value is a reference-count bump, not a heap copy, and the
    /// variant no longer makes every `LispVal` carry an inline 24-byte
    /// `String` (whose niche also made every discriminant test a
    /// multi-instruction decode). Lisp strings are immutable values; every
    /// string operation builds a new one. Construct with [`LispVal::string`].
    /// The payload is a [`lispstr::LispStr`]: the UTF-8 text plus a
    /// precomputed all-ASCII flag that makes character indexing O(1) for an
    /// ASCII string (#818).
    String(Shared<lispstr::LispStr>),
    /// A built-in primitive function.  See [`BuiltinFunc`].
    Builtin(BuiltinFunc),
    /// A lexical closure.  See [`Lambda`].
    ///
    /// Behind a [`Shared`] pointer: closures are far larger than the other
    /// variants, so storing them inline would make every `LispVal` (even a
    /// `Number`) as wide as a `Lambda`. A closure is immutable once made, so
    /// it is shared rather than boxed: every call site that resolves a
    /// function name clones the `LispVal`, and a refcount bump replaces the
    /// deep copy (params `Vec<String>`, body box, id vectors) a `Box` paid on
    /// every call. `Macro`/`Vau` are `Shared` for the same identity reason as
    /// `Fexpr` (issue #816).
    Lambda(Shared<Lambda>),
    /// A fexpr (unevaluated-argument function).  See [`Fexpr`].
    ///
    /// `Shared`, not `Box` (issue #816): a clone is a new object under `Box`,
    /// so two names for one fexpr would stop being `EQ`; with `Shared` the
    /// handle is shared and `EQ` is pointer identity, like `Macro`/`Vau`.
    Fexpr(Shared<Fexpr>),
    /// A macro (code-returning function).  See [`Macro`].
    ///
    /// `Shared`, not `Box` (issue #460): a compiled call site keeps its
    /// expansion for as long as the name has the macro it expanded
    /// (`Shared::ptr_eq`), so the macro binding itself needs a stable
    /// pointer identity to compare against on every call. `PartialEq`
    /// stays structural (see `impl PartialEq for Macro`) — `EQUAL` on two
    /// macros is unaffected by this change.
    Macro(Shared<Macro>),
    /// A Kernel-style vau operative.  See [`Vau`].
    ///
    /// `Shared`, so that [`LispVal::Wrapped`] and the operative it was made
    /// from are one object: `(unwrap (wrap v))` is `v` (#776).
    Vau(Shared<Vau>),
    /// An applicative made from an operative by `WRAP` (#776): a call
    /// evaluates the operands and hands the list of values to the operative.
    /// Holds a [`LispVal::Vau`] or a [`LispVal::Fexpr`]; never another
    /// `Wrapped`.
    Wrapped(Shared<LispVal>),
    /// The operative form of an applicative, made by `UNWRAP` (#776): a call
    /// applies the applicative to the operands as they are, unevaluated.
    /// Holds a [`LispVal::Lambda`], [`LispVal::Builtin`] or
    /// [`LispVal::Native`].
    Unwrapped(Shared<LispVal>),
    /// Compiled code in place of an evaluated subform, inside a form that the
    /// compiler left to the tree-walker (#814). Never the value of a program.
    Code(Shared<Code>),
    /// A cons cell: one [`Shared`] allocation holding both children (a
    /// [`ConsCell`]), so building a cell is one allocation and the handle is
    /// one word. Cloning a list is an O(1) refcount bump instead of a deep
    /// copy — cons cells are immutable, so structural sharing is sound.
    /// Build with [`LispVal::cons`]; read with `LispVal::Cons(c)` and
    /// `c.car` / `c.cdr`.
    ///
    /// **This immutability is load-bearing, not just a circular-list guard**
    /// (issue #114). Because clones share the same `Shared<ConsCell>`,
    /// any future op that mutates a cons cell *in place* (an
    /// in-place `RPLACA`/`RPLACD`, a `SETF`-of-`CAR`, a destructured-slot setter, …)
    /// would silently mutate every value sharing that sub-structure — parser
    /// output, captured closure bodies, quasiquote templates, macro-expansion
    /// inputs. If mutating list ops are ever added, do not mutate through the
    /// shared pointer: rebuild the spine being mutated, or gate destructive
    /// ops behind a distinct `Rc<RefCell<…>>` cell type. A cell also caches
    /// its hash, so assigning to `car` or `cdr` of a cell that has been
    /// hashed, even through `Rc::make_mut`, leaves the cache wrong.
    Cons(Shared<ConsCell>),
    /// The empty list / boolean false.  `()` and `NIL` are the same object.
    Nil,
    /// A mutable hash table, used as `(make-hash-table)`.  Keys and values are
    /// arbitrary `LispVal`s.
    HashTable(Shared<SharedCell<ordered::OrderedMap<LispVal, LispVal>>>),
    /// A host-registered Rust closure callable from Lisp.  See
    /// [`environment::Environment::register_fn`].
    ///
    /// The closure is boxed inside the [`Shared`] so the handle is one word
    /// (a `Shared<dyn Fn>` is two), which keeps every `LispVal` at 16 bytes.
    Native(Shared<Box<NativeFn>>),
    /// A first-class environment.  Obtained via `(the-environment)` or
    /// `(make-environment)`.  Can be passed to `(eval expr env)`.
    Environment(Shared<Environment>),
    /// A 0-indexed mutable vector (Lisp 1.5 `array`).  Created by `(array n)`;
    /// accessed with `(fetch a i)` / `(store a i v)`.
    Array(Shared<SharedCell<Vec<LispVal>>>),
    /// A flat typed array: elements stored as raw `u64` words in the same
    /// header-prefixed `[len, e0, e1, …]` layout the typed JIT's call-arena
    /// buffers use (see `jit::runtime::Ctx::alloc_buffer`), with a declared
    /// element type. Created by `(typed-array n elem-type)` or returned by a
    /// typed function; accessed with `aref`/`aset` alongside `LispVal::Array`.
    /// Passing one to a typed function whose parameter's array element type
    /// matches lets the JIT membrane hand the native call the buffer's raw
    /// pointer directly instead of copying (`jit::Value::TypedArray`) — the
    /// point of this variant existing separately from `Array`.
    TypedArray(Shared<TypedArrayObj>),
    /// A typed, nominal struct value crossing the typed membrane.
    Struct(Shared<StructObj>),
    /// A host-defined extension value.  Use [`LispVal::ext`] to construct.
    /// See [`LispValExtension`]. The trait object is boxed inside the
    /// [`Shared`] so the handle is one word (a `Shared<dyn _>` is two), which
    /// keeps every `LispVal` at 16 bytes.
    Extension(Shared<Box<dyn LispValExtension>>),
    /// A first-class error/condition value: a message plus an optional data
    /// payload (a cons list of "irritants", or `Nil`).  Constructed with
    /// `(make-error msg data)`, signalled by `(error ...)`, and bound by the
    /// handler variable in `(handler-case ...)`.  Boxed behind a [`Shared`]
    /// pointer so the `LispVal` stays small.
    Error(Shared<ErrorObj>),
    /// A synchronous binary I/O handle (issue #255, epic #253): a file,
    /// in-memory byte buffer, standard stream, or host-wrapped
    /// reader/writer. Opaque from Lisp — operated on only through the
    /// `PORT-*` kernel primitives (`src/evaluator/builtins_ports.rs`),
    /// wrapped by the `PORTS` module (`lib/31-ports.lisp`). Compares by
    /// identity, like `Array`/`HashTable`/`Environment`. See [`PortObj`].
    ///
    /// A connected TCP stream (issue #258, epic #253) is represented as an
    /// ordinary `Port` too (`PortState::TcpStream`), so every `PORTS`
    /// operation (`read-byte!`, `write-bytes!`, `close!`, `port-p`, ...)
    /// works on it unchanged -- see `TCP-CONNECT*`/`TCP-ACCEPT*` in
    /// `src/evaluator/builtins_net.rs`.
    Port(Shared<PortObj>),
    /// A network listener or datagram socket (issue #258, epic #253):
    /// opaque owned resources that are NOT byte streams (unlike a connected
    /// TCP stream, which is a [`LispVal::Port`]) -- a `TcpListener` accepts
    /// connections, a `UdpSocket` sends/receives whole datagrams. Wrapped by
    /// the `TCP`/`UDP` modules (`lib/37-net.lisp`/`38-tcp.lisp`/`39-udp.lisp`).
    /// Opaque from Lisp -- operated on only through the `TCP-*`/`UDP-*`/
    /// `NET-HANDLE-*` kernel primitives (`src/evaluator/builtins_net.rs`).
    /// Compares by identity, like [`LispVal::Port`]. See [`NetHandleObj`].
    NetHandle(Shared<NetHandleObj>),
    /// A spawned child process (issue #260, epic #253): an opaque owned
    /// handle over `std::process::Child`. Never a bare PID -- operated on
    /// only through the `OS-PROCESS-*` kernel primitives
    /// (`src/evaluator/builtins_os.rs`), wrapped by the `OS` module
    /// (`lib/41-os.lisp`). Its stdin/stdout/stderr pipes (when requested as
    /// `:PIPE`) are ordinary [`LispVal::Port`]s (issue #255), reusing
    /// [`LispVal::wrap_reader`]/[`LispVal::wrap_writer`]. Compares by
    /// identity, like [`LispVal::Port`]/[`LispVal::NetHandle`]. See
    /// [`ChildObj`].
    OsChild(Shared<ChildObj>),
    /// A message-passing channel (only present under the `concurrency` feature).
    ///
    /// Created with `(make-channel)`.  Both ends are bundled together so that
    /// one side can be cloned off and used from another evaluation context.
    /// Values cross the channel boundary as printer-serialised strings and are
    /// re-read by the receiver.
    #[cfg(feature = "concurrency")]
    Channel(std::sync::Arc<ChannelObj>),
}

/// The payload of a [`LispVal::Error`].
///
/// Conceptually a small map of `message` (a `String`) and `data` (a cons cell
/// or `Nil`).  Modelled as a struct with those two fields rather than a literal
/// `HashMap` so the common accessors are direct field reads.
#[derive(Debug, Clone)]
pub struct ErrorObj {
    /// Human-readable error message.
    pub message: String,
    /// Structured payload: a cons list of irritants, or `Nil`.
    pub data: LispVal,
    /// The class of the condition (#815); `None` for a kernel error that has
    /// none. `(error ...)` and `(make-error ...)` give `UserError`.
    pub class: Option<ConditionClass>,
}

/// Backing storage for a [`PortObj`]. Never exposed to Lisp directly —
/// `PortObj`'s methods are the only way in or out, so a raw file descriptor
/// never crosses the Lisp boundary (issue #255's embedding requirement).
enum PortState {
    /// Closed (either explicitly, or default-constructed). Every operation
    /// except `close`/`port-open-p` errors on this state.
    Closed,
    File(fs::File),
    MemoryInput(std::io::Cursor<Vec<u8>>),
    /// A growable output buffer; not seekable (append-only), matching the
    /// simplest reading of "output byte-array port" in the issue.
    MemoryOutput(Vec<u8>),
    Stdin(std::io::Stdin),
    Stdout(std::io::Stdout),
    Stderr(std::io::Stderr),
    /// A host-registered arbitrary byte source, installed via
    /// [`LispVal::wrap_reader`] without exposing a raw fd to Lisp.
    HostReader(Box<dyn Read>),
    /// A host-registered arbitrary byte sink, installed via
    /// [`LispVal::wrap_writer`].
    HostWriter(Box<dyn Write>),
    /// A connected TCP stream (issue #258, epic #253) -- `TCP-CONNECT*` or
    /// `TCP-ACCEPT*` in `src/evaluator/builtins_net.rs`. Not seekable. The
    /// only `PortState` with TCP-specific out-of-band operations
    /// (`shutdown`/timeouts/peer address); see [`PortObj::tcp_peer_addr`]
    /// and friends below.
    ///
    /// Reads are buffered, so that a line read byte by byte does not cost a
    /// syscall per byte. Writes are NOT buffered (they go straight to the
    /// socket, with `TCP_NODELAY` set), so a program never has to flush
    /// before waiting for its peer's reply.
    TcpStream(BufReader<TcpStream>),
    /// A TLS client stream wrapping a connected TCP port (issue #365, epic
    /// #253), only present with the `net-tls` cargo feature. Not seekable.
    /// Boxed because `rustls::StreamOwned` is large relative to the other
    /// variants here (it embeds the whole `ClientConnection` state machine),
    /// and this is the rare variant, not the hot one.
    #[cfg(feature = "net-tls")]
    TlsClient(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
    /// A TLS server stream wrapping an accepted TCP port (issue #365, epic
    /// #253), only present with the `net-tls` cargo feature. Mirrors
    /// `TlsClient`.
    #[cfg(feature = "net-tls")]
    TlsServer(Box<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>),
}

impl fmt::Debug for PortState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tag = match self {
            PortState::Closed => "Closed",
            PortState::File(_) => "File",
            PortState::MemoryInput(_) => "MemoryInput",
            PortState::TcpStream(_) => "TcpStream",
            PortState::MemoryOutput(_) => "MemoryOutput",
            PortState::Stdin(_) => "Stdin",
            PortState::Stdout(_) => "Stdout",
            PortState::Stderr(_) => "Stderr",
            PortState::HostReader(_) => "HostReader",
            PortState::HostWriter(_) => "HostWriter",
            #[cfg(feature = "net-tls")]
            PortState::TlsClient(_) => "TlsClient",
            #[cfg(feature = "net-tls")]
            PortState::TlsServer(_) => "TlsServer",
        };
        write!(f, "{tag}")
    }
}

/// The payload of a [`LispVal::Port`] (issue #255, epic #253): a synchronous
/// binary I/O handle over a file, an in-memory byte buffer, a standard
/// stream, or a host-wrapped reader/writer.
///
/// **Deterministic ownership.** The documented contract is an explicit
/// close (`(ports:close! p)`, or `(ports:with-open-port (p ...) ...)` which
/// closes on every exit path via `UNWIND-PROTECT`). Rust's ordinary `Drop`
/// — the underlying `File`/etc. closes automatically when the last
/// [`Shared`] reference to this `PortObj` is dropped, since `state` owns it
/// with no `mem::forget` anywhere — is a last-resort safety net, not the
/// primary cleanup path; nothing here needs a custom `Drop` impl because
/// `fs::File` and friends already close themselves on drop.
///
/// **Capabilities.** `PortObj` itself performs no capability checks; the
/// kernel primitives that construct one (`src/evaluator/builtins_ports.rs`)
/// check `READ-FS`/`CREATE-FS`/`IO` before ever calling these constructors,
/// exactly like the existing file builtins in `src/evaluator/apply.rs`.
#[derive(Debug)]
pub struct PortObj {
    /// Diagnostic resource kind, e.g. `"file"`, `"memory"`, `"stdin"`.
    pub kind: &'static str,
    /// Diagnostic name, e.g. a file path or `"<stdin>"`. Not necessarily
    /// unique; used only for `print`/error messages.
    pub name: String,
    readable: bool,
    writable: bool,
    seekable: bool,
    state: SharedCell<PortState>,
}

impl PortObj {
    fn new(
        kind: &'static str,
        name: impl Into<String>,
        readable: bool,
        writable: bool,
        seekable: bool,
        state: PortState,
    ) -> Shared<PortObj> {
        Shared::new(PortObj {
            kind,
            name: name.into(),
            readable,
            writable,
            seekable,
            state: SharedCell::new(state),
        })
    }

    /// True unless the port has been closed (explicitly or via `Drop`'s
    /// state transition — there is no separate case for the latter; closing
    /// always goes through the same `PortState::Closed` transition).
    pub fn is_open(&self) -> bool {
        !matches!(*self.state.borrow(), PortState::Closed)
    }

    pub fn is_readable(&self) -> bool {
        self.readable
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }

    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn require_open(&self) -> std::io::Result<()> {
        if self.is_open() {
            Ok(())
        } else {
            Err(std::io::Error::other("port is closed"))
        }
    }

    /// Read exactly one byte, or `Ok(None)` at EOF.
    pub fn read_byte(&self) -> std::io::Result<Option<u8>> {
        self.require_open()?;
        if !self.readable {
            return Err(std::io::Error::other("port is not readable"));
        }
        let mut buf = [0u8; 1];
        let n = self.read_into(&mut buf)?;
        Ok(if n == 0 { None } else { Some(buf[0]) })
    }

    /// Read up to `max` bytes. Returns fewer than `max` (including zero) at
    /// EOF or on a partial read — never `None`; EOF and "no bytes available
    /// right now" are both an empty/short `Vec`, matching `Read::read`.
    pub fn read_bytes(&self, max: usize) -> std::io::Result<Vec<u8>> {
        self.require_open()?;
        if !self.readable {
            return Err(std::io::Error::other("port is not readable"));
        }
        let mut buf = zeroed_buffer(max)?;
        let n = self.read_into(&mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    fn read_into(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            PortState::File(f) => f.read(buf),
            PortState::MemoryInput(c) => c.read(buf),
            PortState::Stdin(s) => s.lock().read(buf),
            PortState::HostReader(r) => r.read(buf),
            PortState::TcpStream(s) => s.read(buf),
            #[cfg(feature = "net-tls")]
            PortState::TlsClient(s) => s.read(buf),
            #[cfg(feature = "net-tls")]
            PortState::TlsServer(s) => s.read(buf),
            _ => Err(std::io::Error::other("port is not readable")),
        }
    }

    /// Write `data`; returns the number of bytes written (may be short of
    /// `data.len()` for a partial write).
    pub fn write_bytes(&self, data: &[u8]) -> std::io::Result<usize> {
        self.require_open()?;
        if !self.writable {
            return Err(std::io::Error::other("port is not writable"));
        }
        let mut state = self.state.borrow_mut();
        match &mut *state {
            PortState::File(f) => f.write(data),
            PortState::MemoryOutput(v) => {
                v.extend_from_slice(data);
                Ok(data.len())
            }
            PortState::Stdout(s) => s.lock().write(data).map_err(host_stdout::wrap),
            PortState::Stderr(s) => s.lock().write(data),
            PortState::HostWriter(w) => w.write(data),
            PortState::TcpStream(s) => s.get_mut().write(data),
            #[cfg(feature = "net-tls")]
            PortState::TlsClient(s) => s.write(data),
            #[cfg(feature = "net-tls")]
            PortState::TlsServer(s) => s.write(data),
            _ => Err(std::io::Error::other("port is not writable")),
        }
    }

    /// Flush buffered writes. A no-op (not an error) on ports with nothing
    /// to flush (readers, already-closed-is-caught-above, memory buffers).
    pub fn flush(&self) -> std::io::Result<()> {
        self.require_open()?;
        let mut state = self.state.borrow_mut();
        match &mut *state {
            PortState::File(f) => f.flush(),
            PortState::Stdout(s) => s.lock().flush().map_err(host_stdout::wrap),
            PortState::Stderr(s) => s.lock().flush(),
            PortState::HostWriter(w) => w.flush(),
            PortState::TcpStream(s) => s.get_mut().flush(),
            #[cfg(feature = "net-tls")]
            PortState::TlsClient(s) => s.flush(),
            #[cfg(feature = "net-tls")]
            PortState::TlsServer(s) => s.flush(),
            _ => Ok(()),
        }
    }

    /// Close the port. Idempotent: closing an already-closed port is a
    /// silent no-op, never an error (issue #255's documented contract).
    pub fn close(&self) {
        *self.state.borrow_mut() = PortState::Closed;
    }

    /// Current byte offset, for seekable ports only.
    pub fn position(&self) -> std::io::Result<u64> {
        self.require_open()?;
        if !self.seekable {
            return Err(std::io::Error::other("port does not support position/seek"));
        }
        let mut state = self.state.borrow_mut();
        match &mut *state {
            PortState::File(f) => f.stream_position(),
            PortState::MemoryInput(c) => Ok(c.position()),
            _ => Err(std::io::Error::other("port does not support position/seek")),
        }
    }

    /// Seek to an absolute byte offset from the start, for seekable ports
    /// only. Returns the new position.
    pub fn seek_to(&self, offset: u64) -> std::io::Result<u64> {
        self.require_open()?;
        if !self.seekable {
            return Err(std::io::Error::other("port does not support position/seek"));
        }
        let mut state = self.state.borrow_mut();
        match &mut *state {
            PortState::File(f) => f.seek(SeekFrom::Start(offset)),
            PortState::MemoryInput(c) => {
                c.set_position(offset);
                Ok(offset)
            }
            _ => Err(std::io::Error::other("port does not support position/seek")),
        }
    }

    /// The accumulated bytes of an output byte-array port. Errors for any
    /// other port kind.
    pub fn output_contents(&self) -> std::io::Result<Vec<u8>> {
        match &*self.state.borrow() {
            PortState::MemoryOutput(v) => Ok(v.clone()),
            _ => Err(std::io::Error::other(
                "port is not an output byte-array port",
            )),
        }
    }

    // ── TCP-specific operations (issue #258, epic #253) ───────────────────
    //
    // These methods only make sense for a port that owns a `TcpStream`
    // (`PortState::TcpStream`, or -- issue #365 -- a TLS-wrapped one, whose
    // `.sock` field IS the same underlying `TcpStream`); every other port
    // kind errors. They live on `PortObj` rather than a free function in
    // `builtins_net.rs` for the same reason the byte operations above do:
    // representation access (`std::net::TcpStream`'s methods) stays next to
    // the `PortState` that owns it. Reusing these four methods for TLS
    // states (rather than adding TLS-specific duplicates) is what lets
    // `tcp:shutdown!`/`tcp:set-read-timeout!`/`tcp:set-write-timeout!`/
    // `net:peer-addr`/`net:local-addr` keep working unchanged on a TLS port
    // -- issue #365's "handshake timeout via the underlying socket's
    // read/write timeouts" is exactly `tcp:set-read-timeout!` called before
    // (to bound the handshake) or after (to bound subsequent application
    // data) wrapping.
    fn with_tcp_stream<T>(
        &self,
        op: &str,
        f: impl FnOnce(&TcpStream) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        self.require_open()?;
        match &*self.state.borrow() {
            PortState::TcpStream(s) => f(s.get_ref()),
            #[cfg(feature = "net-tls")]
            PortState::TlsClient(s) => f(&s.sock),
            #[cfg(feature = "net-tls")]
            PortState::TlsServer(s) => f(&s.sock),
            _ => Err(std::io::Error::other(format!(
                "{op}: not a TCP or TLS stream port"
            ))),
        }
    }

    /// The remote address this TCP (or TLS-wrapped TCP) stream is connected
    /// to.
    pub fn tcp_peer_addr(&self) -> std::io::Result<std::net::SocketAddr> {
        self.with_tcp_stream("peer-addr", |s| s.peer_addr())
    }

    /// The local address this TCP (or TLS-wrapped TCP) stream is bound to.
    pub fn tcp_local_addr(&self) -> std::io::Result<std::net::SocketAddr> {
        self.with_tcp_stream("local-addr", |s| s.local_addr())
    }

    /// Shut down the read half, write half, or both, per
    /// [`std::net::Shutdown`]. Does not close the port -- matches the ticket's
    /// "shutdown read/write/both" as an operation distinct from `close!`.
    /// On a TLS port this shuts down the underlying TCP socket directly
    /// (no TLS `close_notify` is sent) -- an abrupt half-close, documented
    /// as such; use `close!` for an orderly TLS shutdown.
    pub fn tcp_shutdown(&self, how: std::net::Shutdown) -> std::io::Result<()> {
        self.with_tcp_stream("shutdown", |s| s.shutdown(how))
    }

    /// Set (or, with `None`, clear) the read timeout.
    pub fn tcp_set_read_timeout(&self, dur: Option<std::time::Duration>) -> std::io::Result<()> {
        self.with_tcp_stream("set-read-timeout", |s| s.set_read_timeout(dur))
    }

    /// Set (or, with `None`, clear) the write timeout.
    pub fn tcp_set_write_timeout(&self, dur: Option<std::time::Duration>) -> std::io::Result<()> {
        self.with_tcp_stream("set-write-timeout", |s| s.set_write_timeout(dur))
    }

    // ── TLS-specific operations (issue #365, epic #253) ───────────────────
    //
    // Diagnostics that only make sense once a TLS handshake has completed:
    // negotiated ALPN protocol and peer certificates. Mirrors the TCP block
    // above's shape. Only compiled with the `net-tls` feature; the Lisp-
    // facing `:CATEGORY :TLS-UNAVAILABLE` error for a feature-off build is
    // produced entirely in `src/evaluator/builtins_tls.rs`, not here.
    #[cfg(feature = "net-tls")]
    fn with_tls_connection<T>(
        &self,
        op: &str,
        client: impl FnOnce(&rustls::ClientConnection) -> T,
        server: impl FnOnce(&rustls::ServerConnection) -> T,
    ) -> std::io::Result<T> {
        self.require_open()?;
        match &*self.state.borrow() {
            PortState::TlsClient(s) => Ok(client(&s.conn)),
            PortState::TlsServer(s) => Ok(server(&s.conn)),
            _ => Err(std::io::Error::other(format!("{op}: not a TLS port"))),
        }
    }

    /// The ALPN protocol negotiated during the handshake, if any (client or
    /// server side alike).
    #[cfg(feature = "net-tls")]
    pub(crate) fn tls_alpn_protocol(&self) -> std::io::Result<Option<Vec<u8>>> {
        self.with_tls_connection(
            "alpn-protocol",
            |c| c.alpn_protocol().map(|p| p.to_vec()),
            |c| c.alpn_protocol().map(|p| p.to_vec()),
        )
    }

    /// The peer's certificate chain (leaf first), as raw DER bytes -- see
    /// issue #365's "peer-certificate diagnostics (DER bytes + a summary
    /// alist)"; `lib/43-tls.lisp` builds the summary alist from this.
    #[cfg(feature = "net-tls")]
    pub(crate) fn tls_peer_certificates(&self) -> std::io::Result<Option<Vec<Vec<u8>>>> {
        self.with_tls_connection(
            "peer-certificates",
            |c| {
                c.peer_certificates()
                    .map(|certs| certs.iter().map(|c| c.as_ref().to_vec()).collect())
            },
            |c| {
                c.peer_certificates()
                    .map(|certs| certs.iter().map(|c| c.as_ref().to_vec()).collect())
            },
        )
    }

    /// The SNI hostname a TLS client offered during the handshake, server
    /// side only (`None` for a client port, or if the client sent none).
    #[cfg(feature = "net-tls")]
    pub(crate) fn tls_sni_hostname(&self) -> std::io::Result<Option<String>> {
        self.require_open()?;
        match &*self.state.borrow() {
            PortState::TlsServer(s) => Ok(s.conn.server_name().map(|s| s.to_string())),
            PortState::TlsClient(_) => Ok(None),
            _ => Err(std::io::Error::other("sni-hostname: not a TLS port")),
        }
    }

    // ── Constructors ────────────────────────────────────────────────────

    /// Wrap a connected [`TcpStream`] as a duplex binary [`LispVal::Port`]
    /// (issue #258, epic #253). Not seekable. `name` is diagnostic only
    /// (typically the peer address). Capability checks
    /// (`NET-CONNECT`/`NET-LISTEN`) happen in `builtins_net.rs` before this
    /// is called, matching every other `PortObj` constructor's split.
    ///
    /// This is deliberately the same `LispVal::Port` representation as every
    /// other port, not a new variant: it is the seam issue #365's TLS layer
    /// wraps without changing the port API (`ports:*` and the TLS wrapper
    /// both take/return this same `Port` shape).
    pub(crate) fn tcp_stream(name: impl Into<String>, stream: TcpStream) -> Shared<PortObj> {
        // Nagle's algorithm holds back a second small write until the first
        // is acknowledged, and the peer delays that acknowledgement (#984).
        // Best effort: a socket that refuses the option still works.
        let _ = stream.set_nodelay(true);
        PortObj::new(
            "tcp-stream",
            name,
            true,
            true,
            false,
            PortState::TcpStream(BufReader::new(stream)),
        )
    }

    /// Take ownership of the underlying [`TcpStream`] out of a connected TCP
    /// port, leaving the original `PortObj` in the `Closed` state (issue
    /// #365, epic #253): a TLS wrap consumes the plaintext port and returns
    /// a brand-new `Port` over the same socket -- the original Lisp `Port`
    /// value that named the plaintext connection stops working (errors like
    /// any other closed port) the instant it is wrapped, rather than
    /// silently continuing to allow plaintext reads/writes alongside the
    /// TLS session on the same fd. Errors (without consuming the state) if
    /// this port is not an open `TcpStream` port.
    ///
    /// Also returns the bytes already read from the socket but not yet by the
    /// program: they belong to the TLS session and must be fed to it first.
    #[cfg(feature = "net-tls")]
    pub(crate) fn take_tcp_stream(&self) -> std::io::Result<(TcpStream, Vec<u8>)> {
        self.require_open()?;
        {
            let state = self.state.borrow();
            if !matches!(&*state, PortState::TcpStream(_)) {
                return Err(std::io::Error::other("not an open TCP stream port"));
            }
        }
        let mut state = self.state.borrow_mut();
        match std::mem::replace(&mut *state, PortState::Closed) {
            PortState::TcpStream(s) => {
                let unread = s.buffer().to_vec();
                Ok((s.into_inner(), unread))
            }
            other => {
                // Restore -- another borrow raced this one between the check
                // above and here. `PortObj`'s `SharedCell` (a `RefCell`) is
                // never accessed from more than one thread concurrently in
                // this codebase's usage, so this arm is unreachable in
                // practice; restoring is still the safe thing to do if it
                // somehow were.
                *state = other;
                Err(std::io::Error::other("not an open TCP stream port"))
            }
        }
    }

    /// Wrap an owned [`TcpStream`] and a completed-or-in-progress
    /// [`rustls::ClientConnection`] as a duplex binary [`LispVal::Port`]
    /// (issue #365, epic #253). Not seekable. `name` is diagnostic only.
    #[cfg(feature = "net-tls")]
    pub(crate) fn tls_client(
        name: impl Into<String>,
        stream: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
    ) -> Shared<PortObj> {
        PortObj::new(
            "tls-client",
            name,
            true,
            true,
            false,
            PortState::TlsClient(Box::new(stream)),
        )
    }

    /// Wrap an owned [`TcpStream`] and a completed-or-in-progress
    /// [`rustls::ServerConnection`] as a duplex binary [`LispVal::Port`]
    /// (issue #365, epic #253). Mirrors [`PortObj::tls_client`].
    #[cfg(feature = "net-tls")]
    pub(crate) fn tls_server(
        name: impl Into<String>,
        stream: rustls::StreamOwned<rustls::ServerConnection, TcpStream>,
    ) -> Shared<PortObj> {
        PortObj::new(
            "tls-server",
            name,
            true,
            true,
            false,
            PortState::TlsServer(Box::new(stream)),
        )
    }

    pub(crate) fn open_input_file(path: &str) -> std::io::Result<Shared<PortObj>> {
        let f = fs::File::open(path)?;
        Ok(PortObj::new(
            "file",
            path,
            true,
            false,
            true,
            PortState::File(f),
        ))
    }

    pub(crate) fn open_output_file(path: &str, append: bool) -> std::io::Result<Shared<PortObj>> {
        let f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .append(append)
            .truncate(!append)
            .open(path)?;
        Ok(PortObj::new(
            "file",
            path,
            false,
            true,
            true,
            PortState::File(f),
        ))
    }

    pub(crate) fn open_memory_input(bytes: Vec<u8>) -> Shared<PortObj> {
        PortObj::new(
            "memory",
            "<memory-input>",
            true,
            false,
            true,
            PortState::MemoryInput(std::io::Cursor::new(bytes)),
        )
    }

    pub(crate) fn open_memory_output() -> Shared<PortObj> {
        PortObj::new(
            "memory",
            "<memory-output>",
            false,
            true,
            false,
            PortState::MemoryOutput(Vec::new()),
        )
    }

    pub(crate) fn stdin_port() -> Shared<PortObj> {
        PortObj::new(
            "stdin",
            "<stdin>",
            true,
            false,
            false,
            PortState::Stdin(std::io::stdin()),
        )
    }

    pub(crate) fn stdout_port() -> Shared<PortObj> {
        PortObj::new(
            "stdout",
            "<stdout>",
            false,
            true,
            false,
            PortState::Stdout(std::io::stdout()),
        )
    }

    pub(crate) fn stderr_port() -> Shared<PortObj> {
        PortObj::new(
            "stderr",
            "<stderr>",
            false,
            true,
            false,
            PortState::Stderr(std::io::stderr()),
        )
    }
}

// ---------------------------------------------------------------------------
// Network resources (issue #258, epic #253): listeners and datagram sockets.
// ---------------------------------------------------------------------------

/// Backing storage for a [`NetHandleObj`]. Never exposed to Lisp directly,
/// mirroring [`PortState`].
enum NetHandleState {
    /// Closed (explicitly, via `NET-HANDLE-CLOSE*`). Every operation except
    /// close/open-p errors on this state -- same documented contract as
    /// [`PortObj::close`].
    Closed,
    TcpListener(TcpListener),
    UdpSocket(UdpSocket),
}

impl fmt::Debug for NetHandleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tag = match self {
            NetHandleState::Closed => "Closed",
            NetHandleState::TcpListener(_) => "TcpListener",
            NetHandleState::UdpSocket(_) => "UdpSocket",
        };
        write!(f, "{tag}")
    }
}

/// The payload of a [`LispVal::NetHandle`] (issue #258, epic #253): a TCP
/// listener or a UDP socket. Unlike a connected TCP stream (a
/// [`LispVal::Port`]), neither of these is a byte stream -- a listener
/// yields new connections via `accept`, a UDP socket sends/receives whole
/// datagrams -- so they get their own opaque representation instead of
/// reusing `PortState`, following the same "representation access is Rust,
/// policy is Lisp" split as [`PortObj`].
///
/// **Deterministic ownership.** Same documented contract as `PortObj`:
/// explicit close (`(tcp:close-listener! l)` / `(udp:close! s)`) is the
/// primary cleanup path; Rust's ordinary `Drop` (`TcpListener`/`UdpSocket`
/// close their fd automatically once the last [`Shared`] reference is
/// dropped) is a last-resort safety net, not the primary path.
///
/// **Capabilities.** Like `PortObj`, this performs no capability checks
/// itself; `src/evaluator/builtins_net.rs` checks `NET-LISTEN` before ever
/// constructing one, plus consults the host policy hook
/// ([`environment::Environment::set_net_policy`]) so a granted capability
/// can be scoped to specific hosts/ports.
#[derive(Debug)]
pub struct NetHandleObj {
    /// Diagnostic resource kind: `"tcp-listener"` or `"udp-socket"`.
    pub kind: &'static str,
    /// Diagnostic name, e.g. the bound local address. Not necessarily
    /// unique; used only for `print`/error messages.
    pub name: String,
    state: SharedCell<NetHandleState>,
}

impl NetHandleObj {
    fn new(kind: &'static str, name: impl Into<String>, state: NetHandleState) -> Shared<Self> {
        Shared::new(NetHandleObj {
            kind,
            name: name.into(),
            state: SharedCell::new(state),
        })
    }

    pub(crate) fn tcp_listener(name: impl Into<String>, listener: TcpListener) -> Shared<Self> {
        NetHandleObj::new("tcp-listener", name, NetHandleState::TcpListener(listener))
    }

    pub(crate) fn udp_socket(name: impl Into<String>, socket: UdpSocket) -> Shared<Self> {
        NetHandleObj::new("udp-socket", name, NetHandleState::UdpSocket(socket))
    }

    /// True unless the handle has been closed.
    pub fn is_open(&self) -> bool {
        !matches!(*self.state.borrow(), NetHandleState::Closed)
    }

    fn require_open(&self) -> std::io::Result<()> {
        if self.is_open() {
            Ok(())
        } else {
            Err(std::io::Error::other("network handle is closed"))
        }
    }

    /// Close the handle. Idempotent: closing an already-closed handle is a
    /// silent no-op, never an error (matches `PortObj::close`'s contract).
    pub fn close(&self) {
        *self.state.borrow_mut() = NetHandleState::Closed;
    }

    /// The address this handle is bound to.
    pub fn local_addr(&self) -> std::io::Result<std::net::SocketAddr> {
        self.require_open()?;
        match &*self.state.borrow() {
            NetHandleState::TcpListener(l) => l.local_addr(),
            NetHandleState::UdpSocket(s) => s.local_addr(),
            NetHandleState::Closed => unreachable!("checked by require_open"),
        }
    }

    /// Accept one incoming TCP connection, returning the new stream (wrapped
    /// as an ordinary [`LispVal::Port`] by the caller) and the peer address.
    /// Errors (not panics) if this handle is a UDP socket.
    pub fn tcp_accept(&self) -> std::io::Result<(TcpStream, std::net::SocketAddr)> {
        self.require_open()?;
        match &*self.state.borrow() {
            NetHandleState::TcpListener(l) => l.accept(),
            _ => Err(std::io::Error::other("not a TCP listener")),
        }
    }

    /// Run `f` with the underlying `UdpSocket`. Errors if this handle is a
    /// TCP listener. Centralizes the open-check + variant-match every UDP
    /// operation in `builtins_net.rs` needs.
    pub fn with_udp_socket<T>(
        &self,
        f: impl FnOnce(&UdpSocket) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        self.require_open()?;
        match &*self.state.borrow() {
            NetHandleState::UdpSocket(s) => f(s),
            _ => Err(std::io::Error::other("not a UDP socket")),
        }
    }
}

// ---------------------------------------------------------------------------
// OS integration (issue #260, epic #253): spawned child processes and
// signal delivery.
// ---------------------------------------------------------------------------

/// Backing storage for a [`ChildObj`]. Never exposed to Lisp directly,
/// mirroring [`PortState`]/[`NetHandleState`].
enum ChildState {
    /// The child has not yet been reaped: `wait!`/`try-wait` may still block
    /// or poll it, and `kill!`/`terminate!` may still signal it.
    Running(std::process::Child),
    /// The child has exited and been reaped (by `wait!`/`try-wait!`
    /// observing exit, or the Drop backstop's best-effort non-blocking
    /// reap); its exit status is cached here. Every operation except
    /// `open-p`/re-reading the cached status is a documented no-op/error on
    /// this state, mirroring `PortObj::close`'s "double-close is a no-op"
    /// contract.
    Reaped(ChildExitStatus),
}

impl fmt::Debug for ChildState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tag = match self {
            ChildState::Running(_) => "Running",
            ChildState::Reaped(_) => "Reaped",
        };
        write!(f, "{tag}")
    }
}

/// A child process's exit status, normalized off `std::process::ExitStatus`
/// into plain typed data (`src/evaluator/builtins_os.rs` turns this into a
/// structured alist) instead of exposing the platform `ExitStatus` type.
#[derive(Debug, Clone, Copy)]
pub struct ChildExitStatus {
    /// The process's exit code, if it exited normally (as opposed to being
    /// terminated by a signal).
    pub code: Option<i32>,
    /// The signal number that terminated the process, if any (Unix only;
    /// via `std::os::unix::process::ExitStatusExt`).
    pub signal: Option<i32>,
    /// True iff the process exited with status 0.
    pub success: bool,
}

impl From<std::process::ExitStatus> for ChildExitStatus {
    #[cfg(unix)]
    fn from(status: std::process::ExitStatus) -> Self {
        use std::os::unix::process::ExitStatusExt;
        ChildExitStatus {
            code: status.code(),
            signal: status.signal(),
            success: status.success(),
        }
    }

    // Signal termination is a POSIX concept; on a non-Unix target there is
    // no such thing to report (issue #260 is explicitly scoped to
    // Linux/POSIX, but this keeps the dependency-light core compilable
    // elsewhere rather than hard-breaking the build).
    #[cfg(not(unix))]
    fn from(status: std::process::ExitStatus) -> Self {
        ChildExitStatus {
            code: status.code(),
            signal: None,
            success: status.success(),
        }
    }
}

/// The payload of a [`LispVal::OsChild`] (issue #260, epic #253): a spawned
/// `std::process::Child`. Like [`NetHandleObj`], not a byte stream itself --
/// its stdio pipes (when requested) are separate [`LispVal::Port`]s wrapping
/// `ChildStdin`/`ChildStdout`/`ChildStderr` via [`LispVal::wrap_writer`]/
/// [`LispVal::wrap_reader`] -- so it gets its own opaque representation.
///
/// **Deterministic ownership.** Explicit `wait!`/`try-wait!` (which reap the
/// process) or `kill!`/`terminate!` (which signal it; the caller must still
/// `wait!` to reap it, exactly like POSIX) are the primary cleanup path.
/// **Drop backstop**: when the last reference goes away, a best-effort
/// non-blocking `try_wait` reaps the child if it has *already* exited
/// (avoiding a zombie); a still-running child is deliberately left running
/// rather than killed -- matching common daemon-spawning idioms and
/// documented here and in `lib/41-os.lisp`, not a silent surprise kill.
///
/// **Capabilities.** Like `PortObj`/`NetHandleObj`, this performs no
/// capability checks itself; `src/evaluator/builtins_os.rs` checks
/// `OS-PROCESS` before ever constructing one (plus consults the host policy
/// hook, [`environment::Environment::set_os_policy`]), and `OS-SIGNAL`
/// before signaling any PID not held as an owned handle. Continued use of an
/// already-spawned child (`wait!`/`try-wait!`/`kill!`/`terminate!`) performs
/// no further capability check -- the epic's "a successfully returned handle
/// is authority to continue" rule.
#[derive(Debug)]
pub struct ChildObj {
    /// Diagnostic name: the program path as spawned. Not necessarily unique;
    /// used only for `print`/error messages.
    pub name: String,
    /// The child's OS PID, captured at spawn time and retained even after
    /// the child is reaped (unlike a live-only `Child::id()` read) so
    /// diagnostics/logging can always report it.
    pub pid: u32,
    state: SharedCell<ChildState>,
}

impl ChildObj {
    pub(crate) fn new(name: impl Into<String>, child: std::process::Child) -> Shared<Self> {
        let pid = child.id();
        Shared::new(ChildObj {
            name: name.into(),
            pid,
            state: SharedCell::new(ChildState::Running(child)),
        })
    }

    /// True unless the child has been reaped (`wait!`/`try-wait!` observed
    /// its exit, or the Drop backstop did).
    pub fn is_open(&self) -> bool {
        matches!(&*self.state.borrow(), ChildState::Running(_))
    }

    /// Block until the child exits, then reap and cache its status.
    /// Idempotent: calling this again after the child is already reaped
    /// returns the cached status instead of erroring.
    pub fn wait(&self) -> std::io::Result<ChildExitStatus> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            ChildState::Running(c) => {
                let status: ChildExitStatus = c.wait()?.into();
                *state = ChildState::Reaped(status);
                Ok(status)
            }
            ChildState::Reaped(status) => Ok(*status),
        }
    }

    /// Non-blocking poll: `Ok(None)` if still running, `Ok(Some(status))`
    /// (reaping it) if it has exited. Idempotent like [`ChildObj::wait`].
    pub fn try_wait(&self) -> std::io::Result<Option<ChildExitStatus>> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            ChildState::Running(c) => match c.try_wait()? {
                Some(exit) => {
                    let status: ChildExitStatus = exit.into();
                    *state = ChildState::Reaped(status);
                    Ok(Some(status))
                }
                None => Ok(None),
            },
            ChildState::Reaped(status) => Ok(Some(*status)),
        }
    }

    /// Send `SIGKILL` (hard kill) via `std::process::Child::kill`, the one
    /// signal std exposes without FFI. Errors with `:CLOSED` (via the
    /// caller) if already reaped. Does not reap -- call `wait!`/`try-wait!`
    /// afterward, exactly like POSIX `kill` + `waitpid`.
    pub fn kill(&self) -> std::io::Result<()> {
        match &mut *self.state.borrow_mut() {
            ChildState::Running(c) => c.kill(),
            ChildState::Reaped(_) => Err(std::io::Error::other("process is closed")),
        }
    }

    /// Send `SIGTERM` (graceful termination) via [`send_signal`]. See
    /// [`ChildObj::kill`] for the reaping contract.
    pub fn terminate(&self) -> std::io::Result<()> {
        match &*self.state.borrow() {
            ChildState::Running(_) => send_signal(self.pid as i32, SIGTERM),
            ChildState::Reaped(_) => Err(std::io::Error::other("process is closed")),
        }
    }
}

impl Drop for ChildObj {
    /// Drop backstop (issue #260's "deterministic close + Drop backstop"):
    /// best-effort, non-blocking reap of an already-exited child so it does
    /// not linger as a zombie just because the Lisp handle was garbage
    /// collected/dropped without an explicit `wait!`/`try-wait!`. A child
    /// that is *still running* when the last reference drops is
    /// deliberately left running, not killed -- see the struct doc comment.
    fn drop(&mut self) {
        if let ChildState::Running(c) = &mut *self.state.borrow_mut() {
            let _ = c.try_wait();
        }
    }
}

/// `kill(2)`'s well-known signal numbers on Linux/most POSIX systems,
/// exposed as typed names (issue #260's "typed signal names/numbers")
/// instead of Lisp code ever needing to know raw numbers.
pub const SIGHUP: i32 = 1;
pub const SIGINT: i32 = 2;
pub const SIGQUIT: i32 = 3;
pub const SIGKILL: i32 = 9;
pub const SIGPIPE: i32 = 13;
pub const SIGALRM: i32 = 14;
pub const SIGTERM: i32 = 15;
pub const SIGCHLD: i32 = 17;
pub const SIGCONT: i32 = 18;
pub const SIGSTOP: i32 = 19;
pub const SIGUSR1: i32 = 10;
pub const SIGUSR2: i32 = 12;

/// Look up a typed signal name (case-insensitive, with or without the
/// leading "SIG") against the fixed table above. `None` for anything not in
/// the table -- this interface deliberately does not accept raw signal
/// numbers from Lisp (issue #253's "no raw syscall numbers" ruling extends
/// to signal numbers: every signal Lisp can send has a name).
pub fn signal_by_name(name: &str) -> Option<i32> {
    let upper = name
        .trim_start_matches(':')
        .trim_start_matches("SIG")
        .to_ascii_uppercase();
    Some(match upper.as_str() {
        "HUP" => SIGHUP,
        "INT" => SIGINT,
        "QUIT" => SIGQUIT,
        "KILL" => SIGKILL,
        "PIPE" => SIGPIPE,
        "ALRM" => SIGALRM,
        "TERM" => SIGTERM,
        "CHLD" => SIGCHLD,
        "CONT" => SIGCONT,
        "STOP" => SIGSTOP,
        "USR1" => SIGUSR1,
        "USR2" => SIGUSR2,
        _ => return None,
    })
}

// `kill(2)` is a named, fixed, POSIX libc function -- not the "raw syscall
// numbers" issue #253/#260 rule out (that ruling targets an unrestricted
// `(syscall number ...)` Lisp primitive; this is one hard-coded, typed,
// internal Rust helper, the same technique `std::process::Child::kill`
// itself uses internally on Unix). No new crate dependency: `libc` is
// already dynamically linked into every Rust binary on Linux, this just
// declares one of its well-known symbols. Lisp never sees a raw signal
// number or a general FFI primitive -- only [`signal_by_name`]'s fixed
// table and the typed `OS-PROCESS-TERMINATE*`/`OS-SIGNAL*` kernel
// primitives (`src/evaluator/builtins_os.rs`).
#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

/// Send POSIX signal `sig` to `pid` via `kill(2)`. See the `unsafe extern`
/// block above for why this is in scope for issue #260 despite "no raw
/// syscalls"/"no arbitrary FFI". Not available on a non-Unix target (issue
/// #260 is explicitly scoped to Linux/POSIX); kept `#[cfg(not(unix))]`-safe
/// so the dependency-light core stays compilable elsewhere rather than
/// hard-breaking the build.
#[cfg(unix)]
pub(crate) fn send_signal(pid: i32, sig: i32) -> std::io::Result<()> {
    // SAFETY: `kill(2)` takes two plain integers and returns a plain
    // integer; no pointers cross the FFI boundary, so there is no aliasing/
    // provenance/lifetime concern. `-1` signals failure with `errno` set,
    // which `std::io::Error::last_os_error()` reads immediately afterward
    // (nothing else on this thread touches `errno` in between).
    let rc = unsafe { kill(pid, sig) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
pub(crate) fn send_signal(_pid: i32, _sig: i32) -> std::io::Result<()> {
    Err(std::io::Error::other(
        "signal delivery is not supported on this platform",
    ))
}

/// An OS operation subject to the host policy hook (issue #260, epic #253):
/// [`environment::Environment::set_os_policy`]. Mirrors [`NetOperation`]'s
/// role for networking.
#[derive(Debug, Clone)]
pub enum OsOperation<'a> {
    /// Spawning a child process (`OS-SPAWN*`).
    Spawn {
        program: &'a str,
        args: &'a [String],
        cwd: Option<&'a str>,
    },
    /// Sending a signal to a PID not held as an owned child handle
    /// (`OS-SIGNAL*`).
    Signal { pid: i64, signal: i32 },
}

/// Largest size a program may ask a builtin to produce in one call: the
/// ceiling of `array` and `typed-array`.
pub(crate) const MAX_REQUESTED_SIZE: usize = 16 * 1024 * 1024;

/// A zeroed read buffer of `n` bytes, or an error when the allocator refuses.
///
/// `vec![0; n]` ends the process when it cannot allocate, and programs choose
/// `n` (#801). The pages are zeroed by the operating system on first use, so
/// a large `n` costs only what the read fills.
pub(crate) fn zeroed_buffer(n: usize) -> std::io::Result<Vec<u8>> {
    let refused = || {
        std::io::Error::new(
            std::io::ErrorKind::OutOfMemory,
            format!("cannot allocate a buffer of {n} bytes"),
        )
    };
    if n == 0 {
        return Ok(Vec::new());
    }
    let layout = std::alloc::Layout::array::<u8>(n).map_err(|_| refused())?;
    // SAFETY: `layout` is not zero-sized. A non-null result is a block of `n`
    // initialized bytes from the global allocator with exactly the layout
    // `Vec<u8>` uses for capacity `n`.
    unsafe {
        let ptr = std::alloc::alloc_zeroed(layout);
        if ptr.is_null() {
            return Err(refused());
        }
        Ok(Vec::from_raw_parts(ptr, n, n))
    }
}

/// A host-installed policy callback consulted by `builtins_os.rs` before
/// spawning or signaling, in addition to (not instead of) the
/// `OS-PROCESS`/`OS-SIGNAL` capability checks. See
/// [`environment::Environment::set_os_policy`].
pub(crate) type OsPolicyFn = dyn Fn(&OsOperation) -> bool;

/// A network operation subject to the host policy hook (issue #258, epic
/// #253): [`environment::Environment::set_net_policy`]. Coarser than the
/// three capabilities (`NET-DNS`/`NET-CONNECT`/`NET-LISTEN`) it complements
/// -- UDP `send-to`/`connect` are policy-checked as `Connect`, UDP `bind` as
/// `Listen` -- since the policy question ("is this host/port allowed") is
/// the same shape for TCP and UDP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetOperation {
    /// Explicit hostname resolution (`NET-RESOLVE*`).
    Resolve,
    /// Outbound connection: `TCP-CONNECT*`, `UDP-CONNECT*`, `UDP-SEND-TO*`.
    Connect,
    /// Binding/listening for inbound traffic: `TCP-LISTEN*`, `UDP-BIND*`.
    Listen,
}

/// A host-installed policy callback consulted by `builtins_net.rs` before
/// resolving/connecting/binding, in addition to (not instead of) the
/// coarse-grained capability check. Lets an embedder scope a granted
/// capability to specific hosts/ports -- e.g. an HTTP-client grant that
/// should not become unrestricted SSRF authority. See
/// [`environment::Environment::set_net_policy`].
pub(crate) type NetPolicyFn = dyn Fn(NetOperation, &str, u16) -> bool;

impl LispVal {
    /// Wrap a host `Read` stream as an input [`LispVal::Port`], for
    /// embedders that want to hand Lisp code a byte source (a pipe, a
    /// decompressor, a network stream, ...) without exposing a raw file
    /// descriptor (issue #255's embedding requirement). The resulting port
    /// is not seekable; `kind`/`name` are diagnostic only.
    pub fn wrap_reader(
        name: impl Into<String>,
        kind: &'static str,
        reader: Box<dyn Read>,
    ) -> LispVal {
        LispVal::Port(PortObj::new(
            kind,
            name,
            true,
            false,
            false,
            PortState::HostReader(reader),
        ))
    }

    /// Wrap a host `Write` sink as an output [`LispVal::Port`]. See
    /// [`LispVal::wrap_reader`].
    pub fn wrap_writer(
        name: impl Into<String>,
        kind: &'static str,
        writer: Box<dyn Write>,
    ) -> LispVal {
        LispVal::Port(PortObj::new(
            kind,
            name,
            false,
            true,
            false,
            PortState::HostWriter(writer),
        ))
    }
}

/// One message on a [`LispVal::Channel`]: the printed text of a value.
#[cfg(feature = "concurrency")]
#[derive(Debug, Clone)]
pub struct ChannelMessage {
    /// The value, as the printer writes it.
    pub text: String,
    /// In a spawned child's result: the budget that paid for the child, and the
    /// units the child did not use (docs/fuel.md F7).
    pub(crate) refund: Option<(u64, u64)>,
}

#[cfg(feature = "concurrency")]
impl From<String> for ChannelMessage {
    fn from(text: String) -> Self {
        ChannelMessage { text, refund: None }
    }
}

/// The payload of a [`LispVal::Channel`] (only present under the `concurrency` feature).
///
/// A channel allows single-producer / single-consumer message passing between
/// two Lisp evaluation contexts.  Values are serialised via the printer on the
/// send side and deserialised via the reader on the receive side, avoiding the
/// requirement for [`LispVal`] to be `Send`.
///
/// The receiver is wrapped in a [`std::sync::Mutex`] so that the whole
/// `ChannelObj` can be placed behind an [`std::sync::Arc`] and cloned cheaply
/// (the Mutex guards exclusive access to `recv`).
#[cfg(feature = "concurrency")]
#[derive(Debug)]
pub struct ChannelObj {
    /// The sending half of the underlying `mpsc` channel.
    /// `Sender` is `Clone + Send`, so this can be duplicated freely.
    pub sender: std::sync::mpsc::Sender<ChannelMessage>,
    /// The receiving half.  `mpsc::Receiver` is neither `Clone` nor `Sync`,
    /// so we wrap it in a `Mutex` to allow the `ChannelObj` to live behind `Arc`.
    pub receiver: std::sync::Mutex<std::sync::mpsc::Receiver<ChannelMessage>>,
}

/// Field storage of a [`StructObj`]: up to four fields live inline in the
/// record's own allocation, so a record of four or fewer fields is one heap
/// block (the `Shared` box), not three.
pub type StructFields = smallvec::SmallVec<[LispVal; 4]>;

// Every `LispVal` is a tag plus one word: payloads wider than a pointer live
// behind one (`Shared<String>`, `Shared<ConsCell>`, boxed trait objects).
// Slots, arrays, hash entries and cons cells all scale with this size.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<LispVal>() == 16);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Option<LispVal>>() == 16);

/// The two children of a [`LispVal::Cons`], stored together in one
/// allocation.
#[derive(Debug)]
pub struct ConsCell {
    /// The first element.
    pub car: LispVal,
    /// The rest.
    pub cdr: LispVal,
    /// The structural hash of `(car . cdr)`, filled in the first time the
    /// cell is hashed and read back afterwards (#1092); 0 until then. Cons
    /// cells are immutable, so it cannot go stale. Private so that every
    /// cell starts out empty. The field costs 8 bytes per cell.
    hash: AtomicU64,
}

impl Clone for ConsCell {
    fn clone(&self) -> Self {
        ConsCell {
            car: self.car.clone(),
            cdr: self.cdr.clone(),
            // A clone is often made to be edited, so it starts unhashed.
            hash: AtomicU64::new(0),
        }
    }
}

/// Two cells are equal when their children are; whether either has been
/// hashed yet makes no difference.
impl PartialEq for ConsCell {
    fn eq(&self, other: &Self) -> bool {
        self.car == other.car && self.cdr == other.cdr
    }
}

impl ConsCell {
    /// The structural hash of this cell, computed for every cell below it
    /// that lacks one. A worklist stands in for recursion, so a long or deep
    /// list costs no native stack, and a shared subtree is hashed once.
    ///
    /// SipHash, because the value stands for the whole structure inside a
    /// hash table's own hasher: two keys with the same word here collide
    /// there too, so finding such a pair by inverting the mixing step must
    /// not be possible. (Atoms are still fed to the hasher without a type
    /// tag, as before.) The keys are fixed, so that the hash of a list of
    /// numbers or strings does not vary between runs.
    fn structural_hash(&self) -> u64 {
        let cached = self.hash.load(Relaxed);
        if cached != 0 {
            return cached;
        }
        let mut pending: smallvec::SmallVec<[&ConsCell; 8]> = smallvec::smallvec![self];
        while let Some(&cell) = pending.last() {
            if cell.hash.load(Relaxed) != 0 {
                pending.pop();
                continue;
            }
            let before = pending.len();
            for child in [&cell.car, &cell.cdr] {
                if let LispVal::Cons(c) = child
                    && c.hash.load(Relaxed) == 0
                {
                    pending.push(c);
                }
            }
            if pending.len() == before {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                cell.car.hash(&mut hasher);
                cell.cdr.hash(&mut hasher);
                cell.hash.store(hasher.finish().max(1), Relaxed);
                pending.pop();
            }
        }
        self.hash.load(Relaxed)
    }
}

/// The payload of a [`LispVal::Struct`].
///
/// One allocation per record of up to four fields: the brand name is a
/// shared string (cloning it is a reference-count bump; constructors reuse
/// one per type) and the fields are stored inline ([`StructFields`]).
#[derive(Debug, Clone)]
pub struct StructObj {
    /// Uppercased typed struct name, e.g. `POINT`.
    pub type_name: Shared<str>,
    /// Field values in declaration order.
    pub fields: StructFields,
}

impl StructObj {
    /// A record value of type `type_name` with `fields` in declaration order.
    pub fn new(
        type_name: impl Into<Shared<str>>,
        fields: impl IntoIterator<Item = LispVal>,
    ) -> Self {
        StructObj {
            type_name: type_name.into(),
            fields: fields.into_iter().collect(),
        }
    }
}

/// Element type tag for a [`LispVal::TypedArray`] / `jit::Value::TypedArray`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ElemTy {
    Int64,
    Float64,
    /// Packed IEEE `f32` elements, two per storage word (issue #425): the
    /// element bytes are a plain `[f32]`, so a host can hand the buffer to
    /// an `f32` consumer (a GPU upload, `glam`) without a copy.
    Float32,
    /// An integer of a declared width (issue #821): ONE 64-bit word per
    /// element holding the payload of [`LispVal::as_sized`] (the value,
    /// sign- or zero-extended to 64 bits; for `u64` its bits) — the layout
    /// of `int64`, so no new array operation is needed.
    Sized(crate::sized::IntTy),
}

impl fmt::Display for ElemTy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElemTy::Int64 => write!(f, "int64"),
            ElemTy::Float64 => write!(f, "float64"),
            ElemTy::Float32 => write!(f, "float32"),
            ElemTy::Sized(t) => write!(f, "{}", t.suffix()),
        }
    }
}

impl ElemTy {
    /// The element type that TYPED-ARRAY calls NAME (upper case).
    pub(crate) fn from_name(name: &str) -> Option<ElemTy> {
        match name {
            "INT64" | "S64" => Some(ElemTy::Int64),
            "FLOAT64" => Some(ElemTy::Float64),
            "FLOAT32" => Some(ElemTy::Float32),
            // Integers of a declared width (issue #821): one 64-bit word per
            // element, the payload of `LispVal::as_sized`.
            other => crate::sized::IntTy::ALL
                .into_iter()
                .find(|t| t.name() == other)
                .map(ElemTy::Sized),
        }
    }

    /// Storage words (header included) for an `n`-element array: `1 + n`
    /// for the one-word element types, `1 + ceil(n / 2)` for packed `f32`.
    pub fn storage_words(self, n: usize) -> usize {
        match self {
            ElemTy::Int64 | ElemTy::Float64 | ElemTy::Sized(_) => n + 1,
            ElemTy::Float32 => n.div_ceil(2) + 1,
        }
    }
}

/// The payload of a [`LispVal::TypedArray`]: a header-prefixed buffer of raw
/// `u64` words, `[len, …elements…]` — identical to the typed JIT's call-arena
/// array buffers (`jit::runtime::Ctx::alloc_buffer`) — with a declared
/// element type. Because the layout already matches, a typed function whose
/// parameter's array element type agrees with `elem` can take a raw pointer
/// into `data` directly rather than copying element-by-element (see
/// `jit::Value::TypedArray` and `jit::types::Value::to_word`).
#[derive(Debug, Clone, PartialEq)]
pub struct TypedArrayObj {
    pub elem: ElemTy,
    /// `data[0]` is the element count. For `Int64`/`Float64`, `data[1..]`
    /// are the elements, one `u64` word each (an `i64` reinterpreted as
    /// bits, or `f64::to_bits`). For `Sized(t)`, likewise one word each,
    /// holding the payload of [`LispVal::as_sized`] (issue #821). For
    /// `Float32` the bytes after the header are a packed `[f32; len]`
    /// (native endianness, element `i` at byte offset `8 + 4*i`), padded
    /// to a whole word.
    pub data: SharedCell<Vec<u64>>,
}

impl TypedArrayObj {
    /// Allocate a new zero-initialized typed array of `n` elements.
    pub fn new(elem: ElemTy, n: usize) -> Self {
        let mut data = vec![0u64; elem.storage_words(n)];
        data[0] = n as u64;
        TypedArrayObj {
            elem,
            data: SharedCell::new(data),
        }
    }

    /// A `float32` typed array holding a copy of `xs`.
    pub fn from_f32_slice(xs: &[f32]) -> Self {
        let a = TypedArrayObj::new(ElemTy::Float32, xs.len());
        a.with_f32_slice_mut(|dst| dst.copy_from_slice(xs));
        a
    }

    /// Number of elements (the header word), not counting the header itself.
    pub fn len(&self) -> usize {
        self.data.borrow()[0] as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Borrow a `float32` array's elements as `&[f32]` — no copy. `None`
    /// for any other element type.
    pub fn with_f32_slice<R>(&self, f: impl FnOnce(&[f32]) -> R) -> Option<R> {
        if self.elem != ElemTy::Float32 {
            return None;
        }
        let data = self.data.borrow();
        let len = data[0] as usize;
        debug_assert!(data.len() >= ElemTy::Float32.storage_words(len));
        // SAFETY: the buffer holds `1 + ceil(len/2)` words (`new`), so the
        // `4*len` bytes after the header are in bounds; `u64` alignment
        // exceeds `f32`'s; every bit pattern is a valid `f32`.
        let xs = unsafe { std::slice::from_raw_parts(data.as_ptr().add(1) as *const f32, len) };
        Some(f(xs))
    }

    /// Borrow a `float32` array's elements as `&mut [f32]` — no copy; writes
    /// land in the Lisp-visible array. `None` for any other element type.
    pub fn with_f32_slice_mut<R>(&self, f: impl FnOnce(&mut [f32]) -> R) -> Option<R> {
        if self.elem != ElemTy::Float32 {
            return None;
        }
        let mut data = self.data.borrow_mut();
        let len = data[0] as usize;
        debug_assert!(data.len() >= ElemTy::Float32.storage_words(len));
        // SAFETY: as `with_f32_slice`; the borrow is exclusive.
        let xs =
            unsafe { std::slice::from_raw_parts_mut(data.as_mut_ptr().add(1) as *mut f32, len) };
        Some(f(xs))
    }

    /// Read element `idx`, boxed as a `LispVal` per `self.elem`. `None` if
    /// `idx` is out of bounds.
    pub fn get(&self, idx: usize) -> Option<LispVal> {
        if self.elem == ElemTy::Float32 {
            return self
                .with_f32_slice(|xs| xs.get(idx).map(|x| LispVal::Float32(*x)))
                .flatten();
        }
        let data = self.data.borrow();
        let len = data[0] as usize;
        if idx >= len {
            return None;
        }
        let w = data[idx + 1];
        Some(match self.elem {
            ElemTy::Int64 => LispVal::Number(w as i64),
            ElemTy::Float64 => LispVal::Float(f64::from_bits(w)),
            // The word is the payload of `as_sized`, so the sized value of
            // exactly the element type comes back (issue #821).
            ElemTy::Sized(t) => LispVal::sized(t, w as i64),
            ElemTy::Float32 => unreachable!("handled above"),
        })
    }

    /// Store `val` at `idx`, converting per `self.elem`. Returns `Err` if
    /// `idx` is out of bounds or `val` is not the right scalar type.
    ///
    /// A `float32` array stores what `(float32 val)` would produce: a
    /// `float32` exactly, a `float64` or an integer rounded to the nearest
    /// `f32`. A `float64` array widens a `float32` exactly. A sized array
    /// (issue #821) stores a sized value of exactly its element type, or a
    /// plain integer that fits (stored as that type; one that does not fit
    /// is the range error); any other value is the type error. The
    /// reverse holds too: a sized value stored in an `int64` or `float64`
    /// array is a type error (it matches no arm below).
    pub fn set(&self, idx: usize, val: &LispVal) -> Result<(), String> {
        let len = self.len();
        let check = |len: usize| {
            if idx >= len {
                Err(format!(
                    "typed array: index {idx} out of bounds (length {len})"
                ))
            } else {
                Ok(())
            }
        };
        if self.elem == ElemTy::Float32 {
            let x = match val {
                LispVal::Float32(f) => *f,
                LispVal::Float(f) => *f as f32,
                LispVal::Number(n) => *n as f32,
                _ => return Err(self.store_error(val)),
            };
            check(len)?;
            self.with_f32_slice_mut(|xs| xs[idx] = x);
            return Ok(());
        }
        let word = match (self.elem, val) {
            (ElemTy::Int64, LispVal::Number(n)) => *n as u64,
            (ElemTy::Float64, LispVal::Float(f)) => f.to_bits(),
            (ElemTy::Float64, LispVal::Float32(f)) => f64::from(*f).to_bits(),
            (ElemTy::Float64, LispVal::Number(n)) => (*n as f64).to_bits(),
            // A sized value of exactly the element type stores its payload;
            // a plain integer that fits is stored as that type (issue #821).
            (ElemTy::Sized(t), _) => match val.as_sized() {
                Some((got, payload)) if got == t => payload as u64,
                _ => match val {
                    LispVal::Number(n) => {
                        let v = i128::from(*n);
                        if !t.contains(v) {
                            return Err(format!(
                                "typed array of {}: {n}{}{} ({}..={})",
                                self.elem,
                                crate::sized::OUT_OF_RANGE,
                                t.name(),
                                t.min(),
                                t.max()
                            ));
                        }
                        t.wrap(v).as_sized().map_or(0, |(_, p)| p as u64)
                    }
                    _ => return Err(self.store_error(val)),
                },
            },
            _ => return Err(self.store_error(val)),
        };
        check(len)?;
        self.data.borrow_mut()[idx + 1] = word;
        Ok(())
    }

    fn store_error(&self, val: &LispVal) -> String {
        format!(
            "typed array of {}: cannot store {}",
            self.elem,
            crate::printer::print(val)
        )
    }
}

impl LispVal {
    /// A new cons cell `(car . cdr)`.
    #[inline]
    pub fn cons(car: LispVal, cdr: LispVal) -> Self {
        let hash = AtomicU64::new(0);
        LispVal::Cons(Shared::new(ConsCell { car, cdr, hash }))
    }

    /// The cell of a cons, or `None` for any other value.
    #[inline]
    pub fn as_cons(&self) -> Option<&ConsCell> {
        match self {
            LispVal::Cons(c) => Some(c),
            _ => None,
        }
    }

    /// A string value (see [`LispVal::String`]).
    #[inline]
    pub fn string(s: impl Into<String>) -> Self {
        LispVal::String(Shared::new(lispstr::LispStr::from(s.into())))
    }

    /// Wrap a host value implementing [`LispValExtension`] into a `LispVal`.
    pub fn ext<T: LispValExtension + 'static>(v: T) -> Self {
        LispVal::Extension(Shared::new(Box::new(v)))
    }
}

impl fmt::Debug for LispVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LispVal::Symbol(s) => write!(f, "Symbol({:?})", s.borrow().name),
            LispVal::Number(n) => write!(f, "Number({n})"),
            LispVal::Char(b) => write!(f, "Char({b})"),
            LispVal::Float(v) => write!(f, "Float({v})"),
            LispVal::Float32(v) => write!(f, "Float32({v})"),
            LispVal::Sized(v) => write!(f, "Sized({:?}, {})", v.ty(), v.value()),
            LispVal::U64(v) => write!(f, "U64({v})"),
            LispVal::String(s) => write!(f, "String({s:?})"),
            LispVal::Builtin(b) => write!(f, "Builtin({b:?})"),
            LispVal::Lambda(_) => write!(f, "Lambda(...)"),
            LispVal::Fexpr(_) => write!(f, "Fexpr(...)"),
            LispVal::Macro(_) => write!(f, "Macro(...)"),
            LispVal::Vau(_) => write!(f, "Vau(...)"),
            LispVal::Wrapped(op) => write!(f, "Wrapped({op:?})"),
            LispVal::Unwrapped(func) => write!(f, "Unwrapped({func:?})"),
            LispVal::Code(_) => write!(f, "Code(...)"),
            LispVal::Cons(cell) => {
                let car = &cell.car;
                let cdr = &cell.cdr;
                write!(f, "Cons({car:?}, {cdr:?})")
            }
            LispVal::Nil => write!(f, "Nil"),
            LispVal::HashTable(_) => write!(f, "HashTable(...)"),
            LispVal::Native(_) => write!(f, "Native(...)"),
            LispVal::Environment(_) => write!(f, "Environment(...)"),
            LispVal::Array(a) => write!(f, "Array(len={})", a.borrow().len()),
            LispVal::TypedArray(a) => {
                write!(f, "TypedArray(elem={:?}, len={})", a.elem, a.len())
            }
            LispVal::Struct(s) => write!(f, "Struct(type={}, fields={:?})", s.type_name, s.fields),
            LispVal::Extension(e) => write!(f, "Extension({})", e.type_name()),
            LispVal::Error(e) => write!(f, "Error({:?}, {:?})", e.message, e.data),
            LispVal::Port(p) => write!(f, "Port(kind={}, name={:?})", p.kind, p.name),
            LispVal::NetHandle(h) => {
                write!(f, "NetHandle(kind={}, name={:?})", h.kind, h.name)
            }
            LispVal::OsChild(c) => write!(f, "OsChild(name={:?})", c.name),
            #[cfg(feature = "concurrency")]
            LispVal::Channel(_) => write!(f, "Channel(...)"),
        }
    }
}

impl Clone for LispVal {
    /// Scalars are copied inline at the call site; everything else takes
    /// the out-of-line clone (issue #703: the generic clone is a call plus a
    /// discriminant decode, paid on every variable read).
    #[inline]
    fn clone(&self) -> Self {
        match self {
            LispVal::Number(n) => LispVal::Number(*n),
            LispVal::Float(f) => LispVal::Float(*f),
            LispVal::Nil => LispVal::Nil,
            LispVal::Builtin(b) => LispVal::Builtin(*b),
            _ => self.clone_slow(),
        }
    }
}

impl LispVal {
    #[inline(never)]
    fn clone_slow(&self) -> Self {
        match self {
            LispVal::Symbol(s) => LispVal::Symbol(s.clone()),
            LispVal::Number(n) => LispVal::Number(*n),
            LispVal::Char(b) => LispVal::Char(*b),
            LispVal::Float(f) => LispVal::Float(*f),
            LispVal::Float32(f) => LispVal::Float32(*f),
            LispVal::Sized(v) => LispVal::Sized(*v),
            LispVal::U64(v) => LispVal::U64(*v),
            LispVal::String(s) => LispVal::String(s.clone()),
            LispVal::Builtin(b) => LispVal::Builtin(*b),
            LispVal::Lambda(l) => LispVal::Lambda(l.clone()),
            LispVal::Fexpr(x) => LispVal::Fexpr(x.clone()),
            LispVal::Macro(m) => LispVal::Macro(m.clone()),
            LispVal::Vau(v) => LispVal::Vau(v.clone()),
            LispVal::Wrapped(op) => LispVal::Wrapped(op.clone()),
            LispVal::Unwrapped(func) => LispVal::Unwrapped(func.clone()),
            LispVal::Code(c) => LispVal::Code(c.clone()),
            LispVal::Cons(c) => LispVal::Cons(c.clone()),
            LispVal::Nil => LispVal::Nil,
            LispVal::HashTable(h) => LispVal::HashTable(h.clone()),
            LispVal::Native(f) => LispVal::Native(f.clone()),
            LispVal::Environment(e) => LispVal::Environment(e.clone()),
            LispVal::Array(a) => LispVal::Array(a.clone()),
            LispVal::TypedArray(a) => LispVal::TypedArray(a.clone()),
            LispVal::Struct(s) => LispVal::Struct(s.clone()),
            LispVal::Extension(e) => LispVal::Extension(e.clone()),
            LispVal::Error(e) => LispVal::Error(e.clone()),
            LispVal::Port(p) => LispVal::Port(p.clone()),
            LispVal::NetHandle(h) => LispVal::NetHandle(h.clone()),
            LispVal::OsChild(c) => LispVal::OsChild(c.clone()),
            #[cfg(feature = "concurrency")]
            LispVal::Channel(c) => LispVal::Channel(std::sync::Arc::clone(c)),
        }
    }
}

/// A child the drop loop must unlink: a cons cell this value holds the last
/// reference to. Dropping it in place would recurse into its own children.
#[inline]
fn drop_unlinks(child: &LispVal) -> bool {
    matches!(child, LispVal::Cons(c) if Shared::strong_count(c) == 1)
}

/// Dropping a cons cell takes constant native stack, whatever the shape of the
/// structure it heads (#619). The derived drop recursed once per cell through
/// both `car` and `cdr`, so freeing a long list or a deeply nested one used
/// stack in proportion to its length or depth: under `wasm32`, where the host
/// owns a stack of about 1 MiB, freeing a 10,000-element list trapped the
/// instance, and on an 8 MiB native thread a 1,000,000-element list aborted
/// the process. Here, cells whose last reference is being dropped are moved to
/// a worklist and freed one at a time; the worklist holds one entry per
/// pending branch, so a list needs no heap allocation. Other values, and cells
/// still shared elsewhere, cost one discriminant test and one or two
/// reference-count reads.
impl Drop for LispVal {
    #[inline]
    fn drop(&mut self) {
        if let LispVal::Cons(c) = self
            && Shared::strong_count(c) == 1
            && (drop_unlinks(&c.cdr) || drop_unlinks(&c.car))
        {
            drop_cons_iteratively(self);
        }
    }
}

/// The slow path of `Drop for LispVal`: `cell` is a cons this value holds the
/// last reference to, with at least one child cons it holds the last
/// reference to.
#[cold]
#[inline(never)]
fn drop_cons_iteratively(cell: &mut LispVal) {
    let mut pending: smallvec::SmallVec<[LispVal; 8]> = smallvec::SmallVec::new();
    pending.push(std::mem::replace(cell, LispVal::Nil));
    while let Some(mut next) = pending.pop() {
        if let LispVal::Cons(c) = &mut next
            && let Some(pair) = Shared::get_mut(c)
        {
            let car = std::mem::replace(&mut pair.car, LispVal::Nil);
            let cdr = std::mem::replace(&mut pair.cdr, LispVal::Nil);
            for child in [cdr, car] {
                if drop_unlinks(&child) {
                    pending.push(child);
                }
                // Otherwise `child` is released here: shared, or not a cons.
            }
        }
        // `next` now holds `(nil . nil)`, or was shared: dropping it does
        // not recurse.
    }
}

fn lisp_float_eq(a: f64, b: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}

fn lisp_float_hash_bits(f: f64) -> u64 {
    if f.is_nan() {
        f64::NAN.to_bits()
    } else if f == 0.0 {
        0.0f64.to_bits()
    } else {
        f.to_bits()
    }
}

/// Levels of nesting [`eq_nested`] recurses into before it changes to a list
/// of its own: few enough to fit in the reserve that the stack checks keep.
const EQ_RECURSION: usize = 200;

/// `==` on two lists, two records or two errors that are `depth` levels
/// inside the values being compared. The spine of a list is a loop.
fn eq_nested(a: &LispVal, b: &LispVal, depth: usize) -> bool {
    if depth >= EQ_RECURSION {
        return eq_without_recursion(a, b);
    }
    match (a, b) {
        (LispVal::Cons(x), LispVal::Cons(y)) => {
            let (mut x, mut y) = (x, y);
            while !Shared::ptr_eq(x, y) {
                let same = match (&x.car, &y.car) {
                    (LispVal::Symbol(p), LispVal::Symbol(q)) => Shared::ptr_eq(p, q),
                    (LispVal::Number(p), LispVal::Number(q)) => p == q,
                    (p, q) => eq_nested(p, q, depth + 1),
                };
                if !same {
                    return false;
                }
                match (&x.cdr, &y.cdr) {
                    (LispVal::Nil, LispVal::Nil) => return true,
                    (LispVal::Cons(p), LispVal::Cons(q)) => (x, y) = (p, q),
                    (p, q) => return eq_nested(p, q, depth + 1),
                }
            }
            true
        }
        (LispVal::Struct(x), LispVal::Struct(y)) => {
            Shared::ptr_eq(x, y)
                || (x.type_name == y.type_name
                    && x.fields.len() == y.fields.len()
                    && x.fields
                        .iter()
                        .zip(y.fields.iter())
                        .all(|(p, q)| eq_nested(p, q, depth + 1)))
        }
        (LispVal::Error(x), LispVal::Error(y)) => {
            Shared::ptr_eq(x, y)
                || (x.message == y.message && eq_nested(&x.data, &y.data, depth + 1))
        }
        _ => a == b,
    }
}

/// The relation of `==` on [`LispVal`], over lists, records and errors of any
/// depth, in constant stack.
#[cold]
fn eq_without_recursion(a: &LispVal, b: &LispVal) -> bool {
    let mut pending = vec![(a, b)];
    while let Some((a, b)) = pending.pop() {
        match (a, b) {
            (LispVal::Cons(x), LispVal::Cons(y)) => {
                if !Shared::ptr_eq(x, y) {
                    pending.push((&x.cdr, &y.cdr));
                    pending.push((&x.car, &y.car));
                }
            }
            (LispVal::Struct(x), LispVal::Struct(y)) => {
                if !Shared::ptr_eq(x, y) {
                    if x.type_name != y.type_name || x.fields.len() != y.fields.len() {
                        return false;
                    }
                    pending.extend(x.fields.iter().zip(y.fields.iter()));
                }
            }
            (LispVal::Error(x), LispVal::Error(y)) => {
                if !Shared::ptr_eq(x, y) {
                    if x.message != y.message {
                        return false;
                    }
                    pending.push((&x.data, &y.data));
                }
            }
            _ => {
                if a != b {
                    return false;
                }
            }
        }
    }
    true
}

impl PartialEq for LispVal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (LispVal::Symbol(a), LispVal::Symbol(b)) => Shared::ptr_eq(a, b),
            (LispVal::Number(a), LispVal::Number(b)) => a == b,
            (LispVal::Char(a), LispVal::Char(b)) => a == b,
            (LispVal::Float(a), LispVal::Float(b)) => lisp_float_eq(*a, *b),
            (LispVal::Float32(a), LispVal::Float32(b)) => {
                lisp_float_eq(f64::from(*a), f64::from(*b))
            }
            // Sized integers (issue #821): same type and same value; `1u8`
            // and `1` are different keys.
            (LispVal::Sized(a), LispVal::Sized(b)) => a == b,
            (LispVal::U64(a), LispVal::U64(b)) => a == b,
            (LispVal::String(a), LispVal::String(b)) => a == b,
            // Identity first: conses are immutable and every arm below is reflexive (floats compare NaN
            // equal to itself, `lisp_float_eq`), so a cell equals itself.
            (LispVal::Cons(cell2), LispVal::Cons(cell1)) if Shared::ptr_eq(cell2, cell1) => true,
            (LispVal::Cons(_), LispVal::Cons(_)) => eq_nested(self, other, 0),
            (LispVal::Nil, LispVal::Nil) => true,
            (LispVal::HashTable(a), LispVal::HashTable(b)) => Shared::ptr_eq(a, b),
            (LispVal::Builtin(a), LispVal::Builtin(b)) => a == b,
            (LispVal::Lambda(a), LispVal::Lambda(b)) => a == b,
            (LispVal::Fexpr(a), LispVal::Fexpr(b)) => a == b,
            (LispVal::Macro(a), LispVal::Macro(b)) => a == b,
            (LispVal::Vau(a), LispVal::Vau(b)) => a == b,
            (LispVal::Wrapped(a), LispVal::Wrapped(b)) => a == b,
            (LispVal::Unwrapped(a), LispVal::Unwrapped(b)) => a == b,
            (LispVal::Code(a), LispVal::Code(b)) => Shared::ptr_eq(a, b),
            (LispVal::Native(a), LispVal::Native(b)) => Shared::ptr_eq(a, b),
            (LispVal::Environment(a), LispVal::Environment(b)) => Shared::ptr_eq(a, b),
            (LispVal::Array(a), LispVal::Array(b)) => Shared::ptr_eq(a, b),
            (LispVal::TypedArray(a), LispVal::TypedArray(b)) => Shared::ptr_eq(a, b),
            (LispVal::Struct(_), LispVal::Struct(_)) => eq_nested(self, other, 0),
            (LispVal::Extension(a), LispVal::Extension(b)) => a.eq_ext(b.as_ref().as_ref()),
            (LispVal::Error(_), LispVal::Error(_)) => eq_nested(self, other, 0),
            // Ports are opaque and compare by identity (issue #255), like
            // Array/HashTable/Native/Environment.
            (LispVal::Port(a), LispVal::Port(b)) => Shared::ptr_eq(a, b),
            // Network handles are likewise opaque and compare by identity
            // (issue #258).
            (LispVal::NetHandle(a), LispVal::NetHandle(b)) => Shared::ptr_eq(a, b),
            // Child-process handles are likewise opaque and compare by
            // identity (issue #260).
            (LispVal::OsChild(a), LispVal::OsChild(b)) => Shared::ptr_eq(a, b),
            #[cfg(feature = "concurrency")]
            (LispVal::Channel(a), LispVal::Channel(b)) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for LispVal {}

/// The `EQ` relation (issue #816): identity. Every heap value — cons, string,
/// array, hash table, record/struct, error, closure, macro, fexpr, operative,
/// wrapped/unwrapped, code, native, environment, extension, port, net handle,
/// child handle, channel — is `EQ` only to itself (pointer identity of the
/// `Shared`/`Arc` allocation). Immediates — integer, float, float32, char,
/// symbol (interned, so pointer identity is value identity), NIL, builtin —
/// compare by value; floats keep the `lisp_float_eq` carve-outs (NaN is `EQ` to
/// NaN, 0.0 to -0.0).
///
/// This is deliberately NOT `PartialEq for LispVal`: that impl is `EQUAL` and
/// the hash-table/`catch` relation, and stays structural. The match on the
/// first value lists every variant, so adding a variant to `LispVal` is a
/// compile error here until its `EQ` semantics are decided.
pub fn lisp_eq(a: &LispVal, b: &LispVal) -> bool {
    match a {
        LispVal::Symbol(x) => matches!(b, LispVal::Symbol(y) if Shared::ptr_eq(x, y)),
        LispVal::Number(x) => matches!(b, LispVal::Number(y) if x == y),
        LispVal::Char(x) => matches!(b, LispVal::Char(y) if x == y),
        LispVal::Float(x) => matches!(b, LispVal::Float(y) if lisp_float_eq(*x, *y)),
        LispVal::Float32(x) => {
            matches!(b, LispVal::Float32(y) if lisp_float_eq(f64::from(*x), f64::from(*y)))
        }
        LispVal::Sized(x) => matches!(b, LispVal::Sized(y) if x == y),
        LispVal::U64(x) => matches!(b, LispVal::U64(y) if x == y),
        LispVal::String(x) => matches!(b, LispVal::String(y) if Shared::ptr_eq(x, y)),
        LispVal::Builtin(x) => matches!(b, LispVal::Builtin(y) if x == y),
        LispVal::Lambda(x) => matches!(b, LispVal::Lambda(y) if Shared::ptr_eq(x, y)),
        LispVal::Fexpr(x) => matches!(b, LispVal::Fexpr(y) if Shared::ptr_eq(x, y)),
        LispVal::Macro(x) => matches!(b, LispVal::Macro(y) if Shared::ptr_eq(x, y)),
        LispVal::Vau(x) => matches!(b, LispVal::Vau(y) if Shared::ptr_eq(x, y)),
        LispVal::Wrapped(x) => matches!(b, LispVal::Wrapped(y) if Shared::ptr_eq(x, y)),
        LispVal::Unwrapped(x) => matches!(b, LispVal::Unwrapped(y) if Shared::ptr_eq(x, y)),
        LispVal::Code(x) => matches!(b, LispVal::Code(y) if Shared::ptr_eq(x, y)),
        LispVal::Cons(x) => matches!(b, LispVal::Cons(y) if Shared::ptr_eq(x, y)),
        LispVal::Nil => matches!(b, LispVal::Nil),
        LispVal::HashTable(x) => matches!(b, LispVal::HashTable(y) if Shared::ptr_eq(x, y)),
        LispVal::Native(x) => matches!(b, LispVal::Native(y) if Shared::ptr_eq(x, y)),
        LispVal::Environment(x) => {
            matches!(b, LispVal::Environment(y) if Shared::ptr_eq(x, y))
        }
        LispVal::Array(x) => matches!(b, LispVal::Array(y) if Shared::ptr_eq(x, y)),
        LispVal::TypedArray(x) => matches!(b, LispVal::TypedArray(y) if Shared::ptr_eq(x, y)),
        LispVal::Struct(x) => matches!(b, LispVal::Struct(y) if Shared::ptr_eq(x, y)),
        LispVal::Extension(x) => matches!(b, LispVal::Extension(y) if Shared::ptr_eq(x, y)),
        LispVal::Error(x) => matches!(b, LispVal::Error(y) if Shared::ptr_eq(x, y)),
        LispVal::Port(x) => matches!(b, LispVal::Port(y) if Shared::ptr_eq(x, y)),
        LispVal::NetHandle(x) => matches!(b, LispVal::NetHandle(y) if Shared::ptr_eq(x, y)),
        LispVal::OsChild(x) => matches!(b, LispVal::OsChild(y) if Shared::ptr_eq(x, y)),
        #[cfg(feature = "concurrency")]
        LispVal::Channel(x) => matches!(b, LispVal::Channel(y) if std::sync::Arc::ptr_eq(x, y)),
    }
}

impl Hash for LispVal {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // The arms that walk into user data — Struct fields, Error data,
        // Wrapped/Unwrapped inner — run on an explicit worklist instead of
        // recursing on the native stack (#820). They used to recurse once
        // per nesting level with no stack check, so hashing a deeply nested
        // value (a record chain built by a `defvariant` constructor such as
        // `some`, say) overflowed the native stack and aborted the process
        // instead of answering; `hash-code`, hash-table keys and the JIT's
        // `BoxedHash` intrinsic all inherit the fix through this impl. The
        // worklist emits exactly the byte stream the recursion emitted, in
        // the same depth-first order, so hash values are unchanged at every
        // depth.
        let mut pending: Vec<&LispVal> = Vec::new();
        let mut cur = self;
        loop {
            match cur {
                LispVal::Symbol(s) => Shared::as_ptr(s).hash(state),
                LispVal::Number(n) => n.hash(state),
                LispVal::Char(b) => b.hash(state),
                LispVal::Float(f) => lisp_float_hash_bits(*f).hash(state),
                // Exact widening keeps the canonicalization (NaN, ±0.0) of the
                // float64 arm; the tag keeps `1.5f0` and `1.5` (unequal) apart.
                LispVal::Float32(f) => (0xF32u32, lisp_float_hash_bits(f64::from(*f))).hash(state),
                // The tag keeps a sized integer apart from the plain `Number`
                // with the same value (`1u8` and `1` are unequal, so their
                // hashes must differ); the type keeps the widths apart.
                LispVal::Sized(v) => (0x512Eu32, v).hash(state),
                LispVal::U64(v) => (0x64u32, v).hash(state),
                LispVal::String(s) => s.hash(state),
                LispVal::Cons(cell) => state.write_u64(cell.structural_hash()),
                LispVal::Nil => 0.hash(state),
                LispVal::HashTable(h) => {
                    Shared::as_ptr(h).hash(state);
                }
                LispVal::Native(f) => {
                    Shared::as_ptr(f).hash(state);
                }
                LispVal::Environment(e) => {
                    Shared::as_ptr(e).hash(state);
                }
                LispVal::Array(a) => {
                    Shared::as_ptr(a).hash(state);
                }
                LispVal::TypedArray(a) => {
                    Shared::as_ptr(a).hash(state);
                }
                LispVal::Struct(s) => {
                    s.type_name.hash(state);
                    // `StructFields` hashes as a slice — length prefix (the
                    // slice impl's `write_length_prefix`, whose default is
                    // `write_usize`), then each field's stream in declaration
                    // order — so the prefix is emitted here and the fields go
                    // on the worklist.
                    state.write_usize(s.fields.len());
                    for f in s.fields.iter().rev() {
                        pending.push(f);
                    }
                }
                LispVal::Extension(e) => {
                    e.hash_ext(state);
                }
                LispVal::Error(e) => {
                    e.message.hash(state);
                    pending.push(&e.data);
                }
                LispVal::Port(p) => {
                    Shared::as_ptr(p).hash(state);
                }
                LispVal::NetHandle(h) => {
                    Shared::as_ptr(h).hash(state);
                }
                LispVal::OsChild(c) => {
                    Shared::as_ptr(c).hash(state);
                }
                LispVal::Builtin(b) => {
                    // `PartialEq for BuiltinFunc` is derived (variant equality),
                    // so the discriminant alone is a sound, EQUAL-consistent
                    // hash: two `Builtin`s compare equal iff they are the same
                    // variant.
                    std::mem::discriminant(b).hash(state);
                }
                LispVal::Lambda(l) => {
                    // `PartialEq for Lambda` requires `Shared::ptr_eq(&self.env,
                    // &other.env)` alongside structural params/body equality, so
                    // hashing only the captured environment's pointer is
                    // EQUAL-consistent (equal closures share an env, hence a
                    // hash) without walking the body on every lookup (issue
                    // #474: closures were previously unhashable-by-value,
                    // degenerately colliding every lambda into one bucket).
                    Shared::as_ptr(&l.env).hash(state);
                }
                LispVal::Fexpr(f) => {
                    Shared::as_ptr(&f.env).hash(state);
                }
                LispVal::Macro(m) => {
                    Shared::as_ptr(&m.env).hash(state);
                }
                LispVal::Vau(v) => {
                    Shared::as_ptr(&v.env).hash(state);
                }
                LispVal::Wrapped(inner) | LispVal::Unwrapped(inner) => {
                    pending.push(inner);
                }
                LispVal::Code(c) => Shared::as_ptr(c).hash(state),
                #[cfg(feature = "concurrency")]
                LispVal::Channel(c) => std::sync::Arc::as_ptr(c).hash(state),
            }
            match pending.pop() {
                Some(next) => cur = next,
                None => break,
            }
        }
    }
}

/// The `HASH-CODE` primitive (issue #474): a hash of `v` that is required to
/// agree with `PartialEq for LispVal` (the relation `EQUAL` and hash-table
/// keys use) — `EQUAL a b` implies `hash_code(a) == hash_code(b)`, since this
/// is exactly `Hash for LispVal` above run through a `DefaultHasher`. Shared
/// by the interpreter builtin (`BuiltinFunc::HashCode`, `evaluator/apply.rs`)
/// and the `BoxedHash` JIT intrinsic (`src/jit`) so all three tiers agree
/// bit-for-bit.
pub fn hash_code(v: &LispVal) -> i64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    v.hash(&mut hasher);
    hasher.finish() as i64
}

// ---------------------------------------------------------------------------
// From<T> for LispVal — infallible conversions from Rust primitives
// ---------------------------------------------------------------------------

impl From<i64> for LispVal {
    fn from(n: i64) -> Self {
        LispVal::Number(n)
    }
}

impl From<f64> for LispVal {
    fn from(f: f64) -> Self {
        LispVal::Float(f)
    }
}

impl From<f32> for LispVal {
    fn from(f: f32) -> Self {
        LispVal::Float32(f)
    }
}

impl From<bool> for LispVal {
    fn from(b: bool) -> Self {
        if b {
            LispVal::Symbol(Shared::new(SharedCell::new(Symbol {
                name: "T".to_string(),
                plist: ordered::OrderedMap::new(),
                value: None,
                id: 0, // un-interned; never used as a binding key
                is_keyword: false,
                is_dynamic: false,
                proclaimed_at: 0,
                special_form: None,
            })))
        } else {
            LispVal::Nil
        }
    }
}

impl From<String> for LispVal {
    fn from(s: String) -> Self {
        LispVal::string(s)
    }
}

impl From<&str> for LispVal {
    fn from(s: &str) -> Self {
        LispVal::string(s.to_string())
    }
}

impl From<Vec<LispVal>> for LispVal {
    fn from(v: Vec<LispVal>) -> Self {
        v.into_iter()
            .rev()
            .fold(LispVal::Nil, |cdr, car| LispVal::cons(car, cdr))
    }
}

// ---------------------------------------------------------------------------
// TryFrom<LispVal> for Rust primitives — fallible extractions
// ---------------------------------------------------------------------------

/// Render a value for inclusion in an error message, truncated so a huge list
/// or string cannot flood the output (issue #247). Mirrors
/// `evaluator::core::err_val`, which is private to the evaluator module and
/// so not reachable from here.
fn err_val_display(v: &LispVal) -> String {
    let s = printer::print_limited(v, 60);
    if s.chars().count() > 60 {
        let head: String = s.chars().take(57).collect();
        format!("{head}...")
    } else {
        s
    }
}

impl TryFrom<LispVal> for i64 {
    type Error = LispError;
    fn try_from(val: LispVal) -> Result<Self, Self::Error> {
        match val {
            LispVal::Number(n) => Ok(n),
            other => Err(LispError::Generic(format!(
                "expected integer, got {}",
                err_val_display(&other)
            ))),
        }
    }
}

impl TryFrom<LispVal> for f64 {
    type Error = LispError;
    fn try_from(val: LispVal) -> Result<Self, Self::Error> {
        match val {
            LispVal::Float(f) => Ok(f),
            LispVal::Float32(f) => Ok(f64::from(f)),
            LispVal::Number(n) => Ok(n as f64),
            other => Err(LispError::Generic(format!(
                "expected number, got {}",
                err_val_display(&other)
            ))),
        }
    }
}

/// A host asking for an `f32` gets one: a `float32` converts exactly, a
/// `float64` or an integer rounds to the nearest `f32` (ties to even), the
/// same conversion as Lisp `(float32 x)`.
impl TryFrom<LispVal> for f32 {
    type Error = LispError;
    fn try_from(val: LispVal) -> Result<Self, Self::Error> {
        match val {
            LispVal::Float32(f) => Ok(f),
            LispVal::Float(f) => Ok(f as f32),
            LispVal::Number(n) => Ok(n as f32),
            other => Err(LispError::Generic(format!(
                "expected number, got {}",
                err_val_display(&other)
            ))),
        }
    }
}

impl TryFrom<LispVal> for bool {
    type Error = LispError;
    fn try_from(val: LispVal) -> Result<Self, Self::Error> {
        Ok(val.is_truthy())
    }
}

impl TryFrom<LispVal> for String {
    type Error = LispError;
    fn try_from(val: LispVal) -> Result<Self, Self::Error> {
        match val {
            LispVal::String(ref s) => Ok(s.to_string()),
            other => Err(LispError::Generic(format!(
                "expected string, got {}",
                err_val_display(&other)
            ))),
        }
    }
}

impl TryFrom<LispVal> for Vec<LispVal> {
    type Error = LispError;
    fn try_from(val: LispVal) -> Result<Self, Self::Error> {
        val.as_list_vec()
    }
}

// ---------------------------------------------------------------------------
// LispVal helpers
// ---------------------------------------------------------------------------

impl LispVal {
    /// Build a Lisp list from any iterator of items convertible to LispVal.
    pub fn list<I, T>(iter: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<LispVal>,
    {
        let items: Vec<LispVal> = iter.into_iter().map(Into::into).collect();
        LispVal::from(items)
    }

    /// Extract the integer value, or return an error.
    pub fn as_number(&self) -> Result<i64, LispError> {
        match self {
            LispVal::Number(n) => Ok(*n),
            other => Err(LispError::Generic(format!(
                "expected integer, got {}",
                err_val_display(other)
            ))),
        }
    }

    /// Extract the float value (also accepts integers, coercing to f64).
    pub fn as_float(&self) -> Result<f64, LispError> {
        match self {
            LispVal::Float(f) => Ok(*f),
            LispVal::Float32(f) => Ok(f64::from(*f)),
            LispVal::Number(n) => Ok(*n as f64),
            other => Err(LispError::Generic(format!(
                "expected number, got {}",
                err_val_display(other)
            ))),
        }
    }

    /// Extract the string value, or return an error.
    pub fn as_str_val(&self) -> Result<&str, LispError> {
        match self {
            LispVal::String(s) => Ok(s.as_str()),
            other => Err(LispError::Generic(format!(
                "expected string, got {}",
                err_val_display(other)
            ))),
        }
    }

    /// Collect a proper Lisp list into a Vec, or return an error if not a list.
    pub fn as_list_vec(&self) -> Result<Vec<LispVal>, LispError> {
        self.as_list_vec_ctx("")
    }

    /// Like [`as_list_vec`] but includes `context` in the error message so
    /// the user can tell *what* expected a proper list.
    pub fn as_list_vec_ctx(&self, context: &str) -> Result<Vec<LispVal>, LispError> {
        let mut result = Vec::new();
        let mut current = self;
        loop {
            match current {
                LispVal::Nil => break,
                LispVal::Cons(cell) => {
                    let car = &cell.car;
                    let cdr = &cell.cdr;
                    result.push(car.clone());
                    current = cdr;
                }
                other => {
                    let form_str = printer::print(self);
                    let form_truncated = if form_str.chars().count() > 60 {
                        let head: String = form_str.chars().take(57).collect();
                        format!("{head}...")
                    } else {
                        form_str
                    };
                    let ctx = if context.is_empty() {
                        format!("; form: {form_truncated}")
                    } else {
                        format!(" (in {context}); form: {form_truncated}")
                    };
                    return Err(LispError::Generic(format!(
                        "not a proper list: dotted pair ending in {}{ctx}",
                        err_val_display(other)
                    )));
                }
            }
        }
        Ok(result)
    }

    /// Lisp truthiness: everything except Nil is truthy.
    pub fn is_truthy(&self) -> bool {
        !matches!(self, LispVal::Nil)
    }
}

// ---------------------------------------------------------------------------
// Embedded standard library
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Embedded standard library
// ---------------------------------------------------------------------------

/// The standard library sources embedded at compile time, in load order.
///
/// Each entry is `(filename, source)`. The filename is used only for error messages.
const STDLIB_SOURCES: &[(&str, &str)] = &[
    // ---- Prelude (the stable core vocabulary; mirrors PRELUDE_SOURCES) ----
    // Loaded first so the module system and every optional below can rely on
    // the full Prelude being present.
    ("00-core.lisp", include_str!("../lib/00-core.lisp")),
    ("01-list.lisp", include_str!("../lib/01-list.lisp")),
    ("02-cxr.lisp", include_str!("../lib/02-cxr.lisp")),
    ("03-meta.lisp", include_str!("../lib/03-meta.lisp")),
    (
        "04-predicates.lisp",
        include_str!("../lib/04-predicates.lisp"),
    ),
    ("05-math.lisp", include_str!("../lib/05-math.lisp")),
    ("06-require.lisp", include_str!("../lib/06-require.lisp")),
    ("08-vau.lisp", include_str!("../lib/08-vau.lisp")),
    ("12-control.lisp", include_str!("../lib/12-control.lisp")),
    (
        "13-functional.lisp",
        include_str!("../lib/13-functional.lisp"),
    ),
    ("14-strings.lisp", include_str!("../lib/14-strings.lisp")),
    (
        "15-sets-hash.lisp",
        include_str!("../lib/15-sets-hash.lisp"),
    ),
    (
        "16-conditions.lisp",
        include_str!("../lib/16-conditions.lisp"),
    ),
    ("17-arrays.lisp", include_str!("../lib/17-arrays.lisp")),
    ("18-format.lisp", include_str!("../lib/18-format.lisp")),
    (
        "21-cl-compat.lisp",
        include_str!("../lib/21-cl-compat.lisp"),
    ),
    // ---- The portable type checker ----
    // Loads HERE, ahead of the condensation/variant/protocol layers, even
    // though its filename number is 45 (numbers are historical; only this
    // list's ORDER matters -- the same reason 20-condensation.lisp already
    // loads out of numeric order below).
    //
    // Why so early: `46-hm-check.lisp` mirrors the checker's DECLARATION
    // PLANE (`declare-type!`, `record-declare`, `variant-declare`,
    // `declare-instance!`, `declare-protocol-dispatch!`) by wrapping those
    // entry points, so every registration made by `defrecord`, `defvariant`,
    // `definstance` and `lib/28-types.lisp`'s axiom table feeds the portable
    // registry in lockstep with the native one. Wrapping has to be installed
    // *before* the first such call, which means before 20-condensation.lisp.
    // It needs nothing beyond the Prelude above (conditions, lists,
    // functional, sets/hash, strings), so this is the earliest sound slot.
    ("46-hm-check.lisp", include_str!("../lib/46-hm-check.lisp")),
    // Protocols declare their instances to the checker, so they follow it.
    (
        "29-protocols.lisp",
        include_str!("../lib/29-protocols.lisp"),
    ),
    // ---- Module system ----
    // condensation + modules must load ahead of every optional so those
    // optionals can be wrapped in DEFMODULE/WITH-MODULE (issue #56). The
    // filenames keep their historical numbers; only load ORDER changed here.
    // condensation needs the Prelude only; modules needs condensation.
    (
        "20-condensation.lisp",
        include_str!("../lib/20-condensation.lisp"),
    ),
    ("27-modules.lisp", include_str!("../lib/27-modules.lisp")),
    // ---- Optionals ----
    // Ordered by their real dependency edges (verified for #56):
    // optimizer-vau -> rules, match -> rules, call-graph -> guard,
    // types -> protocols. Everything here loads after the module system.
    (
        "11-optimizer-vau.lisp",
        include_str!("../lib/11-optimizer-vau.lisp"),
    ),
    (
        "19-call-graph.lisp",
        include_str!("../lib/19-call-graph.lisp"),
    ),
    ("07-shell.lisp", include_str!("../lib/07-shell.lisp")),
    ("09-lisp15.lisp", include_str!("../lib/09-lisp15.lisp")),
    ("10-testing.lisp", include_str!("../lib/10-testing.lisp")),
    ("22-guard.lisp", include_str!("../lib/22-guard.lisp")),
    ("23-match.lisp", include_str!("../lib/23-match.lisp")),
    ("24-rules.lisp", include_str!("../lib/24-rules.lisp")),
    ("25-variants.lisp", include_str!("../lib/25-variants.lisp")),
    (
        "26-instrument.lisp",
        include_str!("../lib/26-instrument.lisp"),
    ),
    ("28-types.lisp", include_str!("../lib/28-types.lisp")),
    ("30-text.lisp", include_str!("../lib/30-text.lisp")),
    ("31-ports.lisp", include_str!("../lib/31-ports.lisp")),
    ("32-base64.lisp", include_str!("../lib/32-base64.lisp")),
    ("33-hex.lisp", include_str!("../lib/33-hex.lisp")),
    ("34-url.lisp", include_str!("../lib/34-url.lisp")),
    ("35-json.lisp", include_str!("../lib/35-json.lisp")),
    ("36-mime.lisp", include_str!("../lib/36-mime.lisp")),
    ("37-net.lisp", include_str!("../lib/37-net.lisp")),
    ("38-tcp.lisp", include_str!("../lib/38-tcp.lisp")),
    ("39-udp.lisp", include_str!("../lib/39-udp.lisp")),
    ("40-http.lisp", include_str!("../lib/40-http.lisp")),
    ("41-os.lisp", include_str!("../lib/41-os.lisp")),
    ("42-os-linux.lisp", include_str!("../lib/42-os-linux.lisp")),
    ("43-tls.lisp", include_str!("../lib/43-tls.lisp")),
    ("44-regex.lisp", include_str!("../lib/44-regex.lisp")),
    (
        "45-hashtable.lisp",
        include_str!("../lib/45-hashtable.lisp"),
    ),
    // ---- The typed-island front end ----
    // Built on 46-hm-check.lisp's codegen-mode gate; needs OPTIMIZE-FORM
    // (11/24) and the module system, so it loads after every optional.
    (
        "47-typed-island.lisp",
        include_str!("../lib/47-typed-island.lisp"),
    ),
    // ---- The elaborator to Lamedh Core (#893) ----
    // Opt-in; never autoloaded (D12). Pure Lisp over reader data.
    (
        "48-elaborate.lisp",
        include_str!("../lib/48-elaborate.lisp"),
    ),
    ("49-host.lisp", include_str!("../lib/49-host.lisp")),
    (
        "97-doc-renderer.lisp",
        include_str!("../lib/97-doc-renderer.lisp"),
    ),
    (
        "98-help-system.lisp",
        include_str!("../lib/98-help-system.lisp"),
    ),
    (
        "99-help-data.lisp",
        include_str!("../lib/99-help-data.lisp"),
    ),
];

/// The Prelude: the stable general-purpose language vocabulary loaded by
/// [`Environment::with_prelude`] (issue #256, epic #253). This is the ticket's
/// explicit Prelude list ("00-core through 05-math; 08-vau; 12-control through
/// 18-format; 21-cl-compat") plus `06-require.lisp` -- REQUIRE/PROVIDE must be
/// Prelude vocabulary too, since pulling in any optional library by name is
/// the entire point of the split (see that file's header comment). Every file
/// here is also part of [`STDLIB_SOURCES`] (duplicated `include_str!`, not
/// shared storage) so [`load_stdlib`] stays completely independent of this
/// list and therefore behavior-unchanged.
const PRELUDE_SOURCES: &[(&str, &str)] = &[
    ("00-core.lisp", include_str!("../lib/00-core.lisp")),
    ("01-list.lisp", include_str!("../lib/01-list.lisp")),
    ("02-cxr.lisp", include_str!("../lib/02-cxr.lisp")),
    ("03-meta.lisp", include_str!("../lib/03-meta.lisp")),
    (
        "04-predicates.lisp",
        include_str!("../lib/04-predicates.lisp"),
    ),
    ("05-math.lisp", include_str!("../lib/05-math.lisp")),
    ("06-require.lisp", include_str!("../lib/06-require.lisp")),
    ("08-vau.lisp", include_str!("../lib/08-vau.lisp")),
    ("12-control.lisp", include_str!("../lib/12-control.lisp")),
    (
        "13-functional.lisp",
        include_str!("../lib/13-functional.lisp"),
    ),
    ("14-strings.lisp", include_str!("../lib/14-strings.lisp")),
    (
        "15-sets-hash.lisp",
        include_str!("../lib/15-sets-hash.lisp"),
    ),
    (
        "16-conditions.lisp",
        include_str!("../lib/16-conditions.lisp"),
    ),
    ("17-arrays.lisp", include_str!("../lib/17-arrays.lisp")),
    ("18-format.lisp", include_str!("../lib/18-format.lisp")),
    (
        "21-cl-compat.lisp",
        include_str!("../lib/21-cl-compat.lisp"),
    ),
    // The portable checker: it has to be present before the definitions it is
    // to see, and a definition's fuel price is fixed at startup.
    ("46-hm-check.lisp", include_str!("../lib/46-hm-check.lisp")),
    // Protocols declare their instances to the checker, so they follow it.
    (
        "29-protocols.lisp",
        include_str!("../lib/29-protocols.lisp"),
    ),
];

/// The embedded tier of REQUIRE's module resolution (issue #256): every
/// currently-optional library file, as `(module_name, filename, source)`.
/// `module_name` is what Lisp code passes to `(require 'name)` -- derived
/// from the filename by dropping the numeric prefix and `.lisp` extension,
/// uppercased. [`with_prelude`](Environment::with_prelude) does not evaluate
/// these; [`load_stdlib`] evaluates them all (via [`STDLIB_SOURCES`], not
/// this list) for `with_stdlib`'s unchanged eager load, then marks each one
/// REQUIRE-loaded so `(require 'name)` afterward is a correct no-op instead
/// of a redundant re-evaluation.
///
/// Not every file here is independently requirable in true isolation --
/// some optional libraries call into others' functions from inside function
/// bodies (resolved lazily at call time, so the file still *loads* cleanly)
/// without themselves declaring `(require ...)` for that use; auditing and
/// declaring the full transitive dependency graph for the *pre-existing*
/// optional libraries is out of scope for #256 (the real *load-time*
/// forward references among them: 30-text.lisp's own `(require 'modules)`;
/// 99-help-data.lisp's own `(require 'help-system)`; and #257's five codec
/// modules, each `(require 'modules)` and `base64`/`hex`/`json`/`url` also
/// `(require 'text)` -- all already declared in those files).
const OPTIONAL_MODULES: &[(&str, &str, &str)] = &[
    (
        "SHELL",
        "07-shell.lisp",
        include_str!("../lib/07-shell.lisp"),
    ),
    (
        "LISP15",
        "09-lisp15.lisp",
        include_str!("../lib/09-lisp15.lisp"),
    ),
    (
        "TESTING",
        "10-testing.lisp",
        include_str!("../lib/10-testing.lisp"),
    ),
    (
        "OPTIMIZER-VAU",
        "11-optimizer-vau.lisp",
        include_str!("../lib/11-optimizer-vau.lisp"),
    ),
    (
        "CALL-GRAPH",
        "19-call-graph.lisp",
        include_str!("../lib/19-call-graph.lisp"),
    ),
    (
        "CONDENSATION",
        "20-condensation.lisp",
        include_str!("../lib/20-condensation.lisp"),
    ),
    (
        "GUARD",
        "22-guard.lisp",
        include_str!("../lib/22-guard.lisp"),
    ),
    (
        "MATCH",
        "23-match.lisp",
        include_str!("../lib/23-match.lisp"),
    ),
    (
        "RULES",
        "24-rules.lisp",
        include_str!("../lib/24-rules.lisp"),
    ),
    (
        "VARIANTS",
        "25-variants.lisp",
        include_str!("../lib/25-variants.lisp"),
    ),
    (
        "INSTRUMENT",
        "26-instrument.lisp",
        include_str!("../lib/26-instrument.lisp"),
    ),
    (
        "MODULES",
        "27-modules.lisp",
        include_str!("../lib/27-modules.lisp"),
    ),
    (
        "TYPES",
        "28-types.lisp",
        include_str!("../lib/28-types.lisp"),
    ),
    ("TEXT", "30-text.lisp", include_str!("../lib/30-text.lisp")),
    (
        "PORTS",
        "31-ports.lisp",
        include_str!("../lib/31-ports.lisp"),
    ),
    (
        "BASE64",
        "32-base64.lisp",
        include_str!("../lib/32-base64.lisp"),
    ),
    ("HEX", "33-hex.lisp", include_str!("../lib/33-hex.lisp")),
    ("URL", "34-url.lisp", include_str!("../lib/34-url.lisp")),
    ("JSON", "35-json.lisp", include_str!("../lib/35-json.lisp")),
    ("MIME", "36-mime.lisp", include_str!("../lib/36-mime.lisp")),
    ("NET", "37-net.lisp", include_str!("../lib/37-net.lisp")),
    ("TCP", "38-tcp.lisp", include_str!("../lib/38-tcp.lisp")),
    ("UDP", "39-udp.lisp", include_str!("../lib/39-udp.lisp")),
    ("HTTP", "40-http.lisp", include_str!("../lib/40-http.lisp")),
    ("OS", "41-os.lisp", include_str!("../lib/41-os.lisp")),
    (
        "OS-LINUX",
        "42-os-linux.lisp",
        include_str!("../lib/42-os-linux.lisp"),
    ),
    ("TLS", "43-tls.lisp", include_str!("../lib/43-tls.lisp")),
    (
        "REGEX",
        "44-regex.lisp",
        include_str!("../lib/44-regex.lisp"),
    ),
    (
        "HASHTABLE",
        "45-hashtable.lisp",
        include_str!("../lib/45-hashtable.lisp"),
    ),
    (
        "DOC-RENDERER",
        "97-doc-renderer.lisp",
        include_str!("../lib/97-doc-renderer.lisp"),
    ),
    (
        "HELP-SYSTEM",
        "98-help-system.lisp",
        include_str!("../lib/98-help-system.lisp"),
    ),
    (
        "HELP-DATA",
        "99-help-data.lisp",
        include_str!("../lib/99-help-data.lisp"),
    ),
    (
        "TYPED-ISLAND",
        "47-typed-island.lisp",
        include_str!("../lib/47-typed-island.lisp"),
    ),
    (
        "ELABORATE",
        "48-elaborate.lisp",
        include_str!("../lib/48-elaborate.lisp"),
    ),
    ("HOST", "49-host.lisp", include_str!("../lib/49-host.lisp")),
];

/// (source, origin) for `name` (already uppercased) via the first two tiers
/// of REQUIRE's resolution order: sources the host registered directly on
/// `env`, then sources embedded in the binary ([`OPTIONAL_MODULES`]). The
/// third tier (disk, capability-gated) is implemented in Lisp
/// (`$require-resolve-disk` in `lib/06-require.lisp`) since it is ordinary
/// host-side-effecting work the existing `FILE-EXISTS-P`/`READ-FILE`
/// builtins already do correctly.
/// Every module name `require` can resolve without the disk tier:
/// host-registered names plus the embedded optional modules, sorted and
/// deduplicated. Backs the `$AVAILABLE-MODULE-NAMES` builtin, which the
/// unknown-module error in `lib/06-require.lisp` lists for the user.
pub(crate) fn available_module_names(env: &Shared<Environment>) -> Vec<String> {
    let mut names: Vec<String> = OPTIONAL_MODULES
        .iter()
        .map(|(n, _, _)| n.to_string())
        .collect();
    names.extend(env.registered_module_names());
    names.sort();
    names.dedup();
    names
}

pub(crate) fn module_source_lookup(
    name: &str,
    env: &Shared<Environment>,
) -> Option<(String, &'static str)> {
    let upper = name.to_uppercase();
    if let Some(src) = env.registered_module_source(&upper) {
        return Some((src, "registered"));
    }
    OPTIONAL_MODULES
        .iter()
        .find(|(n, _, _)| *n == upper)
        .map(|(_, _, src)| (src.to_string(), "embedded"))
}

/// Parse and evaluate every top-level form in `src` into `env`.
///
/// Unlike [`load_file`], `src` is an in-memory string (a registered or
/// embedded module's source), not a path, so there is no include-cycle
/// bookkeeping here -- `require`'s own loading-stack (in
/// `lib/06-require.lisp`) already detects module cycles at a higher level.
/// `name` is used only to prefix error messages, mirroring `load_file`'s
/// `path:line:column: ...` shape.
///
/// Callers evaluating on behalf of `require` (see the `$EVAL-MODULE-SOURCE`
/// builtin) pass [`Environment::root_of`]`(env)` so that `defun`/`def`
/// inside a required module land as ordinary global bindings regardless of
/// the lexical frame `require` itself happens to run in.
pub fn eval_module_source(
    name: &str,
    src: &str,
    env: &Shared<Environment>,
) -> Result<(), LispError> {
    // An embedded optional module required by name gets the same boot
    // treatment as the eager load (see `boot`).
    let _embedded = boot::is_embedded_source(src).then(boot::EmbeddedLoad::enter);
    let stripped = reader::strip_shebang(src);
    let mut rest = stripped;
    loop {
        rest = reader::skip_ws(rest);
        let form_offset = stripped.len() - rest.len();
        match reader::read_next_with_depth_limit_in_source(
            stripped,
            form_offset,
            rest,
            env,
            env.reader_depth_limit(),
        ) {
            Ok(None) => return Ok(()),
            Ok(Some((expr, rem))) => match evaluator::eval(&expr, env) {
                Ok(_) => rest = rem,
                Err(e) => {
                    let (line, col) = reader::position_of(stripped, form_offset);
                    return Err(e.map_message(|msg| format!("{name}:{line}:{col}: {msg}")));
                }
            },
            Err((offset, detail)) => {
                let anchor = reader::error_anchor(stripped, form_offset, offset, &detail);
                let (line, col) = reader::position_of(stripped, anchor);
                return Err(LispError::Generic(format!(
                    "{name}:{line}:{col}: parse error: {detail}"
                )));
            }
        }
    }
}

/// Every embedded stdlib source text (the eager list, the Prelude, and the
/// optional modules `require` can resolve).
pub(crate) fn embedded_sources() -> impl Iterator<Item = &'static str> {
    STDLIB_SOURCES
        .iter()
        .map(|(_, s)| *s)
        .chain(PRELUDE_SOURCES.iter().map(|(_, s)| *s))
        .chain(OPTIONAL_MODULES.iter().map(|(_, _, s)| *s))
}

/// Evaluate the embedded standard library into `env`.
///
/// This is called by [`Environment::with_stdlib`]; call it directly if you want
/// to load the stdlib into an environment you already have.
///
/// Behavior-unchanged (issue #256): this evaluates exactly the same files in
/// exactly the same order as before REQUIRE/PROVIDE existed. The only
/// addition is bookkeeping, interleaved file-by-file: immediately after an
/// `OPTIONAL_MODULES` file's forms finish evaluating, it is marked
/// REQUIRE-loaded (bypassing resolution/eval/PROVIDE-checking -- see
/// `$require-mark-loaded!`). This must happen inline, not in one pass after
/// the whole loop, because some stdlib files themselves call `(require
/// 'name)` for an earlier optional file (30-text.lisp requires 'modules;
/// 99-help-data.lisp requires 'help-system) -- without interleaved marking
/// that `require` call would redundantly re-evaluate the dependency a
/// second time instead of seeing it already loaded.
pub fn load_stdlib(env: &Shared<Environment>) -> Result<(), LispError> {
    load_stdlib_files(env, |_| true)
}

/// The files of the core world ([`Environment::with_core`], for embedders):
/// the Prelude, records (`condensation`), modules, variants, the type table
/// and protocols. The standard startup is the Prelude alone, so a program loads
/// the rest with `(require 'name)`.
pub const CORE_FILES: &[&str] = &[
    "00-core.lisp",
    "01-list.lisp",
    "02-cxr.lisp",
    "03-meta.lisp",
    "04-predicates.lisp",
    "05-math.lisp",
    "06-require.lisp",
    "08-vau.lisp",
    "12-control.lisp",
    "13-functional.lisp",
    "14-strings.lisp",
    "15-sets-hash.lisp",
    "16-conditions.lisp",
    "17-arrays.lisp",
    "18-format.lisp",
    "21-cl-compat.lisp",
    "46-hm-check.lisp",
    "20-condensation.lisp",
    "27-modules.lisp",
    "25-variants.lisp",
    "28-types.lisp",
    "29-protocols.lisp",
];

/// Evaluate the core world's files (see [`CORE_FILES`]) into `env`, in the
/// stdlib's load order, marking the requirable ones loaded.
pub fn load_core(env: &Shared<Environment>) -> Result<(), LispError> {
    load_stdlib_files(env, |f| CORE_FILES.contains(&f))
}

fn load_stdlib_files(
    env: &Shared<Environment>,
    include: impl Fn(&str) -> bool,
) -> Result<(), LispError> {
    let _embedded = boot::EmbeddedLoad::enter();
    for (filename, src) in STDLIB_SOURCES.iter().filter(|(f, _)| include(f)) {
        let exprs = reader::read_all(src, env)
            .map_err(|e| LispError::Generic(format!("stdlib parse error in {filename}: {e}")))?;
        for expr in exprs {
            evaluator::eval(&expr, env)
                .map_err(|e| LispError::Generic(format!("stdlib eval error in {filename}: {e}")))?;
        }
        if let Some((name, _, _)) = OPTIONAL_MODULES.iter().find(|(_, f, _)| f == filename) {
            let mark =
                format!("($require-mark-loaded! (quote {name}) \"embedded (stdlib {filename})\")");
            eval_str(&mark, env).map_err(|e| {
                LispError::Generic(format!(
                    "stdlib require-registry bookkeeping failed for {filename}: {e}"
                ))
            })?;
        }
    }
    mark_prelude_loaded(env)?;
    env.register_stdlib_intrinsics();
    env.fix_operators();
    Ok(())
}

/// `prelude` is a library name for the files of [`PRELUDE_SOURCES`] together,
/// so `(require 'prelude)` is a no-op wherever they are loaded.
fn mark_prelude_loaded(env: &Shared<Environment>) -> Result<(), LispError> {
    // `protocols` was a library of its own, and programs still require it.
    for name in ["PRELUDE", "PROTOCOLS"] {
        eval_str(
            &format!("($require-mark-loaded! (quote {name}) \"embedded (prelude)\")"),
            env,
        )
        .map_err(|e| LispError::Generic(format!("prelude require bookkeeping failed: {e}")))?;
    }
    Ok(())
}

/// Evaluate the Prelude (see `PRELUDE_SOURCES`) into `env`.
///
/// This is called by [`Environment::with_prelude`]; call it directly if you
/// want to load just the Prelude into an environment you already have.
pub fn load_prelude(env: &Shared<Environment>) -> Result<(), LispError> {
    let _embedded = boot::EmbeddedLoad::enter();
    for (filename, src) in PRELUDE_SOURCES {
        let exprs = reader::read_all(src, env)
            .map_err(|e| LispError::Generic(format!("prelude parse error in {filename}: {e}")))?;
        for expr in exprs {
            evaluator::eval(&expr, env).map_err(|e| {
                LispError::Generic(format!("prelude eval error in {filename}: {e}"))
            })?;
        }
    }
    mark_prelude_loaded(env)?;
    env.register_stdlib_intrinsics();
    env.fix_operators();
    Ok(())
}

/// Embedder API (issue #256): trigger `(require 'name)` from Rust, without
/// writing Lisp source. Equivalent to `env.require_module(name)` in the
/// epic's stated embedding surface; a free function taking `env` explicitly
/// to match this crate's existing convention ([`load_file`], [`load_stdlib`]).
///
/// `"prelude"` also works on an environment without `REQUIRE`, such as
/// [`Environment::naked`]: it loads the Prelude.
pub fn require_module(name: &str, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    if name.eq_ignore_ascii_case("prelude") && eval_str("(boundp 'require)", env)? == LispVal::Nil {
        load_prelude(env)?;
    }
    eval_str(&format!("(require (quote {name}))"), env)
}

/// Embedder API (issue #256): the module names currently REQUIRE-loaded in
/// `env`, in no particular order. Equivalent to `env.loaded_modules()` in
/// the epic's stated embedding surface.
pub fn loaded_modules(env: &Shared<Environment>) -> Vec<String> {
    match eval_str("(loaded-modules)", env) {
        Ok(list) => list
            .as_list_vec()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| match v {
                LispVal::Symbol(ref s) => Some(s.borrow().name.clone()),
                _ => None,
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Evaluate a single s-expression string, returning the typed value.
///
/// The input must contain exactly one form; use [`eval_all`] for programs with
/// multiple top-level forms.
pub fn eval_str(src: &str, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    // Reader errors are already self-describing ("parse error at line L,
    // column C: ..."), so no extra prefix is added here. The nesting-depth
    // limit comes from the environment (issue #270): the eval entry points
    // are documented to run under `with_large_stack`, where `with_stdlib`'s
    // generous limit is safe.
    let form = reader::read_with_depth_limit(src, env, env.reader_depth_limit())
        .map_err(LispError::Generic)?;
    evaluator::eval(&form, env)
}

/// Evaluate all s-expressions in `src` and return the results.
///
/// Expressions are evaluated in order; if any expression fails the error is
/// returned immediately and subsequent expressions are not evaluated.
pub fn eval_all(src: &str, env: &Shared<Environment>) -> Result<Vec<LispVal>, LispError> {
    let forms = reader::read_all_with_depth_limit(src, env, env.reader_depth_limit())
        .map_err(LispError::Generic)?;
    forms
        .iter()
        .map(|form| evaluator::eval(form, env))
        .collect()
}

/// Host fast-call API (issue #423): invoke a Lisp function directly from Rust
/// without building source text or driving the reader/printer.
///
/// `name` is case-normalized (uppercased, matching how the reader interns
/// symbols) and resolved to its **current** binding in `env`; `args` are
/// applied as already-evaluated values. Compare [`eval_str`], which for a
/// call like this must build a source string, run the full reader, evaluate,
/// then (if the caller also prints) run the printer — `call_function` skips
/// all of that and reuses the exact application path `(funcall name
/// args...)` would take, including any TCO trampolining inside the callee's
/// body. Measured on `benchmarks/embedder`: ~4x faster than `eval_str` for a
/// trivial call (the A1→A2.5 rungs; see that benchmark's README for the full
/// ladder, including where a typed/NATIVE `defun*` via `jit_call` lands).
///
/// `MACRO`/`VAU`/`FEXPR` values are rejected with a clear error: their
/// calling convention takes *unevaluated* argument forms (raw ASTs, not
/// values), and this API has no source text to give them unevaluated — call
/// them via [`eval_str`]/[`eval_all`] instead.
///
/// As with `eval_str`, running this under [`with_large_stack`] (so deep
/// non-tail recursion in the callee doesn't overflow the native stack) is
/// the caller's responsibility.
///
/// For repeated calls to the same name, prefer [`fn_handle`] +
/// [`FnHandle::call`] to skip the name lookup on every call.
pub fn call_function(
    name: &str,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let upper = name.to_uppercase();
    let func = env
        .get(&upper)
        .ok_or_else(|| unbound_fn_error(&upper, env))?;
    evaluator::apply_evaluated(&upper, &func, args, env)
}

/// A pinned function name (issue #423), created by [`fn_handle`]. Repeated
/// [`FnHandle::call`]s skip the string hash/intern that [`call_function`]
/// pays on every call.
///
/// A handle pins the **name**, not the value bound to it at creation time —
/// it is a name pin, not a closure pin. `call` re-resolves the symbol's live
/// binding on every call, so redefining the function between calls (e.g.
/// reloading a script, or a REPL redefinition) is picked up automatically.
///
/// Creating a handle for a name with no current binding fails immediately at
/// [`fn_handle`] (early failure — a typo is caught at setup time, e.g. once
/// per level load, rather than silently deferred to the first frame of a
/// game loop). If the name becomes bound later, that failed call has not
/// produced a handle to retry with; call [`fn_handle`] again once the name
/// is bound.
#[derive(Debug, Clone)]
pub struct FnHandle {
    symbol: Shared<SharedCell<Symbol>>,
    name: String,
}

/// Create a [`FnHandle`] pinning `name` (case-normalized: uppercased) in
/// `env`. Errors if `name` has no current binding in `env` — see
/// [`FnHandle`]'s docs for why creation, not `call`, is where unbound names
/// are caught.
pub fn fn_handle(name: &str, env: &Shared<Environment>) -> Result<FnHandle, LispError> {
    let upper = name.to_uppercase();
    let symbol = env.intern_symbol(&upper);
    if env.resolve(&symbol).is_none() {
        return Err(unbound_fn_error(&upper, env));
    }
    Ok(FnHandle {
        symbol,
        name: upper,
    })
}

impl FnHandle {
    /// Apply this handle's function to `args`, re-resolving the live binding
    /// in `env` first (see [`FnHandle`]'s docs on redefinition).
    ///
    /// `env` need not be the exact environment `fn_handle` was created from:
    /// resolution falls back to a name-based lookup in `env`'s own symbol
    /// table when the pinned symbol is foreign to it — the same
    /// cross-namespace path [`Environment::resolve`] already uses for
    /// first-class environments.
    pub fn call(&self, args: &[LispVal], env: &Shared<Environment>) -> Result<LispVal, LispError> {
        let func = env
            .resolve(&self.symbol)
            .ok_or_else(|| unbound_fn_error(&self.name, env))?;
        evaluator::apply_evaluated(&self.name, &func, args, env)
    }
}

/// Extract a raw native entry point for a NATIVE leaf `defun*` kernel
/// (issue #424): a [`NativeFnHandle`](jit::entry::NativeFnHandle) that invokes
/// the JIT-compiled machine code directly — no boxing, no membrane
/// type-conversion, no dispatch — for a per-sample host hot loop (e.g. marching
/// cubes over a Lisp SDF).
///
/// `name` is case-normalized (uppercased) and resolved in `env`'s typed-JIT
/// registry. The returned handle pins the *specific* native edition current at
/// extraction time (an `Arc` snapshot): a later redefinition of the Lisp
/// function neither invalidates nor redirects it — it keeps running the
/// snapshot, and the host re-extracts (and can compare
/// [`NativeFnHandle::generation`](jit::entry::NativeFnHandle::generation)
/// against [`Environment::jit_generation`]) when it cares.
///
/// Extraction is restricted to **leaf** kernels with a **raw-scalar**
/// signature (`int64`/`float64`/`bool` params and return); see
/// [`jit::Jit::native_entry`] for the exact rules and error messages. A
/// raw-entry call is **unmetered** (no fuel) and does **not** propagate
/// `OVERFLOW`/`DIV0`/index conditions into the Lisp condition system — check
/// [`NativeFnHandle::last_error`](jit::entry::NativeFnHandle::last_error) after
/// a call instead.
#[cfg(feature = "jit")]
pub fn native_entry(
    name: &str,
    env: &Shared<Environment>,
) -> Result<jit::entry::NativeFnHandle, String> {
    env.jit_native_entry(name)
}

/// Shared `"unbound variable: ..."` error construction for [`call_function`]
/// and [`fn_handle`]/[`FnHandle::call`], routed through the same
/// did-you-mean/CL-ism teaching suffix as the evaluator's own unbound-symbol
/// error (`teaching_errors::teaching_suffix`) so fast-call errors read
/// identically to the equivalent `eval_str` failure.
fn unbound_fn_error(name: &str, env: &Shared<Environment>) -> LispError {
    let suffix = boot::unbound_suffix(name, env);
    LispError::native(
        ConditionClass::UnboundVariable,
        format!("unbound variable: {name}{suffix}"),
    )
}

/// Evaluate a single line for REPL display, returning a printable string.
///
/// This is a thin wrapper over [`eval_str`] for use in the REPL; host code
/// should prefer [`eval_str`] or [`eval_all`] to get typed results.
pub fn eval_line(line: &str, env: &Shared<Environment>) -> String {
    match eval_str(line, env) {
        Ok(result) => printer::print(&result),
        Err(e) => format_error_with_backtrace(&e, env),
    }
}

/// Format an evaluation error for a TOPLEVEL report: the error message plus
/// the backtrace of named frames the unwind left behind (innermost first),
/// consuming those frames. Errors with no named frames (a direct toplevel
/// mistake) format exactly as before.
///
/// Runs of identical adjacent frames print once with a count (issue #520):
/// `F (×9998) ← MAIN`.
pub fn format_error_with_backtrace(e: &LispError, env: &Shared<Environment>) -> String {
    let trace = evaluator::core::bt_capture_runs(0, env);
    let msg = format!("{e}");
    if trace.is_empty() {
        msg
    } else {
        let frames: Vec<String> = trace
            .into_iter()
            .map(|(name, n)| {
                if n == 1 {
                    name
                } else {
                    format!("{name} (\u{d7}{n})")
                }
            })
            .collect();
        format!("{msg}\n  in: {}", frames.join(" \u{2190} "))
    }
}

fn proper_list_to_vec(list: &LispVal, context: &str) -> Result<Vec<LispVal>, LispError> {
    let mut out = Vec::new();
    let mut current = list;
    while let LispVal::Cons(cell) = current {
        let car = &cell.car;
        let cdr = &cell.cdr;
        out.push(car.clone());
        current = cdr;
    }
    if *current != LispVal::Nil {
        return Err(LispError::Generic(format!(
            "{context}: arguments must be a proper list, got tail {}",
            err_val_display(current)
        )));
    }
    Ok(out)
}

fn include_target(form: &LispVal) -> Result<Option<String>, LispError> {
    let LispVal::Cons(cell) = form else {
        return Ok(None);
    };
    let car = &cell.car;
    let cdr = &cell.cdr;
    let LispVal::Symbol(sym) = car else {
        return Ok(None);
    };
    if sym.borrow().name != "INCLUDE" {
        return Ok(None);
    }

    let args = proper_list_to_vec(cdr, "include")?;
    if args.len() != 1 {
        return Err(LispError::Generic(
            "include requires exactly one string path".to_string(),
        ));
    }
    match &args[0] {
        LispVal::String(path) => Ok(Some(path.to_string())),
        other => Err(LispError::Generic(format!(
            "INCLUDE: expected a string path, got {}",
            err_val_display(other)
        ))),
    }
}

fn resolve_include_path(parent_file: &Path, include: &str) -> PathBuf {
    let include_path = Path::new(include);
    if include_path.is_absolute() {
        return include_path.to_path_buf();
    }
    parent_file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(include_path)
}

fn load_file_inner(
    path: &Path,
    env: &Shared<Environment>,
    include_stack: &mut Vec<PathBuf>,
) -> Result<(), LispError> {
    let cycle_key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if include_stack.iter().any(|p| p == &cycle_key) {
        let mut chain = include_stack
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>();
        chain.push(cycle_key.display().to_string());
        return Err(LispError::Generic(format!(
            "include cycle detected: {}",
            chain.join(" -> ")
        )));
    }

    let display_path = path.display().to_string();
    let content = fs::read_to_string(path)
        .map_err(|e| LispError::Generic(format!("Failed to read file {display_path}: {e}")))?;
    evaluator::core::charge_kernel_fuel_n(content.len().div_ceil(32) as u64)?;

    // Parse and evaluate incrementally (issue #239): forms before an error
    // still take effect, and both parse and eval errors report the file,
    // line, and column of the offending form instead of discarding the whole
    // file with no position.
    include_stack.push(cycle_key);
    let result = (|| {
        let src = reader::strip_shebang(&content);
        let mut rest = src;
        loop {
            rest = reader::skip_ws(rest);
            let form_offset = src.len() - rest.len();
            match reader::read_next_with_depth_limit_in_source(
                src,
                form_offset,
                rest,
                env,
                env.reader_depth_limit(),
            ) {
                Ok(None) => return Ok(()),
                Ok(Some((expr, rem))) => {
                    let step = if let Some(include) = include_target(&expr)? {
                        let include_path = resolve_include_path(path, &include);
                        load_file_inner(&include_path, env, include_stack)
                    } else {
                        evaluator::eval(&expr, env).map(|_| ())
                    };
                    match step {
                        Ok(()) => rest = rem,
                        Err(e) => {
                            let (line, col) = reader::position_of(src, form_offset);
                            return Err(
                                e.map_message(|msg| format!("{display_path}:{line}:{col}: {msg}"))
                            );
                        }
                    }
                }
                Err((offset, detail)) => {
                    let anchor = reader::error_anchor(src, form_offset, offset, &detail);
                    let (line, col) = reader::position_of(src, anchor);
                    return Err(LispError::Generic(format!(
                        "{display_path}:{line}:{col}: parse error: {detail}"
                    )));
                }
            }
        }
    })();
    include_stack.pop();
    result
}

/// Load and evaluate a single Lisp source file.
///
/// Reads the file at `path`, parses all top-level expressions, and evaluates
/// them in `env` in order.  The `READ-FS` capability must be enabled in `env`
/// for the Lisp builtin `(LOAD-FILE path)` to call this; Rust host code can
/// call it directly regardless of feature flags.
///
/// # Errors
///
/// Returns the first parse or evaluation error encountered, prefixed with
/// `path:line:column`.  Forms **before** the error have already been
/// evaluated and stay in effect; subsequent forms are not evaluated.
pub fn load_file(path: &str, env: &Shared<Environment>) -> Result<(), LispError> {
    load_file_inner(Path::new(path), env, &mut Vec::new())
}

/// Load and evaluate all `*.lisp` files in a directory, sorted by name.
///
/// Files are sorted by filename, so numeric prefixes (`00-core.lisp`,
/// `01-list.lisp`, …) control load order.  Subdirectories are ignored.
///
/// # Errors
///
/// Returns the first error from any file; subsequent files are not loaded.
pub fn load_directory(path: &str, env: &Shared<Environment>) -> Result<(), LispError> {
    let entries = std::fs::read_dir(path)
        .map_err(|e| LispError::Generic(format!("Failed to read directory {path}: {e}")))?;

    let mut files: Vec<_> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let path = entry.path();
            path.is_file() && path.extension().is_some_and(|ext| ext == "lisp")
        })
        .collect();

    files.sort_by_key(|entry| entry.file_name());

    for entry in files {
        load_file(&entry.path().to_string_lossy(), env)?;
    }
    Ok(())
}

/// Run a minimal read-eval-print loop over `in_stream`/`out_stream`.
///
/// Reads one line at a time, evaluates it, and writes the result.  Used by
/// tests and simple embeddings that don't need rustyline's history and
/// completion.  For the interactive REPL, see the `lamedh-cli` crate.
pub fn repl_loop<R: BufRead, W: Write>(
    in_stream: &mut R,
    out_stream: &mut W,
) -> std::io::Result<()> {
    let env = Environment::new_with_builtins();
    loop {
        let mut line = String::new();
        let bytes_read = in_stream.read_line(&mut line)?;

        if bytes_read == 0 {
            // End of stream
            break;
        }

        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }

        let output = eval_line(line, &env);
        writeln!(out_stream, "{output}")?;
        out_stream.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tcp_port_tests {
    use super::PortObj;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn a_tcp_port_has_nagle_off() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let port = PortObj::tcp_stream("test", stream);
        assert!(port.with_tcp_stream("nodelay", |s| s.nodelay()).unwrap());
    }
}

#[cfg(test)]
mod hash_worklist_tests {
    //! #820: `Hash for LispVal` walks Struct fields, Error data and
    //! Wrapped/Unwrapped inner on an explicit worklist. These tests pin the
    //! two things the rewrite must preserve: the exact byte stream the old
    //! recursion emitted (so hash values are unchanged at every depth), and
    //! stack safety at depths that used to overflow the native stack.
    use super::*;
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    /// The pre-#820 recursive impl, transcribed for comparison. Flat arms
    /// delegate to the new impl (their code is unchanged); the three arms
    /// the worklist replaced recurse here exactly as they used to.
    fn old_hash<H: Hasher>(v: &LispVal, state: &mut H) {
        match v {
            LispVal::Struct(s) => {
                s.type_name.hash(state);
                s.fields.hash(state);
            }
            LispVal::Error(e) => {
                e.message.hash(state);
                old_hash(&e.data, state);
            }
            LispVal::Wrapped(inner) | LispVal::Unwrapped(inner) => old_hash(inner, state),
            flat => flat.hash(state),
        }
    }

    /// Captures the exact byte stream a hash emits: every provided `Hasher`
    /// method defaults through `write`.
    #[derive(Default)]
    struct Recording {
        log: Vec<u8>,
    }

    impl Hasher for Recording {
        fn finish(&self) -> u64 {
            0
        }
        fn write(&mut self, bytes: &[u8]) {
            self.log.extend_from_slice(bytes);
        }
    }

    fn stream_of(f: impl FnOnce(&mut Recording)) -> Vec<u8> {
        let mut rec = Recording::default();
        f(&mut rec);
        rec.log
    }

    fn struct_val(name: &str, fields: Vec<LispVal>) -> LispVal {
        LispVal::Struct(Shared::new(StructObj::new(name, fields)))
    }

    fn nested_struct(depth: usize) -> LispVal {
        let mut v = LispVal::Nil;
        for _ in 0..depth {
            v = struct_val("SOME", vec![v]);
        }
        v
    }

    fn error_val(data: LispVal) -> LispVal {
        LispVal::Error(Shared::new(ErrorObj {
            message: "boom".to_string(),
            data,
            class: None,
        }))
    }

    /// A chain alternating the three recursive arms, `depth` levels deep.
    fn nested_mixed(depth: usize) -> LispVal {
        let mut v = LispVal::Nil;
        for i in 0..depth {
            v = match i % 3 {
                0 => struct_val("SOME", vec![v]),
                1 => error_val(v),
                _ => LispVal::Wrapped(Shared::new(v)),
            };
        }
        v
    }

    fn battery() -> Vec<LispVal> {
        let list = |depth: usize| {
            let mut v = LispVal::Nil;
            for _ in 0..depth {
                v = LispVal::cons(v, LispVal::Nil);
            }
            v
        };
        vec![
            LispVal::Nil,
            LispVal::Number(42),
            LispVal::Float(1.5),
            list(1),
            list(5),
            struct_val("POINT", vec![LispVal::Number(1), LispVal::Number(2)]),
            nested_struct(1),
            nested_struct(2),
            nested_struct(5),
            nested_struct(50),
            // A struct whose field is a list whose element is a struct.
            struct_val("WRAP", vec![LispVal::cons(nested_struct(3), LispVal::Nil)]),
            error_val(LispVal::Nil),
            error_val(nested_struct(3)),
            error_val(error_val(nested_struct(2))),
            LispVal::Wrapped(Shared::new(nested_struct(2))),
            LispVal::Unwrapped(Shared::new(list(3))),
            nested_mixed(30),
            struct_val(
                "MIX",
                vec![
                    error_val(nested_struct(2)),
                    LispVal::Wrapped(Shared::new(list(2))),
                    nested_struct(4),
                    LispVal::Number(7),
                ],
            ),
        ]
    }

    #[test]
    fn worklist_emits_the_same_stream_as_the_old_recursion() {
        for v in battery() {
            let old = stream_of(|rec| old_hash(&v, rec));
            let new = stream_of(|rec| v.hash(rec));
            assert_eq!(old, new, "stream differs for {v:?}");
            let mut old_h = DefaultHasher::new();
            old_hash(&v, &mut old_h);
            assert_eq!(
                hash_code(&v),
                old_h.finish() as i64,
                "hash_code differs for {v:?}"
            );
        }
    }

    #[test]
    fn deep_records_hash_on_a_small_stack() {
        // 300,000 nested records: the old recursion needed ~100 MiB of
        // native stack and aborted; the worklist needs a few frames.
        let small = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let deep = nested_struct(300_000);
                let h = hash_code(&deep);
                // Dropping a deep record chain still recurses (a separate,
                // pre-existing gap); keep this test about hashing.
                std::mem::forget(deep);
                h
            })
            .unwrap()
            .join()
            .unwrap();
        let expected = with_large_stack(|| {
            let deep = nested_struct(300_000);
            let mut h = DefaultHasher::new();
            old_hash(&deep, &mut h);
            h.finish() as i64
        });
        assert_eq!(small, expected);
    }

    #[test]
    fn deep_mixed_chains_hash_on_a_small_stack() {
        let small = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let deep = nested_mixed(100_000);
                let h = hash_code(&deep);
                std::mem::forget(deep);
                h
            })
            .unwrap()
            .join()
            .unwrap();
        let expected = with_large_stack(|| {
            let deep = nested_mixed(100_000);
            let mut h = DefaultHasher::new();
            old_hash(&deep, &mut h);
            h.finish() as i64
        });
        assert_eq!(small, expected);
    }
}
