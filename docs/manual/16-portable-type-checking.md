# 16. Portable Type Checking and Typed Islands

Chapter 9 describes the type checker and compiler of the Rust host: every
`defun` is checked by the native Hindley-Milner elaborator in `src/jit/` and,
when it qualifies, compiled. Lamedh also runs on hosts that have no Rust
checker: the SBCL port (`sbcl/`) and the x86-64 compiler (`lamedh-asm/`).
This chapter covers the two libraries that make type checking and the
decision to compile host-independent, because they are written in Lamedh:

- `lib/46-hm-check.lisp`, the **portable checker**: the native checker ported
  to Lamedh. It is part of the core world, so it needs no `require`.
- `lib/47-typed-island.lisp`, the **typed-island front end**: it decides,
  in Lamedh, which functions compile together and under which signatures,
  and hands that decision to a host as data. It is a library:
  `(require 'typed-island)`.

The design documents are [Typed Checker Design](../typed-checker-design.md)
and [Typed Island Front End](../typed-island-frontend.md).

## 16.1 Two Checkers, One Verdict Shape

The portable checker answers in the verdict shape of `see-type` (§9.2):
`(CHECKED scheme)`, `(DECLARED scheme)`, `(TYPE-ERROR message)` or
`(DYNAMIC reason)`. It never answers `TYPED`, because compiling is a host's
job, not a library's.

```lisp
(defun id (x) x)
(hm-see-type 'id)
; => (CHECKED (FORALL (A) (-> (A) A)))

(defun lsum (xs)
  (if (null xs) 0 (+ (car xs) (lsum (cdr xs)))))
(hm-see-type 'lsum)
; => (CHECKED (-> ((LIST INT64)) INT64))

(defun broken (x) (car (+ x 1)))
(hm-see-type 'broken)
; => (TYPE-ERROR "`car` expects a list")
```

The native checker's message for `broken` is longer
(``"`car` expects a list, got Int64"``); the verdict head and the scheme are
what the two checkers agree on. `hm-verdict` is the same function under the
name consumers call. Verdicts are computed fresh on every call and never
cached, because a verdict depends on the whole world (callee bodies, declared
types, records, protocols) and a cache would go stale.

The portable checker reads a function's live value. A function the Rust host
has already compiled is a native membrane, not a lambda, so the portable
checker reports it as `DYNAMIC`; `see-type` is the question to ask about it on
this host. To check code that is not bound to a name, use `hm-check-expr`
(one expression) or `hm-check-lambda` (a parameter list and a body):

```lisp
(hm-check-expr '(+ 1 2))
; => (CHECKED INT64)

(hm-check-lambda '(x y) '((if x y 0)))
; => (CHECKED (FORALL (A) (-> (A INT64) INT64)))
```

## 16.2 Auditing and Policy

`hm-audit` checks a list of names and returns each verdict head;
`hm-audit-summary` tallies them:

```lisp
(defun id (x) x)
(defun bad (x) (car (+ x 1)))
(defun vary (&rest xs) xs)
(hm-audit '(id bad vary))
; => ((ID . CHECKED) (BAD . TYPE-ERROR) (VARY . DYNAMIC))
(hm-audit-summary '(id bad vary))
; => ((CHECKED . 1) (TYPE-ERROR . 1) (DYNAMIC . 1))
```

By default the checker runs only when asked (`LAZY`). Under
`(hm-check-policy! 'eager)` every `defun` is checked as it is defined, through
the same hook (`$defun-auto-compile` in `lib/00-core.lisp`) that triggers
compilation on the Rust host. `hm-definition-verdict` returns what that check
said, a dated note rather than a fresh answer:

```lisp
(hm-check-policy! 'eager)
; => LAZY
(defun twice (x) (* x 2))
(hm-definition-verdict 'twice)
; => (CHECKED (-> (INT64) INT64))
```

Records (`defrecord`), variants (`defvariant`), protocols (`definstance`) and
the declared type table (`declare-type!`) feed the portable checker's
registry at the same call sites that feed the native one, so both see the same
declarations.

## 16.3 The Compile Gate

