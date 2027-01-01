use super::parts::{pair, parts};
use super::*;
use crate::environment::DynamicBinding;

/// Whether the `HANDLER-CASE` clause head `head` matches `condition` (#815).
///
/// `ERROR`, `CONDITION` and `T` match everything, also when the program has a
/// record type or protocol of that name. Then a record matches the name of its
/// brand. Then the name of a protocol matches when the global
/// `$CONDITION-IMPLEMENTS-P` (lib/29-protocols.lisp) says so; a world without
/// that library has no such rule. Any other head matches nothing.
///
/// An error in the protocol test means no match. Fuel exhaustion and non-local
/// exits in it are not errors, and leave the `handler-case`.
fn handler_clause_matches(
    head: &LispVal,
    condition: &LispVal,
    env: &Shared<Environment>,
) -> Result<bool, LispError> {
    let LispVal::Symbol(s) = head else {
        return Ok(false);
    };
    {
        let s = s.borrow();
        if matches!(s.name.as_str(), "ERROR" | "CONDITION" | "T") {
            return Ok(true);
        }
        // A class name matches a condition of that class: a tag test that
        // evaluates nothing (#815). A signalled record carries no class, so
        // the brand rule below still decides those.
        if let Some(class) = crate::ConditionClass::from_lisp_name(&s.name)
            && let LispVal::Error(e) = condition
            && e.class == Some(class)
        {
            return Ok(true);
        }
        if matches!(condition, LispVal::Struct(r) if *r.type_name == *s.name) {
            return Ok(true);
        }
        if !matches!(
            s.plist.get("condense.kind"),
            Some(LispVal::Symbol(k)) if k.borrow().name == "PROTOCOL"
        ) {
            return Ok(false);
        }
    }
    let Some(test) = env.global_value("$CONDITION-IMPLEMENTS-P") else {
        return Ok(false);
    };
    // The frames of the error that is being handled stay on the backtrace
    // stack; those of an error in the test are dropped.
    let frames = crate::evaluator::core::bt_depth();
    match apply(&test, &[condition.clone(), head.clone()], env) {
        Ok(v) => Ok(v.is_truthy()),
        Err(LispError::Generic(_) | LispError::Native(_) | LispError::Signaled(_)) => {
            crate::evaluator::core::bt_truncate(frames);
            Ok(false)
        }
        Err(other) => Err(other),
    }
}

/// Handle the `FOR` special form: a fast integer-counted loop.
///
/// `(for (var start end [step]) body...)`
///
/// `var` is bound to successive integers from `start` to `end` **inclusive**,
/// advancing by `step` (default `1`). A positive step counts up while
/// `var <= end`; a negative step counts down while `var >= end`; a zero step is
/// an error. `start`, `end`, and `step` are each evaluated **once** before the
/// loop begins and must be integers.
///
/// Speed notes (this is the whole point of `FOR`): a single child environment
/// frame is allocated for the entire loop and the counter slot is mutated in
/// place each iteration — no per-iteration frame allocation, no `COND`/`GO`
/// dispatch, and no error-unwinding jumps the way a `PROG`/`GO` loop pays.
///
/// Because the one frame is reused, closures created inside the body all share
/// the same `var` slot (they observe its final value), and assigning to `var`
/// inside the body does not change the iteration sequence — the loop driver
/// overwrites the slot at the top of each pass. `FOR` always returns `NIL`.
#[inline(never)]
pub(super) fn eval_for(rest: &LispVal, env: &Shared<Environment>) -> Result<TcoStep, LispError> {
    let args = parts(rest, "FOR")?;
    if args.is_empty() {
        return Ok(TcoStep::Done(Err(crate::argument_count_error(
            "for requires a spec list (var start end [step]) and a body".to_string(),
        ))));
    }

    let spec = parts(&args[0], "FOR spec")?;
    if spec.len() != 3 && spec.len() != 4 {
        return Ok(TcoStep::Done(Err(LispError::Generic(
            "for spec must be (var start end [step])".to_string(),
        ))));
    }

    let (var_id, var_sym) = if let LispVal::Symbol(s) = &spec[0] {
        if let Err(e) = check_bindable(&s.borrow().name, "FOR") {
            return Ok(TcoStep::Done(Err(e)));
        }
        (s.borrow().id, s.clone())
    } else {
        return Ok(TcoStep::Done(Err(crate::type_error(
            "for loop variable must be a symbol".to_string(),
        ))));
    };

    // Evaluate the bounds once, up front.
    let as_int = |v: &LispVal, who: &str| -> Result<i64, LispError> {
        match v {
            LispVal::Number(n) => Ok(*n),
            other => Err(crate::type_error(format!(
                "for {who} must be an integer, got {}",
                err_val(other)
            ))),
        }
    };
    let start = as_int(&interp(&spec[1], env)?, "start")?;
    let end = as_int(&interp(&spec[2], env)?, "end")?;
    let step = if spec.len() == 4 {
        as_int(&interp(&spec[3], env)?, "step")?
    } else {
        1
    };
    if step == 0 {
        return Ok(TcoStep::Done(Err(crate::range_error(
            crate::jit::FOR_STEP_ZERO.to_string(),
        ))));
    }

    let body = &args[1..];
    let loop_env = Environment::new_child(env);
    let is_dyn = env.is_special(&var_sym.borrow());
    let _dyn_guard = if is_dyn {
        Some(DynamicBinding::install(
            var_sym.clone(),
            LispVal::Number(start),
        ))
    } else {
        None
    };

    let mut i = start;
    loop {
        // Inclusive bound; direction depends on the sign of step.
        if (step > 0 && i > end) || (step < 0 && i < end) {
            break;
        }
        if is_dyn {
            var_sym.borrow_mut().value = Some(LispVal::Number(i));
            crate::environment::note_global_write();
        } else {
            loop_env.set_id(var_id, LispVal::Number(i));
        }
        if body.is_empty() {
            // A round is work, so it is not free (docs/fuel.md).
            charge_kernel_fuel()?;
        }
        for form in body {
            interp(form, &loop_env)?;
        }
        // Guard against overflow so a runaway step can't panic in release-with-checks
        // or silently wrap into an infinite loop.
        match i.checked_add(step) {
            Some(n) => i = n,
            None => break,
        }
    }

    Ok(TcoStep::Done(Ok(LispVal::Nil)))
}

/// Handle the `WHILE` special form.
///
/// `(while cond body...)` — evaluate `cond`; while it is truthy, evaluate each
/// body form in order, then re-test `cond`. The body runs in the current
/// environment (like `PROGN`), so no per-iteration frame is allocated. Returns
/// `NIL` once `cond` becomes false (which is immediately if it starts false).
#[inline(never)]
pub(super) fn eval_while(rest: &LispVal, env: &Shared<Environment>) -> Result<TcoStep, LispError> {
    if let LispVal::Cons(cell) = rest {
        let cond_expr = &cell.car;
        let body_list = &cell.cdr;
        let body_forms = parts(body_list, "WHILE body")?;
        loop {
            let test = interp(cond_expr, env)?;
            if !is_truthy(&test) {
                break;
            }
            for form in body_forms.iter() {
                interp(form, env)?;
            }
        }
        Ok(TcoStep::Done(Ok(LispVal::Nil)))
    } else {
        Ok(TcoStep::Done(Err(crate::argument_count_error(
            "while requires a condition and a body".to_string(),
        ))))
    }
}

/// Does calling `func` leave the operands unevaluated?
#[inline]
pub(super) fn takes_operands(func: &LispVal) -> bool {
    matches!(
        func,
        LispVal::Vau(_) | LispVal::Fexpr(_) | LispVal::Unwrapped(_)
    )
}

/// The step that applies `func` to values: the body of a lambda or an
/// operative runs on the current trampoline, so the call is a tail call
/// where the step is one. An operative, wrapped or not, receives the list of
/// the values as its operands (#776).
pub(super) fn apply_values_step(
    func: &LispVal,
    args: crate::environment::SlotVec,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    match func {
        LispVal::Lambda(lambda) => {
            if let Some(body) = &lambda.compiled
                && lambda.rest_param_id.is_none()
                && lambda.params.len() == args.len()
                && !super::compile::lambda_params_dynamic(lambda)
            {
                return Ok(TcoStep::ExecSlots(
                    body.clone(),
                    lambda.env.clone(),
                    lambda.param_routing.clone(),
                    args,
                    lambda.elaborated_at,
                ));
            }
            enter_lambda(lambda, args, env)
        }
        LispVal::Vau(_) | LispVal::Fexpr(_) => {
            apply_unevaluated(func, &vec_to_list(args.into_vec()), None, env)
        }
        LispVal::Wrapped(op) => apply_unevaluated(op, &vec_to_list(args.into_vec()), None, env),
        LispVal::Unwrapped(_)
        | LispVal::Builtin(BuiltinFunc::Eval | BuiltinFunc::Funcall | BuiltinFunc::Apply) => {
            apply_indirect_step(func, args, env)
        }
        LispVal::Native(f) if super::core::kernel_fuel_armed() => {
            match super::metered::call(f, args, env)? {
                Ok(step) => Ok(step),
                Err(args) => Ok(TcoStep::Done(f(&args, env))),
            }
        }
        _ => Ok(TcoStep::Done(apply_owned(func, args, env))),
    }
}

/// The step of a call through `EVAL` in a given environment, `FUNCALL`,
/// `APPLY` or an unwrapped applicative: it continues on the current
/// trampoline with what the call selects, which is in tail position (KERNEL.md
/// Part VI, #776). A loop, since the function selected may be one of these
/// again, nested as deep as the data. `EVAL` of one argument is no tail call:
/// it widens the declarations its frame sees until the evaluation is over
/// (#819).
#[inline(never)]
fn apply_indirect_step(
    func: &LispVal,
    mut args: crate::environment::SlotVec,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    let mut func = func.clone();
    loop {
        func = match &func {
            LispVal::Unwrapped(f) => (**f).clone(),
            LispVal::Builtin(BuiltinFunc::Funcall) if !args.is_empty() => {
                function_designator(&args.remove(0), env)?
            }
            LispVal::Builtin(BuiltinFunc::Apply) => {
                let (f, values) = spread_apply(&args, env)?;
                if let LispVal::Macro(m) = &f {
                    let expanded = expand_macro(m, &values, env)?;
                    return whole_form_step(&entered(expanded)?, env);
                }
                args = crate::environment::SlotVec::from_vec(values);
                f
            }
            LispVal::Builtin(BuiltinFunc::Eval)
                if let [form, LispVal::Environment(e)] = &args[..] =>
            {
                return whole_form_step(&entered(form.clone())?, e);
            }
            LispVal::Builtin(BuiltinFunc::Funcall | BuiltinFunc::Eval) => {
                return Ok(TcoStep::Done(apply_owned(&func, args, env)));
            }
            _ => return apply_values_step(&func, args, env),
        };
    }
}

