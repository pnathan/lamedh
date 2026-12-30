//! Typed JIT prototype: pre-runtime monomorphic type checking + closure compilation.
//!
//! Working slice of `docs/typed-jit-design.md` that needs no native-code backend
//! (no external deps; Cranelift slots in behind the same [`TypedFn`] interface
//! later, as a `jit` cargo feature).
//!
//! ## What works
//! - **Type membrane + inference.** `(defun-typed (name ret) ((arg ty)...)
//!   body...)` is elaborated by a bidirectional checker that runs *before*
//!   runtime and rejects ill-typed definitions. Elaboration *is* type checking
//!   (Turnstile-style): `Cx::elab` returns the typed [`Core`] and its [`Ty`].
//!   Type agreement is decided by HM-lite **unification** (`infer`): explicit
//!   annotations are principal-type pins, and a `let-typed` binding may omit its
//!   type to have it **inferred** from the initializer. Every type is `resolve`d
//!   to a concrete scalar before a definition is accepted (issue #135), the
//!   substrate the array/string element types (#137/#138) monomorphize on.
//! - **Basic compile.** `compile` lowers the typed core to a tree of closures
//!   over *unboxed* machine words. Runtime values are raw `u64`s: `int64` is the
//!   word, `float64` is `f64::to_bits`, `bool` is `0`/`1`. The static type tells
//!   each node how to read its word, so there is no tag and no `Rc` in the hot
//!   path.
//! - **Calls + recursion.** A [`Jit`] registry gives every function a stable id;
//!   calls go through the registry cell (design policy (a)), so self-recursion,
//!   cross-function calls, and — via [`Jit::declare`] — mutual recursion all work,
//!   and redefining a callee is just an edition swap.
//! - **Interpret-or-compiled dispatch + redefinition.** A call picks the compiled
//!   edition if present, else interprets; a call pins (`Rc`-clones) the edition it
//!   runs, so a swapped-out edition survives until in-flight callers return (the
//!   `Arc`/`ArcSwap` upgrade is #108).
//!
//! Scalar core: `int64`/`float64`/`bool`/`char` (= `u8`/`byte`); `+ - * / mod`
//! and comparisons `< > <= >= = /=` (operand-type directed), `and`/`or`/`not`,
//! `if`, `let-typed`, sequencing, and calls. `char` is an unboxed byte
//! (`0..=255` in a `u64`): it compares as an integer, converts to/from `int64`
//! via `char-code` / `code-char`, and crosses the membrane as a `LispVal::Char`
//! or an in-range `LispVal::Number` at input.
//!
//! Compound types (#137/#138): `(array T)` (element `T` **inferred**, never
//! annotated) and typed `struct`s. Both are a pointer to a flat `[len, e0, …]`
//! `u64` buffer rooted in the per-call arena (`Ctx`); access is bounds-checked
//! and panic-free. A `(array char)` is a string. `(array T)` ↔ `LispVal::Array`
//! / `LispVal::String`, `struct` ↔ nominal `LispVal::Struct`, at the membrane.
//!
//! Inference (#135): HM-lite unification + occurs-check + resolve (`infer`)
//! drives every type to a concrete monomorphic representation before codegen.
//! [`Jit::infer_untyped`] types a *fully un-annotated* function when its body is
//! an inferable typed island — HM firing under `defun` (via `jit-optimize`).
//!
//! Integer arithmetic wraps and integer `/`,`mod` by zero yield `0` (no panics);
//! this diverges from the checked tree-walker and is revisited with #67.

use crate::fxhash::FxHashMap as HashMap;
use crate::{LispVal, Shared, SharedCell, StructObj, TypedArrayObj};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[cfg(feature = "jit")]
mod bounds;
#[cfg(feature = "jit")]
mod native;

#[cfg(feature = "jit")]
pub mod entry;

#[cfg(feature = "jit")]
mod sealed;
#[cfg(feature = "jit")]
pub use self::sealed::{BulkFault, SealedKernel, bulk_threads};

mod closed;
mod elaboration;
mod host;
mod infer;
mod parse;
mod registry;
mod runtime;
mod types;

use infer::Infer;

use self::elaboration::*;
use self::parse::*;
use self::runtime::*;
use self::types::*;

