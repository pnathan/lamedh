use super::*;
use crate::ordered::OrderedMap;
#[inline(never)]
pub(super) fn apply_apply(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (func, values) = spread_apply(args, env)?;
    match &func {
        LispVal::Macro(m) => {
            let expanded = expand_macro(m, &values, env)?;
            super::expand::eval(&expanded, env)
        }
        _ => apply(&func, &values, env),
    }
}

/// The function and the arguments of an `APPLY` call.
///
/// CL-style spread: `(apply f a b '(c d))` calls `(f a b c d)`. The last
/// argument must be a proper list; any arguments between the function and
/// that list are prepended to it (issue #245).
pub(super) fn spread_apply(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<(LispVal, Vec<LispVal>), LispError> {
    if args.len() < 2 {
        return Err(crate::argument_count_error(
            "APPLY requires a function and an argument list".to_string(),
        ));
    }
    let arg_list = &args[args.len() - 1];
    let func = function_designator(&args[0], env)?;
    super::prices::charge_elements(arg_list)?;
    let mut values: Vec<LispVal> = args[1..args.len() - 1].to_vec();
    match list_to_vec_ctx(arg_list, "APPLY") {
        Ok(vec) => values.extend(vec),
        Err(_) => {
            return Err(crate::type_error(format!(
                "APPLY: last argument must be a proper list, got {}",
                err_val(arg_list)
            )));
        }
    }
    Ok((func, values))
}

pub(super) fn math_op_name(op: &BuiltinFunc) -> &'static str {
    match op {
        BuiltinFunc::Plus => "+",
        BuiltinFunc::Minus => "-",
        BuiltinFunc::Multiply => "*",
        BuiltinFunc::Divide => "/",
        _ => "math",
    }
}

/// `+ - * /` when some operand is a `float32` and none is a `float64`
/// (issue #425): the float64 arm of [`apply_math_op`] with `f32` in place of
/// `f64`, so the operation order — and therefore every rounding — is the
/// same shape, each step rounding to `f32`. An integer operand converts with
/// `i64 as f32` (one rounding, ties to even), exactly as the typed tiers'
/// `IntToF32` does.
#[inline(never)]
fn apply_math_op_f32(op: &BuiltinFunc, args: &[LispVal]) -> Result<LispVal, LispError> {
    let floats = args
        .iter()
        .map(|arg| match arg {
            LispVal::Number(n) => Ok(*n as f32),
            LispVal::Char(b) => Ok(u32::from(*b) as f32),
            LispVal::Float32(f) => Ok(*f),
            other => Err(crate::type_error(format!(
                "{}: expected a number, got {}",
                math_op_name(op),
                err_val(other)
            ))),
        })
        .collect::<Result<smallvec::SmallVec<[f32; 8]>, LispError>>()?;
    match op {
        BuiltinFunc::Plus => Ok(LispVal::Float32(floats.iter().sum())),
        BuiltinFunc::Minus => match floats.len() {
            0 => Err(crate::argument_count_error(
                "- requires at least one argument".to_string(),
            )),
            1 => Ok(LispVal::Float32(-floats[0])),
            // Left fold ((a - b) - c), matching the integer path and the
            // typed tiers' nested binary lowering (issue #804): float
            // addition is not associative, so a - (b + c) can differ.
            _ => Ok(LispVal::Float32(
                floats[1..].iter().fold(floats[0], |acc, x| acc - x),
            )),
        },
        BuiltinFunc::Multiply => Ok(LispVal::Float32(floats.iter().product())),
        BuiltinFunc::Divide => {
            if floats.len() != 2 {
                return Err(crate::argument_count_error(
                    "/ requires exactly two arguments".to_string(),
                ));
            }
            Ok(LispVal::Float32(floats[0] / floats[1]))
        }
        _ => Err(LispError::Generic("Not a math operation".to_string())),
    }
}

pub(super) fn is_truthy(val: &LispVal) -> bool {
    !matches!(val, LispVal::Nil)
}

#[inline(never)]
pub(super) fn apply_math_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // Any sized operand (issue #821): the whole operation runs in that
    // width, computed exactly in i128 — see sized.rs.
    if super::sized::any_sized(args) {
        return super::sized::sized_math_op(op, args, env);
    }
    // If any argument is a float64, promote all to float64 arithmetic (a
    // float32 widens exactly). Otherwise, if any is a float32, the whole
    // operation is float32 (issue #425): integers round to `f32` and every
    // step rounds to `f32` — see `apply_math_op_f32`.
    let has_float = args.iter().any(|a| matches!(a, LispVal::Float(_)));
    if !has_float && args.iter().any(|a| matches!(a, LispVal::Float32(_))) {
        return apply_math_op_f32(op, args);
    }
    if has_float {
        // Validate first (same first-bad-operand error as before), then fold
        // straight over the arguments: no intermediate buffer. The folds are
        // the same `Iterator::sum`/`product` calls over the same f64 sequence,
        // so results are bit-identical to the former collect-then-fold.
        #[inline]
        fn as_f64(arg: &LispVal) -> Option<f64> {
            match arg {
                LispVal::Number(n) => Some(*n as f64),
                LispVal::Char(b) => Some(u32::from(*b) as f64),
                LispVal::Float(f) => Some(*f),
                LispVal::Float32(f) => Some(f64::from(*f)),
                _ => None,
            }
        }
        if let Some(other) = args.iter().find(|a| as_f64(a).is_none()) {
            return Err(crate::type_error(format!(
                "{}: expected a number, got {}",
                math_op_name(op),
                err_val(other)
            )));
        }
        let floats = || args.iter().map(|a| as_f64(a).unwrap_or(0.0));
        return match op {
            BuiltinFunc::Plus => Ok(LispVal::Float(floats().sum())),
            BuiltinFunc::Minus => match args.len() {
                0 => Err(crate::argument_count_error(
                    "- requires at least one argument".to_string(),
                )),
                1 => Ok(LispVal::Float(-as_f64(&args[0]).unwrap_or(0.0))),
                // Left fold ((a - b) - c), not a - (b + c) (issue #804).
                _ => Ok(LispVal::Float(
                    floats()
                        .skip(1)
                        .fold(as_f64(&args[0]).unwrap_or(0.0), |acc, x| acc - x),
                )),
            },
            BuiltinFunc::Multiply => Ok(LispVal::Float(floats().product())),
            BuiltinFunc::Divide => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "/ requires exactly two arguments".to_string(),
                    ));
                }
                // IEEE 754 semantics: float division by zero yields ±inf (or
                // NaN for 0.0/0.0) rather than an error — the printer and
                // reader both round-trip inf/NaN (issue #245). Integer
                // division by zero below remains an error.
                Ok(LispVal::Float(
                    as_f64(&args[0]).unwrap_or(0.0) / as_f64(&args[1]).unwrap_or(0.0),
                ))
            }
            _ => Err(LispError::Generic("Not a math operation".to_string())),
        };
    }

    // Integer path: fold directly over the arguments without materialising an
    // intermediate `Vec<i64>`. Arithmetic runs in every loop body, so avoiding
    // a per-call allocation here is a measurable hot-path win.
    let as_int = |arg: &LispVal| -> Result<i64, LispError> {
        match arg {
            LispVal::Number(n) => Ok(*n),
            LispVal::Char(b) => Ok(i64::from(u32::from(*b))),
            other => Err(crate::type_error(format!(
                "{}: expected a number, got {}",
                math_op_name(op),
                err_val(other)
            ))),
        }
    };

    match op {
        BuiltinFunc::Plus => {
            let mut result = 0i64;
            for arg in args {
                let num = as_int(arg)?;
                match result.checked_add(num) {
                    Some(v) => result = v,
                    None => {
                        env.set_flag("OVERFLOW");
                        result = result.wrapping_add(num);
                    }
                }
            }
            Ok(LispVal::Number(result))
        }
        BuiltinFunc::Minus => {
            if args.is_empty() {
                return Err(crate::argument_count_error(
                    "- requires at least one argument".to_string(),
                ));
            }
            let first = as_int(&args[0])?;
            if args.len() == 1 {
                match first.checked_neg() {
                    Some(v) => Ok(LispVal::Number(v)),
                    None => {
                        env.set_flag("OVERFLOW");
                        Ok(LispVal::Number(first.wrapping_neg()))
                    }
                }
            } else {
                let mut result = first;
                for arg in &args[1..] {
                    let num = as_int(arg)?;
                    match result.checked_sub(num) {
                        Some(v) => result = v,
                        None => {
                            env.set_flag("OVERFLOW");
                            result = result.wrapping_sub(num);
                        }
                    }
                }
                Ok(LispVal::Number(result))
            }
        }
        BuiltinFunc::Multiply => {
            let mut result = 1i64;
            for arg in args {
                let num = as_int(arg)?;
                match result.checked_mul(num) {
                    Some(v) => result = v,
                    None => {
                        env.set_flag("OVERFLOW");
                        result = result.wrapping_mul(num);
                    }
                }
            }
            Ok(LispVal::Number(result))
        }
        BuiltinFunc::Divide => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "/ requires exactly two arguments".to_string(),
                ));
            }
            let x = as_int(&args[0])?;
            let y = as_int(&args[1])?;
            if y == 0 {
                return Err(LispError::native(
                    crate::ConditionClass::ArithmeticError,
                    "Division by zero".to_string(),
                ));
            }
            // Check for i64::MIN / -1 overflow
            if x == i64::MIN && y == -1 {
                env.set_flag("OVERFLOW");
                Ok(LispVal::Number(x.wrapping_div(y)))
            } else {
                Ok(LispVal::Number(x / y))
            }
        }
        _ => Err(LispError::Generic("Not a math operation".to_string())),
    }
}

#[inline(never)]
pub(super) fn apply_list_op(op: &BuiltinFunc, args: &[LispVal]) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Car => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "car requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Cons(cell2) => {
                    let car = &cell2.car;
                    Ok(car.clone())
                }
                LispVal::Nil => Ok(LispVal::Nil),
                other => Err(crate::type_error(format!(
                    "CAR: expected a list, got {}",
                    err_val(other)
                ))),
            }
        }
        BuiltinFunc::Cdr => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "cdr requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Cons(cell1) => {
                    let cdr = &cell1.cdr;
                    Ok(cdr.clone())
                }
                LispVal::Nil => Ok(LispVal::Nil),
                other => Err(crate::type_error(format!(
                    "CDR: expected a list, got {}",
                    err_val(other)
                ))),
            }
        }
        BuiltinFunc::Cons => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "cons requires exactly two arguments".to_string(),
                ));
            }
            Ok(LispVal::cons(args[0].clone(), args[1].clone()))
        }
        _ => Err(LispError::Generic("Not a list operation".to_string())),
    }
}