/// Dispatch an already-evaluated Macro, or operative (Vau, Fexpr, unwrapped
/// applicative), with unevaluated args.
///
/// Shared by the tree-walker (`eval_application`) and the compiled-code
/// executor (`exec_step` Code::Call).  Keeping it in one place means:
///   - the dynamic-binding logic (#222) only exists once
///   - the compiled path no longer re-evaluates the operator expression when it
///     resolves to a macro/fexpr/vau, eliminating the double-evaluation bug
///     (#226)
pub(super) fn apply_unevaluated(
    func: &LispVal,
    rest: &LispVal,
    head: Option<&LispVal>,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    if let LispVal::Macro(m) = func {
        let args_list = list_to_vec_ctx(rest, "MACRO")?;
        let expanded = expand_macro(m, &args_list, env)?;
        return whole_form_step(&entered(expanded)?, env);
    }

    if let LispVal::Vau(vau) = func {
        // A parameter tree is matched as a whole before anything is bound, so
        // a mismatch installs no binding (#776). `head` names it in the error.
        let tree_bindings = match &vau.operands_tree {
            Some(tree) => Some(super::vau_tree::match_operands(tree, rest, head, env)?),
            None => None,
        };
        let new_env = Environment::new_child_with_dynamic(&vau.env, env);
        new_env.set_horizon(vau.elaborated_at);
        let mut guards: Vec<DynamicBinding> = Vec::new();
        if let Some(bindings) = tree_bindings {
            for (id, value) in bindings {
                if vau.dynamic_params.contains(&id)
                    && let Some(sym) = new_env.symbol_by_id(id)
                {
                    guards.push(DynamicBinding::install(sym, value));
                } else {
                    new_env.set_id(id, value);
                }
            }
        } else if vau.dynamic_params.contains(&vau.operands_param_id)
            && let Some(sym) = new_env.symbol_by_id(vau.operands_param_id)
        {
            guards.push(DynamicBinding::install(sym, rest.clone()));
        } else {
            new_env.set_id(vau.operands_param_id, rest.clone());
        }
        if !vau.receives_environment() {
            // `#ignore`: nothing is bound.
        } else if vau.dynamic_params.contains(&vau.env_param_id)
            && let Some(sym) = new_env.symbol_by_id(vau.env_param_id)
        {
            guards.push(DynamicBinding::install(
                sym,
                LispVal::Environment(env.clone()),
            ));
        } else {
            new_env.set_id(vau.env_param_id, LispVal::Environment(env.clone()));
        }
        // Run the compiled body when one exists so it keeps the bindings
        // and references resolved at definition time (#800, #819); vaus
        // constructed without one keep the raw-body path.
        if let Some(compiled) = &vau.compiled {
            if guards.is_empty() {
                return Ok(TcoStep::ExecTail(compiled.clone(), new_env));
            }
            return Ok(TcoStep::ExecTailWithGuards(
                compiled.clone(),
                new_env,
                guards,
            ));
        }
        if guards.is_empty() {
            return Ok(TcoStep::TailCall(*vau.body.clone(), new_env));
        } else {
            return Ok(TcoStep::TailCallWithGuards(
                *vau.body.clone(),
                new_env,
                guards,
            ));
        }
    }

    if let LispVal::Fexpr(fexpr) = func {
        let new_env = Environment::new_child_with_dynamic(&fexpr.env, env);
        new_env.set_horizon(fexpr.elaborated_at);
        let mut guards: Vec<DynamicBinding> = Vec::new();
        if fexpr.param_ids.len() == 1 {
            let id = fexpr.param_ids[0];
            if fexpr.dynamic_params.contains(&id)
                && let Some(sym) = new_env.symbol_by_id(id)
            {
                guards.push(DynamicBinding::install(sym, rest.clone()));
            } else {
                new_env.set_id(id, rest.clone());
            }
        } else {
            let unevaluated_args = list_to_vec_ctx(rest, "FEXPR")?;
            if unevaluated_args.len() != fexpr.params.len() {
                return Ok(TcoStep::Done(Err(arity_error(
                    "fexpr",
                    fexpr.params.len(),
                    false,
                    unevaluated_args.len(),
                ))));
            }
            for (id, arg) in fexpr.param_ids.iter().zip(unevaluated_args) {
                if fexpr.dynamic_params.contains(id)
                    && let Some(sym) = new_env.symbol_by_id(*id)
                {
                    guards.push(DynamicBinding::install(sym, arg));
                    continue;
                }
                new_env.set_id(*id, arg);
            }
        }
        // Run the compiled body when one exists so it keeps the bindings
        // and references resolved at definition time (#800, #819); fexprs
        // constructed without one keep the raw-body path.
        if let Some(compiled) = &fexpr.compiled {
            if guards.is_empty() {
                return Ok(TcoStep::ExecTail(compiled.clone(), new_env));
            }
            return Ok(TcoStep::ExecTailWithGuards(
                compiled.clone(),
                new_env,
                guards,
            ));
        }
        if guards.is_empty() {
            return Ok(TcoStep::TailCall(*fexpr.body.clone(), new_env));
        } else {
            return Ok(TcoStep::TailCallWithGuards(
                *fexpr.body.clone(),
                new_env,
                guards,
            ));
        }
    }

    if let LispVal::Unwrapped(f) = func {
        let operands = list_to_vec_ctx(rest, "UNWRAP")?;
        return apply_values_step(f, crate::environment::SlotVec::from_vec(operands), env);
    }

    Ok(TcoStep::Done(Err(LispError::Generic(format!(
        "apply_unevaluated: not a macro/fexpr/vau: {}",
        err_val(func)
    )))))
}

/// Handle ordinary function application.
///
/// Called from `eval_step` for both symbol-headed calls (after the
/// special-form tag has been read and the borrow dropped) and non-symbol-head
/// calls. Centralises the Macro / Vau / Fexpr / Lambda / Builtin dispatch so
/// there is exactly one copy of this logic in the evaluator (previously it
/// was duplicated in the `_ =>` arm and in the `else` branch of the
/// symbol-check).
///
/// Safety note (issue #156): callers must ensure that **no borrow** of the
/// head-symbol `Shared<SharedCell<Symbol>>` is held when this function
/// runs, so that `apply_owned` (reached via the builtin/native path) can
/// safely call `borrow_mut()` on the same symbol if it appears as an
/// argument (e.g. `(putp 'putp ...)`).
#[inline]
fn eval_application(
    first: &LispVal,
    rest: &LispVal,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    let func = interp(first, env)?;

    if matches!(func, LispVal::Macro(_)) {
        check_macro_head(first, env)?;
    }
    // Macros and operatives: pass unevaluated args to the shared dispatcher.
    if matches!(func, LispVal::Macro(_)) || takes_operands(&func) {
        check_named_arity_unevaluated(first, &func, rest)?;
        return apply_unevaluated(&func, rest, Some(first), env);
    }

    // Evaluated-argument callables (lambda/builtin/native): evaluate operands
    // straight off the cons chain — one allocation, no intermediate clones.
    let eval_args = eval_operands(rest, env)?;
    check_named_arity(first, &func, eval_args.len())?;

    // Lambda application: TCO — set up new env and continue with body.
    if let LispVal::Lambda(lambda) = &func {
        // Backtrace: a named call in tail position claims this trampoline's
        // frame slot (pay-on-error tracing; success truncates it away).
        if let LispVal::Symbol(name) = first {
            let id = name.borrow().id;
            // Native twin of a stdlib list leaf (#724), exactly as the
            // compiled call path takes it: both tiers must reckon the
            // same steps for the same call (fuel parity, #427).
            if let Some(op) = env.intrinsic_for(id, lambda, eval_args.len())
                && let Some(r) = super::intrinsics::call_intrinsic(op, &eval_args, env)
            {
                return Ok(TcoStep::Done(r));
            }
            crate::evaluator::core::bt_note_tail(id);
        }
        return enter_lambda(lambda, eval_args, env);
    }

    // All other callables (builtins, natives): apply inline.
    // The caller guarantees no head-symbol borrow is open, so apply_owned
    // can safely call borrow_mut() if the head symbol appears as an argument
    // (issue #156 is resolved by the early borrow-drop in eval_step).
    apply_values_step(&func, eval_args, env)
}

/// Bind `lambda`'s parameters to the evaluated arguments in a new frame and
/// return the step that runs its body on the current trampoline.
pub(super) fn enter_lambda(
    lambda: &crate::Lambda,
    eval_args: crate::environment::SlotVec,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    let new_env = Environment::new_child_with_dynamic(&lambda.env, env);
    new_env.set_horizon(lambda.elaborated_at);
    let mut guards: Vec<DynamicBinding> = Vec::new();
    if let Some(rest_param_id) = lambda.rest_param_id {
        if eval_args.len() < lambda.params.len() {
            return Ok(TcoStep::Done(Err(arity_error(
                "lambda",
                lambda.params.len(),
                true,
                eval_args.len(),
            ))));
        }
        // Move fixed args into the frame; remaining go to the rest list.
        let n_fixed = lambda.params.len();
        let mut eval_args = eval_args;
        for (id, arg) in lambda.param_ids.iter().zip(eval_args.drain(..n_fixed)) {
            if lambda.dynamic_params.contains(id)
                && let Some(sym) = new_env.symbol_by_id(*id)
            {
                guards.push(DynamicBinding::install(sym, arg));
                continue;
            }
            new_env.set_id(*id, arg);
        }
        let rest_args = rest_list(eval_args.into_vec())?;
        if lambda.dynamic_params.contains(&rest_param_id)
            && let Some(sym) = new_env.symbol_by_id(rest_param_id)
        {
            guards.push(DynamicBinding::install(sym, rest_args));
        } else {
            new_env.set_id(rest_param_id, rest_args);
        }
    } else {
        if lambda.params.len() != eval_args.len() {
            return Ok(TcoStep::Done(Err(arity_error(
                "lambda",
                lambda.params.len(),
                false,
                eval_args.len(),
            ))));
        }
        // Move every arg directly into the frame — no clone.
        for (id, arg) in lambda.param_ids.iter().zip(eval_args) {
            if lambda.dynamic_params.contains(id)
                && let Some(sym) = new_env.symbol_by_id(*id)
            {
                guards.push(DynamicBinding::install(sym, arg));
                continue;
            }
            new_env.set_id(*id, arg);
        }
    }
    if guards.is_empty() {
        // If a compiled body is available, hand off to it as a tail call on
        // the *same* trampoline (`TcoStep::ExecTail`) rather than invoking a
        // fresh `exec()` — that used to be a separate, non-tail Rust call
        // that grew the native stack and eval-depth counter on every
        // tree-walker → compiled crossing (issue #200 M1' regression).
        // Otherwise fall back to the standard TailCall so the outer
        // trampoline handles TCO for the tree-walking path.
        if let Some(compiled) = &lambda.compiled {
            return Ok(TcoStep::ExecTail(compiled.clone(), new_env));
        }
        return Ok(TcoStep::TailCall(*lambda.body.clone(), new_env));
    }
    // Dynamic params present: carry the guards into the trampoline's
    // DynamicGuardStack. Run the COMPILED body when one exists so the
    // body keeps the bindings and references resolved at definition
    // time (#800, #819) — the raw AST would re-test each name's dynamic
    // flag at call time and redirect previously-elaborated code to the
    // dynamic cell after a late proclamation. Lambdas constructed
    // without a compiled body keep the raw-body path.
    if let Some(compiled) = &lambda.compiled {
        return Ok(TcoStep::ExecTailWithGuards(
            compiled.clone(),
            new_env,
            guards,
        ));
    }
    Ok(TcoStep::TailCallWithGuards(
        *lambda.body.clone(),
        new_env,
        guards,
    ))
}

