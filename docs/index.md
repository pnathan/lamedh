<div class="lm-frontis"><div class="lm-plate">
<img class="lm-mark" src="assets/lamedh-mark.svg" alt="The Lamedh mark: a serif lamed whose long stroke, with an added hairline leg, also reads as a lambda.">
<div>
<p class="lm-kicker">An embeddable Lisp 1.5, in Rust</p>
<h1>Lamedh</h1>
<p class="lm-lede">The reflective core of Lisp, kept whole: fexprs, Kernel-style operatives, environments you can hold. Where you ask for it, Hindley–Milner inference and a Cranelift backend take a function to native code.</p>
<p class="lm-ways">
<a class="lm-begin" href="getting_started.html">Begin</a>
<a href="manual/index.html">The manual</a>
<a href="generated-reference.html">Reference</a>
<a href="llms.html">llms.txt</a>
<a href="https://github.com/pnathan/lamedh">Source</a>
</p>
</div>
</div></div>

<ol class="lm-articles">
<li><strong>Fexprs, as in 1962</strong><p><code>defexpr</code> defines special forms in user code. Operands arrive unevaluated; the form decides what to evaluate, and when.</p></li>
<li><strong>Kernel-style operatives</strong><p><code>vau</code> receives its operands and the caller's environment, explicitly, after Shutt's Kernel.</p></li>
<li><strong>Types where you ask for them</strong><p><code>check-type</code> infers Hindley–Milner types for ordinary functions; <code>defun-typed</code> islands compile through Cranelift.</p></li>
<li><strong>Capabilities, not trust</strong><p>Filesystem, shell, temporary files, stdin and network are each gated. The library API grants none of them by default.</p></li>
<li><strong>Made to be embedded</strong><p>The <code>lamedh</code> crate exposes <code>Environment</code>, <code>eval_str</code>, <code>load_file</code> and <code>LispValExtension</code>.</p></li>
<li><strong>Tooling for agents</strong><p><code>--check</code>, <code>--fmt</code>, <code>--test</code>, an MCP server with <code>--mcp</code>, and the whole language in one <a href="llms.html"><code>llms.txt</code></a>.</p></li>
</ol>

<div class="lm-specimen">

```lisp
;; A fexpr receives its operands unevaluated.
(defexpr quote-args (args) args)
(quote-args (+ 1 2) "hello")
; => ((+ 1 2) "hello")

;; A vau operative also receives the caller's environment.
(def inspect (vau (ops env) (list ops (eval (car ops) env))))
(let ((x 10)) (inspect (+ x 5)))
; => (((+ X 5)) 15)
```

</div>

---

## The Reference Manual

This is the reference for Lamedh 0.4.x. Start with [the overview](introduction.md)
or [Quick Start](getting_started.md); the parts below cover the language form by form.

## Interactive Help

From the REPL, use the built-in help system:

```lisp
(help)                  ; Show help overview
(help 'car)             ; Help for specific function
(help 'categories)      ; List all categories
(help 'category 'lists) ; Show functions in category
(documentation 'defun)  ; Get docstring
```

The help system reads from the Lisp documentation database in `lib/99-help-data.lisp`.

