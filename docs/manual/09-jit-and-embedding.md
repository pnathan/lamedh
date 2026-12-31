# 9. The Typed JIT and Embedding

This chapter has two parts. §§9.1–9.7 cover how Lamedh runs your code
faster without you asking it to: the tiers between "tree-walked" and
"native machine code," how to read the checker's verdict on a function and
ask it why a function landed where it did, and the guarantees that hold
across every tier. §§9.8–9.14 cover the other side of "embeddable":
linking `lamedh` into a Rust program, handing it Lisp source, granting it
capabilities, and getting typed values back out.

## 9.1 Three Tiers, One Semantics

Every `defun` in Lamedh ends up running in one of three ways:

1. **Tree-walked.** The evaluator recurses over the s-expression directly.
   The universal fallback — anything is tree-walkable, including macros,
   fexprs, `vau`, and code touching `eval` or `the-environment`.
2. **Typed, closure-compiled.** The body type-checks under Hindley-Milner
   inference to a monomorphic scalar/array signature and gets lowered to a
   tree of boxed Rust closures (`jit/runtime.rs`) that skip the tag
   dispatch and environment-chain walk of the evaluator but still run as
   ordinary Rust calls — no machine code emitted. What you get from a
   `--no-default-features` build.
3. **Typed, natively compiled.** Same type-checked core, lowered through
   Cranelift to actual machine code. What the default build (the `jit`
   Cargo feature) gives you when a function qualifies.

Tiers 2 and 3 are both reached through the same mechanism: a **one-door**
policy. You never ask for compilation explicitly for a plain `defun` — every
`defun` quietly *attempts* typed compilation the moment it's defined. If
inference succeeds and the result is a monomorphic scalar/array signature,
you silently get tier 2 or 3. If it doesn't, the function stays tier 1 and
nothing is printed — a function that can't be typed is not an error, it's
just dynamic. The project's shorthand for this is "types are weather, not
architecture": they inform how fast your code runs, not whether it runs.

## 9.2 Reading the Verdict: `see-type`

`(see-type 'name)` reports exactly what happened to a function, as data:

```lisp
; doc-test: native
(defun od-sq (x) (* x (* x 1)))
(see-type 'od-sq)
; => (TYPED (-> (INT64) INT64) COMPILED)
```

`COMPILED` means tier 3: this is running as native code. Under a
`--no-default-features` build, or for functions the native backend can't
yet lower, the same typed verdict instead reads `INTERPRETED` — tier 2, the
closure backend.

A function whose body genuinely can't be pinned to one numeric kind stays
tier 1, reported as `CHECKED`:

```lisp
; doc-test: native
(defun od-first (l) (car l))
(see-type 'od-first)
; => (CHECKED (FORALL (A) (-> ((LIST A)) A)))
```

`od-first` still type-checks — the checker proves a polymorphic scheme for
it — but a polymorphic `LIST A -> A` has no single unboxed representation
to compile to, so it runs through the ordinary evaluator and still
*works*, identically to any other function: `(od-first '(7 8))` => `7`.

The full verdict vocabulary is structured as data so you can pattern-match
on it programmatically (`lib/20-condensation.lisp` builds a classifier on
exactly this shape):

| Verdict | Meaning |
|---|---|
| `(TYPED sig COMPILED)` | Monomorphic, native machine code (tier 3). |
| `(TYPED sig INTERPRETED)` | Monomorphic, typed closure backend (tier 2). |
| `(CHECKED scheme)` | Type-checks, but polymorphic or otherwise not compile-eligible; tree-walked (tier 1). |
| `(DECLARED scheme)` | An axiom asserted via `declare-type!`, trusted at call sites but not derived from a body (row-typed concept accessors use this). |
| `(TYPE-ERROR msg)` | The body doesn't type-check at all; still runs (Lamedh doesn't reject ill-typed `defun`s), just never attempts compilation. |
| `(DYNAMIC reason)` | Not a plain lambda — variadic, a macro, a fexpr, etc. — outside the typed island entirely. |

