# Lamedh Reference Manual

**Lamedh** (Hebrew: ל, "Lamed") — a Lisp 1.5 interpreter written in Rust.  
Version 0.5.0 · License AGPL-3.0

---

## Table of Contents

1. [Introduction](#1-introduction)
2. [Project Layout and Build](#2-project-layout-and-build)
3. [Getting Started](#3-getting-started)
4. [Data Types](#4-data-types)
5. [Syntax and the Reader](#5-syntax-and-the-reader)
6. [Evaluation Rules](#6-evaluation-rules)
7. [Special Forms](#7-special-forms)
8. [Built-in Functions](#8-built-in-functions)
9. [Standard Library](#9-standard-library)
10. [Environments and Scoping](#10-environments-and-scoping)
11. [Functions, Macros, Fexprs, and Vau](#11-functions-macros-fexprs-and-vau)
12. [PROG, GO, and RETURN](#12-prog-go-and-return)
13. [Loops: FOR and WHILE](#13-loops-for-and-while)
14. [Hash Tables](#14-hash-tables)
15. [Arrays](#15-arrays)
16. [Property Lists](#16-property-lists)
17. [Records](#17-records)
18. [Error Handling](#18-error-handling)
19. [Condition Flags](#19-condition-flags)
20. [Capabilities and Sandboxing](#20-capabilities-and-sandboxing)
21. [The Optimizer](#21-the-optimizer)
22. [Testing Framework](#22-testing-framework)
23. [The Help System](#23-the-help-system)
24. [Embedding Lamedh in Rust](#24-embedding-lamedh-in-rust)
25. [Cargo Workspace and Dependencies](#25-cargo-workspace-and-dependencies)
26. [Architecture Reference](#26-architecture-reference)
27. [Appendix A: Differences from Lisp 1.5](#appendix-a-differences-from-lisp-15)
28. [Appendix B: Known Limitations](#appendix-b-known-limitations)
29. [Appendix C: Quick Reference Card](#appendix-c-quick-reference-card)

---

## 1. Introduction

Lamedh is a complete, embeddable Lisp 1.5 interpreter written in Rust. It
provides:

- A tree-walking evaluator with trampolining tail-call optimisation (TCO)
- Lexical closures, macros, fexprs, and Kernel-style vau operatives
- Both lexical and dynamic (special) variable scoping
- Records, sum types (variants), typed protocols, modules, and a condition
  system with restarts
- A Hindley-Milner type checker, in Rust (`src/jit/`) and as a portable
  Lamedh library (`lib/46-hm-check.lisp`)
- A typed compiler: every `defun` that infers to a monomorphic signature runs
  as typed Rust closures or, in the default build, Cranelift machine code
- Ports, codecs (UTF-8, Base64, hex, URL, JSON, MIME), networking
  (DNS, TCP, UDP, HTTP/1.1, optional TLS), regular expressions and OS
  integration, as libraries
- An extensible type system for host-defined Rust values
- A capability-gated sandbox (filesystem, shell, stdin, network, OS — all off
  by default in the library API)
- A full standard library embedded in the binary (no `.lisp` files required)
- An interactive REPL with line editing and history, and `--check`, `--fmt`,
  `--test` and `--mcp` tooling modes

This file is the single-page reference. [The Manual](docs/manual/index.md)
covers the same language in chapters, including topics this file only
summarizes: [records and types](docs/manual/04-records-and-types.md),
[the typed JIT](docs/manual/09-jit-and-embedding.md),
[modules](docs/manual/10-modules.md),
[ports](docs/manual/11-ports-and-io.md), [codecs](docs/manual/12-codecs.md),
[networking](docs/manual/13-networking.md), [the OS](docs/manual/14-os.md)
and [portable type checking](docs/manual/16-portable-type-checking.md).

### Design philosophy

> **Prefer the Lisp layer; keep the Rust kernel small.**  
> When an optimisation can be expressed as a Lisp-to-Lisp transform, implement
> it as an optimizer pass in `lib/11-optimizer-vau.lisp` rather than growing
> the Rust evaluator.  The kernel stays a minimal set of primitives; the Lisp
> layer does the rest.

Lamedh is not yet a 1.0 production Lisp. It does not provide full Common Lisp
or Scheme compatibility (see [Divergences from Common
Lisp](docs/cl-divergences.md)), CLOS, or a mature debugger. It *is* a faithful,
practical, embeddable Lisp 1.5 dialect with modern extensions.

---

## 2. Project Layout and Build

### Cargo workspace

```
lamedh/                  ← workspace root
  Cargo.toml             ← workspace manifest + library [package]
  src/
    lib.rs               ← public API, LispVal, LispError, From/TryFrom impls
    reader.rs            ← nom-based s-expression parser
    evaluator.rs         ← eval loop entry points
    evaluator/           ← special forms, application, builtins (core,
                           ports, net, TLS, OS, regex, concurrency)
    environment.rs       ← variable binding, symbol table, scoping
    printer.rs           ← LispVal → String formatter
    optimizer.rs         ← constant-folding source optimizer
    jit.rs, jit/         ← HM checker, typed Core, closure and Cranelift
                           backends
    check.rs, fmt.rs,
    test_runner.rs       ← --check, --fmt, --test
  lib/                   ← Lisp standard library (embedded at compile time)
    00-core.lisp … 99-help-data.lisp
  cli/                   ← lamedh-cli crate (binary named `lamedh`)
    Cargo.toml
    src/main.rs          ← argument parsing (clap) + REPL (rustyline)
    src/mcp.rs           ← --mcp server
  tests/                 ← integration tests
  examples/              ← self-checking Lisp programs
  conformance/           ← implementation-neutral conformance corpus
  benchmarks/            ← performance benchmarks (excluded from workspace)
  wasm/, sbcl/,
  lamedh-asm/            ← other hosts (see the README)
```

The two workspace members are:

| Crate | Type | Description |
|-------|------|-------------|
| `lamedh` | library | Reusable interpreter. Its core dependencies are `nom` and `smallvec`; the default `jit` feature additionally enables Cranelift. |
| `lamedh-cli` | binary (`lamedh`) | CLI/REPL driver. Depends on `lamedh`, `clap`, `rustyline`, `dirs`, `serde_json`, and (default feature) `mimalloc`. |

Benchmark crates under `benchmarks/*/rust` are **excluded** from the workspace
and built directly by `benchmarks/run_benchmarks.sh`.

### Build commands

```bash
cargo build                        # build both crates
cargo build --release              # release build
cargo run                          # launch interactive REPL
cargo run -- -i myfile.lisp        # load file before REPL
cargo run -- -i mylib/             # load directory of .lisp files
cargo run -- -s "(+ 1 2)"          # evaluate expression and exit
cargo test                         # run all tests
cargo test <name>                  # run specific test
cargo clippy --workspace --all-targets --features fuzz -- -D warnings
cargo fmt --all
cargo doc --no-deps                # build rustdoc
```

> Always run `cargo fmt --all` and
> `cargo clippy --workspace --all-targets --features fuzz -- -D warnings`
> before committing. A clean clippy run is part of "done".

---

## 3. Getting Started

### Interactive REPL

```bash
cargo run
```

The prompt is `(ל)> ` (the Hebrew letter Lamed). Exit with Ctrl-D or Ctrl-C.

```
(ל)> (+ 1 2 3)
6
(ל)> (defun square (x) (* x x))
SQUARE
(ל)> (square 7)
49
(ל)> (mapcar (lambda (x) (* x x)) '(1 2 3 4 5))
(1 4 9 16 25)
```

### Loading files

```bash
cargo run -- -i hello.lisp
cargo run -- -i lib/ -i main.lisp
```

Files in a directory are loaded in sorted filename order, so numeric prefixes
(`00-`, `01-`, …) control load order.

### Command-line expression evaluation

```bash
cargo run -- -s "(+ 1 2 3)"
# prints: 6

cargo run -- -s "(defun fib (n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2))))) (fib 10)"
# prints: 55
```

### In-REPL help

```lisp
(help)                    ; overview
(help 'car)               ; help for a specific function
(help 'categories)        ; list all categories
(help 'category 'lists)   ; functions in a category
(documentation 'defun)    ; raw docstring
```

---

## 4. Data Types

All Lisp values are instances of the `LispVal` enum.

### 4.1 Nil

The empty list and boolean false. Written `()` or `NIL`. It is the only falsy
value — everything else is truthy.

```lisp
()          ; nil / false
nil         ; same
```

### 4.2 Symbol

An interned, uppercased identifier. Two occurrences of the same name share one
allocation; `EQ` is pointer equality.

```lisp
foo         ; → FOO (uppercased)
*my-var*    ; dynamic variable convention
+           ; operator symbol
```

`T` is the canonical true value.

### 4.3 Number (integer)

A 64-bit signed integer (`i64`).

```lisp
42
-17
0
```

Octal notation (Lisp 1.5): `177Q` = 127₁₀.

#### Sized integers of a declared width

Beside the untyped `int64`, Lamedh has integer values of a declared width:
`s8`, `u8`, `s16`, `u16`, `s32`, `u32` and `u64`. A literal carries its type in
a suffix, and prints back the same way:

```lisp
5s32                   ; => 5s32
-3s8                   ; => -3s8
255u8                  ; => 255u8
18446744073709551615u64 ; => 18446744073709551615u64
5s64                   ; => 5   (s64 is the plain int64)
```

A literal outside its type's range is a read error naming the type and range
(`256u8` does not read). Arithmetic between two operands of the same sized
type gives that type; when the exact result of a step does not fit, it wraps to
the width and sets the `OVERFLOW` flag (see §19). Division by zero is
the usual error. A plain integer next to a sized operand takes the sized type
when it is in range — `(+ 1u8 1)` is `2u8` — and is an error otherwise
(`(+ 1u8 300)`). Two different sized types, or a sized value and a float or a
character, are a type error in arithmetic and in the comparisons. `eq`, `eql`,
`equal` and hash-table keys tell types apart (`1u8` is not `1`); `equalp`
compares the numbers. Functions over one sized type compile (`+`, `-`, `*`,
`/`, `quotient`, `remainder`, `mod`, the comparisons, `logand`/`logior`/`logxor`,
`ash` with a constant count, `abs`, the numeric predicates and the
`to-T`/`wrap-T`/`saturate-T` conversions); a function that mixes a sized type
with a plain-integer expression, another width, a float or a character is not
compiled. An index or a count is a plain integer. `(to-T n)` signals an error
when `n` is out of range for `T`, `(wrap-T n)` keeps the low bits and
`(saturate-T n)` clamps; `(integer-type x)` returns `S8` … `U64`, or `S64`
for a plain integer, or `()` for a non-integer.

```lisp
(+ 1u8 1)              ; => 2u8
(wrap-u8 300)          ; => 44u8
(saturate-u8 300)      ; => 255u8
(integer-type 5u8)     ; => U8
(integer-type 5)       ; => S64
(to-u8 300)            ; => error: out of range for U8
```

### 4.4 Float

A 64-bit IEEE 754 double (`f64`).

```lisp
3.14
-2.5e10
1.0
```

Arithmetic auto-promotes to float when any argument is a float.

### 4.5 String

UTF-8 string literals, double-quoted.

```lisp
"hello, world"
"line one\nline two"
"tab\there"
```

Supported escape sequences: `\n \t \r \\ \" \0`.

### 4.6 Cons cell

The fundamental compound structure. `car` holds the head; `cdr` holds the tail
(usually another cons or nil).

```lisp
(cons 'a 'b)        ; => (A . B)  dotted pair
(cons 1 '(2 3))     ; => (1 2 3)  proper list
```

Cons cells are immutable: there is no `RPLACA` or `RPLACD`.

### 4.7 Lambda / Fexpr / Macro / Vau

Callable values created by special forms. See [section 11](#11-functions-macros-fexprs-and-vau).

### 4.8 Builtin

Internal tag for Rust-implemented primitives. Printed as `<builtin>`.

### 4.9 Hash Table

Mutable key-value store. See [section 14](#14-hash-tables).

### 4.10 Array

Mutable 0-indexed vector. See [section 15](#15-arrays).

### 4.11 Environment

A first-class environment obtained via `(the-environment)` or
`(make-environment)`. Can be passed to `(eval expr env)`.

### 4.12 Native

A host-registered Rust closure callable from Lisp. See [section 24](#24-embedding-lamedh-in-rust).

### 4.13 Extension

A host-defined opaque Rust value. See [section 24](#24-embedding-lamedh-in-rust).

### Truthiness

```lisp
; Only NIL is false:
(if nil "truthy" "falsy")   ; => "falsy"
(if 0   "truthy" "falsy")   ; => "truthy"   ← 0 is truthy
(if ""  "truthy" "falsy")   ; => "truthy"   ← empty string is truthy
(if ()  "truthy" "falsy")   ; => "falsy"    ← () = NIL is false
```

---

## 5. Syntax and the Reader

The reader parses text into `LispVal` trees. All symbols are **uppercased**
during interning.

### 5.1 Atoms

```lisp
; Integers
42   -17   0

; Octal (Lisp 1.5 notation)
177Q        ; => 127

; Floats
3.14   -2.5e10   1.0

; Strings
"hello"   "line\none"

; Symbols (quoted here, so they are read rather than looked up)
'foo   'FOO   '*var*   '+   'string->list   'set!
'foo        ; => FOO
```

### 5.2 Lists

```lisp
(a b c)         ; proper list: (a . (b . (c . nil)))
(a . b)         ; dotted pair
(1 2 . 3)       ; improper list
()              ; nil
```

### 5.3 Reader macros

| Input | Expansion |
|-------|-----------|
| `'x` | `(QUOTE x)` |
| `` `x `` | `(QUASIQUOTE x)` |
| `,x` | `(UNQUOTE x)` |
| `#'f` | `(FUNCTION f)` |

### 5.4 Quasiquotation

```lisp
(def x 10)
(def y 20)
`(sum is ,(+ x y))          ; => (SUM IS 30)
`(list ,x ,y ,(* x y))      ; => (LIST 10 20 200)
```

Nested quasiquotes are supported; unquote evaluates in the surrounding scope.

### 5.5 Comments

```lisp
; This is a line comment — everything after ; to end of line is ignored
```

### 5.6 Symbol naming rules

Valid symbol characters: letters, digits, `-`, `*`, `?`, `!`, `+`, `=`, `<`,
`>`, `&`, `$`. Must start with a letter, `&`, or `$` (or be a pure operator
sequence like `+`, `<=`, `->`, etc.). Earmuff symbols `*name*` are a naming
convention for dynamic (special) variables.

---

## 6. Evaluation Rules

Lamedh uses **applicative-order** evaluation (evaluate arguments before calling
the function), with these rules:

1. **Self-evaluating atoms**: numbers, floats, strings, nil → themselves.
2. **Symbol**: look up the binding in the current environment.
3. **Quoted form** `'x` → `x` unevaluated.
4. **Special form** `(special-form args…)` → handled by the evaluator directly
   (arguments may or may not be evaluated depending on the form).
5. **Function call** `(f arg1 arg2 …)` → evaluate `f`, evaluate all args, apply.

### Tail-call optimisation (TCO)

The evaluator uses a trampoline so tail calls in `IF` branches, `PROGN` last
forms, `LET` bodies, and lambda bodies consume no additional Rust stack frames.
Deeply recursive programs should use tail-recursive style or iterative loops.

### Recursion depth limit

The default limit is 50,000 pending non-tail calls in release builds (4,000
in debug builds — debug frames cost ~10x more; tail calls are free), one
limit shared by interpreted and compiled code. Exceeded → recoverable
`resource-exhausted` error. Adjust with `lamedh::set_eval_depth_limit(n)`
in Rust, `lamedh --max-depth N` in the CLI, or `(set-eval-depth-limit! n)`
in Lisp (never past the host's ceiling).

---

## 7. Special Forms

Special forms are handled before argument evaluation. They receive the raw
s-expression structure.

### 7.1 QUOTE

```lisp
(quote x)
'x          ; reader shorthand
```

Returns `x` unevaluated.

```lisp
'(a b c)    ; => (A B C)  — a list, not a function call
'foo        ; => FOO
```

### 7.2 QUASIQUOTE / UNQUOTE

```lisp
; doc-test: skip (syntax template, not runnable code)
(quasiquote template)
`template   ; reader shorthand
,expr       ; UNQUOTE within quasiquote
```

Like QUOTE but holes marked with `,` are evaluated:

```lisp
(def n 5)
`(the answer is ,n)        ; => (THE ANSWER IS 5)
`(doubled: ,(* n 2))       ; => (DOUBLED: 10)
```

### 7.3 IF

```lisp
; doc-test: skip (syntax template, not runnable code)
(if condition then-expr else-expr)
```

Evaluates `condition`; if truthy evaluates `then-expr`, otherwise `else-expr`.
Both branches are in tail position. `IF` takes exactly three arguments; for a
one-armed conditional use `WHEN` (or write `nil` as the else branch).

```lisp
(def x 5)
(if (> x 0) "positive" "non-positive")   ; => "positive"

(defun len (lst)
  (if (null lst) 0 (+ 1 (len (cdr lst)))))
(len '(a b c))                           ; => 3
```

### 7.4 COND

```lisp
; doc-test: skip (syntax template, not runnable code)
(cond (pred1 expr1…)
      (pred2 expr2…)
      (t     default…))
```

Tests predicates in order; evaluates the body of the first truthy clause.  The
last expression in a clause is in tail position.  If no clause matches, returns
`NIL`.

```lisp
(def n 0)
(cond ((< n 0) "negative")
      ((= n 0) "zero")
      (t       "positive"))   ; => "zero"
```

### 7.5 AND

```lisp
; doc-test: skip (syntax template, not runnable code)
(and expr…)
```

Short-circuit AND. Returns the last truthy value, or `NIL` on the first falsy.
Zero arguments returns `T`.

### 7.6 OR

```lisp
; doc-test: skip (syntax template, not runnable code)
(or expr…)
```

Short-circuit OR. Returns the first truthy value, or `NIL` if all are falsy.
Zero arguments returns `NIL`.

### 7.7 DEF

```lisp
; doc-test: skip (syntax template, not runnable code)
(def name value)
(def name value "docstring")
```

Defines a global variable. The optional docstring is stored on the symbol's
property list under key `"docstring"`.

```lisp
(def pi 3.14159)
(def greeting "Hello" "The greeting string.")
(documentation 'greeting)   ; => "The greeting string."
```

### 7.8 DEFDYNAMIC / DEFVAR

```lisp
; doc-test: skip (syntax template, not runnable code)
(defdynamic *name* initial-value)
(defvar     *name* initial-value)
(defdynamic *name* initial-value "docstring")
```

Like `DEF` but marks the variable as **dynamic** (special). Future lookups of
this name walk the call stack rather than the lexical chain. Use the `*earmuff*`
naming convention as a signal to readers.

```lisp
(defdynamic *print-level* 10)
```

### 7.9 SETQ

```lisp
; doc-test: skip (syntax template, not runnable code)
(setq name value)
(setq name1 val1 name2 val2 …)
```

Assign to an existing variable (search lexical then dynamic chain). If not
found, creates it in the current frame. Accepts an even number of arguments.

```lisp
(setq x 42)
(setq x 1 y 2 z 3)
```

### 7.10 LAMBDA

```lisp
; doc-test: skip (syntax template, not runnable code)
(lambda (param…) body…)
(lambda (param… &rest rest-param) body…)
```

Creates a lexical closure. Multiple body forms are sequenced; the last is the
return value.

```lisp
(lambda (x) (* x x))
(lambda (x y) (+ x y))
(lambda (x &rest rest) (cons x rest))
```

### 7.11 DEFEXPR

```lisp
; doc-test: skip (syntax template, not runnable code)
(defexpr name (args-name) body…)
(defexpr name (args-name) "docstring" body…)
```

Create a named fexpr — a function that receives its arguments **unevaluated**
as a list bound to `args-name`. Unlike a macro, the body result is the return
value directly (not re-evaluated).

```lisp
(defexpr my-quote (args) (car args))
(my-quote foo)   ; => FOO — args is (FOO), (car args) = FOO
```

### 7.12 DEFMACRO

```lisp
; doc-test: skip (syntax template, not runnable code)
(defmacro name (param… &rest rest) body…)
(defmacro name (param… &rest rest) "docstring" body…)
```

Create a macro. Arguments are received unevaluated; the body must return a
Lisp form which is then evaluated in the caller's environment.

```lisp
(defmacro when (test &rest body)
  `(if ,test (progn ,@body) nil))

(defmacro while (test &rest body)
  `(prog ()
     loop
     (if (not ,test) (return nil) nil)
     ,@body
     (go loop)))
```

> `&REST` in macros collects remaining parameters into a list.  
> Use `,@list` (unquote-splicing) to splice a list into a quasiquote.

### 7.13 FUNCTION

```lisp
; doc-test: skip (syntax template, not runnable code)
(function name)
#'name         ; reader shorthand
```

Returns the function value of `name` (useful to pass built-ins as values).

```lisp
(mapcar #'(lambda (x) (* x x)) '(1 2 3 4))
```

### 7.14 LABEL

```lisp
; doc-test: skip (syntax template, not runnable code)
(label name (lambda ...))
```

Creates a recursive function by evaluating the literal lambda in a child
environment and then binding `name` to the resulting closure in that same child
environment. The payload must be a `LAMBDA` expression; malformed nested `LABEL`
graphs are rejected instead of being re-evaluated as delayed expressions.

```lisp
((label fact (lambda (n) (if (zerop n) 1 (* n (fact (sub1 n)))))) 5)
; => 120
```

### 7.15 DEFINE

```lisp
; doc-test: skip (syntax template, not runnable code)
(define ((name1 value1) (name2 value2) …))
```

Batch global definition; stores values under the `EXPR` property on each
symbol's plist (Lisp 1.5 style).

### 7.16 DEFRECORD

```lisp
; doc-test: skip (syntax template, not runnable code)
(defrecord name (field type) … [(:invariant expr…)] [(:derive target…)])
```

Defines a record type: a positional constructor `make-NAME`, a predicate
`NAME-p`, one accessor `NAME-FIELD` per field, and a validator
`validate-NAME`. A bare field name means `(field any)`. Records are values:
there are no mutators; `record-with` returns an updated copy. `DEFRECORD` is a
core-library operative (`lib/20-condensation.lisp`), not a kernel special form;
see [section 17](#17-records) for the full description.

```lisp
(require 'condensation)
(defrecord point (x int64) (y int64))

(def p (make-point 3 4))
p                        ; => #S(POINT 3 4)
(point-p p)              ; => T
(point-x p)              ; => 3
(def q (record-with p 'x 10))
(point-x q)              ; => 10
(point-x p)              ; => 3   p is unchanged
```

`DEFSTRUCT` was removed in 0.3, together with its keyword constructor and its
`set-NAME-FIELD!` mutators; `DEFRECORD` replaces it.

### 7.17 PROGN

```lisp
; doc-test: skip (syntax template, not runnable code)
(progn expr…)
```

Evaluate expressions in sequence; return the value of the last. The last
expression is in tail position.

```lisp
(progn
  (print "step 1")
  (print "step 2")
  42)            ; => 42
```

### 7.18 LET

```lisp
; doc-test: skip (syntax template, not runnable code)
(let ((var1 val1) (var2 val2) …) body…)
```

Parallel bindings — all `val` expressions are evaluated in the outer scope
before any variable is bound. Body is in tail position.

```lisp
(let ((x 1)
      (y 2))
  (+ x y))        ; => 3
```

### 7.19 LET*

```lisp
; doc-test: skip (syntax template, not runnable code)
(let* ((var1 val1) (var2 val2) …) body…)
```

Sequential bindings — each `val` is evaluated with the preceding variables
already bound.

```lisp
(let* ((x 1)
       (y (+ x 1)))
  (* x y))        ; => 2
```

### 7.20 PROG

```lisp
; doc-test: skip (syntax template, not runnable code)
(prog (var…) statement…)
```

Execute a block with local variables (initialised to `NIL`) and optional labels
for `GO`. See [section 12](#12-prog-go-and-return).

### 7.21 RETURN

```lisp
; doc-test: skip (syntax template, not runnable code)
(return value)
```

Exit the enclosing `PROG`, returning `value`. Only valid inside `PROG`.

### 7.22 GO

```lisp
; doc-test: skip (syntax template, not runnable code)
(go label)
```

Jump to `label` inside the enclosing `PROG`. `label` must be a symbol atom
directly in the `PROG` body.

### 7.23 FOR

```lisp
; doc-test: skip (syntax template, not runnable code)
(for (var start end) body…)
(for (var start end step) body…)
```

Inclusive integer loop. `var` runs from `start` to `end` (inclusive) in
increments of `step` (default 1). No per-iteration frame allocation.

```lisp
(for (i 1 10)
  (print i))           ; prints 1 2 3 … 10

(for (i 0 20 2)
  (print i))           ; prints 0 2 4 … 20
```

Returns `NIL`.

### 7.24 WHILE

```lisp
; doc-test: skip (syntax template, not runnable code)
(while condition body…)
```

Loop while `condition` is truthy. No per-iteration frame allocation.

```lisp
(def n 0)
(while (< n 5)
  (setq n (+ n 1)))
n   ; => 5
```

### 7.25 VAU / $VAU

```lisp
; doc-test: skip (syntax template, not runnable code)
(vau  (operands-param env-param) body…)
($vau (operands-param env-param) body…)
```

Kernel-style operative. `operands-param` is bound to the **unevaluated** operand
cons list; `env-param` is bound to the **caller's environment** as a
`LispVal::Environment`. The body runs in the vau's lexical environment.

```lisp
(def my-if
  (vau (ops e)
    (if (eval (car ops) e)
        (eval (cadr ops) e)
        (eval (caddr ops) e))))
```

---

## 8. Built-in Functions

### 8.1 Arithmetic

All arithmetic auto-promotes to float when any argument is a float.

| Function | Syntax | Description |
|----------|--------|-------------|
| `+` / `PLUS` | `(+ n…)` | Sum (0 args → 0) |
| `-` / `DIFFERENCE` | `(- n…)` | Subtract (1 arg → negate) |
| `*` / `TIMES` | `(* n…)` | Product (0 args → 1) |
| `/` / `QUOTIENT` | `(/ n…)` | Divide |
| `EXPT` | `(expt base exp)` | Power |
| `REMAINDER` | `(remainder n m)` | Integer remainder (sign of dividend) |
| `MOD` | `(mod n m)` | Euclidean modulo (0 ≤ r < \|m\|) |
| `ADD1` / `1+` | `(add1 n)` | Increment by 1 |
| `SUB1` / `1-` | `(sub1 n)` | Decrement by 1 |
| `ABS` | `(abs n)` | Absolute value |
| `MAX` | `(max n…)` | Maximum |
| `MIN` | `(min n…)` | Minimum |
| `RANDOM` | `(random n)` | Random integer 0…n−1 |

```lisp
(+ 1 2 3)           ; => 6
(- 10 3)            ; => 7
(* 2 3 4)           ; => 24
(/ 10 3)            ; => 3  (integer division)
(/ 10.0 3)          ; => 3.3333333333333335
(expt 2 10)         ; => 1024
(remainder 17 5)    ; => 2
(mod -7 3)          ; => 2
(mod 7 -2)          ; => 1  (Euclidean: never negative)
```

Overflow: checked arithmetic; on overflow the `"OVERFLOW"` condition flag is
set and wrapping semantics apply.

### 8.2 Numeric predicates

| Function | Description |
|----------|-------------|
| `ZEROP` | True if argument is 0 |
| `PLUSP` | True if argument > 0 |
| `MINUSP` | True if argument < 0 (stdlib) |
| `ONEP` | True if argument = 1 (stdlib) |
| `EVENP` | True if integer is even |
| `ODDP` | True if integer is odd |
| `FIXP` | True if integer |
| `FLOATP` | True if float |
| `NUMBERP` | True if integer or float |

### 8.3 Comparison

| Function | Syntax | Description |
|----------|--------|-------------|
| `=` / `EQUAL-NUMBER` | `(= a b)` | Numeric equality |
| `<` / `LESSP` | `(< a b)` | Numeric less-than |
| `>` / `GREATERP` | `(> a b)` | Numeric greater-than |
| `FLOAT-EQUAL` | `(float-equal a b)` | Float equality |
| `FLOAT-LESSP` | `(float-lessp a b)` | Float less-than |
| `FLOAT-GREATERP` | `(float-greaterp a b)` | Float greater-than |

### 8.4 Bitwise operations

| Function | Description |
|----------|-------------|
| `LOGIOR` | Bitwise inclusive OR |
| `LOGAND` | Bitwise AND |
| `LOGXOR` | Bitwise XOR |
| `LOGNOT` | Bitwise NOT |
| `LEFTSHIFT` | Left shift (negative = right shift) |
| `ASH` | Arithmetic shift |
| `ROT` | Rotate bits |

```lisp
(logior #b1010 #b0101)   ; => 15
(logand #b1111 #b1010)   ; => 10
(leftshift 1 4)           ; => 16
```

### 8.5 List operations

| Function | Syntax | Description |
|----------|--------|-------------|
| `CONS` | `(cons a b)` | Build a cons cell |
| `CAR` | `(car list)` | First element |
| `CDR` | `(cdr list)` | Rest of list |
| `LIST` | `(list x…)` | Build a proper list |
| `ATOM` | `(atom x)` | True if not a cons cell |
| `CONSP` | `(consp x)` | True if cons cell (stdlib) |
| `NULL` | `(null x)` | True if NIL (stdlib) |
| `NTH` | `(nth n lst)` | N-th element (0-based) |
| `NTHCDR` | `(nthcdr n lst)` | N-th CDR |
| `LAST` | `(last lst)` | Last element |
| `EFFACE` / `DELETE` | `(efface x lst)` | Remove first occurrence of `x` |
| `LENGTH` | `(length lst)` | Number of elements (stdlib) |
| `REVERSE` | `(reverse lst)` | Reverse list (stdlib) |
| `APPEND` | `(append l1 l2)` | Concatenate lists (stdlib) |
| `MEMBER` | `(member x lst)` | Search by EQUAL (stdlib) |
| `ASSOC` | `(assoc key alist)` | Search association list by EQUAL |
| `SUBST` | `(subst new old tree)` | Substitute in tree |
| `SUBLIS` | `(sublis alist tree)` | Batch substitute |
| `MAPCAR` | `(mapcar fn lst)` | Map function over list |
| `MAPLIST` | `(maplist fn lst)` | Map over tails |

```lisp
(car '(a b c))             ; => A
(cdr '(a b c))             ; => (B C)
(cons 1 '(2 3))            ; => (1 2 3)
(list 1 2 3)               ; => (1 2 3)
(nth 2 '(a b c d))         ; => C
(mapcar #'add1 '(1 2 3))   ; => (2 3 4)
(assoc 'b '((a 1) (b 2)))  ; => (B 2)
```

### 8.6 CXR compositions (stdlib)

`CAAR`, `CADR`, `CDAR`, `CDDR` (2-level), `CAAAR`…`CDDDR` (3-level),
`CAAAAR`…`CDDDDR` (4-level) — 30 functions total.

```lisp
(cadr '(a b c))    ; => B   (= (car (cdr lst)))
(caddr '(a b c))   ; => C
(caadr '(a (b c))) ; => B   (= (car (car (cdr lst))))
```

### 8.7 Predicates

| Function | Description |
|----------|-------------|
| `EQ` | Pointer equality (atoms/symbols) |
| `EQUAL` | Structural equality (stdlib) |
| `ATOM` | True if not a cons |
| `SYMBOLP` | True if symbol |
| `STRINGP` | True if string |
| `FUNCTIONP` | True if callable (lambda/fexpr/macro/builtin/native) |
| `MACROP` | True if macro |
| `ARRAYP` | True if array |
| `EXTENSION-P` | True if extension value |
| `BOUNDP` | True if symbol has a binding |
| `NOT` | Logical negation |

```lisp
(eq 'foo 'foo)          ; => T   (same interned symbol)
(eq '(1 2) '(1 2))      ; => ()  (different allocations)
(equal '(1 2) '(1 2))   ; => T   (structural equality)
(symbolp 'x)            ; => T
(stringp "hi")          ; => T
```

### 8.8 String and symbol functions

| Function | Syntax | Description |
|----------|--------|-------------|
| `CONCAT` | `(concat s…)` | Concatenate strings |
| `INDEX` | `(index s n)` | Character at position n (as symbol) |
| `EXPLODE` | `(explode sym)` | Symbol name → list of char symbols |
| `IMPLODE` | `(implode lst)` | List of char symbols → symbol |
| `MAKNAM` | `(maknam lst)` | Concatenate symbol names |
| `GENSYM` | `(gensym)` | Generate unique uninterned symbol |
| `INTERN` | `(intern str)` | Intern a string as a symbol |

```lisp
(concat "hello" ", " "world")   ; => "hello, world"
(explode 'abc)                  ; => (A B C)
(implode '(h e l l o))         ; => HELLO
(symbolp (gensym))              ; => T   a fresh symbol (G0001, G0002, …) on each call
```

### 8.9 I/O (requires `IO` capability)

| Function | Description |
|----------|-------------|
| `READ` | Read one s-expression from stdin |
| `PRIN1` | Print with quotes/escapes (no newline) |
| `PRINC` | Print without quotes (no newline) |
| `PRINT` | Print all args (no newline) |
| `TERPRI` | Print a newline |
| `SPACES` | Print N spaces |

`READ` requires the `IO` feature enabled. `PRIN1`, `PRINC`, `PRINT`, `TERPRI`,
`SPACES` do not require a feature flag.

### 8.10 Evaluation and application

| Function | Syntax | Description |
|----------|--------|-------------|
| `EVAL` | `(eval expr)` or `(eval expr env)` | Evaluate expression |
| `APPLY` | `(apply fn args-list)` | Call function with args from list |
| `FUNCALL` | `(funcall fn arg…)` | Call function with evaluated args |
| `EVLIS` | `(evlis lst env)` | Evaluate list of expressions |
| `EVCON` | `(evcon clauses env)` | Evaluate conditional clauses |
| `MACROEXPAND` | `(macroexpand form)` | Expand macro one step |

```lisp
(eval '(+ 1 2))                  ; => 3
(apply #'+ '(1 2 3))             ; => 6
(funcall #'+ 1 2 3)              ; => 6
(macroexpand '(when t (print 1))) ; => (IF T (PROGN (PRINT 1)) ())
```

### 8.11 Environment functions

| Function | Description |
|----------|-------------|
| `THE-ENVIRONMENT` | Return current lexical environment |
| `MAKE-ENVIRONMENT` | Create a new environment (optionally with parent) |
| `CURRENT-ENVIRONMENT` | Return hash table of all visible bindings |

### 8.12 Error handling

| Function | Syntax | Description |
|----------|--------|-------------|
| `ERROR` | `(error msg)` | Raise a runtime error |
| `ERRORSET` | `(errorset 'form)` | Evaluate a quoted form, catching errors |

```lisp
(errorset '(+ 1 2))          ; => (3)    — list wraps success value
(errorset '(error "oops"))   ; => ()     — NIL on error
(errorset '(/ 1 0))          ; => ()     — caught division by zero
```

### 8.13 Feature/capability management

| Function | Description |
|----------|-------------|
| `FEATURE-ENABLED-P` | Test if capability is enabled |
| `FEATURES` | List all enabled capabilities |

```lisp
(feature-enabled-p "SHELL")   ; => ()  sandboxed; T once the host or CLI grants SHELL
(features)                    ; => ()  the list of enabled capability names
```

### 8.14 Shell (requires `SHELL` capability)

```lisp
; doc-test: skip (needs the SHELL capability and a host shell)
(shell "ls -la")
; => (0 "total 48\ndrwxr-xr-x …\n" "")
;     exit-code  stdout              stderr
```

See shell helpers in [section 9.7](#97-shell-helpers).

### 8.15 File I/O (capability-gated)

```lisp
; doc-test: skip (needs filesystem capabilities and files on disk)
(read-file "notes.txt")          ; requires READ-FS
(write-file "out.txt" "hello")   ; requires CREATE-FS
(make-temp-file "lamedh-")       ; requires TEMP-FS
```

---

## 9. Standard Library

All modules are embedded in the binary at compile time. The CLI and
`Environment::with_prelude` start with the **Prelude**. Every other library,
records, modules, variants and types included, is optional and
never autoloads: load one with `(require 'NAME)`, or start the CLI with
`--library NAME`. Calling a function from a library that is not loaded fails
with an error naming the library. `Environment::with_stdlib` loads every
library.

### 9.1 `00-core.lisp` — Core macros

**`DEFUN`** — the primary function definition macro:

```lisp
; doc-test: skip (syntax template, not runnable code)
(defun name (param…) body…)
(defun name (param…) "docstring" body…)
```

Desugars to `(def name (lambda (param…) body…))` with docstring stored on the
symbol plist.

```lisp
(defun square (x)
  "Return X squared."
  (* x x))

(square 7)   ; => 49
(documentation 'square)   ; => "Return X squared."
```

**`PROG2`** — evaluate all args, return second:

```lisp
(prog2 1 2 3)   ; => 2
```

**`CSET` / `CSETQ`** — aliases for `SETQ`.

### 9.2 `01-list.lisp` — List operations

| Function | Description |
|----------|-------------|
| `APPEND` | Concatenate two lists |
| `MEMBER` | Find first element `EQUAL` to key |
| `LENGTH` | Count elements |
| `REVERSE` | Reverse a list |
| `PAIRLIS` | Zip two lists into an alist |
| `NULL` | Test for NIL |
| `CONSP` | Test for cons cell |
| `LISTP` | Test for list (cons or nil) |
| `COPY` | Deep copy structure |
| `SASSOC` | Search alist with fallback thunk |
| `MAPC` | Map for side effects (returns original list) |
| `MAPCON` | Map over tails, concatenate results |

```lisp
(append '(a b) '(c d))           ; => (A B C D)
(member 'b '(a b c))             ; => (B C)
(length '(a b c d))              ; => 4
(reverse '(1 2 3))               ; => (3 2 1)
(pairlis '(a b) '(1 2))         ; => ((A . 1) (B . 2))
```

### 9.3 `02-cxr.lisp` — CAR/CDR compositions

All 30 compositions from `CAAR` to `CDDDDR`, generated via the `DEFCXR` macro.

```lisp
(cadr '(a b c))       ; => B
(caddr '(a b c))      ; => C
(caadr '(1 (2 3)))    ; => 2
(cddr '(a b c d))     ; => (C D)
```

### 9.4 `03-meta.lisp` — Metaprogramming

**`DOCUMENTATION`** — retrieve the docstring of a symbol:

```lisp
; doc-test: require help-data
(documentation 'car)
; => "Returns the first element of a list (the car of a cons cell)."

(defun square (x) "Return X squared." (* x x))
(documentation 'square)    ; => "Return X squared."
```

A symbol's own `"docstring"` property wins; otherwise `DOCUMENTATION` falls
back to the help database, which is present only once `help-data` is loaded
(`(require 'help-data)`).

### 9.5 `04-predicates.lisp` — Predicates

**`EQUAL`** — structural (deep) equality:

```lisp
(equal '(1 2 3) '(1 2 3))   ; => T
(equal "hi" "hi")            ; => T
(equal 'a 'a)                ; => T (same as EQ for symbols)
```

### 9.6 `05-math.lisp` — Math utilities

| Function | Description |
|----------|-------------|
| `ONEP` | True if = 1 |
| `MINUSP` | True if < 0 |
| `ADD1` | n + 1 |
| `SUB1` | n − 1 |
| `MAX` | Maximum of arguments |
| `MIN` | Minimum of arguments |
| `ABS` | Absolute value |

### 9.7 Shell helpers (`07-shell.lisp`)

Requires the `SHELL` capability, and `(require 'shell)`. The helpers wrap the
flat `SHELL` builtin and live in the `SHELL` module: call them qualified
(`shell:sh`) or bind them flat with `(import shell)`.

| Function | Description |
|----------|-------------|
| `SHELL-EXIT-CODE` | Extract exit code from shell result |
| `SHELL-STDOUT` | Extract stdout string |
| `SHELL-STDERR` | Extract stderr string |
| `SHELL-OK-P` | True if exit code = 0 |
| `SH` | Run command; return stdout or signal error |

```lisp
; doc-test: skip (needs the SHELL capability and a host shell)
(require 'shell)
(shell:sh "echo hello")          ; => "hello\n"
(shell:shell-ok-p (shell "ls"))  ; => T
(import shell)
(sh "echo hello")                ; => "hello\n"
```

### 9.8 Kernel vau forms (`08-vau.lisp`)

Kernel-style derived control forms:

| Form | Description |
|------|-------------|
| `$IF` | Vau-based if |
| `$AND` | Vau-based short-circuit and |
| `$OR` | Vau-based short-circuit or |
| `$SEQUENCE` | Vau-based sequence |

### 9.9 Lisp 1.5 Appendix A (`09-lisp15.lisp`)

Historical Lisp 1.5 functions:

| Function | Description |
|----------|-------------|
| `PAIR` | Zip two lists (like PAIRLIS without CONS) |
| `PROP` | Search property list |
| `FLAG` | Set flag on list of symbols |
| `REMFLAG` | Remove flag from symbols |
| `MAP` | Apply to successive tails |
| `SEARCH` | Search with predicate |
| `RECIP` | `1 / x` as float |
| `SELECT` | Fexpr-based switch statement |
| `TRACE` / `UNTRACE` | Print each call's arguments and result; undo (library `instrument`) |

### 9.10 Testing framework (`10-testing.lisp`)

```lisp
; doc-test: require testing
(require 'testing)
(deftest my-test
  (assert-equal (+ 1 2) 3)
  (assert-true  (> 5 0))
  (assert-false (= 1 2))
  (assert-nil   nil))

(run-tests)    ; => T   runs every registered test and prints a report
(clear-tests)  ; => ()  clears the test registry
```

Assertion macros:

| Macro | Description |
|-------|-------------|
| `ASSERT-EQUAL` | Fail if values not EQUAL |
| `ASSERT-TRUE` | Fail if value is falsy |
| `ASSERT-FALSE` | Fail if value is truthy |
| `ASSERT-NIL` | Fail if value is not NIL |

### 9.11 Source optimizer (`11-optimizer-vau.lisp`)

Lisp-level optimizer passes that call the built-in `OPTIMIZE` constant folder.
Load them with `(require 'optimizer-vau)`:

```lisp
; doc-test: require optimizer-vau
(require 'optimizer-vau)
(optimize-form '(+ 1 2))          ; => 3
(optimize-form '(if t 42 99))     ; => 42
($opt (+ 1 2 3))                  ; => 6   evaluated after optimization
```

Passes applied:
- Dead-binding removal (pure init, zero uses)
- Atom inlining (single use, not mutated)
- `PROGN` flattening
- `IF` constant-condition detection

### 9.12 The other libraries

Every file in `lib/` is listed in [the standard library
overview](docs/standard_library.md). The libraries beyond the Lisp 1.5 layer,
by area:

| Area | Libraries (`require` name) | Chapter |
|------|----------------------------|---------|
| Records, sums, protocols, types | `condensation`, `variants`, `types`; protocols are in the Prelude | [4](docs/manual/04-records-and-types.md) |
| Type checking and compile decisions | core: `46-hm-check.lisp` (no `require` name); library: `typed-island` | [9](docs/manual/09-jit-and-embedding.md), [16](docs/manual/16-portable-type-checking.md) |
| Modules | core: `modules` | [10](docs/manual/10-modules.md) |
| Lamedh Core: elaboration and `core-eval` | `elaborate` | [15](docs/manual/15-lamedh-core.md) |
| Patterns, rules, instrumentation | `match`, `rules`, `instrument`, `call-graph` | [8](docs/manual/08-patterns-and-metaprogramming.md), [6](docs/manual/06-conditions-and-restarts.md) |
| Guards | `guard` | [7](docs/manual/07-sandbox-guards-concurrency.md) |
| Ports | `text`, `ports` | [11](docs/manual/11-ports-and-io.md) |
| Codecs | `base64`, `hex`, `url`, `json`, `mime` | [12](docs/manual/12-codecs.md) |
| Networking | `net`, `tcp`, `udp`, `tls`, `http` | [13](docs/manual/13-networking.md) |
| OS | `os`, `os-linux` | [14](docs/manual/14-os.md) |
| Regular expressions; a hash table in pure Lamedh | `regex`, `hashtable` | |

```lisp
; doc-test: require url
(url:parse-query "a=1&b=x%20y")
; => (("a" . "1") ("b" . "x y"))
```

---

## 10. Environments and Scoping

### 10.1 Lexical scoping (default)

Functions capture their definition environment. A variable reference walks the
lexical parent chain:

```lisp
(def x 10)
(defun get-x () x)      ; x captured from definition scope
(let ((x 99))
  (get-x))              ; => 10  (lexical, not 99)
```

### 10.2 Dynamic (special) scoping

Variables declared with `DEFDYNAMIC` / `DEFVAR` are looked up on the call
stack:

```lisp
(defdynamic *indent* 0)

(defun show (msg)
  (princ (make-string *indent* #\space))
  (princ msg)
  (terpri))

(defun with-indent (body-fn)
  (let ((*indent* (+ *indent* 2)))
    (funcall body-fn)))

(show "top")
(with-indent (lambda () (show "indented")))
```

The `*earmuffs*` naming convention is a signal but not enforced — use
`DEFDYNAMIC` to register.

### 10.3 SETQ scoping

`SETQ` searches the lexical chain first, then the dynamic chain. If the variable
is not found anywhere, it is created in the current frame (supports interactive
top-level definitions).

### 10.4 First-class environments

```lisp
(def e (the-environment))
(eval '(+ x y) e)          ; evaluate in captured env
(make-environment)          ; fresh root env
(make-environment e)        ; child of e
```

### 10.5 Symbol interning

All symbols are stored once per name in the global `SymbolTable`. Two
occurrences of `FOO` share the same `Rc<RefCell<Symbol>>`.  `EQ` is therefore
O(1) pointer equality:

```lisp
(eq 'foo 'foo)    ; => T  (same Rc pointer)
```

---

## 11. Functions, Macros, Fexprs, and Vau

### Calling conventions summary

| Type | Args received | Body produces | Result |
|------|--------------|---------------|--------|
| Lambda | Evaluated | Any expression | Body value |
| Fexpr | Unevaluated list | Any expression | Body value directly |
| Macro | Unevaluated | A Lisp form | Form is evaluated |
| Vau | Unevaluated list + caller's env | Any expression | Body value directly |

### Lambda — lexical closure

```lisp
(lambda (x y) (+ x y))
(lambda (x &rest rest) (cons x rest))
```

Call creates a child environment whose lexical parent is the closure's captured
environment and whose dynamic parent is the caller's environment.

### Macro — code generator

```lisp
(defmacro swap! (a b)
  (let ((tmp (gensym)))
    `(let ((,tmp ,a))
       (setq ,a ,b)
       (setq ,b ,tmp))))

(def x 1) (def y 2)
(swap! x y)
x   ; => 2
y   ; => 1

; A macro call is expanded when the code around it is defined. MACROEXPAND
; shows the expansion; the gensym's number varies from run to run:
;   (LET ((G0001 X)) (SETQ X Y) (SETQ Y G0001))
(car (macroexpand '(swap! x y)))   ; => LET
```

### Fexpr — value-returning special form

```lisp
(defexpr my-list (args) args)
(my-list a b c)   ; => (A B C)  — unevaluated symbols!

(defexpr my-and (args)
  (if (null args) t
      (if (eval (car args))
          (eval (cons 'my-and (cdr args)))
          nil)))
```

### Vau — full operative

```lisp
(def $define
  (vau (ops e)
    (eval (list 'def (car ops) (eval (cadr ops) e)) e)))

($define answer (* 6 7))
answer   ; => 42
```

---

## 12. PROG, GO, and RETURN

`PROG` provides labeled-statement control flow (Lisp 1.5 style).

```lisp
; doc-test: skip (syntax template, not runnable code)
(prog (local-vars…)
  statement-or-label
  …)
```

- Atoms (symbols) in the body are **labels**.
- Non-atom forms are statements.
- `(GO label)` jumps to a label.
- `(RETURN value)` exits the PROG.
- Local variables are initialised to `NIL`.
- Returns `NIL` if control falls off the end.

```lisp
; Count to 10 with PROG/GO
(prog (i result)
  (setq i 1)
  (setq result 0)
  loop
  (if (> i 10) (return result) nil)
  (setq result (+ result i))
  (setq i (+ i 1))
  (go loop))
; => 55
```

```lisp
; Early exit
(prog ()
  (print "before")
  (return 42)
  (print "never reached"))
; => 42
```

---

## 13. Loops: FOR and WHILE

### FOR — counted integer loop

```lisp
; doc-test: skip (syntax template, not runnable code)
(for (var start end) body…)
(for (var start end step) body…)
```

- `start`, `end`, `step` must be integers.
- Range is **inclusive** on both ends.
- Negative `step` counts down.
- No per-iteration environment frame (efficient).
- Returns `NIL`.

```lisp
(def total 0)
(for (i 1 100)
  (setq total (+ total i)))
total   ; => 5050

; Sum of even numbers 0..20
(def sum 0)
(for (i 0 20 2)
  (setq sum (+ sum i)))
sum   ; => 110
```

### WHILE — conditional loop

```lisp
; doc-test: skip (syntax template, not runnable code)
(while condition body…)
```

```lisp
(def n 10)
(def result 1)
(while (> n 0)
  (setq result (* result n))
  (setq n (sub1 n)))
result   ; => 3628800  (10!)
```

---

## 14. Hash Tables

Mutable key-value stores. Keys and values are arbitrary `LispVal`.

```lisp
(def h (make-hash-table))

(set-bang h 'x 42)          ; insert/update
(set-bang h "name" "Alice")

(gethash h 'x)              ; => 42
(get 'sym 'indicator)       ; property-list lookup, not hash-table lookup

(keys h)                    ; insertion order
(length (keys h))           ; => 2

(remhash h 'x)              ; remove key
(gethash h 'x)              ; => ()  (NIL if not found)
```

`CURRENT-ENVIRONMENT` returns a hash table of all bindings visible in the
current environment.

---

## 15. Arrays

0-indexed mutable vectors (Lisp 1.5 style).

```lisp
(def a (array 5))           ; create array of length 5, all NIL

(store a 0 "zero")          ; set element
(store a 1 42)
(store a 2 '(a b c))

(fetch a 0)                 ; => "zero"
(fetch a 1)                 ; => 42

(array-length* a)           ; => 5
(arrayp a)                  ; => T
```

---

## 16. Property Lists

Every interned symbol carries a **property list** (plist) — a map of
string keys to `LispVal` values.

```lisp
(putp 'foo "color" "red")         ; set property
(getp 'foo "color")               ; => "red"
(plist 'foo)                      ; => ("color" "red")  all properties, flat
(remprop 'foo "color")            ; remove property
(getp 'foo "color")               ; => ()

; Docstrings are stored under "docstring"
(putp 'my-fn "docstring" "Does something.")
(documentation 'my-fn)            ; => "Does something."
```

**`DEFLIST`** — batch set a property on a list of symbols:

```lisp
(deflist '((foo value1) (bar value2)) 'myprop)
; equivalent to:
; (putp 'foo "MYPROP" value1)
; (putp 'bar "MYPROP" value2)
```

Lisp 1.5 flag operations (from `09-lisp15.lisp`; load it with `(require 'lisp15)`):

```lisp
; doc-test: require lisp15
(require 'lisp15)
(flag '(foo bar baz) 'IMPORTANT)
; sets the "IMPORTANT" property to T on foo, bar, baz
(getp 'bar "IMPORTANT")      ; => T

(remflag '(foo) 'IMPORTANT)
; removes "IMPORTANT" from foo
(getp 'foo "IMPORTANT")      ; => ()
```

---

## 17. Records

`DEFRECORD` is the one record definition form (since 0.3). It is part of the
core library (`lib/20-condensation.lisp`), so no `require` is needed.

```lisp
; doc-test: skip (syntax template, not runnable code)
(defrecord name (field type) … [(:invariant expr…)] [(:derive target…)])
(defrecord (name param…) (field type) …)    ; parametric record
```

```lisp
(require 'condensation)
(defrecord person (name string) (age int64) email)

; Constructor: positional, one argument per field, in declaration order
(def p (make-person "Alice" 30 "alice@example.com"))
p                             ; => #S(PERSON "Alice" 30 "alice@example.com")

; Type predicate
(person-p p)                  ; => T
(person-p "not a person")     ; => ()

; Accessors, and generic read by field name
(person-name p)               ; => "Alice"
(record-ref p 'age)           ; => 30

; Functional update: RECORD-WITH returns a new record, p is unchanged
(def older (record-with p 'age 31))
(person-age older)            ; => 31
(person-age p)                ; => 30
```

Every field is required, positionally:

```lisp
(require 'condensation)
(defrecord person (name string) (age int64) email)
(make-person "Bob")           ; => error: wrong number of arguments
(person-p (make-person "Bob" 40 nil))   ; => T
```

Generated names for `(defrecord person …)`:

- Constructor: `make-person` (positional; every field is required)
- Predicate: `person-p`
- Accessors: `person-name`, `person-age`, `person-email`
- Validator: `validate-person` (checks the `:invariant`; `T` when there is none)

Records are values. There are no mutators and no keyword constructor:
update a field with `(record-with record 'field value)`, one field per call.
`RECORD-REF` and `RECORD-WITH` work on any record.

**Field types.** A field is `(name type)`; a bare `name` means `(name any)`.
Types include `int64`, `float64`, `float32`, `bool`, `char`, `string`,
`symbol`, `(list T)`, `(array T)`, other records and `any`. When every field is
natively storable (the scalar types and arrays of them) the record compiles to
native constructor and accessors; otherwise it uses a dynamic representation.
The surface is the same either way, and `RECORD-COMPILED-P` reports the tier:

```lisp
(require 'condensation)
(defrecord point (x int64) (y int64))
(record-compiled-p 'point)              ; => T
(defrecord tagged (tag symbol) (n int64))
(record-compiled-p 'tagged)             ; => ()
```

**Printing and reading.** Records print as `#S(NAME value…)`, and the reader
accepts `#S(…)` literals, so a record round-trips through print and read:

```lisp
(require 'condensation)
(defrecord point (x int64) (y int64))
(def p #S(point 1 2))
(point-p p)                             ; => T
(equal (make-point 1 2) p)              ; => T
```

**Invariants.** An `(:invariant expr…)` section can refer to the fields by
name. The constructor enforces it; `RECORD-WITH` and `#S` literals bypass the
constructor, so validate explicitly after them:

```lisp
(require 'condensation)
(defrecord account (owner string) (balance int64)
  (:invariant (>= balance 0)))

(account-balance (make-account "bob" 5))      ; => 5
(make-account "bob" -1)                       ; => error: MAKE-ACCOUNT: invariant violated
(validate-account
  (record-with (make-account "bob" 5) 'balance -1))   ; => ()
```

**Derivations.** `(:derive target…)` generates support code from the same
definition: `equality` defines `NAME-equal`, `printer` defines `NAME->plist`
(an alist of field names and values), and `lens` adds the inverse
`plist->NAME` and a round-trip law:

```lisp
(require 'condensation)
(defrecord point (x int64) (y int64) (:derive equality printer lens))
(point-equal (make-point 1 2) (make-point 1 2))   ; => T
(point->plist (make-point 1 2))                   ; => ((X . 1) (Y . 2))
(plist->point '((x . 4) (y . 5)))                 ; => #S(POINT 4 5)
```

**Types.** Every record is a nominal type in the checker: another record with
the same fields is still a different type. Records are also row-subsumable: a
function that reads fields through `RECORD-REF` accepts every record that has
those fields.

```lisp
(require 'condensation)
(defrecord item (name string) (value int64))
(defrecord gem  (value int64) (color symbol))
(defun worth (x) (record-ref x 'value))
(worth (make-item "ring" 3))    ; => 3
(worth (make-gem 9 'red))       ; => 9
(see-type 'worth)
; => (CHECKED (FORALL (A B) (-> ((RECORD ((VALUE A)) B)) A)))
```

A parametric record takes type parameters in its head:

```lisp
(require 'condensation)
(defrecord (duo a b) (fst a) (snd b))
(duo-snd (make-duo 1 'x))       ; => X
(see-type 'duo-fst)             ; => (DECLARED (FORALL (A B) (-> ((DUO A B)) A)))
```

Typed code can name a record type in signatures and `LET-TYPED` annotations:

```lisp
; doc-test: skip (DEFUN-TYPED compiles, which the doc-test harness's fuel fence forbids)
(defrecord foo (n int64))

(defun-typed (read-foo int64) ((x foo))
  (let-typed ((local foo x))
    (foo-n local)))

(read-foo (make-foo 7))         ; => 7
(see-type 'read-foo)
; (TYPED (-> (FOO) INT64) COMPILED) with the default JIT build
```

`LET-TYPED` annotations use the same type parser as function signatures, so
scalar types, arrays, and records can be pinned locally.

`DEFSTRUCT` was removed in 0.3, together with its keyword constructor and its
`set-NAME-FIELD!` mutators, and so was `DEFCONCEPT`; `DEFRECORD` covers both.
`DEFSTRUCT-TYPED` survives only as internal machinery behind the compiled tier.

---

## 18. Error Handling

### Signalling errors

```lisp
(def x 7)
(error (concat "bad value: " (prin1-to-string x)))  ; => error: bad value: 7
(error "something went wrong")                      ; => error
(errorset '(error "caught"))                        ; => ()
```

### Catching errors with ERRORSET

`ERRORSET` takes a **quoted** form (Lisp 1.5 style), evaluates it, and returns
`(value)` (a list wrapping the value) on success, or `()` (NIL) on any error:

```lisp
(errorset '(+ 1 2))          ; => (3)
(errorset '(error "oops"))   ; => ()

(def result (errorset '(/ 10 2)))
(if (null result)
    "error!"
    (car result))            ; => 5

; Recover from a bad call
(def r (errorset '(/ 1 0)))
(null r)                     ; => T
```

`HANDLER-CASE` catches an error and gives the handler the condition:

```lisp
(handler-case (error "oops")
  (error (e) (error-message e)))   ; => "oops"
```

### LispError variants (Rust)

| Variant | When |
|---------|------|
| `Generic(String)` | All user-visible runtime errors |
| `Return(LispVal)` | Internal: `(RETURN val)` signal from PROG |
| `Go(String)` | Internal: `(GO label)` signal from PROG |

`Return` and `Go` are control-flow signals, not true errors. They should not
escape a top-level `eval_str` call; if they do, it is a bug.

---

## 19. Condition Flags

Global boolean flags, distinct from feature flags. Used to pass state between
Lisp and host code, or to signal exceptional conditions (e.g. overflow).

```lisp
(set-flag "OVERFLOW")         ; set to true
(flag-set-p "OVERFLOW")       ; => T
(clear-flag "OVERFLOW")       ; set to false
(clear-all-flags)             ; clear all flags
```

The arithmetic system sets `"OVERFLOW"` when checked arithmetic overflows and
continues with wrapping semantics.

From Rust:

```rust
env.set_flag("DEBUG");
env.flag_set("DEBUG");    // → true
env.clear_flag("DEBUG");
```

---

## 20. Capabilities and Sandboxing

All potentially dangerous operations are gated behind **feature flags** that are
**off by default**. The host must opt in explicitly.

| Feature | Operations gated |
|---------|-----------------|
| `SHELL` | `(shell cmd)` — run subprocesses |
| `READ-FS` | `load-file`, `read-file`, metadata, and directory queries |
| `CREATE-FS` | file writes and filesystem mutation |
| `TEMP-FS` | temporary-file and temporary-directory creation |
| `IO` | `(read)` — read s-expression from stdin |
| `NET-DNS` | name resolution (`net:resolve`) |
| `NET-CONNECT` | outbound TCP/UDP (`tcp:connect`, HTTP client) |
| `NET-LISTEN` | inbound sockets (`tcp:listen`, `udp:bind`, `http:serve`) |
| `OS-ENV` | reading environment variables |
| `OS-ENV-WRITE` | setting and unsetting environment variables |
| `OS-PROCESS` | spawning and controlling processes (`os:spawn`) |
| `OS-SIGNAL` | sending signals (`os:signal!`) |

The CLI grants every capability unless started with `--sandbox`; the library
API starts with none. `with-capabilities` and `sandboxed`
(`lib/22-guard.lisp`) narrow the set for a dynamic extent.

```lisp
; From Lisp, inspect capabilities:
(feature-enabled-p "SHELL")
(features)
```

```rust
// From Rust, grant capabilities explicitly:
env.enable_feature("SHELL");
env.enable_feature("READ-FS");
```

Because `SharedState` is shared across the whole environment chain, enabling a
feature anywhere enables it everywhere in that interpreter session.

Custom capabilities can be checked in host functions:

```rust
env.register_fn("my-op", |args, env| {
    if !env.feature_enabled("MY-FEATURE") {
        return Err(LispError::Generic("MY-FEATURE not enabled".into()));
    }
    // … safe to proceed
});
```

---

## 21. The Optimizer

### Built-in constant folder (Rust)

`(OPTIMIZE expr)` applies the Rust-level constant-folding pass:

```lisp
(optimize '(+ 1 2 3))             ; => 6
(optimize '(* 3 4))               ; => 12
(optimize '(+ x 0))               ; => (+ X 0)  (an error unless x is a number)
(optimize '(if t 42 99))          ; => 42
(optimize '(if nil "a" "b"))      ; => "b"
(optimize '(progn 1 2 x))         ; => X  (literals 1, 2 dropped)
```

Transforms applied:
- Constant folding: `(+ 1 2)` → `3`
- Branch elimination: `(if t a b)` → `a`, `(if nil a b)` → `b`
- PROGN pruning: non-final forms that have no effect and cannot signal are
  dropped; `(progn x)` → `x`

Only forms in evaluation positions are rewritten. Quoted data, quasiquote
templates, clause data, parameter lists and the operands of macros, fexprs,
vau operatives and unknown or locally bound operators come back as written, so
a `(when ...)` or `(case ...)` form is not optimized inside. Define functions
before optimizing code that calls them.

### Lisp-level passes (`11-optimizer-vau.lisp`)

`(OPTIMIZE-FORM expr)` applies all Lisp-level passes then calls the Rust
folder. The passes are an optional library: `(require 'optimizer-vau)`.

```lisp
; doc-test: require optimizer-vau
(optimize-form '(let ((x 1)) (+ x 0)))   ; => 1
; atom inlining + constant folding

($opt (let ((x 1)) (+ x 0)))             ; => 1   evaluated after optimization
```

`DEFUN-TYPED-OPT` is the explicit optimizer-to-compiler bridge:

```lisp
; doc-test: skip (DEFUN-TYPED compiles, which the doc-test harness's fuel fence forbids)
(require 'optimizer-vau)
(defun-typed-opt (inc int64) ((x int64))
  (+ x 0))
; optimizer rewrites (+ x 0) to x (x is declared INT64), then DEFUN-TYPED runs
; HM checking and installs the compiled typed edition.
(inc 41)                                 ; => 41
```

Passes:
1. Binding removal and inlining — only around a body that assigns nothing,
   creates no closure and calls only side-effect free primitives
2. Any other initializer moves to its use only if that is the single use and
   the first thing the body evaluates
3. PROGN flattening, and pruning of forms that cannot signal
4. The rulebook (`24-rules.lisp`, `(require 'rules)`)
5. Identities such as `(+ x 0)` → `x`, for `INT64` parameters of
   `DEFUN-TYPED` only

---

## 22. Testing Framework

Load the framework with `(require 'testing)` (the CLI's `--test` flag also
loads it).

```lisp
; doc-test: require testing
; Define a test
(deftest addition-works
  (assert-equal (+ 1 2) 3)
  (assert-equal (+ 0 0) 0)
  (assert-true  (> (+ 5 5) 9)))

(deftest list-operations
  (assert-equal (car '(1 2 3)) 1)
  (assert-equal (length '(a b c)) 3)
  (assert-nil   (cdr '(x))))

; Run all registered tests; T when every assertion passed
(run-tests)   ; => T
; Output:
;   (ASSERTIONS-PASSED 6 FAILED 0)
;   ALL-TESTS-PASSED

; Clear test registry
(clear-tests)
```

Assertion macros:

| Macro | Fails when |
|-------|-----------|
| `(assert-equal a b)` | `(not (equal a b))` |
| `(assert-true x)` | `x` is falsy |
| `(assert-false x)` | `x` is truthy |
| `(assert-nil x)` | `x` is not `NIL` |

---

## 23. The Help System

The help system is implemented entirely in Lisp (`98-help-system.lisp`,
`99-help-data.lisp`). Documentation is registered via `register-doc` calls in
`99-help-data.lisp`.

```lisp
(help)                          ; overview and category list
(help 'car)                     ; detailed help for CAR
(help 'categories)              ; list all categories
(help 'category 'lists)         ; all functions in the "lists" category
(documentation 'append)         ; raw docstring string
```

### Extending the help system

`REGISTER-DOC` lives in the `help-system` library; load it with
`(require 'help-system)` (the REPL loads it on the first `(help …)`).

```lisp
; doc-test: require help-system
(register-doc 'my-function
  (list
    (cons 'NAME        'my-function)
    (cons 'TYPE        'function)
    (cons 'SYNTAX      "(my-function arg)")
    (cons 'DESCRIPTION "Does something useful.")
    (cons 'EXAMPLES    '(((my-function 1) 2)))
    (cons 'SEE-ALSO    '(other-function))))
(documentation 'my-function)   ; => "Does something useful."
```

---

## 24. Embedding Lamedh in Rust

### Cargo dependency

```toml
[dependencies]
lamedh = { path = "/path/to/lamedh" }
# or, from crates.io:
# lamedh = "0.5"
```

### Minimal embedding

```rust
use lamedh::{eval_str, LispVal, environment::Environment};

fn main() {
    // LispVal/Environment are !Send — create them inside with_large_stack.
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();

        let val = eval_str("(+ 1 2 3)", &env).unwrap();
        assert_eq!(val, LispVal::Number(6));

        println!("{}", lamedh::printer::print(&val));
    });
}
```

### Stack size

The tree-walking evaluator uses large stack frames. Run inside
`lamedh::with_large_stack` (spawns a large thread: 2 GiB release / 1 GiB debug) to avoid stack overflow
before the recursion-depth guard fires.

Alternatives:
- Lower the limit: `lamedh::set_eval_depth_limit(1000)`
- Ensure your own thread has a large stack

### Creating environments

```rust
// Builtins only — no defun, list utilities, etc.
let env = Environment::new_with_builtins();

// Builtins + embedded standard library (recommended)
let env = Environment::with_stdlib();

// Explicitly sandboxed (same as new_with_builtins, communicates intent)
let env = Environment::new_sandboxed();
```

### Evaluating Lisp

```rust
use lamedh::{eval_str, eval_all};

// Single expression
let val: LispVal = eval_str("(+ 1 2)", &env)?;

// Multiple top-level forms
let vals: Vec<LispVal> = eval_all("(def x 1) (+ x 2)", &env)?;

// Load from a file (requires READ-FS if reached through Lisp code)
lamedh::load_file("mylib.lisp", &env)?;

// Load a directory of .lisp files
lamedh::load_directory("mylib/", &env)?;
```

### Value conversion

**Rust → Lisp** (`From<T>` impls):

```rust
LispVal::from(42i64)         // Number(42)
LispVal::from(3.14f64)       // Float(3.14)
LispVal::from(true)          // Symbol("T")
LispVal::from(false)         // Nil
LispVal::from("hello")       // String("hello")
LispVal::from("hello".to_string())

// Build a proper list from an iterator
LispVal::list([1i64, 2, 3])  // (1 2 3)
```

**Lisp → Rust** (`TryFrom<LispVal>` impls):

```rust
let n: i64   = i64::try_from(val)?;
let f: f64   = f64::try_from(val)?;    // also coerces Number
let b: bool  = bool::try_from(val)?;   // Nil → false
let s: String = String::try_from(val)?;
let v: Vec<LispVal> = Vec::try_from(val)?;  // proper list only
```

**Helper methods on `LispVal`**:

```rust
val.as_number()?     // → i64
val.as_float()?      // → f64 (coerces Number)
val.as_str_val()?    // → &str
val.as_list_vec()?   // → Vec<LispVal>
val.is_truthy()      // → bool (only Nil is false)
```

### Registering host functions

```rust
env.register_fn("add-one", |args, _env| {
    if args.len() != 1 {
        return Err(LispError::Generic("add-one: expected 1 arg".into()));
    }
    let n = args[0].as_number()?;
    Ok(LispVal::from(n + 1))
});

// Now callable from Lisp:
// (add-one 41)  => 42
```

The name is uppercased automatically.  The function receives evaluated arguments.

### Enabling capabilities from Rust

```rust
env.enable_feature("SHELL");
env.enable_feature("READ-FS");
env.enable_feature("CREATE-FS");
env.enable_feature("TEMP-FS");
env.enable_feature("IO");

// Check from Rust
if env.feature_enabled("SHELL") { /* … */ }

// Revoke
env.disable_feature("SHELL");
```

### Host-defined extension values

```rust
use lamedh::{LispVal, LispValExtension, LispError};
use std::hash::Hasher;

#[derive(Debug)]
struct MyPoint { x: f64, y: f64 }

impl LispValExtension for MyPoint {
    fn type_name(&self) -> &str { "point" }
    fn display(&self) -> String { format!("#<point {},{}>", self.x, self.y) }
    fn eq_ext(&self, other: &dyn LispValExtension) -> bool {
        other.as_any().downcast_ref::<MyPoint>()
            .map_or(false, |p| p.x == self.x && p.y == self.y)
    }
    fn hash_ext(&self, state: &mut dyn Hasher) {
        use std::hash::Hash;
        self.x.to_bits().hash(state);
        self.y.to_bits().hash(state);
    }
    fn as_any(&self) -> &dyn std::any::Any { self }
}

// Wrap for Lisp
let pt = LispVal::ext(MyPoint { x: 1.0, y: 2.0 });

// Retrieve in a host function
env.register_fn("point-x", |args, _env| {
    if let LispVal::Extension(e) = &args[0] {
        if let Some(p) = e.as_any().downcast_ref::<MyPoint>() {
            return Ok(LispVal::from(p.x));
        }
    }
    Err(LispError::Generic("expected point".into()))
});
```

### Error handling in Rust

```rust
match eval_str("(/ 1 0)", &env) {
    Ok(val)                    => { /* use val */ }
    Err(LispError::Generic(m)) => eprintln!("Lisp error: {m}"),
    Err(e)                     => eprintln!("internal: {e}"),
}
```

`LispError::Return` and `LispError::Go` are PROG control-flow signals and must
not escape a top-level `eval_str` call under normal use.

---

## 25. Cargo Workspace and Dependencies

`Cargo.toml` (the `lamedh` library and the workspace) and `cli/Cargo.toml`
(the `lamedh-cli` binary) are the source of truth; this section summarizes
them for 0.5.0.

### Features

| Feature | Crate | Default | Effect |
|---------|-------|---------|--------|
| `jit` | both | on | Cranelift native backend for typed functions. Off: typed functions run as typed Rust closures. |
| `parallel` | both | on | Sealed-kernel data parallelism (`par-map!`, `par-fill!`) over rayon. Implies `jit`. |
| `concurrency` | both | on | `spawn`, channels, `clone-interpreter`. |
| `net-tls` | `lamedh` | off | rustls-backed `tls` module and `https://` in `http`. Off: `tls:*` calls signal `:tls-unavailable`. |
| `arc-val` | `lamedh` | off | `Arc`/`RwLock` for shared value internals (a stepping stone, not thread safety). |
| `fuzz` | `lamedh` | off | Enables the randomized differential battery in `tests/brutal_correctness.rs`. |
| `mimalloc` | `lamedh-cli` | on | mimalloc as the CLI's global allocator. |

`cargo build --no-default-features` builds the dependency-light library:
the reader, evaluator, standard library, type checker and closure backend,
with no Cranelift, rayon or concurrency. The WebAssembly build uses it.

### Dependency summary

| Crate | Used by | Purpose |
|-------|---------|---------|
| `nom 8.0.0` (pinned) | `lamedh` | Parser combinators for the reader |
| `smallvec 1` | `lamedh` | Compact evaluator argument and frame storage |
| `regex 1` | `lamedh` | The `regex` library (RE2 semantics) |
| `cranelift-* 0.134` | `lamedh`, `jit` | Native-code backend for typed functions |
| `rayon 1.12` | `lamedh`, `parallel` | Sealed-kernel parallelism |
| `rustls 0.23`, `webpki-roots 1`, `rustls-pemfile 2` | `lamedh`, `net-tls` | TLS |
| `rustyline 19` | `lamedh-cli` | REPL line editing and history |
| `clap 4.5` | `lamedh-cli` | Command-line argument parsing |
| `dirs 7` | `lamedh-cli` | REPL history directory |
| `serde_json 1` | `lamedh-cli` | JSON-RPC for `--mcp` |
| `mimalloc 0.1` | `lamedh-cli`, `mimalloc` | Global allocator |

The workspace excludes the benchmark comparison crates
(`benchmarks/*/rust`), `wasm/` and `examples/wasm-game`; each is built
directly.

---

## 26. Architecture Reference

### Module pipeline

```
Source text
    │
    ▼
reader.rs ──── nom-based s-expression parser
                Interns symbols into SymbolTable during parse
    │
    ▼
evaluator.rs ── Tree-walking eval with TCO trampoline
                Special forms + 100+ builtins + user callables
    │   ▲
    │   └── environment.rs
    │         SymbolTable (interning), lexical chain, dynamic chain,
    │         SharedState (features, flags, dynamic var registry)
    │
    ▼
printer.rs ──── LispVal → String (PRIN1 semantics)

optimizer.rs ── Constant-folding source rewriter (pure, no eval)
jit/ ────────── At definition time: HM elaboration to a typed Core, then
                typed Rust closures (runtime.rs) or Cranelift machine code
                (native.rs); see docs/architecture.md
lib.rs ─────── Public API: LispVal, LispError, eval_str, eval_all,
                load_file, load_directory, with_large_stack
```

### LispVal size

Large variants (`Lambda`, `Fexpr`, `Macro`, `Vau`) are `Box`-wrapped to keep
the enum size small. This matters because `LispVal` is cloned constantly during
evaluation.

### TCO trampoline

```
eval(expr, env)
  └── acquire DepthGuard  ← recoverable error if limit exceeded
       └── eval_impl loop
             eval_step(expr, env) → TcoStep::Done(val)
                                 → TcoStep::TailCall(new_expr, new_env)
                                   loop continues, no Rust frame consumed
```

Tail calls in `IF`, `COND`, `PROGN`, `LET`, `LET*`, and function bodies return
`TcoStep::TailCall` and execute without growing the Rust stack. `AND` and `OR`
currently evaluate their final operands through ordinary `eval`, so calls in
those positions are not trampolined.

### Environment structure

```rust
Environment {
    parent: Option<Rc<Environment>>,         // lexical parent
    bindings: Rc<RefCell<BindingMap>>,       // FxHash local frame
    shared: Rc<SharedState>,                 // one Rc across all frames
    dynamic_parent: Option<Rc<Environment>>, // call-stack parent
}

SharedState {
    symbols: SymbolTable,                    // global symbol interning
    condition_flags: HashMap<String, bool>,  // OVERFLOW etc.
    dynamic_vars: HashSet<String>,           // registered specials
    has_dynamic: Cell<bool>,                 // fast-path flag
    features: HashSet<String>,               // enabled capabilities
}
```

`SharedState` is shared across all environments in a session via a single `Rc`
clone — creating a child frame is one refcount bump, not four.

### Symbol lookup performance

| Path | Cost |
|------|------|
| Global symbol read (hot path) | O(1): read symbol value cell directly from interned `Rc` |
| Local frame lookup | O(depth): walk `BindingMap` (FxHash) per frame |
| Dynamic variable lookup | O(dynamic chain depth) |
| `EQ` comparison | O(1): `Rc::ptr_eq` |
| `EQUAL` comparison | O(tree size) |

---

## Appendix A: Differences from Lisp 1.5

| Feature | Lisp 1.5 | Lamedh |
|---------|----------|--------|
| Scoping | Dynamic | **Lexical** default; dynamic opt-in |
| Integers | Fixed-point | `i64` (64-bit signed) |
| Strings | Limited | Full UTF-8 |
| Hash tables | No | Yes (`make-hash-table`) |
| `RPLACA`/`RPLACD`/`NCONC`/`ATTRIB` | Destructive | Not provided: cons cells are immutable |
| `CONS` sharing | Copy | `Rc` sharing (O(1) clone) |
| Macros | No | Yes (`defmacro`) |
| Fexprs | Yes (`FEXPR`) | Yes (`defexpr`) |
| Vau | No | Yes (Kernel-style operative) |
| TCO | No | Yes (trampolined) |
| Garbage collection | Mark-sweep | `Rc` reference counting |
| Tail calls | Stack overflow | Known positions use a trampoline |
| Recursion depth | Stack-limited | Guarded (default 50,000 release / 4,000 debug) |
| Array indexing | 1-based | 0-based |
| Floating point | Separate type | Promotes on mixed arithmetic |

---

## Appendix B: Known Limitations

- **No tail call in `COND` predicate position**: only the last expression of a
  matching clause is TCO.
- **No user-defined reader macros**: quote, quasiquote, `,`/`,@`, function
  shorthand, character, comment, and radix syntax are built in.
- **No continuations**: `CALL/CC` is not available.
- **No tail-recursive `PROG`**: GO/RETURN use `LispError` signals through the
  Rust stack, not trampolining.
- **Single-threaded**: `LispVal`/`Environment` use `Rc` (not `Arc`); the
  interpreter is not `Send`.
- **No incremental GC**: reference counting with `Rc` means circular structures
  leak memory.
- **`TRACE`/`UNTRACE`** live in the `instrument` library, not the core world:
  `(require 'instrument)` first. `(trace 'f)` prints every call's arguments and
  result, indented by call depth, until `(untrace 'f)`.
- **No `READ` from files**: `READ` reads stdin only; there is no
  `WITH-INPUT-FROM-FILE`.

---

## Appendix C: Quick Reference Card

### Defining things

```lisp
(require 'condensation)
(def x 42)                            ; global variable
(def x 42 "docstring")               ; with documentation
(defun f (x y) (+ x y))              ; function
(defun f (x y) "doc" (+ x y))        ; with docstring
(defmacro m (a &rest b) `(,a ,@b))   ; macro
(defexpr e (args) (car args))         ; fexpr
(defdynamic *var* 0)                  ; dynamic variable
(defrecord point (x int64) (y int64)) ; record: make-point, point-p, point-x
```

### Calling things

```lisp
(f 1 2)                    ; regular call
(funcall fn 1 2)           ; call via value
(apply fn '(1 2))          ; call with args as list
(eval '(+ 1 2))            ; evaluate form
```

### Control flow

```lisp
; doc-test: skip (syntax template, not runnable code)
(if test then else)
(cond (t1 e1) (t2 e2) (t default))
(and a b c)
(or  a b c)
(not x)
(progn e1 e2 e3)           ; sequence
(let  ((x 1) (y 2)) body)  ; parallel binding
(let* ((x 1) (y (+ x 1))) body) ; sequential binding
(for  (i 1 10) body)       ; counted loop
(while cond body)          ; conditional loop
(prog (x) label (go label) (return x)) ; labeled block
```

### Lists

```lisp
(cons 'a '(b c))      ; (A B C)
(car '(a b c))        ; A
(cdr '(a b c))        ; (B C)
(cadr '(a b c))       ; B
(list 1 2 3)          ; (1 2 3)
(length '(a b c))     ; 3
(reverse '(1 2 3))    ; (3 2 1)
(append '(a) '(b))    ; (A B)
(mapcar #'add1 '(1 2 3)) ; (2 3 4)
(assoc 'b '((a 1)(b 2))) ; (B 2)
```

### Predicates

```lisp
; doc-test: skip (syntax template, not runnable code)
(null x)     (atom x)    (consp x)    (listp x)
(numberp x)  (fixp x)    (floatp x)   (stringp x)
(symbolp x)  (functionp x) (macrop x)
(zerop n)    (plusp n)   (minusp n)   (evenp n)  (oddp n)
(eq a b)     (equal a b) (not x)      (boundp 'x)
```

### Quoting and quasiquoting

```lisp
; doc-test: skip (syntax template, not runnable code)
'foo            ; (quote foo)
`(a ,b ,c)      ; (quasiquote (a (unquote b) (unquote c)))
#'fn            ; (function fn)
```

### Error handling

```lisp
; doc-test: skip (syntax template, not runnable code)
(error "message")
(errorset 'form)   ; (value) on success, () on error
```

### Hash tables

```lisp
; doc-test: skip (syntax template, not runnable code)
(make-hash-table)
(set-bang h key val)
(gethash h key)
(keys h)
(remhash h key)
```

### Arrays

```lisp
; doc-test: skip (syntax template, not runnable code)
(array n)          ; create
(store a i val)    ; set
(fetch a i)        ; get
(array-length* a)  ; length
```

### Property lists

```lisp
; doc-test: skip (syntax template, not runnable code)
(putp 'sym "key" val)
(getp 'sym "key")
(remprop 'sym "key")
(plist 'sym)
```

### Capabilities

```lisp
; doc-test: skip (needs host capabilities, files on disk and stdin)
(feature-enabled-p "SHELL")
(feature-enabled-p "READ-FS")
(features)
(shell "ls")
(load-file "path.lisp")
(include "relative-to-current-file.lisp")
(read)
```

`INCLUDE` is a source-loader directive recognized while loading a file. It is
intended for top-level file composition, not as a general runtime function.

---

*Lamedh — where ancient wisdom meets modern implementation.*  
*Source: <https://github.com/pnathan/lamedh>*
