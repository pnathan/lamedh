# Fuel

Fuel is a budget of computation. The language sets the price of every
operation, and a fence stops the program when its budget cannot pay for the
next one. The model is Ethereum's gas.

> **Status: adopted.** Paul adopted these rules on #809
> (2026-12-25). The Rust host implements F1 to F10 and every
> price below. The SBCL host implements F1 to F9, but it pays for the expansion of
> a macro at each evaluation, not once; `sbcl/README.md` lists what else differs.
> The Lean host implements F1 to F10; `lean/README.md` lists the counts that can
> still differ. The assembly host implements F1 to F10;
> `lamedh-asm/README.md` lists what can still differ.

This is **price list version 1**. A change to any price, or to a rule that
affects a count, is a new version.

## Rules

### F1. Fuel is exact

The same program, input, budget and price-list version give the same result,
the same effects and the same remaining fuel on every host and in every tier.
"Input" includes everything read from outside: time, random numbers, files.

Three things still differ between hosts and are excepted, together with whatever
a program does with them:

- a run that reaches the recursion limit;
- the text of an error that the host raises;
- the results of `jit-optimize`, `compiled-p`, `record-compiled-p`, `see-type`, `why-not-typed`,
  `why-not-sealed`, `disassemble` and `explain-compile`, which describe the host.

Optimization saves time. It never saves fuel: compiled code charges what the
source costs.

### F2. Charge first

An operation is charged before it runs. If the remaining fuel is less than the
charge, the operation does not run, the remaining fuel becomes 0, and the fence
is exhausted. No effect happens without being paid for.

A price that depends on work whose amount is not known in advance, such as how
far `assoc` looks, is charged piece by piece, before each piece. Work whose
amount is known is charged in full before it starts: `mapcar` pays for the whole
list before the first callback.

A call that fails because of its arguments is charged for the part of its price
that those arguments determine.

An operation that brings in data of unknown size, such as `shell` or
`channel-recv`, is charged twice: its fixed price before it runs, and the price
of the data when it arrives. When an argument says how much to read at most,
that much is charged first, and the part that does not arrive is given back
afterwards, all of it if the call fails. If the second charge cannot be paid, the effect
stands, the data is lost and the fence is exhausted.

### F3. Running out does not undo effects

Assignments, output and every other effect completed before exhaustion persist.
There is no rollback.

### F4. Exhaustion cannot be caught inside its fence

`handler-case` and `errorset` inside the exhausted fence do not see it. The
fence turns it into an ordinary error for the code outside.

### F5. Nested fences

Every armed budget is a fence, however it was armed: by `with-fuel`, by
`kernel-fuel-set!`, by the host, or as a child's budget. Only `with-fuel` nests.

`(with-fuel B body...)` evaluates `B` in the enclosing fence. Let `R` be what
the enclosing fence then has left. The nested fence is granted

```text
min(B, R - floor(R / 64))
```

so its caller keeps at least `floor(R / 64)`. That is 0 when `R` is below 64.
With no enclosing fence, the grant is `B`. When the nested fence ends, by any
path, what it spent is subtracted from the enclosing fence. An exhausted fence
has spent its whole grant.

`kernel-fuel-set!` inside a fence can lower the remaining fuel. The fuel given
up counts as spent. Raising or disarming it is an error. The one exception is a
budget that the program armed itself with `kernel-fuel-set!` where nothing else
had armed one: it limits only itself, so it may raise or disarm that budget.

### F6. Cleanup after exhaustion

`unwind-protect` cleanup forms run after exhaustion on an allowance. First the
exhausted grant is subtracted from the enclosing fence, which leaves it `K`
units. The allowance is then

```text
min(256, floor(K / 2))
```

or 256 with no enclosing fence. What cleanup uses is subtracted from `K`, so the
caller keeps at least half of `K` to handle the failure. There is one allowance
per exhausted fence, and it is not renewed. A charge that the allowance cannot
pay spends all of it, and the remaining cleanup forms do not run. During
cleanup, `(kernel-fuel-remaining)` gives what is left of the allowance.