In a scheme, `(NUM A)` after the type limits `A` to numbers. `ANY` marks
what the checker does not know: `CHECKED` makes no promise about a value of
type `ANY`, nor about an operation that uses one. A variable that is assigned
values of different types, or that an `eval` or an operative in its scope may
assign, is `ANY` throughout; an `eval` reached through another name is not
recognized.

`see-source` shows you the original, uncompiled definition regardless of
tier — compilation never destroys the source form used for introspection:

```lisp
(defun od-dbl (x) (* x 2))
(see-source 'od-dbl)
; => (LAMBDA (X) (* X 2))
```

## 9.3 Asking Why: `explain-compile`

`see-type` tells you which tier a function landed on. `(explain-compile
'name)` answers the follow-up question — *why not a higher tier* — as the
same kind of structured data, but with a concrete, actionable `BLOCKER`
string instead of a shrug. Asking is always side-effect-free: explaining
never installs a compiled edition, even when the answer is "it would
compile fine."

A function that already compiled reports its tier and signature:

```lisp
; doc-test: native
(defun inc (x) (+ x 1))
(explain-compile 'inc)
; => ((TIER . COMPILED) (SIGNATURE -> (INT64) INT64))
```

An ambiguous body — `(* x x)` alone doesn't pin `x` to a numeric kind —
reports `CHECKED` plus the inferred scheme plus a blocker naming the
operator the codegen path actually choked on:

```lisp
; doc-test: native
(defun sq (x) (* x x))
(explain-compile 'sq)
; => ((TIER . CHECKED) (SCHEME FORALL (A) (-> (A) A) (NUM A)) (BLOCKER . "`*`: cannot infer operand type"))
```

List-typed code is `CHECKED` for a structural reason instead — there's a
sound polymorphic scheme, it's just not compileable to a fixed unboxed
layout:

```lisp
; doc-test: native
(defun hd (xs) (car xs))
(explain-compile 'hd)
; => ((TIER . CHECKED) (SCHEME FORALL (A) (-> ((LIST A)) A)) (BLOCKER . "builtin `CAR` is not supported in compiled code"))
```

A `(declare (no-compile))` pin shows up as its own blocker text, so
"can't compile" and "chose not to" are never confused for each other:

```lisp
; doc-test: native
(defun pinned (x) (declare (no-compile)) (+ x 1))
(explain-compile 'pinned)
; => ((TIER . CHECKED) (SCHEME -> (INT64) INT64) (BLOCKER . "pinned to the interpreter by (declare (no-compile)) / declaim"))
```

Variadic functions, macros, fexprs, and anything else that isn't a plain
lambda are `DYNAMIC` — they never entered the typed island to begin with:

```lisp
; doc-test: native
(defun vary (&rest xs) xs)
(explain-compile 'vary)
; => ((TIER . DYNAMIC) (BLOCKER . "variadic or not a plain lambda"))
```

And a body that doesn't type-check at all reports `TYPE-ERROR` with the
checker's own message as the blocker. The checker got stricter in 0.3 —
`(+ "a" "b")` is a type error now, not silently tolerated — so this
verdict is easier to hit by accident than it used to be:

```lisp
; doc-test: native
(defun broken (x) (car (+ x 1)))
(explain-compile 'broken)
; => ((TIER . TYPE-ERROR) (BLOCKER . "`car` expects a list, got Int64"))
```

The side-effect-free guarantee matters most for the eligible-but-uncompiled
case. A `lambda` bound with `def` never passes through the `defun` one-door
hook, so nothing has attempted to compile it yet — but `explain-compile`
still runs the checker and codegen path far enough to answer, without
installing a typed edition or touching the binding:

```lisp
; doc-test: native
(def plain (lambda (x) (+ x 1)))
(explain-compile 'plain)
; => ((TIER . CHECKED) (SCHEME -> (INT64) INT64) (BLOCKER . "none — natively compileable; (jit-optimize name) installs it"))
(plain 4)
; => 5
```