#[inline(never)]
pub(super) fn apply_string_op(op: &BuiltinFunc, args: &[LispVal]) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Concat => {
            // A Char argument appends its whole scalar value (#818); anything
            // else is a string or an error.
            let mut total = 0usize;
            for arg in args {
                match arg {
                    LispVal::String(s) => total += s.len(),
                    LispVal::Char(c) => total += c.len_utf8(),
                    other => {
                        return Err(crate::type_error(format!(
                            "CONCAT: expected strings, got {}",
                            err_val(other)
                        )));
                    }
                }
            }
            let mut result = String::with_capacity(total);
            let mut ascii = true;
            for arg in args {
                match arg {
                    LispVal::String(s) => {
                        result.push_str(s);
                        ascii &= s.is_ascii();
                    }
                    LispVal::Char(c) => {
                        result.push(*c);
                        ascii &= c.is_ascii();
                    }
                    _ => unreachable!("validated above"),
                }
            }
            // The parts say whether the whole is ASCII; no scan of the text.
            Ok(LispVal::String(Shared::new(
                crate::lispstr::LispStr::with_ascii_flag(result, ascii),
            )))
        }
        BuiltinFunc::Index => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "index requires exactly two arguments".to_string(),
                ));
            }
            let s = if let LispVal::String(s) = &args[0] {
                s
            } else {
                return Err(crate::type_error(format!(
                    "INDEX: expected a string as its first argument, got {}",
                    err_val(&args[0])
                )));
            };
            let i = if let LispVal::Number(n) = &args[1] {
                *n as usize
            } else {
                return Err(crate::type_error(format!(
                    "INDEX: expected a number as its second argument, got {}",
                    err_val(&args[1])
                )));
            };
            if let Some(ch) = i.checked_add(1).and_then(|j| s.char_slice(i, j)) {
                Ok(LispVal::string(ch))
            } else {
                Err(LispError::native(
                    crate::ConditionClass::RangeError,
                    format!("INDEX: index {i} out of bounds (length {})", s.char_count()),
                ))
            }
        }
        _ => Err(LispError::Generic("Not a string operation".to_string())),
    }
}

/// Coerce a numeric `LispVal` (Number, Float or Float32) to `f64`; a
/// `float32` widens exactly.
pub(super) fn as_f64(v: &LispVal, ctx: &str) -> Result<f64, LispError> {
    match v {
        LispVal::Number(n) => Ok(*n as f64),
        LispVal::Char(b) => Ok(u32::from(*b) as f64),
        LispVal::Float(f) => Ok(*f),
        LispVal::Float32(f) => Ok(f64::from(*f)),
        // Only `float` takes a sized integer: it is the explicit conversion.
        v if ctx == "float" && v.as_sized().is_some() => Ok(v.sized_value() as f64),
        other => Err(crate::type_error(format!(
            "{}: expected a number, got {}",
            ctx.to_uppercase(),
            err_val(other)
        ))),
    }
}

/// Exact ordering of an integer against a float (issue #516): no rounding of
/// the integer through `f64`. `None` when the float is NaN (unordered).
pub(crate) fn cmp_int_float(i: i64, f: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    const TWO_63: f64 = 9_223_372_036_854_775_808.0;
    if f.is_nan() {
        None
    } else if f >= TWO_63 {
        Some(Ordering::Less)
    } else if f < -TWO_63 {
        Some(Ordering::Greater)
    } else {
        // In range: the truncation is exact. A nonzero fractional part breaks
        // a tie on the integer part (`-0.0` has fraction `-0.0 == 0.0`).
        let t = f.trunc();
        let frac = f - t;
        Some(i.cmp(&(t as i64)).then(if frac > 0.0 {
            Ordering::Less
        } else if frac < 0.0 {
            Ordering::Greater
        } else {
            Ordering::Equal
        }))
    }
}

/// Exact numeric ordering of two values (`Number`, `Char`, `Float`); `None`
/// when unordered (a NaN is involved). Non-numeric operands are an error
/// labelled with `ctx`.
pub(super) fn cmp_numeric(
    a: &LispVal,
    b: &LispVal,
    ctx: &str,
) -> Result<Option<std::cmp::Ordering>, LispError> {
    let int = |v: &LispVal| match v {
        LispVal::Number(n) => Some(*n),
        LispVal::Char(c) => Some(i64::from(u32::from(*c))),
        _ => None,
    };
    // A float32 compares as its exact float64 widening (issue #425).
    let widen = |v: &LispVal| match v {
        LispVal::Float32(f) => Some(LispVal::Float(f64::from(*f))),
        _ => None,
    };
    let (wa, wb) = (widen(a), widen(b));
    let (a, b) = (wa.as_ref().unwrap_or(a), wb.as_ref().unwrap_or(b));
    Ok(match (a, b) {
        (LispVal::Float(x), LispVal::Float(y)) => x.partial_cmp(y),
        (LispVal::Float(x), _) => match int(b) {
            Some(y) => cmp_int_float(y, *x).map(std::cmp::Ordering::reverse),
            None => return as_f64(b, ctx).map(|_| None),
        },
        (_, LispVal::Float(y)) => match int(a) {
            Some(x) => cmp_int_float(x, *y),
            None => return as_f64(a, ctx).map(|_| None),
        },
        _ => match (int(a), int(b)) {
            (Some(x), Some(y)) => Some(x.cmp(&y)),
            (None, _) => return as_f64(a, ctx).map(|_| None),
            (_, None) => return as_f64(b, ctx).map(|_| None),
        },
    })
}

/// Math library builtins implemented in Rust (issue #148).
///
/// Transcendentals (`sqrt`/`sin`/`cos`/`tan`/`log`/`exp`) accept any number and
/// return an `f64`. Rounding (`floor`/`ceiling`/`round`/`truncate`) accepts any
/// number and returns an `i64`. Integer ops (`gcd`/`lcm`/`isqrt`) require
/// integers; `signum` preserves the input's int/float kind.
#[inline(never)]
pub(super) fn apply_math_lib(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // float32 in, float32 out (issue #425): a float-valued intrinsic on a
    // float32 argument computes in float64 on the exact widening and rounds
    // the result once to `f32` (for `sqrt` that is exactly the IEEE `f32`
    // square root; the transcendentals get a faithfully rounded `f32`).
    // Every typed tier lowers these the same way. Two-argument `log` is
    // float32 only when no operand is a float64.
    let f32_args = args.iter().any(|a| matches!(a, LispVal::Float32(_)))
        && !args.iter().any(|a| matches!(a, LispVal::Float(_)));
    if f32_args
        && matches!(
            op,
            BuiltinFunc::Sqrt
                | BuiltinFunc::Sin
                | BuiltinFunc::Cos
                | BuiltinFunc::Tan
                | BuiltinFunc::Exp
                | BuiltinFunc::Log
        )
    {
        let wide = apply_math_lib_f64(op, args, env)?;
        return match wide {
            LispVal::Float(f) => Ok(LispVal::Float32(f as f32)),
            other => Ok(other),
        };
    }
    apply_math_lib_f64(op, args, env)
}

