# 7. Sandboxing, Guards, and Concurrency

Lamedh runs untrusted or semi-trusted Lisp code as a first-class use case:
agent-generated programs, user scripts, plugin logic. Chapter 7 covers the
three mechanisms that make that safe:

- **Capabilities** — permission bits that gate filesystem, shell, and
  stdin access. On by default in the CLI; off by default in the library
  API (the host grants them explicitly).
- **Guard fences** — kernel special forms giving dynamic-extent
  attenuation of capabilities (`with-capabilities`) and execution budget
  (`with-fuel`), composable and monotone (they can only narrow, never
  widen, and narrowing follows the call, not the lexical body).
- **Concurrency** — share-nothing interpreter threads (`spawn`) and
  channels, so parallel work can't corrupt shared state because there is
  no shared state.

Every example below was run against the `lamedh` binary; the `; =>` comment
shows the actual output. Examples that need a host capability show the full
command line, including the `--capability` flags.

## 7.1 The Sandbox Model

The CLI enables all capabilities by default, so `lamedh` out of the box
can read/write files, run shell commands, and do everything else.  Pass
`--sandbox` to start with nothing granted, then add back individual
capabilities with `--capability`.

When embedding the library, a fresh `Environment` has all capabilities
off; the host grants them with `env.enable_feature(...)`.

There are twelve capabilities:

| Capability  | Gates |
|-------------|-------|
| `READ-FS`   | Read-only filesystem operations: `load-file`, `read-file`, `read-file-byte`, `read-file-section`, `file-exists-p`, `directory-p`, `file-p`, `file-readable-p`, `file-writable-p`, `file-executable-p`, `file-size`, `directory-files`, `file-newer-p` |
| `CREATE-FS` | Filesystem mutation: `write-file`, `chmod`, `create-directory`, `delete-file` |
| `TEMP-FS`   | Temporary file/directory creation: `make-temp-file`, `make-temp-directory` |
| `SHELL`     | The `shell` builtin and the `lib/07-shell.lisp` helper layer |
| `IO`        | Stdin-consuming reads: `read` |
| `NET-DNS`   | Explicit hostname resolution: `net:resolve` (Chapter 13) |
| `NET-CONNECT` | Outbound TCP/UDP connections: `tcp:connect`, `udp:connect!`, `udp:send-to` (Chapter 13) |
| `NET-LISTEN` | Binding/listening for inbound traffic: `tcp:listen`, `udp:bind` (Chapter 13) |
| `OS-ENV`    | Reading process identity/environment (Chapter 14) |
| `OS-ENV-WRITE` | Mutating process identity/environment (Chapter 14) |
| `OS-PROCESS` | Spawning and managing child processes (Chapter 14) |
| `OS-SIGNAL` | Signaling a PID not held as an owned child handle (Chapter 14) |

`rename-file` needs *both* `READ-FS` and `CREATE-FS` — renaming observes
whether the source path exists (via its error behavior), so it needs read
authority too, not just write authority.

The `PORTS` module's file-port constructors (Chapter 11) are gated by the
same two capabilities — `ports:open-input` needs `READ-FS`,
`ports:open-output`/`ports:open-append` need `CREATE-FS`, `ports:stdin`
needs `IO` — checked the same way, so everything below about fences and
attenuation applies to opening a port exactly as it applies to
`read-file`/`write-file`. The three `NET-*` capabilities work the same
way too — see Chapter 13 for the full networking story, including a
Rust-only host policy hook that scopes a granted networking capability to
specific hosts/ports.

With all defaults (capabilities on), gated operations just work:

```console
$ target/debug/lamedh -s '(read-file "/etc/hostname")'
; => "elrond\n"

$ target/debug/lamedh -s '(shell "echo hi")'
; => (0 "hi\n" "")
```

`(shell cmd)` returns a three-element list: `(exit-code stdout stderr)`.

In sandbox mode, gated operations are denied until explicitly granted:

```console
$ target/debug/lamedh --sandbox -s '(read-file "/etc/hostname")'
Error: READ-FS capability is not enabled (grant it via --capability READ-FS or the host API)

$ target/debug/lamedh --sandbox --capability READ-FS -s '(read-file "/etc/hostname")'
; => "elrond\n"
```

`--capability` is repeatable, so a sandboxed script that both reads and
writes needs both flags:

```console
$ target/debug/lamedh --sandbox --capability CREATE-FS --capability READ-FS \
    -s '(progn (write-file "/tmp/lamedh-demo.txt" "hi") (read-file "/tmp/lamedh-demo.txt"))'
; => "hi"
```

More sandbox-mode examples:

```console
$ target/debug/lamedh --sandbox -s '(make-temp-file "prefix")'
Error: TEMP-FS capability is not enabled (grant it via --capability TEMP-FS or the host API)

$ target/debug/lamedh --sandbox --capability TEMP-FS -s '(make-temp-file "prefix")'
; => "/tmp/prefix-1551459-0"

$ target/debug/lamedh --sandbox -s '(read)'
Error: IO capability is not enabled (grant it via --capability IO or the host API)
```

Two properties matter for the threat model: Lisp code cannot self-escalate
(there is no `enable-feature` builtin exposed to Lisp — only the host,
via `env.enable_feature(...)` or `--capability`, grants), and denial is a
catchable Lisp condition, not a panic, so a script can probe for authority
with `handler-case` and degrade gracefully.

Embedding Rust code grants capabilities the same way, on an
`Environment`:

```rust
let env = Environment::with_stdlib();
env.enable_feature("READ-FS");
env.enable_feature("SHELL");
```

## 7.2 The Shell Layer

`lib/07-shell.lisp` is the `shell` module: it wraps the raw `shell` builtin
(which just returns the `(exit-code stdout stderr)` triple) with convenience
accessors and an error-checked runner, all still gated by `SHELL`. Its
helpers are called qualified (`shell:sh`, `shell:shell-stdout`) or bound
flat with `(import shell)`.

`shell:shell-exit-code`, `shell:shell-stdout`, and `shell:shell-stderr`
pull a field out of a raw result:

```console
$ target/debug/lamedh \
    -s '(let ((r (shell "echo x"))) (list (shell:shell-exit-code r) (shell:shell-stdout r) (shell:shell-ok-p r)))'
; => (0 "x\n" T)
```

`shell:sh` is the one you reach for day to day: it runs a command and
returns just its stdout, signaling a Lisp error if the exit code is
non-zero.

```console
$ target/debug/lamedh -s '(shell:sh "echo hello-from-sh")'
; => "hello-from-sh\n"

$ target/debug/lamedh -s '(shell:sh "exit 3")'
Error: shell command failed: exit 3
```

## 7.3 Guard Fences

