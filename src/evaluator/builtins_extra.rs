use super::*;

thread_local! {
    /// PRNG state for RANDOM: 0 = not yet seeded (seed lazily from the
    /// clock on first use; RANDOM-SEED! sets it explicitly).
    static RNG_STATE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// SplitMix64 step over the thread-local state.
pub(super) fn rng_next() -> u64 {
    RNG_STATE.with(|cell| {
        let mut s = cell.get();
        if s == 0 {
            s = clock_seed();
        }
        s = s.wrapping_add(0x9E3779B97F4A7C15);
        cell.set(s);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    })
}

/// The seed RANDOM starts from when RANDOM-SEED! was never called.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn clock_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        | 1
}

/// `wasm32-unknown-unknown` has no clock (`SystemTime::now` panics, which
/// traps the instance), so RANDOM starts from a fixed seed there and the
/// sequence repeats per instance. A host that wants a varying sequence calls
/// `(random-seed! n)` with entropy of its own (#618).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn clock_seed() -> u64 {
    0x2545_F491_4F6C_DD1D
}

pub(super) fn rng_seed(seed: u64) {
    // `| 1` keeps 0 reserved as the "unseeded" sentinel.
    RNG_STATE.with(|cell| cell.set(seed | 1));
}

#[inline(never)]
pub(super) fn apply_symbol_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::GetP => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "get-p takes exactly two arguments".to_string(),
                ));
            }
            let prop = match &args[1] {
                LispVal::String(s) => s.to_string(),
                LispVal::Symbol(s) => s.borrow().name.clone(),
                _ => {
                    return Err(crate::type_error(format!(
                        "GET-P: expected a symbol or string as its second argument, got {}",
                        err_val(&args[1])
                    )));
                }
            };
            if let LispVal::Symbol(s) = &args[0] {
                if let Some(val) = s.borrow().plist.get(&prop) {
                    Ok(val.clone())
                } else {
                    Ok(LispVal::Nil)
                }
            } else {
                Err(crate::type_error(format!(
                    "GET-P: expected a symbol as its first argument, got {}",
                    err_val(&args[0])
                )))
            }
        }
        BuiltinFunc::PutP => {
            if args.len() != 3 {
                return Err(crate::argument_count_error(
                    "put-p takes exactly three arguments".to_string(),
                ));
            }
            let prop = match &args[1] {
                LispVal::String(s) => s.to_string(),
                LispVal::Symbol(s) => s.borrow().name.clone(),
                _ => {
                    return Err(crate::type_error(format!(
                        "PUT-P: expected a symbol or string as its second argument, got {}",
                        err_val(&args[1])
                    )));
                }
            };
            if let LispVal::Symbol(s) = &args[0] {
                let val = args[2].clone();
                s.borrow_mut().plist.insert(prop.to_string(), val);
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            } else {
                Err(crate::type_error(format!(
                    "PUT-P: expected a symbol as its first argument, got {}",
                    err_val(&args[0])
                )))
            }
        }
        _ => Err(LispError::Generic("Not a symbol operation".to_string())),
    }
}

