//! Typed host intrinsics (issue #430): host functions registered *with* a
//! native signature, callable from typed (`defun*` / `defun-typed`) code.
//!
//! Without this, ANY host-function call in a typed body aborts compilation
//! ("call to unknown function") and the whole function stays interpreted. A
//! host registers `extern "C" fn(i64) -> f64`-shaped functions here instead:
//! the elaborator treats the name as a known typed callee ([`super::Core::HostCall`])
//! and the native backend emits a direct machine call — no trampoline, no
//! boxing, no membrane — while the closure and Core-interpreter tiers call the
//! very same function through a word-shim, so all three executors agree.
//!
//! ## Signatures
//!
//! Parameters and the result are scalars: [`i64`] (`int64`), [`f64`]
//! (`float64`), [`f32`] (`float32`, issue #425) and [`bool`] (`bool`). The signature is read off the Rust
//! function-pointer *type* by [`HostFnPtr`], so it can never disagree with the
//! function actually being called — there is no raw-pointer registration.
//! Host functions are `extern "C"`; at most [`MAX_HOST_ARITY`] parameters.
//!
//! ## Effects and the optimizer
//!
//! A host function is an **opaque effect**: it may read or write host state
//! the typed layer cannot see. Core-level passes (inlining, the stride
//! rewrite, dead-slot analyses) never reorder, duplicate, or drop a
//! `HostCall`: arguments are evaluated left to right, exactly once, then the
//! call is made. Because host functions take only scalars they cannot reach a
//! Lisp array buffer, so they never invalidate the membrane's may-mutate
//! write-back analysis. (A future array-pointer-taking intrinsic would have to
//! pessimize that analysis for the arrays it receives.)
//!
//! ## Redefinition
//!
//! A `HostCall` pins the [`HostFn`] it was elaborated against (an `Rc`
//! snapshot). Re-registering a name affects only typed functions elaborated
//! *afterwards*; already-compiled callers keep calling the old function, like
//! a [`crate::NativeFnHandle`] pins its edition. Register intrinsics before
//! defining Lisp code that uses them.
//!
//! ## Threads
//!
//! [`HostFn::is_send`] is the host's promise that the function may be called
//! concurrently from several threads (a *Send-marked* intrinsic). It is
//! `false` unless the host registers via the `unsafe`
//! `Environment::register_typed_host_fn_send`; parallel kernel runners (#437)
//! must treat a kernel containing any non-Send host call as unsealed.

use super::types::Ty;
use crate::LispVal;
use std::fmt;
use std::sync::Arc;

/// Most parameters a typed host intrinsic may take.
pub const MAX_HOST_ARITY: usize = 6;

/// A scalar that can cross a typed host-function boundary.
pub trait HostScalar: Copy + 'static {
    /// The typed-JIT type this Rust type corresponds to.
    const TY: Ty;
    /// Decode from the runtime word.
    fn from_word(w: u64) -> Self;
    /// Encode to the runtime word.
    fn to_word(self) -> u64;
    /// Convert a Lisp argument (for the untyped-call shim); `None` on a type
    /// mismatch.
    fn from_lisp(v: &LispVal) -> Option<Self>;
    /// Convert back to a Lisp value.
    fn to_lisp(self) -> LispVal;
}

impl HostScalar for i64 {
    const TY: Ty = Ty::Int64;
    fn from_word(w: u64) -> i64 {
        w as i64
    }
    fn to_word(self) -> u64 {
        self as u64
    }
    fn from_lisp(v: &LispVal) -> Option<i64> {
        match v {
            LispVal::Number(n) => Some(*n),
            _ => None,
        }
    }
    fn to_lisp(self) -> LispVal {
        LispVal::Number(self)
    }
}

impl HostScalar for f64 {
    const TY: Ty = Ty::Float64;
    fn from_word(w: u64) -> f64 {
        f64::from_bits(w)
    }
    fn to_word(self) -> u64 {
        self.to_bits()
    }
    fn from_lisp(v: &LispVal) -> Option<f64> {
        match v {
            LispVal::Float(x) => Some(*x),
            LispVal::Number(n) => Some(*n as f64),
            _ => None,
        }
    }
    fn to_lisp(self) -> LispVal {
        LispVal::Float(self)
    }
}

impl HostScalar for f32 {
    const TY: Ty = Ty::Float32;
    fn from_word(w: u64) -> f32 {
        f32::from_bits(w as u32)
    }
    fn to_word(self) -> u64 {
        u64::from(self.to_bits())
    }
    fn from_lisp(v: &LispVal) -> Option<f32> {
        // An explicit float32 only, plus an integer (as `float64` accepts
        // one); a float64 would be a silent narrowing (issue #425).
        match v {
            LispVal::Float32(x) => Some(*x),
            LispVal::Number(n) => Some(*n as f32),
            _ => None,
        }
    }
    fn to_lisp(self) -> LispVal {
        LispVal::Float32(self)
    }
}

