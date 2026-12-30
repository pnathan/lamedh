//! Lisp-to-Lisp source optimizer.
//!
//! The two public entry points are:
//!
//! - [`optimize`] — rewrite a [`crate::LispVal`] expression into a semantically
//!   equivalent but cheaper form (pure, no side effects).
//! - [`optimize_eval`] — optimize then evaluate; called by the `OPTIMIZE` builtin.
//!
//! The Lisp-level optimizer passes (dead-binding removal, constant inlining,
//! PROGN flattening) live in `lib/11-optimizer-vau.lisp` and invoke `(OPTIMIZE
//! expr)` as the constant-folding back-end.
//!
//! ## Safe transforms implemented
//!
//! - **Constant folding**: `(+ 1 2)` → `3`, `(* 3 4)` → `12`
//! - **Branch elimination**: `(if t a b)` → `a`, `(if nil a b)` → `b`
//! - **Dead code in PROGN**: non-final forms with no effect that cannot signal
//!   are dropped; `(progn x)` → `x`
//!
//! ## Intentionally not applied
//!
//! - Rewriting anything outside an evaluation position (macro, fexpr and vau
//!   operands, quoted data, clause data)
//! - Algebraic identities such as `(+ x 0)` → `x`: they are wrong unless `x`
//!   is known to be a number. `OPTIMIZE-FORM` applies them to `INT64`
//!   parameters of `DEFUN-TYPED`.
//! - Any transform requiring side-effect evaluation
//! - Macro expansion (done when a form is elaborated, `evaluator/expand.rs`)

use crate::environment::Environment;
use crate::{LispError, LispVal, Shared, SharedCell, Symbol};