#[doc(hidden)]
pub use self::closed::set_closed_form_enabled;
#[doc(hidden)]
pub use self::elaboration::{Callee, set_scheme_cache_off, set_verify_scheme_cache};
pub(crate) use self::elaboration::{FIXED_OPERATORS, SOMETIMES_FIXED};
pub use self::host::{HostFn, HostFnPtr, HostScalar, MAX_HOST_ARITY};
pub use self::parse::{MAX_TYPED_LIST_CELLS, lisp_list_to_value, value_list_to_lisp};
pub use self::registry::{Jit, TypedFn};
pub(crate) use self::runtime::char_range_error;
pub(crate) use self::runtime::{
    ARRAY_SIZE_MAX, ARRAY_SIZE_NEG, CAR_NOT_LIST, CDR_NOT_LIST, CODE_CHAR_NEG, CODE_CHAR_RANGE,
    DIV_BY_ZERO, FOR_STEP_ZERO, IDX_NEG_FETCH, IDX_NEG_STORE, IDX_OOB_FETCH, IDX_OOB_STORE,
    NOT_ARRAY_ARG, NOT_ARRAY_FIRST, TYPED_DEPTH_LIMIT,
};
pub use self::runtime::{
    DEFAULT_TYPED_CALL_DEPTH_LIMIT, FUEL_EXHAUSTED, TraceStep, core_node_count,
    last_call_arena_peak_words, set_typed_call_depth_limit, typed_call_depth_limit, verify_core,
};
pub(crate) use self::types::mentions_struct;
pub use self::types::{
    Analysis, BinOp, CmpOp, Core, EnteredResult, IntConvSpec, JitEntry, JitFailure, JitFlags,
    NumKind, StructDef, Tier, Ty, Value, WritebackResult, elem_ty_matches, float_powi,
    is_compileable, ty_name,
};

/// Try to parse a surface type form without a struct registry — handles scalar
/// keywords (`int64`, `float64`, `bool`, `char`, `byte`, and the declared
/// widths `s8`…`u64`, with `s64` another name of `int64`) and explicit
/// `(array T)` forms. Used by `defun*` to distinguish a type annotation from
/// the start of a body form. Returns `None` for anything not recognised.
pub fn try_parse_ty_simple(form: &crate::LispVal) -> Option<Ty> {
    match form {
        crate::LispVal::Symbol(s) => Ty::parse(&s.borrow().name),
        crate::LispVal::Cons(c) => {
            // Only recognise (array T) where T is itself a simple type.
            if let crate::LispVal::Symbol(h) = &c.car
                && let crate::LispVal::Cons(rest) = &c.cdr
                && h.borrow().name == "ARRAY"
                && rest.cdr == crate::LispVal::Nil
            {
                // `(array u8)` keeps its meaning of `(array char)` (issue
                // #821): `u8` is the integer type only outside array position.
                return try_parse_ty_simple(&rest.car).map(|t| {
                    Ty::Array(Box::new(match t {
                        Ty::Sized(crate::sized::IntTy::U8) => Ty::Char,
                        other => other,
                    }))
                });
            }
            None
        }
        _ => None,
    }
}

/// Issue #400: argument-identity map for the typed membrane. `result[i] ==
/// Some(j)` (`j < i`) when argument `i` is the very same `LispVal::Array`
/// object as the earlier argument `j` and both parameters have the same
/// array type, so [`Jit::call_with_array_writeback_aliased`] hands both
/// parameters ONE arena buffer (true aliasing, matching the interpreter)
/// and writes that array back exactly once. Only top-level parameters are
/// considered; arrays nested inside struct/array arguments are still copied
/// independently.
pub fn array_alias_map(args: &[LispVal], tys: &[Ty]) -> Vec<Option<usize>> {
    (0..args.len())
        .map(|i| {
            let LispVal::Array(rc) = &args[i] else {
                return None;
            };
            let ty = tys.get(i)?;
            if !matches!(ty, Ty::Array(_)) {
                return None;
            }
            (0..i).find(|&j| {
                matches!(&args[j], LispVal::Array(o) if Shared::ptr_eq(o, rc))
                    && tys.get(j) == Some(ty)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