impl HostScalar for bool {
    const TY: Ty = Ty::Bool;
    fn from_word(w: u64) -> bool {
        w != 0
    }
    fn to_word(self) -> u64 {
        self as u64
    }
    fn from_lisp(v: &LispVal) -> Option<bool> {
        // Match the typed membrane: `0`/NIL are false, anything else true.
        Some(!matches!(v, LispVal::Nil | LispVal::Number(0)))
    }
    fn to_lisp(self) -> LispVal {
        // `bool` crosses the typed membrane as 0/1 (see `value_to_lispval`).
        LispVal::Number(self as i64)
    }
}

/// An `extern "C" fn(A…) -> R` over [`HostScalar`]s: the only way to register
/// a typed host intrinsic. The signature is derived from the type.
pub trait HostFnPtr: Copy + 'static {
    /// Parameter types, in order.
    fn param_tys() -> Vec<Ty>;
    /// Result type.
    fn ret_ty() -> Ty;
    /// Entry address of the function.
    fn addr(self) -> usize;
    /// Call with raw runtime words (the interpreter/closure shim).
    fn call_words(self, args: &[u64]) -> u64;
    /// Call with Lisp values (the untyped-Lisp shim); `Err` names the first
    /// mismatching argument position (0-based).
    fn call_lisp(self, args: &[LispVal]) -> Result<LispVal, usize>;
}

macro_rules! impl_host_fn_ptr {
    ($($a:ident : $i:tt),*) => {
        impl<R: HostScalar, $($a: HostScalar),*> HostFnPtr for extern "C" fn($($a),*) -> R {
            fn param_tys() -> Vec<Ty> {
                vec![$($a::TY),*]
            }
            fn ret_ty() -> Ty {
                R::TY
            }
            fn addr(self) -> usize {
                self as usize
            }
            #[allow(unused_variables)]
            fn call_words(self, args: &[u64]) -> u64 {
                self($($a::from_word(args[$i])),*).to_word()
            }
            #[allow(unused_variables)]
            fn call_lisp(self, args: &[LispVal]) -> Result<LispVal, usize> {
                Ok(self($($a::from_lisp(&args[$i]).ok_or($i as usize)?),*).to_lisp())
            }
        }
    };
}

impl_host_fn_ptr!();
impl_host_fn_ptr!(A0: 0);
impl_host_fn_ptr!(A0: 0, A1: 1);
impl_host_fn_ptr!(A0: 0, A1: 1, A2: 2);
impl_host_fn_ptr!(A0: 0, A1: 1, A2: 2, A3: 3);
impl_host_fn_ptr!(A0: 0, A1: 1, A2: 2, A3: 3, A4: 4);
impl_host_fn_ptr!(A0: 0, A1: 1, A2: 2, A3: 3, A4: 4, A5: 5);

/// Word-level call shim for the interpreting tiers.
type WordShim = Arc<dyn Fn(&[u64]) -> u64 + Send + Sync>;

/// A registered typed host intrinsic. Cheap to share (`Arc`); pinned by every
/// [`super::Core::HostCall`] elaborated against it.
pub struct HostFn {
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    addr: usize,
    send: bool,
    words: WordShim,
}

impl HostFn {
    pub(crate) fn new<F: HostFnPtr + Send + Sync>(name: &str, f: F, send: bool) -> HostFn {
        HostFn {
            name: name.to_uppercase(),
            params: F::param_tys(),
            ret: F::ret_ty(),
            addr: f.addr(),
            send,
            words: Arc::new(move |a| f.call_words(a)),
        }
    }

    /// The (uppercased) Lisp-visible name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Parameter types.
    pub fn params(&self) -> &[Ty] {
        &self.params
    }

    /// Result type.
    pub fn ret(&self) -> &Ty {
        &self.ret
    }

    /// Entry address (what native code calls directly).
    pub fn addr(&self) -> usize {
        self.addr
    }

    /// Whether the host promised this function is safe to call from several
    /// threads at once (see the module docs).
    pub fn is_send(&self) -> bool {
        self.send
    }

    /// Call through the word shim (closure / Core-interpreter tiers).
    pub(super) fn call_words(&self, args: &[u64]) -> u64 {
        (self.words)(args)
    }
}

impl fmt::Debug for HostFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostFn")
            .field("name", &self.name)
            .field("params", &self.params)
            .field("ret", &self.ret)
            .field("send", &self.send)
            .finish()
    }
}