#[inline(never)]
fn apply_math_lib_f64(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // gcd/lcm are variadic in spirit but we keep them binary here; the rest are unary.
    let want = |n: usize, name: &str| -> Result<(), LispError> {
        if args.len() != n {
            Err(crate::argument_count_error(format!(
                "{name} requires exactly {n} argument(s)"
            )))
        } else {
            Ok(())
        }
    };
    match op {
        BuiltinFunc::Sqrt => {
            want(1, "sqrt")?;
            Ok(LispVal::Float(as_f64(&args[0], "sqrt")?.sqrt()))
        }
        BuiltinFunc::Float => {
            // Int -> float conversion; identity on a float. `as_f64` accepts
            // both, so this is just "reinterpret the number as float64".
            want(1, "float")?;
            Ok(LispVal::Float(as_f64(&args[0], "float")?))
        }
        BuiltinFunc::Float32 => {
            // Round to the nearest `f32`, ties to even: `f64 as f32` for a
            // float64, and a single `i64 as f32` rounding for an integer
            // (not via f64, which could round twice).
            want(1, "float32")?;
            match &args[0] {
                LispVal::Float32(f) => Ok(LispVal::Float32(*f)),
                LispVal::Float(f) => Ok(LispVal::Float32(*f as f32)),
                LispVal::Number(n) => Ok(LispVal::Float32(*n as f32)),
                LispVal::Char(b) => Ok(LispVal::Float32(u32::from(*b) as f32)),
                v if v.as_sized().is_some() => Ok(LispVal::Float32(v.sized_value() as f32)),
                other => Err(crate::type_error(format!(
                    "FLOAT32: expected a number, got {}",
                    err_val(other)
                ))),
            }
        }
        BuiltinFunc::Sin => {
            want(1, "sin")?;
            Ok(LispVal::Float(as_f64(&args[0], "sin")?.sin()))
        }
        BuiltinFunc::Cos => {
            want(1, "cos")?;
            Ok(LispVal::Float(as_f64(&args[0], "cos")?.cos()))
        }
        BuiltinFunc::Tan => {
            want(1, "tan")?;
            Ok(LispVal::Float(as_f64(&args[0], "tan")?.tan()))
        }
        BuiltinFunc::Exp => {
            want(1, "exp")?;
            Ok(LispVal::Float(as_f64(&args[0], "exp")?.exp()))
        }
        BuiltinFunc::Log => {
            // (log x) -> natural log; (log x base) -> log base b
            match args.len() {
                1 => Ok(LispVal::Float(as_f64(&args[0], "log")?.ln())),
                2 => {
                    let x = as_f64(&args[0], "log")?;
                    let b = as_f64(&args[1], "log")?;
                    Ok(LispVal::Float(x.log(b)))
                }
                _ => Err(crate::argument_count_error(
                    "log takes 1 or 2 arguments".to_string(),
                )),
            }
        }
        BuiltinFunc::Floor => {
            want(1, "floor")?;
            Ok(LispVal::Number(as_f64(&args[0], "floor")?.floor() as i64))
        }
        BuiltinFunc::Ceiling => {
            want(1, "ceiling")?;
            Ok(LispVal::Number(as_f64(&args[0], "ceiling")?.ceil() as i64))
        }
        BuiltinFunc::Round => {
            want(1, "round")?;
            // Round half away from zero (Rust f64::round semantics).
            Ok(LispVal::Number(as_f64(&args[0], "round")?.round() as i64))
        }
        BuiltinFunc::Truncate => {
            want(1, "truncate")?;
            Ok(LispVal::Number(as_f64(&args[0], "truncate")?.trunc() as i64))
        }
        BuiltinFunc::Gcd => {
            // REGULARITY (0.3): variadic fold with the CL identities —
            // (gcd) = 0, (gcd a) = |a|.
            let mut acc: i64 = 0;
            for a in args {
                let LispVal::Number(n) = a else {
                    return Err(crate::type_error(format!(
                        "GCD: expected integers, got {}",
                        err_val(a)
                    )));
                };
                acc = gcd_i64(acc, *n, env);
            }
            Ok(LispVal::Number(acc.wrapping_abs()))
        }
        BuiltinFunc::Lcm => {
            // REGULARITY (0.3): variadic fold with the CL identities —
            // (lcm) = 1, (lcm a) = |a|; any zero makes the whole lcm 0.
            let mut acc: i64 = 1;
            for a in args {
                let LispVal::Number(n) = a else {
                    return Err(crate::type_error(format!(
                        "LCM: expected integers, got {}",
                        err_val(a)
                    )));
                };
                if *n == 0 || acc == 0 {
                    acc = 0;
                    continue;
                }
                let g = gcd_i64(acc, *n, env);
                let quotient = if g == 0 {
                    env.set_flag("OVERFLOW");
                    0
                } else {
                    match acc.checked_div(g) {
                        Some(v) => v,
                        None => {
                            env.set_flag("OVERFLOW");
                            acc.wrapping_div(g)
                        }
                    }
                };
                let product = match quotient.checked_mul(*n) {
                    Some(v) => v,
                    None => {
                        env.set_flag("OVERFLOW");
                        quotient.wrapping_mul(*n)
                    }
                };
                acc = match product.checked_abs() {
                    Some(v) => v,
                    None => {
                        env.set_flag("OVERFLOW");
                        product.wrapping_abs()
                    }
                };
            }
            Ok(LispVal::Number(acc))
        }
        BuiltinFunc::Isqrt => {
            want(1, "isqrt")?;
            match &args[0] {
                LispVal::Number(n) if *n >= 0 => {
                    // f64 seed, then correct: the conversion rounds above 2^53.
                    let mut r = (*n as f64).sqrt() as i64;
                    while r > 0 && r.checked_mul(r).is_none_or(|sq| sq > *n) {
                        r -= 1;
                    }
                    while (r + 1).checked_mul(r + 1).is_some_and(|sq| sq <= *n) {
                        r += 1;
                    }
                    Ok(LispVal::Number(r))
                }
                LispVal::Number(_) => Err(crate::number_error(
                    &args[0],
                    format!(
                        "ISQRT: expected a non-negative integer, got {}",
                        err_val(&args[0])
                    ),
                )),
                _ => Err(crate::type_error(format!(
                    "ISQRT: expected an integer, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Signum => {
            want(1, "signum")?;
            match &args[0] {
                LispVal::Number(n) => Ok(LispVal::Number(n.signum())),
                v if v.as_sized().is_some() => Ok(super::sized::sized_signum(v)),
                LispVal::Float(f) => Ok(LispVal::Float(if *f == 0.0 { 0.0 } else { f.signum() })),
                LispVal::Float32(f) => {
                    Ok(LispVal::Float32(if *f == 0.0 { 0.0 } else { f.signum() }))
                }
                _ => Err(crate::type_error(format!(
                    "SIGNUM: expected a number, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        _ => Err(LispError::Generic("Not a math operation".to_string())),
    }
}

/// Euclidean GCD on raw `i64` inputs. `i64::MIN.abs()` cannot be represented
/// in `i64` (its magnitude is `2^63`), so a checked-abs failure sets the
/// `OVERFLOW` flag and falls back to the wrapped (still-negative) value,
/// matching the checked/wrapping-plus-flag idiom used by `+`/`-`/`*`//`
/// above.
///
/// Post-fix behavior when an operand is `i64::MIN` (`OVERFLOW` is set in
/// every such case, since `|i64::MIN|` is unrepresentable):
///
/// - Mixed cases like `gcd(i64::MIN, 5)` run the Euclid loop with the
///   wrapped (negative) seed; the loop preserves the correct magnitude, and
///   the final sign normalization below negates a representable negative
///   result, so the *true* mathematical gcd is returned (`gcd(MIN, 5)` = 1,
///   `gcd(MIN, 6)` = 2).
/// - `gcd(i64::MIN, 0)` and `gcd(i64::MIN, i64::MIN)` mathematically equal
///   `2^63`, which is unrepresentable; they return the poisoned wrapped
///   value `i64::MIN` per the wrapping convention.
fn gcd_i64(mut a: i64, mut b: i64, env: &Shared<Environment>) -> i64 {
    let checked_abs_flagged = |n: i64, env: &Shared<Environment>| -> i64 {
        match n.checked_abs() {
            Some(v) => v,
            None => {
                env.set_flag("OVERFLOW");
                n.wrapping_abs()
            }
        }
    };
    a = checked_abs_flagged(a, env);
    b = checked_abs_flagged(b, env);
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    // A wrapped i64::MIN seed can leave a negative (correct-magnitude)
    // result. Normalize the sign when representable; i64::MIN itself (the
    // gcd(MIN, 0) / gcd(MIN, MIN) cases) stays as the poisoned wrapped value.
    if a < 0 && a != i64::MIN { -a } else { a }
}

/// Extract raw bytes from a byte-array LispVal (issue #818): a dense `u8`
/// typed array, or an ordinary array whose elements are bytes. Evaluator
/// arrays are heterogeneous, and `store` writes integers, chars or sized
/// integers, so an element is a `u8`, a `Char` OR an integer in 0..=255 —
/// otherwise numerically-assembled buffers (the normal way to build one)
/// would be rejected. Errors name the offending element and its index.
pub(super) fn get_byte_array(v: &LispVal, name: &str) -> Result<Vec<u8>, LispError> {
    match v {
        LispVal::TypedArray(a) if a.elem == crate::ElemTy::Sized(crate::sized::IntTy::U8) => {
            let data = a.data.borrow();
            Ok(data[1..1 + a.len()].iter().map(|w| *w as u8).collect())
        }
        LispVal::TypedArray(a) => Err(crate::type_error(format!(
            "{}: expected a u8 array, got a typed array of {}",
            name.to_uppercase(),
            a.elem
        ))),
        LispVal::Array(a) => {
            let items = a.borrow();
            let mut bytes = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                match item {
                    LispVal::Char(b) => match u8::try_from(*b as u32) {
                        Ok(byte) => bytes.push(byte),
                        Err(_) => {
                            return Err(LispError::Generic(format!(
                                "{}: element {i} is not a byte (u8 or integer 0-255), got {}",
                                name.to_uppercase(),
                                err_val(item)
                            )));
                        }
                    },
                    LispVal::Number(n) if (0..=255).contains(n) => bytes.push(*n as u8),
                    LispVal::Sized(_) => match item.as_sized() {
                        Some((crate::sized::IntTy::U8, n)) => bytes.push(n as u8),
                        _ => {
                            return Err(LispError::Generic(format!(
                                "{}: element {i} is not a byte (u8 or integer 0-255), got {}",
                                name.to_uppercase(),
                                err_val(item)
                            )));
                        }
                    },
                    other => {
                        return Err(LispError::Generic(format!(
                            "{}: element {i} is not a byte (u8 or integer 0-255), got {}",
                            name.to_uppercase(),
                            err_val(other)
                        )));
                    }
                }
            }
            Ok(bytes)
        }
        other => Err(crate::type_error(format!(
            "{}: expected an array of bytes (a u8 array), got {}",
            name.to_uppercase(),
            err_val(other)
        ))),
    }
}

/// (char-alphabetic-p* n), (char-numeric-p* n), (char-uppercase-p* n),
/// (char-lowercase-p* n) — Unicode character classes of the code point N,
/// via Rust's `char` methods (issue #519). Kernel-only for the same reason
/// as STRING-CASEFOLD*: Unicode property tables are Rust's domain. On ASCII
/// they agree exactly with the old A-Z/a-z/0-9 range checks. A non-scalar
/// code point (a surrogate, or beyond U+10FFFF) is in no class: NIL.
pub(super) fn apply_char_class(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (name, test): (&str, fn(char) -> bool) = match op {
        BuiltinFunc::CharAlphabetic => ("char-alphabetic-p*", char::is_alphabetic),
        BuiltinFunc::CharNumeric => ("char-numeric-p*", char::is_numeric),
        BuiltinFunc::CharUppercase => ("char-uppercase-p*", char::is_uppercase),
        BuiltinFunc::CharLowercase => ("char-lowercase-p*", char::is_lowercase),
        _ => unreachable!("apply_char_class called with {:?}", op),
    };
    match args {
        [LispVal::Number(n)] => {
            let hit = u32::try_from(*n)
                .ok()
                .and_then(char::from_u32)
                .is_some_and(test);
            Ok(if hit {
                LispVal::Symbol(env.intern_symbol("T"))
            } else {
                LispVal::Nil
            })
        }
        [other] => Err(crate::type_error(format!(
            "{}: expected an integer code point, got {}",
            name.to_uppercase(),
            err_val(other)
        ))),
        _ => Err(crate::argument_count_error(format!(
            "{name} requires exactly one argument"
        ))),
    }
}

/// String-operation kernel primitives (issue #147). These cannot be expressed
/// in pure Lisp; the convenience layer (split/join/trim/upcase/...) is built on
/// top of them in `lib/`.
#[inline(never)]
pub(super) fn apply_string_lib(op: &BuiltinFunc, args: &[LispVal]) -> Result<LispVal, LispError> {
    let require_one = |name: &str| -> Result<(), LispError> {
        if args.len() == 1 {
            Ok(())
        } else {
            Err(crate::argument_count_error(format!(
                "{name} requires exactly one argument"
            )))
        }
    };
    let get_str = |i: usize, name: &str| -> Result<&str, LispError> {
        match args.get(i) {
            Some(LispVal::String(s)) => Ok(s),
            Some(other) => Err(crate::type_error(format!(
                "{}: expected a string, got {}",
                name.to_uppercase(),
                err_val(other)
            ))),
            None => Err(crate::argument_count_error(format!(
                "{name} requires a string argument"
            ))),
        }
    };
    // The string payload itself, for the character-indexed operations that
    // need LispStr's O(1)-for-ASCII methods (#818).
    let get_lstr = |i: usize, name: &str| -> Result<&crate::lispstr::LispStr, LispError> {
        match args.get(i) {
            Some(LispVal::String(s)) => Ok(s),
            Some(other) => Err(crate::type_error(format!(
                "{}: expected a string, got {}",
                name.to_uppercase(),
                err_val(other)
            ))),
            None => Err(crate::argument_count_error(format!(
                "{name} requires a string argument"
            ))),
        }
    };
    match op {
        BuiltinFunc::StringLength => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "string-length* requires exactly one argument".to_string(),
                ));
            }
            Ok(LispVal::Number(
                get_lstr(0, "string-length*")?.char_count() as i64
            ))
        }
        BuiltinFunc::Substring => {
            // (substring s start [end]) — char indices, end exclusive, end
            // defaults to the string length. Clamped to valid bounds.
            if args.len() != 2 && args.len() != 3 {
                return Err(crate::argument_count_error(
                    "substring takes 2 or 3 arguments: (substring s start [end])".to_string(),
                ));
            }
            let s = get_lstr(0, "substring")?;
            let start = match &args[1] {
                LispVal::Number(n) if *n >= 0 => *n as usize,
                _ => {
                    return Err(crate::number_error(
                        &args[1],
                        format!(
                            "SUBSTRING: start must be a non-negative integer, got {}",
                            err_val(&args[1])
                        ),
                    ));
                }
            };
            let end = if args.len() == 3 {
                Some(match &args[2] {
                    LispVal::Number(n) if *n >= 0 => *n as usize,
                    _ => {
                        return Err(crate::number_error(
                            &args[2],
                            format!(
                                "SUBSTRING: end must be a non-negative integer, got {}",
                                err_val(&args[2])
                            ),
                        ));
                    }
                })
            } else {
                None
            };
            // The byte offset of character `i` of `tail`, None at or past its
            // end: O(1) for an ASCII string (#818).
            let nth_byte = |tail: &str, i: usize| -> Option<usize> {
                if s.is_ascii() {
                    (i < tail.len()).then_some(i)
                } else {
                    tail.char_indices().nth(i).map(|(byte, _)| byte)
                }
            };
            let (byte_start, byte_end) = match end {
                None => {
                    let byte_start = nth_byte(s, start).unwrap_or(s.len());
                    (byte_start, s.len())
                }
                Some(end) => {
                    // Scan only as far as the larger index: the second lookup
                    // starts from the first. None means the index is at or
                    // past the char length and clamps to the end of the string.
                    let (first, second) = if start <= end {
                        (start, end)
                    } else {
                        (end, start)
                    };
                    let first_byte = nth_byte(s, first);
                    let second_byte = if first == second {
                        first_byte
                    } else {
                        first_byte.and_then(|byte| {
                            nth_byte(&s[byte..], second - first).map(|more| byte + more)
                        })
                    };
                    let (start_byte, end_byte) = if start <= end {
                        (first_byte, second_byte)
                    } else {
                        (second_byte, first_byte)
                    };
                    if end_byte.is_some() && (start_byte.is_none() || start > end) {
                        return Err(crate::range_error(
                            "substring start must not exceed end".to_string(),
                        ));
                    }
                    (start_byte.unwrap_or(s.len()), end_byte.unwrap_or(s.len()))
                }
            };
            Ok(LispVal::string(&s[byte_start..byte_end]))
        }
        BuiltinFunc::CharCode => {
            // (char-code x) — code point of x, where x is a Char or a one-char string.
            require_one("char-code")?;
            match args.first() {
                Some(LispVal::Char(b)) => Ok(LispVal::Number(i64::from(u32::from(*b)))),
                _ => {
                    let s = get_str(0, "char-code")?;
                    match s.chars().next() {
                        Some(c) => Ok(LispVal::Number(c as i64)),
                        None => Err(crate::type_error(format!(
                            "CHAR-CODE: expected a non-empty string, got {}",
                            err_val(&LispVal::string(s))
                        ))),
                    }
                }
            }
        }
        BuiltinFunc::CodeChar => {
            // (code-char n) — the character for code point n.
            require_one("code-char")?;
            match args.first() {
                Some(LispVal::Number(n)) if *n >= 0 => u32::try_from(*n)
                    .ok()
                    .and_then(char::from_u32)
                    .map(LispVal::Char)
                    .ok_or_else(|| {
                        LispError::native(
                            crate::ConditionClass::RangeError,
                            format!(
                                "code-char: {n} is not a valid code point (0 to 1114111 without surrogates)"
                            ),
                        )
                    }),
                _ => Err(crate::number_error(
                    &args[0],
                    format!(
                        "CODE-CHAR: expected a non-negative integer, got {}",
                        err_val(&args[0])
                    ),
                )),
            }
        }
        BuiltinFunc::MakeChar => {
            // (make-char n) — create a Char value from integer code point n.
            require_one("make-char")?;
            match args.first() {
                Some(LispVal::Number(n)) if *n >= 0 => u32::try_from(*n)
                    .ok()
                    .and_then(char::from_u32)
                    .map(LispVal::Char)
                    .ok_or_else(|| {
                        LispError::native(
                            crate::ConditionClass::RangeError,
                            format!("make-char: {n} out of range 0 to 1114111 without surrogates"),
                        )
                    }),
                _ => Err(crate::number_error(
                    &args[0],
                    format!(
                        "MAKE-CHAR: expected a non-negative integer, got {}",
                        err_val(&args[0])
                    ),
                )),
            }
        }
        BuiltinFunc::StringToNumber => {
            // (string->number s) — parse as integer, else float, else NIL.
            require_one("string->number")?;
            let s = get_str(0, "string->number")?;
            let t = s.trim();
            if let Ok(n) = t.parse::<i64>() {
                Ok(LispVal::Number(n))
            } else if let Ok(f) = t.parse::<f64>() {
                Ok(LispVal::Float(f))
            } else if let Some(f) = parse_float32_token(t) {
                Ok(LispVal::Float32(f))
            } else if let Some(v) = crate::sized::parse_token(t).and_then(Result::ok) {
                Ok(v)
            } else {
                Ok(LispVal::Nil)
            }
        }
        BuiltinFunc::NumberToString => {
            require_one("number->string")?;
            match args.first() {
                Some(LispVal::Number(n)) => Ok(LispVal::string(n.to_string())),
                Some(LispVal::Float(f)) => Ok(LispVal::string(f.to_string())),
                // The readable `1.5f0` form, which `string->number` reads back.
                Some(v @ LispVal::Float32(_)) => Ok(LispVal::string(crate::printer::print(v))),
                // The readable `5s32` form, which `string->number` reads back.
                Some(v @ (LispVal::Sized(_) | LispVal::U64(_))) => {
                    Ok(LispVal::string(crate::printer::print(v)))
                }
                _ => Err(crate::type_error(format!(
                    "NUMBER->STRING: expected a number, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::StringCasefold => {
            // (string-casefold* s) — Unicode default-case-fold S (via Rust's
            // locale-independent `to_lowercase`); backs the case-insensitive
            // STRING-CI= family (issue #254). Kernel-only: Unicode case
            // tables are Rust's domain, not the Lisp layer's.
            require_one("string-casefold*")?;
            let s = get_str(0, "string-casefold*")?;
            Ok(LispVal::string(s.to_lowercase()))
        }
        BuiltinFunc::StringUpcase => {
            // (string-upcase* s) — Unicode full uppercase mapping of S
            // (issue #519): may lengthen the string ("straße" ->
            // "STRASSE"). Identical to ASCII uppercasing on ASCII input.
            require_one("string-upcase*")?;
            let s = get_str(0, "string-upcase*")?;
            Ok(LispVal::string(s.to_uppercase()))
        }
        BuiltinFunc::StringDowncase => {
            // (string-downcase* s) — Unicode full lowercase mapping of S
            // (issue #519), including the context-sensitive final sigma.
            require_one("string-downcase*")?;
            let s = get_str(0, "string-downcase*")?;
            Ok(LispVal::string(s.to_lowercase()))
        }
        BuiltinFunc::StringToList => {
            // (string->list* s) — the characters of S as a list of
            // one-character strings, in one pass (issue #510).
            require_one("string->list*")?;
            let s = get_str(0, "string->list*")?;
            Ok(vec_to_list(
                s.chars().map(|c| LispVal::string(c.to_string())).collect(),
            ))
        }
        BuiltinFunc::StringSplit => {
            // (string-split* s delim) — the fields of S between
            // non-overlapping, left-to-right occurrences of DELIM, empty
            // fields kept; an empty DELIM yields (S) (issue #510).
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "string-split* requires exactly two arguments".to_string(),
                ));
            }
            let s = get_str(0, "string-split*")?;
            let delim = get_str(1, "string-split*")?;
            if delim.is_empty() {
                return Ok(vec_to_list(vec![LispVal::string(s)]));
            }
            Ok(vec_to_list(
                s.split(delim)
                    .map(|field| LispVal::string(field.to_string()))
                    .collect(),
            ))
        }
        BuiltinFunc::StringJoin => {
            // (string-join* strs sep) — the strings of the list STRS joined
            // with SEP, in one pass (issue #510).
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "string-join* requires exactly two arguments".to_string(),
                ));
            }
            let sep = get_str(1, "string-join*")?;
            let items = list_to_vec_ctx(&args[0], "string-join*")?;
            let strs = items
                .iter()
                .map(|item| match item {
                    LispVal::String(s) => Ok(s.as_str()),
                    other => Err(crate::type_error(format!(
                        "STRING-JOIN*: expected a list of strings, got element {}",
                        err_val(other)
                    ))),
                })
                .collect::<Result<Vec<&str>, LispError>>()?;
            Ok(LispVal::string(strs.join(sep)))
        }
        BuiltinFunc::StringToUtf8 => {
            // (string->utf8* s) — exact UTF-8 bytes of S as a dense u8 array
            // (issue #818: a byte is a `u8`, not a Char; #254 / epic #253
            // made the byte vector the language-level surface).
            require_one("string->utf8*")?;
            let s = get_str(0, "string->utf8*")?;
            bytes_to_array(s.bytes().collect())
        }
        BuiltinFunc::Utf8ToString => {
            // (utf8->string* bytes) — validate BYTES (a u8 array, or an
            // ordinary array of bytes) as UTF-8 and return the decoded
            // String, or signal a descriptive error carrying the offending
            // byte offset (issue #254).
            require_one("utf8->string*")?;
            let bytes = get_byte_array(&args[0], "utf8->string*")?;
            match std::str::from_utf8(&bytes) {
                Ok(s) => Ok(LispVal::string(s.to_string())),
                Err(e) => Err(LispError::Generic(format!(
                    "UTF8->STRING: invalid UTF-8 at byte offset {} of {} ({}); use UTF8->STRING-LOSSY for replacement-character decoding",
                    e.valid_up_to(),
                    bytes.len(),
                    match e.error_len() {
                        Some(n) => format!("invalid {n}-byte sequence"),
                        None => "truncated sequence at end of input".to_string(),
                    }
                ))),
            }
        }
        BuiltinFunc::Utf8ToStringLossy => {
            // (utf8->string-lossy* bytes) — decode BYTES (a u8 array, or an
            // ordinary array of bytes) as UTF-8, substituting U+FFFD for
            // invalid sequences (issue #254).
            require_one("utf8->string-lossy*")?;
            let bytes = get_byte_array(&args[0], "utf8->string-lossy*")?;
            Ok(LispVal::string(
                String::from_utf8_lossy(&bytes).into_owned(),
            ))
        }
        BuiltinFunc::Prin1ToString => {
            require_one("prin1-to-string")?;
            match args.first() {
                // Readable representation (strings are quoted), via the printer.
                Some(v) => Ok(LispVal::string(crate::printer::print(v))),
                None => unreachable!("arity checked above"),
            }
        }
        BuiltinFunc::PrincToString => {
            require_one("princ-to-string")?;
            match args.first() {
                // Human representation: a top-level string yields its raw contents,
                // mirroring PRINC; everything else uses the printer.
                Some(LispVal::String(s)) => Ok(LispVal::String(s.clone())),
                Some(v) => Ok(LispVal::string(crate::printer::print(v))),
                None => unreachable!("arity checked above"),
            }
        }
        _ => Err(LispError::Generic("Not a string operation".to_string())),
    }
}

/// `(sort list comparator)` — stable, non-destructive sort (issue #144).
///
/// The comparator is a `lessp`-style strict-ordering predicate: it receives two
/// elements and returns non-NIL iff the first should come before the second.
/// Returns a freshly built list; the input is never mutated (consistent with
/// the deferred-mutation decision, see #114).
#[inline(never)]
pub(super) fn apply_sort(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if args.len() != 2 {
        return Err(crate::argument_count_error(
            "sort requires exactly two arguments: (sort list comparator)".to_string(),
        ));
    }
    let mut items = list_to_vec_ctx(&args[0], "SORT")?;
    // Resolve a symbol comparator to its function value, like funcall does.
    let cmp = match &args[1] {
        LispVal::Symbol(s) => env.get(&s.borrow().name).ok_or_else(|| {
            crate::unbound_error(format!("sort: comparator not found: {}", s.borrow().name))
        })?,
        other => other.clone(),
    };
    // Fast path (#726): the builtin `<`/`>` over integers is a total order the
    // comparator would compute anyway, so sort natively instead of paying a
    // full `apply` per comparison. Stable, like the general path, and an
    // equal pair keeps its order there too (neither `a<b` nor `b<a`).
    // Under a fuel budget each comparison is charged, so it takes the general path.
    if !super::core::kernel_fuel_armed()
        && let LispVal::Builtin(op @ (BuiltinFunc::Lessp | BuiltinFunc::Greaterp)) = &cmp
        && items.iter().all(|v| matches!(v, LispVal::Number(_)))
    {
        let key = |v: &LispVal| match v {
            LispVal::Number(n) => *n,
            _ => unreachable!("checked above: every item is a Number"),
        };
        if matches!(op, BuiltinFunc::Lessp) {
            items.sort_by_key(key);
        } else {
            items.sort_by_key(|v| std::cmp::Reverse(key(v)));
        }
        return Ok(vec_to_list(items));
    }
    merge_sort(&mut items, &mut |a, b| {
        super::core::charge_kernel_fuel()?;
        Ok(apply(&cmp, &[a.clone(), b.clone()], env)? != LispVal::Nil)
    })?;
    Ok(vec_to_list(items))
}

/// Sort `items`, stably, by the strict order `less`.
///
/// A comparator closure can observe which pairs are compared and in what
/// order, and pays for each call, so the algorithm is part of the language
/// (docs/fuel.md, "How `sort` compares"): the first `floor(n / 2)` items are
/// sorted, then the rest, then a merge asks `(less right left)` for the two
/// heads until one side is empty.
fn merge_sort(
    items: &mut [LispVal],
    less: &mut dyn FnMut(&LispVal, &LispVal) -> Result<bool, LispError>,
) -> Result<(), LispError> {
    let n = items.len();
    if n < 2 {
        return Ok(());
    }
    merge_sort(&mut items[..n / 2], less)?;
    merge_sort(&mut items[n / 2..], less)?;
    let (left, right) = items.split_at(n / 2);
    let mut merged = Vec::with_capacity(n);
    let (mut l, mut r) = (0, 0);
    while l < left.len() && r < right.len() {
        if less(&right[r], &left[l])? {
            merged.push(right[r].clone());
            r += 1;
        } else {
            merged.push(left[l].clone());
            l += 1;
        }
    }
    merged.extend_from_slice(&left[l..]);
    merged.extend_from_slice(&right[r..]);
    items.clone_from_slice(&merged);
    Ok(())
}

/// First-class error/condition value operations (LispVal::Error).
#[inline(never)]
pub(super) fn apply_error_value_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::MakeError => {
            // (make-error message [data]) — message is a string (any other value
            // is rendered); data defaults to NIL.
            if args.is_empty() {
                return Err(crate::argument_count_error(
                    "make-error requires a message".to_string(),
                ));
            }
            let message = match &args[0] {
                LispVal::String(s) => s.to_string(),
                other => crate::printer::print(other),
            };
            let data = args.get(1).cloned().unwrap_or(LispVal::Nil);
            Ok(LispVal::Error(Shared::new(crate::ErrorObj {
                message,
                data,
                class: Some(crate::ConditionClass::UserError),
            })))
        }
        BuiltinFunc::ErrorP => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "error-p requires exactly one argument".to_string(),
                ));
            }
            Ok(match &args[0] {
                LispVal::Error(_) => LispVal::Symbol(env.intern_symbol("T")),
                _ => LispVal::Nil,
            })
        }
        BuiltinFunc::ErrorMessage => match args.first() {
            Some(LispVal::Error(e)) => Ok(LispVal::string(e.message.clone())),
            // A record signalled with (error record): its printed form,
            // which is also what the top level shows (#815).
            Some(rec @ LispVal::Struct(_)) => Ok(LispVal::string(crate::printer::print(rec))),
            Some(other) => Err(crate::type_error(format!(
                "ERROR-MESSAGE: expected an error value, got {}",
                err_val(other)
            ))),
            None => Err(crate::argument_count_error(
                "error-message requires an error value".to_string(),
            )),
        },
        BuiltinFunc::ErrorData => match args.first() {
            Some(LispVal::Error(e)) => Ok(e.data.clone()),
            // A signalled record's data is the record itself (#815).
            Some(rec @ LispVal::Struct(_)) => Ok(rec.clone()),
            Some(other) => Err(crate::type_error(format!(
                "ERROR-DATA: expected an error value, got {}",
                err_val(other)
            ))),
            None => Err(crate::argument_count_error(
                "error-data requires an error value".to_string(),
            )),
        },
        BuiltinFunc::ErrorClass => match args.first() {
            // A signalled record has no class (#815).
            Some(LispVal::Struct(_)) => Ok(LispVal::Nil),
            Some(LispVal::Error(e)) => Ok(match e.class {
                Some(class) => LispVal::Symbol(env.intern_symbol(class.lisp_name())),
                None => LispVal::Nil,
            }),
            Some(other) => Err(LispError::native(
                crate::ConditionClass::TypeError,
                format!(
                    "ERROR-CLASS: expected an error value, got {}",
                    err_val(other)
                ),
            )),
            None => Err(LispError::native(
                crate::ConditionClass::TypeError,
                "error-class requires an error value".to_string(),
            )),
        },
        BuiltinFunc::MakeNativeError => {
            // ($make-native-error class-or-nil message) -> error value
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "$make-native-error requires a class and a message".to_string(),
                ));
            }
            let class = match &args[0] {
                LispVal::Nil => None,
                LispVal::Symbol(s) => crate::ConditionClass::from_lisp_name(&s.borrow().name),
                other => {
                    return Err(LispError::native(
                        crate::ConditionClass::TypeError,
                        format!(
                            "$MAKE-NATIVE-ERROR: expected a class name or nil, got {}",
                            err_val(other)
                        ),
                    ));
                }
            };
            let LispVal::String(message) = &args[1] else {
                return Err(crate::type_error(format!(
                    "$MAKE-NATIVE-ERROR: expected a string, got {}",
                    err_val(&args[1])
                )));
            };
            let message = message.to_string();
            Ok(LispVal::Error(Shared::new(crate::ErrorObj {
                message,
                data: LispVal::Nil,
                class,
            })))
        }
        _ => Err(LispError::Generic("Not an error operation".to_string())),
    }
}

