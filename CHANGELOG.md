# v0.6.0 — unreleased

- **Hashing deeply nested values no longer overflows the native stack (#820,
  part 3 follow-up).** `hash-code`, hash-table keys and the JIT's `BoxedHash`
  intrinsic hash records (`defrecord`/`defvariant` values), error payloads and
  wrapped operatives by walking their fields; that walk recursed once per
  nesting level on the native stack with no stack check, so hashing a deeply
  nested value — a chain of 300,000 `(some ...)` records, say — overflowed the
  stack and aborted the process instead of answering (the
  `test_stack_exhaustion` deep-data shapes caught it on Linux).
  The walk now runs on an explicit worklist that emits exactly the byte stream
  the recursion emitted, in the same order, so **hash values are unchanged at
  every depth** — only the crash is gone.
- **One recursion limit of 50,000 pending calls, shared by every tier (#820,
  part 3).** **Breaking:** on native targets the interpreted and compiled
  tiers now share ONE counter and ONE limit. The default is 50,000 pending
  non-tail calls in release builds and 4,000 in debug builds (debug frames
  cost ~10x more, so the debug default is smaller and the interpreter stack
  with it: 1 GiB in debug builds against 2 GiB in release builds, before
  512 MiB in both). `--max-depth`, `(set-eval-depth-limit! n)`,
  `lamedh::set_eval_depth_limit` and `lamedh::set_typed_call_depth_limit`
  all raise and lower the one limit for both tiers; `set_typed_call_depth_limit`
  is now an alias of `set_eval_depth_limit` (no Rust API was removed, and
  `DEFAULT_TYPED_CALL_DEPTH_LIMIT` still exists, equal to
  `DEFAULT_EVAL_DEPTH_LIMIT` on native targets). Before, the compiled tier
  had its own separate cap that `--max-depth` did not move, so compiled code
  called from deep interpreted code failed early whatever the host set. The
  compiled tier's error message is now the interpreter's:
  "recursion limit exceeded (N pending calls)", before "(N non-tail typed
  calls)". A compiled root call entered when the interpreter's count already
  reaches the limit is refused at the crossing, as a catchable error. On
  wasm32 the tiers keep their separate smaller limits (500 interpreted / 200
  compiled), and compiled code called from interpreted code keeps its own
  budget of 200 calls beyond the entry depth, as it had before #820 part 2.