A cleanup form that runs after another end of the body, such as a normal one,
runs on the fence's budget. If the budget runs out there, the fence is exhausted,
whatever the body's outcome was, and the cleanup forms after it run on the
allowance.

### F7. Spawned children

A child's fuel comes from its parent. Inside a fence, `spawn-thread` charges its
price, then takes `min(requested, R - floor(R / 64))` from the parent as the
child's budget; with no `:fuel`, the request counts as unlimited. When the
child's result is first received, by `await`, `spawn-value`, `channel-recv` or
`channel-recv-timeout` on its handle, the unused part returns to the fence that
paid. A receive that times out returns nothing. If the paying fence has already
ended, or the result is never received, the unused part is lost.

A child that a fence paid for also pays for its own cleanup. Of its budget `G`,
`min(256, floor(G / 64))` is held back as its allowance under F6, and it runs on
the rest. If it is not exhausted, the part held back is unused.

The child's budget pays for the entry price of its body (F9), for running it and
for sending the result. Outside every fence, `:fuel` limits the child and
nothing is subtracted.

### F8. Library functions cost what their Lisp costs

Only forms and primitives have prices. A function defined in `lib/` costs what
evaluating its definition costs. A host may run it natively, but must charge the
Lisp cost. The Lisp definition is therefore part of the price list: a change
that alters its cost is a new version.

The definition forms are the exception. `defun`, `defun*`, `defun-typed`,
`defmacro` and `defexpr` cost 2 units each time they are evaluated, the same as
`(def f (lambda ...))`, although some of them are library macros that also call
the compiler. The 2 units replace every charge for expanding them. The entry
price of the written form (F9) is still paid, and so are the macros that the
body calls. The fixed price of `defun` is for the library's own work only. A
`defun` costs what any other macro call costs if the program has redefined a
function that the library's `defun` uses, or binds its name around the call, or
has asked for a type check of each definition with `(hm-check-policy! 'eager)`.
In environments made by `make-environment`, expanding a `defun` costs 1 more for
each such environment on the chain, and so does each evaluation. `defun*`, `defun-typed`,
`declare-typed` and `defstruct-typed` also cost `T` of the form at each
evaluation, because each evaluation checks its types, and a failed check is an
error that the program sees.

### F9. Code is paid for once, when it enters

