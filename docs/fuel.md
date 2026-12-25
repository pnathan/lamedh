# Fuel

Fuel is a budget of computation. The language sets the price of every
operation, and a fence stops the program when its budget cannot pay for the
next one. The model is Ethereum's gas.

> **Status: adopted, not implemented.** Paul adopted these rules on #809
> (2026-12-25). `KERNEL.md` Part X describes what the hosts do today. The rules
> are to be built after the Rust and Lean differential round and before the Lean
> proofs. [What changes](#what-changes-from-today) lists the differences.

This is **price list version 1**. A change to any price, or to a rule that
affects a count, is a new version.

## Rules

### F1. Fuel is exact

The same program, input, budget and price-list version give the same result,
the same effects and the same remaining fuel on every host and in every tier.
Optimization saves time. It never saves fuel: compiled code charges what the
source costs.

### F2. Charge first

An operation is charged before it runs. If the remaining fuel is less than the
charge, the operation does not run, the remaining fuel becomes 0, and the fence
is exhausted. No effect happens without being paid for.

A price that depends on work whose amount is not known in advance, such as how
far `assoc` looks, is charged piece by piece, before each piece.

### F3. Running out does not undo effects

Assignments, output and every other effect completed before exhaustion persist.
There is no rollback.

### F4. Exhaustion cannot be caught inside its fence

`handler-case` and `errorset` inside the exhausted fence do not see it. The
fence turns it into an ordinary error for the code outside.

### F5. Nested fences

`(with-fuel B body...)` evaluates `B` in the enclosing fence. Let `R` be what
the enclosing fence then has left. The nested fence is granted

```text
min(B, R - floor(R / 64))
```

so its caller always keeps at least 1/64 of what it had. With no enclosing
fence, the grant is `B`. When the nested fence ends, by any path, what it spent
is subtracted from the enclosing fence. An exhausted fence has spent its whole
grant.

`kernel-fuel-set!` inside a fence can lower the remaining fuel. Raising or
disarming it is an error.

### F6. Cleanup after exhaustion

`unwind-protect` cleanup forms run after exhaustion on an allowance of
`min(256, what the enclosing fence has left)` units, or 256 with no enclosing
fence. There is one allowance per exhausted fence, and it is not renewed. What
cleanup uses is subtracted from the enclosing fence.

### F7. Spawned children

A child's fuel comes from its parent. Inside a fence, `spawn` charges its price,
then takes `min(requested, R - floor(R / 64))` from the parent as the child's
budget; with no `:fuel`, the request counts as unlimited. When the parent first
awaits the child, the unused part returns to the fence that paid. If that fence
has already ended, or the child is never awaited, the unused part is lost.
Outside every fence, `:fuel` limits the child and nothing is subtracted.

### F8. Library functions cost what their Lisp costs

Only forms and primitives have prices. A function defined in `lib/` costs what
evaluating its definition costs. A host may run it natively, but must charge the
Lisp cost. The Lisp definition is therefore part of the price list: a change
that alters its cost is a new version.

### F9. Macros are paid for once

Macros are expanded once, when the enclosing definition is evaluated (#814).
Whoever evaluates the definition pays for the expansion. Running the code
afterwards costs only the expanded code.

### F10. The compiler's own work is not charged

Type checking and compiling for speed differ between hosts, so they cost
nothing. In exchange, a definition is charged for its size (see `lambda` below).
A host must bound its compiler's work by that size, or give up and interpret.

Whether code is compiled never changes a count, so `defun-typed` and
`jit-optimize` are allowed inside a fence.

## Step price

**Every evaluation of a form costs 1 unit.** This includes constants, variables,
`quote`, operators and operands. Applying a closure adds the cost of its body.
Applying a primitive adds its size price from the tables below.

A `lambda`, `let` or `let*` body of two or more forms counts as a `progn` form,
so it costs 1 more than its parts. The bodies of `while`, `for`, `cond`, `block`,
`catch`, `unwind-protect`, `handler-case`, `with-fuel` and `with-capabilities`
do not.

These counts are checked against the interpreter by
`tests/test_fuel_price_list.rs`:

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
| `(catch 'a (throw 'a 1))` | 5 | form, tag, then form, tag, value |
| `(block b (return-from b 1))` | 3 | form, form, value |
| `(unwind-protect 1 2)` | 3 | form, body, cleanup |
| `(handler-case 1 (error (e) 2))` | 2 | form, body |
| `(prog () (return 1))` | 3 | form, form, value |
| `(with-fuel 100 1)` | 3 | form, budget, body |
| `(eval '(+ 1 2))` | 7 | form, operator, operand, then 4 |

<!-- /fuel-examples -->

### Forms with a size price

| Form | Added price |
| --- | --- |
| `quasiquote` | 1 per cons built |
| a call with a `&rest` parameter | 1 per element of the rest list |
| evaluating a definition: `defun`, `defun*`, `defun-typed`, `defmacro`, `defexpr` and a top-level `lambda`, `macro`, `fexpr` or `vau` | 1 per cons of the definition, before expansion |

## Size

| Written | Means |
| --- | --- |
| `L(x)` | conses of list `x` that are walked or built |
| `N(x)` | elements of array or table `x` |
| `B(x)` | bytes of `x` divided by 32, rounded up; text is measured in UTF-8, numeric arrays at their element size |
| `T(x)` | conses and array elements in `x`, at any depth, plus `B` of each string in it |

A budget therefore also limits memory: one unit buys at most one list cell or
array element, or 32 bytes of text.

## Primitives

Every builtin of the Rust host appears exactly once below. The test fails if one
is added without a price. A host that has more primitives must price them.

<!-- fuel-prices -->

### No size price

These do a fixed amount of work. They cost only the step price of the call.

| Primitive | Added price |
| --- | --- |
| `cons` `car` `cdr` `eq` `atom` `not` `list` `funcall` `wrap` `unwrap` `rplaca` `rplacd` | 0 |
| `plus` `+` `difference` `-` `times` `*` `quotient` `/` `remainder` `mod` `expt` `add1` `1+` `sub1` `1-` `=` `equal-number` `<` `lessp` `>` `greaterp` `zerop` `plusp` `evenp` `oddp` `float-equal` `float-lessp` `float-greaterp` | 0 |
| `sqrt` `float` `float32` `sin` `cos` `tan` `log` `exp` `floor` `ceiling` `round` `truncate` `gcd` `lcm` `isqrt` `signum` `random` `random-seed!` `logior` `logand` `logxor` `lognot` `leftshift` `ash` `rot` | 0 |
| `stringp` `numberp` `fixp` `floatp` `float32p` `charp` `symbolp` `boundp` `functionp` `macrop` `hash-table-p` `arrayp` `typed-array-p` `extension-p` `extension-type` `error-p` | 0 |
| `char-code` `code-char` `make-char` `char-alphabetic-p*` `char-numeric-p*` `char-uppercase-p*` `char-lowercase-p*` | 0 |
| `fetch` `array-fetch*` `aref` `store` `array-store*` `aset` `array-length*` `make-hash-table` | 0 |
| `get` `getp` `put` `putp` `remprop` `set` `gensym` `set-flag` `clear-flag` `flag-set-p` `clear-all-flags` | 0 |
| `record-ref` `record-brand` `record-compiled-p` `make-error` `error` `error-message` `error-data` | 0 |
| `current-environment` `the-environment` `make-environment` `eval-depth-limit` `set-eval-depth-limit!` `capability-mask-allows-p` `feature-enabled-p` `kernel-fuel-set!` `kernel-fuel-remaining` `exit` `terpri` `monotonic-micros` | 0 |
| `compiled-p` `sealed-p` `why-not-sealed` `why-not-typed` `signature` `see-type` | 0 |
| `port-p*` `port-name*` `port-kind*` `port-open-p*` `port-input-p*` `port-output-p*` `port-seekable-p*` `port-position*` `port-stdin*` `port-stdout*` `port-stderr*` `net-handle-p*` `net-handle-kind*` `net-handle-name*` `net-handle-open-p*` `os-process-p*` `os-process-open-p*` `os-process-id*` `tls-available-p*` `regex-p*` `regex-pattern*` `os-prng-step*` `make-channel` | 0 |

### Lists and arrays

| Primitive | Added price |
| --- | --- |
| `$length` | `L(x)` for a list, `B(x)` for a string, 0 for an array |
| `last` `nth` `nthcdr` | `L` of the part walked |
| `append` | `L` of every argument but the last |
| `assoc` | for each pair examined, 1 plus `T` of the parts compared |
| `efface` `delete` `subst` `sublis` | `T` of the parts compared, plus 1 per cons built |
| `hash-code` | `T(x)` |
| `gethash` `sethash` `set-bang` `remhash` | `T(key)` |
| `keys` | `N(table)` |
| `array` `make-array` | 1 per element |
| `typed-array` | `B(result)` |
| `$list->array` `$array->list` | 1 per element |
| `array-add!` `array-sub!` `array-mul!` `array-div!` `array-scale!` `array-fma!` `array-neg!` `array-sum` `array-dot` | `B` of each array argument |
| `record-new` `record-with` `record-fields` | 1 per field |
| `plist` `features` `last-backtrace` `deflist` | 1 per element read or returned |

### Text

| Primitive | Added price |
| --- | --- |
| `spaces` | `B(result)` |
| `concat` | `B(result)` |
| `substring` `index` `string-length*` `string->number` | `B(text)` |
| `number->string` `intern` `maknam` | `B(result)` |
| `string-casefold*` `string-upcase*` `string-downcase*` `string->utf8*` `utf8->string*` `utf8->string-lossy*` `regex-escape*` | `B(text) + B(result)` |
| `string->list*` `explode` `implode` `string-split*` `string-join*` | `B` of the text read, plus `T(result)` |
| `print` `prin1` `princ` `prin1-to-string` `princ-to-string` | `T(x)` plus `B` of the text produced |
| `read` `read-string` `read-from-string` `read-all-positioned` | `B` of the text read, plus `T(result)` |
| `regex-compile*` | bytes of the pattern |
| `regex-is-match*` `regex-find*` `regex-find-all*` `regex-captures*` `regex-captures-named*` `regex-replace*` `regex-replace-all*` `regex-split*` | bytes of the pattern times `B(text)`, plus `T(result)` |

### Primitives that call back

Each callback costs what applying the function costs: the body of a closure, or the size price of a primitive.

| Primitive | Added price |
| --- | --- |
| `eval` `errorset` | the evaluation of the form |
| `evlis` `evcon` | the evaluation of each form |
| `apply` | 1 per element of the argument list, plus the callback |
| `mapcar` `maplist` | 1 per element, plus the callbacks |
| `sort` | 1 per element, plus 1 and the callback per comparison |
| `par-map!` `par-fill!` | 1 per element, plus the callbacks, as if run in order |

### Definitions and reflection

| Primitive | Added price |
| --- | --- |
| `macroexpand` | the evaluation of the expander |
| `optimize` `sexpr-rename` | `T(form) + T(result)` |
| `see-source` | `T(result)` |
| `describe` `disassemble` `explain-compile` | `T(result)` of a list, `B(result)` of a string |
| `record-declare` `variant-declare` `declare-type!` `declare-instance!` `declare-protocol-dispatch!` | `T` of the declaration |
| `load-file` `$eval-module-source` | `B` of the source, plus its evaluation; `load-file` also pays for a system call |
| `$module-source-lookup` `$module-search-paths` `$available-module-names` | `T(result)` |

### Ports and channels

Reading charges for the number of bytes requested and gives back the part not received.

| Primitive | Added price |
| --- | --- |
| `port-read-byte*` `port-write-byte*` | 1 |
| `port-read-bytes*` `port-write-bytes*` `port-output-contents*` `port-open-input-bytes*` `port-open-output-bytes*` | `B(data)` |
| `channel-send` `channel-recv` `channel-recv-timeout` | `T(value)` |

### System calls

100 units, plus `B` of the bytes moved in either direction. Time spent waiting costs nothing.

| Primitive | Added price |
| --- | --- |
| `read-file` `read-file-byte` `read-file-section` `read-file-section-lossy` `read-file-section-bytes` `write-file` | 100 + `B(data)` |
| `file-exists-p` `directory-p` `file-p` `file-readable-p` `file-writable-p` `file-executable-p` `file-size` `directory-files` `file-newer-p` `chmod` `create-directory` `delete-file` `rename-file` `make-temp-file` `make-temp-directory` `os-linux-stat*` `os-linux-readlink*` | 100 + `B(data)` |
| `port-open-input-file*` `port-open-output-file*` `port-open-append-file*` `port-flush*` `port-close*` `port-seek*` | 100 |
| `net-resolve*` `net-local-addr*` `net-peer-addr*` `net-handle-close*` `tcp-connect*` `tcp-listen*` `tcp-accept*` `tcp-shutdown*` `tcp-set-read-timeout*` `tcp-set-write-timeout*` `udp-bind*` `udp-connect*` `udp-send-to*` `udp-send*` `udp-receive-from*` `udp-set-timeout*` | 100 + `B(data)` |
| `tls-wrap-client*` `tls-wrap-client-insecure*` `tls-wrap-server*` `tls-alpn-protocol*` `tls-peer-certificates*` `tls-peer-certificate-summary*` `tls-sni-hostname*` | 100 + `B(data)` |
| `os-args*` `os-executable-path*` `os-cwd*` `os-chdir*` `os-env-get*` `os-env-list*` `os-env-set*` `os-env-unset*` `os-pid*` `os-ppid*` `os-hostname*` `os-now*` `os-monotonic-nanos*` `os-sleep*` `os-random-bytes*` `os-signal*` | 100 + `B(data)` |
| `shell` `os-spawn*` `os-process-wait*` `os-process-try-wait*` `os-process-kill*` `os-process-terminate*` | 100 + `B(data)`; the other program is not metered |

### New interpreters

| Primitive | Added price |
| --- | --- |
| `spawn-thread` `clone-interpreter` | 100,000, plus the child's budget for `spawn-thread` (F7) |

<!-- /fuel-prices -->

### How `sort` compares

The number and order of comparisons is visible when the comparator is a closure,
so it is fixed. `sort` is a merge sort. It splits a list of `n` items after the
first `floor(n / 2)`, sorts the left part and then the right part, and merges.
Each merge step calls `(less right left)` on the two heads and takes `right` if
that is true, else `left`. When one side is empty, the rest is taken without
comparing.

## What a program may rely on

- F1 to F8.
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

## What changes from today

| Today | Under these rules |
| --- | --- |
| A typed function is charged per call and per round, about 1/14 of its source cost for the loop above | Source cost (F1) |
| Size is free: `(spaces 50000000)` runs under a budget of 20 | Size prices |
| Macro expansion is replayed at every run of a call | Paid once (F9) |
| A nested fence may take everything | The caller keeps 1/64 (F5) |
| The 256-unit cleanup allowance is not subtracted from anything | Subtracted from the enclosing fence (F6) |
| A child is outside its parent's budget | Taken from the parent (F7) |
| `defun-typed` and `jit-optimize` are refused inside a fence | Allowed (F10) |
| `sort` compares in an order that Rust's library chooses | Fixed order |

## Prices to confirm by measurement

These are judgments, not measurements. They can change before version 1 is
implemented.

- **System calls, 100.** A guess at the cost of a call into the operating system.
- **`spawn-thread`, 100,000.** A child took about 70 ms to start with the full
  library, on one machine. At about 20 ns per interpreted step that is closer to
  3,500,000 units, which would make small budgets unusable.
- **Regular expressions, pattern bytes times `B(text)`.** This follows the
  worst case of a linear-time matcher. A pattern with counted repetition, such
  as `a{1000}`, does more work than its length suggests.
