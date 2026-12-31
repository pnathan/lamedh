# KERNEL.md — the Lamedh language specification

This document defines the observable semantics of Lamedh precisely enough
that two independently written hosts agree on what a program means, and it
defines the minimal primitive surface a host must expose to run the shared
`lib/*.lisp` stdlib corpus unmodified. Each implementation has its own purpose
(decision of 2026-12-29):

- **this document** is the specification in words;
- **Lean Lamedh** (`lean/`, `skin/`) is the executable specification, and the
  place to prove which optimizations are correct;
- **the Rust reference** (`src/`, `cli/`) is the optimized implementation;
- **the Common Lisp port** (`sbcl/`, PR #449) is for Lisp programmers;
- **the x86-64 native compiler** (`lamedh-asm/`, PR #450) is where
  machine-specific optimization is explored.

This document and Lean Lamedh are to state the same semantics. Where they
disagree, one of them has a defect: report it, rather than choosing a side
silently. Conformance does not require a native compiler.

## Part I — Scope, status, and method

**The rules were taken from the Rust reference.** Every
rule of observable behavior stated in this document is the Rust
reference's actual behavior, verified directly against its source
(`src/reader.rs`, `src/printer.rs`, `src/lib.rs`, `src/environment.rs`,
`src/evaluator/*.rs`) — not a plausible-sounding generic Lisp convention,
and not an invention of this document. Where a rule cites a function or
file, that citation is the place in the reference where the rule is
implemented. Lamedh has a few genuinely surprising rules — surprising
enough that a competent implementer guessing from "it's a Lisp" gets them
wrong — and those are exactly the rules a spec exists to pin down. Part
IV's `EQ` rule for cons cells (pointer identity, resolved by issue #454
after a period as a hard-coded-`NIL` defect) is a sharp example of the
kind of rule this document exists to catch and pin down precisely.

**A small, closed set of declared axes is where hosts are allowed to
differ**, listed in full in Part XII. Outside that list, a host's observable
behavior must match this document exactly. The list is
short and explicit specifically so that "conformant divergence" and "actual
bug" stay distinguishable, which a document that just says "hosts may vary
reasonable things" cannot do.

**Error message text is never part of the portable surface** (Part VIII).
Wherever this document says an operation "is an error", it means the
operation signals a `HANDLER-CASE`-catchable condition (Part VIII) rather
than returning a value, crashing, or continuing silently; the wording of
the message is the reference's own and a host may choose its own.

**This is a Lisp 1.5 dialect with modern extensions, not a reimplementation
of Common Lisp or Scheme.** Where a rule below looks unusual next to CL or
Scheme habit (fixed-arity-plus-rest lambda lists with no `&optional`/`&key`;
a condition system with no type hierarchy; a two-armed-only `IF`), that is
not an oversight — it is what the language is, and it is the language
that the entire `lib/*.lisp` corpus already runs in production against.

### Language layers

Lamedh is built in layers. **Standard Lamedh is Core.** A conformant
implementation may ship only Core and reuse the existing Skin, Prelude,
standard library and optional library (decision of 2026-12-25).

| Layer | What belongs in it | Depends on | Same behavior on every host |
|---|---|---|---|
| Core | the term language and its primitives ([`docs/core.md`](docs/core.md)) | nothing | yes |
| Skin | the surface forms and builtins of Parts II to IX, defined over Core | Core | yes |
| Prelude | the portable library names available without `require` | Skin, Core | yes |
| Standard library | the rest of the portable library, meant to be loaded by `require` | Prelude, Skin, Core | yes |
| Optional library | facilities that need the machine, such as sockets and threads | any layer, and implementation-dependent functions | no |

- A layer uses only the layers beneath it. Everything above Core except the
  optional library therefore uses only what Core specifies, which is what
  lets another implementation reuse it. The exception is `spawn`
  (`lib/22-guard.lisp`), which calls the optional thread primitives (Part XI).
- Any function in any layer may be implemented natively by a host. A native
  version does not change what a program can observe
  ([Observational equivalence](#observational-equivalence)).
- "Core" in this table is the term language. It is not the "core world" the
  reference gives embedders (`CORE_FILES` in `src/lib.rs`), which is Skin and
  library code.

**The Prelude is defined by visibility** (decision of 2026-12-28). It is the
part of the portable library whose names are available without `require`. It
is also a library name, `prelude`, so that a program or host can name it.

**Where the reference stands today.** It does not yet keep to the layers. The
Rust host implements the Skin natively, not over Core. The library files call
many builtins that Core does not specify; Lean Lamedh's Skin defines most of
them over Core, and [`docs/kernel-inventory.md`](docs/kernel-inventory.md) lists
those it does not. Which primitives
belong to Standard Lamedh's Core is also not decided:
[`docs/core.md`](docs/core.md) lists the set adopted for stage 2 of #812 and
the library primitives added since (#1018).

### Standard startup

A conformant implementation starts one way: with Core, the Skin and the
Prelude loaded, and nothing else (decision of 2026-12-28). Every other library
name needs `require`. `(require 'prelude)` does nothing there, and
`(loaded-modules)` includes `PRELUDE` and
`PROTOCOLS`. A host may offer a bare start with less,
or load more when asked; it does neither by default.

The reference's Prelude is the files `00`-`06`, `08`, `12`-`18`, `21`, `46` and
`29` of `lib/`, in that order (`PRELUDE_SOURCES`, `src/lib.rs`): definitions,
lists, predicates, arithmetic, strings, sets and hash tables, control forms,
conditions, arrays, `format`, the Common Lisp compatibility forms and
`require`; the portable checker (`46-hm-check`), which has to be present before
the definitions it is to see; and the dispatch protocols (`29-protocols`),
`defprotocol` with `length`, `map`, `for-each`, `filter`, `ref`, `put!` and
`copy`. Records, variants, `defmodule` and the type table are libraries.

**Status:** the `lamedh` command line and Lean Lamedh start this way. The
reference's `--mcp` server and WebAssembly playground still load the whole
library. SBCL and `lamedh-asm` have not been brought to it.

### Host features

A host keeps one **feature list**: names that describe itself. The optional
library and programs choose code by it. The Skin, the Prelude and the
standard library do not, because they behave the same on every host.

A *feature expression* is a name, `(and e...)`, `(or e...)` or `(not e)`.
Names compare without regard to case, and a leading `:` is ignored. Two
things test one, against the same list:

- The reader's `#+e form` and `#-e form` keep or discard `form` while it is
  read. A discarded form is never built.
- `(require 'host)` gives `(host-feature-p 'e)` and `(host-case (e body...)...
  (else body...))`. `host-case` evaluates the body of the first clause whose
  expression holds, and `NIL` when none does; `t` may stand for `else`. It is a
  macro: the choice is made when the form is expanded. The other bodies are
  never evaluated, but they must still be readable.

`(host-features)` returns the list, as symbols sorted by name.

**The list describes the build, not the running machine.** It names what the
host was compiled for and with, and what an embedder added. It does not probe
the processor or the operating system at run time. Nor does it report
permission: `SOCKETS` means the host has sockets, not that this environment
may open one. `(features)` lists the capabilities granted (Part IX).

The names the reference uses:

| Name | Holds when |
|---|---|
| `LAMEDH` | always |
| `RUST` | the host is the Rust reference |
| the target's operating system and architecture, such as `LINUX`, `MACOS`, `WINDOWS`, `X86-64`, `AARCH64`, `WASM32` | built for it |
| `UNIX` | the target is a Unix |
| `THREADS` | built with concurrency |
| `SOCKETS` | the target is not `wasm32` |
| `TLS` | built with TLS |
| `JIT` | built with the native compiler |
| `READER-FLOATS`, `READER-RADIX`, `READER-BLOCK-COMMENTS` | the reader accepts that syntax |

A host names itself and uses these names for the same facilities. It may add
names of its own, for hardware such as vector units among other things.

Lean Lamedh names itself `LEAN`. Its operating system names are `LINUX`,
`MACOS`, `FREEBSD`, `WINDOWS` and `UNIX`, and its architecture names `X86-64`,
`AARCH64` and `RISCV64`; on another target it reports none. It has no threads,
sockets, TLS or native compiler.

**Status:** the reference and Lean Lamedh. SBCL and `lamedh-asm` have neither
the list nor the two tests.

## Part II — Lexical grammar (the reader)

The reader (`src/reader.rs`) is a recursive-descent parser over UTF-8
source text. It is **not token-based**: at each position it skips
whitespace and comments, then tries a fixed, ordered list of productions
and commits to the first one that matches, consuming exactly what that
production matched. Except where a production is stated below to carry a
boundary guard, **nothing requires the character after a matched
production to be a delimiter** (every numeric production, and `1+`/`1-`,
carries one: see *Integer literals*) — the next production simply starts there.
Several concrete consequences of this rule are listed under each
production; a conforming reader must reproduce them.

**Source text and whitespace.** Source is UTF-8. `ws ::= (space |
line-comment | block-comment)*`, where *space* is exactly one of the four
characters space (U+0020), horizontal tab, carriage return, line feed. Form
feed, vertical tab, and every non-ASCII whitespace character are **not**
whitespace and are a parse error wherever they appear outside a string
(`(a<FF>b)` fails to read).

- A *line comment* is `;` followed by **one or more** characters other
  than LF or CR, ending at (not consuming) the next LF or CR. A `;`
  immediately followed by a line break or by end of input does not match
  the comment production and is a **parse error** in the reference
  (`parse_comment` requires at least one comment character). See Part XII,
  axis 6.
- A *block comment* runs from `#|` to the matching `|#` and **nests**: an
  inner `#|` increments a depth counter that an inner `|#` decrements, so
  `#| a #| b |# c |#` is one comment. Block comments are not recognized
  inside strings. An unterminated block comment is a hard parse failure.
- A *shebang line*: if the **first two bytes of a source text** are `#!`,
  everything up to (not including) the first LF is discarded before
  parsing begins (`strip_shebang`). This applies to any text handed to the
  reader's whole-text entry points (`read`, `read_all`, file loading), not
  only to files, and only at offset 0.

**Dispatch order.** After skipping `ws`, the productions are tried in this
order (`parse_expr`); the first match wins:

1. *atom*: `1+`/`1-` literal symbols, then numeric literals (float,
   radix-prefixed, hex-suffixed, octal-suffixed, decimal — in that order),
   then earmuff symbol, plus-earmuff symbol, keyword symbol, general
   symbol, operator symbol;
2. string literal;
3. `#S(` record literal;
4. `#(` array literal;
5. `(` list;
6. `'x'` character literal, then `#\x` character literal;
7. `'` quote, `` ` `` quasiquote, `,@` unquote-splicing, `,` unquote,
   `#'` function shorthand.

If none matches, the text is a parse error at that position. In particular
`.` never begins a form (it is only the dotted-pair marker inside a list),
`)` outside a list is an error, and `#` followed by anything other than
`|`, `S`, `s`, `(`, `\`, `'`, `x`, `X`, `b`, `B`, `o`, `O` is an error. Parse errors
carry a 1-based line and column; the message text is not portable.

**Symbols.** Four productions, all producing an ordinary interned
`Symbol`. Constituent classes are **ASCII only**: *letter* is `A`–`Z` /
`a`–`z`, *digit* is `0`–`9`; a non-ASCII character such as `é` is not a
constituent of anything and is a parse error outside strings.

- *`1+`/`1-`*: the two-character sequences `1+` and `1-` read as the
  symbols `1+` and `1-`. It is tried **before** numbers and carries the
  numeric token boundary (see *Integer literals*), so `1+x` and `1-5` are
  parse errors, not `1+` then `X` or `1-` then `5`. No other digit-leading
  symbol exists.
- *Earmuff*: `* letter (letter | digit | -)* *`. Tried before the keyword
  and general productions. The tail admits **only** letters, digits, and
  `-`: `*foo*` and `*a-b1*` are earmuff symbols, but `*foo?*` is not —
  it reads as the operator symbol `*` followed by the general symbol
  `FOO?*`, and `*a_b*` reads as `*` then `A_B*`.
- *Plus-earmuff*: `+ letter (letter | digit | -)* +`, e.g.
  `+NUMERIC-PRECISION-MODEL+`, `+HOST-TRAITS+` (issue #463; the
  Common-Lisp-style constant naming convention). Tried before the keyword
  and general productions, mirroring *Earmuff* exactly with `+` in place
  of `*`. The tail admits only letters, digits, and `-`, same as
  *Earmuff*; a bare `+` or `+` not closed by a matching trailing `+`
  (`+foo`, `+`, `++`) is unaffected and falls through to the general or
  operator productions as before.
- *Keyword*: `: (letter | & | $) (letter | digit | - * ? ! + = < > _)*`.
  The tail excludes `:` and may not begin with `?`: `:foo:bar` reads as
  two symbols `:FOO` `:BAR`, and `:?x` is a parse error. A keyword's
  stored name includes the leading colon (`:FOO`).
- *General*: `(letter | & | $ | ?) (letter | digit | - * ? ! + = < > : _)*`.
  `-` is legal non-initially (`FOO-BAR` is one symbol); `:` is legal
  non-initially (`MODULE:SYMBOL` is one symbol; `A:` is one symbol). `.`,
  `\`, `|`, `/`, `~`, `#`, `,`, `'`, `` ` ``, `"`, and parentheses are
  never constituents: `a.b` reads as `A`, `.`, `B` (a dotted pair inside a
  list, an error at top level), `a\b` and `|a b|` are parse errors,
  `foo(bar)` reads as `FOO` then `(BAR)`.
- *Operator*: one or more characters from `+ - * / = < > ! ~`, e.g. `+`,
  `>=`, `/=`, `->`, `<=>`, `!~`. A lone `-` or `+` followed by a space is
  an operator symbol; `-5` is a number (numbers are tried first); `+5`
  reads as the symbol `+` followed by the number `5` (there is no `+`
  sign in the numeric grammar); `-foo` reads as `-` then `FOO`.
- **Case folding is unconditional**: every earmuff, keyword, and general
  symbol is uppercased before interning; `foo`, `Foo`, `FOO` are the same
  symbol. Operator symbols contain no letters and are unaffected. There is
  no case-sensitivity mode and no escaped-symbol syntax.
- `T` (after uppercasing) reads as the ordinary interned symbol `T`.
  `NIL` (after uppercasing) does **not** read as a symbol — it reads as
  the same `Nil` value that `()` reads as. This special-casing happens
  only in the general production: `:nil` is the keyword symbol `:NIL`.
  See Part IV.
- **Keyword symbols are not "just a convention"**: the evaluator treats
  any symbol whose name begins with `:` as *self-evaluating* (evaluating
  `:foo` yields `:FOO` without a variable lookup), and every binding and
  assignment form (`LET`, `LET*`, `LAMBDA` parameters, `SETQ`, `DEF`,
  `DEFDYNAMIC`, `PROG`, `FOR`) rejects a keyword — and the symbol `T` — as
  a target with an error (`check_bindable`, `src/evaluator/core.rs`).
  Otherwise a keyword is an ordinary symbol: `EQ` by identity, usable as a
  hash key, printable, with a property list.

**Integer literals.** A `Number` is a 64-bit two's-complement signed
integer (Part V). Five productions, tried in the order given under
*Dispatch order*.

**Token boundary (every numeric production, issue #503).** A numeric
literal is complete only when the character after it is a *delimiter*:
end of input, a *space* character (defined above), `(`, `)`, `"`, `'`, `` ` ``, `,` or `;`. A
production whose match is followed by anything else fails, so a token
that merely *starts* like a number (`12abc`, `1.5x`, `2.0.3`, `5.`,
`1-2`, `17Qx`, `1Ahx`) is matched by no production and is a **parse
error** — never a number followed by a symbol. The `1+`/`1-` symbols obey
the same boundary: `(1+ x)` reads the symbol `1+`, `1+2` is a parse error.

- *Decimal*: `-? digit+`. No `+` sign, leading zeros allowed. If the
  digits do not fit in `i64`, the token instead reads as a `Float`
  (`9223372036854775808` reads as the float `9223372036854775808.0`;
  `-9223372036854775808` fits and is a `Number`). There are no bignums
  (Part V). **The lost precision is signalled (issue #515):** reading
  such a token sets the global `OVERFLOW` flag, the same flag integer
  arithmetic overflow sets (Part V), so `(flag-set-p 'OVERFLOW)` observes
  it. An explicit float literal (`9223372036854775808.0`, `1e30`) is
  exactly what was written and sets nothing; neither does a form the
  reader discards (`#+`/`#-` skip). The signal is "an oversized token was lexed": it is not undone if the enclosing read later fails. Q/H/radix literals are unaffected
  (they remain parse errors).
- *Declared width* (#821): `-? digit+` followed directly by one of the
  suffixes `s8 u8 s16 u16 s32 u32 s64 u64` in either case, then the token
  boundary. The value is an integer of that type (Part V): `5s32`, `-3s8`,
  `18446744073709551615u64`. `5s64` is the `Number` `5`. A value outside the
  range of the type is a parse error (`256u8`, `-1u8`), never a wrap or a
  float.
- *Octal, `Q`/`q` suffix*: `-? digit+ [Qq]`. The sign is part of the
  parsed value, so `-1000000000000000000000Q` is `i64::MIN`. A complete
  token with a non-octal digit (`8Q`) or a value outside `i64` is a parse
  error; the reader never falls through to re-read the digits as decimal.
- *Hexadecimal, `H`/`h` suffix*: `-? digit hex-digit* [Hh]`, hex digits
  in either case. The digit run **must start with a decimal digit**: `FFh`
  is the symbol `FFH`; write `0FFh`. Signed like octal
  (`-8000000000000000H` is `i64::MIN`); a value outside `i64` is a parse
  error.
- *Radix-prefixed*: `# [xXbBoO] -? digit-in-radix+`. A non-delimiter
  after the digits is a parse error (`#b102` and `#xFG` are parse errors,
  not `#b10` `2`). Signed like octal (`#x-8000000000000000` is
  `i64::MIN`); a value outside `i64` is a parse error. There is no `#d`
  prefix.

**Float literals.** `-? digit+ ( "." digit+ exponent? | exponent )`,
where `exponent` is `("e"|"E") ("+"|"-")? digit+`. The integer part
requires at least one digit, and a `.` requires at least one fractional
digit: `1.5`, `-2.0e-3`, `1.0E10`, `1e5`, `-2E-3` are floats; `.5` and
`5.` are **not**. Because the float production is tried first, a
digit-leading token ending in `H` that also contains an `e` is still hex
when the float's boundary check fails (`1e5h` is `485`). Inside a list,
`.` is the dotted-pair marker, so `(a .5)` reads as `(A . 5)` and `(.5)`
is a parse error; `(5. a)` is a parse error by the boundary rule. At top
level a stray `.` is a parse error. A literal whose magnitude exceeds
`f64` range reads as the corresponding infinity (`1.0e999` and `1e400`
are `+inf`), never an error.

**String literals**, delimited by `"`, may span lines (a raw LF inside a
string is part of the string). Recognized escapes: `\n` `\t` `\r` `\\`
`\"` `\0`. Any other backslash-prefixed character is **not an error and is
not stripped** — both characters are kept literally (`"a\qb"` is the
four-character string `a\qb`). A backslash as the last character of the
input, or an unterminated string, is a hard parse failure. A string's
contents are a sequence of Unicode scalar values (stored as UTF-8);
string-indexing primitives count code points, not bytes (Part IV).

**Character literals**, `'x'`: a `'` followed by exactly one character (or
one escape) and a closing `'`. Recognized escapes: `\n` `\t` `\r` `\\`
`\'` `\0`. Any other backslash-prefixed character decodes to that
character alone, with the backslash dropped (`'\q'` is `'q'`) — the
opposite convention from strings, and both are normative. A `Char` is a
code point in `0..=255`: a character above U+00FF (`'€'`) does not match
this production and the text then falls through to the quote production,
which fails on `€` — a parse error. Empty `''` is not a character
literal. Because this production is tried before quote, `'a'` is the
character `a` while `'a` followed by a delimiter is `(QUOTE A)`; `'(1)`
is `(QUOTE (1))` because `(` is followed by `1`, not `'`, but `'('` is the
character `(`.

**`#\` character literals** (issue #526) are a second spelling of the same
`Char`: `#\` followed by one character of any kind (`#\a`, `#\(`, `#\"`,
`#\;`, `#\ `), or, when that character is alphanumeric and more
alphanumerics follow, a name matched case-insensitively from `Space`,
`Newline`, `Linefeed`, `Tab`, `Return`, `Page`, `Backspace`, `Escape`,
`Rubout`, `Nul`, `Null`. Any other alphanumeric run (`#\ab`) is a parse
error, as is a character above U+00FF. Chars always print as `'x'`.

**Record literals**, `#S(TypeName field...)` (also `#s`). No whitespace is
permitted between `#S` and `(`. The head of the inner list must be a
symbol (read and uppercased by the general production — it names the
record's brand); the rest must be a proper list of field values in
declaration order. A dotted tail, a non-symbol head, or an empty `#S()`
is a hard parse failure. Reading is purely structural — no type registry
is consulted, so a literal for an undeclared brand still reads.

**Array literals**, `#(e1 ... en)` (issue #527). No whitespace is
permitted between `#` and `(`. The elements are read by these same rules
and **not evaluated**; the result is a fresh array of them, built once at
read time (so a literal in a function body is one array shared across
calls). `#()` is the empty array. A dotted tail is a hard parse failure.

**Lists.** `( ws (expr ws)* ( "." ws expr ws )? ")"`. `()` reads as `Nil`.
The dotted tail requires at least one preceding element (`( . x)` is an
error) and must be the last thing before `)` (`(a . b c)` is an error).
`(a . ())` and `(a . nil)` both read as the proper list `(A)`. Once `(`
has been consumed, a missing `)` is a hard failure (not a backtrack).

**Quote-family reader macros**, each producing a two-element list whose
head is an interned symbol: `'`*e* → `(QUOTE e)`; `` ` ``*e* →
`(QUASIQUOTE e)`; `,`*e* → `(UNQUOTE e)`; `,@`*e* → `(UNQUOTE-SPLICING e)`;
`#'`*e* → `(FUNCTION e)`. Whitespace and comments **are** permitted
between the macro character(s) and *e* (`' a` is `(QUOTE A)`).

**Nesting depth is bounded.** A reader must reject input nested more
deeply than some finite limit with an ordinary parse error rather than
exhausting its native stack. The reference's default limit is 512 levels
(`DEFAULT_READER_DEPTH`) and a stdlib-loaded environment raises it to
50,000; the exact number is a host detail, not part of the language.

**Every production in this grammar is required, not layered.** Decimal
integers, symbols (all four productions), strings, proper and dotted
lists, `NIL`/`T`, and the quote family are what a bare `lib/*.lisp`-running
host cannot do without; octal/hex-suffix and radix-prefix integers,
floats, block comments, character literals, `#S(...)` records, and
`#(...)` arrays are no
longer optional latitude either — a conformant host implements all of
them, with exactly the meaning stated above. There is no
partial-conformance status for a host still missing one of these: it is
not yet conformant, full stop, and says so in its own documentation
(Part XIII) rather than being spec-permitted to treat the gap as
conformant-with-an-excuse.

## Part III — Printed representation

The printer (`src/printer.rs`, `print`) produces `PRIN1`-style readable
text: `(read (print x))` is `EQUAL` (Part IV) to `x` for every value built
from `Nil`, symbols, fixnums, finite floats, characters, strings, cons
cells, and records whose fields are themselves such values. The exact
rules:

- `Nil` prints as `()`. No code path ever prints the text `NIL` for this
  value.
- A symbol prints as its stored (uppercased) name, verbatim, ignoring its
  property list. `T` prints as `T`; a keyword prints with its colon
  (`:FOO`).
- A `Number` prints as a plain decimal integer with a leading `-` when
  negative — never with a radix marker, regardless of how it was read.
- A `Float` prints via the host's shortest-round-trip decimal conversion
  (Rust's `f64::to_string`), with one required post-processing rule: if
  the resulting text contains none of `.`, `e`, `E`, `inf`, `NaN`, a
  literal `.0` is appended. So `3.0` prints as `3.0`, `-0.0` prints as
  `-0.0`, `1.0e10` prints as `10000000000.0`, and `0.0000001` prints as
  `0.0000001`. Rust's conversion never produces scientific notation, so
  the `e`/`E` checks never fire on the reference: an extreme magnitude
  prints as a long run of plain digits (`1.0e30` prints as
  `1000000000000000000000000000000.0`), which Part II's grammar reads
  back. A host may instead emit scientific notation for extreme
  magnitudes only if its reader accepts what it emits (Part II's float
  grammar already does, provided a fractional part is present). Positive
  and negative infinity print as `inf` and `-inf`; a NaN prints as `NaN`.
  **These three forms are not readable** by Part II's grammar (they read
  as symbols); this is a round-trip gap in the reference, not a rule to
  conform to — a host may close it, and is not required to reproduce it.
- A `Char` prints as `'x'`, escaping `\n` `\t` `\r` `\\` `\'` `\0` exactly
  as the reader expects. Every other byte prints raw as the Unicode scalar
  value with the same numeric value (so byte 200 prints as `'È'`, encoded
  in UTF-8), including control characters other than the six escaped ones
  (byte 7 prints as a raw BEL between quotes). This is consistent with the
  reader, which accepts any scalar value `<= 255` between quotes.
- A `String` prints between `"`, escaping exactly `\"` `\\` `\n` `\t`
  `\r` `\0` — the same set the reader decodes. Every other character,
  including other control characters and all non-ASCII, prints raw.
- A proper list prints as `(a b c)`; an improper list prints its final
  non-`Nil` cdr after ` . `: `(A B . C)`. Printing recurses structurally
  on the cdr with **no cycle detection**; since cons cells are immutable
  (Part XII, axis 2) no program can construct a cycle, so this is not
  reachable from Lisp code.
- An integer of a declared width prints as its decimal digits and its
  suffix in lower case (`255u8`, `-3s16`), so it reads back as itself.
- `#S(TYPENAME f1 f2 ...)` prints the brand followed by each field printed
  by these same rules, in declaration order — the exact inverse of the
  reader's record production.
- An array prints as `#(e1 e2 ...)`, each element printed by these same
  rules — the inverse of the reader's array production. A host may abridge
  a long array for display; the reference shows the first 100 elements and
  then a `#<...N more>` marker, which is not readable, so an abridged array
  can never read back as a shorter one. Serialization paths (channel and
  spawn payloads) print unabridged. An array that contains itself prints
  `#<circular-array>` at the back-reference. A typed array prints as the
  non-readable `#<typed-array:int64 e1 e2 ...>`, with its element type in
  that place (`float64`, `u8`, ...), abridged the same way.
- **Opaque values print as non-readable tags**, and a host must print
  *something* non-readable for them (the exact text is not portable):
  `<builtin>`, `<lambda>`, `<fexpr>`, `<macro>`, `<vau>`, `<native>`,
  `<hash-table>`, `<environment>`, and for a condition value
  `#<error "message">` or `#<error "message" data>` (message rendered as
  a debug-escaped string, data printed by these rules). Ports, network
  handles, and process handles print as `#<port:...>`, `#<net:...>`,
  `#<process ...>`.

## Part IV — Data model: types, equality, and truth

**The primitive types** are: `Nil` (the empty list, doubling as boolean
false), symbols, fixnums (`Number`), floats, characters (`Char`), strings,
and cons cells — plus compound and host-facing types (hash tables, arrays,
typed arrays, environments, closures and the other callables, records,
first-class conditions, and opaque handles for ports/network/processes)
whose equality rules differ from each other and are stated individually
below. Part V covers numeric detail; this section covers identity,
equality, truth, and the exact contract of each collection type.

**`NIL` is not a symbol.** `()` and the token `NIL` are the same value, a
distinct `Nil` type with no symbol behind it. `(symbolp nil)` is `NIL`;
`(atom nil)` and `(null nil)` are `T`; `(car nil)` and `(cdr nil)` are
`NIL` (not errors); `CAR`/`CDR` of any other non-cons is an error. There
is no distinguished `True` type; `T` is an ordinary interned symbol, bound
to itself in the global environment and unrebindable (Part II), used by
convention as *a* truthy value, not *the* truthy value.

**Truth is exactly "not `Nil`".** `IF`, `COND`, `AND`, `OR`, `WHILE`, and
`NOT` dispatch on one predicate (`is_truthy`): a value is false if and
only if it is `Nil`; every other value — `0`, `0.0`, the empty string, an
empty hash table, any symbol — is true.

**`Char` and `Number` are distinct types.** `'a'` is a `Char` with code
97; `97` is a `Number`. `(charp 'a')` is `T` and `(fixp 'a')` is `NIL`.
They are never `EQ` or `EQUAL` to each other, though arithmetic and
numeric comparison coerce a `Char` to its code (Part V): `(eq 'a' 97)` is
`NIL`, `(= 'a' 97)` is `T`.

**Strings are sequences of Unicode scalar values; characters are bytes.**
A string may contain any scalar value (`"héllo"` has length 5); every
string primitive that takes or returns an index counts code points
(`string-length*`, `index`, `substring`). A `Char` is always in
`0..=255`; `(make-char n)` errors outside that range; `(char-code c)`
returns a `Char`'s code, or for a non-empty string the full code point of
its **first** character (which may exceed 255; the empty string is an
error); `(code-char n)` returns a **one-character string**, not a `Char`.

**`EQ` is identity** (#816; for conses since #454). Two values of different
types are never `EQ`. Within one type:

- **Heap values: the same object.** This covers conses, strings, arrays,
  typed arrays, hash tables, records, condition values, closures, macros,
  fexprs, operatives, the results of `WRAP` and `UNWRAP`, environments,
  host-registered functions and opaque host handles. `(let ((x (cons 1 2)))
  (eq x x))` is `T`, and so is `(eq (cdr (cons 0 x)) x)`: the way an object is
  reached does not matter. Two objects with the same content are not `EQ`:
  `(eq (cons 1 2) (cons 1 2))`, `(eq "ab" (concat "a" "b"))`,
  `(eq (make-error "m" nil) (make-error "m" nil))` and
  `(eq (lambda (x) x) (lambda (x) x))` are `NIL`. This is not host latitude: a
  host must neither copy an object where the program can compare it with the
  original, nor merge two objects with the same content.
- **Quoted literals.** Each literal that the reader reads is one object, and
  every evaluation of it returns that object. With `(defun f () '("ab"))`,
  `(eq (f) (f))` is `T`.
- **Fixnums and characters**: the same value. `(eq 100000 100000)` is `T`,
  however a host represents them.
- **Floats**: IEEE `==`, except that `NaN` is `EQ` to `NaN`
  (`lisp_float_eq`). So `(eq 0.0 -0.0)` and `(eq (/ 0.0 0.0) (/ 0.0 0.0))` are
  both `T`. A host must reproduce both, not delegate to its language's native
  float comparison unmodified.
- **Symbol**: identity of the interned symbol object. Because the reader
  interns, two reads of the same name in the same symbol table denote the
  same object. Note that `(make-environment)` with no arguments creates a
  **separate symbol table** (below), so a symbol *interned or read inside
  that environment* is a different object from the same-named symbol
  outside it — `(eq 'foo (eval '(read-from-string "foo") e))` is `NIL` for
  such an `e`, while `(eq 'foo (eval ''foo e))` is `T` because the quoted
  form carries the outer symbol object into `e`.
- **`Nil`**: always `EQ` to `Nil`.
- **Builtin**: two references to the same primitive operation are `EQ`
  (`(eq car (function car))` is `T`).

In the reference this is `lisp_eq` (`src/lib.rs`). The library's `EQL` is the
same relation, because `EQ` already compares numbers and characters by type and
value.

**`EQUAL` compares by content.** In the reference it is library code
(`lib/04-predicates.lisp`). Two conses are `EQUAL` when their `CAR`s and their
`CDR`s are; a cons is never `EQUAL` to an atom. Two atoms are `EQUAL` when they
are `EQ`, or when they are

- strings with the same characters;
- records with the same brand name and pairwise `EQUAL` fields: `(equal #S(p 1)
  #S(q 1))` is `NIL`;
- condition values with the same message and `EQUAL` data;
- closures, macros, fexprs or operatives with the same parameter list, bodies
  that are `EQUAL` as data, and the identical captured environment, or `WRAP`
  or `UNWRAP` of two such values.

Hash tables, arrays, typed arrays, environments and opaque host handles are
`EQUAL` only when they are `EQ`; a host extension type defines its own content
relation. See Part XI's `hash-code` for the kernel
primitive that agrees with `EQUAL`. **`EQUAL` performs no numeric contagion**:
`(equal 5 5.0)` is `NIL`, `(equal 'a' 97)` is `NIL`. A host must not "helpfully"
make them true.

In the reference, `EQUAL` on atoms is the builtin `$atom-equal`, which is
`PartialEq for LispVal` (`src/lib.rs`). `CATCH` tags (Part VI) and hash table
keys (below) use that relation too, not `EQ`: `EQ` becoming identity did not
change them.

**Hash tables, arrays, typed arrays, and environments each have a
specific, closed contract**, stated here so that a program which runs on
the reference does not break on a host whose native map or vector type
has slightly different key-equality or element-type rules:

- **Hash table.** `(make-hash-table)` takes **no arguments**; there is no
  `:test` and no way to choose a key-equality policy. Keys and values are
  unconstrained (any type, including hash tables, arrays, closures, and
  `Nil` as a key), and one table may mix key types. Key equality is
  `EQUAL` (the reference stores keys in a
  `HashMap<LispVal, LispVal>` whose `Eq` is `PartialEq for LispVal` and
  whose `Hash` is consistent with it): a fresh `(cons 1 2)` finds a key
  stored as `(cons 1 2)`; `1` and `1.0` are **distinct** keys; `0.0` and
  `-0.0` are the **same** key; `NaN` finds `NaN`; a lambda constructed
  with the same text in the same environment finds the stored lambda;
  content-identical arrays are distinct keys. A host whose native map
  derives hashing independently of equality must make the two agree on
  every one of these points. Operations: `(sethash table key value)`
  inserts or replaces and returns `T`; `(gethash table key)` returns the
  value, or **`NIL` when the key is absent — there is no second return
  value and a stored `NIL` is indistinguishable from absence**; `(remhash
  table key)` removes and returns `T` whether or not the key was present;
  `(keys table)` returns a list of the keys in **unspecified order**. The
  table argument is always first; passing a non-table is an error.
- **Array.** `(array n)` creates a fixed-length vector of `n` slots, each
  `Nil`; `n` must be a non-negative fixnum (a float, a negative number, or
  a non-number is an error). The length never changes: there is no
  resize, push, or pop primitive for this type, and a host must not add
  one under these names. Slots hold independently typed values of any
  type; `(store arr i v)` overwrites slot `i` and **returns `v`**;
  `(fetch arr i)` returns slot `i`; `(array-length* arr)` returns `n`. An
  index must be a non-negative fixnum (`-1` and `1.0` are errors) and
  must satisfy `i < n` (an out-of-range index is an error, never a
  wraparound or a silent `NIL`). An array may contain itself. The
  reference refuses `n > 16,777,216` (2^24) with an error rather than
  attempting the allocation; the specific ceiling is a reference detail,
  but *some* finite, catchable-error ceiling is required, in the same
  spirit as Part X's fuel and Part VI's recursion bound.
- **Typed array.** `(typed-array n elem-type)` — `n` as for `array`, and
  `elem-type` must be one of the symbols `INT64`, `FLOAT64`, `S8`, `U8`,
  `S16`, `U16`, `S32`, `U32`, `S64` (the same type as `INT64`) or `U64`
  (case folded by the reader, so `'int64` works); any other symbol or a
  non-symbol is an error. (The reference also accepts `FLOAT32`, which is not
  part of this specification.) Slots are initialized to the zero of the type.
  `fetch`, `store`, and `array-length*` accept typed arrays with the same
  index rules as `array`. Storage is type-checked per slot by a rule
  **narrower than Part V's arithmetic coercion**: an `INT64` array
  accepts only a `Number` (a `Float` or a `Char` is an error — `Char` is
  **not** coerced to its code here); a `FLOAT64` array accepts a `Float`
  (stored as-is, including `NaN`) or a `Number` (converted to the nearest
  `f64`), and rejects a `Char`. An array of a declared width accepts a
  value of exactly that type, or a `Number` in its range, which it stores as
  that type; a `Number` outside the range is a `range-error`, and anything
  else, another width included, is a `type-error`. An `INT64` or `FLOAT64`
  array rejects an integer of a declared width. Reading always yields the
  declared type (`Number` for `INT64`, `Float` for `FLOAT64`, `5u8` for
  `U8`). Typed arrays compare by
  identity.
- **Environment.** `(the-environment)` returns the current lexical
  environment as a first-class value; `(make-environment)` with no
  arguments returns a **fresh root environment holding only native
  builtins and `T`**: none of `lib/*.lisp` is present, **no capability is
  enabled** (regardless of the caller's grants), and it has its own
  symbol table and its own dynamic-variable registry.
  `(make-environment parent)` returns an ordinary lexical child of
  `parent` that sees every binding of `parent` and **shares** `parent`'s
  capability grant, symbol table, and dynamic registry. Two or more
  arguments, or a non-environment argument, is an error. `(eval form
  env)` evaluates `form` in `env`. A host that makes the zero-argument
  form return a stdlib-loaded or capability-carrying environment has
  implemented a different, more permissive primitive.

## Part V — The numeric tower

The two general numeric types are `Number` (a 64-bit two's-complement
signed integer, the fixnum, also named `s64`) and `Float` (IEEE 754
binary64). Beside them are the integers of a declared width, `s8`, `u8`,
`s16`, `u16`, `s32`, `u32` and `u64`, which mix with neither unless this Part
says so (see *Integers of a declared width* below). There are no bignums,
ratios, or complex numbers, on any host: an integer without a suffix is 64
bits wide and wraps everywhere (#821). A host whose implementation language
has wider integers must reduce their results.

The rules from here to *Integers of a declared width* are about `Number`,
`Float` and `Char`.

**Contagion.** In `+`, `-`, `*`, `/` and in the comparisons `<`, `>`,
`=`, if **any** operand is a `Float`, every operand is converted to
`f64` and the operation is performed in floating point — a call-wide
predicate, not first-argument-wins or pairwise promotion. A `Char`
operand is unconditionally coerced to its code point (as a fixnum in the
integer path, as an `f64` in the float path) in these same operators.
Any other operand type (string, symbol, `Nil`, list) is an error.

**The four arithmetic operators** (`apply_math_op`,
`src/evaluator/builtins_core.rs`):

- `(+ a...)` is variadic; `(+)` is `0`. `(* a...)` is variadic; `(*)` is
  `1`. `(- a)` negates; `(- a b...)` subtracts each later operand from
  the first; `(-)` is an error. N-ary `-` associates to the **left**:
  `(- a b c)` is `((a - b) - c)`, never `a - (b + c)` — float addition
  is not associative, so the orders can differ (`(- 1e16 1.0 1.0)` is
  `1e16`, where summing the subtrahends first gives
  `9999999999999998.0`). Every tier (tree-walker, typed, native) must
  use the left fold (#804). `(/ a b)` takes **exactly two**
  operands; one or three is an error. Integer-path results are fixnums;
  float-path results are floats (`(+ 1 2.0)` is `3.0`, `(* 2 'a')` is
  `194`).
- Fixnum `/` **truncates toward zero** (`(/ 7 2)` is `3`, `(/ -7 2)` is
  `-3`) and never returns a float. Fixnum division by zero is an error.
  Float `/` never checks for zero: `(/ 1.0 0)` is `inf`, `(/ 0.0 0.0)` is
  `NaN`, `(/ -1.0 0.0)` is `-inf`.
- **Overflow** on the integer path wraps modulo 2^64 (two's complement)
  **and sets the global `OVERFLOW` flag**, observable from Lisp with
  `(flag-set-p 'OVERFLOW)` and cleared with `(clear-flag 'OVERFLOW)` or
  `(clear-all-flags)`: `(+ 9223372036854775807 1)` returns
  `-9223372036854775808` and sets the flag. The same wrap-and-flag rule
  applies to `(- i64::MIN)`, `*`, `(/ i64::MIN -1)`, `(remainder i64::MIN
  -1)`, `gcd`, and `lcm`. Condition flags belong to one world. Every
  program can read them. A `WITH-CAPABILITIES` fence saves the flags on
  entry and restores them on every exit (value, error, `THROW`): its body
  sees the caller's flags, and no flag change inside it reaches the
  caller. A forked world (`fork_world`) and a spawned child start
  with every flag clear, and a flag set there does not reach the parent
  (#1001).

**Remainder and modulus — two operators, two sign conventions, and both
accept only fixnums** (`REMAINDER`: `builtins_core.rs`; `MOD`:
`builtins_extra.rs`). A `Float` or a `Char` operand to either is an error
— Part V's contagion and char coercion do **not** apply here, and a
zero divisor is an error in both:

- `(remainder a b)` is the truncated remainder, sign following the
  *dividend*: `(remainder -7 2)` is `-1`, `(remainder 7 -2)` is `1`.
- `(mod a b)` is the Euclidean remainder, always in `0 <= r < |b|`:
  `(mod -7 2)` is `1`, `(mod 7 -2)` is `1`.
- On the one overflowing input, `(mod i64::MIN -1)`, the reference
  returns `0` **without** setting `OVERFLOW`, whereas `/` and `REMAINDER`
  on `(i64::MIN, -1)` set the flag. See Part XII, axis 4.

**Comparison** (`<`/`LESSP`, `>`/`GREATERP`, `=`): each takes **two or
more** operands (one is an error) and is a monotone chain — `(< a b c)`
is `T` exactly when `a < b` and `b < c`; `(= a b c)` when all are
numerically equal. Operands may mix fixnum, float, and character freely:
two fixnums (or two characters) compare exactly as integers; a pair
involving a float is compared exactly by mathematical value, with no
rounding of the fixnum through `f64` (so a fixnum above 2^53 never compares
equal to a float it is not equal to); `(= 5 5.0)` is `T`; `(< 1 'a' 200)` is `T`. Any non-numeric operand (a string, a
symbol, `Nil`) is an error, never a permissive `NIL`. Equality of floats
under `=` is exact IEEE `==` (so `(= NaN NaN)` is `NIL` — unlike `EQ`,
Part IV).

*Mixed fixnum/float comparison — normative rule (#516, #553).*
Unlike `+ - * /`, a comparison chain is evaluated over **adjacent pairs**,
left to right, stopping at the first pair that fails. Each pair is decided
on its own, **exactly**: two fixnums compare as integers, two characters by
code point, and a pair involving a `Float` by the mathematical value of
each operand, so no operand is rounded through `f64`. A NaN is unordered:
every comparison with a NaN (`=`, `<`, `>`, `<=`, `>=`) is `NIL`. So
`(= 9007199254740993 9007199254740992.0)` is `NIL`,
`(< 9007199254740992.0 9007199254740993)` is `T`, and `=` is transitive:
`(= 9007199254740993 9007199254740992 9007199254740992.0)` is `NIL`. Because
the chain stops at the first false pair, a later non-numeric operand is
never examined: `(< 2 1 'a)` is `NIL`, while `(< 1 2 'a)` is an error. A host
must not substitute an `f64` comparison.

**Other numeric primitives the corpus relies on**, with their exact
result types: `(float x)` converts a fixnum or char to `Float` (identity
on a float). `(floor x)`, `(ceiling x)`, `(round x)`, `(truncate x)`
accept any numeric and return a **fixnum**; `round` rounds half **away
from zero** (`(round 2.5)` is `3`, `(round -2.5)` is `-3`, `(round 0.5)`
is `1`); a result outside fixnum range saturates to `i64::MIN`/`i64::MAX`
and a `NaN` argument yields `0`. `(expt base exp)`: fixnum base with
non-negative fixnum exponent yields a fixnum and **errors on overflow**
(no wrap, no flag — `(expt 2 70)` is an error); a negative fixnum
exponent yields a float; any float operand yields a float. `sqrt`, `sin`,
`cos`, `tan`, `exp`, `log` accept any numeric and return a float.
`(gcd ...)` and `(lcm ...)` are variadic over fixnums with `(gcd)` = `0`,
`(lcm)` = `1`. `(max a ...)` and `(min a ...)` are variadic over one numeric type: with any float argument the result is a float, so `(max 0.5 1)` is `1.0`; an all-fixnum call stays a fixnum. Floats follow IEEE 754-2019 `maximum`/`minimum` (#530): a NaN argument makes the result NaN, and `-0.0` orders below `+0.0`, so `(max -0.0 0.0)` is `0.0` and `(min 0.0 -0.0)` is `-0.0`. In typed code the operands must share one type: an integer literal beside a `float64` operand is a type error, not a coercion. `(plusp x)` and `(minusp x)` accept a fixnum or a float;
`(zerop x)` accepts **only a fixnum** — `(zerop 0.0)` is an error — and
all three error on a non-number. (Clarification, #553: `zerop` rejects
every `Float` — `0.0`, `-0.0`, `NaN`, `inf` — not only a nonzero one; use
`(= x 0)` for a float-tolerant test.)

**Every arithmetic result must match the Rust reference bit-for-bit** —
wrapped integer results included, and float results, which are ordinary IEEE
binary64 operations in round-to-nearest-even.

### Integers of a declared width

`s8`, `s16`, `s32` are two's-complement signed integers of 8, 16 and 32 bits;
`u8`, `u16`, `u32`, `u64` are unsigned. They are ordinary first-class values,
written with a suffix (Part II). `s64` is the `Number` type itself, and
`int64` is its older name. `(integer-type x)` is the name of the type of any
integer as a symbol (`U8`; `S64` for a `Number`) and `NIL` for everything
else. `numberp` and `fixp` are true of them.

- **Operands share one type.** `+ - * /` (`quotient`), `remainder`, `mod`,
  `< > <= >= = /=`, `logand`, `logior`, `logxor`, `min` and `max` take
  operands of one declared width, whose type is the type of the result. A
  `Number` among them takes that type; if it is out of range the call is a
  `range-error`: `(+ 250u8 1)` is `251u8`, `(+ 1u8 300)` is an error. A
  comparison compares the values instead, so `(= 1u8 300)` is `NIL`; `min` and
  `max` do too, and only a `Number` that is the result must fit: `(min 1u8
  300)` is `1u8`, `(max 1u8 300)` is a `range-error`. Two different widths, or a declared width beside a `Float` or a
  `Char`, are a `type-error`. There is no other implicit conversion.
- **Overflow** wraps modulo 2 to the power of the width **and sets the
  `OVERFLOW` flag**, for every width as for `Number`, and at every step of a
  variadic call: `(+ 255u8 1u8)` is `0u8`, `(- 3u8 5)` is `254u8`,
  `(- -128s8)` and `(/ -128s8 -1)` are `-128s8`, all with the flag set. So
  an unsigned subtraction below zero, and the negation of an unsigned value
  other than zero, set it.
- **Division** truncates; `remainder` has the sign of the dividend, `mod` is
  never negative; a zero divisor is an error. For an unsigned type
  `remainder` and `mod` are the same.
- **Bit operations** act on the bits of the width: `(lognot 5u8)` is `250u8`.
  `(ash x n)` takes a `Number` as the count; a left shift that loses bits
  wraps and sets the flag, a right shift of a signed value copies the sign
  and never sets it. `(rot x n)` rotates within the width.
- `zerop`, `plusp`, `minusp`, `evenp`, `oddp`, `1+`, `1-` and `abs` accept
  every width. `(float x)` is the nearest `Float`. `sqrt`, `expt`, `gcd`,
  `lcm`, `floor` and the other functions of this Part accept only the types
  they name above: an integer of a declared width there is an error. So it is
  as the index or the size of an array (`fetch`, `store`, `array`,
  `typed-array`) and as a character code (`code-char`).
- **Conversions** are named. For each of the eight types `T`, `(to-T x)` is
  `x` as that type, or a `range-error` if it does not fit; `(wrap-T x)`
  keeps the low bits; `(saturate-T x)` is the nearest value of the type.
  None of them sets a flag. The operand is an integer of any type; a `Float`
  or a `Char` is a `type-error`.
- **Equality.** `eq`, `eql` and `equal` are true of two integers of the same
  type and value only: `(equal 5u8 5)` is `NIL`, and they are different
  hash-table keys. `equalp` compares the numbers: `(equalp 5u8 5)` is `T`.
- **Declarations.** In a type annotation the names above are the types. A
  parameter of a compiled function that has a declared width accepts a value
  of exactly that type, not a `Number`. For such arguments a compiled function
  gives the same value, error and flag as the interpreted one.

**A host lacking a width must refuse a program that uses it**: the literal is
a parse error, the conversion functions and the type name are unbound or
unknown. It must not substitute another width, wider or not.
This does not make the host conformant; it keeps a partial host from giving
wrong results.

## Part VI — Evaluation model

**Evaluating a value** (`eval_step`, `src/evaluator/special_forms.rs`):
`Nil` evaluates to `Nil`; a keyword symbol evaluates to itself; any other
symbol is a variable reference resolved per the rules below (an unbound
symbol is an error); every non-symbol atom — number, float, char, string,
and every compound or opaque value that is not a cons — is
self-evaluating. A cons is a *form*: if its head is a symbol carrying a
special-form tag, the form is dispatched to that special form; otherwise
it is an application.

**Special forms are recognized by symbol identity, not by binding.** The
tag is attached to the interned symbol at intern time
(`SymbolTable::intern`, `src/environment.rs`), so a form whose head is
one of the names in Part VII is *always* that special form — a local or
global binding of that name is never consulted in operator position.
Conversely the names are not reserved as variables: `(let ((if 3)) if)`
is `3`. Special forms are not first-class: evaluating the bare symbol
`IF` is an ordinary (usually unbound) variable reference, and a special
form cannot be passed to `FUNCALL`/`APPLY`.

**Application evaluates the operator first, then the operands left to
right, each exactly once.** The operator position is evaluated by the
ordinary rule above (there is no separate function namespace: a symbol in
operator position resolves to its variable value). If the operator value
is a macro, fexpr, or `VAU` operative, the operands are **not** evaluated
(see below). Otherwise the operand list must be a proper list (a dotted
operand list is an error) and each operand is evaluated in order; the
resulting value is then applied. Applying anything other than a closure,
builtin, or native function is an error ("not a function"), as is an
arity mismatch.

**`IF` takes exactly three operands**: `(if test then else)`. A
two-operand `(if test then)` or a four-operand form is an **error**, not
an implicit `NIL` else — `WHEN`/`UNLESS` (library macros in
`lib/12-control.lisp`) exist for the one-armed case. The arity rule holds
in every position and every tier: a two-operand `if` inside a function
body, or in a body a host compiles ahead of time, is the same error as one
at top level, and a host may not accept one or four operands as an
extension (clarification, #553). The test is evaluated (non-tail); then
exactly the selected branch is evaluated, in tail
position; the other branch is never touched.

**`COND`**: `(cond clause...)`. Each clause must be a non-empty proper
list `(test body...)`; an atom clause or an empty `()` clause is an error
(detected only when reached). Tests are evaluated in order until one is
truthy; that clause's body forms are then evaluated in order and the
**last body form is in tail position**. A clause `(test)` with no body
returns the test's value. If no test is truthy, `COND` returns `NIL`.

**`PROGN`**: `(progn)` is `NIL`; otherwise the forms are evaluated in
order and the last is in tail position.

**`AND` and `OR` are kernel special forms in the reference** (Part VII).
`(and)` is `T`; `(and f...)` evaluates left to right and returns `NIL`
at the first `NIL`, else the value of the last form. `(or)` is `NIL`;
`(or f...)` returns the first truthy value, else `NIL`. **No position in
`AND`/`OR` is a tail position.**

**`QUOTE`** takes exactly one operand and returns it unevaluated.
**`QUASIQUOTE`** takes exactly one template and rebuilds it
(`quasiquote_eval`, `src/evaluator/quasiquote.rs`): an atom is returned
as-is; a cons `(UNQUOTE e)` is replaced by the value of `e`; a list
element `(UNQUOTE-SPLICING e)` is replaced by the elements of the value
of `e`, which must be a proper list (else an error), followed by the
processed rest of the list — this works in any element position,
including before a dotted tail; any other cons is rebuilt from its
processed car and cdr. **There is no nesting-level tracking**: an inner
`` ` `` is an ordinary symbol `QUASIQUOTE` in the template and inner
`,` forms are still evaluated at the *outer* level — `` `(a `(b ,(+ 1 2))) ``
yields `(A (QUASIQUOTE (B 3)))`. An `UNQUOTE` with other than one operand
is an error; an ill-formed `UNQUOTE-SPLICING` is treated as ordinary data.

**`LET` binds in parallel; `LET*` binds sequentially.** Both take a
binding list followed by **at least one** body form (a bare `(let ())` is
an error; `(let () 1)` is `1`). Every binding must be a two-element list
`(name init)` — `(x)` or a bare `x` is an error — and `name` must be a
non-keyword symbol other than `T` (`NIL` is not a symbol, so `(let ((nil
1)) ...)` is an error). In `LET`, every `init` is evaluated in the
**outer** environment, in order, before the body sees any new binding.
In `LET*`, one new frame is created and each `init` is evaluated with all
earlier bindings of the same `LET*` already installed. Multiple body
forms are implicitly wrapped in `PROGN`; the body is in tail position.

**Tail calls: a specific, closed list of positions receive proper,
unbounded tail-call elimination** (the trampoline in
`run_trampoline_inner`, `src/evaluator/functions.rs`): the last form of a
`LAMBDA` body; both branches of `IF`; the last body form of the selected
`COND` clause; the last form of `PROGN`; the (implicitly `PROGN`-wrapped)
body of `LET` and `LET*`; the body of a `VAU` operative or fexpr; the
expansion of a macro; and, where the call itself is in a tail position, the
form that `EVAL` evaluates in a given environment and the body that
`FUNCALL` or `APPLY` calls (#776). So an operative that selects one of its
operands and ends with `(eval operand env)` keeps its caller's tail call,
as `IF` does. A call in any of these positions to another
function, however long the chain, must not grow the host's native stack:
`(defun tl (n) (if (= n 0) 'done (tl (- n 1))))` runs for ten million
iterations. **Every other position is a non-tail position**, and a
portable program must not rely on tail behavior there — in particular the
body of `CATCH`, `BLOCK`, `UNWIND-PROTECT`, `HANDLER-CASE`, `AND`, `OR`,
`WITH-FUEL`, `WITH-CAPABILITIES`, `PROG`, `WHILE`, `FOR`, and every
function-call *argument*. Nor does the form that `EVAL` of one argument
evaluates: its frame sees every declaration until the evaluation is over
(see "Dynamic variables" below). Nor does a call that `MAPCAR` or another
higher-order builtin makes, or one through a host embedding API.

**Non-tail evaluation depth is bounded, and exceeding the bound is a
catchable error**, not a native stack fault (`DepthGuard`,
`src/evaluator/core.rs`; host-adjustable). The bound counts **pending
non-tail calls of functions written in Lisp** — one per lambda, fexpr,
vau, macro-expander or compiled-function call that has not returned and
was not replaced by a tail call; builtins, special forms and the
evaluation of arguments cost nothing (#820). The reference default is
50,000 pending calls in release builds and 4,000 in debug builds
(debug frames cost roughly ten times more; the exact number is a host
detail, not part of the language), and on native targets it is **one
limit shared by the tree-walking interpreter and compiled code**: a
compiled call entered from the interpreter continues the caller's
count against the same limit, so a program's result does not depend on
which tier runs it. A host must size its native stack so that this
bound, not the stack, is what a program hits first; the reference runs
the evaluator on a 2 GiB thread in release builds (1 GiB in debug
builds) for exactly this reason. On `wasm32` the host owns the stack
and the tiers keep smaller separate limits (500 interpreted / 200
compiled).

**`LAMBDA` parameter lists are fixed-arity, plus at most one rest
parameter**, spelled either `(a b &REST r)` or with a dotted tail `(a b .
r)` — never both. `&REST` must be followed by exactly one symbol; any
other `&`-prefixed name (`&OPTIONAL`, `&KEY`, ...) anywhere in the list
is an error **at definition time**; parameter names must be non-keyword
symbols other than `T`. A body of zero forms is legal and evaluates to
`NIL`; multiple forms are wrapped in `PROGN`. Calling a lambda with `n`
fixed parameters and no rest parameter requires exactly `n` arguments;
with a rest parameter, at least `n` — the surplus is collected into a
fresh proper list (possibly `NIL`) bound to the rest parameter. A closure
captures the environment in which the `LAMBDA` form was evaluated; each
call creates one fresh frame whose parent is that captured environment
(lexical scoping — the caller's environment is never consulted for
lexical lookup). `(function f)` / `#'f` returns the value of `f` if it is
a callable (else an error); `#'(lambda ...)` is the same as the `LAMBDA`
form.

**Variable resolution** (`Environment::resolve`): if the symbol is
dynamic (below), read the symbol's single global value cell. Otherwise
walk the lexical frame chain from the current frame outward; the root
frame's storage *is* the symbol's value cell. An unbound symbol is an
error.

**`SETQ`**: `(setq var1 val1 var2 val2 ...)` — an odd number of operands
is an error; each `var` must be a non-keyword symbol other than `T`; each
`val` is evaluated (left to right, each assignment taking effect before
the next `val` is evaluated) and the last value is returned. Each
assignment resolves its target as follows (`Environment::update_sym`):
1. If the symbol is dynamic, write its global value cell. Read together
   with the dynamic-variables paragraph, this is coherent: where a symbol
   was dynamic at elaboration, `LET`, lambda parameters, and every other binding form
   install a *dynamic* binding for it (saving and later restoring the
   same cell) rather than a frame slot, so `(let ((x 1)) (setq x 2) x)`
   is `2` whether or not `x` is dynamic.
2. Otherwise walk the lexical chain outward and overwrite the first frame
   in which the symbol is already bound (the root frame counts as bound
   when the symbol's value cell holds a value).
3. If no frame binds it, **create** a new binding in the frame where the
   `SETQ` was evaluated (or in the global cell if that is the root): `(let
   ((x 1)) (setq y 2) y)` is `2` and `y` is unbound afterwards. `SETQ` of
   an unknown name is never an error.

**Dynamic variables use shallow binding. Specialness is fixed at
elaboration.** `(defdynamic name init [docstring])` — also spelled
`(defvar ...)`, the same special form — requires an `init` form (a
one-operand `(defdynamic *x*)` is an error), marks the symbol dynamic in
the environment's shared registry, then evaluates `init` and stores it in
the symbol's global value cell, and returns the symbol. (The reference
prints a warning to stderr when the name lacks `*earmuffs*`; that is not
normative.) A definition (`LAMBDA`, `DEFUN`, a macro, fexpr or `VAU`
operative) is *elaborated* when it is read into its callable form; a form
nested in it is elaborated with it. The declaration governs forms
elaborated after it, and no others:
- a binding or reference elaborated before the declaration stays lexical:
  `(defun f (x) (lambda () x))`, `(setq g (f 10))`, `(defdynamic x 99)`,
  `(funcall g)` yields `10`, and `(f 5)` still binds `x` lexically;
- a free reference reads the global cell unless a lexical frame binds it;
- every binding form (`LET`, `LET*`, lambda and macro parameters, `PROG`
  variables, `FOR`) binds it by saving the cell's current contents,
  installing the new value, and **restoring the saved contents when the
  form exits by any path** — normal return, error, `THROW`,
  `RETURN-FROM`, `RETURN`/`GO`, or fuel exhaustion — including bindings
  accumulated across a chain of tail calls, which are restored in LIFO
  order when the chain finally returns: `(defdynamic *x* 1) (catch 'c
  (let ((*x* 2)) (throw 'c 0))) *x*` is `1`;
- `SETQ` writes the cell (rule 1 above), so an assignment inside a
  dynamic binding is visible to callers until the binding exits and is
  then undone by the restore;
- there is no undeclare. Scoping the declaration to a file or module, or
  letting a later declaration change already elaborated code, is a
  conformance failure.

A call frame sees the declarations that its callee's definition saw, so
the rule holds for every form in the body. `EVAL` with an explicit
environment keeps the number of that environment. `EVAL` with one
argument, `EVLIS` with one argument and `LOAD-FILE` elaborate each form
when they evaluate it, so they see every declaration made by then.
Symbols in the registry are shared by an environment and all its lexical
children (and copied by a world fork); `(make-environment)` with no
arguments starts with an empty registry (Part IV).

**`VAU`, fexprs, and macros are three distinct operative mechanisms:**
- **`(vau (ops env) body...)`** — `ops` is an *operands parameter*, and
  `env` is a symbol. The operands parameter is either a symbol or a
  *parameter tree*, defined as follows. `env` may be the marker `#ignore`:
  nothing is then bound to the caller's environment, and the operative
  cannot reach it. `#ignore` reads as the symbol `#IGNORE`, which no other
  token reads as; in any other place it is a symbol like the rest.
  A **parameter tree** is `()`, a symbol, or a list whose elements are
  parameter trees. A list may end in a tail, written `&rest s` or as a
  dotted tail `. s`, where `s` is a symbol; `&rest` must be followed by
  exactly one symbol and nothing after it. Trees may nest; a host may
  refuse, as a definition-time error, one nested more than 1000 deep. Every
  symbol in a tree is a binder, except `#ignore`, which matches any operand
  and binds nothing. A symbol may occur at most once in a tree, and must
  not be `env` (unless it is `#ignore`, which may occur any number of times).
  A tree that breaks these rules, or that names a symbol no parameter list
  may bind (`T`, a keyword, or an `&` word other than `&rest`), is a
  definition-time error: the operative is not made.
  On application, the whole tree is matched against the unevaluated operand
  list **before anything is bound**. `()` matches exactly no operands. A list
  of `n` trees matches a list of exactly `n` operands, each matched by the
  tree at its position. A tail matches all the remaining operands, zero or
  more, and binds `s` to them as a list (`()` when there are none). A symbol
  matches the operand it meets, whatever that operand is. When the operand
  list does not match, the call is an error that names the operative (`vau`
  when the call has no name) and says what was expected; nothing is bound.
  For a symbol `ops`, a fresh child of the operative's *definition*
  environment binds `ops` to the **entire unevaluated operand list**; for a
  tree, it binds each symbol to the part of the operand list that its place
  in the tree matches. `env` is bound to the **caller's environment** as a
  first-class value; the body (implicitly `PROGN`-wrapped) runs in tail
  position. `((vau (o e) (list o (eval (car o) e))) (+ 1 2))` is
  `(((+ 1 2)) 3)`. `$VAU` is an alias.
  Example: `(vau ((a (b &rest c)) e) (list a b c))` applied to `(1 (2 3 4))`
  is `(1 2 (3 4))`; applied to `(1 2)`, it is an error, because the second
  operand must be a list.
  A parameter tree is outside the Core subset, whose `vau` takes two symbols.
  Applied to values (below), the operative receives the list of the values
  as `ops`, and a tree matches that list the same way. Anonymous `(vau ...)`
  and `defvau` (library) both produce ordinary first-class values.
- **A fexpr** — `(defexpr name (params...) body)` or the anonymous
  `(fexpr (params...) body...)` — takes a proper parameter list with no
  rest parameter (a dotted tail is an error). A fexpr with **exactly one
  parameter** binds it to the whole unevaluated operand list; a fexpr
  with `n != 1` parameters requires exactly `n` operands and binds them
  one-to-one, unevaluated. The body runs in a fresh child of the
  definition environment, in tail position, with no access to the
  caller's environment except through values it is handed.
- **Applying an operative to values.** `APPLY`, `FUNCALL`, `MAPCAR` and
  every other function that calls its argument treat an operative alike:
  the values become its operands, and the environment of the call its
  `env`. That environment is the caller's own for `APPLY`, `FUNCALL` and
  `MAPCAR`; a library function written in Lamedh (`REDUCE`, `MAP`) calls
  from its own frame, so a program must not rely on what `env` holds there. `(funcall (vau (o e) o) (+ 1 2))` is `(3)`. A macro is not
  callable this way, except by `APPLY`, which expands it and evaluates the
  expansion.
- **`(wrap operative [view])` and `(unwrap applicative)`** (#776) convert
  between the two kinds of callable. A wrapped operative is a function: a
  call evaluates the operands left to right, each once, and gives the list
  of the values to the operative, with the environment of the call.
  `((wrap (vau (x #ignore) x)) (+ 1 2) 4)` is `(3 4)`. An unwrapped
  function is an operative that applies the function to its operands as
  they are: `((unwrap car) (1 2))` is `1`. Each undoes the other: `(unwrap
  (wrap v))` is `EQ` to `v`, and `(wrap (unwrap f))` to `f`. There is one
  level only: `WRAP` of an applicative and `UNWRAP` of an operative are
  errors. `view` is `:ignore` (the default) or `:read`; an operative whose
  `env` is not `#ignore` is accepted only under `:read`, so an applicative
  that can reach its caller's variables says so where it is made. A fexpr
  never receives that environment, so every view accepts it.
- **A macro** — `(defmacro name (params...) body)` or the anonymous
  `(macro (params...) body...)` — has a lambda-style parameter list
  (fixed parameters plus optional `&REST`/dotted rest) checked with the
  same arity rules as lambdas. The body runs in a fresh child of the
  definition environment with the unevaluated operands bound, producing
  an *expansion*; the expansion is then evaluated in the **caller's**
  environment, in tail position. **A macro call is
  expanded once, when the code that contains it is elaborated (#814)**, as
  in Common Lisp, not when the call runs:
  - *When.* A `LAMBDA` body, so also a `DEFUN`, is expanded when the
    `LAMBDA` form is evaluated, together with the `LAMBDA` forms inside it.
    A top-level form, and the form given to `EVAL`, is expanded as a whole
    just before it runs. The forms of a top-level `PROGN`, and of a macro
    that expands to one, count as top-level forms: each is expanded after
    the ones before it have run.
  - *Which heads.* A symbol that is at that moment globally bound to a
    macro, and that nothing around the call binds: `(let ((when f)) (when
    x))` calls `f`.
  - *Expansion that does not end.* A host may stop expanding calls that are
    themselves inside an expansion, after a limit of its own, and leave the
    rest to expand when they run.
  - *Other macro values.* A call whose head is a local variable that holds
    a macro, or an expression that returns one, expands and evaluates on
    every run, and so does `(apply macro-value args)`.
  - *Use before definition.* A call whose head is no macro yet is a
    function call. If the name is a macro when the call runs, the call is an
    error that names the macro.
  - *Redefinition.* When the name has been given another value since the
    expansion, the next run of the call expands it again with the new macro,
    or calls the new function, and keeps that. Redefining a function that
    the macro body calls does not do this.
  - *Errors.* An error signalled while expanding does not stop the
    definition: the call expands again when it runs, and signals the error
    there. A non-local exit out of a macro body, and fuel exhaustion, leave
    the definition.

  A macro body therefore observes global state, dynamic variables and
  `gensym` once per call site, when the definition is evaluated. A form that
  must see live state on every call is a job for `VAU` or a fexpr, which are
  never expanded or cached. `(macroexpand form)` performs one expansion step,
  found by the name of the head, without evaluating the result.
- `DEFEXPR` and `DEFMACRO` take three or four operands (`name params
  [docstring] body`); the body is a single form. They bind `name` in the
  current environment (globally, at top level) and return the symbol.

**Three non-local exit mechanisms exist, all dynamic-extent, and an
unmatched exit of any of them is not a condition — it propagates to the
top level and halts the unit of execution** (they are distinct `LispError`
variants — `Throw`, `ReturnFrom`, `Return`, `Go` — that `HANDLER-CASE`
and `ERRORSET` deliberately let pass, Part VIII):
- **`(catch tag-form body...)`** evaluates `tag-form` (so tags are
  values), then the body forms in order (**not** tail positions),
  returning the last value or `NIL` for an empty body. **`(throw tag-form
  value-form)`** evaluates both and unwinds to the innermost dynamically
  enclosing `CATCH` whose tag is **`EQUAL`-equivalent** to the thrown tag
  — the recursive `PartialEq` relation of Part IV, so a list tag `'(a b)`
  matches a freshly built `(list 'a 'b)` and a string tag matches an
  equal string — yielding `value`. Non-matching `CATCH` frames re-raise
  the throw outward.
- **`(block name body...)`** with an **unevaluated** symbol `name`;
  **`(return-from name [value])`** (value defaults to `NIL`) unwinds to
  the innermost dynamically enclosing `BLOCK` with the same name —
  dynamic, not lexical: a function called from inside the block may
  `RETURN-FROM` it. Body forms are not tail positions.
- **`(prog (vars...) item...)`** binds each var to `NIL`, then executes
  the items in order, treating a bare symbol item as a label. `(go
  label)` jumps to a label in the innermost dynamically enclosing
  `PROG` (an unknown label is an error at the `PROG`); `(return value)`
  exits the innermost `PROG` with `value`; falling off the end yields
  `NIL`. Items are not tail positions.

**`(unwind-protect body-form cleanup...)` is a kernel special form**:
`body-form` (exactly one form, non-tail) is evaluated; then **every
cleanup form is evaluated unconditionally** — after a normal return, an
error, a fuel exhaustion, or any non-local exit passing through — and the
body's outcome (value or propagating error/exit) is then delivered. **An
error raised by a cleanup form is discarded**, and does not replace the
body's outcome or stop the remaining cleanup forms. A cleanup form's
value is never returned.

**`WHILE` and `FOR` are kernel special forms in the reference**: `(while
test body...)` re-evaluates `test` before each pass and returns `NIL`;
`(for (var start end [step]) body...)` evaluates `start`, `end`, and
`step` once (fixnums; a zero step is an error), iterates `var` from
`start` to `end` **inclusive** in one reused frame, and returns `NIL`.
Both may be derived from `COND`/`LET`/tail calls on a host (Part XII,
axis 3) provided the observable behavior — including the single reused
`FOR` frame, which every closure created in the body shares — matches.

### Observational equivalence

Two programs are **equivalent** when no program can tell their runs apart.
Both must complete the same way (a value, a signalled condition, or a
non-local exit in flight) or both not complete, and they must agree on:

1. the values returned, up to `EQUAL` (Part IV);
2. the `EQ` relation among the values returned or stored, and among
   everything reachable from them. Pointer equality is specified (decision
   of 2026-12-13);
3. the sequence of effects: text written, and every capability-gated effect
   (Part IX);
4. whether a condition is signalled, and its class. The message is not part
   of the portable surface (Part I);
5. every assignment the rest of the program can read: globals, dynamic
   cells, and the contents of any reachable environment, table, array or
   record;
6. the condition flags, `OVERFLOW` included (decision of 2026-12-17). An
   integer operation that can overflow therefore writes global state, even
   when its result is unused.

Not observable: time, the tier that ran the code (tree-walker, compiled
closure, native), where an allocation was placed and in what order, and
storage nothing can reach.

Fuel is not settled. Part X describes what the reference does today;
[`docs/fuel.md`](docs/fuel.md) is the adopted replacement (#809), not yet
implemented. Until it is, this relation says nothing about how much fuel a
program spends.

`lean/Lamedh/Observe.lean` states a relation for Core (`OutcomeEq`,
`ProgEquiv`). It is stricter than this one in two places: it compares
condition messages, and it observes the sharing of immutable strings. Core
has no capability-gated effect, so the only effect there is written text.

Reflection (`see-source`, environments) observes the program as written, not
a compiled or optimized form of it.

**What this requires of an optimizer and of every tier:**

- Allocation is an effect that may be deleted, but never merged with another
  allocation or duplicated.
- A quoted literal is one object, in every tier.
- A copy of a world (`fork_world`) keeps the `EQ` relation among the objects
  inside it.

### Erasure

**The result of a program does not depend on whether any part of it was
type-checked, optimized, cached or compiled.** "Result" means everything
listed under [Observational equivalence](#observational-equivalence).

The reference does not yet meet this everywhere:

- The typed tier can convert an integer argument to a float (#790).
- On `wasm32` the recursion depth limit still differs between tiers (500
  interpreted / 200 compiled, the host owning the stack); on native targets
  the tiers share one limit (#820).

## Part VII — Special forms reference

The reference attaches a special-form tag to exactly these symbol names
(`SymbolTable::intern`, `src/environment.rs`); every one of them is
dispatched by identity in operator position as Part VI describes:

- **Core evaluation**: `QUOTE`, `QUASIQUOTE`, `IF`, `COND`, `AND`, `OR`,
  `PROGN`, `LET`, `LET*`, `SETQ`, `LAMBDA`, `FUNCTION`, `LABEL`.
- **Definition**: `DEF` (`(def name value [docstring])`, binds in the
  current frame), `DEFINE` (Lisp 1.5 `((name value)...)` list form),
  `DEFDYNAMIC`/`DEFVAR`, `DEFEXPR`, `DEFMACRO`, `MACRO`, `FEXPR`, `VAU`/`$VAU`.
- **Control**: `CATCH`, `THROW`, `BLOCK`, `RETURN-FROM`, `PROG`, `RETURN`,
  `GO`, `WHILE`, `FOR`, `UNWIND-PROTECT`, `HANDLER-CASE`.
- **Fencing**: `WITH-FUEL`, `WITH-CAPABILITIES` (Parts IX–X).
- **Typed subset** (reference-specific, not required for the `lib/*.lisp`
  kernel surface and not further specified here): `DEFUN-TYPED`,
  `DEFUN*`, `DEFSTRUCT-TYPED`, `DECLARE-TYPED`, `JIT-OPTIMIZE`,
  `CHECK-TYPE`.

The forms given exact semantics in Parts VI, VIII, IX and X are the ones
a host must reproduce exactly, whether it implements each as a true
kernel primitive or derives it from a smaller set — Part XII, axis 3,
names which are eligible for derivation. Every other named construct the
corpus uses — `DEFUN` (a macro in `lib/00-core.lisp`), `WHEN`, `UNLESS`,
`DOLIST`, `DOTIMES` (`lib/12-control.lisp`), `IGNORE-ERRORS`,
`RESTART-CASE`, `HANDLER-BIND` (`lib/16-conditions.lisp`), `DEFVAU`, the
CL-compat layer — is library code built from this list plus the
primitives of Parts II–VI; a host that gets this list right and loads
`lib/*.lisp` unmodified gets those forms for free.

## Part VIII — The condition system

**A condition is a two-field condition value or a record.**
`(make-error message [data])` builds a first-class condition
value: `message` is a string (any other value is converted with the Part
III printer, so `(make-error 'sym)` has message `"SYM"`); `data` is any
single value, `Nil` if omitted; further arguments are ignored. `(error-p
v)`, `(error-message c)`, `(error-data c)` inspect it. A program defines a
condition type of its own with `DEFRECORD` and signals an instance. There is
no class hierarchy: a group of condition types is a protocol.

**Signalling.** `(error)` signals a condition with message `"Error"` and
`Nil` data; `(error c)` where `c` is a condition value re-signals it
unchanged; `(error r)` where `r` is a record signals the record itself, for
which `ERROR-P` is `Nil`, `ERROR-MESSAGE` is its printed form and
`ERROR-DATA` is `r`; `(error message [data] ...)` signals `(make-error message
data)` (only the first extra argument is data). A native failure inside a
primitive or special form (unbound variable, wrong argument count, type
error, division by zero, index out of range, recursion bound, fuel
exhaustion, capability denial, ...) is raised as a *native error* carrying
only a message; the moment a handler observes it, it is converted to a
condition value with that message and `Nil` data, so **handlers see one
uniform two-field value** regardless of origin.

**Classes.** A two-field condition value may have a class, which
`(error-class c)` gives as a symbol. It is `Nil` for a condition without one
and for a signalled record, and an error for any other value.

| Class | An error about |
|---|---|
| `TYPE-ERROR` | a value of the wrong type, or a call of something that is not a function |
| `ARITY-ERROR` | the number of arguments |
| `UNBOUND-VARIABLE` | a name without a value or function |
| `RANGE-ERROR` | an index, size, count or character code outside its range |
| `ARITHMETIC-ERROR` | division by zero, an exponent whose result does not fit |
| `CAPABILITY-DENIED` | an operation the program has no capability for |
| `RESOURCE-EXHAUSTED` | the recursion bound, or a `WITH-FUEL` budget, seen from outside its fence |
| `USER-ERROR` | `(error message ...)` and `make-error` |

A primitive's error may have no class. The class is no part of the condition's
message, data or printed form, and equality ignores it.

**`HANDLER-CASE` selects a clause.**
`(handler-case expr (head (var) handler-body...) ...)` takes the protected
form and one or more clauses. If `expr` returns normally its value is
returned. If a condition or native error is raised anywhere in `expr`'s
dynamic extent, the clauses are tried in order, and the first whose `head`
matches the condition is chosen:

- `ERROR`, `CONDITION` or `T` matches every condition;
- the name of a class matches a condition of that class;
- the name of a record type matches a record of that brand;
- the name of a protocol matches a condition whose type implements it;
- any other head matches nothing.

The first rule wins over a record type or protocol of the same name. When a
clause is chosen, control unwinds to the `HANDLER-CASE`, a fresh child
environment binds `var` (the first symbol of the clause's second element, if
present) to the condition value, and the handler body forms are evaluated in
order (non-tail), the last value being the result. An error in the handler
body is not caught by the other clauses. When no clause matches, the condition
propagates unchanged, as if the `HANDLER-CASE` were not there. The protocol
rule needs the library that defines protocols; without it such a head matches
nothing. `lib/16-conditions.lisp`'s `RESTART-CASE`/`HANDLER-BIND`/
`INVOKE-RESTART` layer is built on `HANDLER-CASE`, `CATCH`/`THROW`, dynamic
variables, and `ERRORSET`; it does not select by type.

**`ERRORSET` is a kernel primitive (a builtin function, not a special
form).** `(errorset form [ignored])` evaluates the *value* `form` (so
callers quote it: `(errorset '(car 5))`) in the current environment and
returns a one-element list `(value)` on success, or `NIL` if a condition
or native error was raised — the wrapper list makes a successful `NIL`
distinguishable from failure. `IGNORE-ERRORS` is a library macro over it.

**Non-local exits are not conditions and are invisible to both
`HANDLER-CASE` and `ERRORSET`.** A `THROW`, `RETURN-FROM`, `RETURN`, or
`GO` passing through a `HANDLER-CASE` or `ERRORSET` is not intercepted;
if no matching `CATCH`/`BLOCK`/`PROG` exists on the dynamic chain it
propagates to the top level and terminates the unit of execution
(`(handler-case (throw 'foo 1) (error (e) 'caught))` is not caught). A
portable program must ensure every target is reachable, because there is
no safety net. `UNWIND-PROTECT` cleanups do run as such an exit passes.

**The exact message text a native error produces is not part of the
portable surface**, even though the reference's condition value carries
one: messages vary in capitalization and detail from one primitive to the
next, and at least one (calling a non-callable value: `"Not a function:
Number(5)"`) embeds a Rust debug rendering rather than a Lamedh-printed
value. A conformant host must signal *a* condition — of the same
two-field form — for the same class of native failure (unbound variable,
calling a non-callable value, wrong number of arguments, non-numeric
argument to a numeric operator, division by zero, index out of range,
typed-array type mismatch, recursion bound exceeded, fuel exhausted,
capability denied), but is not required to reproduce the wording, and a
program that pattern-matches exact text relies on something this
specification does not guarantee.

## Part IX — Capability-gated I/O

Read, write, and syscall-adjacent operations (filesystem, shell, process
and environment access, networking, stdin) sit behind a capability system
a host enforces **at the primitive call site** — not merely as
bookkeeping.

**Names and enforcement.** The reference's capability names are exactly:
`READ-FS`, `CREATE-FS`, `TEMP-FS`, `SHELL`, `IO`, `NET-DNS`,
`NET-CONNECT`, `NET-LISTEN`, `OS-ENV`, `OS-ENV-WRITE`, `OS-PROCESS`,
`OS-SIGNAL`. Each has a gate function of one uniform form
(`require_read_fs` and siblings, `src/evaluator/builtins_core.rs`) that a
gated primitive calls before acting; a name is compared exactly after
uppercasing. Resource-acquiring network and process primitives call their
gate (`net-resolve` → `NET-DNS`; `tcp-connect*`, `udp-connect`,
`udp-send-to` → `NET-CONNECT`; `tcp-listen*`, `udp-bind` → `NET-LISTEN`;
environment reads → `OS-ENV`, writes → `OS-ENV-WRITE`; spawning →
`OS-PROCESS`; signalling → `OS-SIGNAL`), while operations on an
already-acquired handle (accept, read, write, close) are not re-gated —
acquisition is the gate. This document specifies the *form* of the
primitive — consult a named capability set before acting — and the
reference's names are the recommended default; adopting them verbatim is
not itself the conformance requirement, *enforcing something* at the call
site is. A host whose capability names are inert labels queried by no
primitive does not conform, regardless of what `lib/22-guard.lisp` layers
on top.

**A gated operation attempted without permission signals an ordinary,
`HANDLER-CASE`-catchable condition of the same two-field form as any other
native error (Part VIII)** — not a panic, a process abort, or a silent
no-op. The reference's gates distinguish in the message, as a convenience
and not a requirement, between "never granted" and "granted but attenuated
by an enclosing fence".

**The grant has two layers, and a conformant host must reproduce both:**
- A **standing grant**, made by host embedding code (`enable_feature`) or
  the CLI's `--capability` flag against an environment, persisting for the
  environment's lifetime. **There is no Lisp-callable way to add to it**:
  the only Lisp-facing primitives are queries — `(feature-enabled-p name)`
  (symbol or string; `T` when the name is granted *and* not masked by the
  current fence) and `(capability-mask-allows-p name)`. The grant lives in
  state shared by an environment and every lexical child of it, including
  `(make-environment parent)`, `LET` frames, and closures — none of which
  can narrow or widen it privately. `(make-environment)` with no
  arguments has an **empty** grant. A forked world (the reference's
  `fork_world`) receives an independent **copy** of the grant at fork
  time; later changes to either world do not affect the other.
- A **dynamic-extent attenuation mask**, per thread, installed only by
  `WITH-CAPABILITIES`, which can only narrow. An operation proceeds only
  when the standing grant permits it *and* the mask (if any) permits it.

**`(with-capabilities list-form body...)` is a special form.**
`list-form` is **evaluated** and must yield a proper list of symbols
(strings, non-symbols, or a dotted list are errors) — so the idiom is
`(with-capabilities '(READ-FS) ...)`; a bare `(with-capabilities (READ-FS)
...)` evaluates `(READ-FS)` as a call. The new mask is the requested names
when no mask is active, otherwise the **intersection** with the enclosing
mask: `(with-capabilities '(READ-FS) (with-capabilities '(SHELL) ...))`
leaves nothing allowed, no matter what the inner fence asks for. Body
forms are evaluated in order (non-tail), stopping at the first error;
the value is the last form's or `NIL` for an empty body. On exit by any
path — completion, error, non-local exit — the previous mask is restored
exactly. There is nothing to debit: a mask has no "amount spent". The mask
follows the *call*, not the lexical fence: helpers called from inside the
fence, and code `EVAL`ed inside it, are masked; a closure created inside
the fence but called outside runs with the caller's authority. There is
deliberately no primitive that installs a wider mask.

## Part X — Step-budget fencing (fuel)

This Part describes what the hosts do today. The adopted replacement (#809)
is specified in [`docs/fuel.md`](docs/fuel.md) and is not implemented.

A sandboxed host needs a second axis of defense beyond capabilities: a
ceiling on *how much computation* untrusted code can do even when it
touches no I/O — an infinite loop in pure arithmetic is still a denial of
service. Lamedh calls this budget **fuel**, and it is a kernel mechanism,
not a library convenience, because a library-level counter is defeated by
code that never calls it.

**One per-thread step counter, decremented once per evaluation step,
checked before the step runs** (`charge_kernel_fuel`,
`src/evaluator/core.rs`, called at the top of every trampoline
iteration). "One step" is one iteration of the evaluator's dispatch loop:
every `eval` entry (each non-tail sub-evaluation — a test, an argument, a
`LET` init) and every tail step (an `IF` branch taken, a `PROGN` last
form, a tail call) each cost exactly one unit, in both the tree-walking
path and any compiled path a host has. A tail-recursive loop that never
grows the stack is therefore still metered. The counter has two states:
*unarmed* (no limit; the default) and *armed with `n` remaining*. When
armed and `n > 0`, a step decrements it; when armed and `n == 0`, the
step **does not run**: the counter is set back to *unarmed* and a native
error ("fuel exhausted") is raised. A host that meters only its slow path
and lets compiled code run unmetered has not implemented this section;
the reference refuses to JIT-compile while a budget is armed for exactly
this reason.

**Expanding a macro costs the steps of its body, where the expansion happens
(Part VI, #814).** A call that runs costs the steps of its expansion only. A
call that expands again after a redefinition or an error pays for that once.

**Exhaustion does not disarm the counter, and is not an ordinary
`HANDLER-CASE`-catchable condition (resolved by issue #457).** Earlier
behavior — documented here until the fix landed — disarmed the counter
(unlimited) the instant it signalled, as an ordinary catchable condition,
specifically so cleanup code could run without being re-killed on its own
first step. That was a genuine sandboxing hole: **guest code that caught
the exhaustion condition with a `HANDLER-CASE` positioned inside the very
fence that exhausted ran unmetered, indefinitely, from that point until the
fence exited** — a handler that loops and never returns ran forever with
no budget at all, not merely "until the fence's cleanup finishes."

The reference now signals exhaustion as a distinct, **not**
`HANDLER-CASE`-catchable control-flow condition, riding the same
propagation path as `RETURN`/`GO`/`THROW`/`RETURN-FROM` (Part VIII) —
ordinary guest `HANDLER-CASE` clauses do not intercept it, so code
positioned inside the exhausted fence cannot catch its own exhaustion and
loop past it. In place of an unconditional disarm, a small, fixed,
non-renewable **grace allowance** is granted the instant the counter first
hits zero, charged against the enclosing fence's already-known remaining
budget (never free), so `UNWIND-PROTECT` cleanup forms and the owning
`WITH-FUEL` frame's own bookkeeping can still take metered steps on the way
back out. Only the owning `WITH-FUEL` fence — the one whose armed budget
hit zero — converts the signal back into an ordinary catchable condition,
and only for code **outside** that fence; once the grace allowance is
itself spent, further steps keep re-signalling with no further grant.

**This is now a MUST-match rule, not host latitude**: a conformant host
must not let guest code positioned inside the exhausted fence intercept and
loop past its own exhaustion signal, unconditionally or indefinitely. A
host is free to choose its own grace-allowance size, or a different
mechanism entirely, as long as (a) ordinary `HANDLER-CASE` inside the fence
cannot catch the raw exhaustion signal, and (b) any post-exhaustion
allowance is bounded and charged against the enclosing budget, not
unlimited.

**`(with-fuel budget-form body...)` is a special form, and nested fences
attenuate**, following the exact algorithm of `SpecialForm::WithFuel`
(`src/evaluator/special_forms.rs`):
1. Evaluate `budget-form` (this evaluation is charged to the *enclosing*
   budget, if any). The value must be a non-negative fixnum; a negative
   number, a float, or a non-number is an error, and a missing budget is
   an error.
2. Let `prev` be the enclosing remaining budget (or *unarmed*). Arm the
   counter with `armed = min(budget, prev)` if `prev` is a number, else
   `budget`. **A nested fence can never grant itself more than its
   enclosing fence has left**, whatever number it asks for: `(with-fuel
   100 (with-fuel 100000 (kernel-fuel-remaining)))` reports about `96`.
   Increment the fence-depth counter.
3. Evaluate the body forms in order (non-tail), stopping at the first
   error or non-local exit. An empty body yields `NIL`. `(with-fuel 0
   form)` exhausts on the first step.
4. On exit **by any path**, decrement the fence depth; let `now` be the
   counter's remaining value, or `0` if exhaustion disarmed it; compute
   `spent = armed - now` (saturating); and restore the counter to `prev -
   spent` (saturating) if `prev` was a number, or to *unarmed* if it was
   unarmed. Fuel spent inside a nested fence is therefore never free from
   the outer fence's point of view, and this debit happens on every exit
   path, the same guarantee dynamic-variable restore has in Part VI.
5. Deliver the body's value or propagate its error/exit.

The fuel counter and the capability mask are **per-thread state, not
per-environment state**: they follow the running computation, not the
environment a closure was defined in.

**Fuel is queryable and settable from Lisp, and the setter is gated by
fence position, not by Part IX's named capabilities.**
`(kernel-fuel-remaining)` returns the remaining count, or `NIL` when
unarmed. `(kernel-fuel-set! n-or-nil)` arms the counter with `n` (a
non-negative fixnum) or disarms it with `NIL`, and returns the previous
state (a count or `NIL`). **Outside any fence** it is unrestricted — this
is how a host driver arms the first budget. **Inside a fence with an
armed counter**, a request to set a value greater than the current
remaining count, or to disarm, is an **error** (not a silent no-op, not a
clamped success); lowering is permitted. This asymmetry makes "widen your
own sandbox" impossible while leaving the host's driver free to set one
up.

**Fuel is orthogonal to capabilities and to Part VI's recursion bound; a
host must implement all three.** A program can exhaust the recursion bound
with abundant fuel (deep non-tail recursion that is short in steps), and
exhaust fuel while never approaching the recursion bound (a shallow
unbounded loop). Capabilities gate *what* untrusted code can touch; the
recursion bound gates *how deep* it can nest; fuel gates *how much total
work* it can do. A host with the first two but not fuel cannot safely run
untrusted Lamedh code at all.

## Part XI — The kernel primitive inventory

A host must provide, as either a true native primitive or something that
produces identical observable behavior when derived from a smaller native
set (Part XII says which forms have that latitude):

- **Representation**: `CONS`/`CAR`/`CDR` with the identity and equality
  rules of Part IV, including `(car nil)` = `(cdr nil)` = `NIL`; interned
  symbols with the reader's interning and case rules, `INTERN` (which
  uppercases), `GENSYM` (fresh uninterned symbols, never `EQ` to anything
  else), and symbol property lists (`GETP`/`PUTP`); the numeric types and
  operations of Part V; strings and characters per Parts II–IV; hash
  tables, arrays, typed arrays, and environments as primitive mutable
  structures with the exact contracts Part IV states
  (`lib/15-sets-hash.lisp`, `lib/17-arrays.lisp` use them natively); a
  global-binding primitive (`SET`, `DEF`, `DEFINE`) — `lib/00-core.lisp`
  and the module system are unwritable without property lists and global
  definition. Cons cells are immutable — no destructive mutation primitive
  exists or may exist; see Part XII, axis 2.
- **Control**: the special forms and evaluation-order guarantees of Parts
  VI–VII, including the exact tail-call position list, the three
  non-local-exit mechanisms, `UNWIND-PROTECT`, one dynamic-binding
  mechanism, and one error-signalling mechanism producing the two-field
  condition value of Part VIII together with `HANDLER-CASE` and
  `ERRORSET`.
- **Reflection**: `VAU` (or an equivalent operative hook) per Part VI,
  sufficient to define `DEFMACRO` in terms of it; `EVAL` taking a form and
  an optional environment; `THE-ENVIRONMENT` and `MAKE-ENVIRONMENT`;
  `READ-FROM-STRING` and the printer as `PRIN1-TO-STRING`/
  `PRINC-TO-STRING`. This is required for a portable form of the HM type
  checker (#451), the rulebook optimizer (`lib/11-optimizer-vau.lisp`,
  `lib/24-rules.lisp`), and typed protocols (`lib/29-protocols.lisp`) to
  run unmodified on every host. Static typing is not an optional flourish
  this document can leave for later: #451's argument is that the HM
  checker has no host dependency once this hook exists, and a shared type
  checker is exactly how a Lamedh program large enough that a human can no
  longer hold its whole call graph in mind stays maintainable across every
  host this specification exists to keep in agreement. A host that
  implements every other primitive in this document but cannot run the
  portable checker has not delivered a platform serious programs can be
  written against.
- **Identity/value hashing**: `(hash-code v)` takes exactly one value of
  any type and returns a fixnum such that `(equal a b)` implies
  `(hash-code a)` = `(hash-code b)` — the one property a hash function must
  have to back a hash table. It is required precisely because Part IV's
  equality contract is identity-based for hash tables, arrays, typed
  arrays, environments, closures, macros, fexprs, `vau` operatives, and
  every opaque host handle (ports, network handles, process handles): with
  no primitive exposing that identity as an inspectable value, portable
  Lisp-layer code (e.g. a hash table implemented over `array`/
  `typed-array`, issue #458) has no sound choice for these types but to
  fold every value into one hash bucket, which is correct but degenerate.
  `hash-code` need not be injective — two unequal values may legitimately
  share a code (an ordinary hash collision, or a freed identity-typed
  allocation whose address a later, unrelated allocation reuses) — only the
  one implication above is required. It is **not** guaranteed stable
  across process runs, host versions, or a `fork_world` boundary (a
  forked world's copied objects are new allocations with new codes), and a
  moving/compacting-GC host is not required to derive it from a raw
  address at all — see Part XII, axis 7. The Rust reference
  (`BuiltinFunc::HashCode`, `src/evaluator/apply.rs`) is a thin wrapper
  over the existing `Hash for LispVal` impl (`src/lib.rs`) that already
  backs the native `HashTable`'s `HashMap<LispVal, LispVal>` and is
  therefore already required to agree with `PartialEq for LispVal` (the
  relation `EQUAL` and hash-table keys use): value hash for
  fixnum/float/char/string, structural recursion for cons cells, and the
  underlying `Shared`/`Rc` allocation's pointer for every identity-compared
  type, including closures/macros/fexprs/`vau` (hashed via their captured
  environment's pointer, consistent with those types' `PartialEq`, which
  requires the same captured environment). Records, error payloads and
  wrapped operatives hash structurally over their fields; that walk runs on
  an explicit worklist, so hashing a value of any nesting depth costs no
  native stack and can never overflow it (#820).
- **Capability-gated I/O**: Part IX.
- **Step-budget fencing (fuel)**: Part X — a native step counter charged
  on every evaluation step, the `WITH-FUEL` fence with attenuation-only
  nesting, `KERNEL-FUEL-REMAINING`, and a `KERNEL-FUEL-SET!` that is
  unrestricted outside any fence and strictly narrow-only inside one.
- **Reader/printer**: Parts II–III, with the extension/minimal split Part
  II states.
- **The exact set of builtin names `lib/*.lisp` uses**, spelled and
  cased exactly as the corpus uses them. This is *not* a free-to-vary
  convenience: a stdlib file that calls `(CONS ...)` will not load on a
  host that only provides the same operation under a different name.
  [`docs/kernel-inventory.tsv`](docs/kernel-inventory.tsv) is that set, each
  name with the lowest layer that uses it; a test computes it from the sources
  (#608). A host provides the `prelude` names, and the `standard` names for the
  standard library. The `optional` names are needed only for the optional
  library. `spawn-thread` and `channel-recv` are `optional`, although `lib/22-guard.lisp`
  calls them for `spawn`. A host cannot claim conformance against a subset of
  the first two chosen for its own convenience. A name may be native or
  defined in Lamedh: the Skin (`skin/`) defines most of them over Core, and a
  host may reuse it.

## Part XII — Declared axes of host variation

This is the complete list of places a conformant host may produce
results observably different from those stated here, and exactly what
latitude each axis grants. Nothing outside this list is a free variable —
if a rule in Parts II–XI doesn't appear here, it is not optional.

1. **Integer precision is not an axis** (it was one before 0.6.0, #821).
   Integers have the widths of Part V on every host, overflow wraps, and the
   `OVERFLOW` flag is observable. No host may return an exact result beyond
   the width instead. For programs written while hosts could choose, the
   global constant `+NUMERIC-PRECISION-MODEL+` is bound to the symbol
   `WRAPAROUND-64`, and `+HOST-TRAITS+`, an alist of `(AXIS-NAME .
   CHOSEN-VALUE)` pairs, starts with `(NUMERIC-PRECISION-MODEL .
   WRAPAROUND-64)` (#463). `+HOST-TRAITS+` is where a later axis that needs an
   introspectable choice adds its entry.
2. **Destructive cons mutation is not an axis: cons cells must be
   immutable on every host.** No primitive or library function may change
   the car or cdr of an existing cons cell. This is required, not
   incidental: the reference shares cons children structurally between
   parser output, closure bodies, quasiquote templates, and macro inputs,
   so in-place mutation would silently alter every value sharing the
   sub-structure; and it is what makes circular lists impossible, which
   Part III's printer (no cycle detection) and Part IV's equality rules
   (defined only for finite structure) rely on. The names that promise
   such mutation, `RPLACA`, `RPLACD`, `NCONC`, `NREVERSE` and `ATTRIB`, are
   therefore not part of the language (#817): a host leaves them unbound,
   and does not bind them to a non-destructive operation or, on a host
   language whose native `RPLACA` mutates (CL, for the SBCL port), expose
   that one. A program may define the names itself.
3. **Whether `BLOCK`/`RETURN-FROM`, `PROG`/`GO`/`RETURN`, `AND`, `OR`,
   `WHILE`, `FOR`, `UNWIND-PROTECT`, `HANDLER-CASE`, and
   `DEFMACRO`/`DEFEXPR` are true native primitives or are derived** from
   `CATCH`/`THROW`, `COND`/`LET`/tail calls, dynamic variables, and
   `VAU`+`EVAL` respectively. The reference makes all of these native, for
   performance; Parts VI–VIII specify their observable behavior precisely
   enough that a from-scratch host may instead build any of them as
   library code on top of the smaller primitive set in Part XI, and the
   result conforms as long as the observable behavior — including which
   positions are and are not tail positions, and the invisibility of
   non-local exits to `HANDLER-CASE` — matches.
4. **`MOD`'s overflow edge case** (Part V): a host may either reproduce
   the reference's silent `0` on `(mod i64::MIN -1)` without setting
   `OVERFLOW`, or set the same flag `/` and `REMAINDER` set for that
   input. Both conform; the latter is a correctness improvement, since no
   corpus code depends on the former.
5. **Native surface beyond this document.** A host may implement more
   than Part XI requires natively, for performance or because its host
   language already supplies it (the Rust reference's JIT and
   performance-sensitive paths are themselves full of this) — as long as
   the extra native surface is not required by `lib/*.lisp` and does not
   change the observable behavior of anything that is.
6. **The empty line comment** (Part II): the reference rejects a `;`
   immediately followed by a line break or end of input as a parse error.
   A host may instead treat it as an empty comment. Because no text that
   loads on the reference contains one, this leniency cannot change the
   meaning of any conforming program; it only accepts text the reference
   rejects.
7. **How `hash-code` derives its result for identity-compared types.** The
   only required property is Part XI's: `(equal a b)` implies
   `(hash-code a)` = `(hash-code b)`. The reference derives it from each
   allocation's pointer address (`Shared`/`Rc::as_ptr`), stable for the
   object's lifetime but reused once the object is freed and its memory is
   handed to a later, unrelated allocation, and not reproducible across
   process runs or `fork_world`'s copied worlds. A host with a moving or
   compacting collector, where an object's address can change during its
   lifetime, must not use a raw address; it may instead stamp a
   lazily-assigned per-object counter into the object on first `hash-code`
   call (stable for the object's lifetime by construction, regardless of
   later moves) or any other means consistent with its own `EQ`/`EQUAL`.
   Whichever scheme a host picks, `hash-code` values for otherwise-`EQUAL`
   compound values built from atoms (numbers, characters, strings, cons
   structure) must still agree with every other host, since those types
   are covered by Part IV's MUST-match value-equality rules, not this
   axis; only the derivation for identity-compared types varies.

## Part XIII — Status and open work

This document is a specification, not an audit report: it states required
and permitted behavior, and deliberately does not carry a running account
of which host currently falls short of which rule. Per-host conformance
gaps are tracked as ordinary issues against the host in question —
currently #455 (the SBCL port) and #456 (`lamedh-asm`) — and closed there
as the host's own work, not maintained as prose here that would drift the
moment either issue's status changes. A rule in Parts II–XII that a host
doesn't yet meet is that host's issue tracker's business; this document
only needs to be right about what the rule *is*.

What remains open in the specification itself, tracked explicitly rather
than smoothed over:

- ~~Enumerate the exact builtin-name table `lib/*.lisp` calls~~ (#608):
  **done**, in [`docs/kernel-inventory.tsv`](docs/kernel-inventory.tsv).
- **Model threads and channels in Lean** (#1112). They are optional, and until
  then `spawn` fails on Lean Lamedh.
- **Audit every network and process primitive against its gate.** Part
  IX records the reference's rule — resource acquisition is gated, use of
  an acquired handle is not — from the gate functions and the acquiring
  primitives that call them; a per-primitive check that no acquiring
  operation in `src/evaluator/builtins_net.rs` and `builtins_os.rs` skips
  its gate is the remaining consistency item.
- **Get the portable HM type checker (#451) actually running**,
  unmodified, on every host that has the Part XI `EVAL` hook —
  prioritized above the other items in this list, per Part XI's own
  statement of why.
- **Scope a `tests/kernel-conformance/` corpus**, per #452's own risk
  list, so this document does not decay the moment one host's convenience
  wins out over the line drawn here, and so conformance against this
  specification is something a script can check rather than something
  only an audit essay can argue for. The concrete examples given inline in
  Parts II–X (reader consequences, arithmetic results, fence arithmetic)
  are the natural seed of that corpus.
- **Prove the kernel primitive set is actually sufficient for serious
  library code, not merely for what already happens to be native**
  (issue #458): implement a well-typed, high-speed hash table from
  scratch in Lamedh — over `typed-array` buckets and a hash function
  written in Lamedh, type-checked via the portable HM checker (#451) or
  `lib/29-protocols.lisp` — and benchmark it against the native
  `HashTable` builtin Part IV specifies. A language whose fast, typed
  collections are all native, with only a slow or untyped escape hatch
  available for anything else, has not delivered on Part XI's reflection
  requirements no matter how precisely their observable behavior is
  pinned down here.
- ~~Fix the kernel-fuel catch-and-reloop bypass~~ (issue #457) — **done**:
  exhaustion now signals a distinct, not-`HANDLER-CASE`-catchable
  control-flow condition (Part VIII-shaped), paired with a small fixed
  non-renewable grace allowance charged against the enclosing fence's
  budget instead of an unconditional disarm. Part X now states this as a
  MUST-match rule.
- ~~Add reader-level feature-conditional dispatch~~ (issue #459): **done in
  the reference and Lean Lamedh.** Their readers accept `#+feature form` and
  `#-feature form`, with `and`, `or` and `not`. SBCL's and `lamedh-asm`'s do
  not, so no
  shared `lib/*.lisp` file may use them. What the features are is stated in
  Part I, [Host features](#host-features) (issue #1049).
- ~~Cache macro expansion per call site~~ (issue #460) — **replaced** by
  expansion at definition time (#814, Part VI).
- **Fix two binder-identity gaps `VAU` and `APPLY` leave open** (issues
  #461, #462): `VAU` construction and application do not guard dynamic-
  variable parameters the way macros and fexprs do (#461), and `VAU`
  construction plus `APPLY`-on-fexpr/`VAU` do not use the canonical
  binder id that #285/#287 established for gensym'd or foreign-table
  parameter names (#462) — a regression of that fix's coverage, not a
  new class of bug. Both are reference-implementation defects to fix,
  not host latitude Part XII grants.