Before it is evaluated, code costs `T` of its text (see [Size](#size)). This is
charged once for each top-level form, each form given to `eval`,
each value in a quoted `(define (quote ...))`, and each result
of expanding a macro. Running the code afterwards costs only its steps. An atom
costs 0, except a string or a very long symbol.

Whoever causes a macro to be expanded pays for the expander's work, once per
expansion. When expansion happens is set by #814: at the definition that
contains the call, or just before evaluation for a top-level or `eval` form. A
macro call inside a `with-fuel` form that is itself read as code is therefore
expanded, and paid for, outside that fence. To limit the expansion of code that
is not trusted, pass it as data: `(with-fuel n (eval form))`.

### F10. The host's own work is not charged

Type checking and compiling for speed differ between hosts, so they cost
nothing. This includes the checker's hooks on definitions and declarations, even
where a host runs them as Lisp: a declaration costs only the price listed for
it. In exchange, two bounds hold.

- A host must bound its compiler's work by the size paid for under F9, or give up
  and interpret.
- Evaluating a form must not take host time that grows with parts it never
  reaches, such as the later arms of an `or`. It must not compile the body of a
  `lambda` or a macro again either.

Whether code is compiled never changes a count, so `defun-typed` and
`jit-optimize` are allowed inside a fence. `jit-optimize` may decline. The Rust
host compiles nothing while a budget is armed: a metered call runs the source,
and a function defined in a fence is compiled at its first call after it.

## Step price

**Every evaluation of a form costs 1 unit.** This includes constants, variables,
`quote`, operators and operands. Applying a closure adds the cost of its body.
Applying a primitive adds its size price from the tables below.

A function, operative, `let` or `let*` body of two or more forms counts as a
`progn` form, so it costs 1 more than its parts. The bodies of `while`, `for`,
`cond`, `block`, `catch`, `unwind-protect`, `handler-case`, `with-fuel` and
`with-capabilities` do not. A round of a `for` with no body costs 1.

A macro call costs 1 each time it is evaluated, plus the steps of its expansion.

A name that a form binds without evaluating anything for it costs one eighth of
a unit, rounded down for each form: the parameters of a `lambda`, `macro`,
`fexpr`, `defmacro`, `defexpr` or `defun` each time the form is evaluated, and
the variables of a `prog`.

These counts are checked against the interpreter by
`tests/test_fuel_price_list.rs`. They leave out the entry price of F9.

<!-- fuel-examples -->

| Form | Units | Why |
| --- | --- | --- |
| `1` | 1 | the form |
| `'(a b c)` | 1 | the form |
| `(+ 1 2)` | 4 | form, operator, two operands |
| `(+ 1 (+ 2 3))` | 7 | 1 + 1 + 1 + 4 |
| `(if t 1 2)` | 3 | form, test, the branch taken |
| `(progn 1 2 3)` | 4 | form, three parts |
| `(let ((a 1)) a)` | 3 | form, one value, body |
| `(let ((a 1)) 1 a)` | 5 | as above, plus one part and the implicit `progn` |
| `(cond (nil 1) (t 2))` | 4 | form, two tests, body |
| `(and 1 2)` | 3 | form, two parts |
| `(or 1 2)` | 2 | form, the part that decided |
| `(lambda (x) x)` | 1 | the form |
| `((lambda (x) x) 1)` | 4 | form, operator, operand, body |
| `((vau (o e) 1) 2)` | 3 | form, operator, body; operands are not evaluated |
| `(while nil 1)` | 2 | form, the failing test |
| `(for (i 0 0) 1)` | 4 | form, two bounds, one round |
| `(for (i 0 5) 1)` | 9 | form, two bounds, six rounds |
| `(for (i 0 5))` | 9 | form, two bounds, six rounds |
| `(catch 'a (throw 'a 1))` | 5 | form, tag, then form, tag, value |
| `(block b (return-from b 1))` | 3 | form, form, value |
| `(unwind-protect 1 2)` | 3 | form, body, cleanup |
| `(handler-case 1 (error (e) 2))` | 2 | form, body |
| `(prog () (return 1))` | 3 | form, form, value |
| `(with-fuel 100 1)` | 3 | form, budget, body |
| `((lambda (x) 1 x) 2)` | 6 | form, operator, operand, two parts and the implicit `progn` |
| `((vau (o e) 1 2) 3)` | 5 | form, operator, two parts and the implicit `progn` |
| `(cond (t 1 2))` | 4 | form, test, two parts |
| `(handler-case (error "x") (error (e) 1 2))` | 6 | form, then 3 for the error, two parts |

<!-- /fuel-examples -->

### Forms with a size price

| Form | Added price |
| --- | --- |
| `quasiquote` | 1 per cons built |
| a call with a `&rest` parameter | 1 per element of the rest list |
| `catch`, when a `throw` reaches it | `C(tag, thrown tag)` |

## Size

| Written | Means |
| --- | --- |
| `L(x)` | conses of list `x` that are walked or built |
| `N(x)` | elements of array or table `x` |
| `B(x)` | bytes of `x` divided by 32, rounded up; text is measured in UTF-8, numeric arrays at their element size |
| `T(x)` | conses, array elements, record fields and error fields in `x`, at any depth, plus `B` of each string in it. A part that is reached twice counts twice, but an array found inside itself counts 0 there. |
| `H(x)` | `T(x)`, except that anything `equal` compares by identity, such as an array, a table or a closure, counts 0 |
| `D(x)` | data moved in or out: `B(x)` for text, 1 per element for an array of bytes, `T(x)` for anything else. Text sent to the system counts, file names included. |
| `C(a, b)` | the cost of comparing `a` with `b`, defined next |

A budget therefore also limits memory: one unit buys at most one list cell,
array element or field, or 32 bytes of text.

In an ordinary array, `B` counts 8 bytes per element. `T` of a numeric array is 1
per element. A symbol counts 0 in `T` if its name has at most 32 bytes, else `B` of
the name less 1; `B` of text that is printed or joined counts the names in it.

**Comparing.** For two strings, `C(a, b)` is `B(a)` if they have the same number of
bytes and 0 if not. It does not matter whether they are the same object.
For two different objects that are both conses, both errors, or both records of
one type, it is 1 for the pair, plus `C` of their parts from left to right,
stopping at the first difference. The parts of an error are its message and its
data. In a record, each pair of fields compared costs 1 more. Two closures,
macros or operatives, or one of them twice, that were made in one environment
with the same parameters cost 1, plus 1 per parameter, plus `C` of their bodies.
In every other case it is 0. `eq` does not look inside conses, so it costs 0 on
them.

**Variables.** Finding a variable costs nothing beyond its step, except that
each environment made by `(make-environment parent)` that is passed on the way
costs 1. `setq` pays it before it stores. A dynamic variable is not searched for,
so it costs 0.

**Typed calls.** A typed function converts its arguments when code that is not
typed calls it. An argument for an array, list or record parameter costs `T` of
the argument, unless it is a numeric typed array. A result that contains an
`(array char)`, which becomes a string, costs `T` of the result. Calls between
typed functions convert nothing. An operator that the compiler has built in,
such as `max` or `dotimes`, keeps its library meaning in typed code when a
program binds the name to something else, and costs what the library definition
costs. The accessors of a record whose fields are all
numbers, truth values, characters or arrays of them cost what
`(record-new 'name field...)` and `(record-ref self 'field)` cost as a body, plus
`T` of each array put in or taken out. A typed function cannot set a record field
under a budget: that has no price, and signals an error.

**Order.** `keys` and `plist` list their entries in the order they were first
added. An entry that is removed and added again goes to the end. `features`, and
the table that `current-environment` returns, are sorted by name.
Without a fixed order, a later loop that stops early would cost a different
amount on each run.

## Primitives

Every builtin of the Rust host appears exactly once below. The test fails if one
is added without a price. A host that has more primitives must price them.
`wrap` and `unwrap` (#776) are listed ahead of their arrival.

<!-- fuel-prices -->

### No size price

These do a fixed amount of work. They cost only the step price of the call.

One price applies to every primitive, also in the other tables: an argument that
is a symbol with a name longer than 32 bytes costs `B` of the name less 1, on top
of the listed price. Shorter names cost nothing.

| Primitive | Added price |
| --- | --- |
| `cons` `car` `cdr` `atom` `not` `list` `funcall` `wrap` `unwrap` `rplaca` `rplacd` | 0 |
| `plus` `+` `difference` `-` `times` `*` `quotient` `/` `remainder` `mod` `expt` `add1` `1+` `sub1` `1-` `=` `equal-number` `<` `lessp` `>` `greaterp` `zerop` `plusp` `evenp` `oddp` `float-equal` `float-lessp` `float-greaterp` | 0 |
| `sqrt` `float` `float32` `sin` `cos` `tan` `log` `exp` `floor` `ceiling` `round` `truncate` `gcd` `lcm` `isqrt` `signum` `random` `random-seed!` `logior` `logand` `logxor` `lognot` `leftshift` `ash` `rot` | 0 |
| `stringp` `numberp` `fixp` `floatp` `float32p` `integer-type` `to-s8` `to-u8` `to-s16` `to-u16` `to-s32` `to-u32` `to-s64` `to-u64` `wrap-s8` `wrap-u8` `wrap-s16` `wrap-u16` `wrap-s32` `wrap-u32` `wrap-s64` `wrap-u64` `saturate-s8` `saturate-u8` `saturate-s16` `saturate-u16` `saturate-s32` `saturate-u32` `saturate-s64` `saturate-u64` `charp` `symbolp` `boundp` `functionp` `macrop` `hash-table-p` `arrayp` `typed-array-p` `extension-p` `extension-type` `error-p` `error-class` `$make-native-error` | 0 |
| `char-code` `code-char` `make-char` `char-alphabetic-p*` `char-numeric-p*` `char-uppercase-p*` `char-lowercase-p*` | 0 |
| `fetch` `array-fetch*` `aref` `store` `array-store*` `aset` `array-length*` `make-hash-table` | 0 |
| `set` `gensym` `set-flag` `clear-flag` `flag-set-p` `clear-all-flags` | 0 |
| `record-ref` `record-brand` `record-compiled-p` `error-data` | 0 |
| `the-environment` `eval-depth-limit` `set-eval-depth-limit!` `capability-mask-allows-p` `feature-enabled-p` `kernel-fuel-set!` `kernel-fuel-remaining` `exit` `terpri` `monotonic-micros` | 0 |
| `compiled-p` `sealed-p` `signature` | 0 |
| `port-p*` `port-kind*` `port-open-p*` `port-input-p*` `port-output-p*` `port-seekable-p*` `port-position*` `port-stdin*` `port-stdout*` `port-stderr*` `net-handle-p*` `net-handle-kind*` `net-handle-open-p*` `os-process-p*` `os-process-open-p*` `os-process-id*` `tls-available-p*` `regex-p*` `os-prng-step*` `make-channel` | 0 |

### Lists and arrays

| Primitive | Added price |
| --- | --- |
| `$length` | `L(x)` for a list, `B(x)` for a string, 0 for an array |
| `eq` `$atom-equal` | `C(a, b)` |
| `last` | `L(x)` |
| `nth` `nthcdr` | 1 per cons passed over: `n`, or `L(x)` if that is less |
| `append` | `L` of every argument but the last |
| `assoc` | for each element examined, 1 plus `C(key, its car)` if it is a pair |
| `efface` `delete` | for each element examined, 1 plus `C`; plus 1 per cons built |
| `subst` | for each part of the tree visited, 1 plus `C`; plus 1 per cons built |
| `sublis` | 1 for each part of the tree visited; for each part that is not a cons, the price of `assoc` for it; plus 1 per cons built |
| `hash-code` | `H(x)` |
| `gethash` `sethash` `set-bang` `remhash` | `H(key)`, plus `C(key, stored key)` if the key is present |
| `keys` `current-environment` | 1 per entry returned |
| `array` `make-array` | 1 per element |
| `typed-array` | `B(result)` |
| `$list->array` `$array->list` | 1 per element |
| `array-add!` `array-sub!` `array-mul!` `array-div!` `array-scale!` `array-fma!` `array-neg!` `array-sum` `array-dot` | `B` of each array argument |
| `record-new` `record-with` `record-fields` | 1 per field |
| `plist` `features` `host-features` `last-backtrace` | 1 per element returned |
| `get` `getp` `put` `putp` `remprop` | `B` of the indicator |
| `deflist` | for each element of the list, 1 plus `B` of the indicator |
| `require-capability` | `T` of the argument, plus 1 per capability that the program defined |

### Text

| Primitive | Added price |
| --- | --- |
| `spaces` | `B(result)` |
| `concat` | `B(result)` |
| `substring` `index` `string-length*` `string->number` | `B(text)` |
| `number->string` `intern` `maknam` `error-message` `port-name*` `net-handle-name*` `regex-pattern*` | `B(result)` |
| `make-error` `error` | 0 for a string message, and for `error` on an error, else `T(message)` plus `B` of the text produced |
| `string->utf8*` `utf8->string*` `utf8->string-lossy*` | 1 per byte |
| `string-casefold*` `string-upcase*` `string-downcase*` `regex-escape*` | `B(text) + B(result)` |
| `string->list*` `explode` `string-split*` | `B(text)`, plus `T(result)` |
| `implode` | `B` of all the pieces together |
| `string-join*` | twice `B(result)` |
| `print` `prin1` `princ` `prin1-to-string` `princ-to-string` | `T(x)` plus `B` of the text produced |
| `read` `read-string` `read-from-string` `read-all-positioned` | `B` of the text read, plus `T(result)` |
| `regex-compile*` | bytes of the pattern |
| `regex-is-match*` `regex-find*` `regex-find-all*` `regex-captures*` `regex-captures-named*` `regex-replace*` `regex-replace-all*` `regex-split*` | bytes of the pattern, at least 1, times `B(text)`, plus `T(result)`; a pattern given as text also pays for `regex-compile*`; each replacement made costs `B(template)` more |

### Primitives that call back

Each callback costs what applying the function costs: the body of a closure, or
the size price of a primitive.

| Primitive | Added price |
| --- | --- |
| `eval` `errorset` | the entry price of the form (F9), plus its evaluation |
| `evlis` `evcon` | the entry price and the evaluation of each form |
| `apply` | 1 per element of the argument list, plus the callback |
| `mapcar` `maplist` | 1 per element of the first list, plus the callbacks |
| `sort` | 1 per element, plus 1 and the callback per comparison |
| `par-map!` `par-fill!` | 1 per element, plus the callbacks, as if run in order |

### Definitions and reflection

| Primitive | Added price |
| --- | --- |
| `macroexpand` | the evaluation of the expander |
| `optimize` `sexpr-rename` | `T(form) + T(result)` |
| `see-source` | `T(form)`, plus `B` of the text if it prints one |
| `see-type` `why-not-typed` `why-not-sealed` | `T` of the source of the function asked about |
| `describe` | `T(x)`, plus `T` of its value if it is a symbol, plus `T` of the source, plus `B` of the text produced |
| `disassemble` `explain-compile` | `T` of the source |
| `record-declare` `variant-declare` `declare-type!` `declare-instance!` `declare-protocol-dispatch!` | `T` of the declaration |
| `load-file` `$eval-module-source` | `B` of the source, plus the entry price and evaluation of each form; `load-file` also pays for a system call |
| `$module-source-lookup` `$module-search-paths` `$available-module-names` | `T(result)` |

### Ports and channels

| Primitive | Added price |
| --- | --- |
| `port-read-byte*` `port-write-byte*` | 1 |
| `port-read-bytes*` `port-write-bytes*` `port-output-contents*` `port-open-input-bytes*` `port-open-output-bytes*` | `D(data)` |
| `channel-send` `channel-recv` `channel-recv-timeout` | `T(value)` |

### System calls

100 units, plus `D` of the data moved in either direction. Time spent waiting
costs nothing.

| Primitive | Added price |
| --- | --- |
| `read-file` `read-file-byte` `read-file-section` `read-file-section-lossy` `read-file-section-bytes` `write-file` | 100 + `D(data)` |
| `file-exists-p` `directory-p` `file-p` `file-readable-p` `file-writable-p` `file-executable-p` `file-size` `directory-files` `file-newer-p` `chmod` `create-directory` `delete-file` `rename-file` `make-temp-file` `make-temp-directory` `os-linux-stat*` `os-linux-readlink*` | 100 + `D(data)` |
| `port-open-input-file*` `port-open-output-file*` `port-open-append-file*` `port-flush*` `port-close*` `port-seek*` | 100 + `D(data)` |
| `net-resolve*` `net-local-addr*` `net-peer-addr*` `net-handle-close*` `tcp-connect*` `tcp-listen*` `tcp-accept*` `tcp-shutdown*` `tcp-set-read-timeout*` `tcp-set-write-timeout*` `udp-bind*` `udp-connect*` `udp-send-to*` `udp-send*` `udp-receive-from*` `udp-set-timeout*` | 100 + `D(data)` |
| `tls-wrap-client*` `tls-wrap-client-insecure*` `tls-wrap-server*` `tls-alpn-protocol*` `tls-peer-certificates*` `tls-peer-certificate-summary*` `tls-sni-hostname*` | 100 + `D(data)` |
| `os-args*` `os-executable-path*` `os-cwd*` `os-chdir*` `os-env-get*` `os-env-list*` `os-env-set*` `os-env-unset*` `os-pid*` `os-ppid*` `os-hostname*` `os-now*` `os-monotonic-nanos*` `os-sleep*` `os-random-bytes*` `os-signal*` | 100 + `D(data)` |
| `shell` `os-spawn*` `os-process-wait*` `os-process-try-wait*` `os-process-kill*` `os-process-terminate*` | 100 + `D(data)`; the other program is not metered |

### New interpreters

| Primitive | Added price |
| --- | --- |
| `spawn-thread` `clone-interpreter` | 100,000, plus the child's budget for `spawn-thread` (F7) |
| `make-environment` | 100,000 with no argument, 0 with a parent |

<!-- /fuel-prices -->

### How `sort` compares

The number and order of comparisons is visible when the comparator is a closure,
so it is fixed. `sort` is a stable merge sort. It splits a list of `n` items
after the first `floor(n / 2)`, sorts the left part and then the right part, and
merges. Each merge step calls `(less right left)` on the two heads and takes
`right` if that is true, else `left`. When one side is empty, the rest is taken
without comparing.

## What a program may rely on

- F1 to F9.
- A fence spends at most its budget, plus the cleanup allowance.
- `(kernel-fuel-remaining)` gives the fuel left after paying for that call.

These are left to the host:

- the time one unit takes, and which code is compiled;
- how charges are grouped, as long as nothing can see the difference;
- the wording of the exhaustion message.

A program should not hard-code a count. A later price list may change it.
Waiting costs nothing, so a host that needs a time limit must set one itself.
The recursion limit is separate from fuel.

## Charging in compiled code

A compiler may charge several operations at once when nothing can observe it.
Because effects persist (F3), a group must end before each effect, or the
compiled code must hand over to the interpreter from the start of any group that
the remaining fuel does not cover.

A loop whose cost is a formula in its input can be charged in one step, as soon
as the input is known:

```lisp
(defun sum-to (x)
  (let ((s 0) (i 0))
    (while (< i x)
      (setq s (+ s i))
      (setq i (+ i 1)))
    s))
```

The call `(sum-to x)` costs `14x + 13` units for `x >= 0`, counting the call
form and its operand.

1. Evaluate the formula, with overflow checks, once `x` is known.
2. If the remaining fuel covers it, subtract it and run the loop unmetered.
3. If it does not, or the formula overflows, run the loop metered. It then stops
   where the interpreter stops.

This needs a body that does not read the remaining fuel and does not change `x`
or the step of `i`. An early exit, such as an index error, must give back the
part not spent. Redefining a function called in the loop discards the formula.

An upper bound allows skipping the tests for enough fuel, but not the counting.
A lower bound allows only a warning, except where the skipped code has no
effects and no other way to fail.

## Prices to confirm by measurement

These are judgments, not measurements. They can change before version 1 is
implemented.

- **System calls, 100.** A guess at the cost of a call into the operating system.
- **`spawn-thread`, `clone-interpreter` and a bare `make-environment`, 100,000.** A child took about 70 ms to start with the full
  library, on one machine. At about 20 ns per interpreted step that is closer to
  3,500,000 units, which would make small budgets unusable.
- **Regular expressions, pattern bytes times `B(text)`.** This follows the
  worst case of a linear-time matcher. A pattern with counted repetition, such
  as `a{1000}`, does more work than its length suggests. So does an operation
  that finds many matches when each search reads far past its match:
  `(regex-find-all* "[0-9]*x|[0-9]" digits)` takes time that grows with the
  square of the text. Its price does not yet reflect that.