// I/O operations
#[inline(never)]
pub(super) fn apply_io_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Read => {
            if !env.feature_enabled("IO") {
                return Err(super::builtins_core::capability_denied(
                    "IO capability is not enabled (grant it via --capability IO or the host API)"
                        .to_string(),
                ));
            }
            if !crate::evaluator::core::cap_mask_allows("IO") {
                return Err(super::builtins_core::capability_denied(
                    "capability denied: IO (attenuated by an enclosing fence)".to_string(),
                ));
            }
            if !args.is_empty() {
                return Err(crate::argument_count_error(
                    "read takes no arguments".to_string(),
                ));
            }
            use std::io::{self, BufRead};
            let stdin = io::stdin();
            let mut line = String::new();
            stdin
                .lock()
                .read_line(&mut line)
                .map_err(|e| LispError::Generic(format!("Failed to read input: {}", e)))?;
            super::prices::charge_text(&line)?;
            crate::reader::read_with_depth_limit(&line, env, env.reader_depth_limit())
                .map_err(|e| LispError::Generic(format!("Failed to parse input: {}", e)))
        }
        BuiltinFunc::Prin1 => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "prin1 requires exactly one argument".to_string(),
                ));
            }
            crate::host_stdout::write(format_args!("{}", crate::printer::print(&args[0])))?;
            crate::host_stdout::flush()?;
            Ok(args[0].clone())
        }
        BuiltinFunc::Princ => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "princ requires exactly one argument".to_string(),
                ));
            }
            let output = match &args[0] {
                LispVal::String(s) => s.to_string(),
                other => crate::printer::print(other),
            };
            crate::host_stdout::write(format_args!("{output}"))?;
            crate::host_stdout::flush()?;
            Ok(args[0].clone())
        }
        BuiltinFunc::Terpri => {
            if !args.is_empty() {
                return Err(crate::argument_count_error(
                    "terpri takes no arguments".to_string(),
                ));
            }
            crate::host_stdout::write(format_args!("\n"))?;
            Ok(LispVal::Nil)
        }
        BuiltinFunc::Spaces => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "spaces takes exactly one argument".to_string(),
                ));
            }
            if let LispVal::Number(n) = &args[0] {
                let n = checked_size("spaces", (*n).max(0) as u64)?;
                let mut blanks = crate::zeroed_buffer(n)
                    .map_err(|e| LispError::Generic(format!("spaces: {e}")))?;
                blanks.fill(b' ');
                crate::host_stdout::write(format_args!("{}", String::from_utf8_lossy(&blanks)))?;
                crate::host_stdout::flush()?;
                Ok(LispVal::Nil)
            } else {
                Err(crate::type_error(format!(
                    "SPACES: expected a number, got {}",
                    err_val(&args[0])
                )))
            }
        }
        _ => Err(LispError::Generic("Not an I/O operation".to_string())),
    }
}

// Error handling operations
#[inline(never)]
pub(super) fn apply_error_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Error => {
            // (error)                       -> signal a generic error
            // (error existing-error-value)  -> re-signal it unchanged
            // (error message irritants...)  -> signal (make-error message irritants)
            if args.is_empty() {
                return Err(LispError::Signaled(Box::new(LispVal::Error(Shared::new(
                    crate::ErrorObj {
                        message: "Error".to_string(),
                        data: LispVal::Nil,
                        class: Some(crate::ConditionClass::UserError),
                    },
                )))));
            }
            if let LispVal::Error(_) = &args[0] {
                return Err(LispError::Signaled(Box::new(args[0].clone())));
            }
            if let LispVal::Struct(_) = &args[0] {
                // (error record) signals the record itself (#815).
                return Err(LispError::Signaled(Box::new(args[0].clone())));
            }
            let message = match &args[0] {
                LispVal::String(s) => s.to_string(),
                other => crate::printer::print(other),
            };
            // (error message [data]) — mirrors make-error: an optional single
            // data payload (a cons or any value), defaulting to NIL.
            let data = args.get(1).cloned().unwrap_or(LispVal::Nil);
            Err(LispError::Signaled(Box::new(LispVal::Error(Shared::new(
                crate::ErrorObj {
                    message,
                    data,
                    class: Some(crate::ConditionClass::UserError),
                },
            )))))
        }
        BuiltinFunc::Errorset => {
            if args.len() != 1 && args.len() != 2 {
                return Err(crate::argument_count_error(
                    "errorset requires one or two arguments".to_string(),
                ));
            }
            let form = &args[0];
            let bt_base = crate::evaluator::core::bt_depth();
            match eval(form, env) {
                Ok(result) => Ok(vec_to_list(vec![result])),
                // Trap ordinary errors and signalled conditions only; let
                // non-local control flow (RETURN/GO/THROW/RETURN-FROM) pass
                // through unchanged. Catching consumes the error's frames
                // into LAST-BACKTRACE.
                Err(LispError::Generic(_) | LispError::Native(_) | LispError::Signaled(_)) => {
                    crate::evaluator::core::bt_capture(bt_base, env);
                    Ok(LispVal::Nil)
                }
                Err(other) => Err(other),
            }
        }
        _ => Err(LispError::Generic(
            "Not an error handling operation".to_string(),
        )),
    }
}