/// Fold a pure arithmetic/numeric call on literal arguments.
/// Returns `Some(result)` if all args are literals and the op is safe.
fn try_fold_numeric(op: &str, args: &[LispVal]) -> Option<LispVal> {
    // Only fold if ALL args are number literals (not floats — to avoid float semantics surprises)
    let nums: Option<Vec<i64>> = args
        .iter()
        .map(|a| {
            if let LispVal::Number(n) = a {
                Some(*n)
            } else {
                None
            }
        })
        .collect();
    let nums = nums?;
    if nums.is_empty() {
        return None;
    }

    match op {
        "+" => nums
            .into_iter()
            .try_fold(0i64, |a, b| a.checked_add(b))
            .map(LispVal::Number),
        "-" => {
            if nums.len() == 1 {
                nums[0].checked_neg().map(LispVal::Number)
            } else {
                let mut acc = nums[0];
                for &n in &nums[1..] {
                    acc = acc.checked_sub(n)?;
                }
                Some(LispVal::Number(acc))
            }
        }
        "*" => nums
            .into_iter()
            .try_fold(1i64, |a, b| a.checked_mul(b))
            .map(LispVal::Number),
        "/" => {
            if nums.len() == 2 && nums[1] != 0 {
                // Decline to fold on overflow (i64::MIN / -1); runtime handles it.
                nums[0].checked_div(nums[1]).map(LispVal::Number)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Value cell still holds a primitive: unbound (a bare test environment) or a
/// builtin. A user redefinition makes the name an ordinary function (#225).
fn is_primitive(sym: &Shared<SharedCell<Symbol>>) -> bool {
    matches!(sym.borrow().value, Some(LispVal::Builtin(_)) | None)
}

/// Returns true if evaluating `expr` has no effect and cannot signal, so it
/// may be deleted. `bound` holds the ids of lexically bound names.
///
/// "Pure" is not enough: `(car 5)` has no side effect but raises (#788).
fn is_total(expr: &LispVal, bound: &[u32]) -> bool {
    match expr {
        LispVal::Number(_)
        | LispVal::Char(_)
        | LispVal::Float(_)
        | LispVal::Float32(_)
        | LispVal::Sized(_)
        | LispVal::U64(_)
        | LispVal::String(_)
        | LispVal::Nil => true,
        LispVal::Symbol(s) => {
            let sym = s.borrow();
            sym.name == "T"
                || sym.name.starts_with(':')
                || sym.value.is_some()
                || bound.contains(&sym.id)
        }
        LispVal::Cons(cell) => {
            let LispVal::Symbol(s) = &cell.car else {
                return false;
            };
            let Some(args) = list_to_vec(&cell.cdr) else {
                return false;
            };
            let (name, id) = {
                let sym = s.borrow();
                (sym.name.clone(), sym.id)
            };
            if name == "QUOTE" {
                return args.len() == 1;
            }
            let arity_ok = match name.as_str() {
                "LIST" => true,
                "CONS" | "EQ" => args.len() == 2,
                "NOT" | "NULL" | "ATOM" => args.len() == 1,
                _ => false,
            };
            arity_ok
                && !bound.contains(&id)
                && is_primitive(s)
                && args.iter().all(|a| is_total(a, bound))
        }
        _ => false,
    }
}

/// Build a cons list from a vec of LispVals.
fn vec_to_list(v: Vec<LispVal>) -> LispVal {
    v.into_iter()
        .rev()
        .fold(LispVal::Nil, |cdr, car| LispVal::cons(car, cdr))
}

/// Collect a proper list into a Vec, returning None if it's not proper.
fn list_to_vec(v: &LispVal) -> Option<Vec<LispVal>> {
    let mut result = Vec::new();
    let mut cur = v;
    loop {
        match cur {
            LispVal::Nil => return Some(result),
            LispVal::Cons(cell) => {
                let car = &cell.car;
                let cdr = &cell.cdr;
                result.push(car.clone());
                cur = cdr;
            }
            _ => return None, // improper list
        }
    }
}

/// Recursively rewrite `expr` into a semantically equivalent, cheaper form.
///
/// This is a **pure** function: it does not call `eval` and has no observable
/// side effects. It reads only the global value cells of the symbols in
/// `expr`, to tell which operators evaluate their operands.
///
/// Only forms in *evaluation positions* are rewritten (#786): the evaluated
/// parts of the special forms listed below, and the operands of builtins,
/// lambdas and typed functions. Quoted data, quasiquote templates and the
/// operands of macros, fexprs, operatives and unknown or locally bound
/// operators are returned exactly as written.
///
/// Returns the original value cloned if no rewrite applies.
pub fn optimize(expr: &LispVal) -> LispVal {
    let mut bound = Vec::new();
    redefined_ids(expr, &mut bound);
    rewrite(expr, &mut bound)
}

/// The functions `expr` itself redefines: its calls to them mean something
/// else than they do now, so they are treated as locally bound.
fn redefined_ids(expr: &LispVal, out: &mut Vec<u32>) {
    let LispVal::Cons(cell) = expr else {
        return;
    };
    if let LispVal::Symbol(s) = &cell.car {
        let name = s.borrow().name.clone();
        if name == "QUOTE" {
            return;
        }
        if matches!(
            name.as_str(),
            "DEF" | "DEFINE" | "DEFUN" | "DEFUN*" | "DEFMACRO" | "DEFEXPR" | "SETQ"
        ) && let LispVal::Cons(rest) = &cell.cdr
            && let LispVal::Symbol(target) = &rest.car
            && target.borrow().value.is_some()
        {
            out.push(target.borrow().id);
        }
    }
    redefined_ids(&cell.car, out);
    redefined_ids(&cell.cdr, out);
}

fn symbol_id(v: &LispVal) -> Option<u32> {
    match v {
        LispVal::Symbol(s) => Some(s.borrow().id),
        _ => None,
    }
}

/// The names a `DEFUN-TYPED` parameter list `((name type) ...)` binds.
fn param_ids(params: &LispVal, out: &mut Vec<u32>) {
    for p in list_to_vec(params).unwrap_or_default() {
        match &p {
            LispVal::Cons(c) => out.extend(symbol_id(&c.car)),
            other => out.extend(symbol_id(other)),
        }
    }
}

fn rewrite_all(forms: &[LispVal], bound: &mut Vec<u32>) -> Vec<LispVal> {
    forms.iter().map(|f| rewrite(f, bound)).collect()
}

fn rewrite(expr: &LispVal, bound: &mut Vec<u32>) -> LispVal {
    let LispVal::Cons(cell) = expr else {
        return expr.clone();
    };
    let head = &cell.car;
    let Some(args) = list_to_vec(&cell.cdr) else {
        return expr.clone();
    };
    let rebuild = |parts: Vec<LispVal>| LispVal::cons(head.clone(), vec_to_list(parts));

    let LispVal::Symbol(s) = head else {
        // ((lambda ...) args): the operands are evaluated.
        let lambda_head = matches!(head, LispVal::Cons(c)
            if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "LAMBDA"));
        return if lambda_head {
            rebuild(rewrite_all(&args, bound))
        } else {
            expr.clone()
        };
    };
    let (name, id, special) = {
        let sym = s.borrow();
        (sym.name.clone(), sym.id, sym.special_form.is_some())
    };

    if special {
        return match name.as_str() {
            // Branch elimination on a literal condition. Only the
            // three-operand form is touched: any other arity is an error the
            // evaluator must still raise (#506).
            "IF" if args.len() == 3 => {
                let cond = rewrite(&args[0], bound);
                let truthy = match &cond {
                    LispVal::Nil => Some(false),
                    LispVal::Number(_)
                    | LispVal::String(_)
                    | LispVal::Float(_)
                    | LispVal::Float32(_)
                    | LispVal::Sized(_)
                    | LispVal::U64(_) => Some(true),
                    LispVal::Symbol(sym) if sym.borrow().name == "T" => Some(true),
                    _ => None,
                };
                match truthy {
                    Some(true) => rewrite(&args[1], bound),
                    Some(false) => rewrite(&args[2], bound),
                    None => rebuild(vec![
                        cond,
                        rewrite(&args[1], bound),
                        rewrite(&args[2], bound),
                    ]),
                }
            }
            // Dead-code elimination of non-final forms that cannot matter.
            "PROGN" => {
                let mut forms = rewrite_all(&args, bound);
                let Some(last) = forms.pop() else {
                    return LispVal::Nil;
                };
                forms.retain(|f| !is_total(f, bound));
                if forms.is_empty() {
                    return last;
                }
                forms.push(last);
                rebuild(forms)
            }
            "AND" | "OR" | "WHILE" | "CATCH" | "THROW" | "UNWIND-PROTECT" => {
                rebuild(rewrite_all(&args, bound))
            }
            "COND" => {
                let Some(clauses) = args.iter().map(list_to_vec).collect::<Option<Vec<_>>>() else {
                    return expr.clone();
                };
                rebuild(
                    clauses
                        .iter()
                        .map(|c| vec_to_list(rewrite_all(c, bound)))
                        .collect(),
                )
            }
            "LET" | "LET*" if args.len() >= 2 => {
                let Some(pairs) = list_to_vec(&args[0])
                    .and_then(|bs| bs.iter().map(list_to_vec).collect::<Option<Vec<_>>>())
                else {
                    return expr.clone();
                };
                if pairs
                    .iter()
                    .any(|p| p.len() != 2 || symbol_id(&p[0]).is_none())
                {
                    return expr.clone();
                }
                let depth = bound.len();
                let sequential = name == "LET*";
                let mut new_pairs = Vec::new();
                for p in &pairs {
                    let init = rewrite(&p[1], bound);
                    new_pairs.push(vec_to_list(vec![p[0].clone(), init]));
                    if sequential {
                        bound.extend(symbol_id(&p[0]));
                    }
                }
                if !sequential {
                    bound.extend(pairs.iter().filter_map(|p| symbol_id(&p[0])));
                }
                let mut parts = vec![vec_to_list(new_pairs)];
                parts.extend(rewrite_all(&args[1..], bound));
                bound.truncate(depth);
                rebuild(parts)
            }
            // (defun-typed spec params body...): only the body is code.
            "DEFUN-TYPED" if args.len() >= 3 => {
                let depth = bound.len();
                param_ids(&args[1], bound);
                let mut parts = args[..2].to_vec();
                parts.extend(rewrite_all(&args[2..], bound));
                bound.truncate(depth);
                rebuild(parts)
            }
            _ => expr.clone(),
        };
    }

    if bound.contains(&id) {
        return expr.clone();
    }
    let arithmetic = matches!(name.as_str(), "+" | "-" | "*" | "/");
    let applicative = match &s.borrow().value {
        Some(LispVal::Builtin(_) | LispVal::Lambda(_) | LispVal::Native(_)) => true,
        None => arithmetic,
        _ => false,
    };
    if !applicative {
        return expr.clone();
    }
    let opt_args = rewrite_all(&args, bound);
    if arithmetic
        && is_primitive(s)
        && let Some(folded) = try_fold_numeric(&name, &opt_args)
    {
        return folded;
    }
    rebuild(opt_args)
}

/// Optimize `expr` and then evaluate the result in `env`.
///
/// This is the implementation of the `(OPTIMIZE expr)` builtin.  Callers that
/// only want constant folding without evaluation should use [`optimize`]
/// directly.
///
/// # Errors
///
/// Propagates any [`crate::LispError`] returned by the evaluator.
pub fn optimize_eval(expr: &LispVal, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    let optimized = optimize(expr);
    crate::evaluator::eval(&optimized, env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Environment;
    use crate::printer::print;
    fn e() -> Shared<Environment> {
        Shared::new(Environment::new())
    }
    fn num(n: i64) -> LispVal {
        LispVal::Number(n)
    }
    fn sym(s: &str, env: &Shared<Environment>) -> LispVal {
        LispVal::Symbol(env.intern_symbol(s))
    }
    fn list(items: Vec<LispVal>) -> LispVal {
        vec_to_list(items)
    }
    fn p(v: &LispVal) -> String {
        print(v)
    }

    #[test]
    fn test_constant_fold_div_min_by_neg_one_declines() {
        let env = e();
        let expr = list(vec![sym("/", &env), num(i64::MIN), num(-1)]);
        // Must not panic; the overflowing division is left for the runtime.
        assert_eq!(p(&optimize(&expr)), p(&expr));
    }

    #[test]
    fn test_constant_fold_add() {
        let env = e();
        let expr = list(vec![sym("+", &env), num(1), num(2)]);
        assert_eq!(optimize(&expr), num(3));
    }

    #[test]
    fn test_constant_fold_mul() {
        let env = e();
        let expr = list(vec![sym("*", &env), num(3), num(4)]);
        assert_eq!(optimize(&expr), num(12));
    }

    #[test]
    fn test_constant_fold_sub() {
        let env = e();
        let expr = list(vec![sym("-", &env), num(10), num(3)]);
        assert_eq!(optimize(&expr), num(7));
    }

    #[test]
    fn test_constant_fold_div() {
        let env = e();
        let expr = list(vec![sym("/", &env), num(10), num(2)]);
        assert_eq!(optimize(&expr), num(5));
    }

    #[test]
    fn test_constant_fold_no_div_by_zero() {
        let env = e();
        let expr = list(vec![sym("/", &env), num(10), num(0)]);
        assert!(matches!(optimize(&expr), LispVal::Cons(_)));
    }

    #[test]
    fn test_no_identities_without_types() {
        let env = e();
        for (op, n) in [("+", 0), ("*", 1), ("*", 0)] {
            let expr = list(vec![sym(op, &env), sym("X", &env), num(n)]);
            assert_eq!(p(&optimize(&expr)), p(&expr));
        }
    }

    #[test]
    fn test_if_true_branch() {
        let env = e();
        let expr = list(vec![sym("IF", &env), sym("T", &env), num(42), num(99)]);
        assert_eq!(optimize(&expr), num(42));
    }

    #[test]
    fn test_if_false_branch() {
        let expr = list(vec![
            LispVal::Symbol(e().intern_symbol("IF")),
            LispVal::Nil,
            num(42),
            num(99),
        ]);
        assert_eq!(optimize(&expr), num(99));
    }

    #[test]
    fn test_progn_single_pure() {
        let env = e();
        // (progn 1 2 3) -> 3 (drops pure non-final)
        let expr = list(vec![sym("PROGN", &env), num(1), num(2), num(3)]);
        assert_eq!(optimize(&expr), num(3));
    }

    #[test]
    fn test_progn_unwrap_single() {
        let env = e();
        // (progn x) -> x
        let expr = list(vec![sym("PROGN", &env), sym("X", &env)]);
        assert_eq!(p(&optimize(&expr)), "X");
    }

    #[test]
    fn test_nested_fold() {
        let env = e();
        // (+ (* 2 3) 4) -> (+ 6 4) -> 10
        let inner = list(vec![sym("*", &env), num(2), num(3)]);
        let outer = list(vec![sym("+", &env), inner, num(4)]);
        assert_eq!(optimize(&outer), num(10));
    }

    #[test]
    fn test_quote_preserved() {
        let env = e();
        let expr = list(vec![sym("QUOTE", &env), sym("FOO", &env)]);
        let opt = optimize(&expr);
        assert!(
            matches!(&opt, LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "QUOTE"))
        );
    }

    #[test]
    fn test_overflow_not_folded() {
        let env = e();
        // i64::MAX + 1 should not fold (overflow)
        let expr = list(vec![sym("+", &env), num(i64::MAX), num(1)]);
        assert!(matches!(optimize(&expr), LispVal::Cons(_)));
    }
}
