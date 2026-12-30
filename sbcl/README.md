# Lamedh on SBCL

A standalone Common Lisp (SBCL) implementation of the Lamedh Lisp 1.5
dialect, living alongside the reference Rust implementation (`../src`) as a
**parallel**, not a wrapper: this port does not embed or call into the Rust
`lamedh` crate. It has its own reader, evaluator, environment model, and
native primitives, all written in Common Lisp under `sbcl/src/`.

It reuses the reference implementation's own standard-library *source*
(`sbcl/lib/*.lisp` are byte-for-byte copies of files under `../lib/`) so
that the same Lamedh-level code runs unmodified on both interpreters. That
is the load-bearing conformance claim of this port: not "the two READMEs
agree about the syntax," but "the same `.lisp` files execute correctly on
both." `sbcl/src/bootstrap.lisp` loads every file in the same order as the
reference implementation's `with_stdlib()` (`src/lib.rs`'s
`STDLIB_SOURCES`) — the full Prelude plus every optional module: records
and the condensation change-plane, the module/namespace system, guard
fences, the structural pattern matcher and rulebook optimizer, sum types,
instrumentation, typed protocols, text/ports/base64/hex/url/json/mime,
shell, OS, TCP/UDP, and regex.

**A design principle this port follows throughout**: when a reference
`.lisp` file needed something host-specific, the fix was to add the
*minimal* native kernel hook that file actually calls (a record
constructor, a byte-level port primitive, a UTF-8 codec) and then load the
*unmodified* Lamedh source — never to reimplement that file's own logic in
Common Lisp. The Lamedh-level API stays the shared, portable surface;
only the handful of truly representation-specific primitives underneath it
differ per host, exactly as they do between the reference implementation's
own Rust kernel and its Lisp-layer stdlib.

## Running it

```sh
cd sbcl
sbcl --control-stack-size 512MB --non-interactive \
  --eval '(require :asdf)' \
  --eval '(asdf:load-asd (truename "lamedh.asd"))' \
  --eval '(asdf:load-system :lamedh)' \
  --eval '(lamedh-rt:toplevel)'
```

or, for a REPL:

```sh
sbcl --control-stack-size 512MB --non-interactive --eval '(require :asdf)' \
  --eval '(asdf:load-asd (truename "lamedh.asd"))' \
  --eval '(asdf:load-system :lamedh)' \
  --eval '(lamedh-rt:run-repl)'
```

`--control-stack-size 512MB` is required, not a tuning knob, and must come
before any other option (it is an SBCL *runtime* option). Runaway non-tail
recursion is stopped by an eval-depth guard: more than 10,000 nested `LEVAL`
frames on compound forms (an atom evaluates without recursing, so it is not
counted; `*EVAL-DEPTH-LIMIT*`, the reference implementation's
`DEFAULT_EVAL_DEPTH_LIMIT`) signals the catchable Lamedh error
`recursion limit exceeded (10000 eval frames); ...` -- but only if the
control stack can hold 10,000 frames first. SBCL's default stack (2 MB) holds
a few thousand, and overflowing it can kill the process outright ("Control
stack exhausted while pseudo-atomic") rather than raise a condition. 512 MB
mirrors the reference implementation's `with_large_stack` (the worst call
path measured, recursion through a dynamic-variable parameter, needs between
32 and 64 MB); it is reserved, not committed, so it costs nothing until used.
Every `SB-THREAD` thread (`SPAWN`) gets the same size. As a backstop, a
control-stack or heap exhaustion that does occur (a `STORAGE-CONDITION`, which
is not an `ERROR` in CL) is mapped to a Lamedh error by `HANDLER-CASE` and by
the CLI/REPL boundary. Hosts embedding `run-file`/`run-string` need the same
flag.

`(lamedh-rt:run-file "path/to/script.lisp")` and `(lamedh-rt:run-string
"(+ 1 2)")` are the embedding entry points — analogous to the reference
implementation's `eval_str`/`load_file`.