// List processing operations
#[inline(never)]
pub(super) fn apply_list_processing(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Subst => {
            if args.len() != 3 {
                return Err(crate::argument_count_error(
                    "subst requires exactly three arguments".to_string(),
                ));
            }
            let new_val = &args[0];
            let old_val = &args[1];
            let tree = &args[2];
            fn subst_helper(
                new: &LispVal,
                old: &LispVal,
                tree: &LispVal,
            ) -> Result<LispVal, LispError> {
                super::core::check_stack()?;
                Ok(if tree == old {
                    new.clone()
                } else if let LispVal::Cons(cell) = tree {
                    let car = &cell.car;
                    let cdr = &cell.cdr;
                    LispVal::cons(subst_helper(new, old, car)?, subst_helper(new, old, cdr)?)
                } else {
                    tree.clone()
                })
            }
            subst_helper(new_val, old_val, tree)
        }
        BuiltinFunc::Sublis => {
            // SUBLIS: Perform multiple substitutions using an association list
            // (SUBLIS alist tree)
            // Returns tree with all atoms that appear as keys in alist replaced with their values
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "sublis requires exactly two arguments".to_string(),
                ));
            }
            let alist = &args[0];
            let tree = &args[1];

            // Helper function to look up a value in the alist
            fn lookup_in_alist(key: &LispVal, alist: &LispVal) -> Option<LispVal> {
                let mut current = alist;
                while let LispVal::Cons(cell) = current {
                    let car = &cell.car;
                    let cdr = &cell.cdr;
                    if let LispVal::Cons(pair) = car
                        && pair.car == *key
                    {
                        return Some(pair.cdr.clone());
                    }
                    current = cdr;
                }
                None
            }

            // Recursive substitution helper
            fn sublis_helper(alist: &LispVal, tree: &LispVal) -> Result<LispVal, LispError> {
                super::core::check_stack()?;
                Ok(match tree {
                    LispVal::Cons(cell7) => {
                        let car = &cell7.car;
                        let cdr = &cell7.cdr;
                        // Recursively process both car and cdr
                        LispVal::cons(sublis_helper(alist, car)?, sublis_helper(alist, cdr)?)
                    }
                    _ => {
                        // For atoms, try to find replacement in alist
                        lookup_in_alist(tree, alist).unwrap_or_else(|| tree.clone())
                    }
                })
            }

            sublis_helper(alist, tree)
        }
        BuiltinFunc::Assoc => {
            // ASSOC: Search an association list for a key
            // (ASSOC key alist)
            // Returns the first pair (key . value) where the car equals key.
            // NOTE: Malformed alist elements (non-cons) are skipped with a warning.
            // This is intentional to allow graceful degradation with imperfect data.
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "assoc requires exactly two arguments".to_string(),
                ));
            }
            let key = &args[0];
            let mut alist = &args[1];
            loop {
                match alist {
                    LispVal::Nil => return Ok(LispVal::Nil),
                    LispVal::Cons(cell6) => {
                        let car = &cell6.car;
                        let cdr = &cell6.cdr;
                        if let LispVal::Cons(cell5) = car {
                            let pair_car = &cell5.car;
                            if *pair_car == *key {
                                return Ok(car.clone());
                            }
                        } else {
                            // Warn about malformed alist element
                            crate::host_stdout::warn(format_args!(
                                "Warning: ASSOC skipping non-cons alist element: {:?}",
                                car
                            ));
                        }
                        alist = cdr;
                    }
                    other => {
                        return Err(crate::type_error(format!(
                            "ASSOC: expected a proper association list, got tail {}",
                            err_val(other)
                        )));
                    }
                }
            }
        }
        BuiltinFunc::Maplist => {
            // Arg order: (maplist fn list) — function first, matching Common Lisp
            // and the rest of the functional toolkit (differs from the Lisp 1.5
            // manual's maplist[x;fn]; alignment is intentional).
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "maplist requires exactly two arguments".to_string(),
                ));
            }
            let func = &args[0];
            let list = &args[1];
            let mut result = Vec::new();
            let mut current = list.clone();
            loop {
                match &current {
                    LispVal::Nil => break,
                    LispVal::Cons(cell4) => {
                        let cdr = &cell4.cdr;
                        let applied = apply(func, &[current.clone()], env)?;
                        result.push(applied);
                        current = cdr.clone();
                    }
                    other => {
                        return Err(crate::type_error(format!(
                            "MAPLIST: expected a proper list, got tail {}",
                            err_val(other)
                        )));
                    }
                }
            }
            Ok(vec_to_list(result))
        }
        BuiltinFunc::Mapcar => {
            // Arg order: (mapcar fn list) — function first, matching Common Lisp
            // (and the rest of the functional toolkit). Note this differs from
            // the Lisp 1.5 manual's mapcar[x;fn]; the alignment is intentional.
            if args.len() < 2 {
                return Err(crate::argument_count_error(
                    "mapcar requires a function and at least one list".to_string(),
                ));
            }
            let func = &args[0];
            // REGULARITY (0.3): N lists zip Common-Lisp style — FN is applied
            // to one element from each list, stopping at the shortest.
            let mut currents: Vec<&LispVal> = args[1..].iter().collect();
            let mut result = Vec::new();
            'outer: loop {
                let mut row = Vec::with_capacity(currents.len());
                for cur in currents.iter_mut() {
                    match cur {
                        LispVal::Nil => break 'outer,
                        LispVal::Cons(cell3) => {
                            let car = &cell3.car;
                            let cdr = &cell3.cdr;
                            row.push(car.clone());
                            *cur = cdr;
                        }
                        other => {
                            return Err(crate::type_error(format!(
                                "MAPCAR: expected a proper list, got tail {}",
                                err_val(other)
                            )));
                        }
                    }
                }
                result.push(apply(func, &row, env)?);
            }
            Ok(vec_to_list(result))
        }
        _ => Err(LispError::Generic(
            "Not a list processing operation".to_string(),
        )),
    }
}

