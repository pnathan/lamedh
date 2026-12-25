# Standard Library

This chapter documents the Lamedh standard library: the Lisp files in `lib/`, embedded in the binary at compile time.

---

## Overview

The standard library provides essential functions and macros that extend the
built-in functionality. It comes in three layers:

- **Core** (the CLI's default world, `Environment::with_core()`): the Prelude
  (`00`-`06`, `08`, `12`-`18`, `21`) plus records (`20-condensation`),
  modules (`27`), variants (`25`), the type table (`28`), protocols (`29`) and
  the portable checker (`46-hm-check`). Every program can assume these.
- **Libraries**: every other file. A library loads only when asked for, with
  `(require 'name)` in the program or `--library name` (`-l`) on the command
  line; nothing loads on first use. `--library all` (or
  `Environment::with_stdlib()`) loads the whole standard library. The module
  name is the filename without its number and extension (`json`, `http`,
  `match`, `testing`, `instrument`, `help-data`, `typed-island`, ...).
- **Naked** (`--naked`, `Environment::naked()`): no Lisp at all, only builtins
  and special forms.

Using a library name without loading it is an error that names the library:
`unbound variable: JSON:PARSE — defined by library JSON, which is not loaded;
add (require 'json) or run with --library json`. See
[Modules](manual/10-modules.md) and `src/lib.rs` (`CORE_FILES`,
`OPTIONAL_MODULES`).

| File | Contents |
|------|----------|
| `00-core.lisp` | `DEFUN`, `DEFUN*`, `CSET`, `CSETQ` |
| `01-list.lisp` | List utilities (`APPEND`, `MEMBER`, `LENGTH`, `REVERSE`, `PAIRLIS`) |
| `02-cxr.lisp` | CAR/CDR compositions |
| `03-meta.lisp` | `DOCUMENTATION` |
| `04-predicates.lisp` | `EQUAL` and predicates |
| `05-math.lisp` | Math utilities |
| `06-require.lisp` | `REQUIRE`/`PROVIDE` load-once library discipline |
| `07-shell.lisp` | Shell result helpers (needs `SHELL`) |
| `08-vau.lisp` | Kernel-style vau derived forms |
| `09-lisp15.lisp` | Lisp 1.5 appendix functions |
| `10-testing.lisp` | xUnit-style testing helpers (`DEFTEST`) |
| `11-optimizer-vau.lisp` | Source optimizer passes |
| `12-control.lisp` | Control-flow helpers |
| `13-functional.lisp` | Functional utilities |
| `14-strings.lisp` | String utilities |
| `15-sets-hash.lisp` | Set/hash helpers |
| `16-conditions.lisp` | Condition/restart helpers |
| `17-arrays.lisp` | Array utilities |
| `18-format.lisp` | `FORMAT` subset, `READ-LINE`, `WITH-OUTPUT-TO-STRING` |
| `19-call-graph.lisp` | Call graph analysis |
| `20-condensation.lisp` | `DEFRECORD`, derivations, the change plane |
| `21-cl-compat.lisp` | `SETF`, `PUSH`, `POP`, `INCF`, `SUBSEQ`, `ELT` |
| `22-guard.lisp` | Guard fences: `WITH-FUEL`, `WITH-CAPABILITIES`, `SANDBOXED` |
| `23-match.lisp` | Pattern matching: `MATCH`, `DESTRUCTURING-BIND`, `REWRITE` |
| `24-rules.lisp` | The rulebook optimizer (`DEFRULE`, `APPLY-RULES`) |
| `25-variants.lisp` | Sum types: `DEFVARIANT`, `VARIANT-CASE`, Option/Result |
| `26-instrument.lisp` | `TRACE`, `TIME`, `STEP-COUNT` |
| `27-modules.lisp` | `DEFMODULE`, `WITH-MODULE`, `IMPORT` |
| `28-types.lisp` | Declared type table |
| `29-protocols.lisp` | Typed protocols: `DEFPROTOCOL`, `DEFINSTANCE`, conformance |
| `30-text.lisp` | UTF-8 ↔ `Array<Char>` (`TEXT` module) |
| `31-ports.lisp` | `PORTS` byte-stream module |
| `32-base64.lisp` | Base64 codec |
| `33-hex.lisp` | Hex codec |
| `34-url.lisp` | URL encoding/parsing |
| `35-json.lisp` | JSON codec |
| `36-mime.lisp` | MIME helpers |
| `37-net.lisp` | DNS/address helpers (`NET`) |
| `38-tcp.lisp` | TCP sockets (`TCP`) |
| `39-udp.lisp` | UDP sockets (`UDP`) |
| `40-http.lisp` | HTTP/1.1 client and serial keep-alive server (`HTTP`); see `examples/http-server` |
| `41-os.lisp` | OS/process/env integration (`OS`) |
| `42-os-linux.lisp` | Linux-specific OS helpers |
| `43-tls.lisp` | TLS sockets (`TLS`) |
| `44-regex.lisp` | Regular expressions, RE2 semantics (`REGEX`) |
| `45-hashtable.lisp` | A hash table written in pure Lamedh over `KERNEL.md` primitives (`HASHTABLE`) |
| `46-hm-check.lisp` | The portable Hindley-Milner checker (`HM-SEE-TYPE`, `HM-AUDIT`, the compile gate); core, loaded before `20-condensation.lisp` |
| `47-typed-island.lisp` | `TYPED-ISLAND`: which functions compile together, as a manifest for any host |
| `48-elaborate.lisp` | `ELABORATE` (surface Lamedh to Lamedh Core terms), `CORE-EVAL`, the Core-subset selector; see [chapter 15](manual/15-lamedh-core.md) and [Lamedh Core](core.md) |
| `49-host.lisp` | `HOST-CASE`, `HOST-FEATURE-P`: choosing code by host, over `(HOST-FEATURES)` |
| `97-doc-renderer.lisp` | Help renderer |
| `98-help-system.lisp` | `(HELP ...)` interface |
| `99-help-data.lisp` | Structured help database |

---

## 00-core.lisp: Core Macros

### DEFUN

**Syntax:** `(defun name (params...) &optional docstring body...)`

Defines a named function with optional docstring.

```lisp
(defun square (x)
  (* x x))

(defun factorial (n)
  "Compute factorial of N."
  (if (= n 0)
      1
      (* n (factorial (- n 1)))))
```

**Implementation:**
```lisp
(defmacro defun (name params &rest body)
  (if (stringp (car body))
    (let ((lambda-expr (cons 'lambda (cons params (cdr body)))))
      `(def ,name ,lambda-expr ,(car body)))
    (let ((lambda-expr (cons 'lambda (cons params body))))
      `(def ,name ,lambda-expr))))
```

---

## 01-list.lisp: List Utilities

### PAIRLIS

**Syntax:** `(pairlis keys values)`

Creates an association list from two parallel lists.

```lisp
(pairlis '(a b c) '(1 2 3))
; => ((A . 1) (B . 2) (C . 3))
```

---

### NULL

**Syntax:** `(null x)`

Returns T if x is NIL.

```lisp
; doc-test: skip
(null nil)      ; => T
(null '())      ; => T
(null '(a))     ; => NIL
```

---

### APPEND

**Syntax:** `(append list1 list2)`

Concatenates two lists.

```lisp
(append '(a b) '(c d))  ; => (A B C D)
(append nil '(a))       ; => (A)
(append '(a) nil)       ; => (A)
```

---

### MEMBER

**Syntax:** `(member item list)`

Finds item in list; returns tail starting at match.

```lisp
; doc-test: skip
(member 'b '(a b c))        ; => (B C)
(member 'x '(a b c))        ; => NIL
(member '(1) '((1) (2)))    ; => ((1) (2))  ; Uses EQUAL
```

---

### LENGTH

**Syntax:** `(length list)`

Returns number of elements in list.

```lisp
(length '(a b c))   ; => 3
(length nil)        ; => 0
```

---

### REVERSE

**Syntax:** `(reverse list)`

Returns list with elements in reverse order.

```lisp
; doc-test: skip
(reverse '(a b c))  ; => (C B A)
(reverse nil)       ; => NIL
```

---

### CONSP

**Syntax:** `(consp x)`

Returns T if x is a cons cell.

```lisp
; doc-test: skip
(consp '(a b))      ; => T
(consp nil)         ; => NIL
```

---

### LISTP

**Syntax:** `(listp x)`

Returns T if x is a list (cons or NIL).

```lisp
; doc-test: skip
(listp '(a b))      ; => T
(listp nil)         ; => T
(listp 'a)          ; => NIL
```

---

## 02-cxr.lisp: CAR/CDR Compositions

Defines all 2, 3, and 4-level compositions of CAR and CDR:

### Two-Level

| Function | Expansion |
|----------|-----------|
| `CAAR` | `(car (car x))` |
| `CADR` | `(car (cdr x))` |
| `CDAR` | `(cdr (car x))` |
| `CDDR` | `(cdr (cdr x))` |

### Three-Level

| Function | Meaning |
|----------|---------|
| `CADR` | Second element |
| `CADDR` | Third element |
| `CADDDR` | Fourth element |

All 8 three-level combinations: CAAAR, CAADR, CADAR, CADDR, CDAAR, CDADR, CDDAR, CDDDR

### Four-Level

All 16 four-level combinations from CAAAAR to CDDDDR.

**Example:**
```lisp
(cadr '(a b c))      ; => B
(caddr '(a b c d))   ; => C
(cadddr '(a b c d e)) ; => D
```

---

## 03-meta.lisp: Metaprogramming

### DOCUMENTATION

**Syntax:** `(documentation symbol)`

Returns the docstring for a symbol.

```lisp
(defun square (x)
  "Compute the square of X."
  (* x x))

(documentation 'square)
; => "Compute the square of X."
```

Equivalent to `(getp symbol "docstring")`.

---

## 04-predicates.lisp: Predicates

### EQUAL

**Syntax:** `(equal a b)`

Tests structural equality recursively.

```lisp
(equal 'a 'a)              ; => T
(equal '(a b) '(a b))      ; => T
(equal '((1 2) 3) '((1 2) 3))  ; => T
(equal "hi" "hi")          ; => T
```

**Comparison:**
- `EQ` - Identity (same object)
- `EQUAL` - Structural (same content)
- `=` - Numeric equality

---

## 05-math.lisp: Math Utilities

### ONEP

**Syntax:** `(onep x)`

Returns T if x equals 1.

```lisp
; doc-test: skip
(onep 1)    ; => T
(onep 2)    ; => NIL
```

---

### MINUSP

**Syntax:** `(minusp x)`

Returns T if x is negative.

```lisp
; doc-test: skip
(minusp -5)  ; => T
(minusp 0)   ; => NIL
(minusp 5)   ; => NIL
```

---

### ADD1

**Syntax:** `(add1 x)`

Returns x + 1.

```lisp
(add1 5)    ; => 6
```

**Note:** Also available as builtin `1+`.

---

### SUB1

**Syntax:** `(sub1 x)`

Returns x - 1.

```lisp
(sub1 5)    ; => 4
```

**Note:** Also available as builtin `1-`.

---

### MAX

**Syntax:** `(max number...)`

Returns the largest argument. If any argument is a float, the result is a float (`(max 0.5 1)` is `1.0`). Floats follow IEEE 754-2019 `maximum`: a NaN argument makes the result NaN, and `-0.0` is less than `0.0`. In typed code (`defun-typed`) an integer literal beside a `float64` operand is a type error; write `1.0`.

```lisp
(max 1 5 3)      ; => 5
(max -1 -5 -3)   ; => -1
(max 0.5 1)      ; => 1.0
(max -0.0 0.0)   ; => 0.0
```

---

### MIN

**Syntax:** `(min number...)`

Returns the smallest argument. If any argument is a float, the result is a float (`(min 2.5 1)` is `1.0`). Floats follow IEEE 754-2019 `minimum`: a NaN argument makes the result NaN, and `-0.0` is less than `0.0`. In typed code (`defun-typed`) an integer literal beside a `float64` operand is a type error; write `1.0`.

```lisp
(min 1 5 3)      ; => 1
(min -1 -5 -3)   ; => -5
(min 2.5 1)      ; => 1.0
(min 0.0 -0.0)   ; => -0.0
```

---

### ABS

**Syntax:** `(abs x)`

Returns the absolute value of x.

```lisp
(abs 5)     ; => 5
(abs -5)    ; => 5
(abs 0)     ; => 0
```

---

## 99-help-data.lisp: Builtin Documentation

This file registers structured help records for built-in functions:

```lisp
; doc-test: skip
(register-doc 'list
  (list
    (cons 'NAME 'list)
    (cons 'DESCRIPTION "Constructs a list from its arguments.")))
;; etc.
```

You can access these with:
```lisp
; doc-test: skip
(documentation 'list)  ; => "Constructs a list from its arguments."
```

---

## Extending the Standard Library

The standard library is compiled into the binary, so a new file in `lib/`
takes effect only when it is listed in `STDLIB_SOURCES` in `src/lib.rs` (and,
for a library, in `OPTIONAL_MODULES`; for the core, in `CORE_FILES`). The
order of `STDLIB_SOURCES` is the load order. A library file ends with
`(provide 'name ...)` and starts with a `(require ...)` for each library it
uses.

Your own code does not need any of that. Load a file with `-i`, `load-file`
or `include`, or register a Rust host source so that `(require 'name)` finds
it:

```lisp
; doc-test: skip
(load-file "mylib.lisp")
```

---

## Library Loading Details

At startup the CLI:
1. Creates the global environment with builtins
2. Loads the core world (`CORE_FILES`), or the Prelude only with `--prelude`,
   or nothing with `--naked`
3. Loads each `--library NAME` and its dependencies (`--library all` loads
   everything)
4. Loads any files given with `-i`, in order

A library is loaded once: a second `(require 'name)` does nothing. `require`
of an unknown name is an error that lists the available libraries.

---

## Summary of `00`–`05`

| Category | Functions |
|----------|-----------|
| **Core** | `DEFUN` |
| **Lists** | `NULL`, `APPEND`, `MEMBER`, `LENGTH`, `REVERSE`, `PAIRLIS`, `CONSP`, `LISTP` |
| **CxR** | `CAAR`...`CDDDDR` (30 functions) |
| **Meta** | `DOCUMENTATION` |
| **Predicates** | `EQUAL` |
| **Math** | `ONEP`, `MINUSP`, `ADD1`, `SUB1`, `MAX`, `MIN`, `ABS` |

---

**See Also:**
- [List Functions](functions/lists.md)
- [Arithmetic Functions](functions/arithmetic.md)
- [Predicates](functions/predicates.md)
- [The Manual](manual/index.md), chapters 4, 8–14 and 16, for the libraries after `05`