Calling `(explain-compile 'plain)` again returns the identical alist, and
`plain` is still the plain, uncompiled lambda it started as — `explain-compile`
reports eligibility, `jit-optimize` (§9.4) is what installs it.

### The one-shot trio: `signature`, `compiled-p`, `why-not-typed`

`see-type` and `explain-compile` return structured verdicts you pattern-match
on. For the common interactive question — *I wrote a `defun*`; did it
compile, and if not, why?* — three builtins added in 0.4.0 answer directly,
each taking one quoted symbol:

- `(signature 'fn)` — the inferred type as a readable sexpr, or `nil` for an
  untyped function.
- `(compiled-p 'fn)` — the tier it will actually run on: `NATIVE`, `CLOSURE`,
  or `nil` (a plain interpreted function). Under `--no-default-features` a
  typed function is always `CLOSURE`.
- `(why-not-typed 'fn)` — for a `defun*` that fell back to a plain lambda, the
  concrete inference-failure reason recorded at the fallback site, or `nil` if
  the function is currently typed.

The workflow: define with `defun*`, check `compiled-p`, and if it came back
`nil` ask `why-not-typed` for the reason, then add the annotation it points
at.

```lisp
; doc-test: native
(defun* add ((x int64) (y int64)) (+ x y))
(compiled-p 'add)
; => NATIVE
(signature 'add)
; => (INT64 INT64 -> INT64)

(defun* mk (a b) (cons a b))
(compiled-p 'mk)
; => ()
(why-not-typed 'mk)
; => "builtin `CONS` is not supported in compiled code"
```

`mk` builds a cons, which has no unboxed layout, so `defun*` silently kept it
a plain lambda; `why-not-typed` names exactly what defeated inference. These
three answer the same questions `see-type`/`explain-compile` do, in a form
meant for a quick REPL check rather than programmatic dispatch.

## 9.4 What Compiles and What Doesn't

The typed island covers **monomorphic scalar and array code**: integers,
floats, chars, and arrays of those, with arithmetic, comparisons, bitwise
ops, the float intrinsics (`sqrt`, `floor`, `sin`, …), `if`, `let`,
sequencing, and self/mutual recursion. As of 0.4.0 it also compiles
**imperative loops** natively — `while`, `for` (bounded, inclusive), and
`setq` on a local slot — so a counting loop with a mutable accumulator runs
as a native loop with a branch-on-zero test rather than falling back to the
tree-walker. A `setq` targeting a dynamic or global variable still can't
compile (that whole function stays interpreted); loop `for` counter overflow
silently breaks the loop, matching the tree-walker.

Several 0.4.0 codegen improvements apply underneath, with no source change
and no effect on results — they only make qualifying functions faster:

- **Inlining.** A small (under 30 Core nodes), non-recursive, already-defined
  callee is spliced into its caller at compile time; redefining the callee
  recompiles every inliner.
- **Stack allocation.** A constant-size array or struct (up to 4096 elements)
  that provably does not escape the function is allocated on the native stack
  instead of the call arena.
- **Contiguous array-of-records.** An `(array Struct)` whose struct has only
  scalar fields is stored inline with stride addressing, so `(field (aref a
  i))` is one index calculation rather than a pointer chase — when a
  whole-body safety analysis proves every use is safe, falling back to the
  general layout otherwise.
- **Write-back elision.** A typed array parameter the function provably never
  writes through skips the O(n) copy-back at the membrane.
- **Zero-copy typed arrays.** A `typed-array` (Chapter 3) whose element type
  matches the parameter crosses the membrane by pointer, with no copy in and
  no copy out, so in-place writes are shared with the caller.

It does not cover:

- **Lists.** `car`/`cdr`/`cons` and anything built on them stay `CHECKED`
  and tree-walked — `od-first` above is the example. Lists have no fixed
  unboxed layout the way an `(array int64)` does.