## Running the ported test suite

```sh
cd sbcl
sbcl --non-interactive --load tests/run-tests.lisp
```

(When started without it, `run-tests.lisp` re-runs itself under
`--control-stack-size 512MB`; see "Running it" above.)

This loads `sbcl/tests/*.lisp` — byte-for-byte copies of the reference
implementation's `tests/lisp/*.lisp` language-level fixtures, plus
port-only files with no verbatim `tests/lisp/` counterpart:
`11-mod-euclidean.lisp`, `80-kernel-conformance.lisp` (pins KERNEL.md
deviations fixed in this port), `97-ieee-floats.lisp`, `97-no-ratios.lisp`,
`97-printer.lisp` (printer conformance), `97-port-regressions.lisp`,
`97-recursion-limit.lisp` and `97-reference-builtins.lisp` — and runs them
through the bootstrapped `(run-tests)` (from `lib/10-testing.lisp`).
At the time of writing this passes all **811 assertions** across
arithmetic, lists, predicates, list-processing, strings/symbols and string
completions, the TEXT UTF-8 boundary, every core special form, loops, hash
tables/plists, bitwise operations, and the broader stdlib-battery and
FORMAT/port suites (`95-stdlib-batteries.lisp`, `96-format-and-io.lisp`),
the CL staples of `97-common-forms.lisp` (`labels`, `eql`, `type-of`,
`#\c`, ...), and printer output checked against the reference binary
(`()` for the empty list, `PRINT` framing, `#(e1 ...)` arrays with the
100-element abridgement and `#<circular-array>`, `#<typed-array:int64 e1 ...>`,
and the opaque `<hash-table>` tag),
plus two CLI host-boundary checks (uncaught deep
recursion and stack exhaustion exit with status 1 and a message, not a
crash).
It then runs `tests/cli-exit-status.sh`, which drives the documented
`--eval '(lamedh-rt:toplevel)'` script invocation in child SBCL processes and
checks that a clean script exits 0 and an erroring one exits 1.

`97-ieee-floats.lisp` pins
the IEEE-754 edge cases (`(/ 1.0 0)` is `inf`, `(log 0)` is `-inf`,
`(sqrt -1)` is `NaN`, float-to-integer rounding saturates) where Common
Lisp would otherwise signal a condition or return a complex number; every
expected value in it is the reference implementation's own output.
`97-no-ratios.lisp` pins
regressions where Common Lisp's numeric tower leaked through (issue #536:
`/` takes exactly two arguments; integer `expt` with a negative exponent
returns a float). Every assertion in it also holds on the reference.
`97-reference-builtins.lisp` pins the builtins added for #540
(`MAKE-ARRAY`, `TYPED-ARRAY`, `ARRAY-SUM`/`ARRAY-DOT`, `DEFUN*`,
`COMPILED-P`) to the reference implementation's semantics, and passes
unmodified on both implementations.

### Running the `examples/` programs

