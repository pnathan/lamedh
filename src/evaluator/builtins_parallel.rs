use super::*;
// Sealed kernels and sealed bulk ops (issue #437): `sealed-p`,
// `why-not-sealed`, `par-map!`, `par-fill!`. See `src/jit/sealed.rs` for the
// sealing rules and the parallel runner; this file is the Lisp surface and
// the sequential reference path every bulk op agrees with.

#[inline(never)]
pub(super) fn apply_parallel(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::SealedP => {
            let name = kernel_name_arg("sealed-p", args)?;
            Ok(if sealed_blockers(&name, env).is_empty() {
                LispVal::Symbol(env.intern_symbol("T"))
            } else {
                LispVal::Nil
            })
        }
        BuiltinFunc::WhyNotSealed => {
            let name = kernel_name_arg("why-not-sealed", args)?;
            Ok(vec_to_list(
                sealed_blockers(&name, env)
                    .into_iter()
                    .map(LispVal::string)
                    .collect(),
            ))
        }
        BuiltinFunc::ParMap => bulk_op(Bulk::Map, args, env),
        BuiltinFunc::ParFill => bulk_op(Bulk::Fill, args, env),
        _ => Err(LispError::Generic(format!(
            "internal: {op:?} routed to apply_parallel"
        ))),
    }
}

fn kernel_name_arg(who: &str, args: &[LispVal]) -> Result<String, LispError> {
    if args.len() != 1 {
        return Err(crate::argument_count_error(format!(
            "{who} requires exactly one argument"
        )));
    }
    match &args[0] {
        LispVal::Symbol(s) => Ok(s.borrow().name.clone()),
        other => Err(crate::type_error(format!(
            "{who} requires a symbol, got {}",
            err_val(other)
        ))),
    }
}