- **The recursion limit counts pending calls, the same in every tier (#820).**
  **Breaking:** `--max-depth`, `set-eval-depth-limit!` and `eval-depth-limit`
  now count pending non-tail calls: calls of a lambda, fexpr, vau, macro
  expander or compiled function that have not returned and were not replaced by
  a tail call. Before, they counted `eval` entries, and one call took 2 to 4 of
  them. Builtins, special forms and the evaluation of arguments cost nothing, so
  a recursion through `funcall`, `apply`, `mapcar` or `let` costs one per level.
  A tail call still costs nothing. A compiled function called from interpreted
  code continues the caller's count. The limits at this step were still
  separate (10,000 interpreted, 50,000 compiled) — the entry above unifies
  them. The interpreter's message is now
  "recursion limit exceeded (N pending calls)", before "(N eval frames)".
- **Breaking: a byte is a `u8`, not a character (#818).** Every operation that
  produces bytes now returns a dense `u8` array (`LispVal::TypedArray` with
  element type `u8`) instead of an ordinary array of
  characters: `text:string->utf8`, `ports:read-bytes!`, `ports:read-all-bytes!`,
  `ports:output-contents`, `read-file-section-bytes`, `udp:receive-from`,
  `os:random-bytes`, and `tls:peer-certificates` /
  `tls:peer-certificate-summary`'s `:leaf-der`, `http:collect-bytes`,
  `base64:decode` and `hex:decode`. An element prints as `104u8`
  and is not a character — use `char->code` (which now also accepts a sized
  integer and returns the plain integer) to get the plain integer. Consumers
  (`text:utf8->string`/`-lossy`, `ports:write-bytes!`, the base64/hex/url/json/
  mime/http inputs, TLS certificate sources, ...) accept a dense `u8` array
  and, as before, an ordinary array whose elements are integers 0-255, `u8`
  values, or characters; anything else errors with "is not a byte (u8 or
  integer 0-255)", and a typed array of another element kind is an error.
  Single-byte reads (`ports:read-byte!`, `read-file-byte`) still return a
  plain integer. Storing a value outside 0-255 into a `u8` array is a range
  error, as for every sized typed array, and storing a character is a type
  error. **Arithmetic on an element is arithmetic on a `u8`: it wraps at 256**
  (`(+ b 200)` of the byte 97 is `41u8`), and a `u8` is not `equal` to a plain
  integer or a character, so take `char->code` first. `type-of` of such an
  array is `TYPED-ARRAY`, and it is `equalp` to an array of the same integers,
  not of characters. A typed array of any element type can now be sent through
  a channel and returned from `spawn`. `(array char)` still means a string
  in compiled code; a dense `u8` array passed where `(array char)` is declared
  is a membrane type error, and a byte array crosses a typed function as
  `(array u8)`. No published fuel price changed: building a byte array already
  charged one unit per element (`D(data)` in docs/fuel.md). Library code
  shared with hosts that have no `u8` arrays (sbcl, lamedh-asm) still
  works with both representations.

- **Running out of the native stack is a catchable Lisp error, not an abort
  (#820).** On native targets `stack::exhausted()` now compares the stack
  pointer with a per-thread low limit recorded by the new public
  `lamedh::stack::note_stack(size)`, which the library calls first thing in
  every thread it starts with a known stack size (`with_large_stack`, the
  `spawn` builtin's thread, the sealed bulk-op worker pool). Every `eval`
  frame (and the reader and the typed-call paths) refuses to go deeper once
  less than `stack::STACK_RESERVE` remains — 1 MiB in release, 8 MiB in
  debug builds — and signals the existing `resource-exhausted` condition
  ("stack exhausted: recursion too deep for the host stack; rewrite
  iteratively"), so `handler-case` catches it and the same world keeps
  working; a second deep recursion fails the same way. Compiled code is
  covered too, also when it is entered near the end of the stack.
  Previously, with `--max-depth 10000000`, recursion through `funcall`
  aborted the process at about 100,000 levels. On a thread whose bounds
  were never recorded (an embedder's own thread), only the depth counters
  guard recursion, as before; embedders running the interpreter on a
  thread they spawned with `Builder::stack_size(...)` should call
  `note_stack` first thing in the closure (documented in
  `docs/manual/09-jit-and-embedding.md`). The counters, their defaults,
  `--max-depth` and `set-eval-depth-limit!` are unchanged. `stack::remaining()`
  exists on native targets too, and `note_stack` does nothing on wasm32.
  Two cases still abort: freeing a chain of several hundred thousand closures
  near the end of the stack, and a compiled function with thousands of local
  variables that recurses to the typed call limit.

- **Character indexing of an ASCII string is O(1) (#818).** The payload of
  `LispVal::String` is now a `LispStr` (new `src/lispstr.rs`): the UTF-8 text
  plus one flag, computed once when the value is made, that says whether
  every byte is ASCII. `string-length*`, `length` of a string, `substring`,
  `index`, `char-at` and the regex boundary conversions answer a
  character-index query in constant time for an ASCII string (previously each
  walked the string from its start, so a loop of `char-at` over a 100 KB
  string took seconds); non-ASCII strings behave exactly as before. Results,
  error messages, error classes and fuel prices are unchanged. **Breaking for
  Rust hosts:** the payload type of `LispVal::String` is now
  `Shared<lispstr::LispStr>`, not `Shared<String>`; `LispVal::string` is still
  the constructor, and `LispStr` derefs to `str` and offers `into_string`
  where a `String` is needed.
- **Integers of a declared width (#821).** New values of the types `s8`, `u8`,
  `s16`, `u16`, `s32`, `u32` and `u64` beside the plain integer, which is
  `s64`. `5s32`, `-3s8` and `18446744073709551615u64` read and print so
  (they were parse errors); `5s64` reads as `5`. Arithmetic, comparison, bit
  operations and shifts work on operands of one type. A step whose exact
  result does not fit wraps to the width and sets the `OVERFLOW` flag. A plain
  integer beside a sized one takes its type, or is a `range-error` when it does
  not fit; two different sized types, or a sized integer and a float or a
  character, are a `type-error`. New functions: `to-T` (an error out of
  range), `wrap-T` (the low bits) and `saturate-T` (the nearest value) for the
  eight types, and `integer-type`. `eq`, `eql`, `equal` and hash-table keys
  tell `1u8` from `1`; `equalp` compares the numbers. Protocol instances can
  name a width. **Breaking:** the type annotation `u8` now names the integer
  type `u8`, not `char` (`byte` and `char` still name the character type). The native type checker and compiled code know the new types
  (`Ty::Sized(IntTy)` with the names `s8` `u8` `s16` `u16` `s32` `u32` `u64`,
  and `s64` as another name of the plain integer): arithmetic, comparison, bit
  operations, constant `ash`, `abs`, the numeric predicates and the
  `to-T`/`wrap-T`/`saturate-T` conversions compile over one sized type with
  the same wrap-and-flag semantics, `u64` with unsigned operations; a
  mixed-width or sized-vs-int64/float/char function is not compiled (a plain
  `defun` stays interpreted), and a compiled function takes a sized argument
  only of exactly its type. The checker in Lisp (`lib/46-hm-check.lisp`) and typed islands
  give the same verdicts. Record fields, variants and `declare-type!` take the
  new names; a record with only such fields has compiled accessors. **Breaking for Rust hosts** that match `LispVal` exhaustively: it has
  the new variants `Sized` and `U64`, and `jit::Ty` and `jit::Value` have `Sized`; use `LispVal::sized` and
  `LispVal::as_sized`.
  - Lean Lamedh (`lean/`, `skin/`) has the same values, functions, errors and record fields. There
    `leftshift` of a plain integer by 64 places or more now sets `OVERFLOW`, and
    errors of `logior`, `leftshift`, `rot` and `random-seed!` have the text of
    the Rust host. `for` checks that its bounds and step are plain integers, a
    step of 0 is an error, and a step past the last 64-bit integer ends the loop
    without setting `OVERFLOW`; before, such loops did not end.
- **Lean Lamedh: `t` and keywords cannot be bound or set.** `let`, `let*`,
  `lambda` and the forms made of them, `setq`, `set`, `prog`, `label`, `defdynamic` and
  `defmacro` signal the error of the Rust host. **Breaking** there: `(setq t ())`
  changed what `t` means for the rest of the program.
- **Typed arrays of a declared integer width (#821).** `(typed-array n 't)` for
  `t` one of `s8 u8 s16 u16 s32 u32 u64` makes an array of that integer type,
  zero-filled, holding one 64-bit word per element (no packing); reading
  gives the sized value (`5u8`), and `aref`/`fetch`, `array-length*`, printing,
  `equal`/`equalp` and `array-to-list`/`array->list` behave as for a typed
  int64 array. **Breaking:** the annotation `(array u8)` now means an array of
  the integer type `u8` — it was another spelling of `(array char)`, which
  (with `(array byte)`) keeps that meaning; a string passed to an `(array u8)`
  parameter is a type error. Storing takes a value of exactly the element
  type or a plain integer that fits (stored as that type); a plain integer
  that does not fit is a `range-error`, another width, a float or a character
  is a `type-error`, and a sized value in an int64 or float64 typed array is a
  `type-error`. In compiled code an `(array u16)` parameter takes a typed
  array of u16 as its own buffer, without a copy, so stores are seen by the
  caller; a typed array of another element type does not fit. A store of a plain
  integer returns that plain integer, so a function that stores a plain
  literal in a sized array is well typed but stays interpreted; write `5u8`
  to compile it. The whole-array operations (`array-sum`,
  `array-dot`, `array-add!` and the other elementwise ones) keep refusing
  sized element types, interpreted and compiled. Both type checkers give
  the same verdicts for `aref`, `aset`, `array-length*` and `typed-array`
  over `(array u16)` as for int64. `parallel` sealed kernels accept the
  sized arrays. **Breaking for Rust hosts** that match `ElemTy` exhaustively:
  it has the new variant `Sized`.
  - Lean Lamedh has these arrays too, with the same errors. There a store into a
    typed array reports a value it does not take before an index out of
    bounds, `(typed-array n 's64)` works, `describe` of an empty typed array
    no longer fails, and a record field that is an array checks its argument
    with the errors of the Rust host and keeps an array of characters as a string. `for`
    checks its list `(var start end [step])` and refuses `t` and keywords as the variable.
- **Breaking for other hosts: `KERNEL.md` fixes the width of integers (#821).**
  An integer without a suffix has 64 bits and wraps on every host; arbitrary
  precision is no longer a permitted choice (Part XII, axis 1). Part V
  specifies the integers of a declared width, their conversions and their
  overflow; a host that lacks a width must refuse programs that use it. The
  SBCL port (bignums) and `lamedh-asm` (62-bit integers) do not meet this yet.
- **Fixed in typed code (#821).** Under a fuel budget, a typed function that
  got one ordinary array for two parameters and stored through the second only
  lost the store. A compiled `case` with integer keys matched
  a float key (`4.0` for `4`); such a function now stays interpreted.
  `(defun* f ((a float64)) (+ a 1))` compiles instead of falling back to an
  int64 signature. `abs` of a float is no longer reported as a type error by `see-type`.

- **Breaking: errors the kernel raises carry a class, and `handler-case` can
  select by it (#815).** `LispError` gains a `Native(Box<NativeError>)`
  variant beside `Generic` (which now means "unclassified");
  `NativeError { class: ConditionClass, message }` with
  `ConditionClass::{TypeError, ArityError, UnboundVariable, RangeError,
  ArithmeticError, CapabilityDenied, ResourceExhausted, UserError}`, each
  with a Lisp name (`TYPE-ERROR`, ...). `size_of::<LispError>()` is
  unchanged and `Display` is byte-identical to `Generic` with the same
  message. `ErrorObj` gains `class: Option<ConditionClass>`, set where a
  handler binds the condition. **Breaking for Rust hosts** that match
  `LispError` exhaustively or on `Generic`. The new builtin `(error-class c)`
  returns the class symbol of a condition (`()` for an unclassified one and
  for a signalled record). A `handler-case` clause head that is a class name
  matches any condition of that class (a tag test); the record-brand and
  protocol rules are unchanged, so a user record type named `type-error`
  still matches its records. `$protocol-type-key` uses `error-class`, so
  `(definstance io-problem ((c capability-denied)) bool t)` puts a class in a
  protocol group. `(error "m")`/`(make-error ...)` are `USER-ERROR`;
  `(error c)` keeps `c`'s class; `spawn`/`await` keep the class across the
  thread boundary, and the outcome of `spawn-value` is
  `(:ERROR message class)`. **Breaking for programs** that define a protocol or
  handler head with a class name — it now matches by class. Most errors
  of the evaluator and its builtins have a class, the same one in interpreted
  and compiled code; those of the file, network and process libraries have
  none yet.

- **`condition-message`, `condition-data` and `condition-report` are
  protocols (#815).** An instance for a record type says what a signalled
  record of that type tells its handler. Without one they give what
  `error-message` and `error-data` give. The three names are new in the
  Prelude.
- **Declaring a protocol twice no longer makes it call itself forever (#815).**
  The second `defprotocol` keeps the fallback of the first. `definstance` on a
  name that a program has since bound to its own function makes that function
  the fallback; the instance used to be ignored.

- **Breaking: `handler-case` takes several clauses and matches on the head (#815).**
  `(handler-case expr (head (var) body...) ...)` now tries its clauses in
  order and runs the first that matches: heads `error`, `condition` and `t`
  match every condition; the name of a record type matches a condition that
  is a record of that brand; the name of a protocol matches when the
  condition's type has a clean instance of it (via the global
  `$condition-implements-p` in `lib/29-protocols.lisp`, looked up as a
  global so a local variable of that name is never called; in a world
  without the library protocol heads never match). Any other head never
  matches — previously the head was ignored and one clause caught
  everything. With no matching clause the original error propagates
  unchanged (native errors stay `LispError::Generic`, signalled ones keep
  their value, and the backtrace is captured only when a clause was chosen).
  `(error RECORD)` now signals the record itself; `error-message` of such a
  bound record is its printed form, `error-data` is the record
  itself, and `error-p` stays false for it. Core elaboration
  (`lib/48-elaborate.lisp`) keeps the `(handle ...)` term only for one
  clause whose head is `error`/`condition`/`t`; every other well-formed `handler-case` is
  `elaborate: unsupported form`. Lean Lamedh (`lean/`, `skin/`) selects clauses
  the same way, signals records, and gives its errors the same classes, with
  `error-class`.

- **Lean Lamedh: names bound twice (#811).** A parameter list that names a
  parameter twice is an error, and in `(let ((x 1) (x 2)) x)` the later binding
  is the one that is seen, both as in Rust.

- **Lean Lamedh: `gensym` returns an uninterned symbol (#811).** It prints like
  `G0056` and is not `eq` to that symbol, as in Rust and `KERNEL.md`.

- **Breaking: `eq` is identity for every heap value (#816).** `eq` is now
  true for the same object — cons, string, array, hash table, record, error,
  closure, macro, fexpr, operative, environment, handle — compared by pointer
  identity of the `Shared` allocation, and for the same value of an immediate
  (integer, float, float32, char, symbol, NIL, builtin). NaN is `eq` to NaN
  and 0.0 to -0.0, as before. `eql` is `(eq a b)`, so it becomes the same
  relation. `equal`, hash-table keys and `catch` tags are unchanged; they use
  `PartialEq for LispVal`. Previously `(eq "ab" (concat "a" "b"))` and
  `(eq (make-error "m" nil) (make-error "m" nil))` were `T`; they are now
  `NIL` unless both sides are the same object. The relation lives in one
  function, `lisp_eq` (src/lib.rs), used by `BuiltinFunc::Eq`;
  `LispVal::Fexpr` is now `Shared<Fexpr>` (not `Box`), so cloning a fexpr no
  longer creates a new object, and `fork_world` memoizes closures, fexprs,
  vaus, wrapped/unwrapped handles, structs and errors by pointer, so two
  names for one object stay `eq` in every `with_stdlib()` environment.
  KERNEL.md Part IV specifies the new relation. As a migration aid, `lamedh --check` now warns
  (`eq-string-literal`) on an `(eq a b)`/`(eql a b)` call whose operand is a
  string literal (see docs/check.md).
  Lean Lamedh (`lean/`, `skin/`) has the same relation, and `$atom-equal`.

- **Breaking: struct identity survives the typed (JIT) membrane (#816).** A
  record copied into compiled code is remembered (struct arena word -> the
  caller's own `LispVal`), and a struct word read back maps to that same value,
  so `(eq p (f p))` is `T` on every tier when compiled `f` returns its record
  argument — directly, inside a returned list/pair/array/struct, or read
  out of a written-back array of records. A record built inside typed code
  stays a new object (`eq` NIL). So does a record that typed code changed with
  `set-NAME-FIELD` or a store into an array field: the caller's record is
  not touched and the changed one comes back as a new record.
  Origins are recorded only for functions whose
  return type mentions a struct or whose array parameters hold structs.
  This also fixes a silent loss: a compiled function's stores into an array of
  records now reach the caller's array. Such a call now copies the array both
  ways, so it costs more than before.
  `Value::Struct` in the Rust API changed from a tuple variant to
  `Value::Struct { fields, origin }`.

- **New builtin `$atom-equal`; `equal`'s atom case uses it instead of `eq` (#816).**
  `$atom-equal` compares two values with `PartialEq for LispVal` when neither
  is a cons (pointer identity for two conses, exactly as `eq`'s cons arm),
  and never calls `eq`, so `equal` keeps its meaning when `eq` becomes
  pointer identity. Ports without the builtin fall back to defining
  `$atom-equal` as `eq`. No behavior change, except that redefining `eq`
  no longer affects `equal`. `deftest` and `undefrule`
  now find an existing name with `equal`, so a string name will keep working.

- **New function `equalp` (lib/21-cl-compat.lisp, #816).** CL `equalp`:
  like `equal`, but numbers of any types compare with `=` (so
  `(equalp 1 1.0)` is `T`), and characters and strings compare ignoring ASCII
  case only (`"É"` and `"é"` differ; a string is never `equalp` to an array of
  characters). Two conses match on cars and cdrs; two arrays, plain or typed
  in any mix, on length and elements; two hash tables on keys (looked up as
  the table does) and values — a key stored as `NIL` still counts as
  present; two records of the same brand on fields in order; two condition
  values on message (`equal`) and data (`equalp`). `eq` is tested first, so a
  shared object costs nothing, and other atom pairs fall back to `equal`
  (NaN is `equalp` to itself; closures compare as `equal` does). The cdr and
  element walks are loops, so a proper list or array of a million elements
  compares without growing the stack or hitting the recursion limit.
  Not breaking, except for a program that defines its own `equalp`.

- **`vau` operands parameters may be trees (#776).** `(vau (TREE env) body...)`
  destructures the unevaluated operand list in lambda-list style: a list of
  trees matches item by item, `&rest s` or a dotted tail `. s` binds the rest,
  `()` matches no operands, and `#ignore` matches and binds nothing. Trees may
  nest up to 1000 deep. Duplicate binders, a tree that is not well formed, and a
  symbol that a parameter list may not bind are definition-time errors. A call
  whose operands do not fit is an error naming the operative, and binds
  nothing. `defvau`, `vaulet`, `apply`, `funcall`, `mapcar` and `wrap` accept
  trees. The elaborator (`lib/48-elaborate.lisp`) reports a tree as
  `unsupported form`, since Core `vau` takes two symbols. KERNEL.md Part VI,
  the manual (section 5.10) and the `vau` help entry specify the tree.
  - **Breaking (Lisp):** `see-source` of a `vau` now returns a valid form,
    `(VAU (OPS ENV) body...)` for a symbol and `(VAU (TREE ENV) body...)` for
    a tree, where it returned `(VAU OPS ENV body...)`. Code that reads the
    old shape must read the new one. `describe` prints a tree as written.
  - **Breaking (Rust embedders):** `Vau` has a new public field,
    `operands_tree: Option<Shared<ParamTree>>` (`None` for a symbol). `Vau`
    literals must set it, and the new `ParamTree` type is public.
  - Lean Lamedh (`lean/`, `skin/`) accepts the same trees, with the same error
    messages, fuel cost and `describe` text. Its `vau` now also refuses `T`, a
    keyword or an `&` word as a parameter, as the reference does.
  - `see-source` works in Lean Lamedh, for functions, macros, fexprs and `vau`
    operatives, with the reference's messages, tree layout and fuel cost. It
    returned `()` for everything. The library that reads sources (the call
    graph, `pure-p`, `hm-see-type`) now gives the reference's answers there. Two
    functions written alike in one environment are `equal`.

- **Tier-differential battery under the FUZZ gate (#813).** Test only.
  `tests/brutal_correctness.rs` runs each generated int64 program in 24
  configurations (interpreted `defun`, compiled `defun`, `defun*` or
  `defun-typed`; with or without a fuel budget; unoptimized, `optimize` or
  `optimize-form`) and requires one value or error, checked against an
  independent oracle, and one `OVERFLOW` flag.

- **A compiled function that signals stops there, and keeps what it did before (#1125, #1126).**
  An integer `/`, `mod` or `remainder` by zero in compiled code used to
  substitute 0 and run on, so a later operation could still set `OVERFLOW`. It
  now stops the function at once, as an index out of range already did; so do a
  zero `for` step, a `code-char` outside the typed range and an array size out
  of range. Array stores and the `OVERFLOW` flag from before the error are no
  longer lost when the call fails, with or without a fuel budget. Both now
  match the interpreter.
  **Breaking** for Rust embedders: `Jit::call`, `Jit::call_by_id`,
  `Jit::call_lisp`, `Jit::call_with_array_writeback` and `Jit::trace_call`
  return `Err("Division by zero")` instead of a value computed with 0, and
  `JitEntry::Entered` carries an `EnteredResult`, whose `JitFailure` error
  holds the message, the array write-back and the flags. A raw native entry
  (`NativeFnHandle::call_words`) returns 0 when the call failed, and
  `last_error` names the error even if an earlier operation overflowed.

- **`current-environment` reuses binding symbols and skips hidden values (#1103).**
  A single visible-binding walk now applies child shadowing before cloning,
  avoiding recursive parent-map construction and clones of shadowed values.
  `current-environment` sorts those existing symbols by name and inserts them
  directly instead of cloning every name and re-interning it; uninterned
  binding keys therefore keep their identity, and a gensym binding is no longer
  filed under the interned symbol of the same name. The public `all_bindings()`
  name-keyed API is preserved. Producing an owned snapshot still shallow-clones
  each visible `LispVal` handle, and the documented name ordering remains
  O(n log n).

- **`substring` slices UTF-8 directly instead of collecting characters (#1097).**
  The builtin no longer allocates a `Vec<char>` proportional to the source
  string. `char_indices` lookups locate the requested byte offsets and stop at
  the requested indices, so a small prefix no longer scans the whole source;
  omitted and out-of-range indices still scan as far as clamping requires.
  Only the returned substring is allocated. Indexing remains by Unicode code
  point, and clamping and error behavior are unchanged.

- **`append` borrows elements while rebuilding its result (#1096).** The
  builtin now collects `&LispVal` references in a `SmallVec` instead of
  cloning every element into an owned `Vec`. Appends of up to 16 elements
  need no temporary heap allocation; larger appends retain pointer-sized
  reverse-traversal storage, which is required to rebuild an immutable spine
  iteratively, but halve the temporary buffer size. Elements are cloned only
  when result cells are built. The last argument is still shared as the tail,
  and validation order and errors are unchanged.

- **Variable resolution reuses its symbol-table lookup (#1098).**
  `Environment::resolve` now canonicalizes a foreign symbol under one table
  read guard and reuses that canonical symbol for a root in the same
  namespace, instead of borrowing and searching the table again. The common
  canonical-symbol path is unchanged, and roots in a different namespace
  still take their own guard. No observable change.

- Redefining a standard form (a builtin operator or a special-form name) now
  prints a warning on stderr: `Redefining standard forms will cause surprising
  and probably buggy behavior`. The definition still takes effect. `optimize`
  assumes these names keep their meaning while the form runs; that defect stays
  open (#1116).

- **A list used as a hash key is walked once (#1092).** A cons cell keeps the
  hash of its structure from the first time it is asked for, so hashing the
  same list again in `gethash`, `sethash` or `hash-code` takes constant time
  (under a fuel budget the key is still walked to price the call),
  and hashing a long list no longer recurses once per element. Matching a key
  against an `EQUAL` list built separately still compares the two element by
  element. Each cons cell grows by 8 bytes. `hash-code` of a list returns a different number
  than before; `EQUAL` values still hash alike. **Breaking** for Rust
  embedders that write `ConsCell` literals: build cells with `LispVal::cons`.

- **String builtins borrow instead of clone (#1093).** The `get_str` helper in
  `apply_string_lib` now returns `&str` instead of `String`, eliminating a full
  heap allocation on every string builtin call (`string-length*`, `substring`,
  `char-code`, `string->number`, `string-casefold*`, `string-upcase*`,
  `string-downcase*`, `string->list*`, `string-split*`, `string-join*`,
  `string->utf8*`). Operations that genuinely need ownership (building a new
  string) still allocate, but read-only operations no longer copy. No
  observable change.

- **`concat` performs a single copy instead of two (#1094).** The builtin now
  computes the total length, allocates the result once with
  `String::with_capacity`, and copies each argument's bytes directly. The
  previous implementation cloned every argument into a temporary `Vec<String>`
  and then called `.concat()`, copying all data twice. No observable change.

- **Iterating a hash table or property list takes linear time (#1091).**
  `keys` and its relatives no longer sort the entries, or hash a key, on every
  call. Order, lookup, insertion and removal behave as before.

- **Breaking: there is one standard startup, the Prelude (#813).** `lamedh` and
  Lean Lamedh no longer load records, modules, variants or the type table at
  startup. Add the `require` before using these names:
  - `(require 'condensation)`: `defrecord`, `derive`, `edit!`, `deflaw`,
    `example`, `check-file!`, the `condense-...` and `sexpr-...` functions.
  - `(require 'variants)`: `defvariant`, `variant-case`, `variant-of`,
    `variant-ctors`, `option-of`, `option-map`, `option-then`, `unwrap-option`,
    `unwrap-or`, `unwrap-result`, `result-or`, `result-map`, `result-then`,
    `try-call`, and the Option and Result constructors `some`, `none`, `ok`
    and `err`.
  - `(require 'modules)`: `defmodule`, `with-module`, `import`, `module-...`.
  - `(require 'types)`: the declared types of builtins that `see-type` reads.

  The dispatch protocols are in the Prelude: `defprotocol`, `definstance`,
  `implements!`, `implements-p`, and `length`, `map`, `for-each`, `filter`,
  `ref`, `put!` and `copy`. `(require 'protocols)` still works and does
  nothing, so it no longer brings in `variants` or `modules` as a side effect;
  `(require-reload 'protocols)` reports an unknown module. New: `prelude` is a library name
  (`--naked --library prelude`). `--prelude` is now the default and still
  accepted; it now includes the portable checker. The Rust `with_core` and
  `with_stdlib` constructors are unchanged, as are `--mcp` and the WebAssembly
  playground.

- **Lean Lamedh writes, lists and deletes files and has a clock (#1017).**
  `write-file`, `directory-p`, `directory-files`, `create-directory`,
  `delete-file` and `monotonic-micros` work as in Rust, with the same
  capabilities and fuel prices, so `write-sexpr-file` and `time` work. Files,
  standard input and the clock are now requests that the machine makes of its
  runner: a form is no longer evaluated again for each file it reads, and a
  file that was rewritten is read anew. Threads are not modelled (#1112).

- **Lean Lamedh has `float32` (#1017, #425).** Literals such as `1.5f0`,
  `float32`, `float32p`, arithmetic that rounds to binary32 and
  `(typed-array n 'float32)` behave as in Rust. Core gains a `float32` value.
- **Lean Lamedh has `describe` and `current-environment` (#1017).** Core gains
  `$function-info`, `$env-bindings` and `$env-table`. A docstring given to
  `defmacro`, `defexpr`, `defvar` or `defdynamic` is now kept there.
- **New code costs its size under a fuel budget (#809).** A form costs a unit for
  each cons when it enters: at the top level, through `eval`, or as the expansion
  of a macro. The expander's work and the size of the expansion are paid for
  once, by the code that contains the call. **Breaking:** small budgets that
  cover `eval` or a whole top-level form may run out, and `step-count` gives
  larger counts. `defun`, `defmacro` and `defexpr` now cost 2 units at each
  evaluation; `defun` cost about 70.
- **A round of a `for` or `dotimes` loop with no body costs 1 unit (#809).** It
  cost nothing, so such a loop ran on under any budget.
- **The SBCL host fences fuel as the Rust host does (#809).** Exhaustion could be
  caught inside its fence, and the code then ran on without a budget. Now only
  the code outside the fence sees it. A nested fence leaves its caller 1/64,
  cleanup forms get at most 256 units, a child's fuel comes from its parent, and
  compiled code no longer runs uncounted under a budget. `kernel-fuel-set!`
  returns the previous count and rejects anything but a non-negative integer or
  `nil`.
- **The SBCL host charges the prices of `docs/fuel.md` (#809).** Primitives,
  `quasiquote`, `&rest` lists and `catch` tags cost their size there too, new code
  costs its size when it enters, and a definition costs 2 units. It paid 1 unit for
  each step, whatever the step did. `sort` compares in the order that `docs/fuel.md`
  fixes, and `catch` compares tags by value, as in the Rust host. **Breaking** for
  small budgets there. Macros are still expanded, and paid for, at each evaluation.
  An integer over 64 bits, which only this host has, costs its size. An error
  message there shows at most 60 characters of a value, as in the Rust host.
- **Lean Lamedh has fuel (#809).** `with-fuel`, `kernel-fuel-set!`,
  `kernel-fuel-remaining` and the budget rules F2 to F6 of `docs/fuel.md` work there,
  and a step costs what it costs in the Rust host. `capability-mask-allows-p` is new there, and the body of a
  `vau` is expanded once, with the code around it.
- **Lean Lamedh charges the prices of `docs/fuel.md` (#809).** Builtins cost their
  size there too, new code costs its size when it enters, and a definition costs 2
  units, so a program under a budget stops where it stops in the Rust host.
  `lean/README.md` lists the counts that can still differ. A macro call among the
  operands of an operative is now expanded with the code around it there too.
- **Exhaustion inside a cleanup form of `unwind-protect` ends the fence (#809).**
  If the budget ran out there after the body had ended, the Rust and Lean hosts
  discarded it as they discard an error, and the code went on, on the cleanup
  allowance. In the SBCL and assembly hosts an error, a `throw` or another exit out of
  a cleanup form no longer replaces the outcome of the body, and no longer stops
  the forms after it, as `KERNEL.md` says.
- **The assembly host has fuel (#809).** `with-fuel`, `kernel-fuel-set!`,
  `kernel-fuel-remaining` and the price list of `docs/fuel.md` work there.
  `lamedh-asm/README.md` lists what can still differ. Without a budget, code that
  mostly calls functions runs about 6 to 13% slower.
- **The assembly host agrees with the Rust host in more places (#809).** `delete`
  removes only the first match, `plist` lists entries in the order they were
  added, `sort` compares in the order that `docs/fuel.md` fixes, `dotimes` takes a
  result form, a documentation string in a `defun` is not part of its body, and
  `expt` with a large exponent no longer recurses once per unit. A
  cleanup form of `unwind-protect` that signals an error is not run again.
  `go` and `return` out of `handler-case`, `catch` or `unwind-protect` remove the
  handler and run the cleanup, and no longer spoil the arguments of a call around
  the `prog`. `nth` and `nthcdr` with a negative index return `()`, `record-ref`
  of a field that does not exist signals an error, and integer division is right
  for dividends near the ends of the fixnum range; before, each of these
  could run forever.
  `prog` variables start as `()`, a `prog` can have any number of labels, `go`s and
  `return`s, `go` to a missing label signals an error, and 65536 handlers can be
  open at once instead of 256.
  **Breaking** there: names that start with `$` in its prelude, except those the
  Rust host has too, cannot be used by a program.
- **In Lean Lamedh, `macroexpand` expands one step, and sees the macros of its
  caller (#809).** It expanded until no macro call was left, and saw only global
  macros. `defstruct-typed` defines its functions where it is evaluated, not
  globally, and `declare-type!` returns the type, as in the Rust host.
- **In Lean Lamedh, an error in a cleanup form of `unwind-protect` does not stop the
  cleanup forms after it (#809).**
- **Under a fuel budget, running a form again takes no time for the parts it does
  not reach (#809).** `or`, `catch`, `let` and others split the whole form each
  time, and `macro`, `fexpr`, `vau`, `defmacro` and a `lambda` in a tree-walked
  form compiled their body each time, for no charge. The parts and the compiled
  body are now kept. Each eight parameters or `prog` variables cost a unit, and
  each value in a quoted `define` costs its size, as `eval` of it does. A `prog` of more than eight parts that runs under a budget reports a duplicate
  label once. **Breaking** for Rust embedders: `Code::MakeLambda` has `body` in
  place of `body_forms`, and `Code::MakeOperative` and `Code::Deferred` are new.
- **Breaking: a top-level form, and the form given to `eval`, is always
  elaborated as a whole before it runs (#809).** `KERNEL.md` says so (#814), but
  parts of a form without a macro call were elaborated one by one as they ran.
  In `(catch 'a (defdynamic *u* 1) (let ((*u* 2)) (f)))` the `let` now binds
  `*u*` lexically, as it did inside a `defun`; put the `defdynamic` in a form of
  its own. The forms of a top-level `progn` still count as separate forms.
  `(quote a b)` and `(define (...) x)` are errors inside a `defun` too.
- **Breaking: the body of a `macro`, `fexpr`, `vau`, `defmacro` or `defexpr` form
  is elaborated once, with the code around it, as that of a `lambda` is (#809).**
  It was elaborated again each time the form ran, so a macro call in it could
  expand differently each time.

- **A typed function redefined with another number of parameters makes its
  callers stale (#1070).** They used to run on, with 0 for the missing arguments,
  and return a wrong value. They now signal the error that a changed parameter
  type gives. The same holds for a `defstruct-typed` with other fields.
  `declare-typed` with another signature for a defined function takes its body
  away. It used to keep the old body, and a call could end the process.
- **`case` works in a program that defines its own `member` (#1071).**

- **Lean Lamedh has `sin`, `cos`, `tan`, `exp`, `log`, `float-equal`,
  `float-lessp`, `float-greaterp` and `expt` with a float exponent (#1017).**
  The transcendental ones are the host's C library, as in Rust. `float32` is
  still missing. Rust behavior is unchanged.

- **Typed functions cost what their source costs under a fuel budget (#809).**
  A call of a compiled `defun`, `defun*` or `defun-typed` function now runs its
  Lisp source while a budget is armed. Before, a typed function was charged once
  per call and per loop round, about 1/14 of that, and its array operations were
  free. **Breaking:** a budget that was tuned for a `defun-typed` or `defun*`
  function may now run out.
  - `defun-typed` works inside a fence. It used to signal an error. Nothing is
    compiled while a budget is armed; the first call after it compiles.
  - `defun-typed`, `defun*`, `declare-typed` and `defstruct-typed` cost the size
    of the form at each evaluation, for checking its types.
  - An array, list or record passed from untyped code to a typed function costs
    its size.
  - A tail call of a compiled function is a tail call under a budget too. A long
    recursion used to reach the recursion limit there.
  - A typed function that calls a `defstruct-typed` setter signals an error under
    a budget.

- **Lean Lamedh has `read` (#1017)**: a datum from a line of standard input,
  under the `IO` capability. Rust behavior is unchanged.

- **Lean Lamedh has `read-all-positioned` (#1017)**, so `sgrep-file` can find
  lines. Rust behavior is unchanged.

- **`keys` and `plist` return entries in the order they were added (#809).**
  The order used to differ from run to run. Replacing a value keeps the key's
  place; a key that is removed and added again goes to the end. The table that
  `current-environment` returns lists its names alphabetically. Under a fuel
  budget, a variable lookup now costs 1 for each environment made by
  `(make-environment parent)` that it passes. **Breaking** for Rust embedders:
  `LispVal::HashTable` and `Symbol::plist` hold a `lamedh::ordered::OrderedMap`
  instead of a `std::collections::HashMap`, with the same method names for the
  common operations.

- **Lean Lamedh has `optimize` (#1017)**, the source rewrite of
  `src/optimizer.rs` written in Lamedh. Rust behavior is unchanged.

- **Lean Lamedh has host features (#1049).** It reads `#+` and `#-`, has
  `(host-features)`, and `(require 'host)` gives `host-case`. It names itself
  `lean`.

- **Library macros no longer pick up the caller's local names (#794, #774).**
  A parameter called `member`, `cons` or `car` used to break `case`,
  `typecase`, `dolist`, `dotimes`, `push`, `pop`, `incf`, `decf`, `setf` and
  `ignore-errors`
  inside its scope. Their expansions now name `$hyg-` aliases, which the type
  checkers read as the plain names, so inferred types are unchanged. Redefining
  one of those functions globally no longer changes what the macros do.
  `$and`, `$or` and `$sequence` iterate instead of re-entering by name, so they
  also no longer use one `eval` frame per operand.
- **Lean `substring` clamps both bounds before it compares them (#1017)**, as
  Rust does: `(substring "" 1 0)` is `""`, not an error.

- **Lean Lamedh has regular expressions (#1017).** The twelve `regex-*`
  builtins are written in Lamedh (`skin/regex.lisp`), a parser and a Pike VM,
  so matching stays linear in the text. The syntax is a subset of Rust's: POSIX
  and Unicode classes, class set operations, the `x` flag, and `\d`, `\w`,
  `\b` or `(?i)` on a character outside ASCII are errors, never different
  answers. Rust behavior is unchanged.

- **Lean Lamedh is faster (#1022).** The runner copied the whole store at each
  top-level form; it no longer does, and the primitives that evaluated forms
  use most are looked up first. Loading the world takes 1.7 s instead of 2.6 s.
  Every example that runs finishes within 30 s except `n-queens` (35 to 50 s,
  depending on the machine).
- **Breaking: a plain `defun` no longer changes its answer when it compiles
  code that makes an array or calls `code-char` (#1062).** A compiled function
  read `0` from a slot of a new array that was never stored; it now returns
  `()`, or signals the interpreter's error if it computes with the slot. A
  plain `defun`, `defun*` or typed island that makes an array compiles only if
  its first use of the array is a complete fill: a `dotimes` or `for` over the
  size that stores at its variable in every pass, or a store at each index of a
  literal size. Other functions that make arrays run interpreted, and are
  slower for it; `explain-compile` says why. A `defun-typed` that calls such a
  function no longer compiles: make the callee a `defun-typed` too.
  Compiled `(code-char n)` returned a character; it is the one-character string
  again, for every code point, and the type checkers say `string`.
  `defun-typed` keeps its own rules: an unset slot is 0, and `code-char` gives
  a `char`.

- **The `net-tls` cargo feature compiles again (#1032).**

- **Performance: a request on a reused HTTP connection no longer takes an
  extra 40 ms or so (#984).** TCP streams now set `TCP_NODELAY`, so a second
  small write goes out at once instead of waiting for the peer to acknowledge
  the first, and `http` writes each message head in one piece. TCP reads are
  buffered, so reading a line no longer costs a syscall per byte. Writes are
  not buffered: nothing needs a flush that did not need one before. A program
  that makes many small writes now sends many small packets; join them first
  if that matters.

- **Lean Lamedh gains builtins that Rust has (#1017).** `define`, `defun*`,
  `explode`, `implode`, `maknam`, `index`, `plist`, `evlis`, `evcon`,
  `hash-code`, `set-bang`, `extension-type`, `features`, `sexpr-rename`,
  `read-string`, the `array-` arithmetic, `array-fetch*`, `array-store*`, the
  three UTF-8 conversions, `+host-traits+` and `+numeric-precision-model+`.
  They are written in Lamedh (`skin/parity.lisp`); Core gains only
  `$intern-exact`, a symbol whose name keeps its case. With `sexpr-rename` the
  `shell`, `match`, `text`, `mime` and `regex` library files load. A property
  list now keeps a string indicator as written. Rust behavior is unchanged.

- **A program can read the host's feature list, and `host-case` chooses code
  by it (#1049).** `(host-features)` returns the names that `#+` and `#-`
  test. The Rust host now names the implementation, operating system,
  architecture and compiled-in facilities (`lamedh`, `linux`, `unix`,
  `x86-64`, `threads`, `sockets`, ...), so a `#+linux` form that was skipped
  before is now read. `(require 'host)` adds `host-case` and
  `host-feature-p`, for programs and the optional library. Rust only.

- **The Core elaborator takes `while`, `for`, `function`, quasiquote and
  `defmacro` (#811).** `(require 'elaborate)` turns them into Core terms that
  `core-eval` runs. A macro used in the same form that defines it is refused
  too. `core-eval` now runs a call in tail position to a Core closure in
  constant stack.

- **The Core elaborator takes `fexpr` and `defexpr` (#811).** `(fexpr (P...)
  body...)` elaborates to a `vau` whose environment parameter is `#ignore`:
  the body runs in a fresh child of the definition environment and cannot
  reach the caller's. One parameter binds the whole unevaluated operand
  list; any other number of parameters requires exactly that many operands,
  checked before anything is bound with the reference's own error
  (`fexpr: expected N arguments, got M`), and binds each parameter to a
  `car`/`cdr` chain of the operand list. `defexpr` is the root-frame
  definition of that `vau` (docstring checked and dropped, as `def`'s);
  off the root it is `unsupported form`, as `def` is. `macro` stays
  `unsupported form`: Core has no macro value. The operand symbol the derived
  `vau` binds is a fresh uninterned symbol, so no name in the body can capture
  it. A fexpr of other than one parameter uses the host's `length`, `concat`
  and `prin1-to-string` to word the arity error, so its term is outside the
  D3 Core subset; the one-parameter fexpr is not. The printed form, `describe`
  and `see-source` of the derived value show a `vau`, not a `fexpr`, and a
  named call's arity error names `fexpr`, not the called symbol.

- **`wrap`, `unwrap` and `#ignore`; tail calls through `eval`, `funcall` and
  `apply` (#776).** `(wrap operative)` makes a function that evaluates its
  operands and gives the operative the list of the values; `(unwrap f)` makes
  the operative that applies `f` to its operands as they are; each undoes the
  other. The second parameter of a `vau` may be the marker `#ignore`, which
  binds nothing. `wrap` accepts an operative that receives its caller's
  environment only as `(wrap operative :read)`. `funcall`, `mapcar` and the
  other functions that call their argument accept a fexpr or `vau` and give it
  the values as its operands, as `apply` did; `funcall` of one was an error.
  `(eval form env)`, `(funcall f ...)` and `(apply f args)` in a tail position
  are now tail calls, so a loop through `$if` or `funcall` no longer reaches
  the recursion limit. `eval` of one argument stays a non-tail call. The SBCL
  and assembly hosts do not have these yet.
- **Lean Lamedh has `wrap`, `unwrap` and `#ignore` (#776).** They answer as in
  Rust, with the same messages. `funcall`, `apply`, `mapcar`, `maplist` and
  `sort` accept an operative there too and give it the caller's environment.
  `evcon` and `evlis` are functions, so they can be passed to those. The laws
  of `wrap` and `unwrap` are now proved of the evaluator itself, and the proof
  that tail calls take no stack covers operatives applied to values and `eval`
  in a given environment. Rust behavior is unchanged, except that the `elaborate` library puts programs with
  `#ignore` in the Core subset.
- **Breaking: the option helper `unwrap` is now `unwrap-option` (#776).** The
  name `unwrap` belongs to the inverse of `wrap`. Replace `(unwrap opt)` with
  `(unwrap-option opt)`; `unwrap-or` and `unwrap-result` are unchanged. Rust
  embedders: `LispVal::Vau` holds a `Shared<Vau>` (was `Box<Vau>`), and
  `LispVal` gains `Wrapped` and `Unwrapped`.

- **Breaking: a macro call is expanded when the code around it is defined
  (#814).** Evaluating a `defun` or `lambda` expands every macro call in its
  body, branches that never run included, and a top-level form or the argument
  of `eval` is expanded as a whole before it runs. Until now a call expanded
  when it first ran, and calls inside forms the compiler leaves alone, such as
  `prog` and `handler-case`, expanded on every run. What this changes:
  - A macro body that reads a global, prints or counts does so once, at the
    definition.
  - A function that calls a macro defined after it now fails with an error
    that names the macro. Define the macro first; `lamedh --check` reports
    such calls as `macro-before-definition`. The forms of a top-level `progn`
    are still expanded one after the other.
  - Redefining a macro still reaches the functions that use it: they expand
    again at their next call.
  - A call inside a function no longer pays for expansion, in steps or time.
    Defining code costs more: the default world starts in about 43 ms instead
    of 31 ms, and `eval` of a small list built at run time is up to 40% slower.

  Rust embedders: `Code::Call` has no `expansion` field, `Code::MacroCall` and
  `MacroSite` replace `CachedExpansion`, and `LispVal` gains `Code`, which
  appears only inside code the evaluator has prepared.
- **Lean Lamedh expands macros at definition too (#814).** When a call
  expands, what a redefinition does, and the error for a macro defined after
  its caller are as in Rust. The world loads in 1.8 s instead of 1.6 s, and
  `eval` of a small list built at run time is up to 60% slower. The SBCL and
  assembly hosts still expand a call when it runs.

- **Breaking: `let` binds in parallel in compiled code (#789).** The typed
  elaborator bound `let` like `let*`, so in a compiled function an initializer
  that read a name rebound earlier in the same `let` got the new value:
  `(let ((a b) (b a)) (- a b))` was always 0, and a Fibonacci step returned 512
  instead of 55. `defun` compiles by default, so no annotation was needed to
  hit it. Every initializer now sees only the scope outside the `let`, as the
  interpreter and KERNEL.md have it. A `defun-typed` body whose `let` relied on
  the old order is now an unbound-variable error; use `let*`. `let-typed` still
  binds sequentially. The type checkers, native and portable (`hm-check-*`,
  typed islands), follow the same rule, so some inferred types change:
  `(defun f (x) (let ((x 1) (y x)) (+ y 1)))` is now `(-> (INT64) INT64)`.
- **Breaking: the type checkers no longer accept five kinds of ill-typed
  program (#792).** Both checkers, native and portable, answered `CHECKED` with
  a specific type for functions that fail with a type error when called. Now:
  - A variant is not accepted where one of its constructors is required:
    `(Circle-r s)` on a `shape`, or `(Some-value x)` on an `option`, is a
    `TYPE-ERROR`. Constructors of one variant meet at the variant in `if`,
    `cond`, `case`, `list`, `cons` and `append`, so `(if c (Square 3) (Circle 1))`
    is a `shape`, and `(if c (some 5) (none))` is `(option int64)`, not
    `(some int64)`. A parameter that meets one constructor takes the whole
    variant where the body allows it.
  - A record passed through a row-typed function keeps its brand.
  - `setq` is checked. A variable assigned values of different types, or one
    that an `eval` or an operative in its scope may assign, is `any`. (An
    `eval` reached through another name is not recognized.)
  - One unknown value makes the whole array it is stored in, or the parameter
    of the function that calls itself with it, `any`.
  - An unknown type stays `any` in the result instead of becoming a type
    variable the caller may choose. More functions therefore return `any`.
  - A type variable used in arithmetic or comparison stands for a number. The
    scheme says so: `(defun add (x y) (+ x y))` is
    `(FORALL (A) (-> (A A) A) (NUM A))`. `declare-type!` accepts the same form.
    Code that reads schemes may see this fourth element.

  Compiled code and `defun-typed` are unaffected.
- **Breaking: the type checkers read an operand as code only where it is code
  (#775, #793).** `see-type`, `check-type`, `defun*` and the portable
  `hm-check-*` checked every operand of every call as if it were evaluated once
  in the caller's scope. Correct programs were rejected, and a macro that binds
  a variable could get a false `CHECKED`. Now a call to a macro, fexpr or `vau`
  operative without a rule of its own, and a call through a computed operator
  such as `((lambda (x) x) 1)` or a local variable (unless it is named like a
  form the checkers have a rule for), has type `any`; operands of
  the first group are not checked at all, because macros are not expanded.
  `lambda`, `for`, `dotimes`, `dolist`, `prog` and `handler-case` bind their
  variables, and only the unquoted parts of a quasiquote are checked.
  `(list 1 "s")` is `(list any)` instead of a type error, and `(min 1 2.0)` is
  `float64`. So some verdicts change from `TYPE-ERROR` to `CHECKED`, and some
  types become `any`. `hm-verdict` on a compiled function says so instead of
  "variadic". Compiled code and `defun-typed` are unaffected.

- **Breaking: the source optimizer no longer changes what a program does
  (#786, #787, #788).** `optimize` and `optimize-form` rewrite only forms in
  evaluation positions: operands of macros, fexprs, operatives and unknown or
  locally bound operators, `case` data, quasiquote and quoted data are left as
  written. `let` bindings are removed or inlined only where evaluation count,
  order, scope, dynamic bindings and errors are preserved. The `append-nil`
  rule is gone; the rules skip locally shadowed operators; `progn` keeps forms
  that can signal; `(+ x 0)`, `(* x 1)` and `(* x 0)` are simplified only for
  `INT64` parameters of `defun-typed`. Many forms that used to be rewritten now
  come back unchanged. `apply-rules` visits only evaluation positions.
  `opt-total-p` is new; `count-refs`, `count-refs-open`, `opt-mutated-p`,
  `opt-pass-let`, `opt-pass-if`, `opt-pass-progn` and `opt-collapse-single-binding`
  are removed.

- **Lean Lamedh runs real programs (#1017, #1018, #1019).** `lamedh-core-ref
  --run FILE...` evaluates surface source, and `skin/lamedh FILE` runs a
  program in the default world: `skin/skin.lisp` defines the surface forms and
  builtins over Lamedh Core, and the 22 core library files load unmodified.
  44 of the 55 programs in `examples/` give Rust's stdout and exit status, and
  138 of the 145 conformance cases pass from source; the other seven are about
  fuel (#809). `conformance/ports/skin-known-divergences.txt` lists each
  difference with an issue, and CI fails on any new one. Core gains
  characters, binary64 floats (exact integer arithmetic, so results can be
  proved), strings, hash tables, arrays, typed arrays, records, integer
  division and bits, output, and `eval` of `setq`, `function` and
  `handler-case`. Not supported: `float32` and transcendental functions
  (#1019). Rust behavior is unchanged.
- **Lean Lamedh: modules, files and typed definitions (#1021).** `require`
  loads the optional library modules, `read-file`, `file-exists-p` and
  `read-string` work, `with-capabilities` takes a computed list,
  `check-type` of a form (by the portable checker) and
  `defun-typed` (which defines the untyped function) and `exit`
  (an error inside a fence, as in Rust) are defined.
  `skin/lamedh FILE [ARG...]` now passes the arguments after the program as
  `*ARGV*` instead of loading them as further files. Still unsupported: the
  native compiler (`explain-compile`), fuel, sockets, and the host builtins
  that write, list or load files, run a shell or call the operating system. 48 of the 54
  programs in `examples/` now give Rust's stdout and exit status.
- **`with-module` qualifies names inside `quasiquote` (#795).** A call under
  `,` or `,@` now reaches the module's own function; before, it was unbound, or
  silently took a global of the same name. In the body of a macro or operative
  the template's own symbols are qualified too, so an expansion can call the
  module's private functions. Quoted data is unchanged. **Breaking:** in such a
  template a symbol used as data, such as a `case` key or a `match` literal, is
  qualified too if the module defines that name; write it under `'`, or unquote
  a quoted value. `sexpr-rename` takes an optional list of template heads.
- **Lean Lamedh has dynamic variables, so restarts work (#1020).**
  `defdynamic`/`defvar` names are bound dynamically by `let`, `let*`,
  parameters, `prog` and `for`, and `lib/16-conditions.lisp` restarts run. A
  form is translated when it runs, which differs from Rust in two cases: a
  `let` outside a call argument does not see a `defdynamic` in the same
  top-level form, and a binding form inside a call argument of older code does
  see a later one.
- **Breaking: `rplaca`, `rplacd`, `nconc`, `nreverse` and `attrib` are removed
  (#817).** Their names promise to change a list in place, and cons cells are
  immutable, so none of them ever did: `(rplaca x 9)` left `x` as it was. A
  call is now an error that names the replacement, and `lamedh --check`
  reports a direct call. Replace `(rplaca x v)` with `(cons v (cdr x))`,
  `(rplacd x v)` with `(cons (car x) v)`, `nconc` with `append` and `nreverse`
  with `reverse`, and keep the value. `(attrib x e)` returned `e` and changed
  nothing; use `append`. `mapcon` is unchanged. A program may define the names
  itself. The SBCL and assembly hosts drop them too, and KERNEL.md Part XII no
  longer lets a host bind them. Rust embedders: `BuiltinFunc::Rplaca` and
  `BuiltinFunc::Rplacd` are gone.
- **A closed stdout pipe no longer panics the interpreter (#767).** In
  `lamedh ... | head -1`, printing forms now signal an ordinary error that
  `handler-case` and `errorset` can trap, and the CLI ends quietly with status
  141 when nothing does (was a Rust panic, status 101). Rust embedders get
  `lamedh::is_stdout_broken_pipe` to recognise it. A closed stderr no longer
  panics either. The printing builtins now write to the process's stdout
  directly, so a Rust embedder's `cargo test` no longer captures their output.

- **Breaking: a dynamic declaration governs only code elaborated after it
  (#800, #819, #1007).** `defdynamic`/`defvar` no longer changes definitions
  that already exist. Their `let` bindings, parameters and references stay
  lexical on every call path, closures included:
  `(defun mkx (x) (lambda () x))`, `(setq g (mkx 10))`,
  `(defdynamic x 99)`, `(funcall g)` returns `10` (was `99`). This fixes
  compiled code that bound a name lexically and read it dynamically, so a
  user `(defvar n 0)` broke `char-at`. The rule also holds inside forms the
  compiler does not handle (`quasiquote`, `catch`, `prog`, ...). `eval` with
  an explicit environment keeps that environment's view. `eval` and `evlis`
  with one argument, and `load-file`, see every declaration made when they
  run. Macro, fexpr and vau bodies are now
  compiled at definition. A program that expects the old behaviour must
  proclaim before it defines. The SBCL port keeps the old rule (#1009).
  Rust embedders: `Symbol` gains `proclaimed_at`; `Lambda`, `Fexpr`, `Macro`
  and `Vau` gain `compiled`, `dynamic_params` and `elaborated_at`.

- **Breaking: under a fuel budget, builtins cost by the size of their data
  (#809).** `docs/fuel.md` lists the price of each. `(spaces 50000000)`,
  `(array 10000000)`, comparing or printing a deeply shared value, and similar
  calls now stop at the budget; before, each cost a few units however much it
  did. A budget that was tight before may need to be larger:
  - system calls cost 100 units plus the data moved;
  - `spawn-thread`, `clone-interpreter` and `(make-environment)` cost 100,000;
  - a `&rest` list costs 1 per element, a quasiquote 1 per cons it builds, and
    sending or receiving a value the size of the value.

  A charge comes before the work, so output that cannot be paid for is not
  written. Without a budget nothing changes.
- **Breaking: `sort` calls its comparator in a fixed order (#809).** It is a
  stable merge sort, described in `docs/fuel.md`, that asks `(less right left)`
  once per step. The result is the same for a consistent comparator, with fewer
  calls than before: sorting 20,000 integers with a closure takes about a third
  less time. A comparator that is not a strict order can give another result.
- Comparing a record or an error with itself no longer visits its parts (#809).
- `regex-find-all*` no longer counts characters from the start of the text for
  every match, which took time quadratic in the text (#809).
- **Breaking: fuel budgets follow the adopted rules F5 to F7 (#809).** They are
  in `docs/fuel.md`.
  - A nested `with-fuel` gets at most what its caller has left less 1/64.
  - `unwind-protect` cleanup after exhaustion is paid by the enclosing fence: at
    most 256 units, and at most half of what that fence has left. Outside every
    other budget it is still 256. A `with-fuel` inside a cleanup form no longer
    gets a second allowance.
  - A spawned child's fuel is taken from its parent's budget, and what it does
    not use comes back when its result is received. It pays for its own cleanup
    after exhaustion, at most 1/64 of its budget. Before, each child could
    spend as much as the parent had left.
  - Code cannot raise or disarm a budget that the host armed (`--fuel`,
    `set_kernel_fuel`) with `kernel-fuel-set!`.
  - Rust embedders: `ChannelObj` carries `ChannelMessage` values, made with
    `ChannelMessage::from(String)`, instead of `String`.
- **Security: a spawned thread can no longer hold authority its parent lacks
  (#781, #783).** The `spawn-thread` builtin granted whatever capabilities it
  was asked for; only the `spawn` operative that usually calls it checked the
  parent. One direct call ran a shell command under `--sandbox`, inside
  `with-capabilities '()` and in the MCP server. Versions 0.3.0 to 0.5.0 are
  affected. The builtin now intersects the request with what the parent
  effectively holds, and the child inherits the parent's fence on custom
  capabilities. A child's fuel is at most what its parent has left, and the
  child can no longer lift it with `(kernel-fuel-set! nil)`.
  **Breaking for embedders:** while a `set_net_policy` or `set_os_policy`
  callback is installed, the capabilities it scopes are withheld from
  children, because the callback cannot cross threads; before, a child ran
  without the policy. Inside a fence, the parent pays for its children's fuel,
  under the rules F5 to F7 described above (#809). The SBCL port gets the same
  capability and fuel limits.
- **Breaking: `exit` inside a `with-fuel` or `with-capabilities` fence signals
  an error (#783).** It ended the host's process, so one MCP request could stop
  the server. `exit` outside every fence is unchanged, under `--sandbox` and
  `--fuel` too. A script that exits from inside a fence must return a value from
  the fence and exit outside it.
- **Breaking: `require-capability` cannot be redefined inside a `with-fuel` or
  `with-capabilities` fence (#783).** Fenced code could replace it, or a
  function it called, and so pass a module's check inside the fence or after it.
  It is now a builtin of the Rust host, present without the `guard` library; a
  `def`, `defun`, `setq`, `set` or other global definition of that name inside a
  fence is an error. Outside every fence it can still be redefined, but not made
  dynamic with `defdynamic`. Fences still share every other global: run
  untrusted code with `spawn` (manual §7.3).
- **The MCP tools `doc` and `introspect` accept only a symbol and run inside the
  fuel fence (#783).** They evaluated any form that followed the symbol, with no
  fuel limit.
- **`(clone-interpreter)` under a small fuel budget no longer ends the process
  (#783).** Loading the library no longer spends the caller's fuel.
- **A size a program asks for is an error when it cannot be had, not an abort
  (#801).** `(spaces n)` and `(os-random-bytes* n)` signal an error above
  16,777,216, the ceiling of `array`. `read-file-section`, `port-read-bytes*`
  and `udp-receive-from*` signal an error when the buffer or the result cannot
  be allocated.

- **Documentation brought up to date; the manual's examples are tests
  (#929).** README, `AGENTS.md`, `lamedh-manual.md`, `docs/architecture.md`,
  `docs/standard_library.md` and the docs index now describe the typed
  compilation tiers, the portable Hindley-Milner checker, `typed-island`, the
  ports/codec/networking/OS libraries and the other hosts; new manual chapter
  16 covers portable type checking. `tests/test_doc_examples.rs` now runs
  `docs/manual/*.md` too, gains `; doc-test: no-fuel` and `; doc-test: native`
  directives, and joins indented `;` continuation lines onto a `; =>`
  annotation; the 110 manual blocks that failed are fixed or marked.

- **The Lean Core models the condition flags (#1001, decision on #813).**
  The `OVERFLOW` flag is observable, so the Lean store holds the set of flags
  that are set. Integer `+`, `-` and `*` set `OVERFLOW` at each step that
  wraps, as the reference does; unary `-` of the minimum sets it. D3 gets the
  primitives `set-flag`, `clear-flag`, `flag-set-p` and `clear-all-flags`; a
  `fence` puts the caller's flags back on every exit. In `--library elaborate`, the
  Core-subset selector accepts the four flag primitives, and the world of
  `(make-environment)` under `core-eval` binds them. The corpus subset is
  unchanged at 37 of 145.
- **Breaking: `with-capabilities` saves and restores the condition flags
  (#1001).** The fence saves the flag set on entry and restores it on every
  exit (value, error, `throw`). Its body sees the caller's flags, but a flag
  set or cleared inside no longer reaches the caller:
  `(with-capabilities () (+ 9223372036854775807 1))` leaves `OVERFLOW` as it
  was. A program that reads a flag after a fence that set it now sees `NIL`.
  `sandboxed` expands to `with-capabilities` and inherits the rule.
- **`Environment::fork_world` no longer copies condition flags (#1001).** A
  fork, and so every `Environment::with_stdlib()`/`with_prelude()` after the
  first on a thread, starts with every flag clear; a flag set in a fork does
  not reach its source. A spawned child already started clear. KERNEL.md
  Part V states the rule.

- **Core-subset selector and corpus emitter in `--library elaborate` (#920, part of #889).**
  `(core-subset-reason FORM)` / `(core-subset-p FORM)` decide D5 by machine:
  a case is in the subset iff `elaborate` succeeds and its term references no
  global cell outside D3, plus the datum rule for terms with `dispatch` or
  `EVAL` (a symbol in a `quote` body or an operand datum is a global unless an
  enclosing binder names it; only the special forms of Lean's `specialTerm`
  are allowed; no let/lambda/vau binder of a dynamic symbol), the exclusion of
  `the-environment`, `eval` and `vau` under an elaborator frame (`or`,
  test-only `cond`, `let*` of two bindings or more), of a `let*` (also inside a datum) that captures
  a closure or environment while a later binding rebinds a name the init sees, of a repeated
  frame name with environment lookup or in a datum, of `(make-environment)` with no argument, of a term with an operative or
  environment construct and any elaborator frame anywhere, of quoted symbols
  read outside their binders (a quote body ignores enclosing binders except in
  `(eval 'D (the-environment))`; operand datums keep them only when the program
  has no `vau`), and of `defun-typed`/`defun*` (registry effects). `(core-corpus-emit CASES OUT)` and `scripts/emit-core-corpus.sh`
  write `STEM.core`, `STEM.expect`, `MANIFEST` and `EXCLUDED` under
  `target/core-corpus/` (36 of the 144 runnable cases at this commit; the count is
  pinned in `tests/test_core_corpus.rs`). `elaborate` also leaves its surface
  hazards in `$elab-last-hazards`; no elaborated term changes. The `docs/core.md`
  departure for `let*` with a repeated name records the decision. Additive.

- **`lamedh-core-ref`: executable reference for Lamedh Core (#919, part of #889).**
  `lean/Main.lean` reads one D4 Core term on stdin, runs it with a fixed
  evaluator bound (10000) and prints the `prin1` value on stdout, exit 0.
  `err` and an uncaught `throw` print `ERROR`, `outOfFuel` prints
  `OUT-OF-FUEL`, all exit 0 with `status: err|throw|out-of-fuel` as the first
  stderr line (stderr is empty exactly for a value); a parse or Core-syntax
  failure prints `status: parse-error` on stderr and exits 2. The bound
  counts evaluator depth, tail calls included, so a 5000-iteration loop gives
  `OUT-OF-FUEL` where Rust returns a value: consumers must treat
  `OUT-OF-FUEL` as inconclusive. Build with
  `lake build lamedh-core-ref` in `lean/`. Additive; the Rust CLI and the
  core world are unchanged.

- **`core-eval` runs `vau`, `opapp`, operative `dispatch`, `eval` and first-class environments (#909, part of #889).**
  `(vau (o e) body)` makes an operative (a host vau value registered like a
  closure; `core-operative-p` tells it from a host macro, fexpr or vau).
  `opapp` and `dispatch` call it with the site's own operand list, one per
  site, and the caller's environment; `dispatch` decides by the operator's
  value when the call runs. `eval`, `the-environment` and `make-environment`
  applied from Core see the Core caller's environment; `(prim
  ENVIRONMENT-LOOKUP sym env)` and `(prim ENVIRONMENT-DEFINE sym v env)` search
  and bind by name. `(make-environment)` is a world holding the D3
  primitives and `T`, as in `lean/Lamedh/Eval.lean` (the host's holds every
  builtin). Environments are values (`core-env-p`). A host macro, fexpr or vau
  reached by `dispatch` signals `core-eval: unsupported term`; by `opapp`,
  `core error: opapp operator is not an operative`. Reached through a host
  higher-order function (`funcall`, `apply`) `eval` sees the host's
  environment. `eval` uses the full elaborator, but a host macro in a form
  evaluated in a made environment is refused (`core-eval: unsupported term`).
  An environment, or an environment primitive, passed to a host function other
  than `eq`, `atom`, `null`, `cons`, `list` or a Core closure is refused too:
  `car` and `cdr` look at the argument itself, every other host
  function at the car and cdr of its arguments (bounded walk). The symbol
  `eval`, `the-environment` or `make-environment` found there by a host
  higher-order function such as `funcall` or `apply` is refused (`funcall`,
  `mapcar`, `arrayp`, `length`, the printer would see a host array or the host
  environment). A closure, builtin or float inside an evaluated form is
  refused. `or`, `let*` and `let` of a dynamic push frames the host does not, so
  `eq` on `the-environment` differs there. `elaborate` now keeps the form's own operand list in
  `opapp`/`dispatch` (it was a copy), so an operative receives the very list
  the reference gives it.
- **`core-eval` runs `catch`, `throw`, `unwind-protect`, `dynbind`, `handle` and `fence` (#908, part of #889).**
  Semantics as in `lean/Lamedh/Eval.lean`. A throw with an `equal` tag leaves
  to its `catch`; the cleanup of `unwind-protect` runs on every exit and never
  replaces the body's outcome; `handle` takes an error (never a throw) through
  its first `error` clause, in a fresh one-slot frame; `dynbind` evaluates all
  initializers, installs the cells in order and restores them last first,
  undoing assignments made inside; `fence` narrows capabilities
  (`with-capabilities`) only (D11). A `dynbind` of a bound symbol the host does
  not know as dynamic saves, writes and restores its cell; of an unbound one it
  signals `core-eval: unsupported term`, never a lexical binding. `core-eval`'s
  own `unsupported term` errors pass every `handle`. An unmatched throw is the host's `THROW with no matching CATCH`.
  `vau`, `opapp` and `dispatch` of an operative remain unsupported (#909).
  Additive.

- **`core-eval`: a reference interpreter for the pure fragment of Core (#907, part of #889).**
  `(core-eval TERM)` runs a Core term (`quote`, `lex`/`global`/`dyn`, `lambda`,
  `app`, `dispatch`, `prim`, `if`, `let`, `letrec`, `set!`, `seq`) so that
  `(core-eval (elaborate F))` agrees with `(eval F)` for the programs this
  covers; the semantics are those of `lean/Lamedh/Eval.lean` (frames addressed
  by depth and index, parallel `let`, `letrec` frame first, `(global X)` and
  `(dyn X)` one cell, `set!` of an absent global creates it, operands left to
  right). Every surface call elaborates to `dispatch` (#905): when its
  operator's value is a function or a Core closure, `core-eval` evaluates each
  operand form in the current environment (by elaborating it against the names
  the frames bind) and applies. Not covered here, and signalling `core-eval:
  unsupported term`: `vau`, `opapp` and `dispatch` of an operative, i.e. a
  fexpr or `vau` value (#909; macros are expanded by `elaborate`). A Core
  closure is a host lambda (host code, `mapcar` and `eq` treat it as any
  function), recognised by `core-closure-p` through an eq-keyed table; `prim`
  operands pass unchanged. Environments are explicit for #909: a root (the
  host's cells by default, or a private one from `core-make-root`), frames
  that keep their binding names and can grow, and `core-top-env`,
  `core-eval-in`, `core-env-lookup`, `core-env-define!`. Applying a macro,
  operative or other non-function is `Not a function`, with the reference's
  message; other errors are the host's, with the reference's wording for arity
  and unbound variables. Opt-in
  library only.
- **`elaborate` handles `handler-case` (#902, part of #889).** `(handler-case EXPR (HEAD (VAR) BODY...))`
  is `(handle EXPR ((error VAR BODY)))`, with the body in a fresh one-slot frame. The reference ignores
  the clause head, and Core `handle` matches class `error` only (D8), so every head elaborates to
  `error`. Several clauses are rejected with the reference's message, eagerly. Deliberate divergences
  from the reference's binder rules: a non-symbol, T or keyword first variable is rejected (the reference
  accepts it); an empty variable list or NIL binds nothing and gets a fresh name. A dynamic variable is
  refused permanently: the reference never makes that binding visible (`(defdynamic *d* 0)` then
  `(handler-case (error "x") (error (*d*) *d*))` is 0), so there is no Core form to map it to.
- **`elaborate` binds dynamic variables with `dynbind` (#901, part of #889).**
  A `let`, `let*` or `lambda` parameter naming a symbol that is dynamic
  (`defdynamic`/`defvar`, or marked earlier in the same `elaborate` call) no
  longer signals `unsupported form`. A `let` whose binders are all dynamic is
  `(dynbind (((dyn S) INIT)..) BODY)` (no frame); a mixed `let` is one Core
  `let` (a slot per binder, dynamic ones under a fresh uninterned name) around
  `(dynbind (((dyn S) (lex 0 I))..) BODY)`, so every init runs, in order,
  before any binding is installed; `let*` nests a `let` or a single-binder
  `dynbind` per binder; a dynamic `lambda` parameter (fixed or rest) is a fresh
  lexical slot rebound by a `dynbind` around the body. Dynamic status of a
  binder list is fixed before its inits are elaborated. Still refused with
  `unsupported form`: a dynamic `prog` variable or `label` name (message `binding a dynamic variable in this binder position`), and `defdynamic` of a name
  bound lexically in scope (the reference makes later reads global, which a
  lexical slot cannot express). A binder that becomes dynamic while its own
  binding form is elaborated (`(let ((*z* (progn (defdynamic *z* 1) 7))) ..)`)
  is refused too (`unsupported form`): the reference decides at bind time.

- **`elaborate` handles `with-capabilities` (#903, part of #889).**
  `(with-capabilities '(S...) body...)` is `(fence (S...) BODY)`; nested forms
  are nested fences. The reference evaluates its capability list but `fence`
  holds a literal one, so only `(quote (S...))` or `NIL` elaborates; a computed
  list (`(list 'shell)`) signals `elaborate: unsupported form` (outside the Core
  subset), and a non-symbol element is the reference's error, raised eagerly.
  `with-fuel` signals `elaborate: unsupported form` (D11: fuel is not modelled).
  Maintainer decision: a surface call to a D3 name (`car`, `+`, ...) is never
  classified `(prim ..)`; it goes through the call classes of #905, so a program
  that redefines the name keeps its redefinition. `prim` stays reserved for
  terms the elaborator generates itself. Opt-in library only.
- **`elaborate` elaborates `defun-typed` and `defun*` to untyped Core (#906, part of #889).**
  `defun-typed` and `defun*` elaborate as the untyped `defun` they name: the
  annotations are dropped, so `(defun-typed (f int64) ((x int64)) x)` and
  `(defun f (x) x)` have the same Core term. The `defun*` reading (docstring only
  directly after the name, classic, flat and typed parameter styles, a simple
  type keyword as the return type, `integer` is not a type) mirrors the
  reference's `eval_defun_star`. The elaborated term also carries `defun`'s own
  plist side effects (`$keep-typed-edition`, the auto-compile hook), which the
  reference's `defun-typed` does not perform; it records `source-form` and
  call-graph info instead. `declare-typed`, `check-type`, `jit-optimize` and
  `defstruct-typed` signal `elaborate: unsupported form` with the reason: each is
  a checker-registry or static-query effect, not a Core term. (`declare-typed`
  keeps an existing typed body, and `check-type` returns a checker string.)
  **Not reproduced:** the reference checks every annotation (an ill-typed
  definition is rejected, and a call whose argument mismatches a declared type
  signals at the typed membrane); the elaborated term drops the annotations
  unchecked, so it agrees with the reference only on programs the checker accepts.
  Lambda-list markers in `defun*` and `defun-typed` parameters are unsupported.

- **`elaborate` classifies applications as `app` / `opapp` / `dispatch`, and elaborates `vau` (#905, part of #889).**
  A call `(op arg...)` that is not a special form or a visible macro becomes
  `(app OP' ARG'...)` when the operator form is a literal `(lambda ..)` (operands
  elaborated left to right), `(opapp OP' DATUM...)` when it is a literal
  `(vau ..)`/`($vau ..)`, and `(dispatch OP' DATUM...)` otherwise (D1 of #889:
  `dispatch` is kept for an unknown operator). The operands of `opapp` and
  `dispatch` are the surface forms as plain datums, unelaborated (D4). "Statically
  known" means a literal operator form only: no symbol, lexical or global, is
  ever classified by what it names at elaboration time, because a global can be
  redefined (to an operative, macro or other value) and a lexical can be `set!`
  before the call, while the reference decides by the value at call time. So an
  operative passed through a variable, a global fexpr and `funcall` are
  `dispatch`. A call headed by a surface special form that is not yet
  elaborated (`while`, `for`, `function`, ...) still signals `elaborate:
  unsupported form` rather than becoming a `dispatch` of an unbound global,
  even if the name is lexically shadowed (the reference recognises special forms
  by name). Macro calls inside `dispatch`/`opapp` operands are not expanded;
  the Lean model signals an explicit run-time error for them (#909).
  `(vau (O E) body..)` elaborates to `(vau (O E) BODY)` with the frame `(O E)`.
  The D3 `prim` class stays with #903. Stdlib macros such as `defun` now
  elaborate (their applications are dispatches). Additive.

- **`elaborate` expands macros at elaboration time (#904, part of #889).**
  A form whose head is a symbol naming a macro visible in the global
  environment, and not lexically bound in the elaboration scope, is expanded
  repeatedly and the expansion elaborated in the same scope; `(when a b)`
  elaborates to `(if (global a) (global b) (quote nil))`. A lexically bound
  name is a variable, never a macro. This is expansion with the macros of the
  given environment, not #814's definition-time semantics. Stdlib macros whose
  expansions use forms not yet elaborated (`defun`, `dolist`: applications,
  `while`) still signal `elaborate: unsupported form` until #905 lands (`defun`'s
  `def` part already elaborates). Errors from a macro itself pass through
  unwrapped, and a macro that expands to itself does not terminate, as in the
  reference. Additive; the core world is unchanged.

- **`elaborate` handles `label`, `def`, `define` and `defdynamic`/`defvar` (#899, part of #889).**
  `(label f (lambda ..))` is `(letrec ((f LAMBDA)) (lex 0 0))`. At the root
  frame (no enclosing lambda/let), `(def x v)` is `(seq (set! (global X) V)
  (quote X))` and `(define ((a v)..))` is one `set!` per pair then `(quote
  (A ..))`; docstrings and `define`'s `EXPR` property are dropped (no Core
  counterpart). Core has no "bind in the current frame", so a non-root `def`
  or `define` is outside the Core subset and signals `elaborate: unsupported
  form`. `(defdynamic S init [doc])` is `(seq (set! (dyn S) INIT) (quote S))` at
  any depth; the elaborator records S as dynamic from that point of the same
  `elaborate` call, so later references are `(dyn S)` (earlier ones stay
  `(global S)`). `setq` of an unbound name: at the root it matches the
  reference (the global cell); in a non-root frame the reference binds a
  frame-local that dies with the frame while Core writes the global cell, and
  the elaborator cannot tell (boundness is a run-time fact), so only the
  after-state differs; the Core subset is D5's (#889), which already excludes
  a term that references a global cell outside D3. `defdynamic` of a name bound
  lexically in scope is refused, and a `def`/`define` as a later `or` operand
  or clause after a body-less `cond` clause is non-root and refused. `elaborate`
  saves and restores its dynamic-mark state with `unwind-protect`. Documented
  in the file header. Opt-in library only.
- **`elaborate` handles `cond`, `and` and `or` (#897, part of #889).**
  `(elaborate form)` derives `cond`, `and` and `or` to `if` and `let`; Core has
  no term of its own for them. `(and)` is `T`, `(or)` is `NIL`, and a single
  operand is itself. A body-less `cond` clause and an `or` operand are bound once
  to a fresh uninterned name, so no user variable is captured and every test is
  elaborated, and so evaluated, once. Shape errors (an improper operand list, a
  malformed clause) are raised at elaboration, not when reached: `(cond (1) . 2)`
  is `1` in the reference and an error here. The last operand of `and`/`or` is in
  the tail position of `if`, which the reference does not treat as tail; the
  values agree (see the header of `lib/48-elaborate.lisp`). Additive; the core
  world is unchanged.

- **New opt-in library `elaborate`: `core-term-p` (#893, part of #889).**
  `lib/48-elaborate.lisp` (`--library elaborate`, `(require 'elaborate)`;
  never autoloaded) scaffolds the elaborator to Lamedh Core.
  `(core-term-p x)` is the well-formedness predicate over the D4 Core term
  syntax and accepts exactly what `Term.ofDatum` in `lean/Lamedh/Term.lean`
  accepts; `(core-datum-p x)` is the datum predicate behind `quote`.
  `(elaborate form)` is a stub that signals `elaborate: unsupported form`
  for every form until the elaboration passes land. Additive; the core
  world is unchanged, and `(length (loaded-modules))` after a full load is
  now 35.

- **`elaborate` handles atoms, `quote`, `if`, `progn` and `setq` (#894, part of #889).**
  `(elaborate form)` now returns Core (D4 syntax; every result satisfies
  `core-term-p`) for: integers, strings, `NIL`, `T` and keywords, which
  become `(quote ATOM)`; `(quote d)`; `(if a b c)` (exactly three operands,
  else an error, KERNEL.md Part VI); `(progn)` as `(quote nil)`, `(progn e)`
  as `e` and `(progn e...)` as `(seq ...)`; `(setq)` as `(quote nil)` and
  `(setq v e ...)` as `(set! V E)` per pair, joined by `seq`. **A bare symbol
  elaborates to `(global SYM)`** (no scope information exists yet; E5 / #898
  replaces this one clause with lex/global/dyn resolution). Floats, chars and
  opaque atoms are not Core datums and signal. Every other form still signals
  `elaborate: unsupported form`. Opt-in library only; the core world is
  unchanged.

- **`elaborate` handles `lambda` (#895, part of #889).** `(lambda PARAMS body...)`
  elaborates to `(lambda CPARAMS BODY)` in the D4 syntax: PARAMS may be a proper
  list, a dotted list, a bare symbol (rest-only) or end in `&rest r`, which maps
  to the dotted/bare rest form (`(a &rest r)` is `(a . r)`, `(&rest r)` is `r`).
  Zero body forms give `(quote nil)`, several give `(seq ...)`. As in the
  reference, a duplicate name, a non-symbol, `NIL`, `T`, a keyword, any other
  `&`-name or `&rest` mixed with a dotted tail is an error. `elaborate` is now
  `($elab form nil)`: the internal `$elab` threads a scope through every
  recursive call and `$elab-var` is the single bare-symbol clause E5 (#898)
  will replace; parameters are not resolved yet (still `(global SYM)`).
  Arity and shape errors are raised at elaboration time, where the tree-walker
  raises them lazily (KERNEL Part VI permits this). Opt-in library only.

- **`elaborate` handles `let` and `let*` (#896, part of #889).**
  `(let ((x e)...) body...)` elaborates to one Core `let`: the inits are
  elaborated in the outer scope and the body sees the names pushed, in
  order. `(let* ...)` elaborates to nested single-binding Core `let`s, one
  per binding, and `(let* () body)` to `(let () body)`. As in the reference,
  a binding is exactly `(NAME INIT)` (a bare name, `(NAME)` or a longer or
  dotted binding is an error), the binding list and the body must be proper,
  and a body is required (`(let ((x 1)))` is an error). A repeated name is
  kept in the frame; the reference resolves it to the later binding. Known
  divergence, recorded in `lib/48-elaborate.lisp` and not resolved here:
  `(let* ((x 1) (f (lambda () x)) (x 2)) (funcall f))` is 2 in the reference
  and 1 as nested lets. Dynamic variables (`defdynamic`, #901) are still
  lexical lets. Opt-in library only.
  Also fixed: `elaborate` of a symbol with an empty print name signalled
  `CHAR-AT: index 0 out of bounds`; the keyword and `&` guards now check
  the length first.

- **`elaborate` resolves every identifier to `lex`, `global` or `dyn` (#898, part of #889).**
  A bare symbol, and the target of `setq`, was always `(global SYM)`. It is now
  searched for in the scope frames (lambda parameters, fixed then rest; let
  and let* names, in order), innermost first and by identity (`eq`), never by
  name: found, it is `(lex depth index)`, depth counted in frames from the
  use, a repeated let name resolving to its later position; not found, it is
  `(dyn SYM)` when the symbol is currently dynamic (`defdynamic`/`defvar`,
  decided at elaboration time per #819) and `(global SYM)` otherwise.
  Special-form names are ordinary variables (`(let ((if 3)) if)`). **Behaviour
  change:** binding a dynamic symbol in a lambda, `let` or `let*` signals
  `elaborate: unsupported form (binding a dynamic variable needs dynbind,
  #901)` instead of a lexical binding; #901 turns it into `dynbind`. A symbol
  with an empty print name is rejected by `elaborate` (as variable or
  binder), and `core-term-p`/`core-datum-p` no longer accept one, since
  `(GLOBAL )` does not read back. Known gap (docs/core-inventory.md,
  cross-cutting 1): the reference decides dynamic status per reference at run
  time, so a closure built before a later `defdynamic` is resolved differently.
  New internal `$elab-fresh` makes the uninterned temporaries E4 (#897) needs,
  which no user symbol can capture. Opt-in library only.

- **`elaborate` handles `catch`, `throw`, `unwind-protect`, `block`, `return-from`, `prog`, `go` and `return` (#900, part of #889).**
  `catch`/`throw`/`unwind-protect` map to the Core terms (several body forms
  become a `seq`; several cleanups nest so that every one runs even if an
  earlier one fails, as in the reference). `block`/`return-from`, and
  `prog`/`go`/`return` per D2, are DERIVED from `catch` and `throw` (no Core
  labels): a block is a `catch` on the quoted tag `(MARK block NAME)`, one
  tag per name, so the innermost dynamically enclosing block of that name wins
  and nested same-name blocks work; MARK is the one fixed symbol `$ELAB-EXIT-MARK` (the same in every
  world; Core text is read by name, D4, so separation rests on the reserved
  name), and `elaborate` rejects any user datum or symbol containing it. A `prog` binds its variables with a `let`,
  catches `return` on `(MARK return)`, and turns each label into a local
  function (segment) in a `letrec`, fall-through being a tail call; `go L`
  throws `L` to a per-prog driver that dispatches by name (last duplicate label
  wins) and, for a label the innermost prog lacks, raises an error there and
  never passes it outward, as the reference does. Known divergences: the
  error reads `GO: label not found in PROG` without the `: LABEL` suffix (Core
  has no string concatenation, D3), and the reference's duplicate-label
  stderr warning is not reproduced. Operands after the value of `return-from`
  are ignored, as there. Shape errors are eager. Opt-in library only.

- **Truncated values in diagnostics mark circular arrays again (#937).**
  `print_limited` printed a self-containing array as `#(#(#(...` instead of
  `#<circular-array>`, and overflowed when the limit was `usize::MAX`.
  It also ran in time quadratic in the limit (it recounted its output for
  every piece and scanned the open-array path at every array); it is now
  linear.

- **AREF errors name AREF (#843).** Errors from `aref`/`fetch` now start
  with `aref/fetch:` (or `AREF/FETCH:`) in both the evaluator and the JIT
  runtime instead of naming only `fetch`.

- **An unbound name reads `unbound variable:` on both tiers (#770).** The
  tree-walker capitalised it (`Unbound variable:`) while compiled code and the
  portable checker used lowercase; both now say `unbound variable:`, and the
  REPL's `(help)` autoload matches the new text. Code that matches the old
  error text must change.

- **Arity errors name the callee (#842).** They read
  `F: expected 1 argument, got 0` instead of
  `lambda expected 1 arguments, got 0`; `lambda`, `macro` and `fexpr` are
  left for calls that have no name.
  `core-eval` (`--library elaborate`) uses the new anonymous wording, and
  the `unbound variable:` text of #770.

- **Breaking: FORMAT signals on a missing argument (#844).** A directive
  with no argument left consumed `NIL` and printed `()`; it now signals
  `FORMAT: directive ~a at position N needs an argument, none left`.

- **Breaking: three stdlib defects (#797).** `cset`/`csetq` now set the
  global binding (via value-level `set`) instead of assigning the
  innermost lexical binding, and accept the Lisp 1.5 quoted spelling
  `(cset 'x 5)`; programs that used `csetq` to update a shadowing
  lexical binding now update the global instead -- use `setq` for the
  lexical assignment. Direct `set` on a gensym now writes the gensym's
  own value cell rather than the same-named interned symbol's cell.
  `alist-get` finds a `NIL` key in Elisp order. The cl-compat header no
  longer promises that `(setf (gethash key table) v)` takes either
  argument order: like `gethash` since 0.3, it is collection-first only.
  sbcl copies synced. In the sbcl port, `spawn`'s snapshot of the
  parent's globals, and of dynamic globals' current values, is now a deep
  copy: arrays, hash tables, records and closures (with their captured
  variables and quoted literals) are the child's own, with aliases and
  cycles preserved, where before the child shared them with the parent
  and could mutate them under it. Values reached only through a symbol's
  plist, and dynamic globals a child defines for the first time, are
  still process-wide. sbcl's `aset` and `store` now refuse a string, as
  the reference implementation does (strings are immutable).

- **Optimizer: `$opt` works on repeat evaluation (#785).** The `$opt`
  cache-hit path called `(gethash form $opt-cache)` with the arguments
  reversed (`gethash` takes the table first), so any `$opt` site evaluated
  a second time — inside a function called twice, or a loop — errored, and
  the cache never returned a hit. The arguments are swapped (sbcl copy
  synced).
- **Doc-test harness: a trailing `; => error` form no longer fails its
  block (#865).** `run_block` failed the whole block when the last form
  signalled, even when its annotation expected the error. It now tracks
  whether an annotation already checked the form; an unannotated trailing
  error still fails.

- **`sandboxed` empty capabilities deny everything (#782).** An explicit
  `(:capabilities ())` read as key-omitted and applied no attenuation,
  granting every host capability. Key presence is now tested separately
  from the value, so the empty list is the empty set.
- **Breaking: duplicate parameter binders are definition-time errors
  (#803).** `(lambda (x x) x)` was accepted, and the slot path and the
  tree-walker bound the two `x` slots in different orders, so the same
  call returned different values on different paths. `lambda`, `macro`,
  and `fexpr` now reject a repeated binder identity (including a rest
  parameter colliding with a fixed one), and `vau` rejects equal
  operand/environment parameters; a gensym and an interned symbol that
  merely share a printed name remain distinct, valid parameters. A
  failed `defmacro`/`defexpr` redefinition also now preserves the
  existing callable and its docstring, instead of replacing the
  docstring before the construction error is signalled.

- **Breaking: `check-type` no longer evaluates (#791).** When elaboration yielded
  the gradual `any`, `check-type` fell back to evaluating the form, running
  its effects (and inheriting non-termination) on a static query. It now
  reports `"any"` without evaluation. An inline `(defun name (params) body)`
  still reports the inferred scheme, inferred without defining the function.
- **Doc-test harness: annotations on any line of a multi-line form are
  compared (#864).** `split_annotation` ran per line and only the
  completing line's `; => value` was checked, so an annotation on the
  first line of a form spanning several lines was silently dropped. The
  harness now collects annotations while a form accumulates and compares
  each with the form's value.

- **Optimizer: multi-form `let` bodies survive (#784).** `opt-pass-let` and
  `opt-collapse-frames` read the body as `(caddr form)`, discarding every
  form after the first, so `(let ((x 1)) (setq y 10) (+ x y))` optimized to
  just the `setq`. Both passes now treat `(cddr form)` as an implicit
  `progn` (sbcl copy synced).

- **Overflow flag for `1+`/`add1`, `1-`/`sub1` and `leftshift` (#802).**
  `add1`/`1+` at `i64::MAX` and `sub1`/`1-` at `i64::MIN` wrapped without
  setting `OVERFLOW` (and panicked in overflow-checked builds), unlike
  `+`/`-`. They now use checked arithmetic with the same wrapping fallback
  and flag. `(leftshift 3 63)` likewise lost bits without the flag; like
  `ash`, `leftshift` now sets `OVERFLOW` exactly when bits are lost.
- **Math: n-ary float `-` folds left (#804).** `(- a b c)` is now
  `((a - b) - c)` on the float64 and float32 paths, matching the integer
  path and typed/native lowering; previously the remaining operands were
  summed first, so `(- 1e16 1.0 1.0)` gave `9999999999999998.0` instead of
  `1e16`. KERNEL.md Part V now states the association order.

- **REPL: `(help)` works in the default world; banner updated (#833).** The
  REPL banner now reads `Lamedh (ל) <version> — Lisp 1.5` and points at
  `(help)`. A REPL line that begins with a `(help …)` call and fails because
  `HELP` is unbound loads the `help-system` library and re-runs the line. This
  is the single autoload exception: every other library, and batch mode
  (`-s`, scripts), still never autoloads.

- **`--version` names the binary (#823).** `lamedh --version` printed
  `lamedh-cli <version>`, the crate name, while the binary, the docs and the
  `--help` usage line say `lamedh`. The command now sets `name = "lamedh"`.

- **CLI capabilities (#822).** An unknown `-c/--capability` name now exits 2
  before evaluation, naming the bad flag, listing the known capabilities,
  and suggesting the nearest one, in plain, `--test` and `--mcp` modes.
  Previously a typo was silently accepted and yielded a different sandbox
  from the one requested.
- Unknown `--library` / `(require ...)` names now list the available
  libraries with a did-you-mean suggestion, and the CLI error carries a
  single prefix.
- **CLI.** `-i` and `-s` now have real long names, `--load <PATH>` and
  `--eval <EXPR>`; `--i`/`--s` remain as hidden aliases (#824).
- **CLI.** A missing `-i` path now reports `error: cannot load <path>: ...`
  instead of "Error getting metadata" (#825).
- The `IF` arity error now reads `IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS`, pointing one-armed uses at `WHEN`/`UNLESS` on every evaluator path (#831).
- An unterminated string now reports `unterminated string starting at line L, column C`, pointing at the opening quote, instead of quoting the string body back as unexpected input (#832).
- Arithmetic type errors now name the operator, e.g. `+: expected a number, got "a"` (#829).
- Malformed `LET`/`LET*` bindings now say each binding must be `(NAME VALUE)` and show the offending binding (#830).
- CL-ism teaching hints now cover LOAD, CONCATENATE, WRITE-LINE, GETF,
  COPY-LIST, CHAR, ECASE, ASSERT, DO, WARN, VECTOR, COERCE, SYMBOL-NAME,
  and TYPEP (#828); hints pointing into a library name the `(require ...)`.

# v0.5.0 — 2026-12-12

0.5.0 is a performance release (epic #427). Measured against 0.4.1 on one
host (`benchmarks/benchmark-0.5.0.md`, PR #720): an empty script boots in
207M instructions instead of 1,867M (0.029 s); the interpreter is 2.3x faster
(geomean of 11 no-compile kernels); realistic workloads 2.6x; typed recursion
is ahead of 0.4.0 (ack 1.45x, fib 1.62x fewer instructions); consing 2–3x;
typed dot products match the best C/Fortran build. The sections below list
every change; this summary only collects what can break a program.

## Upgrading: breaking changes at a glance

- **CLI boot (PR #723).** `lamedh` starts in a small core world.
  Libraries outside the core never autoload: load them with
  `--library NAME` (repeatable; `--library all` restores the whole stdlib),
  `(require 'NAME)`, or start with `--prelude` / `--naked`. An unbound name
  from an unloaded library says which library defines it. `help` and
  `documentation` docstrings need the help libraries in the core world.
- **Rust embedders.** `LispVal` is 16 bytes with a `#[repr(u64)]` tag, cons
  cells and records are one allocation (`LispVal::cons`, `cell.car/.cdr`),
  `LispVal` implements `Drop` (no destructuring moves out of it), natives are
  `Shared<Box<NativeFn>>`, `Environment::new_child_with_slots` and
  `LispVal::Lambda` changed shape, `JitFlags` gained a field, and
  `LispVal::Float32`, `jit::Value::{List, Pair, Float32}` and related enum
  variants break exhaustive matches.
- **Lisp.** `FLOAT32` is a reserved type name and `floatp` is true of a
  float32 (#425). Step counts and `with-fuel` budgets are the same in compiled
  and interpreted code (#743), which moves some step counts from 0.4.x.
- **Auto-typed `defun`.** The guarded membrane converts arguments exactly
  (PR #758): an integer passed where the inferred signature wants a float64,
  a non-`T` truthy value for a `bool`, or an integer for a `char` now runs the
  dynamic closure instead of being coerced, so results always equal the
  interpreter's. Such calls are no longer compiled.
- **wasm32.** Lower default depth limits on wasm32 (eval 500, typed calls
  200, stdlib reader nesting 512): deeper programs get a Lisp error instead
  of a trap; raise the limits with `set_eval_depth_limit` /
  `set_typed_call_depth_limit` (#652).

## Known issues carried into 0.5.0

- A world (environment) that holds any closure is never freed: the root
  environment and its closures form an `Rc` cycle. Long-lived hosts that
  create and drop many worlds (`with_stdlib()` forks per request) leak each
  one. Pre-existing; tracked for 0.6.
- On wasm32, freeing very deep non-list nesting (nested arrays, record- or
  closure-linked chains thousands deep) still recurses and can exhaust the
  shadow stack; lists are freed iteratively.
- Redefining a `defrecord` so that fields are removed or reordered leaves
  older instances read by position (adding fields raises a "stale record
  shape" error since PR #756).

## Fixed: `--check` lints against the world the file runs in (#427)

- `lamedh --check` built the whole standard library, so a file that called
  a library without requiring it passed the check and then failed at run
  time in the core world. It now checks against the CLI's startup world
  (the core, or `--prelude`/`--naked`, plus each `--library`) with every
  embedded library the files name in a `(require 'name)` form (at top level
  or inside a function body) loaded. A library call with no `require` is an
  `unbound-function` warning naming the library: `unbound function
  JSON:PARSE — defined by library JSON, which is not loaded; add (require
  'json) or run with --library json`. Files are still never evaluated
  (`require` of a disk module is not followed).
- Rust API: `check::check_paths_in(&env, paths)`; `check::check_paths` and
  `check::check_sources` keep the whole-stdlib world.

## Help in the core world: `help` needs a library; `help-system` loads its entries (#427)

- The default CLI world (core, #723) has no help library: `(help 'car)`
  fails with an error that names `help-system`. The entries live in
  `help-data` (which requires `help-system`), so `(require 'help-system)`
  alone used to answer `No documentation found for: CAR`. `help-system` now
  loads `help-data` on its first lookup (`help`, `get-doc`,
  `list-categories`, `list-category`, `apropos`), so either
  `(require 'help-system)` or `(require 'help-data)` gives working help.
- `(documentation 'name)` reads docstrings and, when `help-data` is loaded,
  its entries: in the core world it returns `()` for builtins such as
  `mapcar` that have no docstring. Load `help-data` (or run with
  `--library help-data`) for the full documentation.

## Fixed: libraries that loaded alone but failed when called (#427)

- With no autoloading (the core world), several libraries loaded on their
  own but failed at run time because they reached into a library they never
  required. Each now requires what it uses:
  - `rules` requires `match` and `optimizer-vau`: `apply-rules` and
    `optimize-form` errored on unbound `pat-match`/`opt-collapse-frames`,
    and a `:when` guard needed the guard library's `$guard-seal` inside
    `ignore-errors`, so a guarded rule silently never fired. Guards now seal
    with the matcher's own `$match-seal`.
  - `match` no longer needs `guard`: `?or` and segment (`??xs`) patterns
    errored with `unbound variable: $GUARD-SEAL` under `--library match`.
  - `guard` requires `call-graph` (`capabilities-needed`).
  - `defmodule` with `(:provides CAP)` errored in the default CLI world on
    `$custom-capabilities`, which the guard library defined; the core
    `modules` file now defines it (the guard library no longer resets it, so
    capabilities registered before `guard` loads are kept).
  - `doc-renderer` loads `help-system` the first time a renderer runs.
- `tests/test_library_require.rs` now runs one representative call for
  every embedded library in a core world with only that library required.

## Fixed: `match`, `ematch`, `destructuring-bind` and `variant-case` are hygienic (#688, #687)

- The macro expansions introduced by #718 and #707 called `car`, `cdr`,
  `consp`, `null`, `equal`, `eq`, `not`, `list`, `nth`, `record-brand`,
  `record-fields`, `error`, `concat` and `princ-to-string`/`prin1-to-string`
  by name. Lamedh is a Lisp-1, so a parameter, `let` or `flet` of one of
  those names at the call site hijacked the expansion:
  `(defun f (list) (ematch list ((?a ?b) (+ ?a ?b))))` failed with
  `Not a function: (1 2 3)` instead of the MATCH-FAILURE error, and
  `(defun f (car) (match '(1 2) ((?a ?b) (list car ?a ?b))))` errored.
  The expansions now call private aliases (`$hyg-car`, `$hyg-consp`, ...)
  that hold the same functions; `$hyg-consp`, `$hyg-null` and `$hyg-equal`
  share the native twins of `consp`, `null` and `equal` (#724), so the
  compiled forms run at the same speed (cachegrind on 100,000-call loops:
  unchanged within 0.03%). `macroexpand` shows the private names.
- `dolist` (pre-0.5.0) still expands to `car`/`cdr`/`null`/`not` by name:
  the typed elaborator recognizes those names, and renaming them would stop
  `dolist` loops from compiling natively.

## Fixed: auto-typed calls no longer coerce arguments the interpreter would not (#730 review)

- The guarded membrane behind an auto-typed `defun` (and a specialized or
  `island-install!`-guarded one) now converts arguments exactly or declines
  to the dynamic closure. It shared the strict `defun-typed` coercions, so a
  compiled call could answer differently from the interpreted one:
  - a `bool` parameter took any non-`nil` value as `T`, so
    `(defun g5 (b x) (or b (> x 1)))` returned `T` for `(g5 "s" 0)` where the
    interpreter returns `"s"`. Only `T` and `NIL` now cross; anything else
    runs the closure.
  - a `float64` parameter widened an integer before the body ran, skipping
    the integer arithmetic the interpreter does first:
    `(defun h2 (x) (+ (+ x x) 0.5))` gave `9.22e18` for `x = 2^62` instead of
    the wrapped `-9.22e18` with `OVERFLOW` set, and
    `(defun h3 (x y) (* (- x y) 1.0))` lost the exact difference past 2^53.
    Only a float now crosses as `float64`.
  - a `char` parameter accepted a byte-range integer, so `(char-code 65)`
    through an auto-typed function returned `65` instead of signalling.
  - the same rules apply to array elements and struct fields, so a
    `(array float64)` write-back no longer turns a caller's untouched integer
    elements into floats.
- Integer arguments to float-typed auto-typed functions now run interpreted
  (the closure) rather than compiled. `defun-typed`, whose author declared
  the types, keeps its documented type-directed coercions. Pinned by
  `tests/test_guarded_membrane_exact.rs`.

## Performance: short closed-form loops skip the closed-form call (#730)

- A recognized accumulator loop's native prologue now tests the trip count
  inline and calls `jit_closed_form` only when the counter starts at least
  32 steps from its bound; shorter loops (and exits that never benefit:
  `<`, `<=`, `/=` over the step direction) run the loop directly. Both paths
  are exact, so results and the `OVERFLOW` flag are unchanged. 10^7 typed
  calls of `(ts 3 i)` from a typed driver: 392 ms → 62 ms; `(ts 10 i)`:
  390 ms → 115 ms; `(ts 1000000 i)` × 10^6 unchanged at ~38 ms.

## Fixed: a callee change reaches transitive auto-typed callers (#427)

- When a typed function's signature changed, or it was redefined as untyped
  or rebound with `def`/`setq`/`set`, its direct compiled callers were
  dropped but stayed registered under their old signature. A typed function
  calling one of them (`(defun g (y) (* 2 (f y)))` over
  `(defun f (x) (+ x (k1)))` after `k1` changed), or a definition made
  afterwards, still compiled a native call to the dropped body and failed
  with "typed function `F` is stale" instead of running. A dropped caller
  bound to an auto-typed membrane (one-door `defun`, first-call
  specialization) is now retired like an untyped redefinition, transitively,
  and then re-analyzed against the new world, so it is recompiled with the
  new signature when it still types and runs dynamically otherwise.
  Strict `defun-typed`/`defun*` callers keep erroring as stale until
  redefined, as before.

## Fixed: `setq` of a `for` variable agrees across tiers (#427)

- The tree-walker and the closure IR drive `for` (and `dotimes`) from a
  private counter, so assigning the loop variable in the body changes only
  the body's view of it; the typed tier stepped the variable itself, so
  `(for (i 1 10) (setq i (+ i 4)) ...)` ran 2 passes compiled and 10
  interpreted. A compiled `for` whose body assigns its variable now uses a
  hidden counter too.

## Fixed: native list twins and stale record shapes (#724, #427, PR #756)

- **`reduce`/`foldl`/`filter`/`remove-if-not` with a symbol function
  argument** resolve it as the Lisp definitions do. The native twins of
  `foldl-aux` and `filter` (#724) looked a symbol up in the *caller's*
  environment, so `(reduce 'init '(1 2 3) 0)` failed with
  `Not a function: (0)` (REDUCE's own `init` parameter) and a caller's local
  named like the global function shadowed it. A twin now runs only for a
  closure argument; a symbol, builtin or operative argument runs the Lisp
  body.
- **`with-fuel` and `step-count` see the Lisp definitions' steps.** The
  twins charged no fuel, so `(with-fuel 1000 (reverse big))` completed on a
  200000-element list and `step-count` undercounted `member`, `equal`,
  `reverse`, the `c[ad]r` family and the folds. While a fuel budget is armed
  every twin declines and the Lisp body runs, so all tiers reckon fuel
  identically.
- **A record built before its `defrecord` was redefined with more fields**
  no longer panics the process on `record-ref`/`record-with` or the field
  accessor: it raises `stale record shape: P has no field B in this
  instance`.
- Performance: `equal` (and structural `LispVal` equality) answers the same
  cons cell by identity before walking it.

## Fuel: compiled code and the tree-walker count the same steps (#427)

- Kernel steps (`with-fuel`, `step-count`) are now identical for the same
  form whether it runs in the tree-walker or as compiled closure code.
  Pinned by `fuel_parity_between_tree_walker_and_compiled_code` in
  `tests/test_interp_invariants.rs`. Four differences are fixed:
  - Compiled `cond` charged one extra step per failing clause (two when no
    clause matched); it is now one node that tests every clause in one step,
    like the tree-walker.
  - Forms compiled code hands back to the tree-walker (`catch`, `block`,
    `prog`, dynamic `let`, quasiquote, ...) charged one extra step.
  - Calls to stdlib list leaves with native twins (`null`, `equal`, `cxr`,
    `member`, `reverse`, `length`, ... #724) cost no steps in compiled code
    but ran the Lisp body in the tree-walker. The tree-walker now takes the
    same twins, so these calls cost the same, and are faster, in both tiers.
    Step counts of tree-walked code that calls them drop accordingly.
  - A cached macro expansion (#460) skipped the expansion's steps on every
    call after the first. Under armed fuel a cache hit now charges the steps
    the expansion took, so a warm macro call site costs what a fresh
    expansion does. Unmetered runs are unaffected.

## Performance: builtin calls in compiled code skip the trampoline (#427)

- A non-tail call whose callee is a named variable now runs its depth
  guard, backtrace slot and fuel step inline, and when the callee is a
  builtin applies it directly instead of returning a `TcoStep` through the
  trampoline. Step counts, fuel, depth limits and backtraces are unchanged
  (pinned by `tests/test_interp_invariants.rs`). Embedder harness medians:
  B1 677 -> 603 ns/eval, D1 268 -> 249 ns/iter, A2.6 155 -> 144 ns.

## Performance: `LispVal` copies no longer stall (#427, PR #732 follow-up)

- `LispVal` is now `#[repr(u64)]`: the tag fills the first word and every
  payload sits in the second, so a value copy is two aligned 8-byte moves.
  With the 1-byte tag that came with the 16-byte layout (PR #732), copies
  also moved bytes 1..7 as two overlapping unaligned 4-byte loads, which
  stalled on x86 (store forwarding) on almost every value move. Same
  instruction counts (-3%), 20-38% less wall time on interpreted code:
  embedder A2.6 `FnHandle::call` 177 -> 125 ns, B1 1054 -> 655 ns/eval,
  D1 434 -> 272 ns/iter, all now faster than before PR #732 (142, 848,
  342). Size (16 bytes) and `Option<LispVal>` (16 bytes) are unchanged.

## Performance: cheaper typed-call contexts (#427)

- Typed cons lists (#731) added three `Vec`s and four counters to the
  per-call native context, which every typed membrane call and raw native
  entry builds and drops. The list bookkeeping now lives in a side table
  allocated on first use, so a call that never touches a typed list pays
  one null word to build and one inline test to drop. A raw 3-float native
  entry call runs 152 -> 131 instructions (pre-#731: 125); embedder B2.5
  8.9 -> 7.6 ns, F4 2.79 -> 2.26 ns, A3.5 26.4 -> 24.4 ns.

## Performance: no arena reclaim check in loops that cannot allocate (#427)

- Typed cons lists (#731) added a per-iteration arena reclaim check (load,
  compare, branch) to every native `while` loop whose outer slots carry
  only scalars, including loops that can never allocate. The check is now
  emitted only when the loop's test or body contains a call, a host call,
  a struct or array allocation, or another allocating node. A scalar typed
  `while` drops from 36 to 30 instructions per iteration (8d7b49a: 31).

## Performance: cheaper native-to-native typed calls (#427)

- Every non-tail call between native typed editions used to make two host
  calls for the recursion-depth guard (`jit_enter_call`/`jit_exit_call`),
  test for a pending error and a parked tail call separately, and merge
  its result through stack memory. The guard is now one inline compare
  against a call gate (the depth cap, or 0 once an error is pending; the
  host hook runs only for a refusal candidate), the parked-call and abort
  tests share one branch, and results merge in registers, with the slow
  paths laid out as cold code.
- Integer `local ± literal` skips its overflow check inside an `if` arm
  whose test bounds that local against a literal tightly enough (the
  `(- n 1)` of `(if (< n 2) n ...)`), as long as the arm never reassigns
  the local. The OVERFLOW flag is unchanged everywhere it can be set.
- Results, error messages and the recursion cap are unchanged. Typed
  `fib(27)` runs 49.5M -> 29.0M instructions (1.6x faster wall clock),
  `ack(3,8)` 142M -> 103M (1.7x).

## Performance: typed loops with neighbor accesses and recurrences (#427)

- A counted `while` loop's fast copy now also hoists the bounds checks of
  `(fetch a (- i c))`, `(fetch a (+ i c))` and the matching stores, for a
  literal `c` (up to 65536), with entry guards `i0 - c >= 0` and
  `n + c <= (length a)`. Inside the fast copy the counter's own
  `i ± literal` needs no overflow check.
- A first-order recurrence (the loop stores `a[i]` once, unconditionally,
  reads `a[i - 1]`, and otherwise only computes: no other store, call or
  allocation) keeps `a[i - 1]` in a register: each iteration takes the
  value the previous one stored instead of reloading it through memory.
  Arrays alias exactly or not at all, so no other write can change that
  element in between. Results, the OVERFLOW flag and index errors are
  unchanged; when the guard fails the original checked loop runs.
- Reference prefix-sum kernel (`benchmarks/reference-c-fortran`):
  12.2 -> 6.6 ms (1.84x).

## Performance: plain `defun` array kernels compile at their first call (#427)

- A `defun` whose inferred type is polymorphic only in array element types
  (some parameter is `(array a)`, everything else a variable or a
  compileable type) used to stay interpreted: nothing in the body fixes
  `a`, so no single native edition exists. Such a function now compiles at
  its first call, for that call's typed-array element types, and then
  behaves as any auto-typed `defun`: calls with other element types, boxed
  arrays or lists run the original closure, with identical results. A first
  call without typed arrays (or a failed compile) restores the plain
  function, so the attempt happens once. Under a fuel fence the call is
  interpreted and the decision waits for an unfenced call. A redefinition
  before the first call is never overwritten.
- Purely scalar-polymorphic functions (`(-> (a) a)`) and list functions are
  not affected. In the stdlib this applies to `subarray`, `elt`,
  `array-fill` and the `lht-` hash-table internals.
- `see-type` and `explain-compile` report the checked scheme before the
  first call and the compiled signature after it; `compiled-p` is `()`
  until the first call.
- Measured (cloud VM, median of 5 interleaved runs): a plain-`defun` saxpy
  over 65,536 elements x 100 passes, 3.94 s -> 2.30 ms (`float64`) and
  4.37 s -> 1.18 ms (`float32`). Startup, `fib`, `dot`, `sieve` and the
  hash-table benchmark are unchanged in instruction counts (within 1.2%).

## Performance: wider SIMD trips for elementwise float loops (#705)

- Cranelift 0.134's x64 backend lowers only 128-bit vectors, so the #705
  lane loop now does four vectors per trip (8 `float64` or 16 `float32`
  elements), then one vector per trip, then the scalar tail. Results stay
  bit-identical to the scalar loop and the interpreter, aliased arguments
  included.
- Measured: a `float64` saxpy pass 4.4 -> 2.2 instructions per element
  (cachegrind); wall clock (65,536 elements x 100 passes, median of 5
  interleaved runs) 4.07 -> 2.14 ms for `float64` and 1.19 -> 1.02 ms for
  `float32`.

## Typed accumulator loops run in closed form (#730)

A typed self-tail-recursive accumulator loop — counter stepped by ±1,
accumulator updated by `(+ acc E)`/`(- acc E)` with `E` a polynomial of
degree ≤ 3 over the counter, literals and unchanged parameters, exit test
comparing the counter with a literal or an unchanged parameter — now returns
the sum from Faulhaber's formulas instead of iterating. `tailsum` over 10^7
went from 10.3 ms to ~50 ns per call (native caller or membrane).

Semantics do not move: the fast path answers only when it proves, in checked
`i128`, that the loop would finish without a single wrap (counter in range,
no node of `E` overflowing at any visited value, no partial sum leaving
`int64`); otherwise the loop runs as before, so the wrapped result and the
sticky `OVERFLOW` flag are unchanged. Calls under an armed fuel budget
(`with-fuel`) still run the metered loop and exhaust fuel exactly as before.
Embedders can switch it off per thread with
`lamedh::jit::set_closed_form_enabled(false)` (doc-hidden, for differential
testing).

## Typed cons lists in `defun-typed` (PR #731)

- `defun-typed` signatures and bodies accept `(list T)` for `T` in `int64`,
  `float64`, `float32`, `char`, and `(pair A B)` whose halves are such
  scalars or lists. `cons`, `car`/`first`, `cdr`/`rest`, `null`/`endp`,
  `consp` and `nil`/`'()` compile to native code: a cell is a 2-word arena
  buffer, `nil` is word 0, `cdr` of `nil` is `nil`.
- `car` of a list compiles only where the list is proven non-empty: inside
  the else branch of `(if (null x) ...)` (or the then branch of
  `(if (consp x) ...)` / `(if (not (null x)) ...)`) on a local the branch
  never reassigns. Anywhere else the definition is rejected with
  "`car` of a list not proven non-empty", because the interpreter's
  `(car nil)` is `NIL`, which an element type cannot hold.
- Membrane: a list argument is copied in and must hold exactly the element
  type (no `1` -> `1.0` coercion) and be proper; otherwise the call raises
  the usual typed-argument error. On return, any suffix that still points
  into an argument's cells is handed back as the caller's own cells, so
  `eq` identity is exactly what the interpreter gives (cells are
  immutable). A `pair` may be a result but not a parameter (copying a pair
  in would lose its identity). Lists of more than 8,388,608 elements are
  refused at the membrane.
- Plain `defun`, `defun*` and `jit-optimize` never compile list code, and
  refuse natively calling a function whose signature mentions a list, so no
  existing definition changes tier.
- 2-field cells (typed cons cells, pairs and 2-field structs) are bump
  allocated from chunks in the call arena (inline in native code) instead
  of one heap allocation each.
- A native `while` loop frees every arena buffer its iteration rooted at the
  back edge when nothing live there can point into them: every variable
  bound outside the loop is used only as an operand of arithmetic,
  comparison or conversion, or assigned such a value (#212's self-tail-call
  edge, generalized). Freed cell chunks are kept for reuse within the call,
  so such a loop runs in one iteration's memory without faulting in fresh
  pages. Elsewhere, memory is released when the top-level typed call
  returns, as for typed arrays.
- Measured (release CLI, this cloud box): the typed editions of
  `benchmarks/tri-impl` `lists` (3 x build+reverse of 10^6) and `msort`
  (10^5) run at ~18 instructions per cell (cachegrind; interpreter ~5,700).
  `lists` 2.6 s -> ~20 ms (C bump arena 7.1 ms, Rust `Rc` 166 ms); `msort`
  3.4 s -> ~32 ms (C 17.9 ms, Rust `Rc` 316 ms).
- Embedding API: `jit::Value::List { items, origin, tail }` and
  `jit::Value::Pair`; `jit::is_compileable` is true for the list/pair types
  above. **Breaking** for Rust embedders that match `jit::Value`
  exhaustively.

## Faster CLI launch and smaller shipped binary (#734)

- The `lamedh` binary uses mimalloc as its global allocator (new default
  `mimalloc` feature of `lamedh-cli`; `--no-default-features` drops it).
  glibc malloc/free was about 23% of boot instructions. The `lamedh`
  library is unaffected: embedders keep their own allocator. mimalloc is
  built with `no_thp`, because its huge-page advice cost a builtins-only
  boot +1 ms and +5 MB RSS on Linux.
- Script and `-s` runs no longer free the whole interpreter world before
  exiting. Output, exit codes and `(exit n)` are unchanged.
- New Cargo profile `dist` (`cargo build --profile dist -p lamedh-cli`, or
  `cargo install --profile dist`): fat LTO. The release workflow now ships
  `dist` binaries; the x86-64 binary shrinks from 15.3 MB to 12.4 MB.
  `--release` itself is unchanged, so `cargo test --release` and the
  gauntlet keep their build times. One codegen unit was measured and left
  out: it made the tree-walking interpreter up to 38% slower.
- Typed (JIT) code's per-call depth check is an inlined fast path with a
  cold refusal path. Errors and their order (pending error, depth cap,
  native stack) are unchanged.
- Measured against 0.5.0 head b9c2fca (cloud VM): core-world boot 239M ->
  208M instructions (`--release`) and 198M (`dist`); `--library all` boot
  657M -> 584M -> 552M; typed `fib` 800M -> 761M -> 751M. Over 34 CLI
  workloads (interleaved medians of 5) the geometric-mean time is 0.931x
  (`--release`) and 0.917x (`dist`). Single workloads range 0.74x-1.08x
  and 0.80x-1.13x; the slowest are sub-second typed runs (`ack`, `sieve`)
  whose round-to-round spread on this VM is about 8%.

## **Breaking** (Rust embedders): `LispVal` is 16 bytes; a cons cell is one allocation (#728, #427)

- `LispVal` shrank from 24 to 16 bytes on 64-bit targets (a compile-time
  assertion holds it there). Every variant now carries at most one thin
  pointer or one 8-byte scalar:
  - `LispVal::Cons(Shared<ConsCell>)` (was two `Shared<LispVal>`). A cons
    cell is one heap block holding `car` and `cdr` inline instead of two
    reference-counted boxes, so `cons` allocates once instead of twice.
    Build with `LispVal::cons(car, cdr)`; read with `cell.car`/`cell.cdr`
    or `LispVal::as_cons()`. `eq` on conses compares the cell pointer, as
    before.
  - `LispVal::String(Shared<String>)` (was `String`). Copying a string value
    is a reference-count bump instead of a heap copy; strings stay
    immutable values. Build with `LispVal::string(s)`.
  - `LispVal::Extension(Shared<Box<dyn LispValExtension>>)` and
    `LispVal::Native(Shared<Box<NativeFn>>)` (were fat `Shared<dyn ..>`).
    Build extensions with `LispVal::ext(v)`.
- Dropping a long list is still iterative (no stack growth); a world fork
  copies list spines iteratively and keeps shared structure shared.
- Lisp programs see no change.
- Measured (release CLI, startup subtracted; cachegrind instructions and
  dhat allocations per loop iteration), before -> after: self-recursive
  cons build 4,814 -> 3,801 instructions and 3 -> 1 allocations (273 ->
  48 bytes); list walk 5,674 -> 3,710 instructions and 2 -> 0 allocations;
  string variable read 1,406 -> 763; string concat 3,433 -> 2,709; build a
  string list 2,661 -> 1,822 (3 -> 0 allocations); 3-element list 5,018 ->
  4,213; array read/write 5,052 -> 4,454; global read 1,574 -> 1,387;
  hash-table read 3,344 -> 3,003; closure call 3,319 -> 2,994.

## **Breaking** (Rust embedders): a record is one allocation (#427)

- `StructObj` (the payload of `LispVal::Struct`) changed shape:
  `type_name` is now `Shared<str>` (was `String`) and `fields` is the new
  `StructFields` (a `SmallVec<[LispVal; 4]>`, was `Vec<LispVal>`). A record
  of up to four fields is now a single heap block instead of three (the box,
  the name string, the field vector), and `record-new` and the `make-Name`
  constructors share one name string per record type. Build values with the
  new `StructObj::new(name, fields)`; `"NAME".into()` and `vec.into()`
  also convert. Lisp programs see no change.
- Measured (dhat, cachegrind; release CLI): a loop that builds a 2-field
  record and reads a field went from 5 to 3 allocations and 6,898 to 6,695
  instructions per iteration.

## Global references no longer walk the frame chain; `for` and record fields get cheaper (#427)

- A reference to a global (a builtin, a `defun` name, a `def` variable)
  read inside nested `let`/`for`/lambda frames probed every frame on the
  way to the root. Each world now keeps a monotonic bitset of the symbols
  ever bound in any local frame; while a symbol's bit is clear its value
  cell is read directly. A local binding of any kind (parameters, `let`,
  `for`, a runtime `def`, `eval` in a captured environment) sets the bit,
  and that symbol keeps the full walk, so shadowing is unchanged.
- Compiled `for` binds its variable in a one-slot frame instead of a hash
  map frame; the body reads it by slot.
- `record-ref`, `record-with`, `record-new` and the generated
  `make-Name`/`Name-field` functions no longer copy the record's field-name
  list on every call.
- Fix: `def` of a `let` variable inside a function body (a compiled
  `let`) now changes that variable, as it already did at top level.
  Before, the `def` made a second binding the compiled read never saw:
  `(defun h () (let ((y 1)) (def y 8) y))` returned 1, now 8.
- Measured with cachegrind instruction counts per loop iteration (release
  CLI, startup subtracted): global read in a `for` loop 1,922 -> 1,559;
  array `aref`/`aset` loop 6,105 -> 5,016; hash-table `gethash` loop
  3,963 -> 3,331; record field read 5,062 -> 3,782; record construct and
  read 8,969 -> 6,908; closure call 3,630 -> 3,311; self-recursive cons
  build 4,964 -> 4,826 per call.

## Self tail calls reuse their frame (#727)

- A compiled closure that tail-calls a closure with the same frame shape
  (typically itself) overwrites the current frame's slots instead of
  allocating a new frame, when nothing else references the frame (no
  captured closure, no `the-environment` value). A tail-recursive
  cons-building loop now allocates only its cons cells: 3 -> 2 heap blocks
  per iteration. Closures and environments captured on earlier iterations
  keep their own frames.

## Native twins for stdlib list leaves and the stock LENGTH protocol (#724, #725, #726)

- `null`, `consp`, `listp`, `first`/`rest`/`second`, the `c[ad]{2,4}r`
  family, `equal`, `member`, `reverse`, `reverse-aux`, `remove-if-not` and
  `foldl-aux` stay DEFUNs in `lib/` (the checker, the ports and `see-type`
  still read them), but a compiled call whose callee is still the stdlib
  closure now runs a native twin instead of interpreting the body. `length`
  called through the stock protocol (only the stdlib's list/string/array
  instances and fallback installed) runs the kernel `$length` directly.
- A twin stands for its Lisp definition only while nothing that definition
  reaches has changed: the callee itself, every global binding its body
  (transitively) refers to, and for `length` the protocol's instance,
  fallback and dispatch entries. `(defun car ...)`, `(definstance length
  ...)`, a `sethash` into `$protocol-fallbacks`, or a local binding of the
  name all route the call through the Lisp definition again. Twins carry
  into `fork_world` copies only while they still hold in the prototype.
  Results and error messages are the Lisp definitions'.
- `sort` with `<`/`>` (builtin) on a list of integers sorts by key without
  calling the comparator per pair (#726); other comparators and mixed or
  float lists take the general path. Result order is unchanged.
- Behavior notes: `step-count` and `with-fuel` charge a twin call as one
  call, so code that uses these leaves reports fewer steps (e.g.
  `(step-count (equal '(1 2 3) '(1 2 3)))` 118 -> 36). A twin that calls back
  into Lisp (`remove-if-not`, `foldl-aux`) does not re-check its guard
  between elements, so a predicate that redefines a stdlib list primitive
  mid-traversal is not observed until the next call.
- Embedding API: `lamedh::environment::note_global_write()` records a write
  for the twins' guard; every interpreter write path calls it. An embedder
  that assigns `Symbol::value` or mutates a hash table's map directly
  should call it too.
- Measured (release CLI, cloud VM, consing suite, median of interleaved
  rounds, against 0.5.0 head): geomean 1.59x faster over 31 workloads;
  `equal` 764 -> 9.7 ns, `reverse` 591 -> 50 ns, `fold` 599 -> 119 ns,
  `numstr` 3,188 -> 593 ns, `rb-lookup` 19.4 -> 11.2 µs, `bst-lookup` 15.2 ->
  10.5 µs, `simplify` 326 -> 257 µs; `cons-build` unchanged. `(length "K123")` costs 1.05x
  `($length "K123")` per loop iteration in cachegrind instructions (was
  about 8x).

## Boot skips type analysis of stdlib functions that cannot go native (#427)

- Every plain `defun` runs the typed tier's definition-time analysis. Loading
  the embedded stdlib analyzed about 1,465 definitions to make 14 of them
  native, and that was 40% of boot. While an embedded stdlib source loads
  (`with_stdlib`, `with_prelude`, `require` of an embedded module), only the
  names in `lamedh::boot::STDLIB_NATIVE_DEFUNS` are analyzed; every other
  name is left dynamic without analysis, which is what its analysis would
  have decided. User definitions are analyzed exactly as before.
- Measured (release CLI, empty script, cachegrind): 1,463M -> 887M
  instructions (-39%).
- `tests/test_boot_analysis.rs` reruns the full analysis over every embedded
  load order and fails if the list drifts from it. A stale list cannot give
  a wrong result: a native function falls back to the same closure.
- The reader dispatches on a form's first byte for lists, strings, plain
  symbols and the quote family instead of trying every production in turn
  (each attempt also re-interned `QUOTE`, `UNQUOTE` and friends). Forms and
  errors are unchanged; `tests/test_reader_fast_dispatch.rs` compares both
  paths over every Lisp source in the repository. Reading the stdlib costs
  about half as much; boot 887M -> 764M instructions.

## **Breaking**: the CLI starts in the core world; libraries load only when asked for (#427)

- **Breaking.** `lamedh` (script, `-s`, REPL, `--test`) now starts with the
  core: the Prelude plus records (`defrecord`), modules, variants, the type
  table, protocols and the portable checker (`CORE_FILES` in `src/lib.rs`).
  Every other stdlib file is a library that loads only by `(require 'name)`
  or `--library name` (`-l`, repeatable): `json`, `http`, `os`, `match`,
  `rules`, `instrument` (`trace`, `time`, `step-count`), `guard`
  (`with-fuel`), `testing` (`deftest`), `hashtable`, `typed-island`,
  `help-data`, and the rest. Nothing loads on first use. A program that used
  a library without `require` now fails with an error naming the library:
  `Unbound variable: JSON:PARSE — defined by library JSON, which is not
  loaded; add (require 'json) or run with --library json`.
  Migration: add `(require 'name)` for each library the program uses, or run
  it with `--library all` for the old world. `--test` loads `testing` itself.
  `--mcp` and the Rust `Environment::with_stdlib()` are unchanged (whole
  standard library).
- Boot cost (cachegrind, empty script): core 278M instructions (the old
  default was 1,463M before this release; the whole library is now 772M),
  `--prelude` 85M (about 15 ms), `--naked` 1.7M (about 2 ms; builtins and
  special forms only, no `defun`, no `require`).
- Embedder API: `Environment::with_core()` / `with_core_fresh()`,
  `Environment::naked()`, `Environment::with_libraries(&["json", ...])` (the
  core plus those libraries), and `lamedh::load_core`.
- `47-typed-island.lisp` is now the requirable library `typed-island`.
- Every embedded library can be required on its own without a load error:
  `variants` and `protocols` require `condensation` before using it,
  `regex` and `hashtable` call `provide`, and `net` no longer lists its
  record type name as an export (which made `require` warn).
  `tests/test_library_require.rs` checks each library alone, that every
  name the error attributes to a library is bound once that library loads,
  and (since the fix below) that one representative call per library runs
  in a core world with only that library required: loading alone did not
  mean working alone (`rules`, `match`, `guard`, `doc-renderer` and
  `help-system` needed other libraries at call time; see "libraries that
  loaded alone but failed when called" and "Help in the core world").
- Examples and benchmarks that use libraries now `require` them
  (`fibonacci`, `sandbox-fuel`, `symbolic-diff`, `hashtable/bench`,
  `realistic-optjit`); the docs-generation scripts load `doc-renderer` and
  `help-data`.

## Startup: the checker reuses derived callee schemes across definitions (#702)

- Every `defun` is type-checked, and checking derives the scheme of each
  untyped callee from its body (#308). Those derivations were thrown away
  after each definition, so loading the stdlib re-derived the same callees
  thousands of times. They are now kept and reused while nothing they read
  has changed: each name they resolved must still be bound to the same
  lambda, a change to a typed signature, declared scheme or protocol drops
  the entries that read that name, and a change to records, variants,
  generics or host intrinsics drops all of them. A derivation that read an
  enclosing in-flight function is never kept. Types reported by
  `see-type`/`check-type` and compile decisions are unchanged.
- Measured with cachegrind (release CLI, empty script): 1,464M -> 1,322M
  instructions (-9.7%). Most of the remaining gap to 0.4.0 (1,070M) is
  library growth: the stdlib is 40% larger, mostly `46-hm-check.lisp`.
- Embedding API: `jit::set_verify_scheme_cache` and
  `jit::set_scheme_cache_off` (hidden, for tests).

## Typed self-recursion no longer calls the host per iteration to free the arena (#704)

- A native typed function whose parameters and return are all scalar and
  that calls itself took an arena mark at entry and freed back to it on
  every self tail call (#212), each through a host call. Both are now a load
  of a length word kept on the call context; the free runs only when the
  iteration actually allocated. This was the remaining typed-recursion
  regression against 0.4.0. Measured with cachegrind instruction counts
  (release CLI, startup subtracted): `ack(3,8)` 185.1M -> 141.1M (0.4.0:
  147.6M); a 10,000,000-step `tsum` self tail loop 430.1M -> 200.2M (0.4.0:
  219.2M). Arena bounds and results are unchanged.

## `match`, `ematch`, `destructuring-bind` compile their patterns (#688)

- The three forms are macros (they were `defvau` operatives). Each call site
  expands once (cached, #460) into straight-line tests (`consp`, `equal`,
  `car`/`cdr`, `record-brand`) with the pattern variables bound by `let`,
  instead of running `pat-match` and `eval`ing a sealed lambda on every
  call. Measured (release CLI, cloud VM, startup subtracted): a two-clause
  `match` over `(add x y)`/`(mul x y)` in a 20,000-call loop 3.1 s -> 0.25 s
  (about 12x).
- Patterns with `?or` or segment variables (`??xs`) are not compiled: that
  form expands to the original operative (kept as `$match-dynamic`,
  `$ematch-dynamic`, `$destructuring-bind-dynamic`), so its behavior is
  unchanged. Malformed clauses take the same path.
- Behavior notes: test order, repeated-variable checks, `?is` predicate
  calls, `:when` guards, the no-match result and `ematch`'s MATCH-FAILURE
  data are unchanged. Clause bodies are now in tail position. `type-of`
  and help report the three forms as macros.

## The CLI ships concurrency and parallel builtins again (#717)

- `lamedh-cli` depended on the library with `default-features = false` and
  re-enabled only `jit`, so a CLI built on its own (`cargo build -p
  lamedh-cli`, `cargo install`, and the release workflow's `--package
  lamedh-cli`) lacked the `concurrency` and `parallel` features:
  `spawn-thread`, channels and `spawn` were unbound (the `sandbox-fuel`
  example failed) and `par-map!`/`par-fill!` ran without rayon. The CLI now
  has `parallel` and `concurrency` features, on by default, forwarding to the
  library. Workspace builds (`cargo build` at the root) were unaffected.
  Found by the cross-version benchmark (#711).

## Typed recursion: cheaper non-tail native calls

- Every non-leaf direct native call (v0.4.1 onward, from the pending-tail
  resolve added with the float fuzzer fix) made a host round-trip to
  `jit_resolve_pending_tail`; it is now one load and a branch on a flag in
  `Ctx`, and the host call happens only when a cross-function tail call is
  actually parked. Typed `fib(32)` runs ~19% fewer instructions than v0.4.1
  (net of startup, cachegrind: 652M -> 532M, below v0.4.0's 545M);
  `ack(3,7)` 54M -> 49M. Results unchanged. (Recursion regression bisect.)

## Faster interpreted calls, phase 2 (#703)

- Follow-up to #675. Instructions per call (cachegrind): a `FnHandle::call`
  of a one-line `defun` (embedder bench rung A2.6) 2,879 -> 2,243 (1.28x);
  one repetition of `benchmarks/realistic/realistic.lisp` 122.1M -> 98.8M
  (1.24x); standard-library load about 3% fewer. Wall clock (cloud VM,
  median of 5 interleaved): realistic 11.2 -> 8.1 ms per repetition.
- A trampoline entry (every non-leaf `eval` and compiled-code evaluation)
  runs its first step on the caller's form and environment instead of
  taking reference-counted copies of them.
- Constant and variable reads in compiled code return the value directly;
  their recursion-depth check is the same check without taking and
  releasing a frame.
- Slot frames keep up to four parameter or LET values inside the frame, so a
  call or LET with at most four bindings allocates once instead of twice.
- Variable lookup and `SETQ` compare a symbol with its namespace's entry
  without copying the reference, and the SETQ frame walk no longer touches
  reference counts.
- Predicates that answer `T` no longer hash the name `T` to find it.
- Kernel step counts (`step-count`, `with-fuel`), the depth at which
  `recursion limit exceeded` fires, error backtraces and printed output are
  unchanged; `tests/test_call_path_phase2.rs` pins them to values taken
  from the previous build.
- `BuiltinFunc` is now `Copy`.
- **Breaking (Rust embedders):** `Environment::new_child_with_slots` takes the
  slot values as an `environment::SlotVec` (a `SmallVec<[LispVal; 4]>`)
  instead of a `Vec<LispVal>`; `SlotVec::from_vec(v)` converts.

## Compiled `and`, `or`, `let*`; `variant-case` is a cached macro (#427, #687)

- `and`, `or` and `let*` inside function bodies now run in the compiled
  closure IR instead of falling back to the tree-walker. `let*` keeps its
  one-frame sequential semantics exactly (an init sees only earlier
  binders; a closure made by an init sees later binders once bound) and,
  with distinct binders, uses slot-addressed reads. Binders that are
  special (dynamic) or unbindable still take the tree-walker path.
  Measured (release CLI, cloud VM, startup subtracted, 300,000 calls): a
  three-binding `let*` function 585 -> 420 ms, an `and`/`or` predicate
  655 -> 555 ms.
- `variant-case` is a macro (it was a `defvau`), so each call site expands
  once and the expansion is cached (#460). Exhaustiveness is still checked:
  a cheap per-call guard re-runs the full check whenever the variant's
  constructor list changed since expansion, so redefining a variant reports
  a newly non-exhaustive case exactly as before. Errors (non-exhaustive,
  wrong field count, no clause for brand) keep their wording.
  `unwrap-or`-style Option/Result helpers run about 3x faster (20,000-call
  loop 740 -> 230 ms).
- Behavior notes: a `variant-case` clause body is now in tail position, so
  tail recursion through it no longer grows the stack. `type-of`/help report
  `variant-case` as a macro. Malformed clauses expand to the original
  operative (kept as `$variant-case-dynamic`), so their errors are
  unchanged. Kernel fuel: a compiled `and`/`or`/`let*` charges one step
  fewer than the old fallback did (the fallback's hand-off step).

## Faster startup: `with_stdlib()` runs ~17% fewer instructions (#427)

- Interpreter-internal tables (the symbol table and the typed checker's
  substitution, registry and scheme maps) hash with a fast non-cryptographic
  hasher instead of SipHash; they were ~16% of the standard-library load.
  Iteration order of those tables is now deterministic (it was random per
  process before); nothing observable depended on it.
- The type checker's unifier, occurs-check and compileability gate inspect
  types by reference instead of cloning deep type trees on every step.
- The reader skips the six numeric parsers for tokens that cannot start a
  number (anything not beginning with a digit, `-` or `#`).
- Measured (callgrind, `lamedh -s '(+ 1 2)'`, release): 1.769G -> 1.475G
  instructions. The 0.4.1 release is 1.865G, so startup is ~21% cheaper
  than 0.4.1 in instruction terms. Behavior is unchanged.

## Performance: SIMD lanes for elementwise float loops (#705)

- The native JIT runs a counted `while` loop over `float64` or `float32`
  typed arrays in 2-lane (`float64`) or 4-lane (`float32`) SIMD when every
  statement before the increment is a store `(aset out i e)` and `e` uses
  only `+ - * /` over `(aref a i)` reads and loop-invariant values. The loop
  must already qualify for #436's bounds hoisting with step 1; the scalar
  loop finishes the last few elements.
- Results are bit-identical to the scalar loop and to the interpreter,
  including NaN payloads, infinities, signed zeros and subnormals, and when
  arrays are passed twice (`out` the same array as an input). Reductions
  (`(setq acc (+ acc ...))`) are not vectorized, since that would reorder
  the additions; integer loops are not vectorized either.
- Measured with cachegrind (4,096-element arrays): `float64` `out = a + b`
  16.6 -> 8.0 instructions per element, `float32` axpy 16.9 -> 5.7.
  Wall clock (65,536 elements, cloud VM, median of 5 interleaved runs):
  `float64` add 0.59 -> 0.29 ns/element, `float64` axpy 0.55 -> 0.36,
  `float32` axpy 0.60 -> 0.24.

## Performance: more plain `defun` code reaches the typed tier (#427)

- `zerop`, `plusp`, `minusp`, `onep`, `evenp`, `oddp`, `1+`/`add1` and
  `1-`/`sub1` lower to their Core equivalents in both the Rust elaborator and
  the portable checker (`lib/46-hm-check.lisp`), so recursive kernels such as
  `ack` and `tsum` compile with no source edits (`ack` 75 ms to about 1 ms).
  `zerop`/`evenp`/`oddp` pin their operand to int64, as the evaluator accepts
  only integers there. Same stability assumption as `+`, `=` and `abs`:
  redefining one of these names after a typed caller compiled does not retire
  that caller (#673).
- An `if` whose value is discarded (a non-final form of a body, a `while`/`for`
  body, a `let` in statement position) no longer needs its branches to share a
  type. Fixes the v0.4.1 regression where `sieve` stayed dynamic (about 6 s
  against 0.25 s). A tail-position `if` still has to join its branches.

## Fixed: compiled code stops at an out-of-range array access (#709)

- An out-of-range `aref`/`aset`/`fetch`/`store` in compiled typed code (the
  native JIT, the `--no-default-features` closure tier and the reference
  interpreter tier) now ends the call at the faulting access, as the
  interpreter does. It used to record the index error, substitute 0 (or skip
  the store) and keep running until the function returned: a loop whose test
  read past the end, such as `(while (< (aref a i) 100) ...)`, never
  returned, and stores after the fault still changed the arrays.
- Any recorded error in a typed call (index, recursion limit, allocation,
  `code-char`, boxed op) now stops the callers above it too: native code
  checks one flag after each call into a callee that can fail, and the
  interpreting tiers check it between statements, loop iterations, tail-call
  hops and before a store.
- Speed: hoisted loops (#436, #678, #705) are unchanged. A bounds-checked
  access no longer merges a substitute value, so checked loops run fewer
  instructions (a flattened 2-D sum: 13% fewer). Calls to a callee that
  cannot fail (no array access, allocation or boxed op) skip the check; leaf
  calls and recursive `fib` count the same instructions as before.

## Fixed: a typed function that returns an array argument returns that object (#686)

- When a compiled typed function (`defun-typed`, `defun*`, one-door `defun`)
  returns one of its array arguments, the caller now gets that argument
  itself, as from the interpreter: `eq` holds, a later `aset` through the
  result reaches the caller's array, and a `typed-array` stays a
  `TYPED-ARRAY`. Before, the membrane decoded the returned buffer into a
  fresh boxed `ARRAY`.
- Cost: the returned typed array is no longer copied element by element.
  Measured (cloud VM, 16384-element `float64` in-place add, 2000 calls):
  about 15.6 -> 0.7 ns/element, the same as the identical kernel returning
  `int64`.
- An array the function allocated itself is still returned as a boxed
  `ARRAY` copy, unchanged. A string passed as `(array char)` is unaffected.
- Rust API: `JitFlags` gains `pub result_arg: Option<usize>` (the index of
  the returned argument). **Breaking** for embedders that build `JitFlags`
  with a struct literal; use `..Default::default()`.

## Fixed: rebinding a typed name with `def`, `setq` or `set` takes its typed edition out of service (#673)

- `def`, `setq` and `set` over a global function cell, and a `defun` that
  does not compile (`(declare (no-compile))`, `declaim no-compile`), now
  unbind the name from its typed edition, as an untyped `defun`/`defun*`
  redefinition already did (#669). Before, the symbol held the new value
  while typed callers, `jit-call` and `FnHandle` kept running the old typed
  body.
- Typed callers see the same outcome as in #669: an auto-typed caller falls
  back to its dynamic closure and so to the new binding; a strict
  (`defun-typed`) caller errors naming the rebound callee until it is
  redefined.
- The old function value itself keeps working. A `defun-typed` membrane now
  calls its edition by registry id, so a wrapper that captured it (for
  example `defrecord`'s invariant-checking constructor) still runs the body
  it was made for. As a consequence typed code no longer calls an
  invariant-bearing record constructor natively, which bypassed the
  invariant check.
- Wrappers that answer exactly as the wrapped function keep the edition:
  `trace`/`untrace` and `island-install!`'s guards mark their rebinding with
  the plist key `"$keep-typed-edition"`. One-door `defun`'s expansion gains a
  leading `(putp 'name "$keep-typed-edition" 'defun)` so its own `def` leaves
  the edition for the following compile attempt to swap in place.
- Rebinding a lexical variable, or a global cell that does not hold a
  function, does not touch the typed registry.
- Rust API: `Jit::detach`, `Jit::signature_by_id`,
  `Jit::call_entry_aliased_by_id`, and `Environment::jit_id`,
  `jit_signature_by_id`, `jit_call_entry_aliased_by_id`.

## Performance: `float32` array loops under the native JIT (#678)

- #436's loop versioning now covers packed `(array float32)` accesses: a
  counted `while`/`for` over float32 arrays checks bounds once on entry
  instead of on every `fetch`/`store`. Out-of-range loops still report the
  same index error as before.
- `float32` locals (accumulators, temporaries) live in floating-point
  registers, as `float64` locals have since #436, instead of moving between
  integer and float registers on every operation.
- Measured (cloud VM, median of 5): a float32 dot product 2.61 -> 0.72
  ns/element, a two-array float32 fill 1.66 -> 0.84, the wasm-game
  `particles-step!` (10,000 particles) 0.053 -> 0.022 ms and
  `pose-skeleton!` 0.028 -> 0.019 ms. Results are bit-identical.

## Faster dynamic call path (#427)

- A call through `FnHandle::call` of a one-line `defun` runs about 2x fewer
  instructions (5,384 to 2,728 per call, cachegrind, embedder bench rung
  A2.6's shape). Ordinary interpreted calls gain from the same changes, and
  so does loading the standard library (about 7% fewer instructions).
- Resolving a function name no longer copies the closure: a closure is
  shared, so a call costs a reference-count increment where it used to copy
  the parameter names, body and id vectors.
- A host call (`call_function`, `FnHandle::call`, `funcall`/`apply` from
  Rust) of a compiled lambda with fixed arity and no special-variable
  parameter binds its arguments in a slot frame, as calls from compiled Lisp
  code already did, instead of a per-call hash map.
- Constant and variable reads in compiled code skip the trampoline; the
  recursion-depth check and the fuel step they charge are unchanged.
- `SETQ` of a special variable writes its value cell directly instead of
  looking the name up again.
- Float `+ - * /` no longer allocate a buffer for their operands, and
  compiled calls with up to four arguments collect them without allocating.
  Results, including signed zeros and error messages, are unchanged.
- **Breaking (Rust embedders):** `LispVal::Lambda` holds a
  `Shared<Lambda>` (`Rc`, or `Arc` with the `arc-val` feature) instead
  of a `Box<Lambda>`. Code that builds one writes
  `LispVal::Lambda(Shared::new(lambda))`; code that reads one is unchanged.

## Cheaper native-call membrane (#427)

- A native call no longer clones the function's `Arc<NativeEdition>` (an
  atomic increment and decrement per call); it pins the edition with a plain
  counter, and a redefinition during an in-flight call parks the old code
  until the call returns. `JitFnHandle` scalar calls drop from about 42 to
  29 ns on the embedder bench (A3.5, cloud box).
- New `Environment::jit_call_handle_words(&JitFnHandle, &[u64])`: a
  `Value`-free call for all-scalar signatures. Arguments and result are raw
  words (as `NativeFnHandle::call_words`). Integer overflow and division by
  zero are reported as `Err`.
- Raw native entry calls skip the `last_error` write when neither this call
  nor the previous one errored (B2.5 about 8.6 to 7.1 ns).

## Host-vocabulary manifests for `--check`: `declare-host` (#426)

- **`(declare-host NAME [ARITY])`** declares a native the embedding host
  registers, so `lamedh --check` treats `NAME` as bound and arity-checks
  calls when `ARITY` (`N`, or `(MIN MAX)` with `nil` for unbounded) is given.
  Inert at run time (a stdlib macro that expands to `nil`). Pass the manifest
  file with the scripts: `lamedh --check host.lisp ai.lisp`.
- **`Environment::host_manifest()`** (Rust) dumps the live environment's host
  natives as `declare-host` lines; typed host intrinsics carry their arity.
- `examples/game/host.lisp` is the manifest for the game demo, and
  `examples/game/ai.lisp` is now part of the `--check` corpus test.
- `declare-host` is a new stdlib name: a program that defined its own
  `declare-host` keeps working (a later definition wins), but a checker run
  now sees it as a declaration.

## Fixed: redefining a typed function reaches its compiled callers (#427)

- Redefining a function with `defun*`, or with a `defun` that HM compiles,
  now replaces it in place, as `defun-typed` always did. Before, each such
  definition was registered as a new typed function, so typed callers
  compiled against the old one kept running the old body, and a
  `declare-typed` forward reference was shadowed instead of filled in: in
  `(declare-typed (od ...))` followed by `defun*`s of `ev` and `od`, `ev`
  failed with "typed function `OD` called before it was defined".
- A redefinition that changes the callee's types drops its typed callers as
  `defun-typed` does: a `defun` caller falls back to its dynamic definition,
  a `defun*`/`defun-typed` caller errors as stale, naming the callee, until
  it is redefined.
- Redefining a typed function as one that does not compile (a `defun` the
  checker cannot type, a `defun*` that falls back to a lambda, a variadic or
  empty-bodied `defun`) now retires the typed edition, with the same effect
  on its callers. Before, typed callers kept calling the old typed body.
  Rebinding the name with `def`, `setq` or a `(declare (no-compile))`
  `defun` does not retire it yet.

## Fixed: `float32` gaps in the membrane and the checker (#425, #427)

- A `JitFnHandle`/`jit_call_by_id` call whose signature has `float32`
  parameters or result now takes the allocation-free scalar fast path, like
  `float64`; it used to fall back to the full membrane.
- The native checker treats `float32` as a ground non-list type: `(cons k
  2.0f0)` is a dotted pair, not a false type error (the portable checker
  already did this).
- `float32` in a `definstance` signature is a type word, not a type
  variable; the checker selects a float32 instance for a float32 argument
  instead of reporting "no instance for float32".

## Sealed kernels and parallel bulk ops: `sealed-p`, `par-map!`, `par-fill!` (#437)

- **`(sealed-p 'f)`** is `T` when the typed function `f` and every function
  its native code can reach run as native code that needs no interpreter: no
  closure-tier callee, no boxed (interpreter) values, no stale call site.
  Self tail calls, ordinary calls and cross-function tail calls (including
  mutual recursion) are all allowed. **`(why-not-sealed 'f)`** lists the
  reasons it is not, naming the function each concerns. Both are recomputed
  on every call, so a redefinition anywhere in the graph shows at once.
- **`(par-map! kernel arr [chunk-size])`** sets each element `x` of a typed
  array to `(kernel x)`; **`(par-fill! kernel arr [chunk-size])`** sets
  element `i` to `(kernel i)`. Both return the array. The result is exactly
  the sequential loop's: computed from a snapshot, committed all at once, so
  an error leaves the array untouched. When `kernel` is a symbol naming a
  sealed kernel whose signature fits the array (`(T) -> T` for a map,
  `(int64) -> T` for a fill) and no fuel budget is armed, its native code
  runs on a worker pool, `chunk-size` elements per task. If any element
  records a condition (overflow, division by zero, an index error), the
  parallel result is discarded and the op is replayed on the calling thread,
  so the error or flag surfaces exactly as the loop would raise it. Any other
  kernel runs sequentially. Lisp code never runs on a worker thread.
- A bulk op's result buffer reuses the buffer the previous bulk op on the
  same thread replaced, when the sizes fit, so a repeated op does not map and
  first-touch fresh memory each time. One such buffer, up to 64 MiB, stays
  allocated per thread between ops.
- **New cargo feature `parallel`** (on by default; implies `jit`) adds the
  `rayon` dependency for the worker pool. It has one thread per logical CPU
  (`RAYON_NUM_THREADS` overrides) with the interpreter's 512 MiB stack, so a
  recursive kernel has the same depth limit as on the calling thread.
  Without the feature the ops run the sealed native code on the calling
  thread.
- **Embedding API:** `Environment::jit_sealed_blockers` and
  `Environment::jit_with_sealed` (a `lamedh::jit::SealedKernel` with
  `run_bulk`, `BulkFault` on any recorded condition), and
  `lamedh::jit::bulk_threads`.
- A kernel that calls a typed host intrinsic (#430) seals only if every such
  host function was registered with `register_typed_host_fn_send`; otherwise
  `why-not-sealed` names it and the bulk op runs on the calling thread.
- **Performance** (`benchmarks/embedder`, new section E): a 1M-element
  sphere-SDF fill takes 1.23 ns/element with `par-fill!` over a sealed
  kernel, against 4.0 ns/element for the single-threaded NATIVE `defun*`
  loop before this release, on a 4-vCPU VM. Driven from the host through
  `run_bulk`, it takes 0.82 ns/element, level with Rust using rayon.

## Float constants fold in native code (#437)

- A float operation on a constant word (an integer-typed constant reinterpreted
  as `f64`, common after inlining) now uses an `f64` constant, so Cranelift
  folds float arithmetic on constants at compile time. Results are
  bit-identical. Together with #436's bit-cast unwrapping, the whole-loop
  sphere SDF (embedder bench B3) goes from 4.8 to 2.4 ns per evaluation, and
  the single-threaded fill loop (E1) from 4.0 to 2.1 ns per element.

## **Breaking:** freeing a list takes constant stack; `LispVal` implements `Drop` (#619, #652)

Freeing a cons structure recursed once per cell, through both `car` and `cdr`.
On an 8 MiB native thread, dropping a 1,000,000-element list aborted the process
with a stack overflow; under `wasm32`, a 10,000-element list trapped the
instance. `LispVal` now has a `Drop` impl that frees cells whose last reference
is being dropped from a worklist, so freeing takes constant native stack
whatever the length or nesting depth. A list needs no heap allocation to free.

- **Breaking for Rust embedders:** a type with `Drop` cannot be destructured
  by move, so `match v { LispVal::String(s) => s, .. }` on an owned `LispVal`
  no longer compiles (E0509). Match on a reference (`match &v`) or bind with
  `ref`, and clone what you keep. Lisp programs are unaffected.
- Performance: instruction counts (cachegrind) for stdlib load, `fib`, and an
  `eval`/`read-from-string` loop are unchanged (within 0.1%). A cons-heavy
  workload (build, map and free 10,000-element lists) runs about 13% faster by
  wall clock, with 1.8% more instructions; the embedder benchmark is unchanged
  within noise.

## Lists print iteratively at any nesting depth (#619)

The printer walked a list's spine in a loop (#509) but recursed into each
`car`, so printing a deeply nested list used stack per level. Pending tails now
live on an explicit stack: `((((...))))` 100,000 levels deep prints on a 64 KiB
thread. Output is unchanged.

## WebAssembly is a supported, tested embedding target (#652, #618, #619, #653)

`wasm32-unknown-unknown` with `--no-default-features` (interpreter and closure
tier, no Cranelift) is supported. See `docs/wasm.md`.

- **No builtin traps the instance.** A sweep of all 330 kernel builtins found
  eleven that panicked on `wasm32-unknown-unknown` (no clock, process,
  environment or temp directory), and a panic there kills the instance. They now
  signal an ordinary Lisp error: `exit`, `monotonic-micros` (so `time`),
  `os-now*`, `os-monotonic-nanos*`, `os-sleep*`, `make-temp-file`,
  `make-temp-directory`, `os-pid*`, `os-env-list*`, `os-env-set*`,
  `os-env-unset*`. `random` there starts from a fixed seed instead of the clock;
  seed it with `(random-seed! n)`. Native behavior is unchanged.
- **Deep recursion errors instead of trapping.** On `wasm32` each `eval` frame,
  typed call and reader nesting level checks the shadow-stack pointer
  (`lamedh::stack`) and signals `stack exhausted` with 128 KiB left. On other
  targets the check compiles away.
- **Lower `wasm32` defaults, sized for a Chromium Worker** (the smallest engine
  stack measured, where `eval` recursion trapped at about 1,170 frames and typed
  calls at about 460): `DEFAULT_EVAL_DEPTH_LIMIT` 2,000 → 500,
  `DEFAULT_TYPED_CALL_DEPTH_LIMIT` 400 → 200, and the reader nesting limit of
  stdlib and prelude worlds 50,000 → 512 (`reader::STDLIB_READER_DEPTH`).
  **Breaking for `wasm32` embedders** whose programs recursed deeper than the
  new defaults; raise them with `set_eval_depth_limit` /
  `set_typed_call_depth_limit` after measuring your engines. Native defaults
  are unchanged.
- `wasm/`: a standalone harness crate exposing Lamedh to any WebAssembly host
  through a C ABI with no imports, with a node/browser loader that
  re-instantiates after a trap. `conformance/ports/run-wasm.mjs` runs the
  conformance corpus against it (144/144 pass); `wasm/measure/` holds the
  builtin sweep and the depth measurements for node and Chromium. CI's `wasm`
  job runs all three under node.

## Native code speed: hoisted bounds checks, float locals in FP registers (#436)

Observable as speed only; results are unchanged, bit for bit. Measured on the
embedder benchmark (`benchmarks/embedder`, best of 30 passes over 100k
elements):

- **Bounds-check hoisting (#436).** A counted loop over typed arrays —
  `(while (< i n) ... (aref a i) ... (setq i (+ i c)))` or
  `(for (i start end) ... (aref a i) ...)` — is compiled twice. A one-time
  guard on entry (`i >= 0` and `n <= (length a)` for each array) picks a copy
  whose `aref`/`aset` on those arrays have no per-access bounds check, or the
  original checked copy when the guard fails. An out-of-range index reports
  exactly as before. Typed-array fill: 2.40 to 1.22 ns/element (1.1x Rust).
- **Float locals stay in FP registers.** Native locals that hold `float64`
  values are `F64` Cranelift variables, and a float bitcast round trip folds
  away, so a float accumulator no longer moves between integer and FP
  registers on every iteration. Typed-array dot: 2.42 to 0.71 ns/element
  (3.5x to 1.0x Rust). Whole-loop SDF kernel: 1.9x to about 1.0x Rust.

## Native calls to leaf callees skip the boundary guards (#438)

- A native call to a *leaf* typed function (one whose compiled body makes no
  further typed call) no longer calls the host's depth guard
  (`jit_enter_call`/`jit_exit_call`) or the pending-tail resolver around it,
  and a tail call to a leaf is an ordinary direct call instead of a
  pending-tail hand-off to the host. A host call (`jit_call`,
  `JitFnHandle`) into a leaf also skips the pending-tail drain. This is the
  guarantee the Core inliner already relies on for small leaves, extended to
  leaves too big to inline.
- Redefining a leaf into a function that calls (for example one that ends in a
  cross-function tail call) recompiles the native callers that elided their
  guards, so the pending call can never leak into a caller's result.
- Measured on the embedder bench, new rung B3.5 (a native loop calling a
  non-inlined leaf SDF kernel, 1M samples, 5 interleaved runs each): median
  10.3 → 9.6 ns/eval. B2 (per-sample `jit_call`) is unchanged within noise:
  its cost is the membrane, not the guards.
- Observable edge, the same as for an inlined leaf: a leaf call made at the
  recursion limit no longer raises the recursion-limit error itself (the leaf
  cannot recurse, so the next recursive call raises it), and a leaf call made
  after an error is already pending runs instead of being refused (its result
  is discarded with the rest when the error is raised).

## Typed host intrinsics (#430)

Host functions can now be registered **with a native signature** and called
from typed (`defun*`/`defun-typed`) code without aborting compilation. Before,
ANY host call in a typed body was "call to unknown function" and the whole
function stayed interpreted.

- `Environment::register_typed_host_fn(name, f)` takes an
  `extern "C" fn(A…) -> R` over `i64`/`f64`/`bool` (≤ 6 parameters; the
  signature is read off the pointer type, so there is no raw-pointer
  registration to get wrong). `unsafe register_typed_host_fn_send` also marks
  the function Send (thread-safe) for the parallel kernels of #437;
  `Environment::typed_host_fn(name)` / `HostFn::is_send()` query it.
- The elaborator treats the name as a known typed callee (`Core::HostCall`).
  NATIVE code makes a **direct machine call**; the closure and Core
  interpreter tiers call the same function through a word shim, so all three
  executors agree. The name is also bound as an ordinary Lisp function for
  untyped callers.
- Host calls are **opaque effects**: arguments are evaluated left to right,
  exactly once, and no pass reorders, duplicates or drops the call.
  Scalar-only signatures cannot reach an array buffer, so the may-mutate
  write-back analysis is unaffected.
- `(signature 'host-fn)` reports the registered signature, which is how the
  portable HM checker (`46-hm-check.lisp`) types calls to host intrinsics
  instead of treating them as unknown.
- `Environment::jit_host_calls(name)` lists the host intrinsics reachable from
  a typed function; `typed_fn_is_send_safe(name)` is true when all are
  Send-marked (the sealed-kernel query for #437).
- Re-registering a name affects only typed functions elaborated afterwards.
  No capability change: registration is host-side.

## `ToLisp`/`FromLisp` conversion traits (#431)

New `lamedh::convert` module: `ToLisp`/`FromLisp` for integers, `f64`/`f32`
(`f32` widens), `bool`, `String`/`&str`, `Vec<T>`, `Option<T>`, tuples (≤ 6)
and `()`; `args.parse::<(f64, f64, String)>("NAME")?` for host builtins, with
errors naming the function, argument position, expected type and value; and
`Environment::register_fn_typed(name, |(x, y): (f64, f64)| Ok(..))`. Purely
additive.

## Dependencies

- `rustyline` 17.0.2 → 19.0.0 for the CLI REPL (supersedes #657).

## Embedder benchmark: rung D

`benchmarks/embedder` gains a host-accessor-per-iteration rung comparing an
interpreted loop + untyped host builtin, a NATIVE loop + typed intrinsic, and
Rust.

## `float32`: true single-precision scalars and packed `(array float32)` (#425)

An explicit `float32` now computes in f32: every arithmetic step rounds to
single precision, on every tier (interpreter, typed Core interpreter, closure
backend, Cranelift native). The ambiguous `float` stays float64.

- **Syntax:** `1.5f0`, `1f3`, `-2.5F-3` read as float32 (parsed directly to
  f32, no double rounding) and print as `1.5f0`. `(float32 x)` rounds to the
  nearest f32; `float32p` tests for one. `floatp` and `numberp` are true of a
  float32; `type-of` gives `FLOAT32`; JSON writes it as a plain number.
- **Contagion (untyped):** f32 with f32 gives f32; an integer with an f32
  gives f32 (the integer rounds to f32); anything with a float64 gives float64
  (the f32 widens exactly). Comparisons are exact. `=` is numeric across
  precisions; `equal` tells `1.5f0` from `1.5`. `sqrt`, `sin`, `cos`, `tan`,
  `exp`, `log` and `expt` of an f32 compute in f64 and round once to f32.
- **Typed code:** `float32` is a type for `defun-typed`, `declare-typed`,
  `defun*` inference, records, the portable checker and typed islands. f32
  and f64 never mix implicitly: convert with `(float x)` or `(float32 x)`. An
  integer literal beside an f32 operand becomes an f32 constant (in a
  comparison only when it is exact, |n| ≤ 2^24), as it does for float64.
- **Arrays:** `(typed-array n 'float32)` stores elements packed, 4 bytes each
  (half the memory of float64). Storing a float64 into one rounds to f32.
  Embedders get a zero-copy `&[f32]` / `&mut [f32]` view with
  `TypedArrayObj::with_f32_slice{,_mut}` and build one with
  `TypedArrayObj::from_f32_slice`. `array-add!`, `-sub!`, `-mul!`, `-div!`,
  `-scale!`, `-fma!`, `-neg!` now also accept typed arrays.
- **Native code:** elementwise f32 array ops run 4 lanes per instruction
  (F32X4). `array-sum`/`array-dot` over f32 use one fixed 16-lane summation
  order on every tier, so compiled and interpreted results are bit-identical.
  A typed f32 `sqrt` lowers to the single-precision instruction. Raw native
  entries take and return f32 (`NativeTy::Float32`, `call_f32x1`,
  `call_f32x3`).
- Typed host intrinsics (#430) accept `f32` parameters and results
  (`extern "C" fn(f32, …) -> f32`), passed in single-precision registers.
- A typed function that reads or writes an array before its element type is
  known to be float32 is not compiled (the blocker says to annotate it
  `(array float32)`); it runs interpreted.
- **Breaking (Rust embedders):** new variants `LispVal::Float32`,
  `ElemTy::Float32`, `NativeTy::Float32`, `jit::Value::Float32`,
  `jit::Ty::Float32` and two `BuiltinFunc` variants break exhaustive matches.
  **Breaking (Lisp):** `FLOAT32` is a reserved type name, and `floatp` is true
  of a float32.
- float64 behaviour is unchanged.

# v0.4.1 — 2026-12-08

## **Breaking:** `min`/`max` follow IEEE 754-2019 for floats; int literals are not coerced (#530, #616)

- **Untyped calls** (the interpreter): `min`/`max` are `a -> a -> a` over one
  numeric type. With any float argument the result is a float, so
  `(max 0.5 1)` is `1.0` (was `1`). All-fixnum calls are unchanged.
- **Floats** follow IEEE 754-2019 `maximum`/`minimum`: a NaN argument makes the
  result NaN, and `-0.0` orders below `+0.0`. So `(max -0.0 0.0)` and
  `(max 0.0 -0.0)` are both `0.0`, and `(min 0.0 -0.0)` and `(min -0.0 0.0)`
  are both `-0.0`. Previously the result could depend on argument order and
  could drop a NaN.
- **Typed code**: the operands of `min`/`max` must share one type. An integer
  *literal* beside a `float64` operand is a type error, not a coercion:
  `(defun-typed (f float64) ((x float64)) (max x 1))` is rejected in the native
  elaborator and the portable checker alike, as on `main` before #530. Write
  `1.0`. Compiled float64 `min`/`max` implement the same IEEE rule as the
  interpreter, so the two agree on NaN and signed zeros.
- Unchanged: `+`, `-`, `*`, `/`, `quotient` and the comparisons still coerce an
  integer literal beside a `float64` operand (literal-only; an int64 variable
  or expression beside a float64 is still a type error). Ported to the SBCL
  library and `lamedh-asm`.

## Twelve reader, evaluator, OS and stdlib defects (#617)

Found by a bug bash and confirmed by two independent verifiers; each has a
regression test.

- **Reader:** an empty `;` comment no longer raises a parse error; a discarded
  `#+`/`#-` form that ends a list no longer makes the list unreadable; a
  `#S(...)` literal at the depth limit returns the depth error instead of
  underflowing.
- **`make-temp-file`, `make-temp-directory`:** a prefix containing a path
  separator, NUL or `..` is an error. Under `TEMP-FS` alone these could create
  paths outside the temp directory. **Breaking:** code that passed such a
  prefix now errors.
- **Dynamic parameters:** a function with duplicate dynamic parameter names
  restores the saved values in reverse order, so the original global comes back.
- **Compiled `COND`:** a fallback to the interpreter evaluates only the
  remaining clauses; earlier test forms no longer run twice.
- **`isqrt`** is exact above 2^53. **`code-char`** rejects code points at or
  above 2^32 instead of truncating them.
- **`os-env-set*`, `os-env-unset*`** return `:INVALID-ARGUMENT` for names or
  values that `std::env` rejects (empty or containing `=` or NUL), where they
  panicked. **`os-signal*`** rejects pids at or below 0 or above `i32::MAX`
  before the policy check. **Breaking:** signalling a process group (pid 0 or
  a negative pid) is now an `INVALID-ARGUMENT` error.
- **Optimizer:** constant folding of `/` declines `i64::MIN / -1`.
- **`max`, `min`** reduce in constant stack depth (superseded by the IEEE
  rewrite above, which keeps that property).

## Typed-call depth cap is configurable; lower defaults on `wasm32` (#619, #625)

The non-tail call cap for typed (compiled) code was a hard-coded 50,000,
sized for the 512 MiB `with_large_stack` thread, and `set_eval_depth_limit`
did not affect it. A host with a small stack (a browser, via `wasm32`)
overflowed its stack long before 50,000 and trapped, which kills the WASM
instance. The cap is now a per-thread setting:

- `lamedh::set_typed_call_depth_limit(n)` and `lamedh::typed_call_depth_limit()`
  set and read it. The value is sampled when a top-level typed call starts, so
  the native call path reads a plain field. A typed `fib 35` showed no
  measurable slowdown (noisy run on a busy machine).
- `DEFAULT_TYPED_CALL_DEPTH_LIMIT` is 50,000 natively, so native behavior is
  unchanged.
- On `wasm32` the defaults are lower: 400 typed calls and, for the tree-walker,
  `DEFAULT_EVAL_DEPTH_LIMIT` of 2,000 instead of 10,000. Measured under node,
  deep recursion now returns a recursion-limit error and the instance keeps
  working. See `docs/embedding.md`.

## `EQ` on cons cells is pointer identity (#454)

`EQ` returned `NIL` whenever either argument was a cons cell, so `(eq x x)` was
false for a list. It now compares the cells' identity: `(let ((x (list 1))) (eq x x))`
is `T`, and two separately built cells are still not `EQ`. `EQUAL` and every
other `EQ` case are unchanged. KERNEL.md Part IV states the rule.

## Reader: `#\c` characters, `#(...)` arrays, `#+`/`#-`, `+NAME+` symbols (#526, #527, #459, #463)

- `#\a`, `#\(`, `#\Space`, `#\Newline`, `#\Tab` read as the existing `Char`
  value, the same as `'a'` (#526). `--fmt` and the incomplete-input detector
  skip them.
- `#(e1 e2 ...)` reads as an array literal. Elements are not evaluated, and the
  array is built once at read time (#527).
- `#+feature form` and `#-feature form` are CL-style reader conditionals. A
  feature expression is a symbol (case-folded, leading `:` optional) or
  `(and ...)`, `(or ...)`, `(not e)`. A form guarded by an absent feature must
  still parse, but yields no value at the read site. Each environment carries a
  reader-feature set, seeded with `RUST`, `READER-FLOATS`, `READER-RADIX` and
  `READER-BLOCK-COMMENTS`; it is separate from sandbox capabilities. Embedders
  use `Environment::enable_reader_feature`, `disable_reader_feature`,
  `reader_feature_enabled` and `reader_features_list` (#459).
- A leading-`+` symbol such as `+NUMERIC-PRECISION-MODEL+` reads as one token.
  Before, the `+` operator consumed the first character and stranded the rest
  (#463).

## Number tokens must end at a delimiter (#503)

A token that starts like a number but is not a complete one was split into a
number and a symbol: `123abc` read as `123 ABC`, `2.0.3` as the dotted pair
`2.0 . 3`, `1-2` as `1 -2`. It is now a parse error naming the token. `1+` and
`1-` alone remain symbols. Also:

- `1e5` (exponent-only float) reads as `100000.0`; before it read as `1 E5`.
- Octal accepts a lower-case `q` suffix: `177q` is 127.
- `Q`, `H` and `#x` literals are parsed with the sign attached, so
  `-8000000000000000H` is `i64::MIN`.
- An out-of-range or invalid-digit `Q`/`H`/radix literal (`8Q`, `#xFG`,
  `8000000000000000H`) is a parse error. It no longer falls through to the
  decimal parser.

## Arrays print their contents (#527)

`(print (list->array '(1 2 3)))` used to print `<array:3>`. It prints `#(1 2 3)`, and
the reader accepts that back. Arrays longer than 100 elements print the first
100 followed by an unreadable `#<...N more>` marker, so an abridged array never
reads back as a shorter one; channel and spawn serialization use the new
`printer::print_unabridged`, and `printer::ARRAY_PRINT_LIMIT` is 100. An array
that contains itself prints `#<circular-array>` at the back-reference. Typed
arrays print as `#<typed-array:int64 1 2 3>`, which is not readable.

## Printing a long list is linear (#509)

List printing rebuilt the tail string at every cons and recursed once per
spine cell: 400,000 elements took 41 s and 10^6 did not finish. The printer now
appends into one buffer and walks the spine in a loop. Output is byte-identical.
(The 41 s figure is from the commit message, not re-measured.)

## Two-operand `if` is an error inside function bodies (#506)

KERNEL.md specifies `IF` with exactly three operands. The tree-walker enforced
it, but the closure compiler used for function bodies accepted `(if c t)` with
an implicit `NIL` else, so the same form errored at top level and returned a
value inside a `defun`. Every path now signals `if takes exactly three
arguments`. Both optimizers (`optimizer.rs`, `lib/11-optimizer-vau.lisp`) fold
only the three-operand form; `opt-pass-if` no longer completes `(if c t)` to
`(if c t nil)`. Use `when`. **Existing code that relied on the implicit else
now errors.**

## Fuel exhaustion cannot be caught by the fence it exhausts (#457, #502)

- Exhausting the kernel fuel budget disarmed the counter, signalled an ordinary
  condition, and let guest code wrap `HANDLER-CASE` around it inside the same
  `WITH-FUEL` fence. A handler that never returned got unlimited fuel. Exhaustion
  now signals `LispError::FuelExhausted`, a control-flow signal that guest
  `HANDLER-CASE`/`ERRORSET` do not intercept. Only the owning `WITH-FUEL` form
  converts it back to a catchable error when it leaves the fence. A fixed,
  non-renewable grace allowance of 256 steps lets `UNWIND-PROTECT` cleanup and
  the fence's own bookkeeping run. Each fence gets its own allowance.
  KERNEL.md Part X/XIII moves from permitted to MUST (#457).
- Typed (`defun-typed`, compiled `defun*`) loops escaped `with-fuel`, `--fuel`
  and `--mcp`. When fuel is armed a typed call now runs on the reference
  interpreter, which charges one step per `while`/`for` iteration, self tail
  call and function entry. Armed fuel therefore costs the native speedup (#502).

## Evaluator fixes: dynamic `LET`, `T`/keyword binders, long `,@` splices (#237, #633)

- `LET` evaluates every init before installing any dynamic binding. With
  `*X*` = 1 and `*Y*` = 10, `(let ((*x* *y*) (*y* *x*)) (list *x* *y*))` gave
  `(10 10)`; it is `(10 1)`, as over lexical names. A failing init leaves no
  dynamic binding behind.
- `DEFINE`, `DEFMACRO`, `DEFEXPR` and `LABEL` reject the constant `T` and
  keywords as names, as `DEF`, `SETQ`, `LET` and lambda lists already did.
  `(defmacro t ...)` used to overwrite the global `T`. **Code that bound `T` or
  a keyword with these forms now errors.**
- Splicing a very long list with `,@` (`` `(0 ,@big) `` over hundreds of
  thousands of elements) completes; it overflowed the native stack and aborted
  the process. Splice order, dotted tails and error messages are unchanged.

## `dotimes` binds a fresh variable per iteration (#528)

`for` reuses one counter slot, so closures made in a `dotimes` body all saw the
last value: `(2 2 2)`. Each closure now sees its own iteration's value:
`(0 1 2)`, as with `dolist`. `dotimes` rebinds only when the macro-expanded
body can build a closure, so a closure-free body keeps the plain `for` and its
native compilation.

## `VAU` parameter binding fixes (#461, #462)

- A `VAU` whose parameter name is a dynamic variable (`DEFDYNAMIC`/`DEFVAR`)
  saw the global value instead of the operand list or calling environment. It
  now guards the parameter like macros and fexprs do, and restores the prior
  value on exit (#461).
- `VAU` construction and `APPLY` on a fexpr or `VAU` bound the parameter name
  by re-interning it, so a gensym or foreign-table symbol could bind an id the
  body never resolved. Both paths use the canonical binder id (#462).

## Macro expansion is cached per compiled call site (#460)

A macro call inside a `defun`/`lambda` body expands once, on the first call
through that site, and the compiled expansion is reused. **Behavior change:** a
macro body that reads global or dynamic state observes it once per call site,
not once per call, as in Common Lisp. Redefining the macro invalidates the site.
Fexprs and `VAU` operatives still run fresh every call. The tree-walker,
`macroexpand` and `APPLY` on a macro are not cached. `fork_world` resets the
cache so no prototype-world cells cross the fork. See Rust embedding API for the
`LispVal::Macro` type change this required.

## **Breaking:** integer/float comparison is exact (#516, #637)

`=`, `<`, `>`, `<=` and `>=` on a mix of integer and float rounded the integer
through `f64`, so integers above 2^53 compared equal to neighbouring floats:
`(= 9007199254740993 9007199254740992.0)` was `T`. The comparison is now exact,
and it is `()` (like Common Lisp). KERNEL.md Part V states the exact rule (it
had specified `f64`, #553), and the SBCL port follows it; lamedh-asm still
compares as `f64` (#639). Float-with-float and integer-with-integer
comparisons are unchanged, and NaN is unordered as before. `<=` and `>=` over
more than two arguments are `<` or `=` per pair, so a NaN makes them false.

In typed code, an integer literal beside a `float64` operand elaborates as a
float constant only when `|n| <= 2^53`. A larger literal stays `int64` and the
mixed comparison is a type error, in the native elaborator and the portable
checker alike. **Typed code comparing a `float64` with an integer literal above
2^53 now fails to compile.**

## Arithmetic edge cases (#514, #518, #507)

- `(ash x n)`: a shift of `i64::MIN` saturated incorrectly (the negation
  wrapped, and panicked in debug builds). `(ash 1 MIN)` is 0 and `(ash -1 MIN)`
  is -1. A left shift sets `OVERFLOW` exactly when bits are lost: `(ash 0 100)`
  no longer flags and `(ash 3 63)` does. Compiled constant-shift `ash` follows
  the same rule (#514).
- `(abs -0.0)` returns `0.0`; `-0.0` is not `minusp`, so it came back unchanged
  in both the interpreter and the typed tier. The integer path, including the
  wrapping `abs` of `i64::MIN`, is unchanged (#518).
- `(expt 2.0 4294967296)` returned `1.0`: the `i64` exponent was truncated to
  `i32`. `jit::float_powi` uses `powi` when the exponent fits in `i32` and
  `|x|.powf(e)` with the sign restored from the exponent's parity otherwise. The
  evaluator and the typed JIT share it (#507).

## Errors (#520, #521)

- Non-callable values in "Not a function" and in introspection/`for` type
  errors printed with Rust `Debug` (`Symbol("COMPILED-P")`, `Number(5)`). They
  print with the Lisp printer. A quoted symbol that names a function now says
  `(pass the function it names with #'NAME)`; a macro, fexpr or `VAU` says it
  cannot be applied (#521).
- The recursion-limit hint named `set_eval_depth_limit`, a Rust-only API. It now
  names `lamedh --max-depth N`. Lisp gains `(eval-depth-limit)` and
  `(set-eval-depth-limit! n)`; the setter can lower and restore the limit but
  never raise it past the host's ceiling. Toplevel backtraces collapse runs of
  identical frames: `F (×9998) ← MAIN` instead of `F ← F ← …`. `LAST-BACKTRACE`
  is unchanged (#520).

## Host-trait globals (#463)

`+HOST-TRAITS+` is an alist of `(AXIS . VALUE)` pairs (KERNEL.md Part XII), bound
in every environment. `+NUMERIC-PRECISION-MODEL+` is bound directly. This host
reports `WRAPAROUND-64`. Portable code reads the model instead of probing
`OVERFLOW`.

## `hash-code` builtin (#474)

`(hash-code v)` returns a fixnum hash that agrees with `EQUAL` (`EQUAL` values
have equal codes). It covers identity-compared values (arrays, hash tables,
environments). The underlying `Hash` impl now also hashes closures, macros,
fexprs and `VAU` operatives through their captured environment's pointer; they
were unhashable by value before. Rust: `lamedh::hash_code`.

## New forms: `labels`, `eql`, `type-of`, `make-list`, `string-length`, `parse-integer :junk-allowed`, `ematch` (#526, #529)

- `labels` (`lib/12-control.lisp`) binds local functions that recurse and
  mutually recurse. It expands to `let` + `setq` over lambdas.
- `eql` (an alias of `eq`: numbers compare by type and value, characters by
  value), `type-of`, and `make-list` (`:initial-element`) are in
  `lib/21-cl-compat.lisp`. `eql`, `type-of` and `string-length` have declared
  schemes in `lib/28-types.lisp`.
- `string-length` aliases `string-length*`.
- `(parse-integer s :junk-allowed t)` parses the leading `[sign]digits`:
  `(parse-integer "12x" :junk-allowed t)` is 12.
- `ematch` takes `match`'s clauses and signals an error whose `ERROR-DATA` is
  `(MATCH-FAILURE datum)` when no clause matches; `match-failure-p` recognizes
  it. `match` keeps its `NIL` fall-through. The `match` help now says that bare
  symbols are literals and only `?`-prefixed symbols bind (#529).

## Unicode-aware case conversion and character classes (#519)

`char-upcase`, `char-downcase`, `string-upcase`, `string-downcase`, `alpha-p`,
`alphanumeric-p`, `char-upper-p` and `char-lower-p` were ASCII range checks.
They sit on new kernel primitives backed by Rust's Unicode tables:
`string-upcase*`/`string-downcase*` (full case mapping: `"straße"` becomes
`"STRASSE"`) and `char-alphabetic-p*`/`char-numeric-p*`/`char-uppercase-p*`/
`char-lowercase-p*`. `char-upcase`/`char-downcase` keep their one-character
contract through the one-to-one mapping, so `ß` is returned unchanged. ASCII
behavior is identical. `digit-p` and `whitespace-p` stay ASCII; the reader's
symbol case folding is unchanged.

## Constant-stack and linear-time list and string functions (#504, #510)

- `mapc` returned `LIST` after its recursive call, so `mapc`, `dolist` (which
  expanded to it) and `alist->hash`/`clrhash` used one eval frame per element
  and failed at the 10,000-frame limit. `mapc` now walks with a tail-recursive
  helper; `mapcan` and `mapcon` collect in reverse and `append`/`nconc` right to
  left, with the same call order and concatenations as the nested form;
  `dolist` expands to a `while` loop over a gensym tail and binds `VAR` freshly
  with `let` (#504).
- `string->list`, `string-split`, `string-join` and `remove-duplicates` were
  quadratic. The first three wrap new one-pass kernel primitives
  (`string->list*`, `string-split*`, `string-join*`) and keep the documented edge
  cases (empty delimiter, single-element join). `remove-duplicates` uses an
  `EQUAL`-keyed hash set for numbers, strings and symbols and a member scan for
  other elements (#510).

## `time` measures native execution (#511)

`time` called `step-count`, which arms kernel fuel; armed fuel skips the native
fast path of auto-compiled functions, so `time` clocked the interpreter. `time`
now evaluates without arming fuel and prints `(TIME-MS ms)`. Inside an
already-armed fence it still reports steps (`(TIME-MS ms STEPS n)`). `step-count`
is unchanged. There is a new `time` help entry.

## `lib/45-hashtable.lisp`: a hash table in pure Lamedh (#458)

An optional `hashtable` module: open addressing with indirection. A
`typed-array` of `int64` buckets is the probe index; parallel general arrays
hold keys and values. It grows by doubling before the live-plus-tombstone load
reaches 0.7. API: `make-lht`, `lht-p`, `lht-get`, `lht-has-key-p`, `lht-put!`,
`lht-remove!`, `lht-count`, `lht-keys`, `lht-each`, `lht->alist`, `alist->lht`,
`lht-clear!`. `make-map`, `map-p` and the `map-*` macros pick the native
`hash-table` or an LHT per host. Key equality follows `EQUAL`: `0.0` and `-0.0`
hash alike and `NaN` finds `NaN`. It uses only primitives KERNEL.md Part XI
requires, so it runs on hosts without the native `hash-table`. Tests:
`tests/lisp/72-lamedh-hashtable.lisp`.

## Stdlib fixes: `regex:find` START, `url:parse` empty authority, `~,Nf` on large values (#635)

- `(regex:find re s start)` searches the whole string from `START`, so `^` and
  `\b` see the text before it. It sliced `S` at `START`, so `(regex:find
  (regex:compile "^h") "xhh" 1)` matched at 1 and `\bfoo` matched inside
  `"afoo"`, unlike `regex:find-all`. Offsets are still relative to `S`.
- `url:parse` returns `HOST` `""` for an empty authority (`file:///etc/passwd`)
  and still `NIL` when there is no `//`. `url:build` of that result now
  round-trips; it returned `file:/etc/passwd`.
- `(format nil "~,2f" n)` no longer wraps or saturates: `123456789012345678`
  printed `-61010651724749834.76` and `1e17` printed `92233720368547758.07`.
  `(format nil "~,20f" 0.5)` raised "exponentiation overflow". Integers, floats
  whose scaled value exceeds `i64`, and digit counts above 18 take a string
  path. In-range output is unchanged.

## Help text corrections (#508, #517)

Documentation only, no behavior change. `rplaca`/`rplacd` help claimed Lisp 1.5
destructive mutation; the builtins return a fresh cons and leave the argument
unmodified (restoring mutation is tracked in #553). `mod` help claimed a
divisor-signed result; `mod` is Euclidean (`0 <= r < |y|`), so `(mod 7 -2)` is 1.
The manual, `docs/functions/arithmetic.md` (its `(mod 10 -3) => -2` example was
wrong), `docs/generated-reference.md` and `llms.txt` are corrected, and tests
evaluate each documented example.

## Un-annotated `defun`/`defun*` compile under the checker's monomorphic scheme (#512)

Codegen resolves operand types eagerly, so `fib`'s `(+ (fib ...) (fib ...))`
saw the recursive call's unsolved return type and reported "`+`: cannot infer
operand type" although the checker had inferred `(-> (INT64) INT64)`. When the
checker's scheme is monomorphic and compileable it now seeds codegen's
signature as pins. The portable gate (`hm-compile-lambda`, `hm-compile-group`,
`island-discover`) seeds the same pins. Checking-only builtins (`CAR`, `NULL`,
`VARIANT-CASE`, ...) now block with "builtin `X` is not supported in compiled
code" instead of "call to unknown function", natively and portably. Naive
recursive `defun`s now compile natively, so two guards were added: after the
typed call cap, native frames refuse every call once an error is pending (a
`defun-typed` `fib 100000` was OOM-killed from exponential work), and the
membrane skips native retries in a fallback taken because native failed.

## More forms compile: `quotient`, `remainder`/`rem`, `let*`; int literals beside `float64` (#522, #530, #513)

- `quotient` is an alias of `/` (same arity, int64 and float64, same flags).
  `remainder`/`rem` compile to a truncated `BinOp::Rem`, int64-only like the
  evaluator: division by zero raises `Division by zero`, and `MIN rem -1` is 0
  and sets `OVERFLOW`. `let*` desugars to nested single-binding `let` and
  accepts only the `(name init)` pair shape (#522).
- An integer literal beside a `float64` operand in `+ - * /` or a numeric
  comparison elaborates as the float constant: `(+ x 1)` compiles with `x`
  `float64`. Literals only; an `int64` variable is never coerced. N-ary `-` and
  `mod` do not coerce, and neither do `min`/`max` (see the `min`/`max` entry
  above). The portable checker also coerces for `quotient` (#530).
- A `cond`/`when`/`unless`/`case` that ends a `let`, `let*` or `progn` whose
  value is discarded now desugars in statement mode, so it compiles instead of
  failing with "`if` branches disagree" (#513).

## Compiled loops return `NIL` in value position (#524)

A compiled `for`/`while`/`dotimes` evaluated to int64 `0` where the
interpreter returns `NIL`. The elaborator types the loop value `bool` (the word
is still 0, which native code carries as `false`), so a tail-position loop
returns `NIL`. Using the value as a number fails to unify and the function
stays interpreted. Statement-position loops are unchanged.

## Checker: `t`/`nil` functions type as `bool` (#505)

`t` elaborated as the gradual `any`, so a `defun*` returning `t`/`nil` left its
return variable free and generalized to `forall a`; an arithmetic caller was
reported `CHECKED` and failed at runtime. In checking mode, in both the native
and the portable checker: `t` is `bool`; a branch ending in bare `nil` that
meets `bool` is `bool`; an `any` body forces the return to `any`; an `if` with
an `any` branch joins to `any`.

## Typed JIT: redefinition and float negation fixes (#634)

- Redefining a typed function with the same arity but different parameter or
  return types left every compiled caller on the old ABI: with `inl` redefined
  from `int64` to `float64`, a caller `(* (inl x) 2)` multiplied the float
  result word as an integer. Callers cannot be re-elaborated, so each direct
  caller's body is now dropped (the policy of `docs/typed-jit-design.md`
  section 3.5). A strict call reports the stale caller and the callee that
  changed; an auto-typed `defun` falls back to its dynamic closure; redefining
  the caller revives it. Functions that had inlined a dropped caller are
  rebuilt.
- A `defun-typed` redefinition that the checker rejects keeps the previous
  signature. It used to install the new signature over the old, still-running
  body, so `see-type` reported the rejected signature and calls misread the
  result word.
- `(- x)` on `float64` is IEEE negation: `(- 0.0)` is `-0.0` in compiled code,
  as in the evaluator. It compiled to `+0.0`.

## Native-tier correctness fixes (#500, #501, #429)

- The auto-typed membrane treated every native `Err` as "arguments did not fit"
  and re-ran the dynamic closure, so a body that had stored into a zero-copy
  typed array and then errored ran its side effects twice, and a
  recursion-limit error could become a silent wrong answer. `Jit::call_entry_aliased`
  returns `JitEntry::Declined` for rejections before the body runs and
  `Entered` once it has; only `Declined` falls back (#500).
- `elab_min_max_compiled` and `elab_array_alloc` reserved temp slots after
  elaborating their arguments, so a nested temp user overwrote the outer
  argument: `(max b (min x 9))` with `b=5, x=1` returned 1, and a Container
  With Most Water kernel returned 8 instead of 49. Slots are reserved first
  (#501).
- Float-touching functions did not compile natively at all (the bitcast carried
  invalid flags), and a callee's pending cross-function tail call could replace
  the caller's own result. Both are fixed through `jit_resolve_pending_tail`.
  Native codegen failures now print the full verifier detail to stderr instead
  of being swallowed (#428, #429).

## Elementwise array ops are vectorized (#525)

`array-div!`, `array-scale!`, `array-fma!` and `array-neg!` lower to the same
2-lane Cranelift SIMD loop plus scalar tail as `array-add!`/`-sub!`/`-mul!`,
replacing the `jit_array_op` trampoline. `array-fma!` uses Cranelift `fma`
(fused, one rounding), so every tier stays bit-identical.

## Native code speed (#434, #435, #442)

Observable as speed only; results are unchanged. Figures are the ones reported
in the commit messages and were not re-measured for this release.

- The Cranelift optimizer is on. `JITBuilder::new` defaults to `opt_level=none`,
  so no optimization pass had run on any native edition. Whole-loop SDF kernel:
  3.3x to 2.8x of Rust; typed-array dot: 3.9x to 3.0x (#434).
- Native locals are cranelift-frontend SSA `Variable`s instead of stack slots,
  and overflow-flag stores are cold. Whole-loop kernels reach 2.0x Rust (#435).
- `Jit::call_by_id` gives all-scalar signatures a stack word buffer and no
  write-back machinery. `jit_call` 215 ns to 92 ns; a pinned `JitFnHandle`
  41.5 ns (Rust floor 2.2 ns) (#442). See Rust embedding API.

## Rust embedding API

- **Breaking:** `LispVal::Macro` holds `Shared<Macro>`, not `Box<Macro>` (#460,
  7a32b81). `Shared` is `Rc` by default and `Arc` with the `arc-val` feature.
  Before: `LispVal::Macro(Box::new(m))`. After: `LispVal::Macro(Shared::new(m))`
  (`lamedh::Shared`). Matching `LispVal::Macro(m)` still reaches fields through
  deref (`m.params`, `m.body`). Code that moved the macro out of the box
  (`let mac: Macro = *boxed;`) must clone instead: `(*m).clone()` (`Macro` is
  `Clone`). `PartialEq` stays structural, so `EQUAL` on macros is unchanged;
  identity comparison is now available as `Shared::ptr_eq`. `Code::Call` also
  gained an `expansion: SharedCell<Option<CachedExpansion>>` field; hosts that
  construct or exhaustively destructure `Code::Call` must add it.
- **Breaking:** `LispError` gains `FuelExhausted` (#457). An exhaustive `match`
  on `LispError` needs a new arm. A host that arms fuel directly, outside a Lisp
  `WITH-FUEL` fence, sees `FuelExhausted` (displayed `Error: fuel exhausted
  (kernel step budget)`), not a `Generic` error; only the owning `WITH-FUEL`
  form converts it.
- **Breaking:** new variants on public enums break exhaustive matches.
  `BuiltinFunc`: `HashCode`, `EvalDepthLimit`, `SetEvalDepthLimit`,
  `ArrayDivBang`, `ArrayScaleBang`, `ArrayFmaBang`, `ArrayNegBang`,
  `StringUpcase`, `StringDowncase`, `CharAlphabetic`, `CharNumeric`,
  `CharUppercase`, `CharLowercase`, `StringToList`, `StringSplit`, `StringJoin`.
  `jit::Ty::Boxed`, `jit::Value::Boxed(LispVal)`, `BinOp::Rem`, and new `Core`
  variants (`FBinary`, `ArrayOp`, `ArraySum`, `ArrayDot`, `BoxedOp`).
- `lamedh::call_function(name, &[LispVal], &env)` calls a Lisp function with
  already-evaluated arguments: no reader, no printer, TCO driven to completion
  (#423). `lamedh::fn_handle(name, &env)` returns a `FnHandle`; `FnHandle::call`
  re-resolves the name on every call, so redefinition is picked up, and
  creation fails at once for an unbound name. Macros, fexprs and `VAU` are
  rejected. About 480-530 ns per trivial call against about 2000 ns for
  `eval_str`.
- `lamedh::native_entry(name, &env)` (feature `jit`) extracts a
  `jit::entry::NativeFnHandle` for a native leaf `defun*` with an
  `int64`/`float64`/`bool` signature and calls the machine code directly, about
  11 ns per call from any thread (#424). Rejected: non-scalar signatures and
  non-leaf bodies (the error names the callees). `NativeFnHandle` is
  `Send + Sync`, pins one native edition (`generation()`, `params()`, `ret()`;
  a redefinition does not redirect it), and offers `call_f1`, `call_f3`,
  `call_i1`, `call_i2` and `call_words`. Raw entries are unmetered and do not
  set `OVERFLOW`/division-by-zero/index conditions in the Lisp world;
  `last_error()` reports them per thread. Native edition storage moved from
  `Rc` to `Arc`. Also `Environment::jit_native_entry` and
  `Environment::jit_generation`.
- `Environment::jit_fn_handle(name)` and `Environment::jit_call_handle(&handle, args)`
  pin a typed function by name with a cached id validated by a registry
  definitions generation, so steady-state calls skip the hash (#427).
  `Jit::defs_generation`, `Jit::call_by_id` and `Jit::FAST_ARGS` back it.
- `jit::JitEntry`, `Environment::jit_call_entry_aliased`,
  `Environment::jit_call_with_array_writeback_aliased` and `jit::array_alias_map`
  expose the aliasing-aware membrane paths (#400, #500). `jit::FUEL_EXHAUSTED`,
  `jit::last_call_arena_peak_words` and `jit::float_powi` are new re-exports.
- Reader features: `Environment::enable_reader_feature`, `disable_reader_feature`,
  `reader_feature_enabled`, `reader_features_list` (#459).
- `lamedh::hash_code(&LispVal) -> i64` backs `(hash-code v)` (#474).

## CLI

- `lamedh --max-depth N` sets the interpreted recursion limit, in nested eval
  frames (default 10000, `N >= 1`). It is also the ceiling for Lisp's
  `(set-eval-depth-limit! n)`. The interpreter runs on a 512 MiB stack, so a
  limit far above the default can exhaust it and abort the process. Compiled
  code has its own non-tail call limit (#520).
- The `OVERFLOW` warning text now also mentions integer literals that exceeded
  `i64` (#515; the reader change itself is in the existing section).
- `--fuel` and `--mcp` bound compiled typed functions (see Fuel exhaustion). New
  test: `cli/tests/mcp_cli.rs::typed_function_runaway_loop_terminates_with_fuel_error`
  (#502).

## Ports and tooling

- **KERNEL.md** (#452, #453) defines the primitive surface every host must
  provide so the shared `lib/*.lisp` corpus loads unmodified, and audits the
  Rust reference, the SBCL port and lamedh-asm against it. Parts II (grammar),
  IV (equality), V (numerics), VI/X (macros, fuel), XI (hash-code) and XII/XIII
  (host traits, reader features) were updated by the entries above.
- **SBCL port, fuel fences** (#455): `WITH-FUEL` debits the enclosing budget by
  what the inner fence spent, so a nested fence can no longer restore an
  exhausted outer budget. `KERNEL-FUEL-SET!` inside a fence only narrows;
  widening or disarming signals an error, as in the Rust reference.
- **Conformance suite** (`conformance/`, `tests/test_conformance.rs`, #621, #622):
  144 implementation-neutral cases, `(case ID SPEC-REF SOURCE EXPECT)`, derived
  from KERNEL.md by Part. The Rust runner gives each case a fresh environment and
  fails any case over 1 s. Cases left out for now are listed in
  `conformance/PENDING.md`. The SBCL and lamedh-asm ports run the same corpus in
  their CI workflows (`conformance/ports/run-sbcl.lisp`, `run-asm.py`), each
  against a per-port known-divergences list; a runner fails on a regression or
  on a listed case that now passes (#626, #636, #637).
- **SBCL port** (`sbcl/`, #449, #485): a standalone Common Lisp implementation
  with its own reader and evaluator that loads the reference `lib/*.lisp` as
  byte copies. Conformance work since: `/` takes two arguments and no CL ratios
  leak (#536); `mod` is Euclidean (#538); `zerop` rejects floats and `if` needs
  three operands (#539); mixed int/float comparison went through `f64`
  (#539), then became exact with the Rust reference (#516, #637); IEEE
  results for division by zero, `log 0`, `sqrt -1` (#534); `()` prints as `()`
  and `print` frames as the reference (#537); a catchable
  recursion limit of 10,000 eval frames instead of a stack crash (#532);
  scripts evaluate form by form so a late parse error keeps earlier output
  (#541); a quoted symbol resolves as a function in `funcall`/`apply`/HOFs
  (#533); `uiop:quit` exit code (#535); `rplaca`/`rplacd`, `make-array`,
  `typed-array`, `array-sum`/`array-dot`, `compiled-p`, `defun*` (#540); a
  faster evaluator, memoized lambda compilation and a stdlib fasl cache, with
  `LAMEDH_SBCL_NO_CACHE` to bypass it (#542); `#(...)` arrays print and read as
  in Rust (#607).
- **lamedh-asm** (`lamedh-asm/`): `apply` passes every argument instead of
  truncating at 32 (#545); `*` wrap sets `OVERFLOW` (#546); `PRIN1`/`*-TO-STRING`
  capture buffer grows (#547); data-heap allocator splits and coalesces free runs
  (#548); constant-stack prelude list functions and linear `make-string` (#549);
  out-of-range integer literals read as floats, negative `expt`, `ash` overflow
  (#550); `+ - * < =` type-check with float contagion and catchable errors
  (#543); `apply`/`funcall` on a non-function signals a catchable error (#544);
  prelude basics (`length`, `member`, `dolist`, arrays, `setf`/`push`/`incf`,
  `flet`/`labels`) (#552); dotted pairs, float print rounding, exponents,
  escapes, `if` arity, variadic `#'+`, `iota/1` (#551); floats print as the
  shortest round-trip decimal (#551); free garbage found while the ZCT is full
  in the same collection (#602); `#(...)` arrays (#607).
- **lamedh-asm float reader** (#614): decimal float literals convert to double
  correctly rounded (round half to even, denormals, overflow to infinity)
  through an exact big-decimal scaling. The old fast path was off in the last
  place for long significands, large exponents and `f64::MAX`. New test
  `088_float_read_rounding` (1168 literals).
- **CI:** new `.github/workflows/sbcl.yml` and `lamedh-asm.yml`; `rust.yml`
  changed. Port suites run on `lib/**` changes (#603).
- **Benchmarks:** embedder call-ladder (`benchmarks/embedder`, #427, #433), Lua
  5.4 and LuaJIT comparison (#443), tri-implementation harness over Rust, SBCL
  and asm (#531). `benchmarks/embedder/rust` is excluded from the workspace.
- `examples/vau_and_fexpr_examples.lisp`: four `defvau` operatives and four
  `defexpr` fexprs (#470).

## Typed JIT: tail loops reclaim their per-iteration arena buffers (#212, partial)

An allocating tail loop (Tier 1 self-call or Tier 2a mutual/general tail
call) used to root every array/struct buffer it allocated in the call arena
until the top-level call returned: O(iterations) memory under O(1) stack. Now,
when a function's parameters **and** return type are all `int64`/`float64`/
`bool`/`char`, each self-tail edge (native, closure and interpreter editions)
and each cross-function tail hop between two such functions frees every buffer
rooted since the iteration began. Such a function cannot carry a buffer across
the edge, nor store a fresh one into an older buffer, so nothing freed is
reachable. Loops with a compound or `boxed` parameter/return keep the old
behavior (the next iteration may legitimately use the previous buffer); they
are not covered and #212 stays open for them (needs escape/region analysis,
`docs/typed-region-design.md`). `jit::last_call_arena_peak_words()` exposes the
per-call arena high-water mark for tests.

## Oversized decimal literals set `OVERFLOW` (#515)

A decimal integer literal outside `i64` (`9223372036854775808`) still reads
as a float (KERNEL.md Part II), but the silent precision loss is now
observable: the reader sets the global `OVERFLOW` flag, so the CLI prints its
overflow warning and `(flag-set-p 'OVERFLOW)` is true. Explicit floats,
in-range integers, and forms skipped by `#+`/`#-` set nothing. Q/H/radix
overflow remains a parse error. The CLI warning text now also mentions
literals.

## `cond`/`when`/`unless`/`case` compile natively (#404)

These forms were checker-only placeholders in the typed elaborator, so any
typed body using them stayed interpreted. In codegen they now desugar to
nested `if` (mirrored in the portable gate, `46-hm-check.lisp`). A missed
branch is NIL, which native code carries as `false`:

- In a position whose value is discarded (a non-final body form, or any
  form of a `while`/`for` body) every branch compiles, whatever its type.
- In value position the form compiles when every branch is `bool`;
  otherwise the function stays interpreted, as before.
- `case` compiles for integer keys only (`EQUAL` on int64 is `=`). A
  `t`/`otherwise` default is supported.

The checker also stops reporting a false TYPE-ERROR for `case`: it used to
elaborate clause selectors such as `(1 10)` as calls.

## `dotimes` reaches the compiled tier (#403)

A `defun` whose body uses `dotimes` now compiles natively. The typed
elaborator desugars `(dotimes (var count [result]) body...)` to the same
`let` + `for` (+ result `let`) the macro in `lib/12-control.lisp` expands
to, and the portable codegen gate in `46-hm-check.lisp` mirrors it.
Previously `dotimes` was seen as an unknown call and the function stayed
at the checked tier. `setq`/`while`/`for` over local slots already
compiled.

## Compiled `abs`/`min`/`max` evaluate each argument once; `min`/`max` compile at any arity (#397)

The typed JIT compiles `abs`/`min`/`max` by desugaring them to `if` plus a
comparison. That desugaring cloned the argument's code into the test and
both branches, so `(abs (f x))` evaluated `(f x)` up to three times, and a
side effect in the argument ran more than once. Each argument is now
evaluated once into a temp slot. `min`/`max` also compile at any arity of
at least one, not only with 2 arguments. They fold from the right exactly
as `lib/05-math.lisp` does, so ties between signed zeros resolve the same
way as in the interpreter. The portable codegen gate (`46-hm-check.lisp`)
accepts the same arities.

## `log` and float `expt` compile natively (#398)

`(log x)` (natural log, `float64`) and `expt` now compile in the typed JIT
for float64^float64, float64^int64 and int64^float64. The result is always
`float64`. `log` goes through the existing unary libm trampoline, and
`expt` through a new binary one (`jit_ftrans2`). Each operand combination
calls the same Rust `f64` method as the evaluator's `EXPT` (`powf`, or
`powi(n as i32)`), so compiled and interpreted results are bit-identical.

Not compiled, so these stay interpreted:
- `(expt int int)`: the evaluator returns an integer (a float for a
  negative exponent) and signals on overflow.
- Two-argument `(log x base)`.

The portable codegen gate (`46-hm-check.lisp`) mirrors these rules.

## Clearer error for a `make-array` array passed to a typed call (#399)

`(make-array n)` fills its slots with NIL. Passing such an array to a typed
`(array int64)`, `(array float64)` or `(array char)` parameter used to fail
with the bare message `expected int64 argument, got ()`. The error now
gives the index of the slot, says it is an uninitialized `(make-array n)`
slot, and names the fix: build the array with `(typed-array n 'int64)`,
which is zero-filled, or store every element before the call. Any other
wrong element also reports its index now.

## More elementwise array ops: `array-div!`, `array-scale!`, `array-fma!`, `array-neg!`, and allocating `array-add`/`array-sub`/`array-mul` (#394, #393)

These extend the `array-add!` family. Like the existing ops, each one
writes into `out`, runs over the shortest array operand, and wraps int64
arithmetic:

- `(array-div! out a b)`: `a[i] / b[i]`. **float64 only.** An int64
  division would need its own divide-by-zero behaviour, so the tree-walker
  rejects int64 elements and typed code with int64 arrays stays
  interpreted.
- `(array-scale! out a s)`: `a[i] * s`, where `s` is a scalar of the
  element type.
- `(array-fma! out a b c)`: `a[i] * b[i] + c[i]`. For float64 this is
  fused (`mul_add`, a single rounding).
- `(array-neg! out a)`: `-a[i]`. Float64 negation gives `-0.0` for `0.0`.
- `(array-add a b)`, `(array-sub a b)`, `(array-mul a b)`: return a fresh
  array of `min(len a, len b)` elements. They are defined in
  `lib/17-arrays.lisp`; typed code compiles them to an allocation followed
  by the SIMD `!` op.

In typed code the four new `!` ops compile to a new `Core::ArrayOp` node.
All tiers agree bit for bit with one scalar reference implementation
(`runtime.rs::array_op`). Native code lowers the four ops to Cranelift SIMD
loops (#525), as `add!`/`sub!`/`mul!` already were. The portable codegen gate
(`46-hm-check.lisp`) mirrors all seven forms.

## Same plain array passed twice to a typed function now aliases (#400)

Passing one `LispVal::Array` as two typed parameters used to copy it into
two separate arena buffers and write both back in argument order (last
writer wins), so `(store a 0 111) (fetch b 0)` returned the old value. The
membrane now detects argument identity and gives every occurrence of the
same top-level array ONE buffer, written back once — typed results match
the interpreter on every entry path (`defun-typed`, auto-typed `defun`/
`defun*`, `Jit::call_lisp`), with or without the Cranelift backend. Arrays
nested inside struct or array arguments are still copied independently.

## `array-sum`/`array-dot` over float64, with Fortran `SUM` semantics (#392)

`(array-sum a)` and `(array-dot a b)` now accept `(array float64)` (result
`float64`) as well as `(array int64)` in the typed JIT, the portable
checker's codegen gate (`46-hm-check.lisp`), and the tree-walker (which
also takes typed arrays, and promotes a general array to float64 when any
element is a float). `array-dot` requires both arrays to have the same
element type in typed code.

The element type is never guessed. If nothing else in the function fixes
it (for example an unannotated parameter), the reduction does not
elaborate, so the function stays interpreted, as it already did for `+`
and the elementwise `array-add!` family. Previously an unconstrained
`array-sum`/`array-dot` operand was silently unified with `(array int64)`.

**Contract**, aligned with Fortran's `SUM` intrinsic: for float64 the
result is a processor-dependent approximation of the mathematical sum and
the **order of additions is unspecified** — implementations may reassociate
to optimize, and programs must not depend on a particular rounding order.
int64 stays wrapping (associative, so exact in any order). An empty float
sum is `+0.0`; NaN and infinities propagate as in IEEE addition.

Implementation (not a guarantee): every tier uses one shape — 8 strided
lanes, combined `((l0+l2)+(l4+l6)) + ((l1+l3)+(l5+l7))`, then the `n mod 8`
tail left to right; `dot` rounds each product (no FMA). The native backend
lowers both kinds to a loop over four 2-lane vector accumulators
(`I64X2`/`F64X2`) plus a scalar tail loop, so tiers currently agree
bit-for-bit. Tests check the contract with a `n·eps·Σ|x|` tolerance against
a sequential sum and assert tier agreement only as an implementation test.

## jit: `Ty::Boxed`, an opaque compileable handle to any `LispVal` (#476)

**Breaking for Rust embedders:** `jit::Ty::Boxed` and `jit::Value::Boxed(LispVal)` are new variants of public enums, and `Core` gained variants, so an exhaustive `match` on them needs new arms. None of these enums is `#[non_exhaustive]`.

A new compileable type, surface name `boxed`, lets typed code carry an
arbitrary, un-narrowed `LispVal` as a native `u64` word — a 1-based index
into a per-call root table on `Ctx`, not a raw pointer, so it can never
dangle across the table's own growth and needs no lifetime management
beyond the call that produced it (handles never enter a `LispVal`, so they
cannot outlive their call or be observed by `fork_world`). Boxing a
`Shared`-backed value (array, cons, symbol, hash table, …) clones the
handle, not the contents, so a `store` through it mutates the caller's own
object with no write-back path required — for the inline scalar variants
(number, float, char, nil) it is an ordinary value copy, sound because
they're immutable.

Five intrinsics are the only way to look inside a handle, all routed
through one shared `boxed_op` so the interpreter, closure, and native tiers
can never diverge: `BoxedEqual`, `BoxedHash` (via #474's `hash-code`), and
a general-array trio `BoxedAref`/`BoxedAset`/`BoxedLen` that error-record
(never panic) on a non-array receiver or an out-of-range index, matching
the tree-walker's own `FETCH`/`STORE`/`ARRAY-LENGTH*` wording. A general
(non-typed) array now crosses the typed/untyped boundary as one handle
word instead of being copied element-by-element, which is what makes an
`O(1)`-per-call boundary possible for functions that only touch a few
elements of a large array.

Arithmetic, comparison (`Cmp`), CAR/CDR and other compiled introspection,
cons allocation, narrowing, and a boxed→`int64` coercion are all
deliberately out of scope for v1; `boxed` is never inferred, only written
explicitly in a `defun-typed`/`declare-typed` signature. See
`docs/typed-jit-design.md` §0.5.0 for the full design writeup.

## stdlib: the LHT probe loop compiles (the #476 payoff for #458/#472)

`lib/45-hashtable.lisp`'s per-step hot path, `LHT-PROBE`, is now a
`defun-typed` function with the signature
`((array int64) boxed int64 boxed int64 int64 int64) -> int64`: BUCKETS
crosses as a zero-copy typed array, KEYS and KEY as `boxed` handles, and the
result is one packed int64 (hit = the bucket, miss = `(- -1 bucket)`, full =
below `-cap`) instead of a `(STATUS BUCKET PAYLOAD)` list consed per step.
`LHT-INSERT-EMPTY!` (the rehash loop), `LHT-MIX64` and `LHT-HASH` (pure
int64 once `HASH-CODE` has run; `HASH-CODE` on a `boxed` operand is the
intrinsic) are typed the same way, and `LHT-INDEX` moved from `defun*` to
`defun-typed`, which also removes the `; defun* LHT-INDEX ...` line every
process printed to stderr at startup. `LHT-FIND`/`-GET`/`-PUT!`/`-REMOVE!`
stay interpreted: they read mixed-type slots out of the table record, which
needs the boxed-to-int64 coercion that is a v1 non-goal. They decode the
packed result once per operation.

Measured with `benchmarks/hashtable/bench.lisp` (release, 3000 interned-symbol
keys, three runs each): insert 108-112 to 74-76 us/op, lookup 27-29 to 17
us/op; against the native `HASH-TABLE`, 50x to 37x on insert and 13x to 8x on
lookup. The remaining gap is per-operation interpreted work (`LHT-FIND`'s
frame, the record accessors, two membrane crossings), not the probe loop.

## tooling: the gauntlet's exit status, and clippy's blind spot

`scripts/gauntlet.sh` exits non-zero when any of its four verdict markers is
missing; the verdict file stays the record. Clippy, in the gauntlet, in CI's
lint job and in the documented pre-commit command, now runs with
`--features fuzz`, so `tests/brutal_correctness.rs` is linted. That file
compiles under no other gate, and the first such run found three lints in it.

## The portable type checker and the typed-island front end (#451)

`lib/46-hm-check.lisp` ports the reference host's Hindley-Milner checker
to Lamedh: the type vocabulary, unification with row polymorphism and
nominal subsumption, generalization, the declaration registry and the
elaborator over surface syntax, in both of the native elaborator's modes.
Checking mode drives `condense-verdict` and the condensation honesty
machinery on every host. Codegen mode is the compileable-type gate —
`Infer::resolve` and the `checking: false` rules, eager operand
resolution and the closed call rule included — exposed as
`hm-compile-verdict` and `hm-compile-group`.

`lib/47-typed-island.lisp` is the front end on that gate. `typed-island`
turns a list of names into a manifest: the largest group that compiles
together, each member with a monomorphic signature and a frozen
(macro-expanded) body, closed under calls, discovered in one shared
inference state and verified in a clean one so no rejected member shapes
a signature. `island-optimize` re-gates optimized bodies and reports a
type-changing optimization rather than taking it. `island-forms` renders
the manifest as `declare-typed` + `defun-typed` forms; `island-install!`
hands it to the host kernel and reads the kernel's verdict back per
member, guarded by default so a call outside a signature keeps the
dynamic definition's answer (`'strict` binds the kernel's entry). Author
annotations enter the group as pins. On the Rust host the portable gate and `explain-compile` agree on
every standard-library function, and the stdlib island installs with the
kernel agreeing on every member (`tests/test_typed_island.rs`). See
`docs/typed-island-frontend.md`.

## `spawn` outcome messages are Lisp text, not Rust `Debug` renderings (#646)

`(spawn-value (spawn () (error "boom")))` returned
`(:ERROR "Signaled(Error(\"boom\", Nil))")` — the Rust `Debug` rendering of the
child's error instead of its message. The `(:ERROR msg)` datum now carries the
Lisp-visible message: a signalled condition's message (`"boom"`), a native
error's plain text (`"CAR: expected a list, got 5"`), the kernel fuel wording
(`"fuel exhausted (kernel step budget)"`), or the readable text for uncaught
non-local exits. `await` re-signals in the parent as
`"spawned child failed: boom"` instead of embedding the `Debug` rendering.
**Behavior change:** code that pattern-matched the old `Debug` strings in a
child's `(:ERROR ...)` outcome sees the plain message now.

## Docs: `docs/mcp.md` no longer claims fuel exhaustion is catchable inside its fence (#647)

The "Known limitation" paragraph in `docs/mcp.md` still described the
pre-#457 behavior (the exhaustion signal disarming the counter so guest code
could catch it and loop unmetered). Since #457 that is exactly what cannot
happen: exhaustion is not `HANDLER-CASE`-catchable inside the fence it
exhausts, only the owning `WITH-FUEL` converts it to a catchable condition
outside, and the grace allowance is bounded and charged to the enclosing
budget (KERNEL.md Part X). The paragraph now states the actual contract, and
`cli/tests/mcp_cli.rs` pins it end to end: exhaustion inside the fence errors
(`isError: true`, never `'caught`), the catch-and-reloop pattern terminates
with the outer handler seeing `OUTER-CAUGHT`, `UNWIND-PROTECT` cleanup still
runs, and the server stays responsive afterwards.

## Dependencies

- Cranelift 0.133 → 0.134 (`cranelift-jit`, `-module`, `-codegen`,
  `-frontend`, bumped together); the native backend was ported to the new API
  (#641, #650).
- `nom` 7.1.3 → 8.0.0 (reader, still pinned exactly, #631).
- `webpki-roots` 0.26 → 1.0 (#643); `rustls` 0.23.41 → 0.23.46 (#628). Both
  are optional, behind the TLS features.
- CLI: `rustyline` 14 → 17 (#630), `dirs` 6 → 7 (#642), `clap` 4.5 → 4.6
  (#640).
- Dev: `rcgen` 0.13 → 0.14 (#632). Grouped patch/minor bumps: #629, #649.
- None of these crates' types appear in the `lamedh` public API, so embedders
  need no code change.

# v0.4.0 — 2026-07-16

The 0.4.0 arc: more of the typed JIT's surface compiles to native code,
error messages teach the language back to whoever hits them, and the CLI
grew a matching set of agent-facing tools (`--check`, `--fmt`/`--fmt-check`,
`--test`, `--mcp`, `--fuel`) plus a cloud-gated ship gauntlet.

## JIT: native loops, TypedArray membrane, inlining, stack allocation,
## array-of-records (#412)

`Core::Assign`/`Core::While`/`Core::For` join the typed JIT IR — `setq` on
local slots, native loops with branch-on-zero tests, and bounded iteration
with overflow-checked, silently-breaking increment (matching the
tree-walker contract) — executed identically across the Core interpreter,
closure compiler, and Cranelift backend (bit-for-bit differential tests).
Stacked on top, in the same arc:

- **May-mutate write-back analysis**: read-only array parameters skip the
  O(n) copy-back, eliminating overhead for read-heavy typed functions.
- **Core-level inlining**: small (<30 nodes), non-recursive, already-
  defined callees are spliced into the caller's Core body at compile time,
  with dependent-invalidation tracking so redefining an inlinee
  recompiles every inliner.
- **`LispVal::TypedArray`**: a flat `u64` buffer with a declared element
  type (`int64`/`float64`); a zero-copy membrane passes the raw buffer
  pointer straight into a matching typed function instead of copying, so
  mutations are shared in place. New builtins `typed-array`/`typed-array-p`.
- **Stack allocation**: escape analysis stack-allocates constant-size,
  non-escaping `Core::ArrayNew`/`StructNew` results via a Cranelift
  `StackSlot` instead of the arena.
- **Contiguous array-of-records**: `(array (struct ...))` with all-scalar
  fields stores elements inline with stride-based addressing
  (`ArrayNewStride`/`ArraySetStride`/`InlineFieldGet`/`InlineFieldSet`);
  the elaborator fuses accessor/constructor calls on array elements into
  fused loads/stores when a whole-tree safety analysis proves every use
  is safe, falling back to the general layout on any escape.

Measured (release, best-of-N): Levenshtein 10k `6673 ms → 74 ms` (~90x,
faster than SBCL on the same machine); a realistic 10-rep workload
`48 ms → 22 ms` (2.2x).

## Teaching errors: did-you-mean + Common-Lisp-ism guidance (#413)

Lamedh has ~zero LLM training-data presence, so error messages double as
in-context documentation. Unbound-symbol / undefined-function errors now
carry two mechanisms (`src/teaching_errors.rs`): a Levenshtein did-you-mean
list over *actually bound* symbols (up to 3 suggestions), and a small
verified table of well-known Common Lisp forms Lamedh deliberately lacks
(`LOOP`, `DEFSTRUCT`, `DEFCLASS`, `DEFMETHOD`, `DEFGENERIC`, `DEFCONSTANT`,
`MULTIPLE-VALUE-BIND`, `VALUES`, `WITH-OPEN-FILE`), each paired with the
real replacement — CL-ism guidance takes precedence when both would fire.

## Loud type inference: `signature` / `compiled-p` / `why-not-typed` (#414)

`defun*` silently fell back to a plain lambda on inference failure, with no
way to ask why from Lisp. Three new introspection builtins make the typed
JIT's decisions observable: `(signature 'fn)` (the inferred type as a
readable sexpr, or `nil`), `(compiled-p 'fn)` (`NATIVE`, `CLOSURE`, or
`nil` — the tier that will actually run), and `(why-not-typed 'fn)` (the
concrete inference-failure reason for a `defun*` that fell back).

## Cloud gauntlet CI + clippy `-D warnings` everywhere (#415)

`rust.yml` now mirrors `scripts/gauntlet.sh` as four parallel jobs
(DEFAULT release, `--no-default-features`, `--features fuzz`, fmt+clippy)
with per-job caches, so PRs merge-gate in Actions instead of on a laptop.
Clippy warnings are errors in the gauntlet script, the documented lint
command, and the CI lint job alike — one policy, three places.

## `lamedh --check`: static verification without execution (#416)

Parses and lints `.lisp` files without running them: parse errors,
unbound-operator calls (with teaching-errors did-you-mean/CL-ism
guidance), and provable arity mismatches on file-defined functions and
plain stdlib lambdas. Zero-false-positive contract verified over the
whole `lib/`, `examples/`, and `benchmarks/` corpus. Exit 0 clean / 1
warnings / 2 parse-or-read failure; `--error-format=sexpr` for
machine-readable findings. Docs: `docs/check.md`.

## `lamedh --fmt`/`--fmt-check` and `lamedh --test` (#417)

A conservative canonical formatter (`src/fmt.rs`) that only rewrites
indentation and incidental whitespace — never token reflow, never
string/char/comment content — validated for idempotence and
meaning-preservation over the whole `lib/` corpus. `lamedh --test` is a
machine-readable runner over `deftest`-registered tests: human `FAIL name:
message` lines plus a `test result: N passed; M failed` summary, or
`--error-format=sexpr` findings mirroring `--check`'s schema.

## `lamedh --mcp` and `lamedh --fuel` (#418)

`--mcp` runs Lamedh as a Model Context Protocol server over stdio
(newline-delimited JSON-RPC 2.0) against one persistent interpreter:
`eval` (fuel-fenced), `check`, `doc`, `apropos`, `run-tests` (fresh
scratch world), `introspect`. Sandboxed by default (all capabilities off)
since it evaluates untrusted, agent-generated code; `--capability` grants
specific ones back. `--fuel N` arms the existing `WITH-FUEL` kernel step
budget per top-level execution unit (script run / `-s` expression / REPL
line), so runaway generated code terminates instead of hanging; arming
fuel disables the native JIT for the metered unit. Docs: `docs/mcp.md`.

## `llms.txt`: the generated LLM reference

A single dense file (~70 KB) for models and agents to read once and write
competent Lamedh immediately: syntax/semantic gotchas, a Common-Lisp-
divergence cheat sheet, the whole `HELP-DB` standard library as one line
per function (signature + description, generated live from the built
interpreter via `lib/97-doc-renderer.lisp`'s `render-llms-index`), and ten
worked examples (records/row polymorphism, protocols, pattern matching,
sum types, conditions/restarts, the typed JIT, modules, regex, testing,
`--mcp`) each verified with `lamedh --check` and an actual run.
`scripts/generate-llms-txt.sh` (wired into `scripts/generate-docs.sh`)
regenerates it from `docs/llms-txt-template.md` plus the live index and
`src/lib.rs`'s module table, so it can never hand-drift from the
interpreter; `tests/test_llms_txt.rs` guards the 100 KB budget. Checked in
at the repo root and mirrored at `docs/llms.txt` for GitHub Pages, linked
from `docs/llms.md`.

# v0.3.0 — unreleased

## Fuzz battery off the default path (dev tooling)

`tests/brutal_correctness.rs` — the randomized JIT differential/metamorphic
fuzz battery (nine batches, tens of thousands of random programs, minutes in
debug) — is now gated behind a non-default `fuzz` cargo feature. Plain
`cargo test` compiles it to nothing and skips it entirely; the ship gauntlet
(`scripts/gauntlet.sh`) and CI run `--features fuzz` in **release**, where the
same battery is seconds. `BRUTAL=1` still scales every batch to its deep
sweep. This takes the single biggest tax off day-to-day and agent iteration
with no loss of ship-gate coverage.

## perf(startup): with_stdlib world fork + module-rewrite kernel builtin

Two attacks on stdlib-loading cost, one per consumer shape:

**Many environments per process** (test suites, per-request sandboxes):
`Environment::with_stdlib()`/`with_prelude()` now build a private
per-thread prototype world once and serve every call as a **deep-copy
fork** (`Environment::fork_world`): a memoized graph copy that
duplicates the symbol table (same names/ids, fresh `Rc` cells), every
global value cell, environment frame, closure (including pre-compiled
`Code` bodies), hash table, array, plist, and the typed registry —
preserving sharing and `EQ` identity isomorphically, sharing only
immutable/host-owned values (builtins, `Native`/`Extension` handles,
routing tables, typed declaration-plane definitions, closure-tier
compiled editions). Forked worlds share no mutable cell, so isolation
is exactly that of independent full loads; a world holding live host
handles (ports/sockets/children/channels) refuses to fork and the
caller falls back to a real load. Measured: a fork costs ~65 ms
release / ~130 ms debug vs ~740 ms / ~5.6 s for a full load, and
`cargo test --test test_examples` (61 fresh environments on one
large-stack thread) drops accordingly. `tests/test_helpers.rs`'s
`env_with_stdlib` now rides `with_stdlib()` instead of re-reading
`lib/` from disk. New `tests/test_world_fork.rs` pins the contract:
isolation (defs, redefinitions, plists, registries, capability flags,
dynamic vars, typed definitions), symbol identity, late binding, full
vocabulary, fresh/fork agreement, and fork-is-cheap.

**One environment per process** (the CLI): cold start was dominated by
the module system's rename walk — `$MODULE-REWRITE` did an O(renames)
`ASSOC` per AST node over every `WITH-MODULE` body (loading
`40-http.lisp` alone cost ~390 ms). The walk is now the `SEXPR-RENAME`
kernel builtin (hash-table lookup per symbol, quote/quasiquote
untouched, exact same semantics) plus a single merged
`module.functions` registry write instead of a quadratic per-name
append; `with-module` keeps the same surface. New
`Environment::with_stdlib_fresh()`/`with_prelude_fresh()` run the
loader directly with no prototype retention; the CLI uses
`with_stdlib_fresh()` (it builds exactly one world). Measured:
`40-http.lisp` 393 ms → ~118 ms, full embedded load ~985 ms → ~710 ms
on the same machine.

## Gauntlet speed (dev tooling)

`scripts/gauntlet.sh` runs the authoritative verification in **release**
(the `test_examples` and `brutal_correctness` suites are execution-bound —
release runs them several times faster than debug, repaying the one-time
compile) and writes an explicit verdict file the caller gates ship on.
`brutal_correctness`'s default smoke sweep dropped 4_000 → 1_200 random
programs (`BRUTAL=1` still runs the 50_000-program deep sweep;
`BRUTAL_PROGRAMS` overrides either default). No behavior change to the
interpreter — verification only.

condensation

Everything from the v0.2.0 tag to here. The headline: **one record
definition form** over one type story — records, sums, HM generics,
guards, processes, patterns, modules, and the checker meeting in one
language. Sections below, roughly newest first.

## jit: `abs`/`min`/`max` compile to native (comparison-select desugar)

`abs`, and the 2-argument `min`/`max`, now compile in a `defun-typed` body
for `int64` and `float64`. They desugar to already-compilable Core —
`(abs x)` → `(if (< x 0) (- x) x)`, `(max a b)` → `(if (> a b) a b)`,
`(min a b)` → `(if (< a b) a b)` — exactly mirroring their `lib/05-math.lisp`
definitions. This is **comparison-select, not the FP `fmin`/`fmax`/`fabs`
instructions**, so it matches the evaluator's `-0.0`/NaN behaviour bit-for-bit
(e.g. `(abs -0.0)` stays `-0.0`; `fabs` would give `+0.0`). No new kernel
machinery — purely an elaboration change. Previously `abs`/`min`/`max` on a
`float64` did not compile at all (the Lisp `abs` compares against integer `0`,
and `min`/`max` are variadic `&rest` functions). Variadic `min`/`max` (other
than 2 args) stay interpreted. Fuzzer-verified.

## jit: SIMD-vectorized integer array reductions (`array-sum`/`array-dot`)

The reduction half of the array-op family the elementwise ops
(`array-add!`/`-sub!`/`-mul!`) promised: `(array-sum a)` (wrapping sum of
every element) and `(array-dot a b)` (wrapping sum over `min(len a, len b)`
of `a[i]*b[i]`, each product wrapping too), both `(array int64)` **only** —
float reduction reorders rounding and needs a reassociation policy this
family does not attempt. In a `defun-typed` body both compile to a 2-lane
`I64X2` vector accumulator loop plus a horizontal `extractlane`/`iadd`
reduction of the two lanes and a scalar tail for an odd final element.
Soundness rests on one fact: **wrapping int64 addition is associative**
(`(a+b)+c ≡ a+(b+c) mod 2^64`), so a pairwise/multi-lane vector reduction is
**bit-identical** to a sequential left-fold — verified across all three
tiers (native Cranelift, Core interpreter, tracing interpreter), including
MAX+MAX wraparound landing in both the vectorized body and the scalar tail.
New `Core::ArraySum`/`Core::ArrayDot` nodes; codegen-only elaboration,
int64-only by construction (no float overload exists to fall back to).

## jit: SIMD-vectorized elementwise array ops (`array-add!`/`-sub!`/`-mul!`)

A first array-op family for optimizing programmers: `(array-add! out a b)`,
`(array-sub! out a b)`, `(array-mul! out a b)` — elementwise, out-param
(writes into a preallocated `out`, returns it), over `(array int64)` /
`(array float64)`, iterating the minimum of the three lengths. In a
`defun-typed` body they compile to a **SIMD loop**: a 2-lane `I64X2`/`F64X2`
vector body (which Cranelift lowers to SSE on x86-64 and NEON on aarch64)
plus a scalar tail for an odd final element. Semantics are **wrapping** and
flag-free — a bulk op sets no per-element OVERFLOW; a vector `iadd` is
two's-complement wraparound by construction. Because SIMD lanes are
independent (no reduction/reassociation), results are bit-identical to a
scalar loop for both int and float — verified across all three tiers
(native Cranelift, Core interpreter, tracing interpreter). Allocating/sugar
variants and reductions (`array-sum`/`array-dot`) come later. New
`Core::ArrayMap2` node; codegen-only elaboration. (Built via a Sonnet
subagent; supervisor-verified + gauntlet-gated.)

## jit: bitwise ops compile to native (`logand`/`logior`/`logxor`/`ash`)

The int64 bitwise operators now compile. `logand`/`logior`/`logxor` are
variadic and fold to nested native `band`/`bor`/`bxor` (empty call → the
op's identity, `-1`/`0`/`0`, like the evaluator). `ash` compiles when its
shift is a **compile-time constant in `-63..=63`**: a positive shift folds
to a left shift, a negative to an arithmetic right shift by its magnitude,
`0` is the identity. A runtime or out-of-range shift stays interpreted —
the evaluator's `ash` masks / overflows / sign-fills past 63, edge cases the
constant path sidesteps rather than mis-lowering. This lets checksum-style
code — `(logxor (ash crc -8) table-entry)`, `(logand (ash n -8) 255)` —
reach `TIER . COMPILED`, bit-identical to the interpreter. New `BinOp`
variants; codegen-only so checking keeps the declared/variadic schemes.
Soundness-gated by the differential fuzzer.

## io/jit: `(float x)` int→float conversion, compiled

New `float` builtin: int→float conversion (identity on a float) — the
explicit numeric crossing the strict typed island needs, since `+`/`-`/`*`/
`/` deliberately don't coerce int and float (issue #324). It compiles to
native via a new `Core::IntToFloat` node (`fcvt_from_sint`; `i64 as f64` in
the Core interpreter). This unblocks the common `fract` idiom
`(- x (float (floor x)))` — `floor` returns `int64`, so the conversion is
what lets it subtract from a `float64`. A value-noise hash
`(let ((v (* (sin …) k))) (- v (float (floor v))))` now reaches
`TIER . COMPILED`, bit-identical to the interpreter. Soundness-gated by the
differential fuzzer.

## jit: `sin`/`cos`/`tan`/`exp`/`round` compile to native (libm trampoline)

The transcendental float intrinsics `sin`, `cos`, `tan`, `exp`, and the
half-away-from-zero `round` now compile too, completing the unary float set.
They have no direct Cranelift instruction, so the native backend calls a new
`jit_ftrans` trampoline — which is a one-line wrapper over the same
`FUnOp::apply_word` the Core interpreter uses, so the compiled and
interpreted results are identical by construction (`(sin 1.0)` →
`0.8414709848078965` either way; `(round 2.5)` → `3` and `(round -2.5)` →
`-3`, i.e. `f64::round`'s half-away rounding, not Cranelift `nearest`'s
ties-to-even). A typed body can now compile real float math end to end. The
trampoline is `jit`-only; the dependency-light checker/Core-interpreter path
computes the same values without it. Soundness-gated by the differential
fuzzer.

## jit: `sqrt`/`floor`/`ceiling`/`truncate` compile to native

The typed JIT now lowers the unary float intrinsics `sqrt`, `floor`,
`ceiling`, and `truncate` to native code — a new `Core::FUnary` node wired
through all three executors (the Cranelift backend, the Core interpreter, and
the disassembler). `sqrt` uses the `fsqrt` instruction and yields `float64`;
`floor`/`ceiling`/`truncate` use the `floor`/`ceil`/`trunc` instructions
followed by a **saturating** `fcvt_to_sint_sat`, which matches Rust's
saturating `f64 as i64` that the evaluator uses — so `(floor -2.3)` → `-3`
and `(sqrt 2.0)` → `1.4142135623730951` are bit-identical whether
interpreted or compiled (a single `FUnOp::apply_word` is the shared source of
truth). A typed body doing real float math like
`(sqrt (+ (* a a) (* b b)))` now reaches `TIER . COMPILED`.

The lowering is codegen-only: in checking mode these keep their permissive
declared schemes from `lib/28-types.lisp` (argument `any`); the compiled path
requires a concrete `float64` argument or the function stays interpreted. The
transcendentals (`sin`/`cos`/`exp`) and half-away-from-zero `round` need a
libm trampoline and land separately. Soundness-gated by the differential
interpreter-vs-JIT fuzzer.

## jit: `let` and `progn` compile to native

The typed JIT now lowers ordinary `let` and `progn` to native code, not just
the explicit `let-typed` spelling. Both were previously gated to the checker
only (they typechecked but stalled a `defun-typed`/one-door `defun` body at
the CHECKED tier), even though their elaborators already emit real codegen
core — `elab_let` a `Core::Let`, `elab_body` a `Core::Seq` — the very nodes
`let-typed` compiles. A typed body built from `let`, `progn`, `if`,
arithmetic, comparisons, and array `fetch`/`store` now reaches `TIER
. COMPILED` and runs as native code (e.g. a recursive array fill compiles and
executes identically to the interpreter).

The boundary is principled: `cond`/`when`/`quote` (and the list/pair forms)
stay checker-only, because their elaborators emit only a placeholder
`Core::LitI(0)` for typing purposes — compiling them would miscompile to
literal `0`, so they correctly refuse the native tier and keep the whole
function interpreted. Verified sound by the differential fuzzer
(interpreter-vs-JIT) across the stdlib, since one-door `defun` now
auto-compiles any function whose body uses `let`/`progn`.

## test: split the examples monolith; adopt cargo-nextest as an optional runner (#58)

`tests/test_examples.rs` ran all 51 classics programs inside a single
`#[test]` looping over `examples/`, making it one ~200s serial tall pole.
It is now **one test per example** (a `example_tests!` manifest expanding
to a `#[test]` each, plus an `examples_manifest_is_complete` guard that
fails loudly if a program is added/removed without updating the manifest).
Each program builds its own stdlib environment — cheap since the world-fork
(#370) — so the harness runs them in parallel: the example suite's tall
pole drops from the sum of all 51 to the single slowest program (~4× on the
binary in isolation). This speeds any binary-serializing runner, including
the release `scripts/gauntlet.sh` ship gate.

Also adds `.config/nextest.toml` and documents **`cargo nextest run`** as an
optional faster local runner (process-per-test, full cross-binary
parallelism; it inherits the 128 MiB `RUST_MIN_STACK` from
`.cargo/config.toml`, so stdlib-building tests pass under it). nextest is
for fast local iteration — the authoritative ship gate is still the release
gauntlet (nextest does not run doctests). Measured on this machine (debug,
full default suite): `cargo test` 806 s → `cargo nextest run` ~651 s; the
monolith split is what closes most of that gap for `cargo test` itself.

## modules: help subsystem registered; #56 namespacing complete

`doc-renderer` and `help-system` gain metadata-only `defmodule`
declarations, completing issue #56: **every optional stdlib library is now
a registered module.** The help surface stays flat — `help`/`apropos` are
REPL UX and `register-doc`/`register-category` are the documentation API
called across the whole codebase — so this is registration, not
qualification.

With this, the #56 retrofit is done. Two libraries were fully **qualified**
because their public names are genuinely tool-shaped: `shell` (`shell:sh`,
…) and the `match` search/rewrite tools (`match:sgrep`, `match:rewrite`,
…). Every other optional — the language-defining forms (variants,
protocols, guard, condensation's records, types), the ergonomically-flat
DSLs (testing, instrument, lisp15), the pipeline-hook/kernel-pinned
surfaces (rules, optimizer-vau, call-graph), and the help subsystem — is a
**metadata-only registered module** whose names stay exactly where they
were. Introspect any of them with `(module-p 'name)`,
`(module-exports 'name)`, `(module-requires 'name)`. The prerequisite
load-order reorder (module system ahead of the optionals) is the
foundation this all rests on.

## modules: sgrep/rewrite tools move under the `match` namespace (#56)

The structural search-and-rewrite tools in `lib/23-match.lisp` are now
qualified under the `match` module: `match:sgrep`, `match:sgrep-fn`,
`match:sgrep-source`, `match:sgrep-file`, `match:rewrite`. The matcher
**engine stays flat** — `pat-match`, `match`, `destructuring-bind`,
`instantiate`, `match-fail-p` are unchanged: `match`/`destructuring-bind`
are language forms, and `pat-match`/`instantiate` are the deconstruct/
reconstruct engine primitives other libraries build on directly (e.g.
`lib/24-rules.lisp` uses flat `pat-match`/`instantiate` and is unaffected).
Only the clearly tool-shaped `#171` search/rewrite surfaces are namespaced.
`instantiate` was moved up beside the engine so the tool functions form one
`with-module` block; the flat engine names they call are not module-local,
so `with-module` leaves those calls untouched. **Behavior change**: call
the tools qualified (`match:sgrep …`) or `(import match)`.

## modules: register the flat optional libraries as modules (#56)

Eleven optional libraries whose names are deliberately kept flat —
`lisp15`, `testing`, `optimizer-vau`, `call-graph`, `guard`, `rules`,
`variants`, `instrument`, `types`, `protocols`, `help-data` — now each
carry a `(defmodule NAME (:export ...))` declaration for introspection
and registration. This is **metadata only**: there is no `with-module`
body rewrite and nothing is imported, so every name stays exactly where
it was (`deftest`, `defvariant`, `defprotocol`, `trace`, `attrib` … are
all still flat) and no caller changes. The gain is uniform module
introspection: `(module-p 'testing)` → `T`, `(module-exports 'variants)`,
`(module-requires 'guard)`, alongside the fully-qualified modules
(`shell`, and the #253 modules). These libraries stay flat by design —
they are language-defining forms (variants, protocols, guard) or
ergonomically-flat DSLs (the `testing` assertions, the `instrument`
debug verbs, the Lisp 1.5 compat names) — so registration, not
qualification, is the right treatment. `types` and `help-data` are data
modules (type-table axioms / help database) with empty export sets.

## modules: shell helpers move under the `shell` namespace (#56)

`lib/07-shell.lisp` is now the `shell` module (`defmodule shell`, built on
the reordered load sequence from the previous entry). Its five helpers are
qualified: `shell:sh`, `shell:shell-exit-code`, `shell:shell-stdout`,
`shell:shell-stderr`, `shell:shell-ok-p` — call them qualified or bind them
flat with `(import shell)`. The module declares `(:requires SHELL)` for
capability introspection (`(module-requires 'shell)`). The bare kernel
`shell` builtin (the `(exit-code stdout stderr)` primitive) is unchanged and
stays flat — only the Lisp helper layer is namespaced. **Behavior change**:
`(sh ...)` and the flat accessors are no longer bound by default; use
`shell:sh` or `(import shell)`. Guard's `capabilities-needed` still infers
`SHELL` through `shell:sh` (it walks the call graph into the kernel
primitive). First of the #56 tool-library retrofits.

## internal: stdlib load order — module system ahead of the optionals (#56 prep)

Reordered the embedded `STDLIB_SOURCES` load sequence so the module
system (`20-condensation.lisp` then `27-modules.lisp`) loads immediately
after the Prelude, ahead of every optional library. Previously the
pre-0.3 optionals (`07-shell`, `10-testing`, `11-optimizer-vau`,
`19-call-graph`, `22-guard` … `26-instrument`) loaded *before*
`27-modules.lisp`, so none of them could be wrapped in
`DEFMODULE`/`WITH-MODULE` at their own load position — the blocker for
the #56 namespacing retrofit. Only the load ORDER in `src/lib.rs`
changed; filenames keep their historical numbers, the optionals are
reordered by their real dependency edges (optimizer-vau → rules,
call-graph → guard, types → protocols), and `PRELUDE_SOURCES`
(`with_prelude`) is untouched. No user-visible behavior change: every
name still resolves identically; this only makes the module system
available to the libraries that will be retrofitted onto it.

## io: `read-file-section` decodes strictly — no more silent lossy text coercion (#359)

`read-file-section` decoded its bytes with `from_utf8_lossy`, silently
substituting U+FFFD for any non-UTF-8 byte — exactly the implicit lossy
text coercion epic #253's design rules out (text must cross the byte
boundary explicitly). It now decodes **strictly**: invalid UTF-8 signals a
descriptive error naming the offending byte offset, mirroring
`text:utf8->string`. Two explicit opt-ins replace the old silent behavior:
`read-file-section-lossy` (U+FFFD substitution, like
`text:utf8->string-lossy`) and `read-file-section-bytes` (the raw bytes as
an `Array<Char>`, to cross the text boundary yourself via the `text:` /
codec substrate). Both are READ-FS-gated like their sibling. `read-file`
(whole-file) already errored on invalid UTF-8 via `read_to_string`, and
`read-file-byte` already returned a raw integer — neither was ever lossy,
so neither changed. **Behavior change**: code that relied on
`read-file-section` silently tolerating non-UTF-8 input must now call
`read-file-section-lossy` (same result) or `-bytes` (raw). Tests:
`tests/test_read_file_section.rs`.

## stdlib: tail-recursive Prelude list/string builders — no more eval-frame overflow on ordinary-sized input (#361)

`string->list`, `filter` (the LIST fallback under the protocol), `take`,
`take-while`, `butlast`, `zip`, `pairlis`, `copy` (and its actual dispatch
target for lists, `copy-list*`), `remove-duplicates`,
`string-join`, `string-repeat` (and `make-string`, which calls it),
`string-capitalize`'s word-walk, and `string-split` recursed
non-tail-recursively — each built its result via `(cons x (recurse ...))`
(or the CONCAT equivalent for the string builders) with the recursive call
*inside* the cons, not in tail position. That is genuinely non-tail: it
consumed one native eval frame per input element, hitting the ~10000-frame
recursion guard on inputs of only a few thousand elements/characters —
`(string->list <4kb string>)` or `(filter #'evenp <5000-element list>)`
errored outright. Found during #257 (codecs); its workaround was local to
the codec modules, so every flat-Prelude caller stayed exposed.

Each is now a tail-recursive accumulator (+ `reverse`/`reverse-aux` at the
end) or, for the string builders, a direct accumulating concatenation —
the evaluator's TCO keeps native stack usage O(1) regardless of input
size. Purely an internal rewrite: arguments, return values, and edge
cases (empty input, `n <= 0`, `n` past the end, dotted tails) are
unchanged; new `$`-prefixed accumulator helpers are internal. Declared/
inferred type schemes for every touched public function are unchanged
(verified via `see-type` before/after).

## runtime(net): TLS port wrapping behind an off-by-default cargo feature (#365)

A new optional embedded module, `TLS` (`lib/43-tls.lisp`), wrapping a
connected TCP `Port` (#258) as a TLS client or server — the seam #258's own
design predicted. Backed by `rustls` + `webpki-roots` + `rustls-pemfile`
(owner ruling, #364/#365: rustls over native-tls, so nothing here links
system OpenSSL/SChannel/SecureTransport), all three behind a new **`net-tls`
cargo feature that is NOT in the default feature set** — the default build's
behavior and dependency tree are byte-identical to before this change; only
`cargo build --features net-tls` (or `cargo test --features net-tls`) pulls
in a TLS crate at all. The crypto provider is `ring`, not `aws-lc-rs`: no
cmake/nasm build-tool requirement.

A TLS stream is an ordinary `PORTS` `Port` (two new `PortState` variants,
themselves gated by `net-tls`): every `PORTS` read/write/close operation and
every `TCP` out-of-band operation (`shutdown!`, `set-read-timeout!`/
`set-write-timeout!`, `local-addr`/`peer-addr`) keeps working on it
unchanged. `tls:wrap-client`/`tls:wrap-server` take ownership of the
underlying TCP connection out of the plaintext `Port` you pass in (it
becomes `CLOSED` the instant it is wrapped — never simultaneously reachable
as both plaintext and TLS); `tls:connect`/`tls:connect-insecure!` are
`tcp:connect` + wrap sugar for the common case.

Verification is on by default (default root store: Mozilla's set, via
`webpki-roots`, plus any `:extra-roots` you supply as PEM — a String path,
`READ-FS`-gated, or `Array<Char>` bytes — this is also how a test harness
trusts a throwaway self-signed CA) and checks the certificate against
`:hostname`, also used for SNI. `:alpn` offers protocol names;
`tls:alpn-protocol` reads back what was negotiated. `tls:peer-certificates`/
`tls:peer-certificate-summary` expose the peer's raw DER chain and a
structural summary (count, leaf length, leaf bytes) — no X.509 parser is
part of this dependency ruling, so there are no parsed subject/issuer/expiry
fields, by design. `tls:sni-hostname` reads the SNI a client offered,
server-side. Server cert/key are supplied the same way as `:extra-roots`
(PEM path or bytes); a handshake timeout is the underlying TCP port's own
read/write timeout, set before (or after) wrapping.

**No insecure bypass without an explicitly named API, and a host opt-in.**
`tls:connect-insecure!`/`tls:wrap-client-insecure!` are the only way to skip
certificate verification — there is no keyword flag on `tls:connect` that
silently does it — and even they signal a structured `:policy-denied` error
unless the *host* embedding this interpreter separately calls the new
`Environment::set_allow_insecure_tls` (Rust-only, default `false`, modeled
on `set_net_policy`'s "Lisp cannot install/inspect this" shape). Lisp code
alone can never disable verification, no matter what it calls. Key material
is never exposed to any printer path.

**Feature-off behavior, not feature-off absence.** Every `TLS-*` kernel
builtin is registered unconditionally, so `(require 'tls)` and every
`tls:*` name always resolve regardless of how the crate was built — with
`net-tls` compiled out, every one of them except `tls:available-p` (which
reports the compiled-in state) signals a structured `:category
:tls-unavailable` error instead of doing any work, rather than an
unbound-variable error.

`HTTP` (#259, `lib/40-http.lisp`) gains `https://` client support when
`net-tls` is compiled in: `$http-check-scheme!` — the single scheme
checkpoint the plaintext-only design deliberately isolated for exactly this
— now permits `https://` (initial request or redirect `Location` alike)
when `(tls:available-p)`, connecting via `tcp:connect` then `tls:connect`
before speaking HTTP/1.1 over the resulting port; `http:request`/`get`/
`post` gained an `:extra-roots` keyword forwarded to `tls:connect`. With
`net-tls` compiled out, `https://` keeps its previous structured
`:https-unsupported` error (now naming the `net-tls` feature rather than
this now-closed issue). Redirects still never silently cross schemes.
Server-side `https://` (wrapping an accepted connection before `serve`/
`serve-one!` parses it) is out of scope here — `tls:wrap-server` already
composes directly with `tcp:accept` for a caller that wants one without
going through `HTTP`'s own accept loop.

Tests: `tests/test_tls.rs` (`#[cfg(feature = "net-tls")]`-gated,
loopback-only) — a throwaway self-signed CA + "localhost" leaf certificate
generated fresh per test via the `rcgen` **dev-dependency** (never a
build/normal dependency, so it does not affect `net-tls`'s "off by default"
story for embedders); client/server round trip both directions of the wrap,
negotiated ALPN, peer-certificate summary, verification failure against an
untrusted CA with the default root store, `connect-insecure!` denied without
the host opt-in and working with it, and `https://` end to end through
`http:request`. Feature-off behavior is covered in the normal suites instead
(`tests/test_net.rs`, `tests/test_http.rs`), gated
`#[cfg(not(feature = "net-tls"))]` so they run in the default and
`--no-default-features` builds and stay correct once `net-tls` is on.
Manual: `docs/manual/13-networking.md` §13.8; embedding: `docs/embedding.md`.

## runtime(os): typed Linux/POSIX interface, opaque owned handles, no raw syscalls (#260)

Two new optional embedded modules over a new `OS-*`/`OS-LINUX-*` Rust
kernel substrate (`src/evaluator/builtins_os.rs`, zero new crate
dependencies — `std::env`/`std::process`/`std::fs`/`std::time` only,
plus one hard-coded `kill(2)` FFI declaration, see below): `OS`
(`lib/41-os.lisp`, portable) and `OS-LINUX` (`lib/42-os-linux.lisp`,
typed Linux-specific facilities), per the epic's "portable module + a
Linux-only module, unsupported operations signal structured errors
rather than binding opaquely" ruling.

**No raw syscall numbers, no bare file descriptors/PIDs as authority.**
A spawned process is `LispVal::OsChild` — an opaque handle (compares by
identity, deterministic `wait!`/`try-wait!` reap, Drop backstop) never
reconstructible from a printed integer; its stdio pipes (when
requested) are ordinary #255 `PORTS` ports, reusing the existing
`wrap_reader`/`wrap_writer` embedder API rather than adding new port
representations. Signals go only through a fixed typed-name table
(`os:signal!`, `:term`/`:kill`/`:hup`/...) — never a raw signal number.

`OS`: process identity/environment (`args`, `executable-path`, `cwd`,
`chdir!`, `env-get`/`env-list`/`env-set!`/`env-unset!`, `pid`, `ppid`,
`hostname`), time (`now`, `monotonic-nanos`, `elapsed-seconds`,
`sleep`/`sleep-seconds`), randomness (`make-prng`/`prng-next` — a pure,
explicitly-seeded SplitMix64 generator — and `random-bytes`, OS-backed
secure entropy from `/dev/urandom`; the pre-existing global `random`
convenience function is untouched, not replaced), and process
spawn/control (`spawn` — explicit argv with **no shell interpolation**,
explicit/inherited environment, per-stream `:inherit`/`:null`/`:pipe`
stdio, returning a `(:handle :stdin :stdout :stderr)` alist —
`process-wait!`/`process-try-wait!`/`process-kill!`/`process-terminate!`/
`process-alive-p`/`process-id`, and `signal!` for PIDs not held as an
owned handle). `OS-LINUX`: `stat`/`lstat` (typed alist — size, mode,
uid/gid, nlink, ino/dev, mtime/atime/ctime, is-dir/is-file/is-symlink;
never a raw C struct) and `readlink`.

**Capabilities** (all off by default, same `require_*`/fence-attenuation
machinery as `READ-FS`/`NET-CONNECT`): `OS-ENV` (read identity/env),
`OS-ENV-WRITE` (mutate it), `OS-PROCESS` (spawn — a returned child
handle needs no further grant to `wait!`/`try-wait!`/`kill!`/
`terminate!`, the epic's "a returned handle is authority to continue"
rule), `OS-SIGNAL` (signal a PID not held as an owned handle).
`OS-LINUX-STAT*`/`OS-LINUX-READLINK*` reuse the existing `READ-FS` grant
rather than inventing a parallel one. Time/randomness are ungated (pure
or read-only-entropy, mirroring the pre-existing global `random`). A new
host policy hook, `Environment::set_os_policy`/`OsOperation`, mirrors
`set_net_policy` for spawn/signal (scope a grant to a specific
executable/argv/cwd or target PID) — checked in addition to, not
instead of, the capability.

**Structured errors** throughout (`:category` `:not-found`/
`:permission-denied`/`:already-exists`/`:invalid-argument`/`:closed`/
`:policy-denied`/`:unsupported-platform`/`:signal-failed`/`:other`),
following #258's `builtins_net.rs` pattern.

**Deferred** out of this increment (see the ticket's own "only after the
basic resource/polling model is stable" sequencing): a standalone `pipe`
primitive not tied to a spawned child, terminal/PTY settings,
eventfd/timerfd/signalfd/epoll, Unix-domain sockets, and openat-style
directory-relative operations.

**`kill(2)` FFI**: `SIGTERM`/arbitrary-PID `SIGNAL!` need a signal number
Rust std has no safe API for; `src/lib.rs` declares one hard-coded
`unsafe extern "C" { fn kill(pid: i32, sig: i32) -> i32; }` (the same
technique `std::process::Child::kill` uses internally for `SIGKILL`) —
a single fixed, typed, internal binding, not the "arbitrary FFI"/"raw
syscall numbers" the epic rules out; Lisp only ever reaches it through
the fixed signal-name table and the typed kernel primitives.

Relation to `lib/07-shell.lisp`: `shell`/`sh` (unchanged) remain the
`/bin/sh -c` convenience escape hatch; `os:spawn` is this ticket's
principled typed layer — explicit argv, no shell interpolation,
non-blocking wait, and kill/terminate control none of `shell`'s API
exposes.

## stdlib(http): capability-gated streaming HTTP/1.1 client and server (#259)

A new optional embedded library, `HTTP` (`lib/40-http.lisp`) — an
HTTP/1.1 client and server written **entirely in Lisp** over the #258
TCP substrate and the #257 codecs (`URL` for parsing, `MIME` for
ordered/case-insensitive multi-value headers, `JSON` for
`http:collect-json`): **zero new crate dependencies, zero new Rust
kernel surface** (the ticket's "back it with a Rust HTTP crate" text was
overridden by the epic's no-new-dependency ruling; status-line/header/
chunked framing proved to be ordinary Lisp string/byte work). HTTP/2 and
HTTP/3 are out of scope. `(require 'http)` on a prelude environment;
`with_stdlib()` loads it eagerly like every optional module.

**Plaintext `http://` only**: TLS is pending the owner dependency ruling
(#365), so `https://` — given directly or arriving via a redirect
`Location` — is a structured `:CATEGORY :HTTPS-UNSUPPORTED` error naming
that issue, checked at one single scheme checkpoint where TLS later
slots in without API change; never a silent downgrade.

Client: `http:request` (+ `http:get`/`http:post`), request bodies
NIL/String/`Array<Char>`/readable port (ports stream out chunked);
response `:BODY` is an unread framing-aware body stream —
`Content-Length` exact / chunked (hex size lines, extensions, trailers,
zero-chunk terminator) / read-to-close / no body for HEAD/1xx/204/304 —
read incrementally (`http:stream-read!`/`stream-eof-p`/`stream-close!`)
or collected bounded (`http:collect-bytes`/`-string`/`-json`, 10 MiB
default cap; text is an explicit UTF-8 step). `Connection: close`
always (no pooling). Timeouts: connect / per-read / overall deadline.
Redirects: 301/302/303/307/308, hop-capped, 303→GET, 301/302 POST→GET,
307/308 method+body-preserving (unreplayable streamed bodies are a clear
error), cross-origin hops strip `Authorization`/`Cookie`/
`Proxy-Authorization`; no ambient proxy variables.

Server: `http:serve`/`http:serve-one!` over a `tcp:listen` listener;
handler gets a request alist (path/query/headers/streaming body — CL and
chunked framing both) and returns `http:respond` alists (body
NIL/String/bytes/port, `Content-Length` set automatically, port bodies
chunked). Serial keep-alive: one connection served fully before the next
accept (concurrency is #140's business); request-line/header-size/
header-count/body-size limits enforced (oversize body → `413` without
running the handler); an uncaught handler error is a generic `500` that
never leaks the condition to the peer (`:on-error` receives it
host-side); `:stop-p`/`:max-requests` for between-connection shutdown.

**No new capability**: requiring `HTTP` grants nothing — the client
rides `tcp:connect`'s `NET-CONNECT` gate, the server `tcp:listen`'s
`NET-LISTEN`, both fence-attenuated as ever (tested for both sides).

Fixed en route: `lib/27-modules.lisp` now declares its real dependency
`(require 'condensation)` — under `with_prelude()`, `(require 'modules)`
followed by any `WITH-MODULE` body (e.g. `(require 'text)`) died with
"unbound variable: CONDENSE-APPEND-NEW" because `with_stdlib()`'s eager
load order had been masking the missing declaration.

Tests: `tests/test_http.rs` — loopback-only `std::thread` peers,
OS-assigned ports; chunked/CL/204/304 framing, repeated headers,
case-insensitive lookup, truncated bodies, malformed status lines, read
timeouts, >100 KB bodies both framings (tail-recursive, stack-safe),
redirect matrix incl. loop capping and credential stripping, server
parsing/dispatch/keep-alive/413/500-sanitization, capability denial and
fence attenuation. Manual: `docs/manual/13-networking.md` §13.7.

## runtime(net): capability-gated DNS, TCP, and UDP over binary ports (#258)

Lamedh now has synchronous networking: DNS resolution, TCP (connect/bind/
listen/accept/shutdown/timeouts), and UDP (bind/send-to/receive-from),
built entirely on `std::net` — **zero new crate dependencies**. Three new
optional embedded libraries follow the epic #253 namespace ruling (a
genuinely new facility, not flat-namespace growth): `NET`
(`lib/37-net.lisp`, addresses/DNS), `TCP` (`lib/38-tcp.lisp`), and `UDP`
(`lib/39-udp.lisp`). **TLS is explicitly deferred** — see below.

Representation: a connected TCP stream is an ordinary `LispVal::Port`
(#255) — a new `PortState::TcpStream` variant — so every `PORTS` operation
(`read-byte!`/`write-bytes!`/`close!`/`with-open-port`/`port-p`/...) works
on it unchanged, and it is the seam a future TLS layer wraps without an
API change. Listeners and UDP sockets are not byte streams, so they get
their own opaque resource, a new `LispVal::NetHandle` (`NetHandleObj` in
`src/lib.rs`) — identity-compared, printed, self-evaluating, and Drop-
backstopped exactly like `Port`. Kernel substrate:
`src/evaluator/builtins_net.rs`.

Addresses: `NET:ADDRESS` is a `DEFRECORD` (family/ip/port) — first-class,
printable data; the kernel never hands a raw `std::net::SocketAddr` to
Lisp, only a `(family ip port)` triple that `NET` wraps.
`NET:ADDRESS->STRING` brackets IPv6 (`"[::1]:8080"`). `NET:RESOLVE`
resolves a host (and optional service port) to an ordered list of
addresses; `NET:LOCAL-ADDR`/`NET:PEER-ADDR` inspect a connected port or
handle.

TCP: `TCP:CONNECT` (optional timeout-ms), `TCP:LISTEN` (backlog argument
accepted for API completeness but currently advisory-only — `std::net`
has no OS backlog customization without an extra crate), `TCP:ACCEPT`
(returns `(port . peer-address)`), `TCP:SHUTDOWN!` (`:READ`/`:WRITE`/
`:BOTH`), `TCP:SET-READ-TIMEOUT!`/`SET-WRITE-TIMEOUT!`,
`TCP:CLOSE-LISTENER!` (idempotent; every subsequent `ACCEPT` errors
immediately — a blocked `ACCEPT` on another OS thread is not guaranteed
to unblock, since plain `std::net::TcpListener` has no portable
wakeup-on-close).

UDP: `UDP:BIND`, `UDP:CONNECT!` (sets a default peer), `UDP:SEND-TO`/
`UDP:SEND`, `UDP:RECEIVE-FROM` (returns `(bytes peer-address
possibly-truncated-p)` — datagram boundaries are preserved; the
truncation flag is a best-effort "received length equals the requested
buffer size" signal, since plain `std::net` exposes no `MSG_TRUNC`
without raw syscalls, out of this issue's no-new-dependency/no-ioctl
scope).

Capability model: three new ambient authorities, checked through the same
`require_*`/`cap_mask_allows` dynamic-extent-fence pattern as
`READ-FS`/`CREATE-FS`/`IO` (#320/#325) — verified directly, a networking
call inside `(with-capabilities () ...)` fails even when the host/CLI
granted the capability. `NET-DNS` gates explicit resolution
(`NET:RESOLVE`); `NET-CONNECT` gates outbound connections/sends
(`TCP:CONNECT`, `UDP:CONNECT!`, `UDP:SEND-TO`); `NET-LISTEN` gates
binding/listening (`TCP:LISTEN`, `UDP:BIND` — even an ephemeral-port UDP
socket receives from any sender once bound, so it needs the "inbound
traffic" capability like a TCP listener does). Once a resource is
acquired, continued use needs no further check (#255's "a successfully
returned handle is authority to continue" rule) — reading/writing an open
TCP port, or sending on an already-`CONNECT!`ed UDP socket, is
unrestricted.

In addition to the capability, a new Rust-only embedder hook,
`Environment::set_net_policy` (`src/environment.rs`), is consulted before
every resolve/connect/bind with the operation and the caller-supplied
host/port (not yet DNS-resolved): a scoped-grant mechanism so a broad
`NET-CONNECT` grant (e.g. for an HTTP client) does not become
unrestricted SSRF authority. `None` (the default) allows every operation
once its capability is granted; Lisp code cannot install, replace, or
inspect the policy. Errors are structured `LispVal::Error` values whose
`data` alist includes `:OPERATION`/`:CATEGORY`/`:HOST`/`:PORT`/
`:OS-ERROR`, `:CATEGORY` being one of `:TIMEOUT`/`:REFUSED`/`:RESET`/
`:DNS`/`:CLOSED`/`:POLICY-DENIED`/`:ADDR-IN-USE`/
`:ADDR-NOT-AVAILABLE`/`:OTHER` — extended onto `PORTS`' existing
`:OPERATION`/`:KIND`/`:NAME`/`:OS-ERROR` error shape for TCP-stream byte
operations too, so a timed-out `read-byte!` on a TCP port classifies the
same way a failed `TCP:CONNECT` does.

**TLS deferred.** The issue's TLS section (wrap a connected TCP port as a
TLS client/server port, certificate verification, ALPN/SNI) is out of
scope for this change: it forces a TLS-crate dependency decision that
belongs to the project owner, and this issue ships zero new dependencies.
The port-wrapping design (a TCP connection is an ordinary `Port`) is the
seam a TLS layer wraps later without changing the `PORTS`/`TCP` API.

## checker: literal-nil `if` joins stop committing to `(list a)` — the nil-on-miss guard idiom checks (#336)

The on-demand derived-scheme path (#308) was re-introducing the bias the
declared layer's honesty rule 1 exists to prevent: deriving `parse-integer`
(body `(if hit n nil)`) committed the `if` join to the nil side, producing
`(-> (a) (list b))`, and the standard guard idiom downstream —
`(let ((n (parse-integer s))) (if (numberp n) n 10))` — was then REJECTED
with "`if` branches disagree: List(Var) vs Int64". Now a literal-`nil`
branch meeting a non-list branch (ground scalar or still-free variable)
degrades the `if` to `any` (gradual, matching `when`/`unless`) instead of
erroring or pinning a free variable to "list of something"; nil-vs-list
still unifies as a list, and two non-nil branches that genuinely disagree
still error. A companion fix keeps self-recursive nil-on-miss helpers
honest: when a body's final type degrades to `any` but a recursive call
already concretized the assumed return variable mid-elaboration,
`check_callee` forces the assumption back to `any` before generalizing
(this also newly CHECKS `$require-resolve-disk`, previously a TYPE-ERROR).
`cond` joins are deliberately unchanged (see `elab_cond`'s comment; the
`cond` analogue needs a nil-on-miss-aware recursion assumption — a 0.4
direction the ticket itself names). Docs: the join rule is described in
docs/typed-checker-design.md.

## stdlib(io): format's directive set grows, plus READ-LINE, WITH-OUTPUT-TO-STRING, and s-expression file round-trip (#150)

Closes out the I/O & formatting ticket that #255's PORTS module left
partially done. `format` (`lib/18-format.lisp`) grows from `~a ~s ~d ~% ~~`
to `~a ~s ~d ~f ~x ~o ~b ~c ~% ~& ~~ ~{...~} ~^`: `~f`/`~,<n>f` fixed-point
floats, `~x`/`~o`/`~b` integer radix, `~c` bare-character rendering, `~&`
fresh-line (scoped to the current `format` call's own output — nothing in
the language tracks a destination's column across calls), `~{...~}` list
iteration with the `~a~^, `-style early-stop separator idiom named as
optional in the original ticket. **An unrecognized directive, or a
supported one written with an unsupported numeric/colon/at-sign prefix
(`~3a`, `~:d`), is now a hard error naming it, not the old silent
pass-through** — the larger directive set made a typo too easy to miss;
see `docs/cl-divergences.md`. `format`'s destination also now accepts a
`PORTS` port (writes the UTF-8 bytes to it), on top of the existing `nil`
(string) and `t` (stdout).

New on top of `PORTS` (#255), each lazily `(require 'ports)`ing on first
use so an environment that never touches I/O never pays for it: `read-line`
(`&optional port`, defaulting to the process's stdin under the `IO`
capability) and `with-output-to-string` (capture writes to a fresh
in-memory port as a string, always closing the port, even on error).
`read-sexpr-file`/`write-sexpr-file` round-trip a list of s-expressions
through a file on top of the existing whole-file `read-file`/`write-file`
builtins and the existing `read-string` reader builtin — no new Rust
kernel surface for any of this ticket. `format-build`'s control-string
walk and the new `~{...~}` iteration helper both stay tail-recursive
(stack-safe past the #361 10,000-frame trap for both a long control
string and a long iteration list).

## stdlib(data): optional JSON, URL, Base64, hex, and MIME codec modules (#257)

Five new optional embedded libraries for ordinary application and HTTP
programming, following the `TEXT`/`PORTS` namespace ruling from epic
#253: `BASE64` (`lib/32-base64.lisp`), `HEX` (`lib/33-hex.lisp`), `URL`
(`lib/34-url.lisp`), `JSON` (`lib/35-json.lisp`), and `MIME`
(`lib/36-mime.lisp`) — `(require 'name)` or `(import name)`, independently
of each other. All five are pure data transforms: **no capability is
required**, and every operation works inside a sandbox with every
capability denied. Every module is 100% Lisp — no new Rust kernel
builtins were needed; JSON parsing leans on the existing `STRING->NUMBER`
kernel primitive for exact int64-vs-float number classification and
IEEE-754-faithful float lexing, and every codec's per-character/per-byte
scan is written tail-recursively over UTF-8 byte codes (via
`TEXT:STRING->UTF8` + `ARRAY->LIST`, both native and O(n)) rather than the
Prelude's `STRING->LIST`, which recurses once per character and is not
stack-safe past a few thousand characters — a general fix for any large
flat input, not just JSON's own explicit `:MAX-DEPTH` nesting guard.

`JSON:PARSE`/`STRINGIFY`: object↔hash table (`String` keys, last-key-wins
on duplicates), array↔`Array` (not a list — the ticket's mapping, not a
free choice), `true`/`false`/`null`↔`T`/`NIL`/the keyword `:NULL` (three
mutually distinct values — `:NULL` avoids the `NIL`-is-both-false-and-
empty-list pun), integer literals in `i64` range as exact `Number`s,
literals outside that range controlled by `:ON-INTEGER-OVERFLOW` (`:ERROR`
default, or `:FLOAT` to widen instead of erroring), every other number as
`Float`. `STRINGIFY` always writes a `.` in `Float` output (even for a
whole value like `2.0`) so a `Float` never silently round-trips back as an
integer `Number`; `NaN`/infinite floats are a `STRINGIFY` error, not a
silent approximation. Strict throughout: rejects trailing garbage,
unescaped control characters, leading zeros, and unpaired `\u` surrogate
escapes, with every error carrying a line/column position;
`:MAX-DEPTH` (default 512) bounds nesting so deep input is a clean error
instead of a native stack overflow. `:PRETTY`/`:INDENT` control compact
vs. indented serialization.

`BASE64:ENCODE`/`DECODE` and `HEX:ENCODE`/`DECODE`: `Array<Char>`
bytes↔ASCII `String` (a byte is a `Char` or an integer 0-255, per the
epic's byte-array convention), every one of the 256 byte values
round-trips exactly in every position. Base64 supports `:ALPHABET`
(`:STANDARD` RFC 4648 §4 `+/`, or `:URL` RFC 4648 §5 `-_`) and `:PAD`
(default `T`) independently; Hex supports predictable-case `:CASE`
(`:LOWER` default, `:UPPER`) on encode and is case-insensitive on decode.
Both decoders are strict: invalid characters, misplaced/wrong-count
padding, and length/padding-policy mismatches are named errors.

`URL:ENCODE-PATH-SEGMENT`/`ENCODE-QUERY-COMPONENT` use different
safe-character sets (conflating path-segment and query-component
percent-encoding is a real bug class); `DECODE` is context-free (one
decoder for both, `:LOSSY` mirrors `TEXT:UTF8->STRING`/`-LOSSY`).
`URL:PARSE`/`BUILD` split/rebuild `SCHEME`/`USERINFO`/`HOST`/`PORT`
(handles a bracketed IPv6 literal)/`PATH`/`QUERY`/`FRAGMENT` (the latter
three returned raw, never auto-decoded, avoiding double-decode ambiguity)
via a small explicit state machine — no regular expressions.
`URL:PARSE-QUERY`/`BUILD-QUERY` preserve repeated keys and ordering as a
list of conses, never collapsed into a hash table.

`MIME:HEADERS-*`: a header list is `(name . value)` conses in original
order with original case preserved — deliberately not a hash table, so
`HEADERS-GET-ALL` never collapses a repeated header like `Set-Cookie`
(`HEADERS-GET` returns only the first match; `HEADERS-ADD`/`-SET`/
`-REMOVE`/`-NAMES` round out the API). `MIME:PARSE-CONTENT-TYPE`/
`BUILD-CONTENT-TYPE` handle Content-Type parameters including
quoted-string values with backslash escapes.

New manual chapter: [12. Codecs](docs/manual/12-codecs.md).

## runtime(io): binary ports and deterministic ownership for host resources (#255)

Lamedh now has a synchronous binary `Port` abstraction for byte streams —
files, in-memory byte buffers, and the process's standard streams — living
in a new optional embedded library, the `PORTS` module
(`lib/31-ports.lisp`, `(require 'ports)` or `(import ports)`), following
the namespace ruling from epic #253 and mirroring how `TEXT` (#254) wraps
its kernel primitives. Representation: a new opaque `LispVal::Port`
variant (`PortObj` in `src/lib.rs`) backed by a Rust enum over
`fs::File`/`Cursor<Vec<u8>>`/`Vec<u8>`/the standard streams/a
host-registered `Read`/`Write`, compared by identity like
`Array`/`HashTable`/`Environment`; the kernel `PORT-*` substrate
primitives live in `src/evaluator/builtins_ports.rs`.

Construction: `ports:open-input`/`open-output`/`open-append` (files),
`ports:open-input-bytes`/`open-output-bytes` + `output-contents`
(in-memory byte buffers), `ports:stdin`/`stdout`/`stderr` (the process's
standard streams). Binary operations work uniformly across every port
kind: `read-byte!`/`read-bytes!` (EOF is `NIL` from `read-byte!`, a
possibly-empty `Array<Char>` — never `NIL` — from `read-bytes!`),
`write-byte!`/`write-bytes!` (returns the count actually written, so
partial writes are observable), `flush!`, `close!` (idempotent — a
second close is a silent no-op), `open-p`/`input-p`/`output-p`/
`seekable-p`, and `position`/`seek!` on seekable ports (files and
byte-array input ports; byte-array output ports and the standard streams
are not seekable and signal a structured error on `position`/`seek!`).
`ports:position` is qualified-only — deliberately left out of the export
list so `(import ports)` never shadows the Prelude's flat
`(position item lst)` list helper.
Text wrappers (`read-line!`, `read-string!`, `write-string!`,
`read-all-bytes!`) are thin, explicit layers over `TEXT`'s UTF-8
boundary (#254) — bytes never implicitly become text. `with-open-port`
closes its port on every exit from its body — normal return, an ordinary
error, `THROW`, `RETURN-FROM`, or `GO` — via `UNWIND-PROTECT`; Rust's
ordinary `Drop` (the file closes when the last reference to the port
value is dropped) is a last-resort safety net, not the documented
contract.

Capability model unchanged from the existing filesystem builtins: opening
a file port for reading needs `READ-FS`, for writing/appending needs
`CREATE-FS`, `(ports:stdin)` needs `IO`; `stdout`/`stderr` and in-memory
ports need no capability (matching `PRINC`/`PRIN1` already writing to
stdout unconditionally). Acquisition is gated by `require_read_fs`/
`require_create_fs`/`require_io` exactly like `read-file`/`write-file`,
so `WITH-CAPABILITIES`'s dynamic-extent fence attenuation (#320/#325)
reaches port construction the same way it reaches every other host
builtin — verified directly: a port-open call inside
`(with-capabilities () ...)` fails even when the host/CLI granted the
capability. I/O errors are structured `LispVal::Error` values whose
`data` is an alist of `:operation`/`:kind`/`:name`/`:os-error`, not just
an English string.

Embedding: `LispVal::wrap_reader`/`wrap_writer` let a host hand Lisp code
an arbitrary `Read`/`Write` stream as a port (a pipe, a decompressor, a
captured buffer, ...) without ever exposing a raw file descriptor to
Lisp — see `docs/embedding.md`.

## runtime(modules): REQUIRE/PROVIDE and the Prelude/optional-library split (#256)

Lamedh now has named, dependency-aware, load-once library units —
`(require 'name)` / `(provide 'name)` — layered on the existing global
symbol table with zero new symbol-identity machinery (no Common Lisp
packages, no `pkg:symbol` reader syntax, no import renaming, no enforced
privacy; see `lib/06-require.lisp`'s header for the full design). This is
a *loading* discipline, distinct from and composable with `defmodule`'s
existing *naming* discipline (`lib/27-modules.lisp`, docs/manual/10-modules.md
§10.7).

`require` resolves a module name through a per-environment registry in
order: host-registered sources (`env.register_module(name, source)`,
no capability required), sources embedded in the binary (no capability
required), then — only under `READ-FS` — files under host-configured disk
search paths (`env.add_module_search_path(path)`; Lisp can read but never
set this list, so a host constrains disk resolution without exposing that
authority to sandboxed code). A second `require` of an already-loaded
module is a documented no-op; a module whose source errors, or which
finishes without calling `(provide 'name)`, is *not* marked loaded (partial
top-level definitions are not rolled back — this was never a transaction).
A `require` for a module already mid-load (directly or transitively) is a
hard cycle error naming the full chain. `(require-reload 'name)` is the
explicit development escape hatch; ordinary `require` never silently
re-evaluates. `provide` takes an optional exports list (metadata only);
`require` warns on an unbound declared export or a cross-module export
collision (errors instead, given `*require-strict-exports*`).
`(loaded-modules)`, `(module-state 'name)`, and `(module-info 'name)`
introspect the registry.

New `Environment::with_prelude()` loads only the stable general-purpose
vocabulary (core forms, lists, math, control flow, functional/string/
sets-hash/conditions/array helpers, `format`, `setf`/CL-compat, and
`require`/`provide` itself — see `src/lib.rs`'s crate doc for the exact
file list) — lighter and faster-starting than `Environment::with_stdlib()`,
which remains fully source- and behavior-compatible: it is now defined as
the Prelude plus every previously-unconditional optional library (shell,
Lisp 1.5 compatibility, testing, the optimizer, call-graph analysis,
condensation, guard fences, pattern matching, the rulebook, variants,
instrumentation, `defmodule` itself, the type table, protocols, the
`TEXT` module, and the help system — including 20-condensation.lisp,
closing the epic #253 acceptance criterion that it be loadable as an
embedded optional module rather than only via `-i lib/`), loaded in the
same order as before and immediately marked REQUIRE-loaded so a later
`(require 'name)` against a `with_stdlib()` environment is a correct
no-op rather than a redundant re-evaluation. Embedder API additions:
`Environment::with_prelude`, `Environment::register_module`,
`Environment::add_module_search_path`/`clear_module_search_paths`,
`lamedh::require_module`, `lamedh::loaded_modules`.

## stdlib(text): complete String API and the explicit UTF-8 Array<Char> boundary (#254)

`lib/14-strings.lisp` (the flat Prelude string surface from #147) is now
a complete String API: construction/access (`make-string`,
`string-concat`, `string-empty-p`, bounds-checked `char-at`), the full
case-sensitive comparison family (`string<`, `string>`, `string<=`,
`string>=`, `string-ne`, alongside the existing `string=`/`string-lessp`)
and a new Unicode-aware, locale-independent case-insensitive family
(`string-ci=`, `string-ci<`, `string-ci-ne`, ...), reverse search
(`string-last-index-of`), occurrence counting (`string-count`),
`string-replace-first`/`string-replace-all`, one-argument
`string-trim-left`/`string-trim-right`, `string-capitalize`, and
`string-reverse`. `string-lessp`'s pre-existing case-sensitive (not CL's
case-insensitive) meaning is unchanged and undisturbed by the new
`-ci` family. New Rust kernel primitive `string-casefold*` backs the
case-insensitive comparisons via Rust's locale-independent Unicode case
fold.

New `TEXT` module (`lib/30-text.lisp`, `(defmodule text ...)` /
`with-module`, 0.3's module story) carries the explicit, non-coercive
String <-> UTF-8 `Array<Char>` boundary: `(text:string->utf8 s)`,
`(text:utf8->string bytes)` (strict — signals a descriptive error naming
the offending byte offset on invalid UTF-8), and
`(text:utf8->string-lossy bytes)` (U+FFFD substitution). `Char` stays
exactly a `u8` byte and `Array<Char>` stays the ordinary dynamic array
already used by the #137 typed/JIT `(array char)` island — no new value
representation. New optional-library surface is namespaced per the
epic #253 ruling rather than growing the flat Prelude; existing #147
names are untouched.

## variant-case composes with the checker (#350)

The checker has a native eliminator rule for `variant-case`: the
scrutinee unifies with the clause constructors' owning variant, clause
vars bind positionally to the constructor's field types, and every
clause body joins to one result type. Before this, clauses like
`(circ (r) (* r r))` were misread as constructor applications, so every
variant-consuming `defun` carried a false `TYPE-ERROR` and was stuck on
the dynamic tier — the two flagship 0.3 features (sums and the checker)
didn't compose. Now `(defun area (x) (variant-case x (circ (r) (* r r))
(sq (s) (* s s))))` checks as `(-> (SHAPE) INT64)`, parametric variants
generalize (`(defun opt-len (o) (variant-case o (some (v) 1) (none ()
0)))` : `∀a. (option a) → int64`), wrong-variant scrutinees are rejected
at call sites, and binder-count/clause-body errors are real errors.
Exhaustiveness stays a runtime concern (the vau names missing brands).

## Docs: divergences from Common Lisp

New one-pager `docs/cl-divergences.md` — the cheat-sheet for readers
with CL reflexes, every claim probe-verified: Lisp-1 namespace, wrapping
64-bit integers (no bignums/rationals), `'a'` char literals, pure
`sort`/`rplaca`, collection-first hash accessors, the absent/replacement
table (loop→dotimes/while, CLOS→protocols, values→lists,
eql→eq/equal, …), same-word-different-behavior notes (`defvar`,
`format`'s exact directive set, `case` defaults), and the list of CL
reflexes that just work.

## Records — one definition form (breaking)

```lisp
(defrecord npc
  (tag symbol) (hp int64) (loot (list string))
  (:invariant (>= hp 0))
  (:derive equality lens))
```

- **`defrecord` is the only way to define a record**, and it does
  everything `defconcept`/`defstruct`/`defrecord` did together: branded,
  checker-denotable, NOMINAL, row-subsumable types over one runtime
  representation (StructObj), tier-dispatched — all-native fields compile,
  anything else runs dynamic with the same surface
  (`(record-compiled-p 'name)` reports the tier). Generates `make-Name`,
  `Name-p`, `Name-field`, `validate-Name`; optional `(:invariant ...)` and
  `(:derive equality|printer|lens ...)` sections; bare field names mean
  `(field any)`; the condensation trace (`condense-trace`, `edit!`,
  `deflaw`, `example`, fingerprints) works on every record.
- **Removed: `defconcept`** — use `defrecord`; a legacy
  `(:fields ((f ty)...))` section is still accepted to ease migration.
- **Removed: untyped `defstruct`** — with its keyword constructor protocol
  and `set-NAME-FIELD!` mutators. Records are values: update with
  `record-with`. `setf` accessor places still expand to
  `(set-<accessor>! obj v)` against user-defined mutators.
- **Removed: the positional record representation** (`(BRAND f1 ...)`
  lists). `defstruct-typed` remains only as internal machinery behind the
  compiled tier.
- `record-ref` / `record-with`: by-name field read and functional update
  with checker-native row rules — `(defun worth (x) (record-ref x 'value))`
  derives `(forall (a b) (-> ((record ((value a)) b)) a))` with no axioms.
- Records print as `#S(BRAND v ...)` and the reader accepts `#S(...)`
  literals: print/read round-trip (spawn and channel serialization), usable
  as source syntax.

## Sequence protocols: map and for-each

- `(map coll fn)` — kind-preserving map as a protocol (list → list,
  array → array, string → string); `(for-each coll fn)` visits for
  effect over list/array/string/hash, with the hash instance receiving
  `(fn key value)`. Collection FIRST (protocols dispatch on their first
  argument — and it matches the container convention). Extend either
  with `definstance`.
- Ruled: `filter`/`reduce` stay list-specific and fn-first (the
  `mapcar`/`every` heritage class); protocols dispatch on the first
  argument, so protocolizing them would flip their argument order.
  Convert at the edge (`array->list`, `string->list`) for other kinds.
- **Breaking**: the Lisp 1.5 appendix's `map` (apply f to successive
  TAILS, return nil) is renamed **`map-tails`** — the bare name now means
  what every modern reader expects. Documented appendix deviation.

## Stdlib staples

Gap-probe additions (each follows its class's argument order):

- `(sort-by lst keyfn [pred])` — sort by extracted key, collection first
  like `sort`; `pred` (default `#'<`) compares keys.
- `(enumerate lst [start])` — index/element pairs, `zip` shape.
- `(frequencies lst)` — `(element . count)` alist, first-seen order;
  typed `(forall (a) (-> ((list a)) (list (pair a int64))))`.
- `(string-pad-left s width [pad])` / `string-pad-right` /
  `(string-repeat s n)` — padding never truncates.

## One dispatch system (breaking)

- **Removed: `definterface`, `implements?`, `method`, `method-symbol`**
  and the whole lib/21-interfaces layer (row-aware signature unifier,
  fingerprinted claims). Two dispatch mechanisms was one too many:
  `defprotocol`/`definstance` is the survivor.
- The conformance value lives on, re-seated on protocols:
  `(implements! type protocol...)` asserts that TYPE carries a clean
  instance of every named protocol (graded INSTANCE / MISMATCH — the
  implementation's checker verdict is a type error / MISSING), and
  `implements-p` is the predicate form. A "contract" is a set of
  protocol names.
- `examples/npcs.lisp` and `examples/oo-patterns.lisp` rewritten to
  protocols; identical output, less machinery.

## HOF protocols are function-first (breaking)

- Ruled: higher-order functions follow the CL convention — FUNCTION
  FIRST. `map` and `for-each` flip to `(map fn coll)` /
  `(for-each fn coll)`; `option-then` and `result-then` flip to
  `(option-then f o)` / `(result-then f r)`, matching
  `option-map`/`result-map`. Access operations (`ref`, `put!`, `copy`,
  `sort-by`) stay collection-first, matching CL's `aref`/`elt`/`sort`.
- Protocols now declare their dispatch position:
  `(defprotocol map "..." (:dispatch 1))` dispatches on the second
  argument (kernel: `declare-protocol-dispatch!`; the checker selects
  instances by the dispatch argument's shape).
- `filter` is now a generic kind-preserving protocol — it was already
  fn-first, so nothing breaks: lists as before, plus arrays and strings
  (`(filter #'alpha-p "a1b2c")` is `"abc"`).

## Invariants are enforced at construction (breaking)

- `make-Name` now REFUSES a value the `:invariant` would fail
  (`MAKE-ACCT: invariant violated`) instead of constructing it; the
  wrapper captures the validator at definition time, so later rebinding
  `validate-Name` cannot weaken construction. `validate-Name` remains
  the judgment for the two roads that bypass the constructor door:
  `record-with` updates and `#S` reader literals — validate explicitly
  after either.

## flatten respects dotted pairs (breaking)

- `flatten` now flattens nested PROPER lists only; a dotted pair is a
  leaf: `(flatten '((1 . 2) (3 4)))` is `((1 . 2) 3 4)`. The old
  behavior recursed into every cons and silently destroyed
  alist/coordinate-shaped data (it turned the classics' game-of-life
  world into bare integers). New `proper-list-p` predicate, typed.

## Dotted parameter tails

- `(lambda (a . more) ...)`, `(defun f (a . more) ...)`, and
  `(defmacro m (test . body) ...)` now accept the classic dotted-tail
  shorthand as `&rest` (previously an inscrutable `list_to_vec` error).
  Mixing both spellings errors; fexprs keep their fixed `(args env)`
  shape with a message that says so.

## random is a PRNG now

- `random` previously returned `nanos-since-epoch mod n` on EVERY call —
  a monotonic wall-clock ramp, not a random sequence (found when the
  monte-carlo-pi example converged to 2.57). It is now SplitMix64 over
  persistent thread-local state, lazily time-seeded; new
  `(random-seed! n)` makes runs reproducible.

## The substrate star (breaking)

The monomorphic per-type implementations behind the protocols now carry
a trailing `*`, in the old Lisp tradition of marking a name as visibly
outside the normative vocabulary: `string-length*`, `array-length*`,
`hash-table-count*`, `list-length*`, `array-map*`, `copy-list*`,
`array-copy*`, `copy-hash*`, `array-fetch*`, `array-store*`. The
unstarred names are REMOVED. Write against the protocol names
(`length`, `map`, `copy`, `ref`, `put!`); call a starred form when
you've committed to the type and want the direct monomorphic call
(until 0.4 splices instances at call sites, that's the hot path).
Unstarred survivors are not substrate: converters (`array->list`,
`char->code`, ...), true type-specifics (`string-split`, `array-fill`,
...), and the separately-ruled lenient reads (`gethash`, `nth`, `elt`).

## Access protocols: ref, put!, copy

One vocabulary over the per-type access zoo, all collection first:

- `(ref coll k)` — strict read at an index/key/field: lists, arrays,
  strings, hash tables, and records (by brand, via the fallback).
  **Absence is an ERROR**, which is what lets every instance carry an
  honest result type (`(check-type (ref (list 1 2) 0))` is `int64`);
  the lenient nil-on-miss reads keep their old names (`gethash`, `nth`,
  `elt`). A known type with no instance is a static error.
- `(put! coll k v)` — write, returns `v`: arrays and hash tables (the
  mutable containers; records are values — `record-with`).
- `(copy x)` — fresh list/array/hash (**`copy-hash` was missing
  entirely and is new**), identity on immutable strings, Lisp 1.5
  structure-copy fallback for atoms.
- The type-prefixed names (`fetch`, `store`, `array-copy`, ...) remain
  as the monomorphic substrate the instances dispatch to and compile
  through. Ruled: `char-code` (strict kernel) vs `char->code` (coercing
  wrapper) are not duplicates; both stay.

## Dotted pairs in the checker

- `(cons 'k 2)` now types as `(pair symbol int64)` instead of erroring:
  a cons whose tail is a known non-list ground type takes the
  dotted-pair view, and `car`/`cdr` project known pairs. Unknown tails
  keep the list-cons view (the recursion default), so existing derived
  schemes are unchanged. The alist-cell idiom types end to end.
- New example: `examples/wordcount.lisp` — the classic word-frequency
  report, dogfooding the 0.3 staples (`frequencies`, `sort-by`,
  `enumerate`, padding, `for-each`, Option, `variant-case`). Found both
  the missing pair rule and the staples gaps.

## Typed protocols

```lisp
(defprotocol volume "loudness of a thing")
(definstance volume ((n int64)) int64 (* n 2))
(definstance volume ((s string)) int64 (string-length s))
```

- One name, many typed instances, three resolutions: the CHECKER selects
  the instance whose shape matches the first argument's inferred type and
  gives its precise scheme (a known type with no instance is a static
  error — "no `volume` instance for (list int64)"); the RUNTIME
  dispatches on the value's kind (list/string/array/hash/scalars, record
  brands, variants); the COMPILER treats each instance body as an
  ordinary defun, so eligible instances go native through the one-door
  pipeline. When every instance agrees on one ground result type, even a
  gradual call site derives it: `(defun n-items (x) (length x))` checks
  as `(forall (a) (-> (a) int64))`.
- `defprotocol` captures any prior binding as the fallback instance, so
  protocolizing a builtin is seamless. **`length` is the shipped pilot**:
  lists/strings/arrays/hash tables out of the box, and your own types
  join with one `definstance`.
- Instance implementations live under reader-unnameable hidden names —
  they cannot be shadowed or called around the dispatcher from source.

## The census, batches 2–3: one name, and the type table

- **`delete-key`/`delete-key-bang` removed; `remhash` is the one hash
  removal name** (collection first, kernel-direct).
- **`length` covers every sized collection**: lists, strings, arrays, and
  now hash tables.
- **The type table** (`lib/28-types.lisp`): verified declared schemes for
  ~45 builtins and stdlib functions — predicates
  `(forall (a) (-> (a) bool))`, integer-only predicates strict both ways,
  list functions (`member`/`filter`/`mapc`/`every`/`exists`/`notany`),
  strings and conversions (`string-upcase`, `princ-to-string : a →
  string`, `intern`, `implode`...), math with known results (`sqrt → 
  float64`, `floor → int64`). Two honesty rules exclude entries: NIL-ON-
  MISS functions never claim a result type (`nth`, `assoc`,
  `string->number` stay gradual — a declared "hit" type would let checked
  code consume a legal ()), and variadic/multi-arity functions can't carry
  fixed-arity schemes (they get kernel checker rules instead). Net effect:
  string/list/math pipelines derive full schemes with zero annotations,
  and misuse errors at the call site.

## The census, batch 1: variadicity (breaking)

The full special-form/builtin/stdlib census lives in docs/audit-0-3.md;
this batch fixes the variadicity findings.

- `append` is a variadic kernel builtin — `(append)`, `(append xs)`,
  `(append a b c ...)`, dotted final tail preserved — replacing the 2-ary
  stdlib recursion (it is also faster and checker-known now).
- `gcd`/`lcm` are variadic folds with the CL identities (`(gcd)` = 0,
  `(lcm)` = 1).
- **`logor` is renamed `logior`** — the name every Lisp reader (and
  model) expects; `logand`/`logxor` were already variadic and now the
  trio is uniform.
- `mapcar` takes N lists Common-Lisp style, zipping and stopping at the
  shortest.
- Checker-native rules for the variadic family: `append` (all `(list a)`
  → `(list a)`; dotted-tail append stays dynamic-only), `concat`
  (strings → string), `min`/`max` (numeric chain), `logand`/`logior`/
  `logxor`/`gcd`/`lcm` (int64). Side effect of the `concat` rule: the NPC
  example's greet methods left the dynamic frontier — their row schemes
  now derive fully.

## HM generics — parametric records and variants

```lisp
(defrecord (duo a b) (first a) (second b))
(defvariant (option a) (some (value a)) (none))
(defrecord (node a) (val a) (next (option (node a))))
```

- Records and variants take TYPE PARAMETERS, as proper HM type
  application: `make-duo : (forall (a b) (-> (a b) (duo a b)))`,
  instantiated freshly at every use — `(duo-first (make-duo 1 "s"))` is
  `int64`, `(unwrap-or (some "s") 0)` is a static error, `(none)`
  instantiates freely like nil. Nominal by name with pairwise argument
  unification; constructor applications absorb into their variant's
  application; SIBLING constructors of one variant unify (an `if`
  building `(some x)` / `(none)` types cleanly); parametric record
  applications subsume into rows with instantiated field types.
- **Recursion composes**: `(node a)` referencing `(option (node a))`
  gives `node-next : (forall (a) (-> ((node a)) (option (node a))))`.
- **Option and Result are parametric now** with precise helper schemes
  (`unwrap-or : (forall (a) (-> ((option a) a) a))`, monadic
  `option-then`/`result-then`, `result : (result a e)`).
- A BARE generic name in a type is sugar for the all-`any` application
  (`option` ≡ `(option any)`) — the gradual reading, and what
  pre-parametric code already meant.
- Erased at runtime: every value is the same branded StructObj; generics
  never compile (checker-only), monomorphic records keep their tiers.
- Built-in type-constructor names (`pair`, `list`, `array`, `record`,
  scalars) are REJECTED as record/variant names — they'd silently shadow
  the built-in meaning in type surfaces.

## Sum types

```lisp
(defvariant shape
  (circle (r int64))
  (rect   (w int64) (h int64)))
```

- **`defvariant`**: a closed set of branded record constructors (bare
  constructor names — `(circle 3)`) plus a checker-level union type. A
  `CIRCLE` unifies where a `SHAPE` is demanded; a constructor of another
  variant is rejected by name ("HEADS is not a constructor of variant
  SHAPE").
- **`variant-case` is exhaustive**: missing a constructor without an
  `else` clause errors, naming the missing brands.
- **`match` destructures records/constructors with `#S` patterns**:
  `(match v (#S(CIRCLE ?r) ...) ...)`, nesting and all.
- **Option and Result** are ordinary variants in the stdlib
  (`some`/`none`, `ok`/`err`) with `unwrap`/`unwrap-or`/`option-map`/
  `option-then`/`result-or`/`result-map`/`result-then`/`option-of`, and
  `try-call` bridging the condition system into Result.
- Breaking: the `some` list quantifier in `lib/13` is renamed **`exists`**
  (`(exists #'evenp xs)`); `some` is Option's constructor now.
- `record-new` accepts zero field values (nullary constructors like
  `(none)`).

## Recursive records

- Self- and mutually-referential `defrecord` field types are NOMINAL now,
  not a silent `any`: `(defrecord node (val int64) (next node))` gives
  `node-next : (-> (NODE) NODE)`. Struct unification is by brand name;
  struct-into-row expansion re-resolves the definition through the
  registry; forward references get provisional definitions (a misspelled
  field type surfaces as a phantom brand at first unification instead of
  degrading silently). The blessed terminator idiom is Option:
  `(next option)` with `(none)`.

## Checker and rows

- Row types (Rémy-style, with a gradual `Any` frontier) ported into the
  checker; typed structs subsume into record rows; `declare-type!` declared
  schemes consulted at call sites; `see-type` reports
  TYPED/CHECKED/DECLARED/TYPE-ERROR/DYNAMIC verdicts as data.
- **Derived schemes at call sites**: the checker checks unknown lambda
  callees on demand (memoized, recursion-safe), so row types flow through
  helper functions with zero annotations.
- **One door**: plain `defun` quietly attempts typed compilation; opt out
  with `(declare (no-compile))` or `declaim`. `defun-typed`/`defun*` remain
  for explicit signatures/inference.

## Stack traces

- Runtime errors carry a **backtrace of named frames**: the toplevel prints
  `Error: boom` followed by `in: INNER ← MIDDLE ← OUTER` (innermost first),
  and handlers read the frames of the error they caught via
  `(last-backtrace)`. Tail calls collapse into one frame (Scheme-style TCO
  traces — a 100k-deep tail loop is a single entry). Recording is
  pay-mostly-on-error: overhead on hot benchmarks is within noise. Direct
  toplevel errors format exactly as before. Host API:
  `lamedh::format_error_with_backtrace`.

## Dynamic-extent guard fences (breaking)

- `with-fuel` and `with-capabilities` are KERNEL SPECIAL FORMS now, with a
  thread-local capability mask and RAII save/restore. Attenuation follows
  the CALL, not the fence's lexical body: **helpers called from inside a
  fence are fenced**, eval'd code is fenced, and kernel capability checks
  consult the mask on every gated operation. There is no Lisp-callable way
  to widen either state (`kernel-fuel-set!` is narrow-only inside a
  fence; no capability-mask setter exists).
- Escaped closures follow the same law in reverse: a closure created
  under a fence but called outside runs with the caller's authority —
  the semantics `spawn` always had, now uniform.
- Under an armed fuel budget, one-door native membranes take their
  interpreted fallback (compiled internal loops never returned to the
  metered trampoline — the fuel escape is closed); `jit-optimize` returns
  `COMPILE-DISABLED-BY-GUARD` and `defun-typed` errors while armed.
- The tick-instrumentation walker, lexical seal shadows, and eval
  re-sealing hatches are deleted from `lib/22` (~150 lines); the
  gated-builtin table remains for static `capabilities-needed` manifests.
- New read-only introspection: `(capability-mask-allows-p 'CAP)` — how
  custom (module-provided) capabilities attenuate through the same mask.

## Checker honesty

- Arithmetic and comparisons reject KNOWN non-numeric operands statically
  (`(+ "a" "b")` used to check as `string`); char arithmetic and char
  comparisons stay legal (evaluator parity), variables and `any` stay
  gradual — no scheme changes. Char literals now check as `char`.

## Modules

```lisp
(defmodule geometry (:export area) (:provides FAST-MATH))
(with-module geometry
  (defun helper (x) (* x 3))
  (defun area (r) (helper (* r r))))
(geometry:area 2)   ; => 12
(import geometry)   ; binds AREA
```

- A module is a NAMING DISCIPLINE plus metadata over the flat global
  namespace: `with-module` stores definitions as `MODULE:SYMBOL` (the
  reader now accepts `:` as a non-initial symbol constituent) and
  qualifies module-local references; `import` binds a module's exports
  globally (snapshot semantics); `module-of`/`module-functions`/
  `module-exports`/`module-requires`/`module-provides` introspect.
- **Modules can provide capabilities** — conservatively: a `(:provides
  CAP)` clause registers a NEW capability name into the attenuable
  vocabulary. It is held by registration at the outermost level, gates
  only explicit `(require-capability 'CAP)` checks, attenuates through
  `with-capabilities`/`sandboxed`/`spawn` like a built-in, and can never
  grant kernel abilities (READ-FS and friends stay host-granted). The
  fence now shadows `require-capability` so the gate attenuates with it.
- `(:requires CAP...)` records a module's needs for introspection and
  manifests.

## Regularity (breaking, deliberately)

One convention where there were several; the breaks are the point.

- **Hash operations are COLLECTION FIRST, one order**: `(gethash table
  key)`, `(remhash table key)` — matching `sethash`/`fetch`/`store`/
  `getp`. The either-order type-guessing (#246) is removed.
- **Comparisons are variadic monotone chains** like `+`/`*`: `(< a b c)`,
  `(= x y z)`, `(<= ...)`, `(>= ...)`.
- **`defun` supports `&optional` and `&key`** (with defaults; later
  defaults see earlier parameters; composes with `&rest`). Expanded at the
  defun layer to a variadic lambda + `LET*` prologue, so such functions
  stay on the dynamic tier. Bare `lambda`/`defmacro` still take only
  `&rest`.
- **`(set sym val)`**: the value-level global setter (both arguments
  evaluated) — the computed-symbol twin of the quoting `cset` macro.
- **H-suffix hex literals must start with a decimal digit** (`0FFh`, not
  `FFh`) — the assembly convention — so `ch`, `each`, `deadh` are ordinary
  symbols again.
- **The LABEL variable-read hack is gone**: a list VALUE headed by the
  symbol `label` no longer auto-evaluates when read from a variable (it
  made `(list 'label ...)` data explode and reserved `label` as a field/
  parameter name everywhere). The `label` special form in operator
  position is unchanged.
- **`-s` is repeatable** on the CLI; each string evaluates in order in one
  shared environment.

## explain-compile

- `(explain-compile 'f)` reports the execution tier as data —
  `((TIER . COMPILED) (SIGNATURE ...))`, or `CHECKED` with the SCHEME and
  the CONCRETE blocker keeping it off the native tier (ambiguous operand
  types, non-storable list/record schemes, a `(declare (no-compile))`
  pin), or `DYNAMIC`/`TYPE-ERROR`. Side-effect-free (a dry-run twin of the
  codegen path — explaining never installs anything).

## Instrumentation: trace / time / step-count — and ONE fuel ruler

- `(trace 'f)` / `(untrace 'f)`: real call tracing (args in, value out,
  indented by depth) — replacing the Lisp 1.5 flag-only stubs. Natively
  compiled internals count as one call.
- `(time form)` prints wall milliseconds + kernel steps and returns the
  value; `(step-count form)` returns `(steps . value)`.
- **Breaking — one ruler**: `with-fuel N` is now denominated in KERNEL
  STEPS (one trampoline iteration each), the exact unit `step-count`
  measures: `(car (step-count form))` sizes the budget, tight to a handful
  of steps. The old unit (function entries, ×256 kernel backstop) is gone,
  along with the tick-instrumentation walker — the kernel counter is the
  single meter (the no-compile rewrites remain: in-fence definitions stay
  interpreted so native loops can't escape metering). `fuel-remaining`
  reads the kernel counter. Nested fences clamp to and spend from the
  enclosing remainder; fence setup charges the enclosing budget.
- `spawn`'s `:fuel` was already kernel steps; it now agrees with
  `with-fuel` instead of being 256× finer.
- New builtin: `(monotonic-micros)`.
- Soundness fix (found by TRACE's wrapper): a `&rest` closure created
  under an intervening `LET` read the let's slots instead of enclosing
  variables — `&rest` call frames now contribute an Opaque scope level so
  outer `LocalGet` depths count them.

## Guards, fuel, and processes

- Composable guard fences, pure Lisp: `with-fuel`, `with-capabilities`,
  `sandboxed`; guarded code is introspective; static capability manifests
  (`capabilities-needed`) computed from the call graph; a kernel
  step-budget backstop makes fuel exhaustion un-catchable-by-accident.
- `spawn` / `spawn*` / `await`: share-nothing interpreter threads whose
  capabilities are the requested set intersected with the caller's
  effective set — attenuation all the way down (#140). Channels and
  `clone-interpreter` behind the `concurrency` feature.

## Conditions

- Restarts: `restart-case`, `invoke-restart`, `find-restart`,
  `compute-restarts`, `handler-bind`, plus `use-value`/`store-value`/
  `retry`/`abort-to-restart`/`with-retry-restart`. (Documented deviation:
  handler-bind handlers run post-unwind.)

## Patterns and the rulebook

- Structural pattern language: `pat-match` (`?x`, `??segments`, guards),
  `match`, `destructuring-bind`, `sgrep`/`sgrep-source`/`sgrep-file`
  (positioned hits via `read-all-positioned`), bottom-up `rewrite`.
- The rulebook optimizer: `defrule`/`list-rules`/`apply-rules` — optimizer
  passes as pattern data feeding `optimize-form`.
- Go-style interfaces: `definterface`, `implements?`/`implements!` verify
  method sets against checker verdicts with a row-aware unifier.

## Performance

- Slot frames with routing tables: sound compile-time lexical addressing
  for lambda params and LET binders (#200 M3); unified compile/tree-walker
  trampolines; typed-JIT tail calls (self, mutual, and general); lambda
  bodies pre-compiled at definition time; per-call allocation cuts
  (SmallVec operands, symbol-id frames, precomputed special-form dispatch,
  cached symbol flags, lazy defun analysis hooks); shallow binding for
  dynamic variables; optional `arc-val` atomic refcounting feature;
  COLLAPSE-FRAMES and purity-checker optimizer passes over a DEFUN call
  graph.

## Correctness and parity (the #210 audit and friends)

- Typed tiers now match the evaluator exactly on: Euclidean `MOD`,
  `OVERFLOW`/div-by-zero flag propagation through the membrane (including
  `MIN%-1` and flag-before-error ordering), `FETCH`/`STORE` out-of-bounds
  errors, `CODE-CHAR`/`CHAR-CODE`, variadic `AND`/`OR`, strict binary
  `/`/`MOD` arity, mutated array parameters written back.
- Soundness: gensym symbols bind by their own id in lambda params and
  `SETQ`; dynamic bindings preserved across tail calls; cross-namespace
  symbol-id remapping in local frames; checked `gcd`/`lcm`; reachable JIT
  panics converted to Lisp errors; reader recursion bounded;
  `RENAME-FILE` requires `READ-FS` in addition to `CREATE-FS`.

## Reader, CLI, and docs

- Reader: 1-based positions in parse errors, nesting block comments
  `#| |#`, CL-style radix literals (`#x`/`#b`/`#o`), shebang support.
- REPL: persistent history (saved on `(exit)` too) and symbol tab
  completion.
- Self-evaluating keyword symbols; runtime error messages include the
  offending value; `cargo doc` warning-free; docs refreshed to match
  behavior; classic OO patterns example on row types (`examples/`).

# v0.2.0

efficiency.

The typed JIT release: HM-lite type inference (#135), the typed membrane
with a native Cranelift backend (#124), `defun-typed`/`defstruct-typed`,
typed regions, and the `jit` feature on by default.
