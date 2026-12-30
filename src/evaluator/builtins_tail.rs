use super::*;
// String/Symbol operations
#[inline(never)]
pub(super) fn apply_string_symbol_ops(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Explode => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "explode requires exactly one argument".to_string(),
                ));
            }
            let chars: Vec<LispVal> = match &args[0] {
                LispVal::Symbol(s) => s
                    .borrow()
                    .name
                    .chars()
                    .map(|c| LispVal::Symbol(env.intern_symbol(&c.to_string())))
                    .collect(),
                LispVal::String(s) => s
                    .chars()
                    .map(|c| LispVal::Symbol(env.intern_symbol(&c.to_string())))
                    .collect(),
                LispVal::Number(n) => n
                    .to_string()
                    .chars()
                    .map(|c| LispVal::Symbol(env.intern_symbol(&c.to_string())))
                    .collect(),
                _ => {
                    return Err(crate::type_error(format!(
                        "EXPLODE: expected a symbol, string, or number, got {}",
                        err_val(&args[0])
                    )));
                }
            };
            Ok(vec_to_list(chars))
        }
        BuiltinFunc::Implode => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "implode requires exactly one argument".to_string(),
                ));
            }
            let chars = list_to_vec(&args[0])?;
            let mut result = String::new();
            for ch in chars {
                match ch {
                    LispVal::Symbol(ref s) => result.push_str(&s.borrow().name),
                    LispVal::String(ref s) => result.push_str(s),
                    other => {
                        return Err(crate::type_error(format!(
                            "IMPLODE: expected a list of symbols or strings, got {}",
                            err_val(&other)
                        )));
                    }
                }
            }
            Ok(LispVal::Symbol(env.intern_symbol(&result)))
        }
        BuiltinFunc::Maknam => {
            // Same as implode in our implementation
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "maknam requires exactly one argument".to_string(),
                ));
            }
            let chars = list_to_vec(&args[0])?;
            let mut result = String::new();
            for ch in chars {
                match ch {
                    LispVal::Symbol(ref s) => result.push_str(&s.borrow().name),
                    LispVal::String(ref s) => result.push_str(s),
                    other => {
                        return Err(crate::type_error(format!(
                            "MAKNAM: expected a list of symbols or strings, got {}",
                            err_val(&other)
                        )));
                    }
                }
            }
            Ok(LispVal::Symbol(env.intern_symbol(&result)))
        }
        BuiltinFunc::Gensym => {
            if !args.is_empty() {
                return Err(crate::argument_count_error(
                    "gensym takes no arguments".to_string(),
                ));
            }
            Ok(LispVal::Symbol(env.gensym()))
        }
        BuiltinFunc::Intern => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "intern requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::String(s) => s.to_uppercase(),
                LispVal::Symbol(s) => s.borrow().name.clone(),
                _ => {
                    return Err(crate::type_error(format!(
                        "INTERN: expected a string or symbol, got {}",
                        err_val(&args[0])
                    )));
                }
            };
            Ok(LispVal::Symbol(env.intern_symbol(&name)))
        }
        BuiltinFunc::Plist => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "plist requires exactly one argument".to_string(),
                ));
            }
            if let LispVal::Symbol(s) = &args[0] {
                let plist = &s.borrow().plist;
                let mut result = Vec::new();
                for (key, val) in plist.iter() {
                    result.push(LispVal::string(key.clone()));
                    result.push(val.clone());
                }
                Ok(vec_to_list(result))
            } else {
                Err(crate::type_error(format!(
                    "PLIST: expected a symbol, got {}",
                    err_val(&args[0])
                )))
            }
        }
        _ => Err(LispError::Generic(
            "Not a string/symbol operation".to_string(),
        )),
    }
}