/// Why `name` is not a sealed kernel (empty when it is). A name whose live
/// binding is a plain lambda — a later untyped redefinition — is never
/// sealed, whatever the typed registry still holds (as with `compiled-p`).
fn sealed_blockers(name: &str, env: &Shared<Environment>) -> Vec<String> {
    let upper = name.to_uppercase();
    match env.get(&upper) {
        // `defun*`/`defun-typed` bind the name to its typed membrane entry.
        Some(LispVal::Native(_)) => {}
        Some(LispVal::Lambda(_)) => {
            return vec![format!(
                "`{upper}` is currently an untyped (interpreted) function"
            )];
        }
        Some(_) => return vec![format!("`{upper}` is not bound to a typed function")],
        None => return vec![format!("`{upper}` is not defined")],
    }
    #[cfg(feature = "jit")]
    {
        env.jit_sealed_blockers(&upper)
    }
    #[cfg(not(feature = "jit"))]
    {
        vec![format!(
            "`{upper}` cannot be sealed: this build has no native (jit) backend"
        )]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bulk {
    /// `(par-map! kernel arr [chunk])`: `arr[i] := (kernel arr[i])`.
    Map,
    /// `(par-fill! kernel arr [chunk])`: `arr[i] := (kernel i)`.
    Fill,
}

impl Bulk {
    fn who(self) -> &'static str {
        match self {
            Bulk::Map => "par-map!",
            Bulk::Fill => "par-fill!",
        }
    }
}

/// `par-map!` / `par-fill!`. Semantics are those of the sequential loop
/// below — computed from a snapshot of the array, committed all at once, so
/// an error leaves the array untouched. When the kernel is a sealed typed
/// function whose signature matches the array (`(T) -> T` for a map over a
/// `T` array, `(int64) -> T` for a fill) and no kernel fuel budget is armed,
/// the same words are computed by the kernel's native code, in parallel with
/// the `parallel` feature; any condition raised there falls back to the
/// sequential loop, which raises it exactly as a plain loop would.
fn bulk_op(kind: Bulk, args: &[LispVal], env: &Shared<Environment>) -> Result<LispVal, LispError> {
    let who = kind.who();
    if args.len() != 2 && args.len() != 3 {
        return Err(crate::argument_count_error(format!(
            "{who} requires a kernel, a typed array, and an optional chunk size: ({who} kernel array [chunk-size])"
        )));
    }
    let arr = match &args[1] {
        LispVal::TypedArray(a) => a.clone(),
        other => {
            return Err(crate::type_error(format!(
                "{who}: expected a typed array (see TYPED-ARRAY), got {}",
                err_val(other)
            )));
        }
    };
    let chunk = match args.get(2) {
        None | Some(LispVal::Nil) => None,
        Some(LispVal::Number(n)) if *n > 0 => Some(*n as usize),
        Some(other) => {
            return Err(crate::number_error(
                other,
                format!(
                    "{who}: chunk size must be a positive integer, got {}",
                    err_val(other)
                ),
            ));
        }
    };
    let kernel = match &args[0] {
        LispVal::Symbol(s) => {
            let name = s.borrow().name.clone();
            let val = env
                .get(&name)
                .ok_or_else(|| crate::unbound_error(format!("{who}: kernel not found: {name}")))?;
            (Some(name), val)
        }
        other => (None, other.clone()),
    };

    #[cfg(feature = "jit")]
    if let Some(name) = &kernel.0
        && try_sealed(kind, name, &kernel.1, &arr, chunk, env)
    {
        return Ok(LispVal::TypedArray(arr));
    }
    #[cfg(not(feature = "jit"))]
    let _ = chunk;

    sequential(kind, &kernel.1, &arr, env)?;
    Ok(LispVal::TypedArray(arr))
}

/// The reference path: one ordinary application per element, in index
/// order, on the calling thread. Results go to a fresh buffer that replaces
/// the array's contents only once every element succeeded.
fn sequential(
    kind: Bulk,
    f: &LispVal,
    arr: &Shared<crate::TypedArrayObj>,
    env: &Shared<Environment>,
) -> Result<(), LispError> {
    let who = kind.who();
    let n = arr.len();
    // A scratch array of the same element type, so every element is stored
    // exactly as `aset` would store it (including packed `float32`, #425).
    let out = crate::TypedArrayObj::new(arr.elem, n);
    for i in 0..n {
        let x = match kind {
            Bulk::Map => arr.get(i).ok_or_else(|| {
                LispError::Generic(format!(
                    "{who}: the array shrank to {} element(s) while mapping (index {i})",
                    arr.len()
                ))
            })?,
            Bulk::Fill => LispVal::Number(i as i64),
        };
        let v = apply(f, &[x], env)?;
        out.set(i, &v).map_err(|e| {
            let message = format!(
                "{who}: kernel returned {} for element {i}, which a typed array of {} cannot hold",
                err_val(&v),
                arr.elem
            );
            // The class that `aset` gives (#821).
            if e.contains(crate::sized::OUT_OF_RANGE) {
                crate::range_error(message)
            } else {
                crate::type_error(message)
            }
        })?;
    }
    *arr.data.borrow_mut() = std::mem::take(&mut *out.data.borrow_mut());
    Ok(())
}

/// The sealed native path. `true` when it ran to completion and committed;
/// `false` when it does not apply (not sealed, signature mismatch, fuel
/// armed) or faulted — the caller then runs [`sequential`], which yields the
/// same words or raises the condition.
#[cfg(feature = "jit")]
fn try_sealed(
    kind: Bulk,
    name: &str,
    live: &LispVal,
    arr: &Shared<crate::TypedArrayObj>,
    chunk: Option<usize>,
    env: &Shared<Environment>,
) -> bool {
    use crate::jit::Ty;
    // A metered (fuel-budgeted) call must run where the budget is charged.
    if crate::evaluator::core::kernel_fuel_remaining().is_some() {
        return false;
    }
    // A later untyped redefinition shadows the typed registry entry.
    if !matches!(live, LispVal::Native(_)) {
        return false;
    }
    let elem_ty = match arr.elem {
        ElemTy::Int64 => Ty::Int64,
        ElemTy::Float64 => Ty::Float64,
        // A declared width (issue #821) rides the one-word-per-element
        // layout of int64: the word is the sized payload, so the bulk
        // runner's word path is exactly right.
        ElemTy::Sized(t) => Ty::Sized(t),
        // Packed storage (two elements per word) does not fit the one-word-
        // per-element bulk runner; the sequential path handles it (#425).
        ElemTy::Float32 => return false,
    };
    let want_param = match kind {
        Bulk::Map => elem_ty.clone(),
        Bulk::Fill => Ty::Int64,
    };
    env.jit_with_sealed(name, |k| {
        if k.params() != [want_param] || *k.ret() != elem_ty {
            return false;
        }
        let n = arr.len();
        // The result buffer is left uninitialized (no zeroing pass over a
        // possibly large array): the kernel writes every element on success,
        // and on a fault the buffer is dropped unread. It reuses the buffer
        // the previous bulk op on this thread replaced, when that is big
        // enough, so a per-frame op does not map and first-touch fresh pages
        // every time.
        let mut out = take_spare(n + 1);
        out.push(n as u64);
        let ran = {
            let data = arr.data.borrow();
            let src = match kind {
                Bulk::Map => Some(&data[1..]),
                Bulk::Fill => None,
            };
            k.run_bulk_uninit(src, &mut out.spare_capacity_mut()[..n], chunk)
                .is_ok()
        };
        if ran {
            // SAFETY: `run_bulk_uninit` returned `Ok`, so all `n` words after
            // the header are initialized, within the reserved capacity.
            unsafe { out.set_len(n + 1) };
            let old = std::mem::replace(&mut *arr.data.borrow_mut(), out);
            keep_spare(old);
        }
        ran
    })
    .unwrap_or(false)
}

/// Largest buffer (in words) kept between bulk ops: 8M words = 64 MiB.
#[cfg(feature = "jit")]
const SPARE_MAX_WORDS: usize = 8 * 1024 * 1024;

#[cfg(feature = "jit")]
thread_local! {
    /// The buffer the last sealed bulk op on this thread replaced, kept for
    /// the next one's result. Its contents are never read.
    static SPARE: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// An empty buffer with room for `words`: the spare when it is big enough
/// (and not more than twice too big, so a small op does not pin a huge
/// buffer as its array's storage), else a fresh allocation.
#[cfg(feature = "jit")]
fn take_spare(words: usize) -> Vec<u64> {
    SPARE.with(|s| {
        let mut spare = s.borrow_mut();
        let cap = spare.capacity();
        if cap >= words && cap <= words.saturating_mul(2) {
            let mut v = std::mem::take(&mut *spare);
            v.clear();
            v
        } else {
            Vec::with_capacity(words)
        }
    })
}

/// Keep `old` as the spare, if it is not too large to hold on to.
#[cfg(feature = "jit")]
fn keep_spare(old: Vec<u64>) {
    if old.capacity() <= SPARE_MAX_WORDS {
        SPARE.with(|s| *s.borrow_mut() = old);
    }
}