Working with an LLM or coding agent? Point it at the dense single-file
reference instead: [`llms.txt`](llms.md) (raw:
<https://pnathan.github.io/lamedh/llms.txt>).

---

## Table of Contents

### Part I: Introduction
1. [Introduction](introduction.md) - Overview of Lamedh, history, and goals
2. [Getting Started](getting_started.md) - Installation, REPL usage, and first programs

### Part II: The Language
3. [Data Types](data_types.md) - Atoms, numbers, strings, symbols, cons cells, and lists
4. [Syntax and Evaluation](syntax.md) - S-expressions, evaluation rules, quoting
5. [Environments and Scope](environments.md) - Lexical scoping, symbol interning, property lists

### Part III: Special Forms
6. [Special Forms](special_forms.md) - Complete reference for all special forms

### Part IV: Functions Dictionary

**[Complete Function Reference](generated-reference.md)** - Auto-generated from `lib/99-help-data.lisp`

Individual category pages (hand-written with additional context):
- [Arithmetic Functions](functions/arithmetic.md) - `+`, `-`, `*`, `/`, `EXPT`, `REMAINDER`, etc.
- [List Functions](functions/lists.md) - `CAR`, `CDR`, `CONS`, `APPEND`, `MAPCAR`, etc.
- [Predicates](functions/predicates.md) - Type and value predicates
- [String Functions](functions/strings.md) - `CONCAT`, `INDEX`, `EXPLODE`, `IMPLODE`
- [I/O Functions](functions/io.md) - `READ`, `PRINT`, `PRIN1`, `PRINC`, `LOAD-FILE`
- [Hash Table Functions](functions/hash_tables.md) - `MAKE-HASH-TABLE`, `GETHASH`, `SET-BANG`, `SETHASH`
- [Property List Functions](functions/plists.md) - `GETP`, `PUTP`, `REMPROP`, `PLIST`
- [Bitwise Functions](functions/bitwise.md) - `LOGOR`, `LOGAND`, `LOGXOR`, `LEFTSHIFT`
- [Error Handling](functions/errors.md) - `ERROR`, `ERRORSET`
- [Metaprogramming](functions/meta.md) - `EVAL`, `APPLY`, `FUNCALL`, `MACROEXPAND`

### Part V: Standard Library
7. [Standard Library](standard_library.md) - Every file in `lib/`: the core world and the libraries

### The Manual (by chapter)

[The Manual](manual/index.md) covers the language and its libraries in
sixteen chapters, among them:
- [Records and Types](manual/04-records-and-types.md) - `defrecord`, variants, protocols, `see-type`
- [The Typed JIT and Embedding](manual/09-jit-and-embedding.md) - execution tiers, `explain-compile`, `defun*`, `defun-typed`, hosting from Rust
- [Modules](manual/10-modules.md), [Ports and Binary I/O](manual/11-ports-and-io.md), [Codecs](manual/12-codecs.md), [Networking](manual/13-networking.md) (TCP, UDP, HTTP, TLS), [OS Integration](manual/14-os.md)
- [The Language as Specified by Core](manual/15-lamedh-core.md) - Lamedh Core, elaboration, `core-eval`, the Lean reference
- [Portable Type Checking and Typed Islands](manual/16-portable-type-checking.md) - the HM checker in Lamedh, `typed-island`

### Design Notes
- [Architecture](architecture.md) - the evaluator, the type checker and compiler, the I/O substrate, other hosts
- [Typed Checker](typed-checker-design.md), [Typed JIT](typed-jit-design.md), [Typed Regions](typed-region-design.md), [Typed Island Front End](typed-island-frontend.md)
- [WebAssembly](wasm.md), [Embedding](embedding.md)

### Part VI: Tooling

Agent-facing CLI subcommands that operate on files without a normal run:
- [Static Checking (`lamedh --check`)](check.md)
- [Canonical Formatting (`lamedh --fmt`)](fmt.md)
- [Test Runner (`lamedh --test`)](testing-cli.md)
- [MCP Server (`lamedh --mcp`)](mcp.md)
- [LLM Reference (`llms.txt`)](llms.md)

### Part VII: Appendices
- [Appendix A: Generated Function Index](generated-function-index.md) - Alphabetical listing
- [Appendix B: Complete Special Form Index](appendix_special_forms_index.md)
- [Appendix C: Known Limitations](appendix_limitations.md)
- [Appendix D: Differences from Lisp 1.5](appendix_differences.md)
- [Appendix E: Divergences from Common Lisp](cl-divergences.md) - One page for CL reflexes
- [Roadmap To 1.0](roadmap_1_0.md) - Release gates while the version remains on `0.4.x`

---

## Quick Reference

### Notation Conventions

Throughout this manual:

- `symbol` - A Lisp symbol (shown in lowercase in examples, but case-insensitive)
- `SYMBOL` - Built-in function or special form name
- `expression` - Any valid Lisp expression
- `&rest args` - Zero or more arguments
- `&optional arg` - Optional argument
- `=> result` - Shows the return value

### Example Format

```lisp
; doc-test: skip
(+ 1 2 3)           ; Add numbers
=> 6

(car '(a b c))      ; First element of list
=> A

(defun square (x)   ; Define a function
  (* x x))
=> SQUARE
```

---

## About This Manual

This reference manual documents **Lamedh** (Hebrew letter "Lamed", ל), a Lisp 1.5 implementation written in Rust. Lamedh aims to provide a faithful implementation of classic Lisp 1.5 semantics with modern extensions.

The manual is organized in the style of the [Common Lisp HyperSpec](http://www.lispworks.com/documentation/HyperSpec/Front/).

### Version

This documentation covers Lamedh 0.5.x as of December 2026.

---

## Documentation Architecture

The Lamedh documentation system has two components:

1. **Lisp-native help database** (`lib/99-help-data.lisp`)
   - All function/form documentation stored as s-expressions
   - Queryable via `(help 'symbol)` in the REPL
   - Can be extended by adding more `register-doc` calls

2. **Markdown reference manual** (this `docs/` directory)
   - Hand-written conceptual documentation
   - Generated reference from the Lisp database
   - Run `./scripts/generate-docs.sh` to regenerate

To add documentation for a new function:

```lisp
; doc-test: skip
(register-doc 'my-function
  (list
    (cons 'NAME 'my-function)
    (cons 'TYPE 'function)
    (cons 'SYNTAX "(my-function arg)")
    (cons 'DESCRIPTION "Does something useful.")
    (cons 'EXAMPLES '(((my-function 1) 2)))
    (cons 'SEE-ALSO '(other-function))))
```

---

<div class="lm-colophon">
<img src="assets/lamedh-glyph.svg" alt="">
<p class="lm-colophon-head">Colophon</p>
<p>The mark is a lamed, ל, drawn for this project. Its hairline is the short leg of a lambda: with it, the lamed's long stroke reads as a λ written right to left. Both letters descend from the Phoenician <em>lamedh</em>, the ox-goad. Text is set in EB Garamond. The colours are the dyes of the Arts and Crafts workshops: woad, madder and weld, on vellum.</p>
</div>