- **Closures over row types and `any`.** Row-polymorphic code (the kind
  `record-ref` derives) and anything bottoming out at the gradual-typing
  top type `any` stays dynamic.
- **Fexprs, `vau`, `eval`, `the-environment`, and create-on-assign `setq`.**
  These touch the interpreter's own machinery and can't be typed at all —
  Wand's triviality result says you can't statically type an operative that
  inspects its own unevaluated operands and calling environment. This is a
  hard boundary, not a missing feature.

For the explicit form, `defun-typed` requires every parameter and the
return type to be given (or inferred) as a monomorphic type up front and
errors if the body doesn't check:

```lisp
; doc-test: native
(defun-typed (dtsq int64) ((x int64)) (* x x))
(see-type 'dtsq)
; => (TYPED (-> (INT64) INT64) COMPILED)
```

`defun*` sits between plain `defun` and `defun-typed`: like `defun`, it
falls back silently to an ordinary lambda when inference is ambiguous, but
like `defun-typed` it accepts explicit type annotations and prints a
compilation note on success:

```lisp
; doc-test: native
(defun* add ((x int64) (y int64)) (+ x y))
; stderr: ; defun* ADD : (X int64) (Y int64) -> int64  [compiled]
(see-type 'add)
; => (TYPED (-> (INT64 INT64) INT64) COMPILED)
```

`(defun* sq (x) (* x x))` with no annotations stays `CHECKED`: `(* x x)`
alone doesn't pin `x` to a numeric kind (consistent with both `int64` and
`float64`), so inference correctly refuses to guess. A literal, as in
`od-sq` above, or an explicit type annotation resolves the ambiguity.

You can trigger a compilation attempt on an already-defined function
explicitly with `jit-optimize`, which is the mechanism `defun` uses
internally and is safe to call redundantly — it never errors, it just
reports what happened:

```lisp
; doc-test: native
(defun od-first (l) (car l))
(jit-optimize od-first)
; => "OD-FIRST : (forall (a) (-> ((list a)) a))  [checked, dynamic]"
```

## 9.5 Semantics Are Identical Across Tiers

Compilation is a performance decision, never a semantic one: a compiled
function must produce exactly the results, errors, and condition-flag side
effects the tree-walking evaluator would have produced for the same call.
Two places this is easy to get wrong, and where Lamedh has differential
tests pinning the behavior (`tests/test_jit_flag_parity.rs`):

**`mod` is Euclidean, not truncated,** in every tier:

```lisp
(mod -7 3)
; => 2
```

**Integer overflow wraps and sets the `OVERFLOW` flag**, whether the
arithmetic happened in the evaluator or in compiled code:

```lisp
(clear-all-flags)
(defun tadd (x) (+ x 1))
(tadd 9223372036854775807)
; => -9223372036854775808
(flag-set-p 'OVERFLOW)
; => T
```

The one case that looks like it should overflow but doesn't:
`(mod MIN-INT64 -1)` is exactly `0` under Euclidean semantics (unlike
truncated `rem`, which would overflow), and neither tier sets `OVERFLOW`
for it. Division by zero errors identically in both tiers rather than
returning a flag — `(/ 1 0)` and a compiled equivalent both signal
`Division by zero` rather than silently producing `0`. If a compiled
function's result, flags, or error type ever diverge from what
`(declare (no-compile))` on the same body produces, that is a compiler
bug, not an acceptable optimization artifact.

For that reason some code is not compiled. A new array's slots are `()`, which
a machine word cannot represent, so a plain `defun` that makes an array
compiles only if it fills the array before it uses it in any other way, with a
`dotimes` or `for` over its size, or a store at each index of a literal size.
Until the loop ends it may use only the slot at the loop's variable, after
storing it. `explain-compile` gives the reason when a function is not compiled:

```lisp
; doc-test: no-fuel
(defun squares-sum (n)
  (let ((a (make-array n)) (s 0))
    (dotimes (i n) (store a i (* i i)))
    (dotimes (i n) (setq s (+ s (fetch a i))))
    s))
(list (squares-sum 5) (car (see-type 'squares-sum)))
; => (30 TYPED)
(defun unset () (let ((a (make-array 3))) (store a 1 5) (fetch a 0)))
(list (unset) (compiled-p 'unset))
; => (() ())
```

`code-char` returns a string, so a plain `defun` that calls it stays
interpreted too. `defun-typed` is a dialect with its own rules: there an unset
slot reads as 0 and `code-char` gives a byte `char`.

### One recursion limit across tiers

Non-tail recursion is bounded by a recoverable `recursion limit
exceeded` error (tail calls consume no depth in either tier), and since
#820 part 3 the bound is **one counter and one limit shared by both
tiers**:

| Tier | Limit | Counts | Adjustable |
|---|---|---|---|
| Tree-walking evaluator | 50,000 release / 4,000 debug | pending non-tail calls | `lamedh --max-depth N`; Lisp `(set-eval-depth-limit! n)`; Rust `lamedh::set_eval_depth_limit` |
| Compiled (typed JIT) | the same one limit | the same one counter | the same setters (`set_typed_call_depth_limit` is an alias) |

The unit is one *pending non-tail Lisp call*: a lambda, fexpr, vau,
macro-expander or compiled-function call that has not returned and was not
replaced by a tail call. Builtins, special forms and the evaluation of an
argument cost nothing, so `(+ 1 (f (- n 1)))` costs exactly one unit per
level whether the call is direct, through `funcall`, `apply`, `mapcar`, a
`let`, or a wrapping lambda whose tail call enters `f`. One trampoline run
holds at most one unit, taken when it first enters a function body, so tail
calls still run at depth 1. Compiled code shares the one counter: a
compiled function entered from the interpreter starts at the interpreter's
pending count plus one for the entered function, and the root call itself
is refused when that unit would already exceed the limit — so a mixed
recursion fails at exactly the same total depth in every tier, and a
program's result no longer depends on which tier runs it. (On `wasm32`
the host owns the stack and the tiers keep smaller separate limits, 500
interpreted / 200 compiled.)

The limit is per thread. `(eval-depth-limit)` reads it;
`(set-eval-depth-limit! n)` sets it — for both tiers — and returns the
previous value. Lisp code may lower the limit and restore it, but never
raise it past the host's ceiling — the value the host last set
(`--max-depth N` in the CLI, `set_eval_depth_limit` in Rust; 50,000 by
default in release builds, 4,000 in debug builds) — because only the
host knows how large the native stack is:

```lisp
(set-eval-depth-limit! 500)
; => 50000        ; release builds (debug builds default to 4000)
(set-eval-depth-limit! 60000)
; => error SET-EVAL-DEPTH-LIMIT!: limit must be between 1 and 50000 ...
```

The interpreter thread has a 2 GiB stack in release builds (1 GiB in
debug builds) whose bounds are recorded at
startup (`stack::note_stack`, see §9.10), so raising `--max-depth` far
above the default does not abort the process: once less than a reserve of
1 MiB (8 MiB in debug builds) remains, the next `eval` frame signals the
same catchable `resource-exhausted` error — "stack exhausted: recursion
too deep for the host stack; rewrite iteratively" — which `handler-case`
can catch, after which the world keeps working. On a thread whose bounds
were never recorded, only the depth counters above guard recursion.

The error's backtrace collapses runs of identical frames, so runaway
recursion reads `in: F (×9998) ← MAIN` rather than repeating `F`.
`(last-backtrace)` still returns one symbol per frame (at most 64).

## 9.6 Opting Out of Compilation

Sometimes you want a function pinned to the tree-walker — for debugging,
for benchmarking the interpreter itself, or because a fence around it
needs every call instrumented (§9.7). Two ways to declare that:

`(declare (no-compile))` as the first form in a function body pins that
one function:

```lisp
; doc-test: native
(defun od-pin (x) (declare (no-compile)) (* x 2))
(od-pin 21)
; => 42
(see-type 'od-pin)
; => (CHECKED (-> (INT64) INT64))
```

The `declare` form is stripped from the body before the function runs;
`see-type` shows `CHECKED` — it still type-checks, it's just never
compiled — and an explicit `jit-optimize` on it is refused rather than
silently compiling anyway:

```lisp
; doc-test: native
(defun od-pin (x) (declare (no-compile)) (* x 2))
(jit-optimize od-pin)
; => "OD-PIN: compile disabled by declaration"
```

`(declaim (no-compile name1 name2 ...))` pins one or more names *before*
they're defined — the form to reach for at the top of a file:

```lisp
; doc-test: native
(declaim (no-compile od-later))
(defun od-later (x) (+ x 1))
(see-type 'od-later)
; => (CHECKED (-> (INT64) INT64))
```

## 9.7 Compiled Code Under a Fuel Budget

`with-fuel` is a **kernel special form** (chapter 7 has the full
guard-fence story): entering it arms a step counter for its *dynamic
extent*. A helper defined outside the fence but *called* from inside it is
metered too. Compiled code has no counter in it, so a metered call never
runs it. It runs the Lisp source that the function was compiled from, and
costs what that source costs ([fuel.md](../fuel.md) F1). This holds for a
plain `defun` that compiled, for `defun*` and for `defun-typed`:

```lisp
; doc-test: native
(defun-typed (cnt int64) ((n int64)) (if (< n 1) 0 (cnt (- n 1))))
(compiled-p 'cnt)
; => NATIVE
(with-fuel 100 (cnt 5000000))
; => error fuel exhausted (kernel step budget)
(cnt 5000000)
; => 0
```

The results are the same as without a budget: arguments are converted as
the declared types say, a new array starts with zeros, and a call to
another typed function goes to that function. Converting an array, list or
record argument costs its size.

A fence may define typed functions. Their types are checked at once, and
the check costs the size of the form. Nothing is compiled while a budget
is armed. The first call after the fence compiles what was defined in it:

```lisp
; doc-test: native
(with-fuel 1000 (defun-typed (dtsq int64) ((x int64)) (* x x)) (dtsq 7))
; => 49
(dtsq 7)
; => 49
(compiled-p 'dtsq)
; => NATIVE
```

`jit-optimize` declines. It returns the symbol `COMPILE-DISABLED-BY-GUARD`,
and a plain `defun` in a fence stays a plain function:

```lisp
; doc-test: native
(defun od-first (l) (car l))
(with-fuel 1000 (jit-optimize od-first))
; => COMPILE-DISABLED-BY-GUARD
```

## 9.8 Building Without the Native Backend

The default `cargo build` enables the `jit` Cargo feature, pulling in
`cranelift-jit`/`cranelift-module`/`cranelift-codegen`/`cranelift-frontend`
and giving you tier 3 (`COMPILED`). For a smaller build, no JIT'd machine
code in your process, or a platform Cranelift doesn't target, build
without default features:

```bash
cargo build --no-default-features
```

You keep the full typed checker and tier 2 (the closure interpreter):
every `see-type` verdict that would have read `COMPILED` now reads
`INTERPRETED`, and the function still runs, just without native codegen.
Nothing about the Lisp-level API changes — `defun`, `defun*`,
`defun-typed`, `see-type`, `jit-optimize`, `explain-compile` all behave
the same; only the tag on a `TYPED` verdict shifts (`explain-compile`
reports `TYPED-INTERPRETED` in place of `COMPILED` for the same reason).

## 9.9 Embedding Lamedh in a Rust Host

The `lamedh` crate is designed to be linked into another Rust binary as a
scripting or extension layer. The minimal `Cargo.toml`:

```toml
[dependencies]
lamedh = "0.4"
```

That pulls in the default features (`jit` — Cranelift — and `concurrency` —
channels, `spawn`). To skip Cranelift in your host, same as §9.8:

```toml
[dependencies]
lamedh = { version = "0.4", default-features = false }
```

There's also an `arc-val` feature that swaps every `Rc`/`RefCell` in
`LispVal` and `Environment` for `Arc`/`RwLock`-backed equivalents — a
stepping stone toward thread safety, not a complete one (`SharedState`
still holds a plain `Cell<bool>`, so `LispVal` isn't automatically
`Send + Sync` even with it on).

## 9.10 A Minimal Host

Every embedding follows the same shape: spawn the large stack, build an
environment, evaluate. This is `lamedh-cli`'s own startup sequence, reduced
to the essentials (`cli/src/main.rs` does exactly this, plus argument
parsing):

```rust,ignore
use lamedh::{eval_str, LispError, LispVal};
use lamedh::environment::Environment;

fn run_script(src: &str) -> Result<LispVal, LispError> {
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();
        eval_str(src, &env)
    })
}
```

`Environment::with_stdlib()` gives you a root environment with all
built-in primitives *and* the embedded Lisp standard library (`defun`,
`append`, `defrecord`, `match`, everything under `lib/`) — no `.lisp` files
need to exist on disk at runtime, the stdlib is compiled into the binary.

`with_large_stack` is not optional in practice: the tree-walking evaluator
uses large Rust stack frames for non-tail calls, and the default system
thread stack (2–8 MiB) overflows before the interpreter's own
recursion-depth guard fires. It spawns a dedicated large thread
(`INTERPRETER_STACK_SIZE`: 2 GiB in release builds, 1 GiB in debug builds)
and runs your closure there. Because `LispVal`
and `Environment` are `!Send`, construct the environment *inside* the
closure — not outside it and captured — which is why `run_script` builds
`env` inside the closure rather than taking it as a parameter.

On that thread (and on every thread the library itself starts with a known
stack size — `with_large_stack`, the `spawn` builtin's thread, the sealed
bulk-op worker pool), running out of native stack is an ordinary, catchable
Lisp error — `resource-exhausted`, "stack exhausted: recursion too deep for
the host stack; rewrite iteratively" — and not an abort of the process:
`stack::exhausted()` compares the stack pointer with a per-thread low
limit at every `eval` frame and refuses to go deeper. If you run the
interpreter on a thread *you* spawn with a known stack size, record its
bounds the same way, first thing in the closure, so that thread is guarded
too:

```rust,ignore
std::thread::Builder::new()
    .stack_size(512 * 1024 * 1024)
    .spawn(|| {
        lamedh::stack::note_stack(512 * 1024 * 1024);
        let env = Environment::with_stdlib();
        lamedh::eval_str("(my-deep-recursion)", &env)
    })
    .unwrap();
```

Two cases still abort: freeing a chain of several hundred thousand closures,
each captured by the next, near the end of the stack, and a compiled function
with thousands of local variables that recurses to the typed call limit. Of a
stack smaller than about 4 MiB, `note_stack` keeps half free, so a larger
stack is advisable.

On a thread whose bounds were never recorded (your own thread that was not
started with a known size), only the depth counters (`set_eval_depth_limit`,
default 50,000 release / 4,000 debug) guard recursion, as before.

Two siblings of `eval_str` round out the entry points: `eval_all(src, &env)
-> Result<Vec<LispVal>, LispError>` evaluates every top-level form in
`src` in order (`eval_str` errors if given more than one form), and
`eval_line(line, &env) -> String` — what the REPL and `-s` batch mode
actually call — evaluates one line and formats the result *or* the error
as a printable string, never returning `Err`:

```rust,ignore
let results = lamedh::eval_all("(defun sq (x) (* x x)) (sq 9)", &env)?;
let text: String = lamedh::eval_line("(+ 1 2 3)", &env);
assert_eq!(text, "6");
```

## 9.11 Granting Capabilities and Registering Host Functions