// Bitwise operations
#[inline(never)]
pub(super) fn apply_bitwise_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Logor if super::sized::any_sized(args) => {
            super::sized::sized_bitwise_op(op, args, "LOGOR")
        }
        BuiltinFunc::Logand if super::sized::any_sized(args) => {
            super::sized::sized_bitwise_op(op, args, "LOGAND")
        }
        BuiltinFunc::Logxor if super::sized::any_sized(args) => {
            super::sized::sized_bitwise_op(op, args, "LOGXOR")
        }
        BuiltinFunc::Logor => {
            let mut result = 0i64;
            for arg in args {
                if let LispVal::Number(n) = arg {
                    result |= n;
                } else {
                    return Err(crate::type_error(format!(
                        "LOGOR: expected integer arguments, got {}",
                        err_val(arg)
                    )));
                }
            }
            Ok(LispVal::Number(result))
        }
        BuiltinFunc::Logand => {
            if args.is_empty() {
                return Ok(LispVal::Number(-1));
            }
            let mut result = if let LispVal::Number(n) = &args[0] {
                *n
            } else {
                return Err(crate::type_error(format!(
                    "LOGAND: expected integer arguments, got {}",
                    err_val(&args[0])
                )));
            };
            for arg in &args[1..] {
                if let LispVal::Number(n) = arg {
                    result &= n;
                } else {
                    return Err(crate::type_error(format!(
                        "LOGAND: expected integer arguments, got {}",
                        err_val(arg)
                    )));
                }
            }
            Ok(LispVal::Number(result))
        }
        BuiltinFunc::Logxor => {
            let mut result = 0i64;
            for arg in args {
                if let LispVal::Number(n) = arg {
                    result ^= n;
                } else {
                    return Err(crate::type_error(format!(
                        "LOGXOR: expected integer arguments, got {}",
                        err_val(arg)
                    )));
                }
            }
            Ok(LispVal::Number(result))
        }
        BuiltinFunc::Leftshift => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "leftshift requires exactly two arguments".to_string(),
                ));
            }
            if args[0].as_sized().is_some() {
                return super::sized::sized_shift(&args[0], &args[1], env, "LEFTSHIFT");
            }
            if let (LispVal::Number(n), LispVal::Number(shift)) = (&args[0], &args[1]) {
                // Validate shift amount to avoid overflow panic
                if *shift >= 64 || *shift <= -64 {
                    env.set_flag("OVERFLOW");
                    // Return 0 or -1 depending on sign for extreme shifts
                    if *shift >= 64 {
                        Ok(LispVal::Number(0))
                    } else {
                        // Right shift by >= 64 is effectively sign extension
                        Ok(LispVal::Number(if *n < 0 { -1 } else { 0 }))
                    }
                } else if *shift < 0 {
                    Ok(LispVal::Number(n >> (-shift)))
                } else {
                    // shift is in [0, 63]; wrapping_shl never panics here.
                    // Like `ash`, set OVERFLOW exactly when bits are lost,
                    // i.e. the arithmetic shift back does not recover `n`
                    // (#802).
                    let result = n.wrapping_shl(*shift as u32);
                    if (result >> (*shift as u32)) != *n {
                        env.set_flag("OVERFLOW");
                    }
                    Ok(LispVal::Number(result))
                }
            } else {
                Err(crate::type_error(format!(
                    "LEFTSHIFT: expected integer arguments, got {} and {}",
                    err_val(&args[0]),
                    err_val(&args[1])
                )))
            }
        }
        _ => Err(LispError::Generic("Not a bitwise operation".to_string())),
    }
}

