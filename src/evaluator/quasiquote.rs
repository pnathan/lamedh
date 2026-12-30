use super::*;
#[inline(never)]
pub(super) fn quasiquote_eval(
    val: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if let LispVal::Cons(cell) = val {
        super::core::check_stack()?;
        let car = &cell.car;
        let cdr = &cell.cdr;
        if let LispVal::Symbol(s) = car
            && s.borrow().name == "UNQUOTE"
        {
            if let LispVal::Cons(c) = cdr
                && c.cdr == LispVal::Nil
            {
                return interp(&c.car, env);
            }
            return Err(crate::argument_count_error(
                "unquote takes exactly one argument".to_string(),
            ));
        }
        // A splicing form `,@e` appearing as a list element: evaluate `e` to a
        // list and graft its elements into the surrounding list, ahead of the
        // result of processing the remaining elements (the cdr).
        if let Some(spliced) = unquote_splicing_arg(car) {
            let spliced_list = interp(spliced, env)?;
            let cdr_eval = quasiquote_eval(cdr, env)?;
            return append_lists(&spliced_list, cdr_eval);
        }
        let car_eval = quasiquote_eval(car, env)?;
        let cdr_eval = quasiquote_eval(cdr, env)?;
        super::core::charge_kernel_fuel()?;
        Ok(LispVal::cons(car_eval, cdr_eval))
    } else {
        Ok(val.clone())
    }
}

/// If `val` is a well-formed `(UNQUOTE-SPLICING e)` form, return a reference to
/// `e`; otherwise return `None` (including ill-arity forms, which then fall
/// through to ordinary template processing).
pub(super) fn unquote_splicing_arg(val: &LispVal) -> Option<&LispVal> {
    if let LispVal::Cons(c) = val
        && let LispVal::Symbol(s) = &c.car
        && s.borrow().name == "UNQUOTE-SPLICING"
        && let LispVal::Cons(rest) = &c.cdr
        && rest.cdr == LispVal::Nil
    {
        return Some(&rest.car);
    }
    None
}

/// Build a fresh cons chain holding every element of the proper list `front`
/// followed by `tail`. The cons cells of `front` are copied so the original is
/// left untouched; a non-list `front` (or an improper tail) yields an error.
///
/// Iterative on purpose: the length of `front` is user data, so recursing once
/// per element would overflow the native stack on a long spliced list.
pub(super) fn append_lists(front: &LispVal, tail: LispVal) -> Result<LispVal, LispError> {
    let mut items: Vec<&LispVal> = Vec::new();
    let mut cur = front;
    loop {
        match cur {
            LispVal::Nil => break,
            LispVal::Cons(cell) => {
                let car = &cell.car;
                let cdr = &cell.cdr;
                items.push(car);
                cur = cdr;
            }
            other => {
                return Err(crate::type_error(format!(
                    "UNQUOTE-SPLICING: expected a list argument, got {}",
                    err_val(other)
                )));
            }
        }
    }
    super::core::charge_kernel_fuel_n(items.len() as u64)?;
    Ok(items
        .into_iter()
        .rev()
        .fold(tail, |rest, car| LispVal::cons(car.clone(), rest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `append_lists` once recursed per spliced element, so a long `,@` list
    /// aborted the process with a native stack overflow. Run it on a 1 MiB
    /// stack with far more elements than any per-element frame could fit.
    /// Both lists are dropped on that stack too, which needs the iterative
    /// cons drop (#619).
    #[test]
    fn append_lists_is_not_recursive_in_the_spliced_length() {
        const N: i64 = 200_000;
        let handle = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let mut front = LispVal::Nil;
                for i in (0..N).rev() {
                    front = LispVal::cons(LispVal::Number(i), front);
                }
                let out = append_lists(&front, LispVal::Number(-1)).expect("proper list");
                let mut len = 0usize;
                let mut cur = &out;
                let mut last_car = None::<i64>;
                while let LispVal::Cons(cell) = cur {
                    let car = &cell.car;
                    let cdr = &cell.cdr;
                    len += 1;
                    if let LispVal::Number(n) = *car {
                        last_car = Some(n);
                    }
                    cur = cdr;
                }
                let tail = match cur {
                    LispVal::Number(n) => Some(*n),
                    _ => None,
                };
                drop(out);
                drop(front);
                (len, last_car, tail)
            })
            .expect("spawn");
        let (len, last_car, tail) = handle.join().expect("stack overflow or panic");
        assert_eq!(len, N as usize);
        assert_eq!(last_car, Some(N - 1));
        assert_eq!(tail, Some(-1));
    }
}
