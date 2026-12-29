# Kernel inventory: the builtins the library uses

[`kernel-inventory.tsv`](kernel-inventory.tsv) lists every builtin that
`lib/*.lisp` uses. It is the table that KERNEL.md Part XI requires: a host that
runs the library unmodified provides each of these names, spelled this way,
with the behavior the specification gives it. The special forms are listed in
the [Core Inventory](core-inventory.md).

The contract itself is KERNEL.md: Part I (layers, standard startup, host
features), Part XI (what a host provides) and Part XII (where hosts may
differ). This page only explains the table.

`tests/test_docs_kernel_inventory.rs` computes the table from the sources and
fails when the file is out of date. To rewrite it:

```sh
UPDATE_KERNEL_INVENTORY=1 cargo test --test test_docs_kernel_inventory
```

## Columns

- **name**: the builtin, in lower case.
- **layer**: the lowest layer whose files use it: `prelude`, `standard` or
  `optional` (KERNEL.md Part I, Language layers). A host needs the `prelude`
  names to start, and the others to load the library that uses them.
- **lean**: where Lean Lamedh gets it. `core`: a primitive of Lean Core.
  `skin`: defined in Lamedh over Core, in `skin/*.lisp`. `none`: absent.
- **files**: how many files of `lib/` use it.

A name counts when it is used as code: called, passed as `#'name`, or passed as
a bare value. A name that occurs only in quoted data does not count, so the
table omits builtins that the library only documents, types or rewrites. A
library form that the test does not know is read as if its operands were code.

## What it shows

| layer | core | skin | none |
|---|---:|---:|---:|
| prelude | 35 | 70 | 1 |
| standard | 14 | 33 | 9 |
| optional | 0 | 0 | 78 |

- **A name in the `skin` column need not be a primitive.** The Skin is a
  working definition of it over Core, which a host may reuse. A host may also
  implement it natively, as the Rust reference does, if programs cannot tell
  the difference. Aliases such as `aref` for `fetch` are Skin definitions; Core
  has one name for each operation.
- **Core has more primitives than the table shows.** The rest serve the Skin
  and no library file names them ([Lamedh Core](core.md)).
- **Ten names break the layering rule.** The Prelude and the standard library
  are to use only what Core and the Skin give, but some of their functions call
  these, which Lean Lamedh does not have. The files load there. The functions
  that need the first eight names fail when called; the last two names have a
  fallback in the library.

| Names | Used by |
|---|---|
| `write-file` | `write-sexpr-file` (`18-format`, Prelude); `48-elaborate` |
| `create-directory`, `delete-file`, `directory-files`, `directory-p` | writing the Core corpus to disk (`48-elaborate`) |
| `spawn-thread`, `channel-recv` | `spawn`, `spawn*`, `spawn-value` (`22-guard`) |
| `monotonic-micros` | `time` (`26-instrument`) |
| `record-compiled-p` | an optional report in `20-condensation`, which tolerates its absence |
| `require-capability` | `22-guard`, which defines it when the host does not |

## Native versions and private names

A host that implements a library function natively must leave programs unable
to tell (KERNEL.md Part I, Observational equivalence). In practice:

- The library file is loaded after the host's own definitions, so its
  definition replaces a native one of the same name unless the file checks with
  `boundp` first, as `22-guard` does for `require-capability`. `46-hm-check`
  replaces `declare-instance!`, `declare-protocol-dispatch!`, `record-declare`
  and `variant-declare` on purpose: it wraps them.
- A host's private helpers need names the library does not define. If one is
  redefined by a library file, the host's own code breaks. This happened in
  `lamedh-asm`, whose `format` macro called a helper `FORMAT-BUILD` that
  `18-format` defines with other parameters. The Skin's helpers
  begin with `$`, most of them with `$k-`.