// New bitwise operations
#[inline(never)]
pub(super) fn apply_new_bitwise_ops(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Ash => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "ash requires exactly two arguments".to_string(),
                ));
            }
            if args[0].as_sized().is_some() {
                // A sized value shifts in its own width (issue #821); the
                // count stays a plain Number.
                return super::sized::sized_shift(&args[0], &args[1], env, "ASH");
            }
            if let (LispVal::Number(n), LispVal::Number(shift)) = (&args[0], &args[1]) {
                if *shift == 0 {
                    Ok(LispVal::Number(*n))
                } else if *shift < 0 {
                    // Right shift: if -shift >= 64, sign-extend to 0 or -1.
                    // `-i64::MIN` does not exist; saturate it (#514).
                    let rshift = shift.checked_neg().unwrap_or(i64::MAX);
                    if rshift >= 64 {
                        Ok(LispVal::Number(if *n < 0 { -1 } else { 0 }))
                    } else {
                        Ok(LispVal::Number(n >> (rshift as u32)))
                    }
                } else {
                    // Left shift: the result wraps (0 past 63 bits), and
                    // OVERFLOW is set exactly when bits are lost — i.e. the
                    // arithmetic shift back does not recover `n` (#514).
                    let (result, lost) = if *shift >= 64 {
                        (0, *n != 0)
                    } else {
                        // shift is in [1, 63]; wrapping_shl never panics here
                        let r = n.wrapping_shl(*shift as u32);
                        (r, (r >> (*shift as u32)) != *n)
                    };
                    if lost {
                        env.set_flag("OVERFLOW");
                    }
                    Ok(LispVal::Number(result))
                }
            } else {
                Err(crate::type_error(format!(
                    "ASH: expected integer arguments, got {} and {}",
                    err_val(&args[0]),
                    err_val(&args[1])
                )))
            }
        }
        BuiltinFunc::Lognot => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "lognot requires exactly one argument".to_string(),
                ));
            }
            if args[0].as_sized().is_some() {
                return Ok(super::sized::sized_lognot(&args[0]));
            }
            if let LispVal::Number(n) = &args[0] {
                Ok(LispVal::Number(!n))
            } else {
                Err(crate::type_error(format!(
                    "LOGNOT: expected an integer argument, got {}",
                    err_val(&args[0])
                )))
            }
        }
        BuiltinFunc::Rot => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "rot requires exactly two arguments".to_string(),
                ));
            }
            if args[0].as_sized().is_some() {
                return super::sized::sized_rot(&args[0], &args[1]);
            }
            if let (LispVal::Number(n), LispVal::Number(count)) = (&args[0], &args[1]) {
                // rem_euclid on i64 always returns a value in [0, 63]
                let count = count.rem_euclid(64) as u32;
                Ok(LispVal::Number(((*n as u64).rotate_left(count)) as i64))
            } else {
                Err(crate::type_error(format!(
                    "ROT: expected integer arguments, got {} and {}",
                    err_val(&args[0]),
                    err_val(&args[1])
                )))
            }
        }
        _ => Err(LispError::Generic("Not a bitwise operation".to_string())),
    }
}

// Property list operations
#[inline(never)]
pub(super) fn apply_plist_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Remprop => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "remprop requires exactly two arguments".to_string(),
                ));
            }
            let prop = match &args[1] {
                LispVal::String(s) => s.to_string(),
                LispVal::Symbol(s) => s.borrow().name.clone(),
                _ => {
                    return Err(crate::type_error(format!(
                        "REMPROP: expected a symbol or string as its second argument, got {}",
                        err_val(&args[1])
                    )));
                }
            };
            if let LispVal::Symbol(s) = &args[0] {
                let removed = s.borrow_mut().plist.remove(&prop);
                if removed.is_some() {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            } else {
                Err(crate::type_error(format!(
                    "REMPROP: expected a symbol as its first argument, got {}",
                    err_val(&args[0])
                )))
            }
        }
        BuiltinFunc::Deflist => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "deflist requires exactly two arguments".to_string(),
                ));
            }
            let pairs = &args[0];
            let indicator = match &args[1] {
                LispVal::String(s) => s.to_string(),
                LispVal::Symbol(s) => s.borrow().name.clone(),
                _ => {
                    return Err(crate::type_error(format!(
                        "DEFLIST: expected a symbol or string as its second argument, got {}",
                        err_val(&args[1])
                    )));
                }
            };
            let mut current = pairs;
            while let LispVal::Cons(cell) = current {
                let car = &cell.car;
                let cdr = &cell.cdr;
                if let LispVal::Cons(c) = car
                    && let LispVal::Symbol(s) = &c.car
                    && let LispVal::Cons(rest) = &c.cdr
                {
                    s.borrow_mut()
                        .plist
                        .insert(indicator.to_string(), rest.car.clone());
                }
                current = cdr;
            }
            Ok(LispVal::Symbol(env.intern_symbol("T")))
        }
        _ => Err(LispError::Generic(
            "Not a property list operation".to_string(),
        )),
    }
}