#[inline(never)]
pub(super) fn apply_numeric_primitives(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        // REGULARITY (0.3): comparisons are variadic monotone chains like
        // `+`/`*` — (< a b c) means a < b AND b < c.
        BuiltinFunc::Lessp => {
            if args.len() < 2 {
                return Err(crate::argument_count_error(
                    "lessp requires at least 2 args".to_string(),
                ));
            }
            if super::sized::any_sized(args) {
                return super::sized::sized_compare(args, env, "lessp", std::cmp::Ordering::Less);
            }
            let mut ok = true;
            for w in args.windows(2) {
                // Integer fast path; exact (non-rounding) compare for any mix.
                let less = match (&w[0], &w[1]) {
                    (LispVal::Number(x), LispVal::Number(y)) => x < y,
                    (LispVal::Char(x), LispVal::Char(y)) => x < y,
                    _ => cmp_numeric(&w[0], &w[1], "lessp")? == Some(std::cmp::Ordering::Less),
                };
                if !less {
                    ok = false;
                    break;
                }
            }
            Ok(if ok {
                LispVal::Symbol(env.intern_symbol("T"))
            } else {
                LispVal::Nil
            })
        }
        BuiltinFunc::Greaterp => {
            if args.len() < 2 {
                return Err(crate::argument_count_error(
                    "greaterp requires at least 2 args".to_string(),
                ));
            }
            if super::sized::any_sized(args) {
                return super::sized::sized_compare(
                    args,
                    env,
                    "greaterp",
                    std::cmp::Ordering::Greater,
                );
            }
            let mut ok = true;
            for w in args.windows(2) {
                let greater = match (&w[0], &w[1]) {
                    (LispVal::Number(x), LispVal::Number(y)) => x > y,
                    (LispVal::Char(x), LispVal::Char(y)) => x > y,
                    _ => {
                        cmp_numeric(&w[0], &w[1], "greaterp")? == Some(std::cmp::Ordering::Greater)
                    }
                };
                if !greater {
                    ok = false;
                    break;
                }
            }
            Ok(if ok {
                LispVal::Symbol(env.intern_symbol("T"))
            } else {
                LispVal::Nil
            })
        }
        BuiltinFunc::Zerop => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "zerop requires 1 arg".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Number(x) => Ok(if *x == 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                // A sized integer is zero when its value is zero (issue #821).
                v @ (LispVal::Sized(_) | LispVal::U64(_)) => Ok(if v.sized_value() == 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                _ => Err(crate::type_error(format!(
                    "ZEROP: expected a number, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Remainder => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "remainder requires 2 args".to_string(),
                ));
            }
            if super::sized::any_sized(args) {
                return super::sized::sized_rem_op(false, args, "REMAINDER");
            }
            if let (LispVal::Number(x), LispVal::Number(y)) = (&args[0], &args[1]) {
                if *y == 0 {
                    return Err(LispError::native(
                        crate::ConditionClass::ArithmeticError,
                        "Division by zero".to_string(),
                    ));
                }
                // Check for i64::MIN % -1 overflow
                if *x == i64::MIN && *y == -1 {
                    env.set_flag("OVERFLOW");
                    Ok(LispVal::Number(x.wrapping_rem(*y)))
                } else {
                    Ok(LispVal::Number(x % y))
                }
            } else {
                Err(crate::type_error(format!(
                    "REMAINDER: expected numbers, got {} and {}",
                    err_val(&args[0]),
                    err_val(&args[1])
                )))
            }
        }
        BuiltinFunc::Expt => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "expt requires 2 args".to_string(),
                ));
            }
            match (&args[0], &args[1]) {
                (LispVal::Number(base), LispVal::Number(exp)) => {
                    if *exp < 0 {
                        // negative integer exponent → float result
                        return Ok(LispVal::Float(crate::jit::float_powi(*base as f64, *exp)));
                    }
                    if *exp > u32::MAX as i64 {
                        return Err(crate::arithmetic_error("exponent too large".to_string()));
                    }
                    base.checked_pow(*exp as u32)
                        .map(LispVal::Number)
                        .ok_or_else(|| {
                            LispError::native(
                                crate::ConditionClass::ArithmeticError,
                                "exponentiation overflow".to_string(),
                            )
                        })
                }
                (LispVal::Float(base), LispVal::Number(exp)) => {
                    Ok(LispVal::Float(crate::jit::float_powi(*base, *exp)))
                }
                (LispVal::Number(base), LispVal::Float(exp)) => {
                    Ok(LispVal::Float((*base as f64).powf(*exp)))
                }
                (LispVal::Float(base), LispVal::Float(exp)) => Ok(LispVal::Float(base.powf(*exp))),
                // float32 (issue #425): computed in float64 on the exact
                // widening, rounded once to `f32`, unless a float64 operand
                // makes the whole operation float64.
                (LispVal::Float32(base), LispVal::Number(exp)) => Ok(LispVal::Float32(
                    crate::jit::float_powi(f64::from(*base), *exp) as f32,
                )),
                (LispVal::Float32(base), LispVal::Float32(exp)) => Ok(LispVal::Float32(
                    f64::from(*base).powf(f64::from(*exp)) as f32,
                )),
                (LispVal::Number(base), LispVal::Float32(exp)) => {
                    Ok(LispVal::Float32((*base as f64).powf(f64::from(*exp)) as f32))
                }
                (LispVal::Float32(base), LispVal::Float(exp)) => {
                    Ok(LispVal::Float(f64::from(*base).powf(*exp)))
                }
                (LispVal::Float(base), LispVal::Float32(exp)) => {
                    Ok(LispVal::Float(base.powf(f64::from(*exp))))
                }
                _ => Err(crate::type_error(format!(
                    "EXPT: expected numbers, got {} and {}",
                    err_val(&args[0]),
                    err_val(&args[1])
                ))),
            }
        }
        _ => Err(LispError::Generic("Not a numeric primitive".to_string())),
    }
}

