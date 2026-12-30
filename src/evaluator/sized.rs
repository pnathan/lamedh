//! Arithmetic, comparison and bit operations on integers of a declared width
//! (issue #821), in one place for all widths. Every step is computed in
//! `i128`, which holds the exact result of one operation on any two values of
//! one type except the largest `u64` products; see [`step`].
//!
//! Types: operands of one sized type give that type. A plain `Number` beside a
//! sized operand takes its type when it is in range and is a range error
//! otherwise. Two different sized types, a float or a character are a type
//! error. All operands are checked before anything is computed, so whether an
//! operation is an error does not depend on their order.

use super::builtins_core::math_op_name;
use super::*;
use crate::sized::IntTy;

/// True when any argument is a sized integer.
#[inline]
pub(super) fn any_sized(args: &[LispVal]) -> bool {
    args.iter()
        .any(|a| matches!(a, LispVal::Sized(_) | LispVal::U64(_)))
}

fn division_by_zero() -> LispError {
    LispError::native(
        crate::ConditionClass::ArithmeticError,
        "Division by zero".to_string(),
    )
}

/// The one sized type among `args`; two different ones are a type error. The
/// callers have seen a sized operand ([`any_sized`]).
fn sized_type_of(args: &[LispVal], ctx: &str) -> Result<IntTy, LispError> {
    let mut found: Option<IntTy> = None;
    for (ty, _) in args.iter().filter_map(LispVal::as_sized) {
        match found {
            Some(t) if t != ty => {
                return Err(crate::type_error(format!(
                    "{ctx}: cannot mix {} and {}",
                    t.name(),
                    ty.name()
                )));
            }
            _ => found = Some(ty),
        }
    }
    found.ok_or_else(|| crate::type_error(format!("{ctx}: expected a sized integer")))
}

/// The integer in `arg`, a value of type `ty` or a plain `Number`.
fn integer_of(arg: &LispVal, ty: IntTy, ctx: &str) -> Result<i128, LispError> {
    match (arg, arg.as_sized()) {
        (_, Some((t, v))) if t == ty => Ok(ty.value_of(v)),
        (LispVal::Number(n), _) => Ok(i128::from(*n)),
        _ => Err(crate::type_error(format!(
            "{ctx}: expected an integer of type {}, got {}",
            ty.name(),
            err_val(arg)
        ))),
    }
}

/// The type of an operation and its operands as integers of that type.
fn operands(args: &[LispVal], ctx: &str) -> Result<(IntTy, Vec<i128>), LispError> {
    let ty = sized_type_of(args, ctx)?;
    let vals = args
        .iter()
        .map(|a| integer_of(a, ty, ctx))
        .collect::<Result<Vec<i128>, LispError>>()?;
    match vals.iter().find(|v| !ty.contains(**v)) {
        Some(v) => Err(LispError::native(
            crate::ConditionClass::RangeError,
            format!(
                "{ctx}: {v} is out of range for {} ({}..={})",
                ty.name(),
                ty.min(),
                ty.max()
            ),
        )),
        None => Ok((ty, vals)),
    }
}

/// The value of type `ty` with the low bits of `exact`; sets `OVERFLOW` when
/// that is not `exact`.
fn finish(env: &Shared<Environment>, ty: IntTy, exact: i128) -> LispVal {
    if !ty.contains(exact) {
        env.set_flag("OVERFLOW");
    }
    ty.wrap(exact)
}

/// One step of a fold over operands, wrapped to `ty`, as `+`, `-` and `*` do
/// for a `Number`: a step that overflows sets the flag even when a later one
/// brings the result back into range. Only a `u64` product can exceed `i128`;
/// `wrapping_mul` keeps its low bits and such a product never fits `u64`.
fn step(env: &Shared<Environment>, ty: IntTy, (exact, exceeds_i128): (i128, bool)) -> i128 {
    if exceeds_i128 || !ty.contains(exact) {
        env.set_flag("OVERFLOW");
    }
    ty.wrap(exact).sized_value()
}

/// The `to-T`, `wrap-T`, `saturate-T` and `integer-type` builtins.
pub(super) fn apply_conv_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::IntConvert(kind, target) => {
            let name = || format!("{}-{}", kind.name(), target.suffix().to_uppercase());
            let [arg] = args else {
                return Err(crate::argument_count_error(format!(
                    "{} requires exactly one argument",
                    name()
                )));
            };
            let v = match arg {
                LispVal::Number(n) => i128::from(*n),
                LispVal::Sized(_) | LispVal::U64(_) => arg.sized_value(),
                other => {
                    return Err(crate::type_error(format!(
                        "{}: expected an integer, got {}",
                        name(),
                        err_val(other)
                    )));
                }
            };
            crate::sized::convert_int(*kind, *target, v)
                .map_err(|msg| LispError::native(crate::ConditionClass::RangeError, msg))
        }
        BuiltinFunc::IntegerType => match args {
            [LispVal::Number(_)] => Ok(LispVal::Symbol(env.intern_symbol("S64"))),
            [arg] => Ok(match arg.as_sized() {
                Some((ty, _)) => LispVal::Symbol(env.intern_symbol(ty.name())),
                None => LispVal::Nil,
            }),
            _ => Err(crate::argument_count_error(
                "integer-type requires exactly one argument".to_string(),
            )),
        },
        _ => Err(LispError::Generic("Not a sized conversion".to_string())),
    }
}