Filesystem access, shell execution, and stdin reads are off by default in
every environment, embedded or not — see chapter 7 for the full capability
list. From host code, grant one with `enable_feature` (this is exactly
what `--capability` does on the CLI side, per `cli/src/main.rs`):

```rust,ignore
let env = Environment::with_stdlib();
env.enable_feature("SHELL");    // (shell:sh "ls"), (shell:shell-exit-code), ...
env.enable_feature("READ-FS");  // (read-file ...), (file-exists-p ...), ...
```

Names are case-normalized to uppercase, so `"shell"` and `"SHELL"` are
equivalent; `disable_feature`/`feature_enabled` are the matching
remove/query calls.

To expose a Rust function as a Lisp callable, use `register_fn`. The
closure receives already-evaluated arguments and the calling environment
and returns a `Result<LispVal, LispError>`; the name is uppercased on
registration, same as every other binding, and a subsequent
`(defun greet ...)` in Lisp would shadow it like any redefinition:

```rust,ignore
env.register_fn("greet", |args, _env| {
    let name = args[0].as_str_val()?;
    Ok(LispVal::from(format!("Hello, {name}!")))
});
```

```lisp
; doc-test: skip
(greet "world")
; => "Hello, world!"
```

## 9.12 Reading Results Back

`eval_str`/`eval_all` hand you a typed `LispVal`, not a string — match on
the variant you expect:

```rust,ignore
match eval_str("(+ 1 2 3)", &env)? {
    LispVal::Number(n) => println!("got {n}"),
    other => println!("unexpected: {}", lamedh::printer::print(&other)),
}
```

The variants you'll match on most: `Symbol` (interned, case-normalized),
`Number(i64)`, `Float(f64)`, `String(String)`, `Char(u8)`,
`Cons { car, cdr }` and `Nil` for lists, `Array` and `HashTable` for the
mutable collection types, `Struct` for `defrecord`/`defstruct-typed`
values, and `Error` for first-class condition objects
(`ErrorObj { message, data }`). Convenience extractors do the tag check
for you: `as_number() -> Result<i64, _>`, `as_float()`, `as_str_val()`,
`as_list_vec() -> Result<Vec<LispVal>, _>`, `is_truthy()`.

To turn any `LispVal` back into readable Lisp syntax — what the REPL
prints, what `eval_line` returns as text — use `lamedh::printer::print`:
`printer::print(&eval_str("(list 1 2.5 \"str\")", &env)?)` yields the
string `(1 2.5 "str")`.

## 9.13 Minimal Kernels for Tests

`Environment::with_stdlib()` panics if the embedded stdlib source fails to
parse or evaluate — right for a compile-time invariant, overkill for a
test needing only a couple of builtins. `Environment::new_with_builtins()`
gives a root environment with all 100+ Rust-level primitives but *no*
Lisp standard library — no `defun`, no `append`, none of `lib/`. Lamedh's
own suite uses exactly this (`tests/test_helpers.rs`) to `load_file` and
`load_directory` a `lib/` snapshot from disk instead of the embedded copy,
so tests exercise source edits without a rebuild. Ordinary host code
should reach for `with_stdlib()`; reach for `new_with_builtins()` plus
explicit loading only when you need that level of control over what's on
disk versus embedded.

## 9.14 Where to Go From Here

That closes the manual. Between the nine chapters you have the full
surface: syntax and control flow, data structures, records and the
row-polymorphic checker, closures/macros/fexprs/`vau`, conditions and
restarts, the sandbox and concurrency primitives, the pattern/rewrite
layer, and now the execution tiers underneath all of it plus how to host
the interpreter yourself. For the internals below the Lisp-visible API —
how the evaluator, environment, and JIT are actually implemented in Rust —
see `docs/architecture.md` and `docs/typed-jit-design.md` in the repo. For
what's in flight, the issue tracker and `CHANGELOG.md` are the sources of
truth; behavior documented here was verified against the interpreter it
describes, at version 0.4.0.
</content>