/// Perform one evaluation step. Returns `TcoStep::Done` for final results
/// and `TcoStep::TailCall` for tail positions (caller loops instead of recursing).
pub(super) fn eval_step(val: &LispVal, env: &Shared<Environment>) -> Result<TcoStep, LispError> {
    match val {
        LispVal::Nil => Ok(TcoStep::Done(Ok(LispVal::Nil))),
        LispVal::Symbol(s) => {
            if s.borrow().is_keyword {
                return Ok(TcoStep::Done(Ok(LispVal::Symbol(s.clone()))));
            }

            // Resolve straight from the interned symbol: global/function refs read
            // the symbol's value cell directly (no hash, no chain walk), locals
            // walk their frames. Only the cold unbound path formats the name.
            prices::variable(s, env)?;
            let value = env.resolve(s).ok_or_else(|| {
                let name = s.borrow().name.clone();
                let suffix = crate::boot::unbound_suffix(&name, env);
                LispError::native(
                    crate::ConditionClass::UnboundVariable,
                    format!("unbound variable: {name}{suffix}"),
                )
            })?;

            // Compatibility path for values explicitly bound to a LABEL form.
            // Normal LABEL evaluation now returns a closure that closes over its
            // own name binding instead of storing a re-evaluable LABEL graph.
            //
            // This goes through the depth-counted `eval` rather than an uncounted
            // `TcoStep::TailCall`: an indirect circular LABEL such as
            // `(LABEL a (LABEL b a))` rewrites endlessly between LABEL forms
            // (a → (LABEL a …) → (LABEL b a) → a → …) and, as a bare tail call,
            // would spin in the trampoline forever without ever hitting the
            // eval-depth guard. Routing through `eval` bounds the cycle and
            // surfaces it as a `LispError` (issue #153). Legitimate LABEL
            // recursion carries its loop via lambda application, not this
            // head-resolution step, so its tail-call behavior is unaffected.
            // REGULARITY (0.3): the old "LABEL compat" hack — auto-evaluating
            // any LIST VALUE whose head is the symbol LABEL on variable read —
            // is gone. It made (list 'label ...) data explode and reserved
            // LABEL as a name everywhere. The LABEL special form itself (in
            // operator position) is untouched.
            Ok(TcoStep::Done(Ok(value)))
        }
        LispVal::Number(_)
        | LispVal::Char(_)
        | LispVal::Float(_)
        | LispVal::Float32(_)
        | LispVal::Sized(_)
        | LispVal::U64(_)
        | LispVal::String(_)
        | LispVal::Builtin(_)
        | LispVal::Lambda(_)
        | LispVal::Fexpr(_)
        | LispVal::Macro(_)
        | LispVal::Vau(_)
        | LispVal::Wrapped(_)
        | LispVal::Unwrapped(_)
        | LispVal::HashTable(_)
        | LispVal::Native(_)
        | LispVal::Environment(_)
        | LispVal::Array(_)
        | LispVal::TypedArray(_)
        | LispVal::Struct(_)
        | LispVal::Extension(_)
        | LispVal::Error(_)
        | LispVal::Port(_)
        | LispVal::NetHandle(_)
        | LispVal::OsChild(_) => Ok(TcoStep::Done(Ok(val.clone()))),
        // An evaluated subform that was elaborated with the form around it
        // (#814): one step, like the form it replaces.
        LispVal::Code(code) => super::compile::exec_step(code, env),
        #[cfg(feature = "concurrency")]
        LispVal::Channel(_) => Ok(TcoStep::Done(Ok(val.clone()))),

        LispVal::Cons(cell9) => {
            let first = &cell9.car;
            let rest = &cell9.cdr;
            if let LispVal::Symbol(s) = first {
                // Read the special-form tag as a `Copy` value.  The `Ref`
                // guard (RefCell) or read-lock guard (arc-val RwLock) is a
                // temporary whose lifetime ends at the semicolon — so no
                // borrow of `s` is held when the arm bodies execute.  This
                // eliminates the re-borrow hazard from issue #156 and lets
                // `eval_application` call `apply_owned` inline even when the
                // head symbol appears as an argument (e.g. `(putp 'putp …)`).
                let sf_tag = s.borrow().special_form;

                // Fast path: ordinary function call (the overwhelmingly common
                // case in hot loops).  Skips the entire special-form match and
                // the RefCell borrow entirely.
                if sf_tag.is_none() {
                    return eval_application(first, rest, env);
                }

                // Dispatch on the precomputed enum tag — no string compare.
                match sf_tag.unwrap() {
                    SpecialForm::Quote => {
                        if let LispVal::Cons(c) = rest
                            && c.cdr == LispVal::Nil
                        {
                            return Ok(TcoStep::Done(Ok(c.car.clone())));
                        }
                        Ok(TcoStep::Done(Err(crate::argument_count_error(
                            "quote takes exactly one argument".to_string(),
                        ))))
                    }
                    SpecialForm::Quasiquote => {
                        if let LispVal::Cons(c) = rest
                            && c.cdr == LispVal::Nil
                        {
                            return Ok(TcoStep::Done(quasiquote_eval(&c.car, env)));
                        }
                        Ok(TcoStep::Done(Err(crate::argument_count_error(
                            "quasiquote takes exactly one argument".to_string(),
                        ))))
                    }
                    SpecialForm::Cond => {
                        // Walk the clause list and each clause's body directly off
                        // the cons cells — no `list_to_vec` allocations. COND runs
                        // on the hot path (it is the body of most conditionals and
                        // tail-recursive loops), so the former per-eval Vec churn
                        // was pure overhead.
                        let mut clauses = rest;
                        loop {
                            let (clause, rest_clauses) = match clauses {
                                LispVal::Nil => break,
                                LispVal::Cons(cell8) => {
                                    let car = &cell8.car;
                                    let cdr = &cell8.cdr;
                                    (car, cdr)
                                }
                                _ => {
                                    return Ok(TcoStep::Done(Err(crate::type_error(
                                        "cond clauses must be proper lists".to_string(),
                                    ))));
                                }
                            };
                            match clause {
                                // Empty clause `()` is not allowed.
                                LispVal::Nil => {
                                    return Ok(TcoStep::Done(Err(LispError::Generic(
                                        "cond clauses must be non-empty lists".to_string(),
                                    ))));
                                }
                                LispVal::Cons(cell7) => {
                                    let test = &cell7.car;
                                    let body = &cell7.cdr;
                                    let predicate_result = interp(test, env)?;
                                    if is_truthy(&predicate_result) {
                                        // `(test)` with no body returns the test value.
                                        let mut b = body;
                                        if matches!(b, LispVal::Nil) {
                                            return Ok(TcoStep::Done(Ok(predicate_result)));
                                        }
                                        // Evaluate body forms, tail-calling the last.
                                        loop {
                                            match b {
                                                LispVal::Cons(cell6) => {
                                                    let form = &cell6.car;
                                                    let next = &cell6.cdr;
                                                    if matches!(next, LispVal::Nil) {
                                                        return Ok(TcoStep::TailCall(
                                                            form.clone(),
                                                            env.clone(),
                                                        ));
                                                    }
                                                    interp(form, env)?;
                                                    b = next;
                                                }
                                                _ => {
                                                    return Ok(TcoStep::Done(Err(
                                                        crate::type_error(
                                                            "cond clauses must be proper lists"
                                                                .to_string(),
                                                        ),
                                                    )));
                                                }
                                            }
                                        }
                                    }
                                }
                                // Non-nil atom clause: not a list.
                                _ => {
                                    return Ok(TcoStep::Done(Err(crate::type_error(
                                        "cond clauses must be proper lists".to_string(),
                                    ))));
                                }
                            }
                            clauses = rest_clauses;
                        }
                        Ok(TcoStep::Done(Ok(LispVal::Nil)))
                    }
                    SpecialForm::If => {
                        // Destructure (cond then else) directly off the cons cells —
                        // IF runs on every conditional and loop iteration, so we skip
                        // the `list_to_vec` allocation the general path would do.
                        if let LispVal::Cons(c1) = rest
                            && let LispVal::Cons(c2) = &c1.cdr
                            && let LispVal::Cons(c3) = &c2.cdr
                            && c3.cdr == LispVal::Nil
                        {
                            // Evaluate condition normally (non-tail), then TCO into the branch.
                            let cond_result = interp(&c1.car, env)?;
                            let next_val = if is_truthy(&cond_result) {
                                c2.car.clone()
                            } else {
                                c3.car.clone()
                            };
                            return Ok(TcoStep::TailCall(next_val, env.clone()));
                        }
                        Ok(TcoStep::Done(Err(crate::argument_count_error(
                            "IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS".to_string(),
                        ))))
                    }
                    SpecialForm::And => {
                        let mut last_val = LispVal::Symbol(env.intern_symbol("T"));
                        let forms = parts(rest, "AND")?;
                        for form in forms.iter() {
                            last_val = interp(form, env)?;
                            if !is_truthy(&last_val) {
                                return Ok(TcoStep::Done(Ok(LispVal::Nil)));
                            }
                        }
                        Ok(TcoStep::Done(Ok(last_val)))
                    }
                    SpecialForm::Or => {
                        let forms = parts(rest, "OR")?;
                        for form in forms.iter() {
                            let v = interp(form, env)?;
                            if is_truthy(&v) {
                                return Ok(TcoStep::Done(Ok(v)));
                            }
                        }
                        Ok(TcoStep::Done(Ok(LispVal::Nil)))
                    }
                    SpecialForm::UnwindProtect => {
                        // (unwind-protect body cleanup...) — evaluate BODY, then
                        // always evaluate the CLEANUP forms (even if BODY errors
                        // or performs a non-local exit), then propagate BODY's
                        // result or error.
                        let forms = parts(rest, "UNWIND-PROTECT")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "unwind-protect requires a body form".to_string(),
                            ))));
                        }
                        let mut result = interp(&forms[0], env);
                        for cleanup in &forms[1..] {
                            // Cleanup errors shadow nothing: run them for effect.
                            // Exhaustion is no such error: it ends the fence, and the
                            // cleanup forms left run on the allowance (F4, F6).
                            if let Err(LispError::FuelExhausted) = interp(cleanup, env) {
                                result = Err(LispError::FuelExhausted);
                            }
                        }
                        Ok(TcoStep::Done(result))
                    }
                    SpecialForm::Catch => {
                        // (catch tag body...) — establish a catch point for TAG
                        // (evaluated). A (throw TAG value) with an EQUAL tag
                        // unwinds to here and yields VALUE.
                        let forms = parts(rest, "CATCH")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "catch requires a tag".to_string(),
                            ))));
                        }
                        let tag = interp(&forms[0], env)?;
                        let mut last = LispVal::Nil;
                        for form in &forms[1..] {
                            match interp(form, env) {
                                Ok(v) => last = v,
                                Err(LispError::Throw {
                                    tag: thrown_tag,
                                    value,
                                }) => {
                                    if super::prices::equal(&tag, &thrown_tag)? {
                                        return Ok(TcoStep::Done(Ok(*value)));
                                    }
                                    return Ok(TcoStep::Done(Err(LispError::Throw {
                                        tag: thrown_tag,
                                        value,
                                    })));
                                }
                                Err(other) => return Ok(TcoStep::Done(Err(other))),
                            }
                        }
                        Ok(TcoStep::Done(Ok(last)))
                    }
                    SpecialForm::Throw => {
                        // (throw tag value) — non-local exit to the matching CATCH.
                        let forms = parts(rest, "THROW")?;
                        if forms.len() != 2 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "throw requires exactly two arguments: (throw tag value)"
                                    .to_string(),
                            ))));
                        }
                        let tag = interp(&forms[0], env)?;
                        let value = interp(&forms[1], env)?;
                        Ok(TcoStep::Done(Err(LispError::Throw {
                            tag: Box::new(tag),
                            value: Box::new(value),
                        })))
                    }
                    SpecialForm::Block => {
                        // (block name body...) — NAME is an unevaluated symbol.
                        // A (return-from name value) inside BODY unwinds here.
                        let forms = parts(rest, "BLOCK")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "block requires a name".to_string(),
                            ))));
                        }
                        let name = match &forms[0] {
                            LispVal::Symbol(s) => s.borrow().name.clone(),
                            _ => {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "block name must be a symbol".to_string(),
                                ))));
                            }
                        };
                        let mut last = LispVal::Nil;
                        for form in &forms[1..] {
                            match interp(form, env) {
                                Ok(v) => last = v,
                                Err(LispError::ReturnFrom { name: rname, value }) => {
                                    if rname == name {
                                        return Ok(TcoStep::Done(Ok(*value)));
                                    }
                                    return Ok(TcoStep::Done(Err(LispError::ReturnFrom {
                                        name: rname,
                                        value,
                                    })));
                                }
                                Err(other) => return Ok(TcoStep::Done(Err(other))),
                            }
                        }
                        Ok(TcoStep::Done(Ok(last)))
                    }
                    SpecialForm::ReturnFrom => {
                        // (return-from name [value]) — NAME unevaluated.
                        let forms = parts(rest, "RETURN-FROM")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "return-from requires a block name".to_string(),
                            ))));
                        }
                        let name = match &forms[0] {
                            LispVal::Symbol(s) => s.borrow().name.clone(),
                            _ => {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "return-from name must be a symbol".to_string(),
                                ))));
                            }
                        };
                        let value = if forms.len() >= 2 {
                            interp(&forms[1], env)?
                        } else {
                            LispVal::Nil
                        };
                        Ok(TcoStep::Done(Err(LispError::ReturnFrom {
                            name,
                            value: Box::new(value),
                        })))
                    }
                    SpecialForm::HandlerCase => {
                        // (handler-case expr (head (var) handler-body...) ...)
                        // Evaluate EXPR; on a trapped error, try the clauses in
                        // order and run the first whose head matches the
                        // condition. ERROR, CONDITION and T match everything; a
                        // record type name matches a condition that is a record
                        // of that brand; a protocol name matches when the
                        // condition's type has a clean instance of it. Any
                        // other head never matches, and with no match the
                        // original error propagates unchanged. Control-flow
                        // signals propagate untrapped.
                        let forms = parts(rest, "HANDLER-CASE")?;
                        if forms.len() < 2 {
                            return Ok(TcoStep::Done(Err(LispError::Generic(
                                "handler-case takes an expression and one or more (head (var) ...) clauses"
                                    .to_string(),
                            ))));
                        }
                        let bt_base = crate::evaluator::core::bt_depth();
                        let signaled = match interp(&forms[0], env) {
                            Ok(v) => return Ok(TcoStep::Done(Ok(v))),
                            Err(
                                e @ (LispError::Signaled(_)
                                | LispError::Generic(_)
                                | LispError::Native(_)),
                            ) => e,
                            Err(other) => return Ok(TcoStep::Done(Err(other))),
                        };
                        let condition = match &signaled {
                            LispError::Signaled(c) => (**c).clone(),
                            LispError::Generic(msg) => {
                                LispVal::Error(Shared::new(crate::ErrorObj {
                                    message: msg.clone(),
                                    data: LispVal::Nil,
                                    class: None,
                                }))
                            }
                            LispError::Native(n) => LispVal::Error(Shared::new(crate::ErrorObj {
                                message: n.message.clone(),
                                data: LispVal::Nil,
                                class: Some(n.class),
                            })),
                            _ => unreachable!("only Signaled, Generic and Native reach here"),
                        };
                        for clause_form in &forms[1..] {
                            // Clause shape is checked lazily, when an error was
                            // signalled and the scan reaches the clause — the
                            // same timing as the one-clause form always had.
                            let clause = parts(clause_form, "HANDLER-CASE clause")?;
                            if clause.len() < 2 {
                                return Ok(TcoStep::Done(Err(LispError::Generic(
                                    "handler-case clause must be (head (var) body...)".to_string(),
                                ))));
                            }
                            if handler_clause_matches(&clause[0], &condition, env)? {
                                // Catching consumes the error's frames into
                                // LAST-BACKTRACE (readable in the handler);
                                // captured only once a clause was chosen, so
                                // a passed-on error keeps its own backtrace.
                                crate::evaluator::core::bt_capture(bt_base, env);
                                let var_list = parts(&clause[1], "HANDLER-CASE vars")?;
                                let handler_env = Environment::new_child(env);
                                if let Some(LispVal::Symbol(s)) = var_list.first() {
                                    handler_env.set(s.borrow().name.clone(), condition.clone());
                                }
                                let mut last = LispVal::Nil;
                                for form in &clause[2..] {
                                    last = interp(form, &handler_env)?;
                                }
                                return Ok(TcoStep::Done(Ok(last)));
                            }
                        }
                        Ok(TcoStep::Done(Err(signaled)))
                    }
                    SpecialForm::Def => {
                        let args = parts(rest, "DEF")?;
                        if args.len() != 2 && args.len() != 3 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "def takes two or three arguments".to_string(),
                            ))));
                        }
                        if let LispVal::Symbol(s) = &args[0] {
                            let name = s.borrow().name.clone();
                            if let Err(e) = check_definable(&name, "DEF") {
                                return Ok(TcoStep::Done(Err(e)));
                            }
                            // A marked `def` (one-door `defun`, a `trace` or
                            // island guard) keeps the typed edition (#673).
                            // Taken before the value is evaluated so a failed
                            // def never leaves the marker set.
                            let keep_edition = take_keep_typed_edition(s);
                            if env.is_root_frame() {
                                check_redefinable(env, &name, "DEF")?;
                            }
                            let v = interp(&args[1], env)?;
                            if args.len() == 3 {
                                if let LispVal::String(doc) = &args[2] {
                                    s.borrow_mut().plist.insert(
                                        "docstring".to_string(),
                                        LispVal::String(doc.clone()),
                                    );
                                } else {
                                    return Ok(TcoStep::Done(Err(crate::type_error(
                                        "docstring must be a string".to_string(),
                                    ))));
                                }
                            }
                            if env.is_root_frame() {
                                let old = env.global_value(&name);
                                env.set(name.clone(), v.clone());
                                if !keep_edition {
                                    env.retire_rebound(&name, old.as_ref(), &v);
                                }
                            } else {
                                env.set(name, v);
                            }
                            Ok(TcoStep::Done(Ok(LispVal::Symbol(s.clone()))))
                        } else {
                            Ok(TcoStep::Done(Err(crate::type_error(
                                "def requires a symbol as its first argument".to_string(),
                            ))))
                        }
                    }
                    SpecialForm::Defdynamic => {
                        let args = parts(rest, "DEFDYNAMIC")?;
                        if args.len() < 2 || args.len() > 3 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "defdynamic requires 2 or 3 arguments: (defdynamic symbol value [docstring])"
                                    .to_string(),
                            ))));
                        }

                        // Get symbol
                        let symbol = if let LispVal::Symbol(s) = &args[0] {
                            s
                        } else {
                            return Ok(TcoStep::Done(Err(crate::type_error(
                                "defdynamic first argument must be a symbol".to_string(),
                            ))));
                        };

                        let name = symbol.borrow().name.clone();
                        if let Err(e) = check_redefinable(env, &name, "DEFDYNAMIC") {
                            return Ok(TcoStep::Done(Err(e)));
                        }

                        // Shallow binding would let any LET replace the check
                        // for its extent, so it is never dynamic (#783).
                        if name == crate::environment::LOCKED_CHECK {
                            return Ok(TcoStep::Done(Err(LispError::Generic(format!(
                                "DEFDYNAMIC: {name} cannot be a dynamic variable"
                            )))));
                        }

                        // Check naming convention (*earmuffs*)
                        if !name.starts_with('*') || !name.ends_with('*') || name.len() < 3 {
                            crate::host_stdout::warn(format_args!(
                                "Warning: Dynamic variable '{}' does not follow naming convention *NAME*",
                                name
                            ));
                        }

                        // Mark as dynamic
                        env.mark_dynamic(name.clone());

                        // Evaluate initial value
                        let value = interp(&args[1], env)?;

                        // Install initial value directly in the symbol's global value
                        // cell. With shallow binding the cell IS the authoritative
                        // store for the current dynamic value, so we must write there
                        // regardless of how deeply nested the call site is.
                        crate::environment::warn_if_standard(&symbol.borrow(), &value);
                        symbol.borrow_mut().value = Some(value);
                        crate::environment::note_global_write();

                        // Optional docstring
                        if args.len() == 3 {
                            if let LispVal::String(doc) = &args[2] {
                                symbol
                                    .borrow_mut()
                                    .plist
                                    .insert("docstring".to_string(), LispVal::String(doc.clone()));
                            } else {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "defdynamic docstring must be a string".to_string(),
                                ))));
                            }
                        }

                        Ok(TcoStep::Done(Ok(LispVal::Symbol(symbol.clone()))))
                    }
                    SpecialForm::Lambda => {
                        if let LispVal::Cons(cell5) = rest {
                            let params = &cell5.car;
                            let body_list = &cell5.cdr;
                            let body_exprs = list_to_vec_ctx(body_list, "LAMBDA body")?;
                            let final_body = if body_exprs.len() == 1 {
                                body_exprs[0].clone()
                            } else {
                                let progn_sym = LispVal::Symbol(env.intern_symbol("PROGN"));
                                vec_to_list([vec![progn_sym], body_exprs].concat())
                            };
                            return Ok(TcoStep::Done(make_lambda(params, &final_body, env)));
                        }
                        Ok(TcoStep::Done(Err(LispError::Generic(
                            "lambda requires params and at least one body expression".to_string(),
                        ))))
                    }
                    SpecialForm::Function => {
                        let args = parts(rest, "FUNCTION")?;
                        if args.len() != 1 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "FUNCTION takes exactly one argument".to_string(),
                            ))));
                        }
                        let arg = &args[0];

                        // Case 1: Argument is a literal LAMBDA expression
                        if let LispVal::Cons(c1) = arg
                            && let LispVal::Symbol(s) = &c1.car
                            && s.borrow().name == "LAMBDA"
                            && let LispVal::Cons(c2) = &c1.cdr
                        {
                            let params = &c2.car;
                            let body_list = &c2.cdr;
                            let body_exprs = list_to_vec_ctx(body_list, "LAMBDA body")?;
                            let final_body = if body_exprs.len() == 1 {
                                body_exprs[0].clone()
                            } else {
                                let progn_sym = LispVal::Symbol(env.intern_symbol("PROGN"));
                                vec_to_list([vec![progn_sym], body_exprs].concat())
                            };
                            return Ok(TcoStep::Done(make_lambda(params, &final_body, env)));
                        }

                        // Case 2: Argument is a symbol bound to a function
                        if let LispVal::Symbol(s) = arg {
                            prices::variable(s, env)?;
                            let func = env.get(&s.borrow().name).ok_or_else(|| {
                                let name = s.borrow().name.clone();
                                let suffix = crate::boot::unbound_suffix(&name, env);
                                LispError::Generic(format!("Undefined function: {name}{suffix}"))
                            })?;

                            match func {
                                LispVal::Lambda(_)
                                | LispVal::Builtin(_)
                                | LispVal::Fexpr(_)
                                | LispVal::Macro(_)
                                | LispVal::Wrapped(_)
                                | LispVal::Unwrapped(_)
                                | LispVal::Native(_) => return Ok(TcoStep::Done(Ok(func))),
                                _ => {
                                    return Ok(TcoStep::Done(Err(LispError::Generic(format!(
                                        "Symbol '{}' is not bound to a function",
                                        s.borrow().name
                                    )))));
                                }
                            }
                        }

                        Ok(TcoStep::Done(Err(crate::type_error(
                            "FUNCTION argument must be a LAMBDA expression or a symbol bound to a function"
                                .to_string(),
                        ))))
                    }
                    SpecialForm::Label => {
                        let args = parts(rest, "LABEL")?;
                        if args.len() != 2 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "LABEL requires a name and an expression".to_string(),
                            ))));
                        }
                        let name_val = &args[0];
                        let expr_val = &args[1];

                        if let LispVal::Symbol(name_sym) = name_val {
                            if let Err(e) = check_bindable(&name_sym.borrow().name, "LABEL") {
                                return Ok(TcoStep::Done(Err(e)));
                            }
                            // Check for pathological case: (LABEL x x)
                            if let LispVal::Symbol(expr_sym) = expr_val
                                && name_sym.borrow().name == expr_sym.borrow().name
                            {
                                return Ok(TcoStep::Done(Err(LispError::Generic(format!(
                                    "LABEL: pathological self-reference (LABEL {} {}) would cause infinite recursion",
                                    name_sym.borrow().name,
                                    expr_sym.borrow().name
                                )))));
                            }

                            if !matches!(
                                expr_val,
                                // Elaborated with the form around it.
                                LispVal::Code(_)
                            ) && !matches!(
                                expr_val,
                                LispVal::Cons(c)
                                    if matches!(
                                        &c.car,
                                        LispVal::Symbol(lambda_sym)
                                            if lambda_sym.borrow().name == "LAMBDA"
                                    )
                            ) {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "LABEL expression must be a LAMBDA expression".to_string(),
                                ))));
                            }

                            let new_env = Environment::new_child(env);
                            let func = interp(expr_val, &new_env)?;
                            match func {
                                LispVal::Lambda(_) => {
                                    new_env.set(name_sym.borrow().name.clone(), func.clone());
                                    Ok(TcoStep::Done(Ok(func)))
                                }
                                _ => Ok(TcoStep::Done(Err(LispError::Generic(
                                    "LABEL expression must evaluate to a function".to_string(),
                                )))),
                            }
                        } else {
                            Ok(TcoStep::Done(Err(crate::type_error(
                                "LABEL name must be a symbol".to_string(),
                            ))))
                        }
                    }
                    SpecialForm::Define => {
                        let defs = parts(rest, "DEFINE")?;
                        if defs.len() != 1 {
                            return Ok(TcoStep::Done(Err(LispError::Generic(
                                "DEFINE takes a list of definitions".to_string(),
                            ))));
                        }
                        // DEFINE may be called with or without a quote:
                        //   (define '((name val) ...))  — evaluate (strips the quote)
                        //   (define  ((name val) ...))  — raw list, use directly
                        let (def_list_val, quoted) = match &defs[0] {
                            LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "QUOTE") => {
                                (interp(&defs[0], env)?, true)
                            }
                            _ => (defs[0].clone(), false),
                        };
                        let def_list = parts(&def_list_val, "DEFINE definitions")?;
                        let mut defined_names = vec![];
                        for def in def_list.iter() {
                            let def_pair = parts(def, "DEFINE pair")?;
                            if def_pair.len() != 2 {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "Each definition must be a pair of name and value".to_string(),
                                ))));
                            }
                            if let LispVal::Symbol(s) = &def_pair[0] {
                                let name = s.borrow().name.clone();
                                check_global(env, &name, "DEFINE")?;
                                // Quoted definitions are data, so new code
                                // each time: not expanded, not paid for.
                                let v = if quoted {
                                    super::expand::eval(&def_pair[1], env)?
                                } else {
                                    interp(&def_pair[1], env)?
                                };
                                env.set(name.clone(), v.clone());
                                // Also set EXPR on the symbol's plist (Lisp 1.5: define = deflist[x;EXPR])
                                s.borrow_mut().plist.insert("EXPR".to_string(), v);
                                defined_names.push(LispVal::Symbol(s.clone()));
                            } else {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "Definition name must be a symbol".to_string(),
                                ))));
                            }
                        }
                        Ok(TcoStep::Done(Ok(vec_to_list(defined_names))))
                    }
                    SpecialForm::Defexpr | SpecialForm::Defmacro => {
                        let is_defexpr = matches!(sf_tag, Some(SpecialForm::Defexpr));
                        let form_name = if is_defexpr { "DEFEXPR" } else { "DEFMACRO" };
                        charge_kernel_fuel_n(DEFINITION_PRICE)?;
                        let args = parts(rest, form_name)?;
                        if args.len() < 3 || args.len() > 4 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(format!(
                                "{} takes three or four arguments",
                                form_name
                            )))));
                        }
                        if let LispVal::Symbol(name_sym) = &args[0] {
                            check_global(env, &name_sym.borrow().name, form_name)?;
                            let params = &args[1];
                            let mut body_idx = 2;
                            let mut docstring: Option<LispVal> = None;
                            if args.len() == 4 {
                                if let LispVal::String(doc) = &args[2] {
                                    // Publish only after construction succeeds:
                                    // a rejected definition (e.g. duplicate
                                    // parameters, #803) must not leave its
                                    // docstring on the still-installed callable.
                                    docstring = Some(LispVal::String(doc.clone()));
                                    body_idx = 3;
                                } else {
                                    return Ok(TcoStep::Done(Err(crate::type_error(
                                        "docstring must be a string".to_string(),
                                    ))));
                                }
                            }
                            let body = &args[body_idx];
                            let func = if is_defexpr {
                                make_fexpr(params, body, env)?
                            } else {
                                make_macro(params, body, env)?
                            };
                            if let Some(doc) = docstring {
                                name_sym
                                    .borrow_mut()
                                    .plist
                                    .insert("docstring".to_string(), doc);
                            }
                            // Bind the name into a local first: env.set may write
                            // the symbol's global value cell, which needs a mutable
                            // borrow of this very symbol — so the read borrow must
                            // be released before the call.
                            let def_name = name_sym.borrow().name.clone();
                            env.set(def_name, func);
                            Ok(TcoStep::Done(Ok(LispVal::Symbol(name_sym.clone()))))
                        } else {
                            Ok(TcoStep::Done(Err(crate::type_error(format!(
                                "{} requires a symbol as its first argument",
                                form_name
                            )))))
                        }
                    }
                    // Dynamic-extent guard fences (#320): kernel special
                    // forms with RAII restore. There is deliberately NO
                    // Lisp-callable way to widen either state — the save/
                    // restore happens in this Rust frame only.
                    SpecialForm::WithFuel => {
                        let forms = parts(rest, "WITH-FUEL")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "with-fuel requires a budget and body".to_string(),
                            ))));
                        }
                        let budget = match interp(&forms[0], env) {
                            Ok(LispVal::Number(n)) if n >= 0 => n as u64,
                            Ok(other) => {
                                return Ok(TcoStep::Done(Err(crate::number_error(
                                    &other,
                                    format!(
                                        "with-fuel: budget must be a non-negative integer, got {}",
                                        crate::printer::print(&other)
                                    ),
                                ))));
                            }
                            Err(e) => return Ok(TcoStep::Done(Err(e))),
                        };
                        crate::evaluator::core::fuel_fence_enter(budget);
                        let mut result = Ok(LispVal::Nil);
                        for f in &forms[1..] {
                            result = interp(f, env);
                            if result.is_err() {
                                break;
                            }
                        }
                        // Runs on error paths too.
                        crate::evaluator::core::fuel_fence_leave();
                        // This is the OWNING fence for any FuelExhausted that
                        // reached here (issue #457): it rode the
                        // Return/Go/Throw/ReturnFrom-style propagation path
                        // past any guest HANDLER-CASE positioned inside this
                        // very fence, so it is only now — on the way back out
                        // to code OUTSIDE the fence — converted into the
                        // ordinary catchable condition guest code expects.
                        let result = match result {
                            Err(LispError::FuelExhausted) => Err(LispError::native(
                                crate::ConditionClass::ResourceExhausted,
                                "fuel exhausted (kernel step budget)".to_string(),
                            )),
                            other => other,
                        };
                        Ok(TcoStep::Done(result))
                    }
                    SpecialForm::WithCapabilities => {
                        let forms = parts(rest, "WITH-CAPABILITIES")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "with-capabilities requires a capability list and body".to_string(),
                            ))));
                        }
                        let requested = match interp(&forms[0], env) {
                            Ok(v) => v,
                            Err(e) => return Ok(TcoStep::Done(Err(e))),
                        };
                        let mut names: Vec<String> = Vec::new();
                        let mut cur = requested;
                        loop {
                            match &cur {
                                LispVal::Nil => break,
                                LispVal::Cons(cell4) => {
                                    let car = &cell4.car;
                                    let cdr = &cell4.cdr;
                                    match car {
                                        LispVal::Symbol(sym) => {
                                            names.push(sym.borrow().name.clone())
                                        }
                                        other => {
                                            return Ok(TcoStep::Done(Err(crate::type_error(
                                                format!(
                                                    "with-capabilities: capabilities must be symbols, got {}",
                                                    crate::printer::print(other)
                                                ),
                                            ))));
                                        }
                                    }
                                    cur = cdr.clone();
                                }
                                _ => {
                                    return Ok(TcoStep::Done(Err(crate::type_error(
                                        "with-capabilities: capability list must be a proper list"
                                            .to_string(),
                                    ))));
                                }
                            }
                        }
                        // Attenuation only: intersect with any enclosing mask.
                        let prev = crate::evaluator::core::cap_mask_get();
                        let new_mask = match &prev {
                            None => names,
                            Some(p) => names.into_iter().filter(|n| p.contains(n)).collect(),
                        };
                        let saved = crate::evaluator::core::cap_mask_set(Some(new_mask));
                        // The fence saves the condition flags and restores them
                        // on every exit (value, error, throw): code inside sees
                        // the outer flags, and no flag change inside leaks out
                        // (#1001).
                        let saved_flags = env.flags_snapshot();
                        let mut result = Ok(LispVal::Nil);
                        for f in &forms[1..] {
                            result = interp(f, env);
                            if result.is_err() {
                                break;
                            }
                        }
                        env.flags_restore(&saved_flags);
                        crate::evaluator::core::cap_mask_set(saved);
                        Ok(TcoStep::Done(result))
                    }
                    SpecialForm::DefunTyped => {
                        // Type-check + compile into the shared typed registry,
                        // then install a Native entry so the typed function is
                        // callable from ordinary (untyped) Lisp code through the
                        // membrane. This is how the typed subset "lands" in the
                        // running language.
                        let form = LispVal::cons(first.clone(), rest.clone());
                        check_definable_head(rest, env, "DEFUN-TYPED")?;
                        charge_kernel_fuel_n(DEFINITION_PRICE)?;
                        // The types are checked at every evaluation.
                        prices::charge_tree(&form)?;
                        match env.jit_define(&form) {
                            Ok(name) => {
                                let items = list_to_vec_ctx(rest, "DEFUN-TYPED")?;
                                let params = list_to_vec_ctx(&items[1], "DEFUN-TYPED params")?;
                                let names: Vec<LispVal> = params
                                    .iter()
                                    .map(|p| match p {
                                        LispVal::Cons(typed) => typed.car.clone(),
                                        other => other.clone(),
                                    })
                                    .collect();
                                if let Some(id) = env.jit_id(&name) {
                                    super::metered::record_typed(
                                        id,
                                        &vec_to_list(names),
                                        &items[2..],
                                        env,
                                    )?;
                                }
                                env.set(name.clone(), make_typed_native(name.clone(), env));
                                reanalyze_retired(env);
                                let sym = env.intern_symbol(&name);
                                sym.borrow_mut()
                                    .plist
                                    .insert("source-form".to_string(), form.clone());
                                // Record call-graph-friendly `(params . body)`
                                // directly: DEFUN-TYPED's paramlist entries are
                                // typed pairs `(ARG TY)`, not bare symbols, so a
                                // Lisp-layer consumer would otherwise need to
                                // know that shape to strip the type annotations.
                                if let Ok(items) = list_to_vec_ctx(rest, "DEFUN-TYPED")
                                    && items.len() >= 2
                                    && let Ok(param_forms) =
                                        list_to_vec_ctx(&items[1], "DEFUN-TYPED params")
                                {
                                    let cg_param_names: Vec<LispVal> = param_forms
                                        .iter()
                                        .map(|p| match p {
                                            LispVal::Cons(cell3) => {
                                                let car = &cell3.car;
                                                car.clone()
                                            }
                                            other => other.clone(),
                                        })
                                        .collect();
                                    let body_forms: Vec<LispVal> = items[2..].to_vec();
                                    let cg_info = LispVal::cons(
                                        vec_to_list(cg_param_names),
                                        vec_to_list(body_forms),
                                    );
                                    sym.borrow_mut()
                                        .plist
                                        .insert("CALL-GRAPH-INFO".to_string(), cg_info);
                                }
                                // Invalidation hooks (#230)
                                sym.borrow_mut().plist.remove("pure-checked");
                                invalidate_call_graph(&name, env);
                                Ok(TcoStep::Done(Ok(LispVal::Symbol(sym))))
                            }
                            Err(e) => Ok(TcoStep::Done(Err(LispError::Generic(e)))),
                        }
                    }
                    SpecialForm::DefunStar => eval_defun_star(rest, env),
                    SpecialForm::JitOptimize => {
                        // Under a fuel budget nothing is compiled: metered
                        // calls run the source, and the compiler's work is not
                        // paid for (docs/fuel.md F10).
                        if crate::evaluator::core::kernel_fuel_armed() {
                            return Ok(TcoStep::Done(Ok(LispVal::Symbol(
                                env.intern_symbol("COMPILE-DISABLED-BY-GUARD"),
                            ))));
                        }
                        // Best-effort, transparent typed compilation of an
                        // already-defined (un-annotated) function: try HM
                        // inference over its lambda body; on success, rebind the
                        // name to an auto-typed membrane that fast-paths typed
                        // calls and falls back to the original closure. Never
                        // errors — a function that cannot be typed is left as is.
                        // Usable two ways: `(jit-optimize name)` on an already
                        // defined function, or `(jit-optimize (defun f ...))`
                        // (the inner form is evaluated and its result symbol is
                        // optimized). Distinct from the Lisp-layer `optimize`,
                        // which rewrites a quoted *form*.
                        let args = list_to_vec_ctx(rest, "JIT-OPTIMIZE")?;
                        let sym = match args.first() {
                            Some(LispVal::Symbol(s)) => Some(s.clone()),
                            Some(form) => match super::expand::eval_entered(form, env)? {
                                LispVal::Symbol(ref s) => Some(s.clone()),
                                _ => None,
                            },
                            None => None,
                        };
                        match sym {
                            Some(s) => {
                                let name = s.borrow().name.clone();
                                // Hard compile policy (issue #168): a
                                // no-compile declaration pins the function
                                // to the tree-walker — report, don't compile.
                                let no_compile = matches!(
                                    s.borrow().plist.get("no-compile"),
                                    Some(v) if !matches!(v, LispVal::Nil)
                                );
                                if no_compile {
                                    return Ok(TcoStep::Done(Ok(LispVal::string(format!(
                                        "{name}: compile disabled by declaration"
                                    )))));
                                }
                                let status = optimize_function(&name, env);
                                s.borrow_mut().plist.remove("pure-checked");
                                invalidate_call_graph(&name, env);
                                Ok(TcoStep::Done(Ok(LispVal::string(status))))
                            }
                            None => Ok(TcoStep::Done(Ok(LispVal::Nil))),
                        }
                    }
                    SpecialForm::CheckType => {
                        // Type-check a function name or an arbitrary expression.
                        //
                        // `(check-type name)` / `(check-type 'name)` — function lookup.
                        // `(check-type expr)` -- elaborate `expr` in checker
                        //   mode and report the inferred type.  The form is
                        //   never evaluated (#791): an opaque form reports
                        //   the gradual top type `any`, and an inline
                        //   `(defun id (x) x)` reports the inferred scheme
                        //   without defining the function.
                        let cargs = list_to_vec_ctx(rest, "CHECK-TYPE")?;
                        let arg = cargs.first();
                        let msg = match arg {
                            // Bare symbol → function lookup
                            Some(LispVal::Symbol(s)) => check_function(&s.borrow().name, env),
                            // Quoted symbol `'name` → function lookup
                            Some(LispVal::Cons(c)) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "QUOTE") =>
                            {
                                // (quote name) where name is a symbol → function lookup
                                if let LispVal::Cons(q) = &c.cdr
                                    && q.cdr == LispVal::Nil
                                    && let LispVal::Symbol(s) = &q.car
                                {
                                    check_function(&s.borrow().name, env)
                                } else {
                                    "check-type: malformed quoted form".to_string()
                                }
                            }
                            // Any other form: an inline `defun` reports its
                            // inferred scheme; anything else goes through
                            // checker elaboration. Never evaluate:
                            // check-type is a static query, so an opaque
                            // form reports the gradual top type instead of
                            // running its effects (#791).
                            Some(expr) => match check_defun_form(expr, env) {
                                Some(msg) => msg,
                                None => match env.jit_check_expr(expr) {
                                    Err(e) => format!("type error: {e}"),
                                    Ok(t) => t,
                                },
                            },
                            None => "check-type: expected an argument".to_string(),
                        };
                        Ok(TcoStep::Done(Ok(LispVal::string(msg))))
                    }
                    SpecialForm::DefstructTyped => {
                        // Register a typed struct and install membrane entries for
                        // its generated accessors (make-NAME / NAME-FIELD /
                        // set-NAME-FIELD), so structs are usable from untyped Lisp.
                        let form = LispVal::cons(first.clone(), rest.clone());
                        prices::charge_tree(&form)?;
                        check_struct_names(rest, env)?;
                        match env.jit_define_struct(&form) {
                            Ok(names) => {
                                super::metered::record_struct(&names, env);
                                let mut installed = Vec::with_capacity(names.len());
                                for n in names {
                                    env.set(n.clone(), make_typed_native(n.clone(), env));
                                    installed.push(LispVal::Symbol(env.intern_symbol(&n)));
                                }
                                Ok(TcoStep::Done(Ok(vec_to_list(installed))))
                            }
                            Err(e) => Ok(TcoStep::Done(Err(LispError::Generic(e)))),
                        }
                    }
                    SpecialForm::DeclareTyped => {
                        // Forward-declare a typed signature (for REPL-level mutual
                        // recursion). Installs the same membrane entry; calling it
                        // before the body is defined returns a clean error.
                        let form = LispVal::cons(first.clone(), rest.clone());
                        check_definable_head(rest, env, "DECLARE-TYPED")?;
                        prices::charge_tree(&form)?;
                        match env.jit_declare(&form) {
                            Ok(name) => {
                                env.set(name.clone(), make_typed_native(name.clone(), env));
                                Ok(TcoStep::Done(Ok(LispVal::Symbol(env.intern_symbol(&name)))))
                            }
                            Err(e) => Ok(TcoStep::Done(Err(LispError::Generic(e)))),
                        }
                    }
                    SpecialForm::Progn => {
                        let forms = parts(rest, "PROGN")?;
                        if forms.is_empty() {
                            return Ok(TcoStep::Done(Ok(LispVal::Nil)));
                        }
                        for form in &forms[..forms.len() - 1] {
                            interp(form, env)?;
                        }
                        Ok(TcoStep::TailCall(
                            forms.last().expect("PROGN body is non-empty").clone(),
                            env.clone(),
                        ))
                    }
                    SpecialForm::Setq => {
                        // SETQ: Set a variable's value
                        // (SETQ var1 val1 var2 val2 ...)
                        // NOTE: If a variable doesn't exist, SETQ will CREATE it in the
                        // current environment. This is intentional behavior that allows
                        // dynamic variable creation. The newly created variable is NOT
                        // "undefined" - it takes on the value provided to SETQ.
                        // This behavior differs from some Lisp dialects that require
                        // variables to be declared before assignment.
                        // Walk the (var val var val ...) chain in place — no
                        // intermediate Vec — since SETQ runs in every loop body.
                        let mut last_val = LispVal::Nil;
                        let mut cur = rest;
                        loop {
                            let LispVal::Cons(cell2) = cur else {
                                if *cur == LispVal::Nil {
                                    break;
                                }
                                return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                    "SETQ requires an even number of arguments".to_string(),
                                ))));
                            };
                            let var = &cell2.car;
                            let cdr = &cell2.cdr;
                            let LispVal::Cons(cell1) = cdr else {
                                return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                    "SETQ requires an even number of arguments".to_string(),
                                ))));
                            };
                            let val_expr = &cell1.car;
                            let tail = &cell1.cdr;
                            if let LispVal::Symbol(s) = var {
                                // Release the read borrow before update: a global
                                // SETQ writes the symbol's value cell (borrow_mut).
                                let var_name = s.borrow().name.clone();
                                if let Err(e) = check_bindable(&var_name, "SETQ") {
                                    return Ok(TcoStep::Done(Err(e)));
                                }
                                let v = interp(val_expr, env)?;
                                // Symbol-aware update: a gensym target writes
                                // its own cell/frame entry, not an interned
                                // twin minted from the name (issue #285).
                                prices::variable(s, env)?;
                                if !Environment::try_update_sym(env, s, v.clone()) {
                                    return Ok(TcoStep::Done(Err(locked_error(&var_name, "SETQ"))));
                                }
                                last_val = v;
                            } else {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "SETQ variable name must be a symbol".to_string(),
                                ))));
                            }
                            cur = tail;
                        }
                        Ok(TcoStep::Done(Ok(last_val)))
                    }
                    SpecialForm::Prog => {
                        let args = parts(rest, "PROG")?;
                        if args.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "PROG requires at least a var list".to_string(),
                            ))));
                        }

                        let var_list = parts(&args[0], "PROG variables")?;
                        let body = &args[1..];

                        let prog_env = Environment::new_child(env);
                        let has_dyn = prog_env.has_any_dynamic();
                        let mut prog_guards: Vec<DynamicBinding> = Vec::new();

                        prices::charge_names(var_list.len())?;
                        for var in var_list.iter() {
                            if let LispVal::Symbol(s) = var {
                                if let Err(e) = check_bindable(&s.borrow().name, "PROG") {
                                    return Ok(TcoStep::Done(Err(e)));
                                }
                                let sb = s.borrow();
                                if has_dyn && env.is_special(&sb) {
                                    drop(sb);
                                    prog_guards
                                        .push(DynamicBinding::install(s.clone(), LispVal::Nil));
                                } else {
                                    prog_env.set_id(sb.id, LispVal::Nil);
                                }
                            } else {
                                return Ok(TcoStep::Done(Err(LispError::Generic(
                                    "PROG variable list must contain only symbols".to_string(),
                                ))));
                            }
                        }

                        let labels = args.labels();

                        let mut pc = 0;
                        let result = loop {
                            if pc >= body.len() {
                                break Ok(LispVal::Nil); // Fell off the end
                            }

                            let item = &body[pc];

                            // If it's a label, just skip it.
                            if let LispVal::Symbol(_) = item {
                                pc += 1;
                                continue;
                            }

                            match interp(item, &prog_env) {
                                Ok(_) => {
                                    pc += 1;
                                }
                                Err(LispError::Return(val)) => {
                                    break Ok(*val);
                                }
                                Err(LispError::Go(label)) => {
                                    if let Some(new_pc) = labels.get(&label) {
                                        pc = *new_pc;
                                    } else {
                                        break Err(LispError::Generic(format!(
                                            "GO: label not found in PROG: {label}"
                                        )));
                                    }
                                }
                                Err(e) => {
                                    break Err(e);
                                }
                            }
                        };
                        Ok(TcoStep::Done(result))
                    }
                    SpecialForm::Return => {
                        let args = parts(rest, "RETURN")?;
                        if args.len() != 1 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "RETURN takes exactly one argument".to_string(),
                            ))));
                        }
                        let retval = interp(&args[0], env)?;
                        Ok(TcoStep::Done(Err(LispError::Return(Box::new(retval)))))
                    }
                    SpecialForm::Go => {
                        let args = parts(rest, "GO")?;
                        if args.len() != 1 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "GO takes exactly one argument".to_string(),
                            ))));
                        }
                        if let LispVal::Symbol(s) = &args[0] {
                            Ok(TcoStep::Done(Err(LispError::Go(s.borrow().name.clone()))))
                        } else {
                            Ok(TcoStep::Done(Err(crate::type_error(
                                "GO argument must be a symbol".to_string(),
                            ))))
                        }
                    }
                    SpecialForm::For => eval_for(rest, env),
                    SpecialForm::While => eval_while(rest, env),
                    SpecialForm::Let => {
                        let args = parts(rest, "LET")?;
                        if args.len() < 2 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "let requires a binding list and at least one body form"
                                    .to_string(),
                            ))));
                        }
                        let bindings_vec = parts(&args[0], "LET bindings")?;
                        let body = args.body(env);
                        let bindings = bindings_vec.bindings("LET")?;

                        // TCO: Instead of calling eval on an application form, inline the
                        // binding setup and continue the loop with the body expression.
                        //
                        // Dynamic variables use shallow binding (O(1) symbol-cell swap)
                        // rather than a local-frame entry. Each `DynamicBinding` guard
                        // saves the old cell value and restores it on drop, so all exit
                        // paths — normal return, `?` early return, THROW, GO, errors —
                        // correctly restore the previous dynamic binding.
                        let let_env = Environment::new_child(env);
                        let mut dynamic_guards: Vec<DynamicBinding> = Vec::new();
                        // LET is parallel: evaluate every init against the outer
                        // state first, then install the bindings. Installing a
                        // dynamic binding as we go would let a later init read an
                        // earlier binding's new value.
                        let mut bound = Vec::new();
                        for (param, arg_expr) in bindings {
                            if let LispVal::Symbol(s) = param {
                                if let Err(e) = check_bindable(&s.borrow().name, "LET") {
                                    return Ok(TcoStep::Done(Err(e)));
                                }
                                bound.push((s, interp(arg_expr, env)?));
                            } else {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "let binding name must be a symbol".to_string(),
                                ))));
                            }
                        }
                        for (s, v) in bound {
                            let sb = s.borrow();
                            if env.is_special(&sb) {
                                // Shallow binding: install value in the symbol cell.
                                drop(sb);
                                dynamic_guards.push(DynamicBinding::install(s.clone(), v));
                            } else {
                                let id = sb.id;
                                drop(sb);
                                let_env.set_id(id, v);
                            }
                        }
                        if dynamic_guards.is_empty() {
                            Ok(TcoStep::TailCall(body, let_env))
                        } else {
                            Ok(TcoStep::TailCallWithGuards(body, let_env, dynamic_guards))
                        }
                    }
                    // let* binds sequentially in a SINGLE frame: each binding is
                    // evaluated in that frame and then written into it, so later
                    // bindings see earlier ones without allocating a frame per
                    // binding (the difference from desugaring to nested LETs).
                    // Dynamic variables use shallow binding here too; later
                    // bindings in the same let* that reference a just-bound
                    // dynamic variable see the newly installed symbol-cell value.
                    SpecialForm::LetStar => {
                        let args = parts(rest, "LET*")?;
                        if args.len() < 2 {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "let* requires a binding list and at least one body form"
                                    .to_string(),
                            ))));
                        }
                        let bindings_vec = parts(&args[0], "LET* bindings")?;
                        let body = args.body(env);

                        let let_env = Environment::new_child(env);
                        let mut dynamic_guards: Vec<DynamicBinding> = Vec::new();
                        for binding in bindings_vec.iter() {
                            let Some((name, init)) = pair(binding) else {
                                return Ok(TcoStep::Done(Err(LispError::Generic(format!(
                                    "LET*: each binding must be (NAME VALUE), got {}",
                                    err_val(binding)
                                )))));
                            };
                            if let LispVal::Symbol(s) = name {
                                if let Err(e) = check_bindable(&s.borrow().name, "LET*") {
                                    return Ok(TcoStep::Done(Err(e)));
                                }
                                let v = interp(init, &let_env)?;
                                let sb = s.borrow();
                                if env.is_special(&sb) {
                                    drop(sb);
                                    dynamic_guards.push(DynamicBinding::install(s.clone(), v));
                                } else {
                                    let id = sb.id;
                                    drop(sb);
                                    let_env.set_id(id, v);
                                }
                            } else {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "let* binding name must be a symbol".to_string(),
                                ))));
                            }
                        }
                        if dynamic_guards.is_empty() {
                            Ok(TcoStep::TailCall(body, let_env))
                        } else {
                            Ok(TcoStep::TailCallWithGuards(body, let_env, dynamic_guards))
                        }
                    }
                    SpecialForm::Macro => {
                        // Anonymous macro constructor: `(macro (params...) body...)`
                        // yields a Macro *value* (the symmetric completion of
                        // LAMBDA→Lambda and VAU→Vau). This is what lets `macrolet`
                        // live entirely in the Lisp layer as a let-over-constructor.
                        let args = parts(rest, "MACRO")?;
                        if args.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "macro requires a parameter list".to_string(),
                            ))));
                        }
                        let body = match args.len() {
                            1 => LispVal::Nil,
                            _ => args.body(env),
                        };
                        Ok(TcoStep::Done(make_macro(&args[0], &body, env)))
                    }
                    SpecialForm::Fexpr => {
                        // Anonymous fexpr constructor: `(fexpr (params...) body...)`
                        // yields a Fexpr value (symmetric with MACRO/VAU). Backs the
                        // Lisp-layer `fexprlet`.
                        let args = parts(rest, "FEXPR")?;
                        if args.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "fexpr requires a parameter list".to_string(),
                            ))));
                        }
                        let body = match args.len() {
                            1 => LispVal::Nil,
                            _ => args.body(env),
                        };
                        Ok(TcoStep::Done(make_fexpr(&args[0], &body, env)))
                    }
                    SpecialForm::Vau => {
                        // (vau (operands-param env-param) body...)
                        // operands-param receives the unevaluated operand list;
                        // env-param receives the caller's environment.
                        let args = parts(rest, "VAU")?;
                        if args.is_empty() {
                            return Ok(TcoStep::Done(Err(crate::argument_count_error(
                                "vau requires at least a parameter list".to_string(),
                            ))));
                        }
                        let param_list = parts(&args[0], "VAU params")?;
                        if param_list.len() != 2 {
                            return Ok(TcoStep::Done(Err(LispError::Generic(
                                "vau parameter list must have exactly two symbols: (operands-param env-param)".to_string(),
                            ))));
                        }
                        // A parameter tree (#776). Its leaves are collected
                        // here for the duplicate and dynamic checks below.
                        let mut tree_leaves: Vec<(u32, String)> = Vec::new();
                        let operands_tree = match &param_list[0] {
                            LispVal::Symbol(_) => None,
                            LispVal::Nil | LispVal::Cons(_) => {
                                match super::vau_tree::parse(&param_list[0], env, &mut tree_leaves)
                                {
                                    Ok(tree) => Some(Shared::new(tree)),
                                    Err(e) => return Ok(TcoStep::Done(Err(e))),
                                }
                            }
                            _ => {
                                return Ok(TcoStep::Done(Err(crate::type_error(
                                    "vau operands parameter must be a symbol or a parameter list"
                                        .to_string(),
                                ))));
                            }
                        };
                        let (op_param, op_param_id) = if operands_tree.is_some() {
                            (String::new(), u32::MAX)
                        } else if let LispVal::Symbol(s) = &param_list[0] {
                            {
                                let sb = s.borrow();
                                if let Err(e) = check_param_name(&sb.name, "vau") {
                                    return Ok(TcoStep::Done(Err(e)));
                                }
                            }
                            let name = s.borrow().name.clone();
                            // Use the canonical per-table binder id for this
                            // symbol object (issue #462, matching
                            // make_fexpr/make_macro/build_lambda), not the
                            // raw `sb.id` field -- a gensym'd or foreign-
                            // symbol-table parameter name must bind the id
                            // the body's references to that symbol actually
                            // resolve to.
                            (name, env.binder_id(s))
                        } else {
                            return Ok(TcoStep::Done(Err(crate::type_error(
                                "vau operands parameter must be a symbol".to_string(),
                            ))));
                        };
                        let (env_param, env_param_id) = if let LispVal::Symbol(s) = &param_list[1] {
                            {
                                let sb = s.borrow();
                                if let Err(e) = check_param_name(&sb.name, "vau") {
                                    return Ok(TcoStep::Done(Err(e)));
                                }
                            }
                            let name = s.borrow().name.clone();
                            (name, env.binder_id(s))
                        } else {
                            return Ok(TcoStep::Done(Err(crate::type_error(
                                "vau environment parameter must be a symbol".to_string(),
                            ))));
                        };
                        // The binders of a tree, with the environment parameter.
                        // `#ignore` binds nothing, so it is never a duplicate.
                        let mut tree_binders = tree_leaves;
                        if operands_tree.is_some() && env_param != crate::IGNORE_MARKER {
                            tree_binders.push((env_param_id, env_param.clone()));
                        }
                        if operands_tree.is_some() {
                            if let Err(e) = check_duplicate_params(
                                tree_binders.iter().map(|(id, name)| (*id, name.as_str())),
                                "vau",
                            ) {
                                return Ok(TcoStep::Done(Err(e)));
                            }
                        } else if op_param_id == env_param_id && op_param != crate::IGNORE_MARKER {
                            return Ok(TcoStep::Done(Err(LispError::Generic(format!(
                                "duplicate parameter {op_param} in vau parameter list"
                            )))));
                        }
                        let body = args.body(env);
                        // Compile the body once at definition time so it
                        // keeps the bindings and references resolved then
                        // (#800, #819).
                        let (compiled_body, elaborated_at) =
                            super::compile::vau_body(&args[0], &body, env)?;
                        let dynamic_params = if operands_tree.is_some() {
                            super::functions::dynamic_ids(
                                tree_binders.iter().map(|(id, _)| *id),
                                elaborated_at,
                                env,
                            )
                        } else {
                            super::functions::dynamic_ids(
                                [op_param_id, env_param_id],
                                elaborated_at,
                                env,
                            )
                        };
                        Ok(TcoStep::Done(Ok(LispVal::Vau(Shared::new(crate::Vau {
                            dynamic_params,
                            elaborated_at,
                            operands_param: op_param,
                            env_param,
                            body: Box::new(body),
                            env: env.clone(),
                            operands_param_id: op_param_id,
                            operands_tree,
                            env_param_id,
                            compiled: Some(compiled_body),
                        })))))
                    }
                }
            } else {
                // Non-symbol head: evaluate and apply directly.
                eval_application(first, rest, env)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// defun* — unified smart function definition (#170)
// ---------------------------------------------------------------------------
//
// Accepted parameter styles (all auto-detected):
//   classic arglist : (defun* name (a b)        body...)   ; like defun
//   classic + types : (defun* name ((a int64) b) body...)
//   flat bare       : (defun* name a b          body...)
//   flat typed      : (defun* name (a int64) (b int64) body...)
// An optional bare type keyword after the params is the return type, and an
// optional leading string is a docstring:
//   (defun* name "doc" (a int64) (b int64) int64 body...)
//
// Dispatch rules:
//   1. Parse params (each Some(ty) pinned / None inferred) + optional ret type.
//   2. Call jit_define_partial: seeds fresh vars for unspecified slots.
//   3. On success:  install a typed-native membrane + store source-form on plist.
//      On failure:  install a plain lambda (silent if no hints given; note if hints).
//
// Note policy — eprintln with `;` prefix so it reads as a Lisp comment:
//   • Inferred (any None slot) + compiled  →  "; defun* NAME : sig  [compiled]"
//   • Had hints + failed to compile        →  "; defun* NAME: could not compile (why)"
//   • All specified + compiled             →  silent (expected)
//   • No hints + failed to compile         →  silent (expected)

/// One parameter of a `defun*`: name + optional pinned type (`None` = inferred).
type StarParam = (String, Option<crate::jit::Ty>);

/// Parse one element of a *classic* arglist (`sym` or `(sym ty)` or `(sym)`).
fn classic_arglist_param(item: &LispVal) -> Result<StarParam, LispError> {
    match item {
        LispVal::Symbol(s) => Ok((s.borrow().name.clone(), None)),
        LispVal::Cons(cell2) => {
            let car = &cell2.car;
            let cdr = &cell2.cdr;
            if let LispVal::Symbol(s) = car {
                let ty = match cdr {
                    LispVal::Nil => None,
                    LispVal::Cons(cell1) => {
                        let ty_form = &cell1.car;
                        crate::jit::try_parse_ty_simple(ty_form)
                    }
                    _ => None,
                };
                Ok((s.borrow().name.clone(), ty))
            } else {
                Err(crate::type_error(
                    "defun*: parameter name must be a symbol".to_string(),
                ))
            }
        }
        _ => Err(LispError::Generic(
            "defun*: malformed parameter".to_string(),
        )),
    }
}

/// Parse the parameter section of a `defun*`, starting at `items[start]`.
/// Returns the params and the index of the first post-parameter item (where the
/// optional return-type / body begins). Handles classic arglists, flat bare
/// symbols, and flat typed groups (see the module comment above).
pub(crate) fn parse_star_params(
    items: &[LispVal],
    start: usize,
) -> Result<(Vec<StarParam>, usize), LispError> {
    let mut params: Vec<StarParam> = Vec::new();
    let mut i = start;

    // Leading `()` or a non-param-shaped list in first position = classic arglist.
    match items.get(i) {
        // Empty arglist: (defun* f () body...)
        Some(LispVal::Nil) => return Ok((params, i + 1)),
        Some(item @ LispVal::Cons(cell2)) => {
            let car = &cell2.car;
            let cdr = &cell2.cdr;
            // Is this a single flat typed/inferred param — `(sym TYPE)` or `(sym)`?
            // If so, fall through to the flat loop; otherwise it's a classic arglist.
            let is_single_flat_param = matches!(car, LispVal::Symbol(_))
                && match cdr {
                    LispVal::Nil => true, // (sym)
                    LispVal::Cons(cell1) => {
                        let ty = &cell1.car;
                        let nil = &cell1.cdr;
                        *nil == LispVal::Nil && crate::jit::try_parse_ty_simple(ty).is_some()
                    }
                    _ => false,
                };
            if !is_single_flat_param {
                // Classic arglist: this one list holds every parameter.
                for elem in list_to_vec_ctx(item, "DEFUN* arglist")? {
                    params.push(classic_arglist_param(&elem)?);
                }
                return Ok((params, i + 1));
            }
        }
        _ => {}
    }

    // Flat style: collect consecutive `sym` / `(sym ty)` / `(sym)` until a bare
    // type keyword (return type) or a non-parameter form (body) is reached.
    while i < items.len() {
        match &items[i] {
            LispVal::Symbol(s) => {
                if crate::jit::try_parse_ty_simple(&items[i]).is_some() {
                    break; // bare type keyword → return-type position
                }
                params.push((s.borrow().name.clone(), None));
                i += 1;
            }
            LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(_)) => {
                let sname = if let LispVal::Symbol(s) = &c.car {
                    s.borrow().name.clone()
                } else {
                    unreachable!()
                };
                match &c.cdr {
                    LispVal::Nil => {
                        params.push((sname, None)); // (sym)
                        i += 1;
                    }
                    LispVal::Cons(t)
                        if t.cdr == LispVal::Nil
                            && crate::jit::try_parse_ty_simple(&t.car).is_some() =>
                    {
                        params.push((sname, crate::jit::try_parse_ty_simple(&t.car))); // (sym ty)
                        i += 1;
                    }
                    _ => break, // not a flat param → body
                }
            }
            _ => break, // number, string, nested call, … → body
        }
    }
    Ok((params, i))
}