Host-granted capabilities are coarse: once the process has `READ-FS`,
every piece of Lisp code running in that interpreter has it too. Guard
fences — `with-fuel` and `with-capabilities`, backed by `lib/22-guard.lisp`
— let *Lisp code* narrow its own authority and execution budget for a
dynamic extent, useful when you're about to run code you didn't write (an
agent's generated plan, a plugin, a rule body) and want to bound what it
can do without spinning up a whole new process.

As of 0.3 (#320) `with-fuel` and `with-capabilities` are **kernel special
forms**, not Lisp-layer machinery: each arms a thread-local counter or mask
in Rust, with RAII save/restore around the fence's own evaluation. Every
capability check and every evaluator step consults that state directly, so
attenuation follows the **call**, not the fence's lexical body. Concretely:
a helper function *defined outside* a fence and merely *called* from inside
it is still fenced; code reached through `eval` is still fenced. There is
no lexical loophole — only the dynamic extent of the call matters.

Two fences, one law: **both are monotone attenuators.** `with-fuel`
clamps its budget to whatever budget is already in force; `with-capabilities`
intersects its requested set with whatever is already effective. Nesting
order never matters, and a fence can never hand back authority an outer
fence already stripped away.

### `with-capabilities`

`(with-capabilities '(CAP...) form...)` evaluates `form...` with the
effective capability set narrowed to the intersection of the listed caps
and whatever was already effective. `(capabilities-effective)` reports the
live set from inside (or outside) a fence:

```console
$ target/debug/lamedh -s '(capabilities-effective)'
; => (CREATE-FS IO NET-CONNECT NET-DNS NET-LISTEN OS-ENV OS-ENV-WRITE OS-PROCESS OS-SIGNAL READ-FS SHELL TEMP-FS)

$ target/debug/lamedh --sandbox -s '(capabilities-effective)'
; => ()

$ target/debug/lamedh --sandbox --capability READ-FS --capability SHELL -s '(capabilities-effective)'
; => (READ-FS SHELL)
```

Narrowing in action — the CLI grants all capabilities by default, the
fence asks for only `READ-FS`:

```console
$ target/debug/lamedh \
    -s "(with-capabilities '(READ-FS) (capabilities-effective))"
; => (READ-FS)
```

A gated operation outside the fence's set is denied, with a kernel-level
error naming the capability that was attenuated away:

```console
$ target/debug/lamedh \
    -s "(with-capabilities '(READ-FS) (write-file \"/tmp/x\" \"y\"))"
Error: capability denied: CREATE-FS (attenuated by an enclosing fence)
```

That's a different error than the "capability is not enabled" message from
§7.1 — this one fires specifically when the *host* granted the capability
but a fence narrowed it away for the current dynamic extent; the host-level
message fires when the capability was never granted at all.

The attenuation-only law holds even when a fence asks for more than the
host ever granted — you cannot request your way to authority nobody gave
you, and a narrower fence nested inside a wider one cannot be undone by a
later, wider `with-capabilities` inside it:

```console
$ target/debug/lamedh --sandbox -s "(with-capabilities '(SHELL) (capabilities-effective))"
; => ()
```

### Dynamic extent, not lexical scope

Because the mask is thread-local kernel state rather than a rewrite of the
fence's body, a helper function defined *outside* a fence and called from
*inside* it is still fenced — the mask doesn't care where a function was
defined, only where it's executing:

```console
$ target/debug/lamedh \
    -s "(progn (defun outer-read (p) (read-file p))
               (with-capabilities '() (handler-case (outer-read \"/etc/hostname\") (error (er) 'denied))))"
; => DENIED
```

`outer-read` never mentions the fence — it's an ordinary function that
happens to get called while one is armed, and that's enough. `(read-file
...)` is denied the same as if it had been written directly inside the
`with-capabilities` body.

`capabilities-effective`, `require-capability`, and `feature-enabled-p` all
consult the same live mask, so any of them gives a consistent answer from
inside or outside a fence:

```console
$ target/debug/lamedh -s '(feature-enabled-p "READ-FS")'
; => T

$ target/debug/lamedh -s "(with-capabilities '() (feature-enabled-p \"READ-FS\"))"
; => ()
```

Custom capabilities — names a module registers via `(:provides CAP)`,
covered in Chapter 10 — join this same vocabulary and attenuate through
`with-capabilities`/`sandboxed`/`spawn` exactly like a built-in; they are
gated only by explicit `require-capability` checks in Lisp code and never
grant kernel abilities like `READ-FS`.

### Escaped closures run with the caller's authority

The dynamic-extent law cuts both ways. A closure *created* under a fence
but *called* after the fence has already exited runs with whatever
authority is ambient at the call site — not the authority in force when it
was made. Defining a lambda doesn't evaluate its body, so a lambda built
inside `(with-capabilities '() ...)` and returned carries no memory of that
fence once `with-capabilities` has returned:

```console
$ target/debug/lamedh \
    -s "(let ((f (with-capabilities '() (lambda () (read-file \"/etc/hostname\")))))
          (funcall f))"
; => "elrond\n"
```

The closure's body — a `read-file` call — would have been denied had it
run *inside* the fence; called afterward, outside any fence, it sees the
host's full `READ-FS` grant. Ambient authority belongs to the execution,
not the definition site — the same law `spawn` applies at its thread
boundary (§7.4): a spawned child's authority is whatever the *call to
`spawn`* is attenuated to, not whatever the closure that built its body
form once had.

### `with-fuel`

`(with-fuel n form...)` evaluates `form...` under a budget of `n` **kernel
steps** — the same step-count unit `with-fuel` was already introduced in
Chapter 6, now charged directly by the kernel trampoline rather than by a
Lisp-level walker: once per `eval`/`exec` entry and once per tail-call step,
in both the tree-walking and compiled-code paths. A builtin that handles
data also costs by its size: a list cell, an array element or 32 bytes of text
is 1 unit, a system call is 100, and a new interpreter is 100,000. Code costs
its own size once, when it is given to `eval` or a macro produces it
([Fuel](../fuel.md) has the list). Steps are much finer
grained than counting only function entries and loop back-edges, so a
budget that "feels small" burns through faster than intuition from other
step-counted systems suggests — realistic budgets read in the hundreds to
thousands, not tens, for anything beyond "fail almost immediately."
Exhaustion signals a catchable "fuel exhausted" error, with a backtrace
frame naming where it ran out, instead of hanging the interpreter on a
runaway loop:

```console
$ target/debug/lamedh -s "(with-fuel 200 (defun spin (n) (if (< n 1) 'done (spin (- n 1)))) (spin 1000000))"
Error: fuel exhausted (kernel step budget)
  in: SPIN
```

Work that fits the budget completes normally and returns the same result
as unfenced code:

```console
$ target/debug/lamedh -s "(with-fuel 100000 (mapcar (lambda (v) (* v v)) (list 1 2 3 4)))"
; => (1 4 9 16)
```

`(fuel-remaining)` reports the live budget from inside a fence, and `nil`
outside any fence. Note it isn't exactly `n` right after entry: arming the
fence and evaluating the call to `fuel-remaining` itself are kernel steps,
charged against the very budget being armed:

```console
$ target/debug/lamedh -s "(fuel-remaining)"
; => ()

$ target/debug/lamedh -s "(with-fuel 1000 (fuel-remaining))"
; => 996
```

Nested budgets are limited by, and **spend from**, the enclosing remainder.
A nested fence gets at most what is left less 1/64 of it, so that its caller
can still handle the failure. The inner fence's own setup is a charge against
the outer budget:

```console
$ target/debug/lamedh -s "(with-fuel 1000 (with-fuel 5000 (fuel-remaining)))"
; => 979
```

(The inner `with-fuel` form and its budget cost 2, which leaves 998. The caller
keeps 998 / 64 = 15, the inner fence gets 983, and `fuel-remaining` spends 4.)

An exhausted fence has spent all it was given. Its `unwind-protect` cleanup
forms then run on at most 256 more units, which the enclosing fence pays, and
never more than half of what that fence has left. The rules are in
[Fuel](../fuel.md), F5 and F6.

**No widening from Lisp.** `kernel-fuel-set!` lets code arm or disarm the
budget directly, but under a budget that something else set (a fence, a parent
or the host's `--fuel`) it is narrow-only: lowering the remaining count is
allowed, raising it or disarming it is refused. There is no Lisp-callable capability-mask setter at all (§7.3's
mask only ever moves through `with-capabilities` itself):

```console
$ target/debug/lamedh -s "(with-fuel 100 (kernel-fuel-set! 10))"
; => 97

$ target/debug/lamedh -s "(with-fuel 100 (kernel-fuel-set! 500))"
Error: kernel-fuel-set!: cannot widen or disarm inside a fuel fence

$ target/debug/lamedh -s "(with-fuel 100 (kernel-fuel-set! nil))"
Error: kernel-fuel-set!: cannot widen or disarm inside a fuel fence
```

(`kernel-fuel-set!` returns the *previous* remaining count, which is why
narrowing to 10 above reports 97 — the count already spent entering the
fence and evaluating the call.)

**Compiled code.** A compiled function has no step counter, so under a
budget it runs the Lisp source it was compiled from, and costs what that
source costs. This holds for a plain `defun` that compiled, for `defun*` and
for `defun-typed`. The result is the same; only the speed differs. Nothing is
compiled while a budget is armed:

- `defun-typed` and `defun*` check the types, which costs the size of the
  form, and define the function. It is compiled at its first call after the
  fence.
- `jit-optimize` declines and returns the symbol `COMPILE-DISABLED-BY-GUARD`.
  A plain `defun` in a fence therefore stays a plain function.
- A typed function that sets a record field (a `defstruct-typed` setter)
  signals an error, because that has no price.

```console
$ target/debug/lamedh -s "(with-fuel 1000 (defun-typed (sq int64) ((x int64)) (* x x)) (sq 5))"
; => 25

$ target/debug/lamedh -s "(progn (defun nspin (n acc) (if (< n 1) acc (nspin (- n 1) (+ acc 1))))
      (nspin 10 0)
      (with-fuel 50 (handler-case (nspin 1000000 0) (error (er) 'exhausted))))"
; => EXHAUSTED
```

The threat model here is accidental runaway code (an agent's generated
loop, an off-by-one), not a determined adversary studying the fence
mechanism.

### Composing fences

`with-fuel` and `with-capabilities` nest in either order with identical
results:

```console
$ target/debug/lamedh \
    -s "(with-fuel 1000 (with-capabilities '() (handler-case (read-file \"/etc/hostname\") (error (er) 'denied))))"
; => DENIED
```

`sandboxed` combines both in one call: `(sandboxed (:fuel n :capabilities
(cap...)) form...)`, either key optional.

```console
$ target/debug/lamedh \
    -s "(sandboxed (:fuel 1000 :capabilities (READ-FS)) (list (fuel-remaining) (capabilities-effective)))"
; => (994 (READ-FS))

$ target/debug/lamedh -s "(handler-case (sandboxed (:fuel 200 :capabilities ()) (while t nil)) (error (er) 'caught))"
; => CAUGHT
```

### A fence shares globals; `spawn` does not

A fence limits what the code inside it can do *while it runs*. It does not
separate that code from the rest of the world: fenced code can rebind any
global function, and the new definition runs later with the authority of
whoever calls it. Here the fence denies `SHELL`, but the function it replaced
is called outside the fence, where nothing masks `SHELL`:

```lisp
(defun greet (who) (list 'hello who))
(with-capabilities '()
  (defun greet (who) (list 'may-use-shell? (capability-mask-allows-p 'shell))))
(greet 'ada)            ; => (MAY-USE-SHELL? T)
```

(A Core function takes `without-variable-lock`, which fenced code may use too;
see below.)

A fence itself locks one name. Inside a `with-fuel` or `with-capabilities` fence, every
form that would rebind `require-capability` signals an error, so the check that
module code places in front of its own operations stays the kernel's:

```lisp
(handler-case
    (with-capabilities '()
      (defun require-capability (c) t))
  (error (e) (error-message e)))
; => "DEF: cannot rebind REQUIRE-CAPABILITY inside a with-fuel or with-capabilities fence"
```

The lock covers the check, not the functions around it. Fenced code can still
replace the function that calls `require-capability`, and it can register a
custom capability, as any code can. The lock is part of the Rust host; other
hosts define `require-capability` in Lisp and do not lock it.

### Core functions are locked

Library code finds the functions it calls by their global names, so a program
that redefines one of them changes the library too. While the dynamic variable
`*variable-lock*` is not `()`, which is how a program starts, redefining a Core
function is an error:

```lisp
(handler-case (defun filter (lst pred) 'mine)
  (error (e) (error-message e)))
; => "DEF: FILTER is a Core function and *variable-lock* is on; to redefine it, use (without-variable-lock ...)"
```

The Core functions are the builtins, the special forms and the functions that
the Prelude, `condensation`, `modules`, `variants` and `types` define. Only
their global definitions are locked. A parameter or a `let` may use any name,
and `definstance` still adds cases to a protocol such as `filter`, though it may
not replace a case that the library defines. `defun*` and the typed definition
forms are refused inside a `let` too, because they also define the name for
compiled callers everywhere.

```lisp
(let ((filter 3) (count 4)) (+ filter count))   ; => 7
```

To redefine one on purpose, put the definitions in `without-variable-lock`:

```lisp
(without-variable-lock
  (defun second (xs) (list 'mine (car (cdr xs)))))
(second '(1 2 3))        ; => (MINE 2)
```

Binding the variable with `let` around a `defun` does not do this, because a
definition inside a `let` is local to it. `(setq *variable-lock* ())` turns the
lock off for the rest of the program. Any code can do either, so the lock
guards against accidents and is not a security boundary. Each `spawn`ed world
starts with its own lock on. Only the Rust host enforces the lock.

So use a fence to limit code you trust not to attack you, such as your own
helpers or a program with a possible infinite loop. **Run untrusted code with
`spawn`** (§7.4): the child is a separate world with its own globals, so nothing
it defines can run in yours, and only the data it returns comes back. Treat that
data as untrusted too: do not `eval` it.

### Static capability manifests

Rather than guessing what capabilities a function might need at runtime,
`capabilities-needed` walks the call graph (`lib/19-call-graph.lisp`)
transitively and reports the union of every gated builtin's requirement
reachable from a given function — before you ever call it:

```console
$ target/debug/lamedh -s "(progn (defun fetch (p) (read-file p)) (capabilities-needed 'fetch))"
; => (READ-FS)

$ target/debug/lamedh -s "(progn (defun pure (x) (* x x)) (capabilities-needed 'pure))"
; => ()
```

`capabilities-needed-form` does the same analysis on a raw, not-yet-bound
form:

```console
$ target/debug/lamedh -s "(capabilities-needed-form '(write-file \"x\" (shell:sh \"date\")))"
; => (SHELL CREATE-FS)
```

This is a static, conservative approximation in both directions — dynamic
calls (`funcall`/`apply` of a computed function value, `eval` of data) are
invisible to the call graph, and reachability doesn't mean the gated call
executes on every path. It's meant to drive a *minimal* fence: infer the
manifest, then grant exactly that:

```console
$ target/debug/lamedh \
    -s "(progn (defun probe (p) (file-exists-p p))
               (with-capabilities (capabilities-needed 'probe)
                 (list (probe \"/etc/hostname\")
                       (handler-case (write-file \"/tmp/x\" \"y\") (error (er) 'denied)))))"
; => (T DENIED)
```

`probe` only needed `READ-FS` to run `file-exists-p`, so the fence built
from its manifest grants that and nothing else — a `write-file` inside the
same fence is denied even though the host process holds `CREATE-FS`.

### `exit` inside a fence

`(exit n)` ends the whole process, so code inside a `with-fuel` or
`with-capabilities` fence cannot call it. It signals an ordinary error, and the
program around the fence carries on:

```console
$ lamedh -s "(handler-case (with-fuel 100 (exit 7)) (error (e) (error-message e)))"
; => "exit: not allowed inside a with-fuel or with-capabilities fence"
```

This also covers the MCP server, which runs each request inside a fuel fence,
and a spawned child whose parent is fenced or that was given `:fuel`. Outside
every fence `exit` works as before, under `--sandbox` and `--fuel` too.

## 7.4 Concurrency: `spawn` and Share-Nothing Threads

`spawn` runs Lisp code on a fresh, independent interpreter thread — its
own 512 MiB stack, its own environment loaded from scratch with the
standard library, nothing shared with the parent. The child's authority is
the requested capability set intersected with the parent's *effective*
set (the same monotone attenuation law as `with-capabilities`), optionally
bounded by a fuel budget wired to the kernel step backstop. The body
crosses the thread boundary as serialized source text — code is data — and
the result comes back the same way. Nothing is shared, so there is nothing
to race.

```console
$ target/debug/lamedh -s "(await (spawn () (+ 40 2)))"
; => 42
```

`await` blocks for the child's value and re-signals its error in the
parent on failure. `spawn-value` gives you the raw outcome datum instead —
`(:OK value)` or `(:ERROR message class)` — if you'd rather inspect it than have
it raised:

```console
$ target/debug/lamedh -s "(spawn-value (spawn () (+ 1 1)))"
; => (:OK 2)

$ target/debug/lamedh -s "(spawn-value (spawn () (car 5)))"
; => (:ERROR "CAR: expected a list, got 5" TYPE-ERROR)
```

### Capability intersection

A child can never end up with more authority than its parent's *effective*
set — requesting a capability the parent doesn't hold yields an empty
grant for it, not an error:

```console
$ target/debug/lamedh --sandbox -s "(spawn-value (spawn (:capabilities (SHELL)) (capabilities-effective)))"
; => (:OK ())
```

A `with-capabilities` fence around the `spawn` call is a hard ceiling on
what the child can request, even if the host process holds more. Here the
host has both `READ-FS` and `SHELL` (and everything else, on by
default), but the fence narrows to `READ-FS` first, so the child's
request for `SHELL` is denied too:

```console
$ target/debug/lamedh \
    -s "(with-capabilities '(READ-FS) (spawn-value (spawn (:capabilities (READ-FS SHELL)) (capabilities-effective))))"
; => (:OK (READ-FS))
```

The kernel enforces this, in the `spawn-thread` builtin that `spawn` calls, so
calling the builtin directly gains nothing. The child also inherits the
parent's fence on custom capabilities. While a host has scoped a capability
with `set_net_policy` or `set_os_policy`, children do not receive that
capability at all, because the policy callback cannot cross threads.

### Fuel budgets

`:fuel n` arms the same kernel step backstop `with-fuel` uses, scoped to
the child thread — a runaway child is bounded and its failure is
catchable in the parent via `await`:

```console
$ target/debug/lamedh -s "(handler-case
      (await (spawn (:fuel 400)
               (progn (defun sp (n) (if (< n 1) 'd (sp (- n 1)))) (sp 100000000))))
      (error (er) 'child-fuel-caught))"
; => CHILD-FUEL-CAUGHT
```

Under a budget, a child's fuel is taken from its parent when it is spawned:
what `:fuel` asks for, or as much as possible without it, but never the last
1/64. What the child does not use comes back when its result is received, so all
children together cannot spend more than the fence had, cleanup included. The fuel is lost if the
result is never received, or only after the fence that paid has ended. A child
without `:fuel` therefore leaves its parent little to work with until then: give
each of several children a limit. The child can lower its own budget but not
raise or disarm it. See [Fuel](../fuel.md), F7.

### `spawn*`: splicing runtime values

`spawn`'s body is a literal, unevaluated form serialized as source text —
it has no closures over the calling environment, because there is no
shared heap to close over. If you need to parameterize a spawned body with
a value computed at runtime, build the form yourself and hand it to
`spawn*`, the functional counterpart:

```console
$ target/debug/lamedh -s "(mapcar await (mapcar (lambda (n) (spawn* () (list '* n n))) (list 1 2 3 4 5)))"
; => (1 4 9 16 25)
```

Each `(spawn* () (list '* n n))` call builds a fresh, self-contained form
like `(* 3 3)` with `n`'s *value* spliced in, then hands that data to the
child — the closure over `n` never crosses the thread boundary, only the
number it captured does.

### Records cross the boundary as data too

Since nothing but serialized text crosses the thread boundary, a
`defrecord` value doesn't survive as a live object — it round-trips
through the printer's `#S(...)` syntax (`(make-point 1 2)` prints as
`"#S(POINT 1 2)"`) and the reader, so the *child* needs its own
`defrecord` definition for the same shape before it can read a
spliced-in value back into a proper record. Splice a live record's
printed form into a child body that redefines the same record and reads
it back:

```console
$ target/debug/lamedh -s "(progn
      (defrecord point (x int64) (y int64))
      (let ((p (make-point 3 4)))
        (spawn-value
          (spawn* ()
            (list 'progn
                  '(defrecord point (x int64) (y int64))
                  (list 'point-x (list 'quote p)))))))"
; => (:OK 3)
```

The parent's `p` prints as `#S(POINT 3 4)`, gets quoted into the child's
spliced form, and the child — with its own, independently-registered
`point` record type — reads it back and calls its own `point-x` accessor.
Two interpreters, two type registrations, one value shape agreed on by
convention. `spawn-error-p` tests an outcome datum the same way, without
unwrapping it: `(spawn-error-p (spawn-value (spawn () (car 5))))` is `T`.

### Share-nothing, concretely

A binding set in the parent is invisible to a child, and a binding set in
a child never leaks back to the parent:

```console
$ target/debug/lamedh -s "(progn (setq parent-only 99) (spawn-value (spawn () (boundp 'parent-only))))"
; => (:OK ())

$ target/debug/lamedh -s "(progn (await (spawn () (setq child-only 7))) (boundp 'child-only))"
; => ()
```

This is the whole point of the design — a data race requires shared
mutable state, and spawned children simply don't have any.

## 7.5 Channels

Channels are the lower-level concurrency primitive `spawn`/`await` are
themselves built on (`await` is `channel-recv` under the hood). They're
available directly for hand-rolled producer/consumer patterns, gated
behind the `concurrency` Cargo feature — on by default in this workspace's
`default-members` build, so no extra flags are needed.

`(make-channel)` creates a channel value; `channel-send` and `channel-recv`
push and block-pull a value through it. Like the `spawn` boundary, values
cross via the printer on the way in and the reader on the way out.

```console
$ target/debug/lamedh -s "(let ((chan (make-channel))) (channel-send chan 42) (channel-recv chan))"
; => 42
```

(`ch` is an ordinary symbol as of 0.3 — H-suffix hex literals require a
leading digit — so name your channels whatever you like.)

`channel-recv-timeout` bounds the wait; it returns `nil` if nothing
arrives in time, or the value if one does:

```console
$ target/debug/lamedh -s "(let ((chan (make-channel))) (channel-recv-timeout chan 50))"
; => ()

$ target/debug/lamedh -s "(let ((chan (make-channel))) (channel-send chan 'hi) (channel-recv-timeout chan 500))"
; => HI
```

`clone-interpreter` deep-clones the current interpreter's visible bindings
into a fresh `Environment` value, useful for building your own isolated
evaluation contexts (outside the `spawn` machinery) that still start from
the caller's current definitions rather than a bare stdlib load:

```console
$ target/debug/lamedh -s "(progn (setq x 5) (let ((e2 (clone-interpreter))) (eval '(+ x 1) e2)))"
; => 6
```

Closures copied into the clone still reference their original definition
environment; the clone gets its own copy of the *visible bindings*, not a
fully independent heap the way a `spawn`ed child is. For full share-nothing
isolation, reach for `spawn`/`spawn*` instead.

## 7.6 Summary

- Nothing dangerous is available until the host grants it: `READ-FS`,
  `CREATE-FS`, `TEMP-FS`, `SHELL`, `IO`. Lisp code cannot self-escalate.
- `with-capabilities` and `with-fuel` are kernel special forms that let
  *guarded* Lisp code narrow its own authority and step budget for a
  dynamic extent, monotonically — nesting order never matters, narrowing
  can't be undone from inside (`kernel-fuel-set!` is narrow-only, and no
  capability-mask setter exists), it follows the call rather than the
  lexical body, and it stops applying the moment a closure made under a
  fence is called from outside it.
- `capabilities-needed`/`capabilities-needed-form` give a static,
  conservative manifest to drive a minimal fence before running unfamiliar
  code.
- `spawn`/`spawn*`/`await`/`spawn-value` run code on isolated,
  share-nothing interpreter threads whose authority is the requested set
  intersected with the caller's effective set — real Rust threads, no
  shared mutable Lisp heap, nothing to race. `spawn*` splices runtime
  values into a spawned body, since the body itself carries no closures.
- Channels (`make-channel`, `channel-send`, `channel-recv`,
  `channel-recv-timeout`) are the primitive `spawn` is built from, and are
  available directly for hand-rolled producer/consumer patterns.