#[inline(never)]
pub(super) fn apply_logical_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Eq => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "eq requires exactly two arguments".to_string(),
                ));
            }
            // EQ is identity (issue #816): every heap value compares by
            // pointer identity of its `Shared` allocation, immediates
            // (numbers, floats, chars, interned symbols, NIL, builtins) by
            // value. `lisp_eq` in src/lib.rs is the one relation; it
            // intentionally does not reuse `PartialEq for LispVal`, which is
            // deep structural equality (EQUAL, CATCH tags, hash keys).
            let is_eq = crate::lisp_eq(&args[0], &args[1]);
            if is_eq {
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            } else {
                Ok(LispVal::Nil)
            }
        }
        BuiltinFunc::AtomEqual => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "$atom-equal requires exactly two arguments".to_string(),
                ));
            }
            // The atom case of `equal` (issue #816): `PartialEq for LispVal`
            // on non-cons values, never a call to `eq`, so that `equal` keeps
            // its meaning when `eq` becomes pointer identity. Two conses
            // compare by pointer identity, exactly as the `Eq` arm above.
            let is_eq = match (&args[0], &args[1]) {
                (LispVal::Cons(a), LispVal::Cons(b)) => Shared::ptr_eq(a, b),
                _ => args[0] == args[1],
            };
            if is_eq {
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            } else {
                Ok(LispVal::Nil)
            }
        }
        BuiltinFunc::Not => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "not requires exactly one argument".to_string(),
                ));
            }
            if is_truthy(&args[0]) {
                Ok(LispVal::Nil)
            } else {
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }
        }
        BuiltinFunc::NumericEquals => {
            if args.len() < 2 {
                return Err(crate::argument_count_error(
                    "= requires at least two arguments".to_string(),
                ));
            }
            if super::sized::any_sized(args) {
                return super::sized::sized_compare(args, env, "=", std::cmp::Ordering::Equal);
            }
            // REGULARITY (0.3): variadic — all arguments numerically equal.
            if args.len() > 2 {
                let eq_pair = |a: &LispVal, b: &LispVal| -> Result<bool, LispError> {
                    Ok(cmp_numeric(a, b, "=")? == Some(std::cmp::Ordering::Equal))
                };
                for w in args.windows(2) {
                    if !eq_pair(&w[0], &w[1])? {
                        return Ok(LispVal::Nil);
                    }
                }
                return Ok(LispVal::Symbol(env.intern_symbol("T")));
            }
            let coerce = |v: &LispVal| -> Option<i64> {
                match v {
                    LispVal::Number(n) => Some(*n),
                    LispVal::Char(b) => Some(*b as i64),
                    _ => None,
                }
            };
            match (coerce(&args[0]), coerce(&args[1])) {
                (Some(a), Some(b)) => {
                    if a == b {
                        Ok(LispVal::Symbol(env.intern_symbol("T")))
                    } else {
                        Ok(LispVal::Nil)
                    }
                }
                _ => {
                    // Mixed int/float: exact (non-rounding) equality
                    // (like Common Lisp `=`): no epsilon fuzz, so distinct
                    // floats never compare equal.
                    match (&args[0], &args[1]) {
                        (LispVal::Float(_) | LispVal::Float32(_), _)
                        | (_, LispVal::Float(_) | LispVal::Float32(_)) => {
                            let eq = cmp_numeric(&args[0], &args[1], "=")?
                                == Some(std::cmp::Ordering::Equal);
                            Ok(if eq {
                                LispVal::Symbol(env.intern_symbol("T"))
                            } else {
                                LispVal::Nil
                            })
                        }
                        _ => Err(crate::type_error(format!(
                            "=: expected numeric arguments, got {} and {}",
                            err_val(&args[0]),
                            err_val(&args[1])
                        ))),
                    }
                }
            }
        }
        _ => Err(LispError::Generic("Not a logical operation".to_string())),
    }
}