// New list operations
#[inline(never)]
pub(super) fn apply_new_list_ops(
    op: &BuiltinFunc,
    args: &[LispVal],
    _env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::List => Ok(vec_to_list(args.to_vec())),
        BuiltinFunc::Last => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "last requires exactly one argument".to_string(),
                ));
            }
            let mut current = &args[0];
            while let LispVal::Cons(cell4) = current {
                let cdr = &cell4.cdr;
                if *cdr == LispVal::Nil {
                    return Ok(current.clone());
                }
                current = cdr;
            }
            Ok(LispVal::Nil)
        }
        BuiltinFunc::Nth => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "nth requires exactly two arguments".to_string(),
                ));
            }
            let n = if let LispVal::Number(n) = &args[0] {
                *n as usize
            } else {
                return Err(crate::type_error(format!(
                    "NTH: expected a number as first argument, got {}",
                    err_val(&args[0])
                )));
            };
            let mut current = &args[1];
            for _ in 0..n {
                if let LispVal::Cons(cell3) = current {
                    let cdr = &cell3.cdr;
                    current = cdr;
                } else {
                    return Ok(LispVal::Nil);
                }
            }
            if let LispVal::Cons(cell2) = current {
                let car = &cell2.car;
                Ok(car.clone())
            } else {
                Ok(LispVal::Nil)
            }
        }
        BuiltinFunc::Nthcdr => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "nthcdr requires exactly two arguments".to_string(),
                ));
            }
            let n = if let LispVal::Number(n) = &args[0] {
                *n as usize
            } else {
                return Err(crate::type_error(format!(
                    "NTHCDR: expected a number as first argument, got {}",
                    err_val(&args[0])
                )));
            };
            let mut current = args[1].clone();
            for _ in 0..n {
                if let LispVal::Cons(cell1) = &current {
                    let cdr = &cell1.cdr;
                    current = cdr.clone();
                } else {
                    return Ok(LispVal::Nil);
                }
            }
            Ok(current)
        }
        BuiltinFunc::Efface => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "efface requires exactly two arguments".to_string(),
                ));
            }
            let item = &args[0];
            let list = &args[1];

            // Build a new list without the first occurrence of item
            let items = list_to_vec_ctx(list, "EFFACE")?;
            let mut found = false;
            let result: Vec<LispVal> = items
                .into_iter()
                .filter(|x| {
                    if !found && x == item {
                        found = true;
                        false
                    } else {
                        true
                    }
                })
                .collect();
            Ok(vec_to_list(result))
        }
        _ => Err(LispError::Generic("Not a list operation".to_string())),
    }
}

