# Divergences from Common Lisp

One page for readers (human or LLM) arriving with Common Lisp reflexes.
Lamedh descends from **Lisp 1.5**, not CL — most CL muscle memory works, but
the exceptions below bite silently. Every claim here is verified against the
interpreter; when in doubt, probe (`lamedh -s '<expr>'`).

## The five that bite first

1. **Lamedh is a Lisp-1.** One namespace for functions and values.
   `(let ((f (lambda (y) (* y 2)))) (f 21))` → `42` — no `funcall` needed
   (though `funcall`, `apply`, and `#'` all exist and work, so CL-shaped
   code runs unchanged).

2. **Integers are 64-bit and wrap.** No bignums, no rationals, no complex
   numbers (and no `most-positive-fixnum` constant). Adding 1 to
   `9223372036854775807` wraps to the most negative value and sets the
   `OVERFLOW` flag (the REPL warns on the transition).
   `(/ 7 2)` → `3` — integer division truncates; write `(/ 7.0 2)` → `3.5`
   for a float. Mixed int/float arithmetic contaminates to float, like CL.
   There is no `float`/`coerce`; multiply by `1.0` or divide to convert.

3. **Character literals are `'a'`; `#\a` is accepted too.** The canonical
   spelling is C-style, single quotes, with `\n \t \\ \'` escapes, and
   chars always *print* that way. CL's `#\a`, `#\(` and named `#\Space`,
   `#\Newline`, `#\Tab`, ... read as the same value (`(eq #\a 'a')`).
   A char is a byte (0–255), so multibyte characters must be strings.
   Note the reader subtlety: `'a'` is the char, `'a` is the quoted
   symbol. `string->list` yields one-character *strings*, not chars.