The repository root's `examples/<name>/main.lisp` programs (the reference
implementation's own showcase/self-check suite, run against it by
`tests/test_examples.rs`) are unmodified Lamedh source, so they can be run
against this port exactly like any other file: grant `READ-FS` (most of
them read a file), bind `*ARGV*`, and `run-file` each one — for example,
from a REPL started with `(enable-all-features)` already in effect (the
CLI's own default):

```lisp
(run-string "(def *ARGV* ())")
(run-file "../examples/fibonacci/main.lisp")
```

At the time of writing, **51 of the 53** examples run to completion
unmodified. The two that do not — `lamed-nebula` and `typed-numerics` —
both call `DEFUN-TYPED`, the reference implementation's HM-checker/typed-
JIT entry point; this port signals a clear, named error for it (see "The
type checker" below) rather than running it, since there is no checker
here to elaborate a typed signature against. Every other example,
including several that specifically exercise this port's own recent
work — `sandbox-fuel` (real `SPAWN` threads, `WITH-CAPABILITIES` denial),
`text-stats`/`shapes` (capability-gated file I/O, protocol dispatch),
`quicksort`/`mergesort`/`priority-queue`/`monte-carlo-pi` (`RANDOM`/
`RANDOM-SEED!`) — passes its own self-check.

## What's implemented from scratch in Common Lisp (`sbcl/src/`)

- `reader.lisp` — a hand-written recursive-descent reader matching the
  reference grammar: Lisp-1.5 octal `177Q` and assembly-style hex `0FFh`
  literals, CL-style `#x`/`#b`/`#o` radix literals, the `'c'` character
  literal (disambiguated from the quote reader macro) and its CL spelling
  `#\c` / `#\Space`, earmuff (`*name*`)
  and keyword (`:name`) symbol classes, `` ` ``/`,`/`,@`/`#'` reader macros,
  the `#S(brand v1 v2 ...)` record literal, line and nesting `#| |#` block
  comments, and shebang stripping.
- `runtime.lisp` — the environment model (lexical frame chain over a
  single global/root frame; dynamic/special variables reuse SBCL's own
  `PROGV`/`SYMBOL-VALUE` machinery rather than reimplementing shallow
  binding) and the evaluator: a trampolined `LEVAL` giving proper tail-call
  elimination through `PROGN`/`IF`/`COND`/`LET`/`LET*`/lambda application
  (a self-tail-call loop of 200,000 iterations runs in constant stack --
  tail calls are trampoline iterations, not nested frames, so they never
  count toward the 10,000-frame eval-depth guard; `97-recursion-limit.lisp`
  checks this),
  every special form in the reference implementation's core set (`QUOTE`,
  `QUASIQUOTE`/`UNQUOTE`/`UNQUOTE-SPLICING`, `IF`, `COND`, `AND`, `OR`,
  `PROGN`, `SETQ`, `DEF`, `DEFDYNAMIC`/`DEFVAR`, `LAMBDA`, `FUNCTION`,
  `LABEL`, `DEFINE`, `DEFEXPR`, `DEFMACRO`, anonymous `MACRO`/`FEXPR`/`VAU`
  constructors, `PROG`/`RETURN`/`GO`, `WHILE`, `FOR`, `LET`/`LET*`, `BLOCK`/
  `RETURN-FROM`, `CATCH`/`THROW`, `UNWIND-PROTECT`, `HANDLER-CASE`,
  `DEFSTRUCT-TYPED`, `WITH-FUEL`, `WITH-CAPABILITIES`), first-class lexical
  closures, macros, fexprs, and Kernel-style `vau` operatives, plus the
  record system (one runtime representation, `LAMEDH-STRUCT`, shared by
  every `DEFRECORD`/`DEFSTRUCT-TYPED` — see "Records" below) and a kernel
  step-fuel counter charged once per trampoline iteration
  (`WITH-FUEL`/`STEP-COUNT`'s shared unit; see "Fuel" below).
- `printer.lisp` — readable-value printing, including `#S(...)` records.
- `builtins.lisp` — the cons-cell kernel, arithmetic (with Lisp-1.5 char
  promotion: a Char value numifies to its code point in `+`/`-`/`=`/`<`/...,
  matching `(+ 'a' 1)` => `98`), strings, hash tables, arrays,
  property lists, `eval`/`apply`/`funcall`/`gensym`/`intern`.
- `prices.lisp` — what primitives cost beyond a step under a fuel budget.
- `compile.lisp` — the ahead-of-time Lamedh → SBCL compiler every `LAMBDA`/
  `DEFUN` attempts unconditionally (see "Ahead-of-time compilation" below).
- `extra.lisp` — the native hooks the condensation/records, module, guard-
  fence, and instrumentation *Lamedh* files call into: `RECORD-NEW`/
  `RECORD-REF`/`RECORD-WITH`/`RECORD-BRAND`/`RECORD-FIELDS`, the
  `DECLARE-TYPE!`/`SEE-TYPE` axiom surface (see "The type checker" below),
  `ERRORSET`/`SEE-SOURCE`, `SEXPR-RENAME` and the `$MODULE-SOURCE-LOOKUP`
  module registry, `KERNEL-FUEL-REMAINING`/`KERNEL-FUEL-SET!`, and `SPAWN`'s
  real-thread implementation (see "Deliberate deviations").
- `io.lisp` — host I/O, every capability-gated primitive checking
  `REQUIRE-FEATURE!`: files, byte-level ports (file/memory/stdio), the
  explicit UTF-8↔String boundary, `(shell ...)` (`uiop:run-program`), OS
  process/environment/time/randomness/spawn primitives (`sb-posix`), TCP/
  UDP (`sb-bsd-sockets`), a Thompson-NFA/Pike's-VM regex engine, and
  honest "unavailable" TLS stubs (see below).

## Reused unmodified as data (`sbcl/lib/`)

Every file `sbcl/src/bootstrap.lisp` loads is a byte-for-byte copy of the
corresponding `../lib/*.lisp` file: `00` through `06`, `08`, `09`, `10`,
`12` through `44`, and `97` through `99` — i.e. everything in the
reference implementation's `with_stdlib()` load list. This is the entire
standard library: `defun` (including `&optional`/`&key` extended lambda
lists), `when`/`unless`/`case`/`typecase`/`dolist`/`dotimes`, `flet`/
`macrolet`/`fexprlet`/`vaulet`, the functional toolkit, the full string
library, set/alist/hash-table helpers, arrays, `setf`/`push`/`pop`/`incf`/
`decf`, `REQUIRE`/`PROVIDE` and `DEFMODULE`/`WITH-MODULE`/`IMPORT`,
`DEFRECORD`/`DERIVE`/the sexpr change plane, guard fences and real
threaded capability processes, `MATCH`/
`DESTRUCTURING-BIND`/`SGREP`/`REWRITE`, the rulebook optimizer,
`DEFVARIANT`/`VARIANT-CASE`/Option/Result, `TRACE`/`TIME`/`STEP-COUNT`,
typed protocols (`DEFPROTOCOL`/`DEFINSTANCE`) and conformance
(`IMPLEMENTS!`), `TEXT`/`PORTS`/`BASE64`/`HEX`/`URL`/`JSON`/`MIME`, `SHELL`,
`NET`/`TCP`/`UDP`/`HTTP`, `OS`/`OS-LINUX`, `TLS`, `REGEX`, and the REPL
help/documentation system.

## Fuel

This port implements rules F1 to F9 of `../docs/fuel.md` and its price list. A
form costs the same number of units here as in the reference implementation,
except for these differences:

- A macro call is expanded each time it is evaluated (#814 is not done here), so
  its expansion is paid for each time, not once. The reference pays for it at the
  definition that contains the call, even if the call never runs.
- F8 makes the Lisp source of a library function its price. Several files in
  `sbcl/lib/` are behind `../lib/`, so the functions that changed cost what the
  older definition costs.
- The type checker is not here, so `defrecord`, `defvariant` and `check-type`,
  whose Lisp code asks for its verdicts, take other paths.
- `optimize` returns its argument unchanged, so its result has another size.
- `keys` can list an entry added after a `remhash` in the place of the removed one,
  so a search that stops early may cost another amount.
- `current-environment` returns the environment, not a table of its variables, and
  costs 0.
- An integer here can have more than 64 bits. One that has costs `B` of its size
  in the primitives that use it, and more in those that multiply or divide.
- `require-capability` is a Lisp function here, and costs what its steps cost.
- `make-error` keeps a message that is not a string as it is, so
  `error-message` returns, and charges, the value and not its text.
- A record or an error is found as a table key only by identity, so a lookup with
  an equal one costs less.
- The setter of a typed record costs 5 units. The reference has no such function.

`tests/97-fuel-prices.lisp` passes unmodified on both implementations.
`tests/host-regressions.lisp` checks the step prices in `docs/fuel.md`, and that
every native primitive has a price.

## The type checker

The reference implementation's HM type checker (`src/check.rs`) is not
ported: this is the one genuinely large subsystem left out, since a real
port would be its own substantial project. What *is* preserved, honestly:
`DECLARE-TYPE!`/`SEE-TYPE` (the declared-scheme axiom surface every
`DEFRECORD`/`DEFVARIANT`/protocol instance calls into) records every
declared scheme and reports it back as `(DECLARED scheme)` — which is
exactly what a `DECLARE-TYPE!` axiom *means* even in the reference
implementation (trusted at call sites, not derived from the body) — while
anything never declared reports `(DYNAMIC "not statically checked in this
port")` rather than being reported as verified. `CHECK-TYPE` similarly
cannot statically infer a type without a checker; instead of leaving it
unbound, it actually *runs* the given expression and reports what
happened (an honest dynamic approximation — see its docstring in
`extra.lisp` for the one deliberate exception: a missing-protocol-
instance error is reformatted to match the checker's own backtick-quoted
message convention, since that specific fact — "no instance for this
type" — is equally true whether discovered statically or dynamically).
HM inference and the typed JIT are consequently also not ported, but
the surface that degrades gracefully in the reference implementation does
so here too: `DEFUN*` parses the reference grammar (docstring, classic or
flat `(p type)` parameters, optional return-type annotation), discards the
annotations, and defines the function exactly as `DEFUN` would, which is
the reference's own documented fallback when inference fails;
`COMPILED-P` always returns `()`, since no definition is ever typed-JIT
compiled here. `JIT-OPTIMIZE` is a no-op special form so `defun`'s expansion
(which calls it on every definition) still loads unmodified, and
`DEFUN-TYPED` itself — the reference implementation's typed-definition
entry point — signals a clear, named "not supported in this port" error
rather than being left unbound (an opaque "Unbound variable" crash); the
only two `examples/` programs that do not run under this port
(`lamed-nebula`, `typed-numerics`) are the ones that call it (see
"Running the `examples/` programs" above). `RECORD-COMPILED-P` always
reports `NIL`: this port has no separate compiled tier (every record —
whichever tier `DEFRECORD` would have chosen in the reference
implementation — uses the same `LAMEDH-STRUCT` representation), so
reporting `NIL` is accurate, not a missed optimization to fix.

## Ahead-of-time compilation (`compile.lisp`)

The reference implementation's typed JIT (Cranelift) is a *separate*
code-generation backend bolted onto its interpreter, gated by its type
checker's verdict. This port needed no equivalent second backend, and no
type checker to gate it: **every** `LAMBDA`/`DEFUN` is handed directly to
**SBCL's own native compiler** (`compile`) at the moment it is created
(`src/compile.lisp`'s `TRY-COMPILE-LAMBDA`, hooked into the `LAMBDA`
special form) — SBCL is already a mature, optimizing compiler for exactly
the value representations this port uses (fixnums, bignums, double-floats,
conses, characters, strings). The compiler decides *whether* it recognizes
the body well enough to emit native code, not *whether it is safe to try*:
recognizing a body is form-by-form structural, not type-directed, so
`defun*`/`check-type` inference plays no role here (see "The type checker"
above for why that piece is not ported).

The supported subset is intentionally narrow: literals, `QUOTE`, `IF`/
`PROGN`/`AND`/`OR`, parameter references (native CL lexicals) and free
variable references (`ENV-RESOLVE` against the lambda's closed-over
environment, so a later redefinition is still seen), and calls to any
name that is **already** bound, at the moment this lambda is compiled, to
an ordinary function or another compiled/interpreted lambda — never a
macro, fexpr, or vau, and never unbound. That last rule is what makes a
self- or mutually-recursive `DEFUN` safe without a dedicated recursion
check: `DEF`/`LABEL` bind a function's own name only *after* its `LAMBDA`
form (and hence its compile attempt) has already run, so such a function
always finds its own name unbound at compile time and falls back to the
tree-walking interpreter — which is exactly where it needs to run anyway,
since only `LEVAL`'s trampoline gives self-tail-calls this port's O(1)-
Lamedh-stack guarantee. `LET`/`SETQ`/loops/dynamic parameters/nested
closures/condition handling, and any call to a not-yet-bound or
macro-like name, fall back the same way: tree-walked, fully correct,
simply not (yet) native-compiled. Falling back is never a degraded mode —
an uncompiled lambda behaves identically to how every lambda behaved
before this compiler existed. On the reference embedded standard library,
this compiles roughly 45% of all top-level functions (442 of 952) to
native SBCL code on a cold bootstrap, dominated by leaf arithmetic/
predicate/string helpers and functions built on already-loaded
infrastructure; recursive control constructs (loops expressed as
self-recursion, which is idiomatic throughout this stdlib) are the main
class that remains interpreted. Widening the subset — `LET`, or a
self-tail-call loop rewrite that would let compiled-to-compiled recursion
keep an O(1) Lamedh stack — is future work, not a correctness gap in what
exists today.

### Compiled factories and the stdlib cache

The compiler emits a *factory* per lambda — `(lambda (%env %k0 …) (lambda
(%args) …))` — whose code depends only on the lambda's source: the closed-
over environment and every literal that is not a symbol, number, or
character (strings, quoted lists) are factory arguments, so each closure
still sees exactly the objects its own source holds. Lambdas that generate
the same factory form share one `compile`d factory, so SBCL's compiler
runs once per distinct lambda shape, not once per `LAMBDA` evaluation — a
lambda inside a loop, or one that a macro such as `DOLIST` expands to on
every iteration, used to be recompiled each time. Numeric literals are
compiled inline and so are part of a factory's form; code that `EVAL`s
lambdas built with fresh numbers makes a new shape each time. The stdlib's
factories are therefore pinned in their own table, and every other factory
goes to a table bounded at `*lc-factory-limit*` (4096) forms, flushed whole
when full: a flushed shape is recompiled on its next `LAMBDA`, and closures
already made keep their code.

The same keying persists the stdlib's factories: when a bootstrap has to
compile any, it writes every factory it used to
`$XDG_CACHE_HOME/lamedh-sbcl/<sbcl-version>-<port-source-md5>/stdlib-lambdas.fasl`
(by default under `~/.cache`), and the next process loads that fasl instead
of compiling. It is an ordinary fasl beside ASDF's own, not a core image:
launching still goes through the ASDF system. The key is an MD5 digest
(`sb-md5`) over the port's `src/*.lisp` and `lamedh.asd`, so a change to
either, or to SBCL, selects a new file; a changed stdlib lambda
generates a different form, so it is compiled (and then cached) on its next
bootstrap. Set `LAMEDH_SBCL_NO_CACHE` to bypass the cache entirely. A
missing, unreadable, or unwritable cache is never an error: the cache only
ever saves calls to `compile`.

## Deliberate deviations

- **Integers are CL bignums**, not wrapping 64-bit integers; the reference
  implementation's `OVERFLOW` flag and float-promotion-on-overflow behavior
  is not reproduced. `KERNEL.md` allowed this until 0.6.0; since #821 it
  requires 64-bit wrapping integers and the integers of a declared width
  (`5u8`) on every host, so this is a known gap of the port.
  The exceptions are the explicitly int64 operations: `ARRAY-SUM`/
  `ARRAY-DOT` wrap in two's complement exactly as the reference does, and
  an `(typed-array n 'int64)` refuses a value outside the int64 range.
  Their float64 forms follow Fortran's `SUM` (#392): the order of the
  additions is unspecified; this port happens to use the reference's
  8-lane shape, so the two agree bit for bit, but callers may not rely on
  that.
- **Cons cells are immutable**, matching the reference (#817): `RPLACA`,
  `RPLACD`, `NCONC` and `NREVERSE` are unbound, so no circular list can be
  built. The host's own destructive functions are not exposed.
- **Typed arrays** are SBCL specialized vectors (`(signed-byte 64)` /
  `double-float`); they print exactly as the reference does,
  `#<typed-array:int64 0 0 0>` (abridged after 100 elements). Plain arrays
  print as `#(e1 ...)` and the reader accepts the `#(...)` literal.
- **`EQ`** is identity for symbols and callables, but *value* equality for
  the immutable atomic types (numbers, characters, strings) and *deep
  structural* equality for records/structs — recursing into every field,
  including any cons cells a field happens to hold — matching the
  reference implementation's derived `LispVal` `PartialEq` exactly,
  asymmetry and all: a cons cell is never `EQ` to anything, not even
  itself by identity (Lisp 1.5: `EQ` is defined only for atoms), while
  that same cons *nested inside a struct field* is compared structurally
  as part of the struct's own equality (this is what makes `EQUAL` on two
  `DEFVARIANT` values like `(ok 14)` work at all, since `EQUAL`'s own
  definition, `lib/04-predicates.lisp`, bottoms out at `EQ` for atoms).
  `RANDOM`/`RANDOM-SEED!` are ported too: deterministic given the same
  seed, but not bit-for-bit identical to the reference implementation's
  RNG — every `examples/` program using them relies only on statistical
  or structural properties (a shuffled list stays a permutation, a Monte
  Carlo estimate converges), never the exact sequence.
- **Integer `/`** truncates (C/Rust-style), unlike CL's exact-rational
  result for non-dividing integers; **`ROUND`** rounds half away from zero
  (`f64::round`'s convention), not CL's round-half-to-even.
- **A Char value numifies** to its code point in every arithmetic/
  comparison builtin (`(+ 'a' 1)` => `98`, `(= 'A' 65)` => true) — the
  reference implementation's "char promotes to integer like C" rule.
  `CODE-CHAR` returns a one-character *string* and `MAKE-CHAR` returns a
  genuine Char value — two different return types, both intentional, per
  the reference stdlib's own documented convention.
- **`PROG`'s `GO`/`RETURN`** use CL `CATCH`/`THROW` under fixed tags scoped
  to the nearest enclosing `PROG` (an unmatched `GO` label errors rather
  than searching an outer `PROG`), matching the reference implementation's
  own non-lexical, nearest-enclosing-loop semantics.
- **`HANDLER-CASE`** supports the `(error (var) ...)` clause shape used
  throughout the reference stdlib, plus a catch-all for any other signaled
  CL condition (so a builtin's internal error — division by zero, a
  wrong-type argument — is still catchable).
- **The capability/sandbox model is enforced.** Every host-facing
  primitive (files, ports, shell, OS, network) calls `REQUIRE-FEATURE!`
  against a granted-capability set (the CLI's `--sandbox`/`--capability`
  flags, or `ENABLE-FEATURE`/`DISABLE-FEATURE` from host code) intersected
  with the dynamic-extent `WITH-CAPABILITIES` mask, matching the reference
  implementation's attenuation-only semantics: a fence can only narrow the
  active set, never widen it. Once a resource handle is open (a port, a
  spawned OS process), subsequent operations on that same handle are not
  re-gated — "continue authority" — mirroring the reference implementation.
  The mask itself is `*CAPABILITY-MASK*`, either the keyword `:ALL` (no
  fence: every host-granted capability is effective) or an explicit list
  of capability-name strings — deliberately not `NIL` for "no fence",
  since `NIL` and `'()` are the same object in Lisp and a `NIL`-means-
  unmasked convention could not distinguish that from `(WITH-CAPABILITIES
  () ...)`'s explicit, everything-denied empty fence.
- **`MAKE-ENVIRONMENT`** (no arguments) returns a genuinely independent root
  environment: its own global table, seeded from a snapshot of the calling
  environment's current bindings at the moment of the call, with no shared
  mutable state afterward. `(the-environment)`/`(current-environment)`
  capture the calling lexical scope. One narrower-than-the-reference-
  implementation scope decision, made deliberately given this port's
  reliance on process-wide CL symbol identity: dynamic-variable defaults,
  property lists, record/variant schemas, and declared type schemes stay
  process-wide, not per-environment.
- **`SPAWN`/`AWAIT`** (capability processes, `lib/22-guard.lisp`) run on
  genuine `SB-THREAD` threads. Each spawned child gets a fresh root
  environment (a snapshot of the parent's globals at fork time, via
  `MAKE-FRESH-ROOT-ENV`), so later global definitions in either thread are
  invisible to the other — real share-nothing for the Lamedh environment
  model. The same process-wide-cache caveat as `MAKE-ENVIRONMENT` above
  applies here too: plists, record/type schemas, and the dynamic-symbol
  registry are still shared CL hash tables across every thread.
  The snapshot is deep (#797): every array, hash table, record, closure
  (with its captured variables and any literal its code hands out) and
  lexical frame reachable from the parent's globals, including the
  current values of dynamic globals, is copied once, through one memo, so
  aliases and cycles survive in the child and neither thread can change
  what the other sees. Lists and strings are immutable (`aset`/`store`
  refuse a string, as in the reference implementation), so a list is
  copied only along the cells that lead to something mutable. Ports, OS
  handles, sockets and regexes stay shared, and so do the process-wide
  caches named above: a value stored in a symbol's plist, and a dynamic
  global a child defines for the first time, are visible to every
  thread. Spawn cost grows with the mutable data held in globals. A
  `SET` from a spawned thread lands in that thread's own globals: a
  thread writes only roots it created.
- **Regex** (`lib/44-regex.lisp`) is backed by a Thompson-NFA byte-code
  compiler and a Pike's-VM simulator: the AST compiles to a small program
  (`:CHAR`/`:ANY`/`:CLASS`/`:BOL`/`:EOL`/`:SAVE`/`:JMP`/`:SPLIT`/`:MATCH`),
  and matching simulates every live thread in lockstep with per-step,
  per-program-counter deduplication — the same mechanism that gives RE2 its
  guarantee. Total work is bounded by O(length(s) × length(program)):
  linear in the input for a fixed pattern, with no possibility of the
  catastrophic exponential blowup a backtracking matcher suffers on
  patterns such as `(a+)+b`. Leftmost-first (greedy, Perl/PCRE) priority
  among ambiguous alternatives is preserved by processing threads in
  priority order; unanchored search injects a fresh lowest-priority start
  thread at every position not yet matched, in one linear left-to-right
  pass. Named capture groups and full Unicode-aware classes remain
  unsupported, as they were under the prior backtracking matcher.
- **TLS is honestly unavailable**, not silently degraded: every
  `lib/43-tls.lisp` primitive exists (so the file loads without error) but
  signals a clear error when actually invoked. This is a genuine external-
  dependency gap — SBCL has no built-in TLS, and this port was built
  without network access to fetch an OpenSSL binding (`cl+ssl`) — not a
  design choice; wiring one in is a mechanical follow-up.
- **`OS:NOW`** has one-second resolution (`get-universal-time`), not
  nanosecond; **`OS:HOSTNAME`**/**`OS:PPID`** use `(machine-instance)`/
  `sb-posix:getppid` rather than reading `/proc` directly, and **file
  permission predicates** (`FILE-WRITABLE-P`, ...) are approximations, not
  a real `stat`-based check.