/// `+ - * /` when an operand is sized.
pub(super) fn sized_math_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (ty, vals) = operands(args, math_op_name(op))?;
    let fold = |init: i128, vals: &[i128], f: fn(i128, i128) -> (i128, bool)| {
        let total = vals.iter().fold(init, |acc, v| step(env, ty, f(acc, *v)));
        Ok(ty.wrap(total))
    };
    match op {
        BuiltinFunc::Plus => fold(0, &vals, i128::overflowing_add),
        BuiltinFunc::Minus if vals.len() == 1 => Ok(finish(env, ty, -vals[0])),
        BuiltinFunc::Minus => fold(vals[0], &vals[1..], i128::overflowing_sub),
        BuiltinFunc::Multiply => fold(1, &vals, i128::overflowing_mul),
        BuiltinFunc::Divide => match vals[..] {
            [_, 0] => Err(division_by_zero()),
            [x, y] => Ok(finish(env, ty, x / y)),
            _ => Err(crate::argument_count_error(
                "/ requires exactly two arguments".to_string(),
            )),
        },
        _ => Err(LispError::Generic("Not a math operation".to_string())),
    }
}

/// `add1` and `sub1` of a sized integer.
pub(super) fn sized_step(env: &Shared<Environment>, value: &LispVal, by: i128) -> LispVal {
    match value.as_sized() {
        Some((ty, v)) => finish(env, ty, ty.value_of(v) + by),
        None => value.clone(),
    }
}

/// `signum` of a sized integer, in its type.
pub(super) fn sized_signum(value: &LispVal) -> LispVal {
    match value.as_sized() {
        Some((ty, v)) => ty.wrap(ty.value_of(v).signum()),
        None => value.clone(),
    }
}

/// `remainder` (`euclid` false) and `mod` of two operands, one of them sized.
pub(super) fn sized_rem_op(
    euclid: bool,
    args: &[LispVal],
    ctx: &str,
) -> Result<LispVal, LispError> {
    let (ty, vals) = operands(args, ctx)?;
    match vals[..] {
        [_, 0] => Err(division_by_zero()),
        [x, y] if euclid => Ok(ty.wrap(x.rem_euclid(y))),
        [x, y] => Ok(ty.wrap(x % y)),
        _ => Err(crate::argument_count_error(format!(
            "{ctx} requires exactly two arguments"
        ))),
    }
}

/// `<`, `>` and `=` when an operand is sized. A plain `Number` is compared by
/// value even when it is out of range of the type: the answer is exact, so
/// `(< 1u8 300)` is T.
pub(super) fn sized_compare(
    args: &[LispVal],
    env: &Shared<Environment>,
    ctx: &str,
    want: std::cmp::Ordering,
) -> Result<LispVal, LispError> {
    let ty = sized_type_of(args, ctx)?;
    let vals = args
        .iter()
        .map(|a| integer_of(a, ty, ctx))
        .collect::<Result<Vec<i128>, LispError>>()?;
    Ok(if vals.windows(2).all(|w| w[0].cmp(&w[1]) == want) {
        LispVal::Symbol(env.intern_symbol("T"))
    } else {
        LispVal::Nil
    })
}

/// `logand`, `logior` and `logxor` when an operand is sized.
pub(super) fn sized_bitwise_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    ctx: &str,
) -> Result<LispVal, LispError> {
    let (ty, vals) = operands(args, ctx)?;
    let vals = vals.into_iter();
    let result = match op {
        BuiltinFunc::Logand => vals.fold(-1, |acc, v| acc & v),
        BuiltinFunc::Logor => vals.fold(0, |acc, v| acc | v),
        BuiltinFunc::Logxor => vals.fold(0, |acc, v| acc ^ v),
        _ => return Err(LispError::Generic("Not a bitwise operation".to_string())),
    };
    Ok(ty.wrap(result))
}

/// `leftshift` and `ash` of a sized value by a plain `Number`. A negative count
/// shifts right, with the sign for a signed type. A left shift wraps and sets
/// `OVERFLOW` when the exact result does not fit.
pub(super) fn sized_shift(
    value: &LispVal,
    count: &LispVal,
    env: &Shared<Environment>,
    ctx: &str,
) -> Result<LispVal, LispError> {
    let (Some((ty, v)), LispVal::Number(count)) = (value.as_sized(), count) else {
        return Err(crate::type_error(format!(
            "{ctx}: expected an integer and a plain integer count, got {} and {}",
            err_val(value),
            err_val(count)
        )));
    };
    let v = ty.value_of(v);
    // At 64 every bit of any type is out, so a larger count changes nothing;
    // the bound also keeps the exact left shift inside `i128`, except for a
    // `u64` shifted by 64, whose bits land beyond the sign.
    let places = count.unsigned_abs().min(64) as u32;
    if *count < 0 {
        return Ok(ty.wrap(v >> places));
    }
    let wrapped = ty.wrap(v << places);
    if v != 0 && (places == 64 || !ty.contains(v << places)) {
        env.set_flag("OVERFLOW");
    }
    Ok(wrapped)
}

/// `lognot` of a sized integer.
pub(super) fn sized_lognot(value: &LispVal) -> LispVal {
    match value.as_sized() {
        Some((ty, v)) => ty.wrap(!ty.value_of(v)),
        None => value.clone(),
    }
}

/// `rot` of a sized value, within its width, by a plain `Number`.
pub(super) fn sized_rot(value: &LispVal, count: &LispVal) -> Result<LispVal, LispError> {
    let (Some((ty, v)), LispVal::Number(count)) = (value.as_sized(), count) else {
        return Err(crate::type_error(format!(
            "ROT: expected an integer and a plain integer count, got {} and {}",
            err_val(value),
            err_val(count)
        )));
    };
    let bits = i128::from(ty.bits());
    let places = i128::from(*count).rem_euclid(bits);
    let pattern = ty.value_of(v).rem_euclid(1 << bits);
    Ok(ty.wrap((pattern << places) | (pattern >> (bits - places))))
}