#[inline(never)]
pub(super) fn apply_hashtable_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::MakeHashTable => {
            if !args.is_empty() {
                return Err(crate::argument_count_error(
                    "make-hash-table takes no arguments".to_string(),
                ));
            }
            Ok(LispVal::HashTable(Shared::new(SharedCell::new(
                OrderedMap::new(),
            ))))
        }
        BuiltinFunc::Set => {
            if args.len() != 3 {
                return Err(crate::argument_count_error(
                    "sethash/set-bang takes exactly three arguments".to_string(),
                ));
            }
            if let LispVal::HashTable(h) = &args[0] {
                let key = args[1].clone();
                let val = args[2].clone();
                h.borrow_mut().insert(key, val);
                crate::environment::note_global_write();
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            } else {
                Err(crate::type_error(format!(
                    "SETHASH/SET-BANG: expected a hash table as its first argument, got {}",
                    err_val(&args[0])
                )))
            }
        }
        BuiltinFunc::Get => {
            // REGULARITY (0.3): COLLECTION FIRST, one order — (gethash
            // table key), matching sethash/fetch/store/getp. The either-
            // order dispatch (#246) silently guessed; a hash-table key that
            // is itself a table made it ambiguous.
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "gethash takes exactly two arguments: table key".to_string(),
                ));
            }
            let (h, key) = match (&args[0], &args[1]) {
                (LispVal::HashTable(h), key) => (h, key),
                (other, _) => {
                    return Err(crate::type_error(format!(
                        "GETHASH: first argument must be the hash table (collection first), got {}",
                        err_val(other)
                    )));
                }
            };
            if let Some(val) = h.borrow().get(key) {
                Ok(val.clone())
            } else {
                Ok(LispVal::Nil)
            }
        }
        BuiltinFunc::DeleteKey => {
            // REGULARITY (0.3): collection first — (remhash table key).
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "delete-key/remhash takes exactly two arguments: table key".to_string(),
                ));
            }
            let (h, key) = match (&args[0], &args[1]) {
                (LispVal::HashTable(h), key) => (h, key),
                (other, _) => {
                    return Err(crate::type_error(format!(
                        "REMHASH: first argument must be the hash table (collection first), got {}",
                        err_val(other)
                    )));
                }
            };
            h.borrow_mut().remove(key);
            crate::environment::note_global_write();
            Ok(LispVal::Symbol(env.intern_symbol("T")))
        }
        BuiltinFunc::CurrentEnvironment => {
            if !args.is_empty() {
                return Err(crate::argument_count_error(
                    "current-environment takes no arguments".to_string(),
                ));
            }
            // By name: the order in which a host defines its builtins is
            // no business of a program. Keep the existing symbol objects
            // rather than cloning names and re-interning them.
            let mut bindings = env.visible_bindings();
            bindings.sort_unstable_by(|(a, _), (b, _)| {
                let a = a.borrow();
                let b = b.borrow();
                a.name.cmp(&b.name)
            });
            let hash_map: OrderedMap<_, _> = bindings
                .into_iter()
                .map(|(sym, v)| (LispVal::Symbol(sym), v))
                .collect();
            Ok(LispVal::HashTable(Shared::new(SharedCell::new(hash_map))))
        }
        BuiltinFunc::Keys => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "keys requires exactly one argument".to_string(),
                ));
            }
            if let LispVal::HashTable(h) = &args[0] {
                let keys = h.borrow().keys().cloned().collect();
                Ok(vec_to_list(keys))
            } else {
                Err(crate::type_error(format!(
                    "KEYS: expected a hash table as its first argument, got {}",
                    err_val(&args[0])
                )))
            }
        }
        BuiltinFunc::SexprRename => {
            if !(2..=3).contains(&args.len()) {
                return Err(crate::argument_count_error(
                    "sexpr-rename takes two or three arguments: form table [template-heads]"
                        .to_string(),
                ));
            }
            // With a list of template heads, quasiquotes are rewritten too.
            let heads = match args.get(2) {
                Some(list @ LispVal::Cons(_)) => {
                    let mut heads = Vec::new();
                    let mut cur = list;
                    while let LispVal::Cons(c) = cur {
                        heads.push(c.car.clone());
                        cur = &c.cdr;
                    }
                    Some(heads)
                }
                _ => None,
            };
            if let LispVal::HashTable(table) = &args[1] {
                let renaming = Renaming {
                    table: &table.borrow(),
                    heads,
                };
                renaming.code(&args[0], false)
            } else {
                Err(crate::type_error(format!(
                    "SEXPR-RENAME: expected a hash table as its second argument, got {}",
                    err_val(&args[1])
                )))
            }
        }
        _ => Err(LispError::Generic("Not a hash table operation".to_string())),
    }
}