/// Invalidate the call-graph entry for `name` so stale callee data doesn't
/// survive a redefinition (#230).  Removes the `$call-graph` hash entry and
/// pushes the name onto `$cg-pending` (both are Lisp-layer globals).
fn invalidate_call_graph(name: &str, env: &Shared<Environment>) {
    let name_sym = env.intern_symbol(name);
    let name_val = LispVal::Symbol(name_sym.clone());
    // remhash $call-graph name
    let cg_sym = env.intern_symbol("$CALL-GRAPH");
    let ht_opt = cg_sym.borrow().value.clone();
    if let Some(LispVal::HashTable(ref ht)) = ht_opt {
        ht.borrow_mut().remove(&name_val);
        crate::environment::note_global_write();
    }
    // push name onto $cg-pending
    let pending_sym = env.intern_symbol("$CG-PENDING");
    let old = pending_sym.borrow().value.clone().unwrap_or(LispVal::Nil);
    pending_sym.borrow_mut().value = Some(LispVal::cons(name_val, old));
    crate::environment::note_global_write();
}

/// Check a definition of `name` in `env`: global only in the root frame,
/// since a definition inside a `let` or a function body is local to it.
fn check_global(env: &Environment, name: &str, context: &str) -> Result<(), LispError> {
    if env.is_root_frame() {
        check_redefinable(env, name, context)
    } else {
        check_definable(name, context)
    }
}