// New numeric operations
#[inline(never)]
pub(super) fn apply_new_numeric_ops(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Mod => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "mod requires exactly two arguments".to_string(),
                ));
            }
            if super::sized::any_sized(args) {
                return super::sized::sized_rem_op(true, args, "MOD");
            }
            if let (LispVal::Number(x), LispVal::Number(y)) = (&args[0], &args[1]) {
                if *y == 0 {
                    return Err(LispError::native(
                        crate::ConditionClass::ArithmeticError,
                        "Division by zero".to_string(),
                    ));
                }
                // Use checked_rem_euclid to handle i64::MIN % -1 (overflow)
                Ok(LispVal::Number(x.checked_rem_euclid(*y).unwrap_or(0)))
            } else {
                Err(crate::type_error(format!(
                    "MOD: expected integer arguments, got {} and {}",
                    err_val(&args[0]),
                    err_val(&args[1])
                )))
            }
        }
        BuiltinFunc::Plusp => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "plusp requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Number(n) => {
                    if *n > 0 {
                        Ok(LispVal::Symbol(env.intern_symbol("T")))
                    } else {
                        Ok(LispVal::Nil)
                    }
                }
                v @ (LispVal::Sized(_) | LispVal::U64(_)) => Ok(if v.sized_value() > 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                LispVal::Float32(f) if *f > 0.0 => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                LispVal::Float32(_) => Ok(LispVal::Nil),
                LispVal::Float(f) => {
                    if *f > 0.0 {
                        Ok(LispVal::Symbol(env.intern_symbol("T")))
                    } else {
                        Ok(LispVal::Nil)
                    }
                }
                _ => Err(crate::type_error(format!(
                    "PLUSP: expected a number, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Evenp => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "evenp requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Number(n) => Ok(if n % 2 == 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                v @ (LispVal::Sized(_) | LispVal::U64(_)) => Ok(if v.sized_value() % 2 == 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                _ => Err(crate::type_error(format!(
                    "EVENP: expected an integer, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Oddp => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "oddp requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Number(n) => Ok(if n % 2 != 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                v @ (LispVal::Sized(_) | LispVal::U64(_)) => Ok(if v.sized_value() % 2 != 0 {
                    LispVal::Symbol(env.intern_symbol("T"))
                } else {
                    LispVal::Nil
                }),
                _ => Err(crate::type_error(format!(
                    "ODDP: expected an integer, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Add1 => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "add1 requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Number(n) => Ok(LispVal::Number(match n.checked_add(1) {
                    Some(v) => v,
                    None => {
                        env.set_flag("OVERFLOW");
                        n.wrapping_add(1)
                    }
                })),
                v @ (LispVal::Sized(_) | LispVal::U64(_)) => {
                    Ok(super::sized::sized_step(env, v, 1))
                }
                LispVal::Float(f) => Ok(LispVal::Float(f + 1.0)),
                LispVal::Float32(f) => Ok(LispVal::Float32(f + 1.0)),
                _ => Err(crate::type_error(format!(
                    "ADD1: expected a number, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Sub1 => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "sub1 requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Number(n) => Ok(LispVal::Number(match n.checked_sub(1) {
                    Some(v) => v,
                    None => {
                        env.set_flag("OVERFLOW");
                        n.wrapping_sub(1)
                    }
                })),
                v @ (LispVal::Sized(_) | LispVal::U64(_)) => {
                    Ok(super::sized::sized_step(env, v, -1))
                }
                LispVal::Float(f) => Ok(LispVal::Float(f - 1.0)),
                LispVal::Float32(f) => Ok(LispVal::Float32(f - 1.0)),
                _ => Err(crate::type_error(format!(
                    "SUB1: expected a number, got {}",
                    err_val(&args[0])
                ))),
            }
        }
        BuiltinFunc::Random => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "random requires exactly one argument".to_string(),
                ));
            }
            if let LispVal::Number(n) = &args[0] {
                if *n <= 0 {
                    return Err(crate::number_error(
                        &args[0],
                        format!(
                            "RANDOM: expected a positive integer, got {}",
                            err_val(&args[0])
                        ),
                    ));
                }
                let random_val = (rng_next() % (*n as u64)) as i64;
                Ok(LispVal::Number(random_val))
            } else {
                Err(crate::type_error(format!(
                    "RANDOM: expected an integer, got {}",
                    err_val(&args[0])
                )))
            }
        }
        BuiltinFunc::RandomSeed => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "RANDOM-SEED! requires exactly one argument".to_string(),
                ));
            }
            if let LispVal::Number(n) = &args[0] {
                rng_seed(*n as u64);
                Ok(LispVal::Number(*n))
            } else {
                Err(crate::type_error(format!(
                    "RANDOM-SEED!: expected an integer, got {}",
                    err_val(&args[0])
                )))
            }
        }
        _ => Err(LispError::Generic("Not a numeric operation".to_string())),
    }
}

// Type predicate operations
#[inline(never)]
pub(super) fn apply_type_predicates(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if args.len() != 1 {
        return Err(crate::argument_count_error(
            "Type predicate requires exactly one argument".to_string(),
        ));
    }
    let arg = &args[0];
    let result = match op {
        BuiltinFunc::Symbolp => matches!(arg, LispVal::Symbol(_)),
        BuiltinFunc::Boundp => {
            if let LispVal::Symbol(s) = arg {
                env.is_bound(&s.borrow().name)
            } else {
                return Err(crate::type_error(format!(
                    "BOUNDP: expected a symbol, got {}",
                    err_val(arg)
                )));
            }
        }
        BuiltinFunc::Functionp => matches!(
            arg,
            LispVal::Lambda(_)
                | LispVal::Builtin(_)
                | LispVal::Fexpr(_)
                | LispVal::Native(_)
                | LispVal::Vau(_)
                | LispVal::Wrapped(_)
                | LispVal::Unwrapped(_)
        ),
        BuiltinFunc::Macrop => matches!(arg, LispVal::Macro(_)),
        BuiltinFunc::Arrayp => matches!(arg, LispVal::Array(_) | LispVal::TypedArray(_)),
        BuiltinFunc::TypedArrayp => matches!(arg, LispVal::TypedArray(_)),
        BuiltinFunc::Extensionp => matches!(arg, LispVal::Extension(_)),
        _ => return Err(LispError::Generic("Not a type predicate".to_string())),
    };
    if result {
        Ok(LispVal::Symbol(env.intern_symbol("T")))
    } else {
        Ok(LispVal::Nil)
    }
}

/// The function that the first argument of `FUNCALL` or `APPLY` names: a
/// symbol is looked up, anything else is itself.
pub(super) fn function_designator(
    f: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match f {
        LispVal::Symbol(s) => env.get(&s.borrow().name).ok_or_else(|| {
            let name = &s.borrow().name;
            let suffix = crate::teaching_errors::removed_mutator_suffix(name);
            crate::unbound_error(format!("Function not found: {name}{suffix}"))
        }),
        other => Ok(other.clone()),
    }
}

/// `(wrap operative [view])`: the applicative that evaluates its operands and
/// hands the values to `operative` (#776). An operative that receives its
/// caller's environment is accepted only under the view `:read`, so a form
/// that reads as a function call cannot reach the caller's variables unless
/// its definition says so. `wrap` undoes `unwrap`.
fn wrap(args: &[LispVal]) -> Result<LispVal, LispError> {
    let read = match args {
        [_] => false,
        [_, LispVal::Symbol(s)] if s.borrow().name == ":IGNORE" => false,
        [_, LispVal::Symbol(s)] if s.borrow().name == ":READ" => true,
        [_, view] => {
            return Err(LispError::Generic(format!(
                "WRAP: the environment view must be :ignore or :read, got {}",
                err_val(view)
            )));
        }
        _ => {
            return Err(LispError::Generic(
                "wrap takes an operative and an optional environment view".to_string(),
            ));
        }
    };
    match &args[0] {
        LispVal::Unwrapped(func) => Ok((**func).clone()),
        LispVal::Vau(v) if v.receives_environment() && !read => Err(LispError::Generic(
            "WRAP: this operative receives its caller's environment; name its environment \
             parameter #ignore, or allow it with (wrap operative :read)"
                .to_string(),
        )),
        LispVal::Vau(_) | LispVal::Fexpr(_) => Ok(LispVal::Wrapped(Shared::new(args[0].clone()))),
        other => Err(crate::type_error(format!(
            "WRAP: expected an operative, got {}",
            err_val(other)
        ))),
    }
}

/// `(unwrap applicative)`: the operative that a wrapped applicative was made
/// from, or an operative that applies a function to its operands unevaluated
/// (#776).
fn unwrap(args: &[LispVal]) -> Result<LispVal, LispError> {
    let [func] = args else {
        return Err(crate::argument_count_error(
            "unwrap requires exactly one argument".to_string(),
        ));
    };
    match func {
        LispVal::Wrapped(op) => Ok((**op).clone()),
        LispVal::Lambda(_) | LispVal::Builtin(_) | LispVal::Native(_) => {
            Ok(LispVal::Unwrapped(Shared::new(func.clone())))
        }
        LispVal::Struct(s) if matches!(&*s.type_name, "SOME" | "NONE") => {
            Err(crate::type_error(format!(
                "UNWRAP: expected an applicative, got {} (use unwrap-option for the value in \
                 an Option)",
                err_val(func)
            )))
        }
        other => Err(crate::type_error(format!(
            "UNWRAP: expected an applicative, got {}",
            err_val(other)
        ))),
    }
}

// Function operations
#[inline(never)]
pub(super) fn apply_function_ops(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Funcall => {
            if args.is_empty() {
                return Err(crate::argument_count_error(
                    "funcall requires at least one argument".to_string(),
                ));
            }
            let func = function_designator(&args[0], env)?;
            apply(&func, &args[1..], env)
        }
        BuiltinFunc::Wrap => wrap(args),
        BuiltinFunc::Unwrap => unwrap(args),
        BuiltinFunc::Macroexpand => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "macroexpand requires exactly one argument".to_string(),
                ));
            }
            let form = &args[0];
            if let LispVal::Cons(c) = form
                && let LispVal::Symbol(s) = &c.car
                && let Some(LispVal::Macro(ref m)) = env.get(&s.borrow().name)
            {
                let macro_args = list_to_vec_ctx(&c.cdr, "MACROEXPAND")?;
                return expand_macro(m, &macro_args, env);
            }
            // Not a macro call, return as-is
            Ok(form.clone())
        }
        _ => Err(LispError::Generic("Not a function operation".to_string())),
    }
}