/// The walk under `(sexpr-rename form table [template-heads])`: rebuild a
/// form, replacing every symbol that (a) appears as a key in `table` and (b)
/// is not already module-qualified (contains `:`, which also exempts
/// keywords) with its mapped value. A cons headed by `QUOTE` is returned as
/// it is, and so is one headed by `QUASIQUOTE` unless `heads` is given
/// (`lib/27-modules.lisp`). The head is tested at every cons of a spine, so a
/// dotted `. 'x` or `. ,x` is seen.
///
/// With `heads`, the expressions unquoted in a quasiquote are code and are
/// renamed. In a form headed by one of `heads` (a macro or operative) the
/// template becomes code, so its own symbols are renamed too, except under a
/// `quote`.
///
/// The cdr spine is walked iteratively so list length never becomes native
/// recursion depth; recursion is only on cars (expression nesting depth).
struct Renaming<'a> {
    table: &'a OrderedMap<LispVal, LispVal>,
    heads: Option<Vec<LispVal>>,
}

/// The name of the symbol `v`, if it is one of the forms the walk treats apart.
fn rename_marker(v: &LispVal) -> Option<&'static str> {
    let LispVal::Symbol(s) = v else {
        return None;
    };
    ["QUOTE", "QUASIQUOTE", "UNQUOTE", "UNQUOTE-SPLICING"]
        .into_iter()
        .find(|m| s.borrow().name == *m)
}

/// Whether `clause`, at `index` in a form headed by `head`, is a `handler-case`
/// clause that matches everything. That head names no definition, so it stays
/// as it is in a module that defines, say, a function `error` (#815).
fn matches_all_clause(head: Option<&LispVal>, index: usize, clause: &LispVal) -> bool {
    let named = |v: &LispVal, names: &[&str]| matches!(v, LispVal::Symbol(s) if names.contains(&s.borrow().name.as_str()));
    index >= 2
        && head.is_some_and(|h| named(h, &["HANDLER-CASE"]))
        && matches!(clause, LispVal::Cons(c) if named(&c.car, &["ERROR", "CONDITION", "T"]))
}

impl Renaming<'_> {
    fn symbol(&self, form: &LispVal) -> LispVal {
        if let LispVal::Symbol(s) = form
            && let Some(hit) = self.table.get(form)
            && !s.borrow().name.contains(':')
        {
            return hit.clone();
        }
        form.clone()
    }

    /// `form` is code; `template`: it is inside a macro or operative.
    fn code(&self, form: &LispVal, template: bool) -> Result<LispVal, LispError> {
        super::core::check_stack()?;
        let LispVal::Cons(cell) = form else {
            return Ok(self.symbol(form));
        };
        match rename_marker(&cell.car) {
            Some("QUOTE") => return Ok(form.clone()),
            Some("QUASIQUOTE") if self.heads.is_none() => return Ok(form.clone()),
            Some("QUASIQUOTE") => {
                let body = self.data(&cell.cdr, template, template)?;
                return Ok(LispVal::cons(cell.car.clone(), body));
            }
            _ => {}
        }
        let template = template || self.heads.as_ref().is_some_and(|h| h.contains(&cell.car));
        let mut cars = vec![self.code(&cell.car, template)?];
        let mut cur: &LispVal = &cell.cdr;
        let tail = loop {
            match cur {
                LispVal::Cons(c)
                    if matches!(rename_marker(&c.car), Some("QUOTE" | "QUASIQUOTE")) =>
                {
                    break self.code(cur, template)?;
                }
                LispVal::Cons(c) => {
                    cars.push(match &c.car {
                        LispVal::Cons(clause)
                            if matches_all_clause(Some(&cell.car), cars.len(), &c.car) =>
                        {
                            LispVal::cons(clause.car.clone(), self.code(&clause.cdr, template)?)
                        }
                        part => self.code(part, template)?,
                    });
                    cur = &c.cdr;
                }
                other => break self.symbol(other),
            }
        };
        Ok(rebuild(cars, tail))
    }

    /// `form` is part of a quasiquote; `rename`: its own symbols are renamed.
    fn data(&self, form: &LispVal, template: bool, rename: bool) -> Result<LispVal, LispError> {
        super::core::check_stack()?;
        let mut cars = Vec::new();
        let mut cur: &LispVal = form;
        let tail = loop {
            let LispVal::Cons(c) = cur else {
                break if rename {
                    self.symbol(cur)
                } else {
                    cur.clone()
                };
            };
            match rename_marker(&c.car) {
                Some("UNQUOTE" | "UNQUOTE-SPLICING") => {
                    let body = self.code(&c.cdr, template)?;
                    break LispVal::cons(c.car.clone(), body);
                }
                Some("QUOTE") => {
                    let body = self.data(&c.cdr, template, false)?;
                    break LispVal::cons(c.car.clone(), body);
                }
                _ => {
                    cars.push(match &c.car {
                        LispVal::Cons(clause)
                            if matches_all_clause(cars.first(), cars.len(), &c.car) =>
                        {
                            let rest = self.data(&clause.cdr, template, rename)?;
                            LispVal::cons(clause.car.clone(), rest)
                        }
                        part => self.data(part, template, rename)?,
                    });
                    cur = &c.cdr;
                }
            }
        };
        Ok(rebuild(cars, tail))
    }
}

fn rebuild(cars: Vec<LispVal>, tail: LispVal) -> LispVal {
    cars.into_iter()
        .rev()
        .fold(tail, |out, car| LispVal::cons(car, out))
}

/// Extract a feature name (symbol or string) from a single-argument builtin.
/// The host capability names, in the order `capabilities-effective`
/// (`lib/22-guard.lisp`) lists them.
const HOST_CAPABILITIES: &[&str] = &[
    "READ-FS",
    "CREATE-FS",
    "TEMP-FS",
    "SHELL",
    "IO",
    "NET-DNS",
    "NET-CONNECT",
    "NET-LISTEN",
    "OS-ENV",
    "OS-ENV-WRITE",
    "OS-PROCESS",
    "OS-SIGNAL",
];

/// A capability check failure (#815): class `CAPABILITY-DENIED`.
pub(super) fn capability_denied(message: String) -> LispError {
    LispError::native(crate::ConditionClass::CapabilityDenied, message)
}

/// `(require-capability cap)`: T when `cap` is effective, otherwise a catchable
/// "capability denied" error. Effective are the host's grants and the custom
/// capabilities modules registered, both limited by the fences around the call.
pub(super) fn require_capability(
    cap: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    use crate::evaluator::core::cap_mask_allows;
    let mut effective: Vec<LispVal> = HOST_CAPABILITIES
        .iter()
        .filter(|name| env.feature_enabled(name) && cap_mask_allows(name))
        .map(|name| LispVal::Symbol(env.intern_symbol(name)))
        .collect();
    let mut custom = env.global_value("$CUSTOM-CAPABILITIES");
    while let Some(LispVal::Cons(ref cell)) = custom {
        if let LispVal::Symbol(s) = &cell.car
            && cap_mask_allows(&s.borrow().name)
        {
            effective.push(cell.car.clone());
        }
        let rest = cell.cdr.clone();
        custom = Some(rest);
    }
    if effective.contains(cap) {
        return Ok(LispVal::Symbol(env.intern_symbol("T")));
    }
    let shown = match cap {
        LispVal::String(s) => s.to_string(),
        other => crate::printer::print(other),
    };
    let message = format!(
        "capability denied: {shown} (effective: {})",
        crate::printer::print(&vec_to_list(effective))
    );
    Err(LispError::Signaled(Box::new(LispVal::Error(Shared::new(
        crate::ErrorObj {
            message,
            data: LispVal::Nil,
            class: Some(crate::ConditionClass::CapabilityDenied),
        },
    )))))
}

pub(super) fn feature_name_arg(args: &[LispVal], who: &str) -> Result<String, LispError> {
    if args.len() != 1 {
        return Err(crate::argument_count_error(format!(
            "{who} requires exactly one argument"
        )));
    }
    match &args[0] {
        LispVal::Symbol(s) => Ok(s.borrow().name.clone()),
        LispVal::String(s) => Ok(s.to_string()),
        _ => Err(crate::type_error(format!(
            "{}: expected a symbol or string, got {}",
            who.to_uppercase(),
            err_val(&args[0])
        ))),
    }
}