Checking and compiling are different questions. `(defun sq (x) (* x x))`
type-checks with the scheme `(FORALL (A) (-> (A) A) (NUM A))`, but the native backend
must choose an integer or a float multiply at `*` and has nothing to choose
with. The portable checker carries a second mode that answers the compiler's
question, ported from the native elaborator's codegen mode:
`hm-compile-verdict` returns `(COMPILEABLE signature)`, `(BLOCKED reason)` or
`(DYNAMIC reason)`, with the reasons the native compiler gives.

```lisp
(def plus1 (lambda (x) (+ x 1)))
(hm-compile-verdict 'plus1)
; => (COMPILEABLE (-> (INT64) INT64))

(defun sq (x) (* x x))
(hm-compile-verdict 'sq)
; => (BLOCKED "`*`: cannot infer operand type")
```

A function is compileable when it is monomorphic over
`int64 | float64 | bool | char | (array T) | record`, every call in it reaches
a function with a known monomorphic signature, and no operative, list or
string survives in its body.

## 16.4 Typed Islands

`typed-island` takes a list of names and returns a manifest: the largest
group of those functions that compiles together under the gate, and the
reason each other function was rejected. Each member carries its signature
and its body with macros expanded.

```lisp
; doc-test: require typed-island
; doc-test: no-fuel
(defun-typed (cube int64) ((x int64)) (* x (* x x)))
(defun add1c (x) (+ (cube x) 1))
(defun head (xs) (car xs))
(typed-island '(add1c cube head))
; => ((MEMBERS (ADD1C (-> (INT64) INT64) (LAMBDA (X) (+ (CUBE X) 1)) (-> (INT64) INT64)) (CUBE (-> (INT64) INT64) (LAMBDA (X) (* X (* X X))) (-> (INT64) INT64))) (REJECTED (HEAD . "builtin `CAR` is not supported in compiled code")))
```

`island-forms` writes a manifest as the forms a host consumes: one
`declare-typed` per member, then one `defun-typed` per member, so that mutual
recursion resolves.

```lisp
; doc-test: require typed-island
(defun tri (n) (if (< n 1) 0 (+ n (tri (- n 1)))))
(island-forms (typed-island '(tri)))
; => ((DECLARE-TYPED (TRI INT64) ((N INT64))) (DEFUN-TYPED (TRI INT64) ((N INT64)) (IF (< N 1) 0 (+ N (TRI (- N 1))))))
```

On the Rust host, `island-install!` installs a manifest and reads the host's
own verdict back for each member: `AGREE`, `DISAGREE`, `KERNEL-REJECTED` or
`KERNEL-SILENT`.
The two gates check each other on every hand-off.

```lisp
; doc-test: require typed-island
; doc-test: native
(defun tri (n) (if (< n 1) 0 (+ n (tri (- n 1)))))
(island-install! (typed-island '(tri)))
; => ((TRI AGREE (-> (INT64) INT64)))
(tri 4)
; => 10
```

By default the installed function is guarded: a call whose arguments do not
fit the signature falls back to the dynamic closure. `(island-install! m
'strict)` binds the native entry directly, as `defun-typed` does.
`island-optimize` runs each member's body through `optimize-form` and keeps an
optimized body only if it still compiles under the member's signature;
a change that would alter a type is reported under `REGRESSIONS` instead.

## 16.5 What Each Host Does

| | Rust (default build) | Rust `--no-default-features`, WebAssembly | SBCL port | lamedh-asm |
|---|---|---|---|---|
| Native checker (`see-type`, `check-type`) | yes | yes | no | no |
| Portable checker (`hm-see-type`) | yes | yes | not yet loaded | no |
| Typed tier | Cranelift machine code | typed Rust closures | none | none (every form is compiled to machine code, untyped) |
| `typed-island` | yes, with `island-install!` | yes | not yet loaded | no |

`sbcl/lib/` mirrors `lib/` through `44-regex.lisp`; the two typing
libraries are written to load there unmodified, and are its next consumers.
Deciding is portable; lowering belongs to each host. A manifest from
`typed-island` is plain data, so a host that cannot compile can still print it
or pass it to a tool that can.