/// Refuse a `(defstruct-typed Name (field type)...)` that would define a
/// locked name, before anything is registered. A malformed form is left to its
/// own parser.
fn check_struct_names(rest: &LispVal, env: &Environment) -> Result<(), LispError> {
    let items = list_to_vec_ctx(rest, "DEFSTRUCT-TYPED")?;
    let Some((LispVal::Symbol(name), fields)) = items.split_first() else {
        return Ok(());
    };
    let name = &name.borrow().name;
    let refuse_locked = |generated: String| match env.core_locks(&generated) {
        true => Err(locked_error(&generated, "DEFSTRUCT-TYPED")),
        false => Ok(()),
    };
    refuse_locked(format!("MAKE-{name}"))?;
    for field in fields {
        if let LispVal::Cons(cell) = field
            && let LispVal::Symbol(field) = &cell.car
        {
            let accessor = format!("{name}-{}", field.borrow().name);
            refuse_locked(format!("SET-{accessor}"))?;
            refuse_locked(accessor)?;
        }
    }
    Ok(())
}

/// [`check_redefinable`] for the name a typed definition form starts with:
/// `name` or `(name type)`. A malformed form is left to its own parser.
fn check_definable_head(rest: &LispVal, env: &Environment, context: &str) -> Result<(), LispError> {
    let LispVal::Cons(cell) = rest else {
        return Ok(());
    };
    let name = match &cell.car {
        LispVal::Cons(typed) => &typed.car,
        other => other,
    };
    match name {
        LispVal::Symbol(s) => check_redefinable(env, &s.borrow().name, context),
        _ => Ok(()),
    }
}