4. **Cons cells are immutable.** `rplaca`, `rplacd`, `nconc` and `nreverse`
   do not exist; calling one is an unbound-variable error that names the
   replacement (`cons`, `append`, `reverse`). `sort` returns a new list and
   leaves its argument untouched (CL's is destructive). State lives in hash tables, arrays, and rebinding
   (`setq`/`setf`/`push`/`pop`/`incf` all exist and work as expected).

5. **Container accessors are collection-first.** `(gethash table key)` —
   the reverse of CL's `(gethash key table)`. The 0.3 convention: HOFs are
   function-first like CL (`mapcar`, `filter`, `map`, `reduce`, `sort`);
   container access is collection-first like CL's `aref`/`elt`
   (`gethash`, `ref`, `put!`, `copy`, `sort-by`); searches are needle-first
   like CL (`member`, `assoc`). Only the hash-table names moved.

## Absent — use the replacement

| CL reflex | Status | Use instead |
|---|---|---|
| `loop`, `do` | absent | `dotimes`, `dolist`, `while`, `for`, `mapcar`/`reduce`/`filter` |
| CLOS (`defclass`, `defgeneric`, `defmethod`) | absent | `defrecord` + `defprotocol`/`definstance` (brand dispatch, one dispatch position) |
| `defstruct` | removed in 0.3 | `defrecord` (branded, row-subsumable, checker-native) |
| Packages (`defpackage`, `in-package`) | absent | one global namespace; `defmodule` for grouping |
| Multiple values (`values`, `multiple-value-bind`) | absent | return a list or a record; `destructuring-bind` exists |
| `define-condition`, `signal` | absent | errors are first-class values; raise with `error`, catch with `handler-case`/`handler-bind`/`restart-case` (all present), or Lisp 1.5 `errorset` (takes a **quoted** form) |
| `#(1 2 3)` vector literals | absent | `(make-array n init)` / `(array ...)`; `aref`/`fetch`/`store` work |
| Two-argument `floor`/`truncate` | absent | `(floor x)` is one-argument; `mod`/`rem` exist |

## Same words, different behavior

- **`eql` is `eq`.** Lamedh's `eq` is identity on heap values and compares
  numbers (by type and value) and characters by value (issue #816), so `eql`
  is the same relation; unlike CL, equal strings are not `eql` unless they
  are the same object.
- **`equalp` is present (#816)** but narrower than CL's in one place: it
  ignores ASCII case only when comparing strings and characters (`"É"` and
  `"é"` differ), and it compares arrays (plain or typed, any mix) elementwise,
  hash tables by keys and values, and records by brand and fields. Numbers of
  any types compare with `=`, so `(equalp 1 1.0)` is `T`.
- **`type-of`** returns a symbol (`integer`, `cons`, `character`, a
  record's brand, ...), never a compound type specifier.
- **`parse-integer`** returns `nil` on a miss instead of signalling, takes
  only `:junk-allowed`, and returns no second (index) value.
- **`labels`** is `let` + `setq` over lambdas: the local names are
  ordinary variables in a Lisp-1, so a local name cannot shadow a special
  form such as `go`.

- **`defvar` declares a dynamic variable** (alias of `defdynamic`) and
  earmuffed `let` bindings rebind it dynamically, like CL specials —
  but plain `def` defines a lexical global, and there is no
  `(declare (special …))`.
- **`case`** takes `t`, `otherwise`, *or* `else` as the default clause.
- **`format`** supports `~a ~s ~d ~f ~x ~o ~b ~c ~% ~& ~~ ~{...~} ~^`
  (see `lib/18-format.lisp` and the manual's [format
  section](manual/03-data-structures.md#format) for exact semantics of
  each). Unlike CL, `~f`/`~x`/`~o`/`~b` do not support CL's full mincol/
  padchar parameter grammar (only the digit-count parameter, written in
  CL's own second slot: `~,4f`; the width form `~4f` is a hard error
  rather than a reinterpretation), and `~^` only
  supports its plain no-parameter form. **Any other directive, or any of
  the above written with an unsupported prefix (`~3a`, `~:d`, ...), is a
  hard error naming it** -- unlike CL, and unlike this project's own
  pre-0.3 behavior, which passed unrecognized directives through
  literally; the larger directive set made a silent typo too easy to miss.
  Destinations `nil` (string), `t` (stdout), and a PORTS port (writes
  UTF-8 bytes to it) are supported; anything else is an error, whereas CL
  also accepts a native stream object.
- **`error`** produces a first-class error value that flows through
  `handler-case` — there is no condition class hierarchy; `handler-case`
  takes several clauses tried in order, whose heads are `error`/`condition`/
  `t` (match all), a record type name (brand match), or a protocol name
  (clean instance, as `implements-p` says); any other head never matches and
  the error propagates unchanged. Discriminate on the error's
  message/payload, or signal a record with `(error record)` and catch it by
  brand.
- **`car`/`cdr` of `nil`** return `nil` (CL-compatible; this is where
  Lamedh diverges from Lisp 1.5, which errored) — but `(car 5)` errors.
- **`string<`/`string>`/`string<=`/`string>=` are present and
  case-sensitive**, matching CL. **`string-lessp` is also present but
  is case-sensitive here** (it predates the case-insensitive family and
  keeps its original #147 meaning) — unlike CL, where `string-lessp`
  is the case-*insensitive* member of the family. The genuinely
  case-insensitive comparisons are `string-ci=`, `string-ci<`,
  `string-ci-ne`, etc. (a `-ci` infix, not CL's `string-equal`/
  `string-not-equal`/`string-lessp`/`string-greaterp` names) — see
  `lib/14-strings.lisp`'s header for why. `string/=` cannot be written:
  the reader does not treat `/` as a symbol constituent, so the
  case-sensitive inequality function is spelled `string-ne`.

## CL reflexes that just work

`setf` `push` `pop` `incf` `decf` `subseq` `elt` `assoc` `member` `mapcar`
(including multi-list) `mapcan` `reduce` `remove` `remove-if` `count`
`find-if` `position` `butlast` `last` `apply` with spread args
(`(apply #'+ 1 2 '(3))`), `&rest` `&optional` `&key`, dotted parameter
tails, `let`/`let*`/`flet`/`macrolet`, `catch`/`throw`,
`block`/`return-from`, `unwind-protect`, `prog`/`go`/`return`,
`prog1`/`prog2`, quasiquote, `#'`, `#| block comments |#`, `#x`/`#o`/`#b`
radix literals, uppercase symbol interning, `defmacro`, `gensym`,
`ignore-errors`, `defparameter`, `string-upcase`/`string-downcase`.

## Things CL has no word for

Kernel-style **fexprs and `vau`** (unevaluated-argument operatives), an
**HM-style type checker** over plain `defun` (`see-type`, `check-type`,
`defun*`), a **typed JIT**, **branded row-typed records** (`defrecord`,
`record-ref`, `record-with`), **sum types** (`defvariant`,
`variant-case`, Option/Result), **capability sandboxing** (file, shell,
and IO access are off by default), and **fuel-bounded evaluation**
(`with-fuel`). See the [manual](manual/index.md).