/// Capability guards for the three filesystem feature tiers.
///
/// Each returns `Ok(())` if the feature is enabled, or a descriptive error otherwise.
pub(super) fn require_read_fs(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("READ-FS") && crate::evaluator::core::cap_mask_allows("READ-FS") {
        Ok(())
    } else if env.feature_enabled("READ-FS") {
        Err(capability_denied(
            "capability denied: READ-FS (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "READ-FS capability is not enabled (grant it via --capability READ-FS or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_create_fs(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("CREATE-FS") && crate::evaluator::core::cap_mask_allows("CREATE-FS") {
        Ok(())
    } else if env.feature_enabled("CREATE-FS") {
        Err(capability_denied(
            "capability denied: CREATE-FS (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "CREATE-FS capability is not enabled (grant it via --capability CREATE-FS or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_temp_fs(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("TEMP-FS") && crate::evaluator::core::cap_mask_allows("TEMP-FS") {
        Ok(())
    } else if env.feature_enabled("TEMP-FS") {
        Err(capability_denied(
            "capability denied: TEMP-FS (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "TEMP-FS capability is not enabled (grant it via --capability TEMP-FS or the host API)"
                .to_string(),
        ))
    }
}

/// Capability guard for stdin-consuming reads (mirrors `require_read_fs` and
/// friends). Used by `(read)` (`apply_io_op`, inline) and by the PORTS
/// module's `(ports:stdin)` (issue #255).
pub(super) fn require_io(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("IO") && crate::evaluator::core::cap_mask_allows("IO") {
        Ok(())
    } else if env.feature_enabled("IO") {
        Err(capability_denied(
            "capability denied: IO (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "IO capability is not enabled (grant it via --capability IO or the host API)"
                .to_string(),
        ))
    }
}

/// Capability guards for the three networking feature tiers (issue #258,
/// epic #253). Same shape as `require_read_fs` and friends above: checked
/// through the same `cap_mask_allows` dynamic-extent mask so
/// `WITH-CAPABILITIES` fences attenuate networking exactly like filesystem
/// access (issue #320/#325).
pub(super) fn require_net_dns(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("NET-DNS") && crate::evaluator::core::cap_mask_allows("NET-DNS") {
        Ok(())
    } else if env.feature_enabled("NET-DNS") {
        Err(capability_denied(
            "capability denied: NET-DNS (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "NET-DNS capability is not enabled (grant it via --capability NET-DNS or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_net_connect(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("NET-CONNECT") && crate::evaluator::core::cap_mask_allows("NET-CONNECT")
    {
        Ok(())
    } else if env.feature_enabled("NET-CONNECT") {
        Err(capability_denied(
            "capability denied: NET-CONNECT (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "NET-CONNECT capability is not enabled (grant it via --capability NET-CONNECT or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_net_listen(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("NET-LISTEN") && crate::evaluator::core::cap_mask_allows("NET-LISTEN") {
        Ok(())
    } else if env.feature_enabled("NET-LISTEN") {
        Err(capability_denied(
            "capability denied: NET-LISTEN (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "NET-LISTEN capability is not enabled (grant it via --capability NET-LISTEN or the host API)"
                .to_string(),
        ))
    }
}

/// Capability guards for OS integration (issue #260, epic #253). Same shape
/// as `require_read_fs`/`require_net_dns` and friends above:
///
/// - `OS-ENV` -- reading process identity/environment (args, executable
///   path, cwd, env vars, pid/ppid, hostname).
/// - `OS-ENV-WRITE` -- mutating it (chdir, setting/unsetting env vars).
/// - `OS-PROCESS` -- spawning a child process. Once a child handle is
///   returned, waiting on/killing/terminating *that* handle needs no further
///   capability check (the epic's "a successfully returned handle is
///   authority to continue" rule, same as `PORTS`/`NET`).
/// - `OS-SIGNAL` -- sending a signal to an arbitrary PID not held as an
///   owned child handle.
pub(super) fn require_os_env(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("OS-ENV") && crate::evaluator::core::cap_mask_allows("OS-ENV") {
        Ok(())
    } else if env.feature_enabled("OS-ENV") {
        Err(capability_denied(
            "capability denied: OS-ENV (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "OS-ENV capability is not enabled (grant it via --capability OS-ENV or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_os_env_write(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("OS-ENV-WRITE")
        && crate::evaluator::core::cap_mask_allows("OS-ENV-WRITE")
    {
        Ok(())
    } else if env.feature_enabled("OS-ENV-WRITE") {
        Err(capability_denied(
            "capability denied: OS-ENV-WRITE (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "OS-ENV-WRITE capability is not enabled (grant it via --capability OS-ENV-WRITE or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_os_process(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("OS-PROCESS") && crate::evaluator::core::cap_mask_allows("OS-PROCESS") {
        Ok(())
    } else if env.feature_enabled("OS-PROCESS") {
        Err(capability_denied(
            "capability denied: OS-PROCESS (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "OS-PROCESS capability is not enabled (grant it via --capability OS-PROCESS or the host API)"
                .to_string(),
        ))
    }
}

pub(super) fn require_os_signal(env: &Shared<Environment>) -> Result<(), LispError> {
    if env.feature_enabled("OS-SIGNAL") && crate::evaluator::core::cap_mask_allows("OS-SIGNAL") {
        Ok(())
    } else if env.feature_enabled("OS-SIGNAL") {
        Err(capability_denied(
            "capability denied: OS-SIGNAL (attenuated by an enclosing fence)".to_string(),
        ))
    } else {
        Err(capability_denied(
            "OS-SIGNAL capability is not enabled (grant it via --capability OS-SIGNAL or the host API)"
                .to_string(),
        ))
    }
}

/// Build a unique path inside the system temp directory.
///
/// Uses the process ID and a per-process monotone counter so that concurrent
/// calls within the same process produce distinct names without any locking.
pub(super) fn make_temp_path(prefix: &str, suffix: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = if prefix.is_empty() {
        format!("lamedh-{pid}-{n}{suffix}")
    } else {
        format!("{prefix}-{pid}-{n}{suffix}")
    };
    std::env::temp_dir().join(name)
}

/// Run an external program. Gated behind the SHELL capability (off by default).
///
/// - `(SHELL "cmd ...")`  -> run the single string via `sh -c`
/// - `(SHELL "prog" a b)` -> exec program with args, no shell interpolation
///
/// Returns `(exit-code stdout-string stderr-string)`.
#[inline(never)]
pub(super) fn apply_shell(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if !env.feature_enabled("SHELL") {
        return Err(capability_denied(
            "SHELL capability is not enabled (grant it via --capability SHELL or the host API)"
                .to_string(),
        ));
    }
    if !crate::evaluator::core::cap_mask_allows("SHELL") {
        return Err(capability_denied(
            "capability denied: SHELL (attenuated by an enclosing fence)".to_string(),
        ));
    }
    if args.is_empty() {
        return Err(crate::argument_count_error(
            "shell requires at least one argument".to_string(),
        ));
    }

    let mut parts: Vec<String> = Vec::with_capacity(args.len());
    for a in args {
        match a {
            LispVal::String(s) => parts.push(s.to_string()),
            LispVal::Symbol(s) => parts.push(s.borrow().name.clone()),
            LispVal::Number(n) => parts.push(n.to_string()),
            LispVal::Float(f) => parts.push(f.to_string()),
            LispVal::Float32(f) => parts.push(f.to_string()),
            v if v.as_sized().is_some() => parts.push(v.sized_value().to_string()),
            other => {
                return Err(crate::type_error(format!(
                    "SHELL: arguments must be strings, symbols, or numbers, got {}",
                    err_val(other)
                )));
            }
        }
    }

    use std::process::Command;
    let result = if parts.len() == 1 {
        Command::new("sh").arg("-c").arg(&parts[0]).output()
    } else {
        Command::new(&parts[0]).args(&parts[1..]).output()
    };
    let output =
        result.map_err(|e| LispError::Generic(format!("shell: failed to run command: {e}")))?;

    let code = output.status.code().unwrap_or(-1) as i64;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    // Build (code stdout stderr) so Lisp can compose on the result.
    Ok(LispVal::cons(
        LispVal::Number(code),
        LispVal::cons(
            LispVal::string(stdout),
            LispVal::cons(LispVal::string(stderr), LispVal::Nil),
        ),
    ))
}

/// A non-negative `n` as a size, or a catchable error where this host's sizes
/// are too narrow for it; `as usize` would drop the high bits on 32 bits (#801).
pub(super) fn size_from(who: &str, n: i64) -> Result<usize, LispError> {
    usize::try_from(n)
        .map_err(|_| crate::range_error(format!("{who}: {n} is out of range for a size")))
}

/// `n` as a size, or a catchable error when it is above the ceiling every
/// size-parameterized builtin shares (#801).
pub(super) fn checked_size(who: &str, n: u64) -> Result<usize, LispError> {
    match usize::try_from(n) {
        Ok(n) if n <= crate::MAX_REQUESTED_SIZE => Ok(n),
        _ => Err(crate::range_error(format!(
            "{who}: size {n} exceeds maximum of {}",
            crate::MAX_REQUESTED_SIZE
        ))),
    }
}

/// `bytes` as a dense `u8` typed array — one u8 per element (issue #818:
/// a byte is a `u8`, not a character) — or a catchable error when the array
/// cannot be allocated: it takes many times the room of the bytes (#801).
pub(super) fn bytes_to_array(bytes: Vec<u8>) -> Result<LispVal, LispError> {
    // One 64-bit word per element holds the byte's payload (issue #821), so
    // the buffer is the header word plus one word per byte.
    let mut data: Vec<u64> = Vec::new();
    data.try_reserve_exact(bytes.len() + 1).map_err(|_| {
        crate::resource_error(format!("cannot allocate an array of {} bytes", bytes.len()))
    })?;
    data.push(bytes.len() as u64);
    data.extend(bytes.into_iter().map(u64::from));
    Ok(LispVal::TypedArray(Shared::new(TypedArrayObj {
        elem: crate::ElemTy::Sized(crate::sized::IntTy::U8),
        data: SharedCell::new(data),
    })))
}

/// `1.5f0`-style float32 token (the reader's syntax), for `string->number`.
fn parse_float32_token(t: &str) -> Option<f32> {
    let (mantissa, exp) = t.split_once(['f', 'F'])?;
    let digits = mantissa.strip_prefix('-').unwrap_or(mantissa);
    let (int, frac) = digits.split_once('.').unwrap_or((digits, "0"));
    let exp_digits = exp.strip_prefix(['+', '-']).unwrap_or(exp);
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !(all_digits(int) && all_digits(frac) && all_digits(exp_digits)) {
        return None;
    }
    format!("{mantissa}e{exp}").parse::<f32>().ok()
}