pub(super) fn eval_defun_star(
    rest: &LispVal,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    let items = list_to_vec_ctx(rest, "DEFUN*")?;
    if items.is_empty() {
        return Err(LispError::Generic("defun*: missing name".to_string()));
    }

    // --- name ---
    let name_sym = match &items[0] {
        LispVal::Symbol(s) => s.clone(),
        _ => {
            return Err(crate::type_error(
                "defun*: name must be a symbol".to_string(),
            ));
        }
    };
    let name = name_sym.borrow().name.clone();
    check_redefinable(env, &name, "DEFUN*")?;
    // One more for the cons of the operator, and the size of the rest, as the
    // types are checked at every evaluation.
    charge_kernel_fuel_n(DEFINITION_PRICE + 1)?;
    prices::charge_tree(rest)?;

    let mut i = 1usize;

    // --- optional docstring ---
    let mut docstring: Option<String> = None;
    if let Some(LispVal::String(s)) = items.get(i) {
        docstring = Some(s.to_string());
        i += 1;
    }

    // --- params (classic arglist, flat bare, or flat typed; auto-detected) ---
    let (params, next) = parse_star_params(&items, i)?;
    i = next;

    // --- optional return-type annotation ---
    let mut ret_hint: Option<crate::jit::Ty> = None;
    if let Some(ty) = items.get(i).and_then(crate::jit::try_parse_ty_simple) {
        ret_hint = Some(ty);
        i += 1;
    }

    // --- body (must be non-empty) ---
    if i >= items.len() {
        return Err(LispError::Generic(format!("defun*: {name}: no body forms")));
    }
    let body_forms: Vec<LispVal> = items[i..].to_vec();

    // ---- decide what was specified vs. inferred ----
    let had_hints = params.iter().any(|(_, t)| t.is_some()) || ret_hint.is_some();
    let had_unspecified = params.iter().any(|(_, t)| t.is_none()) || ret_hint.is_none();

    // ---- attempt typed compilation ----
    match env.jit_define_partial(&name, &params, ret_hint, &body_forms) {
        Ok((id, sig)) => {
            // Typed compilation succeeded.
            let names: Vec<LispVal> = params
                .iter()
                .map(|(n, _)| LispVal::Symbol(env.intern_symbol(n)))
                .collect();
            super::metered::record_typed(id, &vec_to_list(names), &body_forms, env)?;
            env.set(name.clone(), make_typed_native(name.clone(), env));
            reanalyze_retired(env);
            let sym = env.intern_symbol(&name);
            // Build the source form for see-source introspection.
            let source_form = LispVal::cons(
                LispVal::Symbol(env.intern_symbol("DEFUN*")),
                vec_to_list(items),
            );
            sym.borrow_mut()
                .plist
                .insert("source-form".to_string(), source_form);
            // DEFUN*'s source-form head (`DEFUN*`) has no fixed params/body
            // position — classic arglist, flat bare, and flat typed styles
            // all reconstruct differently, plus an optional docstring and
            // return-type annotation shift things further. Rather than have
            // every Lisp-layer form-shape consumer (e.g. the call graph)
            // re-derive that parse, record the already-parsed plain param
            // names and body forms directly as `(params . body)`.
            let cg_param_names: Vec<LispVal> = params
                .iter()
                .map(|(n, _)| LispVal::Symbol(env.intern_symbol(n)))
                .collect();
            let cg_info =
                LispVal::cons(vec_to_list(cg_param_names), vec_to_list(body_forms.clone()));
            sym.borrow_mut()
                .plist
                .insert("CALL-GRAPH-INFO".to_string(), cg_info);
            if let Some(doc) = docstring {
                sym.borrow_mut()
                    .plist
                    .insert("docstring".to_string(), LispVal::string(doc));
            }
            // Invalidation hooks: clear cached purity verdict and
            // stale call-graph entry so analyses stay sound (#230).
            sym.borrow_mut().plist.remove("pure-checked");
            // Loud type inference: a prior fallback's recorded reason no
            // longer applies once this (re)definition typed successfully.
            sym.borrow_mut().plist.remove(WHY_NOT_TYPED_KEY);
            invalidate_call_graph(&name, env);
            if had_unspecified {
                crate::host_stdout::warn(format_args!("; defun* {name} : {sig}  [compiled]"));
            }
            Ok(TcoStep::Done(Ok(LispVal::Symbol(sym))))
        }
        Err(reason) => {
            // Typed compilation failed — fall back to a plain lambda.
            // Build a lambda from the (unannotated) param names and body.
            let param_names: Vec<LispVal> = params
                .iter()
                .map(|(n, _)| LispVal::Symbol(env.intern_symbol(n)))
                .collect();
            let params_lv = vec_to_list(param_names);
            let body_val = if body_forms.len() == 1 {
                body_forms[0].clone()
            } else {
                let mut progn = vec![LispVal::Symbol(env.intern_symbol("PROGN"))];
                progn.extend(body_forms);
                vec_to_list(progn)
            };
            let lambda = make_lambda(&params_lv, &body_val, env)
                .map_err(|e| LispError::Generic(format!("defun* {name}: {e}")))?;
            // The name is now a plain lambda: retire any typed edition an
            // earlier definition left, or typed callers keep running it.
            env.jit_retire(&name);
            env.set(name.clone(), lambda);
            let sym = env.intern_symbol(&name);
            if let Some(doc) = docstring {
                sym.borrow_mut()
                    .plist
                    .insert("docstring".to_string(), LispVal::string(doc));
            }
            sym.borrow_mut().plist.remove("pure-checked");
            // Loud type inference (#134 follow-up): always record the
            // concrete inference-failure reason — previously this was
            // discarded silently unless the user had supplied type hints (the
            // `eprintln!` below is unchanged, still hint-gated, but
            // `why-not-typed` must report the reason for *every* fallback,
            // hinted or not).
            sym.borrow_mut().plist.insert(
                WHY_NOT_TYPED_KEY.to_string(),
                LispVal::string(reason.clone()),
            );
            invalidate_call_graph(&name, env);
            if had_hints {
                crate::host_stdout::warn(format_args!(
                    "; defun* {name}: could not compile ({reason}); using untyped lambda"
                ));
            }
            Ok(TcoStep::Done(Ok(LispVal::Symbol(sym))))
        }
    }
}
