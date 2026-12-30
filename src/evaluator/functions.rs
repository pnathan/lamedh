use super::*;
use crate::environment::DynamicBinding;
#[inline(never)]
pub(super) fn make_lambda(
    params: &LispVal,
    body: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // Compile the body once at definition time for the fast execute path.
    let number = env.elaboration_number();
    let compiled_body = super::compile::compile_lambda_body(params, body, number, env)?;
    build_lambda(params, body, compiled_body, number, env)
}

/// Construct a [`crate::Lambda`] from `params`/`body` and an already-compiled
/// body, capturing `env` as the closure's definition environment.
///
/// This is `make_lambda` minus the `compile` step: the compiled body is
/// supplied by the caller so that a lambda literal embedded in a compiled
/// function body (`Code::MakeLambda`) can reuse a body compiled once at the
/// enclosing definition's compile time instead of recompiling it on every
/// construction (issue #233).
/// Walk a parameter list that may be proper or dotted. A dotted symbol
/// tail is the classic rest-parameter shorthand — `(a b . more)` means
/// `(a b &rest more)`. Returns the proper prefix and the dotted tail
/// symbol, if any.
fn param_list_to_vec(
    params: &LispVal,
    what: &str,
) -> Result<(Vec<LispVal>, Option<LispVal>), LispError> {
    let mut vec = Vec::new();
    let mut current = params;
    while let LispVal::Cons(cell) = current {
        let car = &cell.car;
        let cdr = &cell.cdr;
        vec.push(car.clone());
        current = cdr;
    }
    match current {
        LispVal::Nil => Ok((vec, None)),
        LispVal::Symbol(_) => Ok((vec, Some(current.clone()))),
        other => Err(crate::type_error(format!(
            "{what} parameter list must be a proper list or end in a rest \
             symbol, got tail {}",
            err_val(other)
        ))),
    }
}

#[inline(never)]
pub(super) fn build_lambda(
    params: &LispVal,
    body: &LispVal,
    compiled_body: Shared<crate::Code>,
    // The proclamation number at which `compiled_body` was elaborated.
    elaborated_at: u32,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (p_list, dotted_tail) = param_list_to_vec(params, "lambda")?;
    super::prices::charge_names(p_list.len())?;
    let mut params_vec = Vec::new();
    // Ids come from the parameter symbol objects themselves (via
    // `binder_id`), not from re-interning the names — re-interning minted a
    // fresh id for gensym parameters, leaving the body's occurrence of the
    // same symbol unresolvable (issue #285).
    let mut param_ids: Vec<u32> = Vec::new();
    let mut rest_param = None;
    let mut rest_param_id: Option<u32> = None;
    let mut dynamic_params: Vec<u32> = Vec::new();
    let mut note_dynamic = |s: &Shared<SharedCell<crate::Symbol>>, id: u32| {
        let s = s.borrow();
        if s.is_dynamic && s.proclaimed_at <= elaborated_at {
            dynamic_params.push(id);
        }
    };
    let mut iter = p_list.iter();

    while let Some(p) = iter.next() {
        if let LispVal::Symbol(s) = p {
            if s.borrow().name == "&REST" {
                if let Some(LispVal::Symbol(rest_p_sym)) = iter.next() {
                    if iter.next().is_some() {
                        return Err(LispError::Generic(
                            "Only one symbol can follow &rest".to_string(),
                        ));
                    }
                    let rest_name = rest_p_sym.borrow().name.clone();
                    check_param_name(&rest_name, "lambda")?;
                    rest_param = Some(rest_name);
                    let id = env.binder_id(rest_p_sym);
                    note_dynamic(rest_p_sym, id);
                    rest_param_id = Some(id);
                    break; // No more params after &rest
                } else {
                    return Err(LispError::Generic(
                        "&rest must be followed by a symbol".to_string(),
                    ));
                }
            } else {
                let name = s.borrow().name.clone();
                check_param_name(&name, "lambda")?;
                params_vec.push(name);
                let id = env.binder_id(s);
                note_dynamic(s, id);
                param_ids.push(id);
            }
        } else {
            return Err(crate::type_error(
                "lambda parameters must be symbols".to_string(),
            ));
        }
    }
    if let Some(LispVal::Symbol(tail_sym)) = &dotted_tail {
        if rest_param.is_some() {
            return Err(LispError::Generic(
                "parameter list has both &rest and a dotted tail".to_string(),
            ));
        }
        let rest_name = tail_sym.borrow().name.clone();
        check_param_name(&rest_name, "lambda")?;
        rest_param = Some(rest_name);
        let id = env.binder_id(tail_sym);
        note_dynamic(tail_sym, id);
        rest_param_id = Some(id);
    }
    check_duplicate_params(
        param_ids
            .iter()
            .copied()
            .zip(params_vec.iter().map(String::as_str))
            .chain(rest_param_id.zip(rest_param.as_deref())),
        "lambda",
    )?;
    Ok(LispVal::Lambda(crate::Shared::new(crate::Lambda {
        params: params_vec,
        rest_param,
        body: Box::new(body.clone()),
        env: env.clone(),
        param_routing: crate::Shared::new(param_ids.clone()),
        param_ids,
        rest_param_id,
        compiled: Some(compiled_body),
        dynamic_params: crate::Shared::new(dynamic_params),
        elaborated_at,
    })))
}

/// The ids among `ids` that are dynamic for code elaborated at proclamation
/// `number`.
pub(super) fn dynamic_ids(
    ids: impl IntoIterator<Item = u32>,
    number: u32,
    env: &Shared<Environment>,
) -> Shared<Vec<u32>> {
    Shared::new(
        ids.into_iter()
            .filter(|id| {
                env.symbol_by_id(*id).is_some_and(|s| {
                    let s = s.borrow();
                    s.is_dynamic && s.proclaimed_at <= number
                })
            })
            .collect(),
    )
}

#[inline(never)]
pub(super) fn make_fexpr(
    params: &LispVal,
    body: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (p_list, dotted_tail) = param_list_to_vec(params, "fexpr")?;
    super::prices::charge_names(p_list.len())?;
    if dotted_tail.is_some() {
        return Err(crate::argument_count_error(
            "fexpr parameter list is (args env) — it takes no rest tail".to_string(),
        ));
    }
    // Names and ids collected together from the symbol objects — see the
    // issue #285 note in `build_lambda`.
    let pairs: Result<Vec<(String, u32)>, _> = p_list
        .iter()
        .map(|p| {
            if let LispVal::Symbol(s) = p {
                let name = s.borrow().name.clone();
                check_param_name(&name, "fexpr")?;
                Ok((name, env.binder_id(s)))
            } else {
                Err(crate::type_error(
                    "fexpr parameters must be symbols".to_string(),
                ))
            }
        })
        .collect();

    let pairs = pairs?;
    let params_vec: Vec<String> = pairs.iter().map(|(n, _)| n.clone()).collect();
    let param_ids: Vec<u32> = pairs.iter().map(|(_, id)| *id).collect();
    check_duplicate_params(
        param_ids
            .iter()
            .copied()
            .zip(params_vec.iter().map(String::as_str)),
        "fexpr",
    )?;
    // Compile the body once at definition time so it keeps the bindings
    // and references resolved then (#800, #819).
    let (compiled_body, elaborated_at) = super::compile::operative_body(params, body, env)?;
    let dynamic_params = dynamic_ids(param_ids.iter().copied(), elaborated_at, env);
    Ok(LispVal::Fexpr(Shared::new(crate::Fexpr {
        dynamic_params,
        elaborated_at,
        params: params_vec,
        body: Box::new(body.clone()),
        env: env.clone(),
        param_ids,
        compiled: Some(compiled_body),
    })))
}

#[inline(never)]
pub(super) fn make_macro(
    params: &LispVal,
    body: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (p_list, dotted_tail) = param_list_to_vec(params, "macro")?;
    super::prices::charge_names(p_list.len())?;
    let mut params_vec = Vec::new();
    // Ids from the symbol objects via `binder_id` — see build_lambda (#285).
    let mut param_ids: Vec<u32> = Vec::new();
    let mut rest_param = None;
    let mut rest_param_id: Option<u32> = None;
    let mut iter = p_list.iter();

    while let Some(p) = iter.next() {
        if let LispVal::Symbol(s) = p {
            if s.borrow().name == "&REST" {
                if let Some(LispVal::Symbol(rest_p_sym)) = iter.next() {
                    if iter.next().is_some() {
                        return Err(LispError::Generic(
                            "Only one symbol can follow &rest".to_string(),
                        ));
                    }
                    let rest_name = rest_p_sym.borrow().name.clone();
                    check_param_name(&rest_name, "macro")?;
                    rest_param = Some(rest_name);
                    rest_param_id = Some(env.binder_id(rest_p_sym));
                    break; // No more params after &rest
                } else {
                    return Err(LispError::Generic(
                        "&rest must be followed by a symbol".to_string(),
                    ));
                }
            } else {
                let name = s.borrow().name.clone();
                check_param_name(&name, "macro")?;
                params_vec.push(name);
                param_ids.push(env.binder_id(s));
            }
        } else {
            return Err(crate::type_error(
                "macro parameters must be symbols".to_string(),
            ));
        }
    }
    if let Some(LispVal::Symbol(tail_sym)) = &dotted_tail {
        if rest_param.is_some() {
            return Err(LispError::Generic(
                "parameter list has both &rest and a dotted tail".to_string(),
            ));
        }
        let rest_name = tail_sym.borrow().name.clone();
        check_param_name(&rest_name, "macro")?;
        rest_param = Some(rest_name);
        rest_param_id = Some(env.binder_id(tail_sym));
    }
    check_duplicate_params(
        param_ids
            .iter()
            .copied()
            .zip(params_vec.iter().map(String::as_str))
            .chain(rest_param_id.zip(rest_param.as_deref())),
        "macro",
    )?;
    // Compile the body once at definition time so it keeps the bindings
    // and references resolved then (#800, #819).
    let (compiled_body, elaborated_at) = super::compile::operative_body(params, body, env)?;
    let dynamic_params = dynamic_ids(
        param_ids.iter().copied().chain(rest_param_id),
        elaborated_at,
        env,
    );
    Ok(LispVal::Macro(Shared::new(crate::Macro {
        dynamic_params,
        elaborated_at,
        params: params_vec,
        rest_param,
        body: Box::new(body.clone()),
        env: env.clone(),
        param_ids,
        rest_param_id,
        compiled: Some(compiled_body),
    })))
}

pub(super) fn arity_error(callee: &str, want: usize, at_least: bool, got: usize) -> LispError {
    LispError::native(
        crate::ConditionClass::ArityError,
        crate::arity_message(callee, want, at_least, got),
    )
}

/// Reject a call through the symbol `head` that doesn't fit `func`, naming
/// it. Anything else that receives the wrong number of arguments is applied
/// without a name and reports itself as `lambda`, `macro` or `fexpr`.
pub(super) fn check_named_arity(
    head: &LispVal,
    func: &LispVal,
    got: usize,
) -> Result<(), LispError> {
    let LispVal::Symbol(name) = head else {
        return Ok(());
    };
    let (id, checked) = {
        let n = name.borrow();
        (n.id, check_arity_as(&n.name, func, got))
    };
    if checked.is_err() && matches!(func, LispVal::Lambda(_)) {
        // The rejected call still claims its backtrace frame, as it did
        // when `apply` itself raised the (then anonymous) arity error
        // after the caller had noted the frame.
        super::core::bt_note_tail(id);
    }
    checked
}

/// [`check_named_arity`] for a call whose operands stay unevaluated
/// (macro, fexpr, vau). Counts `operands` only when `func` has an arity
/// to check: a vau or a one-parameter fexpr takes the operand list as
/// is, so walking it would be wasted work.
pub(super) fn check_named_arity_unevaluated(
    head: &LispVal,
    func: &LispVal,
    operands: &LispVal,
) -> Result<(), LispError> {
    let counted = match func {
        LispVal::Macro(_) => true,
        LispVal::Fexpr(f) => f.params.len() != 1,
        _ => false,
    };
    if !counted || !matches!(head, LispVal::Symbol(_)) {
        return Ok(());
    }
    let mut got = 0;
    let mut rest = operands;
    while let LispVal::Cons(c) = rest {
        got += 1;
        rest = &c.cdr;
    }
    check_named_arity(head, func, got)
}

/// [`check_named_arity`] for a callee already known by `name`, such as the
/// host fast-call API's lookup name.
pub(crate) fn check_arity_as(name: &str, func: &LispVal, got: usize) -> Result<(), LispError> {
    let (want, at_least) = match func {
        LispVal::Lambda(l) => (l.params.len(), l.rest_param_id.is_some()),
        LispVal::Macro(m) => (m.params.len(), m.rest_param_id.is_some()),
        // A one-parameter fexpr takes the whole operand list.
        LispVal::Fexpr(f) if f.params.len() != 1 => (f.params.len(), false),
        _ => return Ok(()),
    };
    if got == want || (at_least && got > want) {
        Ok(())
    } else {
        Err(arity_error(name, want, at_least, got))
    }
}

#[inline(never)]
pub(super) fn expand_macro(
    m: &crate::Macro,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    expand_macro_held(m, args, env, false)
}

/// [`expand_macro`] for an expander whose call already took its depth unit
/// (the caller holds a [`super::core::CallUnit`]): the run that evaluates the
/// expander body starts with `caller_holds = true` (#820).
#[inline(never)]
pub(super) fn expand_macro_held(
    m: &crate::Macro,
    args: &[LispVal],
    _env: &Shared<Environment>,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    let macro_env = Environment::new_child(&m.env);
    macro_env.set_horizon(m.elaborated_at);
    let mut guards: Vec<DynamicBinding> = Vec::new();

    if let Some(rest_param_id) = m.rest_param_id {
        if args.len() < m.params.len() {
            return Err(arity_error("macro", m.params.len(), true, args.len()));
        }
        for (id, arg) in m.param_ids.iter().zip(args.iter()) {
            if m.dynamic_params.contains(id)
                && let Some(sym) = macro_env.symbol_by_id(*id)
            {
                guards.push(DynamicBinding::install(sym, arg.clone()));
                continue;
            }
            macro_env.set_id(*id, arg.clone());
        }
        let rest_args = vec_to_list(args[m.params.len()..].to_vec());
        if m.dynamic_params.contains(&rest_param_id)
            && let Some(sym) = macro_env.symbol_by_id(rest_param_id)
        {
            guards.push(DynamicBinding::install(sym, rest_args));
        } else {
            macro_env.set_id(rest_param_id, rest_args);
        }
    } else {
        if m.params.len() != args.len() {
            return Err(arity_error("macro", m.params.len(), false, args.len()));
        }
        for (id, arg) in m.param_ids.iter().zip(args) {
            if m.dynamic_params.contains(id)
                && let Some(sym) = macro_env.symbol_by_id(*id)
            {
                guards.push(DynamicBinding::install(sym, arg.clone()));
                continue;
            }
            macro_env.set_id(*id, arg.clone());
        }
    }

    // Run the compiled body when one exists so the expansion keeps the
    // bindings and references resolved at definition time (#800, #819);
    // macros constructed without one keep the tree-walker path.
    match &m.compiled {
        Some(compiled) => super::compile::exec_held(compiled, &macro_env, caller_holds),
        None => interp_held(&m.body, &macro_env, caller_holds),
    }
    // guards drops here, restoring any dynamic bindings
}

/// Public entry point for evaluation. Acquires a depth-guard frame (issue #61)
/// Evaluate a single Lisp expression in `env`.
///
/// This is the primary entry point for evaluation.  It checks
/// the native stack and delegates to `run_trampoline`, which uses a
/// trampoline loop for tail-call optimisation: tail positions (`IF` branches,
/// `PROGN` last form, `LET` body, lambda bodies) are handled without growing
/// the Rust call stack.
///
/// Non-tail recursive calls (e.g. evaluating function arguments) go through
/// `eval` again, each a new run.
///
/// # Errors
///
/// Returns [`LispError::Generic`] on any runtime error, including recursion
/// depth exceeded.  [`LispError::Return`] and [`LispError::Go`] are internal
/// control-flow signals for `PROG`/`RETURN`/`GO` and should not escape a
/// top-level `eval` call under normal use.
pub(super) fn interp(val: &LispVal, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    interp_held(val, env, false)
}

/// [`interp`] for a run whose caller already took the depth unit for the body
/// it enters (#820).
pub(super) fn interp_held(
    val: &LispVal,
    env: &Shared<Environment>,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    // Bound recursion so deep/infinite recursion is a recoverable error rather
    // than a native stack overflow that aborts the whole process (issue #61).
    super::core::check_stack()?;
    run_trampoline_held(Current::Val(val), env, caller_holds)
}

/// Entry point for the compiled-code executor (`compile::exec`). Shares the
/// same trampoline as `eval` — see [`Current`] and [`TcoStep::ExecTail`] for
/// why: a compiled lambda's tail call must be able to reuse this loop even
/// when it crosses back into an uncompiled (`Code::Interp`) form, or TCO
/// breaks at the boundary (issue #200 M1', split-trampoline regression).
/// Entry point for a run whose caller already took the depth unit for the
/// body it enters (`apply` of a lambda with a compiled body, a macro expander
/// run; #820); `caller_holds = false` is the ordinary entry.
#[inline]
pub(super) fn exec_entry_held(
    code: &Shared<crate::Code>,
    env: &Shared<Environment>,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    super::core::check_stack()?;
    run_trampoline_held(Current::Code(code), env, caller_holds)
}

/// Represents the outcome of one iteration of the TCO trampoline.
/// Either we have a final value/error, or we have a tail call to continue with.
pub(super) enum TcoStep {
    /// Evaluation is complete; return this value.
    Done(Result<LispVal, LispError>),
    /// Tail call: evaluate `val` in `env` next, reusing this stack frame.
    /// The `bool` is `true` when the step enters a function body (a pending
    /// non-tail call, #820): the run that steps it takes its one depth
    /// unit for it. Continuations (IF/LET/PROGN branches, macro expansions)
    /// carry `false`.
    TailCall(LispVal, Shared<Environment>, bool),
    /// Tail call that also transfers dynamic-binding RAII guards to the
    /// trampoline loop.  The guards accumulate across tail calls and are
    /// restored as a LIFO stack when the trampoline finally returns a value.
    /// This lets TCO work correctly for tail-recursive functions that rebind
    /// dynamic (`*special*`) variables: each iteration pushes its guard onto
    /// the trampoline-owned vec, and the whole chain is unwound on return.
    TailCallWithGuards(LispVal, Shared<Environment>, Vec<DynamicBinding>, bool),
    /// Tail call into the compiled-code executor: continue stepping this
    /// `Code` node in `env` on the *same* trampoline instead of recursing
    /// into a fresh `exec()`/`eval()` call. Without this, a compiled lambda
    /// tail-calling an uncompiled form (and back) grows the native stack and
    /// the eval-depth counter by one per iteration — see issue #200.
    ExecTail(Shared<crate::Code>, Shared<Environment>, bool),
    /// [`TcoStep::ExecTail`] that also transfers dynamic-binding RAII guards
    /// to the trampoline loop, for a compiled lambda body whose call bound
    /// dynamic parameters. Running the compiled body (rather than the raw
    /// AST) keeps the bindings and references resolved at definition time
    /// (#800, #819): the tree-walker would re-test each name's dynamic flag
    /// at call time and redirect previously-elaborated code to the dynamic
    /// cell after a late proclamation.
    ExecTailWithGuards(
        Shared<crate::Code>,
        Shared<Environment>,
        Vec<DynamicBinding>,
        bool,
    ),
    /// [`TcoStep::ExecTail`] into a closure's compiled body whose slot
    /// frame is not built yet: (body, closure environment, parameter
    /// routing, argument values, body flag). The trampoline builds the frame,
    /// or, when it owns a frame of exactly that shape that nothing else
    /// references, overwrites that frame's slots instead (issue #727) -- a
    /// self tail call then allocates nothing. Entering a closure body is
    /// always a body step (`true`).
    ExecSlots(
        Shared<crate::Code>,
        Shared<Environment>,
        Shared<Vec<u32>>,
        crate::environment::SlotVec,
        u32,
        bool,
    ),
}

/// What a trampoline entry steps first: a raw AST form (tree-walker) or a
/// compiled `Code` node. Borrowed: the first step runs on the caller's
/// form and environment, so entering costs no reference-count round trip;
/// only a tail call hands the loop owned values ([`TcoStep`]).
enum Current<'a> {
    Val(&'a LispVal),
    Code(&'a crate::Code),
}

/// Internal trampoline evaluator. Runs a loop that reuses the current Rust
/// stack frame for tail calls, achieving proper TCO without consuming extra
/// native stack depth for each Lisp tail-recursive call — whether the tail
/// position holds a raw AST form or a compiled `Code` node.
///
/// All non-tail recursive calls (e.g. evaluating an IF condition, evaluating
/// function arguments) still go through the public `eval()`/`exec()` so that
/// each is a run of its own for the recursion limit.
///
/// `caller_holds`: a run whose caller already took the depth unit for the body it enters
/// (`apply` of a lambda, a macro expander run): the run holds at most one
/// unit, and that one is the caller's (#820).
#[inline]
fn run_trampoline_held(
    initial: Current<'_>,
    initial_env: &Shared<Environment>,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    // Backtrace frame slot for this (non-tail) evaluation boundary.
    let bt_prev = crate::evaluator::core::bt_enter();
    let r = crate::evaluator::core::run_scope(caller_holds, || {
        run_trampoline_inner(initial, initial_env)
    });
    crate::evaluator::core::bt_exit(bt_prev, r.is_ok());
    r
}

#[inline]
fn run_trampoline_inner(
    initial: Current<'_>,
    initial_env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // Kernel fuel (issue #284 Phase 2): one step per trampoline
    // iteration — covering every eval/exec entry and every TCO tail
    // step. Unarmed cost is a thread-local load + predictable branch.
    crate::evaluator::core::charge_kernel_fuel()?;
    // The first step runs on the borrowed entry form and environment; the
    // loop below only takes over when it tail-calls.
    let step = match initial {
        Current::Val(val) => eval_step(val, initial_env),
        Current::Code(code) => exec_step(code, initial_env),
    }?;
    match step {
        TcoStep::Done(result) => result,
        step => trampoline_loop_inner(step),
    }
}

/// The trampoline proper, entered with the first step's tail call.
///
/// Dynamic-binding guards accumulated across tail calls (e.g. a tail-
/// recursive function that rebinds a `*special*` each iteration) are
/// restored on *every* exit path by `DynamicGuardStack`'s Drop:
///   - `Done`: dropped after the result value is produced,
///   - error/THROW via `?`: dropped as the stack unwinds.
///
/// Restoration is LIFO (last installed → first restored), which a plain
/// `Vec` drop would get wrong for nested same-symbol rebindings. `Val` and
/// `Code` steps share this one stack, so a dynamic binding installed by a
/// tree-walker `TailCallWithGuards` stays live across a subsequent
/// `ExecTail` into compiled code, exactly as it would within pure
/// tree-walker recursion.
pub(super) fn trampoline_loop(first: TcoStep) -> Result<LispVal, LispError> {
    trampoline_loop_held(first, false)
}

/// [`trampoline_loop`] for a run whose caller already took the depth unit for
/// the body it may enter (#820).
pub(super) fn trampoline_loop_held(
    first: TcoStep,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    crate::evaluator::core::run_scope(caller_holds, || trampoline_loop_inner(first))
}

fn trampoline_loop_inner(first: TcoStep) -> Result<LispVal, LispError> {
    // The form and environment being stepped. Declared before `guards` so
    // that, as before, the guards are restored before the last environment
    // is released on every exit path. `first` came from the caller's
    // borrowed step, so its frame (if any) is always built fresh.
    let mut first_guards = Vec::new();
    let (mut current, mut current_env, first_is_body) = match first {
        TcoStep::Done(result) => return result,
        TcoStep::TailCall(v, e, body) => (Stepping::Val(v), e, body),
        TcoStep::TailCallWithGuards(v, e, g, body) => {
            first_guards = g;
            (Stepping::Val(v), e, body)
        }
        TcoStep::ExecTail(c, e, body) => (Stepping::Code(c), e, body),
        TcoStep::ExecTailWithGuards(c, e, g, body) => {
            first_guards = g;
            (Stepping::Code(c), e, body)
        }
        TcoStep::ExecSlots(c, parent, routing, slots, number, body) => {
            let env = Environment::new_child_with_slots(&parent, routing, slots);
            env.set_horizon(number);
            (Stepping::Code(c), env, body)
        }
    };
    let mut guards = DynamicGuardStack(Vec::new());
    guards.absorb(first_guards);
    // Entering a function body takes this run's one depth unit (#820); a
    // continuation does not. The guards are absorbed first, so a refusal
    // restores the bindings in order too.
    if first_is_body {
        crate::evaluator::core::enter_body()?;
    }
    loop {
        crate::evaluator::core::charge_kernel_fuel()?;
        let step = match &current {
            Stepping::Val(val) => eval_step(val, &current_env),
            Stepping::Code(code) => exec_step(code, &current_env),
        }?;
        let is_body = match &step {
            TcoStep::Done(_) => false,
            TcoStep::TailCall(_, _, b)
            | TcoStep::TailCallWithGuards(_, _, _, b)
            | TcoStep::ExecTail(_, _, b)
            | TcoStep::ExecTailWithGuards(_, _, _, b)
            | TcoStep::ExecSlots(_, _, _, _, _, b) => *b,
        };
        match step {
            TcoStep::Done(result) => return result,
            TcoStep::TailCall(new_val, new_env, _) => {
                current = Stepping::Val(new_val);
                current_env = new_env;
            }
            TcoStep::TailCallWithGuards(new_val, new_env, new_guards, _) => {
                current = Stepping::Val(new_val);
                current_env = new_env;
                guards.absorb(new_guards);
            }
            TcoStep::ExecTail(new_code, new_env, _) => {
                current = Stepping::Code(new_code);
                current_env = new_env;
            }
            TcoStep::ExecTailWithGuards(new_code, new_env, new_guards, _) => {
                current = Stepping::Code(new_code);
                current_env = new_env;
                guards.absorb(new_guards);
            }
            TcoStep::ExecSlots(new_code, parent, routing, slots, number, _) => {
                current = Stepping::Code(new_code);
                // Every step this loop takes is the tail of the code running
                // in `current_env`, so once nothing else holds that frame it
                // is dead here: overwriting it is a drop plus a fresh frame
                // of the same shape, without the allocation (#727).
                let slots = if Shared::strong_count(&current_env) == 1
                    && Shared::weak_count(&current_env) == 0
                {
                    current_env.reuse_slot_frame(&parent, &routing, slots)
                } else {
                    Err(slots)
                };
                if let Err(slots) = slots {
                    current_env = Environment::new_child_with_slots(&parent, routing, slots);
                }
                current_env.set_horizon(number);
            }
        }
        if is_body {
            crate::evaluator::core::enter_body()?;
        }
    }
}

/// The owned form a tail call hands [`trampoline_loop`].
enum Stepping {
    Val(LispVal),
    Code(Shared<crate::Code>),
}

/// Owns the dynamic-binding guards accumulated by the trampoline loop and
/// restores them in LIFO order (last installed → first restored) on *any* exit
/// path: normal return, deferred `Apply`, or error/THROW unwinding via `?`.
/// A plain `Vec<DynamicBinding>` drop restores front-to-back, which corrupts
/// nested same-symbol rebindings (e.g. `(let ((*x* 1)) (let ((*x* 2)) ...))`),
/// so we pop from the back explicitly. The `Vec` does not allocate until the
/// first guard is pushed, keeping the common no-dynamics path zero-cost.
struct DynamicGuardStack(Vec<DynamicBinding>);

impl Drop for DynamicGuardStack {
    fn drop(&mut self) {
        while let Some(g) = self.0.pop() {
            drop(g);
        }
    }
}

impl DynamicGuardStack {
    /// Take over a tail call's guards. Collapses to O(distinct symbols): if
    /// a symbol already has a guard in the stack, the existing (older) guard
    /// holds the real pre-loop saved value; the new guard saved the previous
    /// iteration's installed value, so it is dropped without restoring.
    fn absorb(&mut self, new_guards: Vec<DynamicBinding>) {
        for mut g in new_guards {
            let id = g.symbol_id();
            if self.0.iter().any(|existing| existing.symbol_id() == id) {
                // Drop the saved LispVal to avoid leaking it, then suppress
                // the Drop impl (which would restore the intermediate value
                // we don't want).
                drop(g.take_saved());
                std::mem::forget(g);
            } else {
                self.0.push(g);
            }
        }
    }
}

/// Build the `Native` membrane entry for a typed function `name`.
/// Issue #216: `STORE`/`ASET` promise in-place mutation visible to every
/// reference to an array, but the typed runtime's arena buffer is a *copy*
/// of a `LispVal::Array` argument's contents (`Value::to_word`'s `Array`
/// arm always allocates a fresh buffer). Without this, a `store` inside a
/// `defun-typed` body silently never reached the caller's array, even
/// across repeated calls on the same object. This writes each flat-scalar-
/// array argument's post-call contents back into the *original*
/// `LispVal::Array`'s backing `RefCell` in place (preserving its `Rc`
/// identity — every other reference to the same array object sees the
/// update, matching ordinary interpreted `store`'s contract).
///
/// Scope, matching `Jit::call_with_array_writeback`'s own documented
/// boundary: only top-level arrays that are written back at all — flat
/// (non-nested) scalar-element arrays, plus arrays whose elements are
/// structs, whose elements keep the caller's record identity on the way
/// back (issue #816). A `LispVal::String` passed where `(array char)` was
/// declared type-checks the same as a genuine array here, but `String` has
/// no interior mutability at all — skipped, not silently corrupted. If the
/// same array object is passed as two distinct arguments (issue #400), the
/// membrane gives both parameters ONE shared arena buffer (true aliasing,
/// see `crate::jit::array_alias_map`) and only the first occurrence carries
/// an `updated` entry, so the array is written back exactly once.
fn apply_array_writeback(
    args: &[LispVal],
    tys: &[crate::jit::Ty],
    updated: Vec<Option<crate::jit::Value>>,
    env: &Shared<Environment>,
) {
    for (i, (orig, upd)) in args.iter().zip(updated).enumerate() {
        if let (LispVal::Array(rc), Some(crate::jit::Value::Array(items))) = (orig, upd) {
            // Scalar elements map directly; struct elements need the
            // element type, both to rebuild them and to map a copied-in
            // record back to the caller's own object (issue #816). `orig`
            // being `LispVal::Array` proves this wasn't the `(array char)`
            // string case (see `lispval_to_typed`'s `Ty::Array` arm).
            let elem = match tys.get(i) {
                Some(crate::jit::Ty::Array(e)) => &**e,
                _ => &crate::jit::Ty::Any,
            };
            let new_items: Vec<LispVal> = items
                .into_iter()
                .map(|it| match it {
                    crate::jit::Value::Int(n) => LispVal::Number(n),
                    crate::jit::Value::Float(f) => LispVal::Float(f),
                    crate::jit::Value::Float32(f) => LispVal::Float32(f),
                    crate::jit::Value::Bool(b) => {
                        if b {
                            LispVal::Symbol(env.intern_symbol("T"))
                        } else {
                            LispVal::Nil
                        }
                    }
                    crate::jit::Value::Char(b) => LispVal::Char(b),
                    crate::jit::Value::Sized(t, n) => LispVal::sized(t, n),
                    s @ crate::jit::Value::Struct { .. } => typed_to_lispval(s, elem, env),
                    // Excluded by `is_writeback_array`: only scalar or
                    // struct elements reach an array's write-back. `Boxed`
                    // is excluded by the same guard — a handle is never a
                    // written-back array element (issue #476 refusal).
                    crate::jit::Value::Array(_)
                    | crate::jit::Value::TypedArray(_)
                    | crate::jit::Value::Boxed(_)
                    | crate::jit::Value::List { .. }
                    | crate::jit::Value::Pair(_, _) => {
                        unreachable!("array write-back produced an unsupported compound element")
                    }
                })
                .collect();
            *rc.borrow_mut() = new_items;
        }
        // A `LispVal::TypedArray` argument was passed to the native call as a
        // raw pointer into its own buffer (`Value::to_word`'s `TypedArray`
        // arm) — the callee's `store`/`aset` already mutated it in place, so
        // (unlike `LispVal::Array` above) no copy-back is needed here.
    }
}

/// Turn the outcome of a typed body that ran into the evaluator's result,
/// publishing its effects first. A failed body's effects stand, as the
/// tree-walker's do: the `OVERFLOW` flag of an earlier operation (#228) and
/// every array element stored before the error.
fn finish_typed_call(
    outcome: crate::jit::EnteredResult,
    args: &[LispVal],
    tys: &[crate::jit::Ty],
    ret: &crate::jit::Ty,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let (value, updated, flags) = match outcome {
        Ok((v, updated, flags)) => (Ok(v), updated, flags),
        Err(f) => (Err(f.message), f.updated, f.flags),
    };
    if flags.overflow {
        env.set_flag("OVERFLOW");
    }
    apply_array_writeback(args, tys, updated, env);
    match value {
        // #686: a returned argument is the caller's own object.
        Ok(v) => {
            Ok(returned_arg(args, flags.result_arg)
                .unwrap_or_else(|| typed_to_lispval(v, ret, env)))
        }
        // Under an armed fuel budget the call ran metered (#502); exhaustion
        // rides the same control-flow signal the tree-walker raises, so only
        // the owning fence catches it.
        Err(e) if e == crate::jit::FUEL_EXHAUSTED => Err(LispError::FuelExhausted),
        Err(e) => Err(compiled_error(e)),
    }
}

/// Map a typed-tier error string to a classified [`LispError`] (#815): the
/// known messages are compared with the constants that produce them
/// (`src/jit/runtime.rs`), never by free-text search; anything else stays an
/// unclassified `Generic`, exactly as before.
fn compiled_error(e: String) -> LispError {
    use crate::ConditionClass::*;
    // Whole-message constants first.
    if e == crate::jit::DIV_BY_ZERO {
        return LispError::native(ArithmeticError, e);
    }
    if e == crate::jit::FOR_STEP_ZERO {
        return LispError::native(RangeError, e);
    }
    if e == crate::stack::EXHAUSTED_MESSAGE {
        return LispError::native(ResourceExhausted, e);
    }
    // Parameterized messages, matched on the constant prefix they are built
    // from.
    let prefixes: &[(&str, crate::ConditionClass)] = &[
        (crate::jit::IDX_NEG_FETCH, RangeError),
        (crate::jit::IDX_NEG_STORE, RangeError),
        (crate::jit::IDX_OOB_FETCH, RangeError),
        (crate::jit::IDX_OOB_STORE, RangeError),
        (crate::jit::CODE_CHAR_NEG, RangeError),
        (crate::jit::CODE_CHAR_RANGE, RangeError),
        (crate::jit::ARRAY_SIZE_NEG, RangeError),
        (crate::jit::ARRAY_SIZE_MAX, RangeError),
        (crate::jit::TYPED_DEPTH_LIMIT, ResourceExhausted),
        (crate::jit::CAR_NOT_LIST, TypeError),
        (crate::jit::CDR_NOT_LIST, TypeError),
    ];
    for (prefix, class) in prefixes {
        if e.starts_with(prefix) {
            return LispError::native(*class, e);
        }
    }
    if e.starts_with("TO-") && e.contains(crate::sized::OUT_OF_RANGE) {
        return LispError::native(RangeError, e);
    }
    // These two follow the name of the operation.
    if let Some(name) = e.find(": ")
        && [crate::jit::NOT_ARRAY_FIRST, crate::jit::NOT_ARRAY_ARG]
            .iter()
            .any(|m| e[name..].starts_with(m))
    {
        return crate::type_error(e);
    }
    LispError::Generic(e)
}

/// #686: the caller's own array object when a typed call returned one of its
/// array arguments (`JitFlags::result_arg`). Only a Lisp array or typed array
/// qualifies: a string crossed as a copied `(array char)` and is immutable,
/// so its result stays the decoded copy.
pub(crate) fn returned_arg(args: &[LispVal], result_arg: Option<usize>) -> Option<LispVal> {
    match args.get(result_arg?)? {
        a @ (LispVal::Array(_) | LispVal::TypedArray(_)) => Some(a.clone()),
        _ => None,
    }
}

/// The strict membrane bound to a `defun-typed` name. It calls the typed
/// edition by registry *id*, fixed when the membrane is made: a redefinition
/// swaps the edition inside the same id (so this value follows it), while a
/// `def`/`setq`/`set` rebinding of the name only detaches the name (#673), so
/// a captured old value (a `trace` wrapper, an invariant-checking record
/// constructor) keeps calling the body it was made for.
pub(super) fn make_typed_native(name: String, env: &Shared<Environment>) -> LispVal {
    let id = env.jit_id(&name);
    let f: Shared<Box<crate::NativeFn>> = Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| -> Result<LispVal, LispError> {
            let Some(id) = id else {
                return Err(LispError::Generic(format!(
                    "typed function {name} is not defined"
                )));
            };
            let (ptys, ret) = env.jit_signature_by_id(id).ok_or_else(|| {
                LispError::Generic(format!("typed function {name} is not defined"))
            })?;
            if args.len() != ptys.len() {
                return Err(arity_error(&name, ptys.len(), false, args.len()));
            }
            // A metered call goes to `metered::call` instead. It comes here
            // only when the function belongs to another interpreter.
            if crate::evaluator::core::kernel_fuel_armed() {
                return Err(LispError::Generic(format!(
                    "typed function {name} was made by another interpreter and cannot run here under a fuel budget"
                )));
            }
            let mut vals = Vec::with_capacity(args.len());
            for (a, ty) in args.iter().zip(ptys.iter()) {
                vals.push(lispval_to_typed(a, ty).map_err(crate::type_error)?);
            }
            let alias = crate::jit::array_alias_map(args, &ptys);
            match env.jit_call_entry_aliased_by_id(id, &vals, &alias) {
                crate::jit::JitEntry::Declined(e) => Err(compiled_error(e)),
                crate::jit::JitEntry::Entered(r) => finish_typed_call(r, args, &ptys, &ret, env),
            }
        },
    ));
    if let Some(id) = id {
        env.set_metered_call(&f, MeteredCall::Typed(id));
    }
    LispVal::Native(f)
}

/// Build an **auto-typed** membrane entry: a function that tries the typed
/// (native) fast path and silently falls back to the original dynamic closure
/// when the arguments do not fit the inferred signature. This is what makes HM
/// firing under `defun` *transparent* — calls that match the inferred types run
/// compiled; everything else (wrong arity/shape, untyped values) behaves exactly
/// as the un-optimized function did.
pub(super) fn make_auto_typed_native(name: String, fallback: LispVal) -> LispVal {
    LispVal::Native(Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| -> Result<LispVal, LispError> {
            // Under an active fuel fence the native fast path is skipped
            // (#320): compiled internal loops never return to the metered
            // trampoline, so fenced calls take the interpreted fallback,
            // which charges per step like everything else.
            if crate::evaluator::core::kernel_fuel_remaining().is_some() {
                return apply(&fallback, args, env);
            }
            if let Some((ptys, ret)) = env.jit_signature(&name)
                && args.len() == ptys.len()
            {
                let mut vals = Vec::with_capacity(args.len());
                let mut fits = true;
                for (a, ty) in args.iter().zip(ptys.iter()) {
                    match lispval_to_typed_exact(a, ty) {
                        Some(v) => vals.push(v),
                        None => {
                            fits = false;
                            break;
                        }
                    }
                }
                // Only a call the native code *declined to enter* may fall
                // back (issue #500). Once the body has run it may already
                // have mutated a zero-copy typed array or called the host,
                // so re-running it interpreted would repeat those effects:
                // a post-entry error (recursion cap, out-of-range index, …)
                // propagates instead.
                let entry = if fits {
                    env.jit_call_entry_aliased(
                        &name,
                        &vals,
                        &crate::jit::array_alias_map(args, &ptys),
                    )
                } else {
                    None
                };
                if let Some(crate::jit::JitEntry::Entered(result)) = entry {
                    return finish_typed_call(result, args, &ptys, &ret, env);
                }
            }
            // Fall back to the original dynamic definition.
            apply(&fallback, args, env)
        },
    )))
}

/// Plist key holding the lambda behind a specializing entry until its first
/// call decides (see [`make_specializing_native`]).
const SPECIALIZING_KEY: &str = "$specializing-lambda";

/// The type a call's argument fixes for a [`crate::jit::Analysis::Specializable`]
/// function: only typed arrays pin (their element type is exactly what the
/// scheme left open). Scalars stay unpinned, so the body's own use decides
/// them and the guarded membrane converts as it does for any auto-typed call
/// (exactly: an integer `k` where the body made it a float64 declines to the
/// closure rather than being coerced before the body runs).
fn specialization_pin(arg: &LispVal) -> Option<crate::jit::Ty> {
    use crate::jit::Ty;
    match arg {
        LispVal::TypedArray(ta) => Some(Ty::Array(Box::new(match ta.elem {
            crate::ElemTy::Int64 => Ty::Int64,
            crate::ElemTy::Float64 => Ty::Float64,
            crate::ElemTy::Float32 => Ty::Float32,
            // A declared width rides the int64 word (issue #821).
            crate::ElemTy::Sized(t) => Ty::Sized(t),
        }))),
        _ => None,
    }
}

/// Build a **specializing** entry for a function whose scheme is polymorphic
/// only in array element types ([`crate::jit::Analysis::Specializable`]). The
/// first call compiles the function for that call's typed-array arguments
/// (`define_partial`, the `defun*` back end, with the array slots pinned) and
/// rebinds the name to the ordinary auto-typed membrane, or, when that does
/// not compile, back to the plain lambda; then it runs the call through the
/// new binding. Either way it runs once: later calls with other element types
/// fall back to the closure, as any guarded auto-typed call does.
///
/// The name is rebound only while it still holds this very entry, so a
/// redefinition between definition and first call, or a stale reference to
/// the entry, never clobbers a newer binding. Under a fuel fence the call is
/// interpreted and the decision is left for a later call.
fn make_specializing_native(name: String, lam: Shared<crate::Lambda>) -> LispVal {
    let me = Shared::new(std::cell::Cell::new(0usize));
    let me_in = me.clone();
    let f: Shared<Box<crate::NativeFn>> = Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| -> Result<LispVal, LispError> {
            let fallback = LispVal::Lambda(lam.clone());
            // Nor, inside a fence, is the locked name given a typed edition (#783).
            if crate::evaluator::core::kernel_fuel_remaining().is_some()
                || crate::environment::fence_refuses(&name)
            {
                return apply(&fallback, args, env);
            }
            let ours = matches!(
                env.get(&name),
                Some(LispVal::Native(ref cur))
                    if Shared::as_ptr(cur) as *const () as usize == me_in.get()
            );
            if !ours {
                return apply(&fallback, args, env);
            }
            let compiled = args.len() == lam.params.len()
                && args.iter().any(|a| specialization_pin(a).is_some())
                && match lambda_body_forms(&lam) {
                    Some(body) => {
                        let params: Vec<(String, Option<crate::jit::Ty>)> = lam
                            .params
                            .iter()
                            .zip(args)
                            .map(|(p, a)| (p.clone(), specialization_pin(a)))
                            .collect();
                        env.jit_define_partial(&name, &params, None, &body).is_ok()
                    }
                    None => false,
                };
            let next = if compiled {
                env.jit_mark_fallback(&name);
                install_auto_typed(&name, lam.clone(), env)
            } else {
                env.jit_retire(&name);
                fallback.clone()
            };
            env.intern_symbol(&name)
                .borrow_mut()
                .plist
                .remove(SPECIALIZING_KEY);
            env.global_set(&name, next.clone());
            apply(&next, args, env)
        },
    ));
    me.set(Shared::as_ptr(&f) as *const () as usize);
    LispVal::Native(f)
}

/// `(LAMBDA params body)` for `see-source` on a rebound definition.
fn lambda_source_form(lam: &crate::Lambda, env: &Shared<Environment>) -> LispVal {
    let mut parts = vec![LispVal::Symbol(env.intern_symbol("LAMBDA"))];
    let param_syms: Vec<LispVal> = lam
        .params
        .iter()
        .map(|p| LispVal::Symbol(env.intern_symbol(p)))
        .collect();
    parts.push(vec_to_list(param_syms));
    parts.push((*lam.body).clone());
    vec_to_list(parts)
}

/// A non-variadic lambda's body as a form list (a `PROGN` unwrapped).
fn lambda_body_forms(lam: &crate::Lambda) -> Option<Vec<LispVal>> {
    if lam.rest_param.is_some() {
        return None;
    }
    let forms: Vec<LispVal> = match lam.body.as_ref() {
        LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "PROGN") => {
            list_to_vec(&c.cdr).unwrap_or_default()
        }
        other => vec![other.clone()],
    };
    (!forms.is_empty()).then_some(forms)
}

/// Plist key recording `(membrane . lambda)` for a name bound to an
/// auto-typed membrane, so [`reanalyze_retired`] can recover the lambda.
const AUTO_TYPED_KEY: &str = "$auto-typed-lambda";

/// Build the auto-typed membrane for `name` over `lam` and record the pair
/// under [`AUTO_TYPED_KEY`]. The caller binds the returned membrane.
fn install_auto_typed(
    name: &str,
    lam: Shared<crate::Lambda>,
    env: &Shared<Environment>,
) -> LispVal {
    let membrane = make_auto_typed_native(name.to_string(), LispVal::Lambda(lam.clone()));
    let source = LispVal::Lambda(lam.clone());
    if let LispVal::Native(f) = &membrane {
        env.set_metered_call(f, MeteredCall::Closure(source.clone()));
    }
    // A typed caller reaches this function by its registry id.
    if let Some(id) = env.jit_id(name) {
        env.set_typed_source(id, TypedSource::Closure(source));
    }
    env.intern_symbol(name).borrow_mut().plist.insert(
        AUTO_TYPED_KEY.to_string(),
        LispVal::cons(membrane.clone(), LispVal::Lambda(lam)),
    );
    membrane
}

/// Re-analyze the auto-typed functions the registry retired because a callee
/// changed under them (`Jit::invalidate_callers_because`), callees first, so
/// one that still types is recompiled against the new signatures instead of
/// staying on its dynamic fallback. A name is touched only while it is still
/// bound to the very membrane recorded for it and has no typed edition (a
/// later rebinding or redefinition owns the name).
pub(super) fn reanalyze_retired(env: &Shared<Environment>) {
    // Under a fuel budget that work is not paid for (docs/fuel.md F10). The
    // names stay listed, and run their closures, until the next definition.
    if crate::evaluator::core::kernel_fuel_armed() {
        return;
    }
    loop {
        let names = env.jit_take_retired_auto();
        if names.is_empty() {
            return;
        }
        for name in names {
            if env.jit_id(&name).is_some() {
                continue;
            }
            let recorded = env
                .intern_symbol(&name)
                .borrow()
                .plist
                .get(AUTO_TYPED_KEY)
                .cloned();
            let Some(LispVal::Cons(ref pair)) = recorded else {
                continue;
            };
            let (LispVal::Native(membrane), LispVal::Lambda(lam)) = (&pair.car, &pair.cdr) else {
                continue;
            };
            let live = matches!(
                env.get(&name),
                Some(LispVal::Native(ref cur)) if Shared::ptr_eq(cur, membrane)
            );
            if !live {
                continue;
            }
            env.global_set(&name, LispVal::Lambda(lam.clone()));
            optimize_function_once(&name, env);
        }
    }
}

/// Try to type-compile the function bound to `name` (a plain lambda) and, on
/// success, swap its binding for an auto-typed membrane. Best-effort and silent:
/// any reason it cannot be typed (variadic, untyped body, ambiguous types) just
/// leaves the dynamic definition in place. Then re-analyze any auto-typed
/// callers the (re)definition retired ([`reanalyze_retired`]).
pub(super) fn optimize_function(name: &str, env: &Shared<Environment>) -> String {
    let status = optimize_function_once(name, env);
    reanalyze_retired(env);
    status
}

fn optimize_function_once(name: &str, env: &Shared<Environment>) -> String {
    // The lambda may be a local variable of the locked name, but the typed
    // edition would answer for the global in every compiled caller (#783).
    if crate::environment::fence_refuses(name) {
        return format!("{name} is not optimizable inside a fence (locked)");
    }
    let Some(LispVal::Lambda(ref lam)) = env.get(name) else {
        // One-door defun may already have compiled the name: report the
        // live typed signature instead of a useless "not a lambda".
        if let Some((params, ret)) = env.jit_named_signature(name) {
            let args = params
                .iter()
                .map(|(_, t)| crate::jit::ty_name(t))
                .collect::<Vec<_>>()
                .join(" ");
            return format!(
                "{name} : (-> ({args}) {})  [native, already compiled]",
                crate::jit::ty_name(&ret)
            );
        }
        return format!("{name} is not optimizable (not a lambda)");
    };
    // `&REST` functions are outside the monomorphic typed core.
    if lam.rest_param.is_some() {
        env.jit_retire(name);
        return format!("{name} is not optimizable (variadic &rest)");
    }
    // A multi-form body is a `(PROGN f1 f2 ...)`; unwrap it to the form list.
    let body_forms: Vec<LispVal> = match lam.body.as_ref() {
        LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "PROGN") => {
            list_to_vec(&c.cdr).unwrap_or_default()
        }
        other => vec![other.clone()],
    };
    if body_forms.is_empty() {
        env.jit_retire(name);
        return format!("{name} has an empty body");
    }
    // Embedded stdlib load: only names recorded as going native are analyzed;
    // every other verdict would only retire the name (see `crate::boot`).
    if crate::boot::skip_defun_analysis(name) {
        env.jit_retire(name);
        return format!("{name} : analysis skipped (embedded stdlib, not native)");
    }
    // One pass: check (reports type errors even when nothing compiles), then
    // compile if compileable.
    match env.jit_analyze_untyped(name, &lam.params, &body_forms) {
        crate::jit::Analysis::Native(scheme) => {
            crate::boot::note_native(name);
            // Keep the original closure as the fallback for non-matching
            // calls. Bind GLOBALLY: jit-optimize semantically rebinds the
            // function's definition — when invoked from inside a call frame
            // (one-door defun's $defun-auto-compile), a frame-local env.set
            // would bind the membrane into the transient frame and evaporate.
            // Preserve introspection (the historical objection to
            // auto-compiling defuns): record the original lambda source on
            // the plist, where see-source looks first.
            let source_form = lambda_source_form(lam, env);
            env.intern_symbol(name)
                .borrow_mut()
                .plist
                .insert("source-form".to_string(), source_form);
            let membrane = install_auto_typed(name, lam.clone(), env);
            env.global_set(name, membrane);
            env.jit_mark_fallback(name);
            format!("{name} : {scheme}  [native]")
        }
        // The name is now a plain function: a typed edition left over from
        // an earlier definition must stop answering for it (#427 audit).
        crate::jit::Analysis::Checked(scheme) => {
            env.jit_retire(name);
            format!("{name} : {scheme}  [checked, dynamic]")
        }
        // Polymorphic only in array element types: compile at the first
        // call, for its arguments (see `make_specializing_native`).
        crate::jit::Analysis::Specializable(scheme) => {
            env.jit_retire(name);
            let sym = env.intern_symbol(name);
            sym.borrow_mut()
                .plist
                .insert("source-form".to_string(), lambda_source_form(lam, env));
            sym.borrow_mut()
                .plist
                .insert(SPECIALIZING_KEY.to_string(), LispVal::Lambda(lam.clone()));
            let entry = make_specializing_native(name.to_string(), lam.clone());
            if let LispVal::Native(f) = &entry {
                env.set_metered_call(f, MeteredCall::Closure(LispVal::Lambda(lam.clone())));
            }
            env.global_set(name, entry);
            format!("{name} : {scheme}  [specialized at first call]")
        }
        crate::jit::Analysis::TypeError(e) => {
            env.jit_retire(name);
            format!("type error in {name}: {e}")
        }
    }
}

/// Extract a plain function's parameter names and body forms (a `PROGN` is
/// unwrapped). `None` for anything that isn't a non-variadic lambda.
pub(super) fn lambda_params_body(
    name: &str,
    env: &Shared<Environment>,
) -> Option<(Vec<String>, Vec<LispVal>)> {
    let lam = match &env.get(name)? {
        LispVal::Lambda(lam) => lam.clone(),
        // A specializing entry not yet called answers for its lambda, so
        // `see-type`/`explain-compile` report the checked scheme.
        LispVal::Native(_) => match env.intern_symbol(name).borrow().plist.get(SPECIALIZING_KEY) {
            Some(LispVal::Lambda(lam)) => lam.clone(),
            _ => return None,
        },
        _ => return None,
    };
    if lam.rest_param.is_some() {
        return None;
    }
    let body_forms: Vec<LispVal> = match lam.body.as_ref() {
        LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "PROGN") => {
            list_to_vec(&c.cdr).unwrap_or_default()
        }
        other => vec![other.clone()],
    };
    if body_forms.is_empty() {
        return None;
    }
    Some((lam.params.clone(), body_forms))
}

/// Type-check the function bound to `name` (the non-compiled checker, #162) and
/// return a human-readable result: its inferred type scheme, or a type error.
pub(super) fn check_function(name: &str, env: &Shared<Environment>) -> String {
    // The live value-cell binding is authoritative: that is what a call actually
    // runs. If the function has been (re)defined as a *plain* lambda, a typed
    // registry entry of the same name is stale (e.g. an earlier `defun*`/
    // `defun-typed` that was overwritten by an untyped definition) and must not
    // be reported. Only when the live binding is not a plain lambda — a typed
    // native membrane, an auto-typed membrane, or absent — do we trust the typed
    // registry signature.
    let live_is_plain_lambda = matches!(env.get(name), Some(LispVal::Lambda(_)));
    if !live_is_plain_lambda && let Some((params, ret)) = env.jit_named_signature(name) {
        let param_str = params
            .iter()
            .map(|(n, t)| format!("({n} {})", crate::jit::ty_name(t)))
            .collect::<Vec<_>>()
            .join(" ");
        let compiled = matches!(env.jit_is_compiled(name), Some(true));
        let status = if compiled { "compiled" } else { "interpreted" };
        return format!(
            "{name} : ({param_str}) -> {} [{status}]",
            crate::jit::ty_name(&ret)
        );
    }
    match lambda_params_body(name, env) {
        Some((params, body)) => match env.jit_check_untyped(name, &params, &body) {
            Ok(scheme) => format!("{name} : {scheme}"),
            Err(e) => format!("type error in {name}: {e}"),
        },
        None => format!("{name} is not a checkable function (variadic or not a lambda)"),
    }
}

/// Type-check an inline `(defun NAME (PARAM...) BODY...)` form for
/// `check-type`, without evaluating it: the definition is not installed and
/// no body form runs. The scheme is inferred by the same checker
/// [`check_function`] uses for a defined plain lambda, so
/// `(check-type (defun id (x) x))` reports what `(check-type id)` would
/// after defining it. `None` when `expr` is not `defun`-headed.
pub(super) fn check_defun_form(expr: &LispVal, env: &Shared<Environment>) -> Option<String> {
    let LispVal::Cons(c) = expr else {
        return None;
    };
    if !matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "DEFUN") {
        return None;
    }
    let malformed = || Some("check-type: malformed defun form".to_string());
    let Ok(items) = list_to_vec(&c.cdr) else {
        return malformed();
    };
    let [LispVal::Symbol(name_sym), params_form, body @ ..] = items.as_slice() else {
        return malformed();
    };
    if body.is_empty() {
        return malformed();
    }
    let name = name_sym.borrow().name.clone();
    // Same target validation DEF applies when installing the
    // definition: a protected name (T, a keyword) must not report an
    // inferred scheme for a definition that would be refused.
    if let Err(e) = check_bindable(&name, "DEF") {
        return Some(format!("check-type: {e}"));
    }
    let not_checkable = || {
        Some(format!(
            "{name} is not a checkable function (variadic or not a lambda)"
        ))
    };
    // A dotted parameter list is the rest-parameter shorthand; like
    // `check_function`, variadic functions are not checkable.
    let Ok(param_items) = list_to_vec(params_form) else {
        return not_checkable();
    };
    let mut params = Vec::new();
    for p in &param_items {
        match p {
            // Extended parameter lists (&REST/&OPTIONAL/&KEY) lower to a
            // variadic lambda in the defun macro; like check_function,
            // variadic functions are not checkable. Counting the markers
            // as ordinary parameters would report a fixed-arity scheme
            // that misstates which calls the definition accepts.
            LispVal::Symbol(s)
                if matches!(s.borrow().name.as_str(), "&REST" | "&OPTIONAL" | "&KEY") =>
            {
                return not_checkable();
            }
            LispVal::Symbol(s) => {
                // Same validation build_lambda applies at definition
                // time: T, keywords, and unsupported &-names must not
                // reach inference and report a scheme for a definition
                // that would be rejected.
                let name = s.borrow().name.clone();
                if let Err(e) = check_param_name(&name, "lambda") {
                    return Some(format!("check-type: {e}"));
                }
                params.push(name);
            }
            _ => return malformed(),
        }
    }
    // Mirror the `defun` macro: a leading docstring and leading `declare`
    // forms are not part of the checked body.
    let mut body: &[LispVal] = body;
    // Strip even when it is the sole form, as the defun macro does: a
    // lone docstring is documentation, not a string-returning body.
    if matches!(body[0], LispVal::String(_)) {
        body = &body[1..];
    }
    while !body.is_empty()
        && matches!(&body[0], LispVal::Cons(c)
            if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "DECLARE"))
    {
        body = &body[1..];
    }
    if body.is_empty() {
        return malformed();
    }
    Some(match env.jit_check_untyped(&name, &params, body) {
        Ok(scheme) => format!("{name} : {scheme}"),
        Err(e) => format!("type error in {name}: {e}"),
    })
}

pub(super) fn char_byte_from_number(n: i64, context: &str) -> Result<u8, String> {
    u8::try_from(n).map_err(|_| format!("{context}: {n} out of range 0-255"))
}

/// The membrane error for element `i` of a general Lisp array passed where a
/// typed `(array T)` is expected (#399). A NIL element of a scalar-typed
/// array is almost always a `(make-array n)` slot never stored to, so the
/// message says so and names the fix: `typed-array` (zero-filled) or storing
/// every element first.
fn array_element_error(i: usize, it: &LispVal, elem: &crate::jit::Ty, e: String) -> String {
    use crate::jit::Ty;
    let name = crate::jit::ty_name(elem);
    if matches!(it, LispVal::Nil)
        && matches!(
            elem,
            Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Char | Ty::Sized(_)
        )
    {
        format!(
            "expected (array {name}) argument, but element {i} is () -- an uninitialized \
             (make-array n) slot. Build the array with (typed-array n '{name}), which is \
             zero-filled, or store every element before the call"
        )
    } else {
        format!("expected (array {name}) argument, element {i}: {e}")
    }
}

/// Coerce a `LispVal` to a typed [`crate::jit::Value`] for a parameter of type
/// `ty` at the **strict** (`defun-typed`) membrane, whose documented contract
/// (`docs/typed-jit-design.md`, "Membrane interop") converts type-directed:
/// `int64` accepts `Number`; `float64` accepts `Float` or widens `Number`;
/// `bool` follows Lisp truthiness (`nil` is false, everything else true);
/// `char` accepts a `Char` or a byte-range integer. The author declared the
/// types, so the coercion is the declared meaning of the call.
pub(super) fn lispval_to_typed(
    lv: &LispVal,
    ty: &crate::jit::Ty,
) -> Result<crate::jit::Value, String> {
    convert_to_typed(lv, ty, false)
}

/// The **guarded** (auto-typed `defun`) membrane's conversion: exact, or
/// `None` to decline so the call takes the dynamic closure. The inferred
/// signature is an optimization the author never wrote, so a conversion may
/// only happen when the compiled body cannot then disagree with the
/// interpreted one: `bool` accepts only `T`/`NIL` (a generalized boolean like
/// `"s"` would come back as `T`), `float64` only a float (an integer coerced
/// before the body skips the integer arithmetic the interpreter does first —
/// wrap-around, exact sums past 2^53), `char` only a character (the
/// interpreter's `char-code` rejects an integer). Scalars decline without
/// allocating: this runs on every auto-typed call.
pub(super) fn lispval_to_typed_exact(
    lv: &LispVal,
    ty: &crate::jit::Ty,
) -> Option<crate::jit::Value> {
    use crate::jit::{Ty, Value};
    match (ty, lv) {
        (Ty::Int64, LispVal::Number(n)) => Some(Value::Int(*n)),
        (Ty::Float64, LispVal::Float(f)) => Some(Value::Float(*f)),
        (Ty::Float32, LispVal::Float32(f)) => Some(Value::Float32(*f)),
        (Ty::Char, LispVal::Char(b)) => Some(Value::Char(*b)),
        (Ty::Bool, LispVal::Nil) => Some(Value::Bool(false)),
        (Ty::Bool, LispVal::Symbol(s)) if s.borrow().name == "T" => Some(Value::Bool(true)),
        // A sized parameter takes a sized value of exactly its type (issue
        // #821): a plain integer or another width declines, so an
        // auto-compiled `defun` falls back to its closure.
        (Ty::Sized(t), _) => lv
            .as_sized()
            .filter(|(got, _)| got == t)
            .map(|(_, p)| Value::Sized(*t, p)),
        (Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Char | Ty::Bool, _) => None,
        _ => convert_to_typed(lv, ty, true).ok(),
    }
}

/// The one conversion behind both membranes: `exact` selects the guarded
/// membrane's no-coercion rules (see [`lispval_to_typed_exact`]), applied to
/// array elements and struct fields too, so a write-back never turns a
/// caller's integers into floats or its generalized booleans into `T`.
fn convert_to_typed(
    lv: &LispVal,
    ty: &crate::jit::Ty,
    exact: bool,
) -> Result<crate::jit::Value, String> {
    use crate::jit::{Ty, Value};
    match ty {
        Ty::Int64 => match lv {
            LispVal::Number(n) => Ok(Value::Int(*n)),
            other => Err(format!("expected int64 argument, got {}", err_val(other))),
        },
        Ty::Float64 => match lv {
            LispVal::Float(f) => Ok(Value::Float(*f)),
            LispVal::Number(n) if !exact => Ok(Value::Float(*n as f64)),
            other => Err(format!("expected float64 argument, got {}", err_val(other))),
        },
        // Only a float32 is a float32 argument (issue #425): an integer or a
        // float64 would need a rounding the caller did not ask for; the
        // caller writes `(float32 x)`. The guarded membrane then falls back
        // to the dynamic closure, whose contagion rules handle the mix.
        Ty::Float32 => match lv {
            LispVal::Float32(f) => Ok(Value::Float32(*f)),
            other => Err(format!("expected float32 argument, got {}", err_val(other))),
        },
        Ty::Bool if !exact => Ok(Value::Bool(!matches!(lv, LispVal::Nil))),
        Ty::Bool => match lv {
            LispVal::Nil => Ok(Value::Bool(false)),
            LispVal::Symbol(s) if s.borrow().name == "T" => Ok(Value::Bool(true)),
            other => Err(format!("expected T or NIL, got {}", err_val(other))),
        },
        // A sized parameter takes a sized value of exactly its type (issue
        // #821) at both membranes: no coercion in either direction, so a
        // plain integer for a `u8` parameter is a type error at the strict
        // membrane and a decline at the guarded one.
        Ty::Sized(t) => match lv.as_sized() {
            Some((got, p)) if got == *t => Ok(Value::Sized(got, p)),
            _ => Err(format!(
                "expected {} argument, got {}",
                t.suffix(),
                err_val(lv)
            )),
        },
        // `boxed` (issue #476) is inert cargo: every `LispVal`, without
        // exception, is a valid `boxed` argument — that is the entire point
        // of the type. `Value::to_word` does the actual boxing (a clone into
        // `Ctx.boxed`); this is just the membrane's "does this value match
        // this declared type" gate, and boxed's answer is always yes.
        Ty::Boxed => Ok(Value::Boxed(lv.clone())),
        Ty::Char => match lv {
            LispVal::Char(b) => Ok(Value::Char(*b)),
            LispVal::Number(n) if !exact => {
                Ok(Value::Char(char_byte_from_number(*n, "char argument")?))
            }
            other => Err(format!("expected char argument, got {}", err_val(other))),
        },
        // A `(array char)` parameter accepts a string as its UTF-8 bytes (the
        // #137 membrane); any array accepts a Lisp array, converted element-wise.
        Ty::Array(elem) => match lv {
            LispVal::String(s) if matches!(**elem, Ty::Char) => {
                Ok(Value::Array(s.bytes().map(Value::Char).collect()))
            }
            // Zero-copy path: a `LispVal::TypedArray` whose element type
            // matches crosses as `Value::TypedArray`, letting
            // `Value::to_word` hand the native call a pointer straight into
            // its own buffer instead of copying element-by-element.
            LispVal::TypedArray(ta) if crate::jit::elem_ty_matches(ta.elem, elem) => {
                Ok(Value::TypedArray(ta.clone()))
            }
            LispVal::TypedArray(ta) => Err(format!(
                "expected array of {}, got typed array of {}",
                crate::jit::ty_name(elem),
                ta.elem
            )),
            LispVal::Array(a) => {
                let items = a.borrow();
                let mut out = Vec::with_capacity(items.len());
                for (i, it) in items.iter().enumerate() {
                    out.push(
                        convert_to_typed(it, elem, exact)
                            .map_err(|e| array_element_error(i, it, elem, e))?,
                    );
                }
                Ok(Value::Array(out))
            }
            other => Err(format!("expected array argument, got {}", err_val(other))),
        },
        Ty::Struct(def) => match lv {
            LispVal::Struct(obj) => {
                if *obj.type_name != *def.name {
                    return Err(format!(
                        "expected struct {}, got {}",
                        def.name, obj.type_name
                    ));
                }
                if obj.fields.len() != def.fields.len() {
                    return Err(format!(
                        "expected {} fields for struct, got {}",
                        def.fields.len(),
                        obj.fields.len()
                    ));
                }
                let mut out = Vec::with_capacity(obj.fields.len());
                for (it, (_, ft)) in obj.fields.iter().zip(def.fields.iter()) {
                    out.push(convert_to_typed(it, ft, exact)?);
                }
                // `origin` keeps the caller's own record so a result that
                // still points at the copied-in buffer maps back to it
                // (issue #816: `eq` is identity).
                Ok(Value::Struct {
                    fields: out,
                    origin: Some(lv.clone()),
                })
            }
            other => Err(format!(
                "expected struct {}, got {}",
                def.name,
                err_val(other)
            )),
        },
        Ty::List(elem) => crate::jit::lisp_list_to_value(lv, elem),
        // Only compileable types back a native edition, so non-compileable
        // types (#162) and unresolved variables never reach the membrane.
        _ => Err(format!(
            "type {} is not compileable at the typed membrane",
            crate::jit::ty_name(ty)
        )),
    }
}

/// Re-box a typed [`crate::jit::Value`] result as a `LispVal`, type-directed:
/// `bool` → `T`/`NIL`, `(array char)` → a string, other arrays → a Lisp array,
/// structs → a nominal typed struct value.
pub(super) fn typed_to_lispval(
    v: crate::jit::Value,
    ty: &crate::jit::Ty,
    env: &Shared<Environment>,
) -> LispVal {
    use crate::jit::{Ty, Value};
    match v {
        Value::Int(n) => LispVal::Number(n),
        Value::Float(f) => LispVal::Float(f),
        Value::Float32(f) => LispVal::Float32(f),
        Value::Bool(b) => {
            if b {
                LispVal::Symbol(env.intern_symbol("T"))
            } else {
                LispVal::Nil
            }
        }
        Value::Char(b) => LispVal::Char(b),
        // A sized result comes back as the sized integer of its type (issue #821).
        Value::Sized(t, n) => LispVal::sized(t, n),
        // `Value::from_word`'s `Ty::Boxed` arm already resolved the handle
        // word against `Ctx.boxed` (`ctx.unbox`), so the table entry itself
        // *is* the `LispVal` — nothing left to do but unwrap it.
        Value::Boxed(lv) => lv,
        Value::Array(items) => match ty {
            Ty::Array(elem) if matches!(**elem, Ty::Char) => {
                let bytes: Vec<u8> = items
                    .iter()
                    .map(|x| match x {
                        Value::Char(b) => *b,
                        Value::Int(n) => *n as u8,
                        _ => 0,
                    })
                    .collect();
                LispVal::string(String::from_utf8_lossy(&bytes).into_owned())
            }
            Ty::Array(elem) => {
                let lst: Vec<LispVal> = items
                    .into_iter()
                    .map(|x| typed_to_lispval(x, elem, env))
                    .collect();
                LispVal::Array(Shared::new(SharedCell::new(lst)))
            }
            _ => LispVal::Nil,
        },
        Value::Struct { fields, origin } => match ty {
            Ty::Struct(def) => {
                // A copied-in argument's buffer maps back to the caller's
                // own record (issue #816); `fields` is empty in that case.
                if let Some(lv) = origin {
                    return lv;
                }
                let values: Vec<LispVal> = fields
                    .into_iter()
                    .zip(def.fields.iter())
                    .map(|(fv, (_, ft))| typed_to_lispval(fv, ft, env))
                    .collect();
                LispVal::Struct(Shared::new(StructObj::new(def.name.as_str(), values)))
            }
            _ => LispVal::Nil,
        },
        // `from_word` never produces this on a return path (it always
        // rebuilds a plain `Value::Array`), but it can flow through as a
        // pass-through argument value in other call shapes, so round-trip it
        // rather than asserting unreachable.
        Value::TypedArray(ta) => LispVal::TypedArray(ta),
        // A typed list result: fresh cells for what the body consed, the
        // caller's own cells for any suffix it handed back (`eq` intact).
        Value::List { items, tail, .. } => match ty {
            Ty::List(elem) => crate::jit::value_list_to_lisp(&items, &tail, |x| {
                typed_to_lispval(x.clone(), elem, env)
            }),
            _ => LispVal::Nil,
        },
        Value::Pair(a, b) => match ty {
            Ty::Pair(ta, tb) => {
                LispVal::cons(typed_to_lispval(*a, ta, env), typed_to_lispval(*b, tb, env))
            }
            _ => LispVal::Nil,
        },
    }
}

/// Structured checker verdict for `name`, as data (the `see-type` builtin):
///
/// - `(TYPED (-> (t ...) ret) COMPILED|INTERPRETED)` — registered typed function
/// - `(CHECKED scheme)` — plain lambda the checker accepts; `scheme` is the
///   inferred type as a readable form, e.g. `(FORALL (A) (-> (A A) BOOL))`
/// - `(TYPE-ERROR "msg")` — the checker rejects it
/// - `(DYNAMIC "reason")` — variadic, a builtin, or not a function
///
/// The classification burden (e.g. distinguishing informative from vacuous
/// schemes) lives in the Lisp layer; this only reports what the checker knows,
/// structurally, so no consumer has to parse the human-readable string.
/// Structured tier explanation for `name` (the `explain-compile` builtin):
/// an alist of (TIER . symbol) plus, when relevant, (SIGNATURE . form) /
/// (SCHEME . form) / (BLOCKER . string). The BLOCKER is the concrete,
/// actionable reason the definition is not natively compiled — e.g. the
/// exact type the codegen path rejected — so "why is this slow" is a
/// dialogue instead of a mystery.
pub(super) fn explain_compile_form(name: &str, env: &Shared<Environment>) -> LispVal {
    let sym = |s: &str| LispVal::Symbol(env.intern_symbol(s));
    let pair = |k: &str, v: LispVal| LispVal::cons(sym(k), v);
    let report = |items: Vec<LispVal>| vec_to_list(items);

    // Already registered in the typed island?
    let live_is_plain_lambda = matches!(env.get(name), Some(LispVal::Lambda(_)));
    if !live_is_plain_lambda && let Some((params, ret)) = env.jit_named_signature(name) {
        let args = params
            .iter()
            .map(|(_, t)| crate::jit::ty_name(t))
            .collect::<Vec<_>>()
            .join(" ");
        let sig = format!("(-> ({args}) {})", crate::jit::ty_name(&ret));
        let sig_form = crate::reader::read(&sig, env).unwrap_or(LispVal::Nil);
        let compiled = matches!(env.jit_is_compiled(name), Some(true));
        return report(vec![
            pair(
                "TIER",
                sym(if compiled {
                    "COMPILED"
                } else {
                    "TYPED-INTERPRETED"
                }),
            ),
            pair("SIGNATURE", sig_form),
        ]);
    }

    // Pinned away from the compiler?
    let pinned = env
        .intern_symbol(name)
        .borrow()
        .plist
        .contains_key("no-compile");

    match lambda_params_body(name, env) {
        Some((params, body)) => {
            let checked = match env.jit_check_untyped(name, &params, &body) {
                Ok(scheme) => scheme,
                Err(e) => {
                    return report(vec![
                        pair("TIER", sym("TYPE-ERROR")),
                        pair("BLOCKER", LispVal::string(e)),
                    ]);
                }
            };
            let scheme_form =
                crate::reader::read(&checked, env).unwrap_or(LispVal::string(checked.clone()));
            let mut items = vec![pair("TIER", sym("CHECKED")), pair("SCHEME", scheme_form)];
            if pinned {
                items.push(pair(
                    "BLOCKER",
                    LispVal::string(
                        "pinned to the interpreter by (declare (no-compile)) / declaim".to_string(),
                    ),
                ));
                return report(items);
            }
            match env.jit_compile_reason(name, &params, &body) {
                Ok(()) => items.push(pair(
                    "BLOCKER",
                    LispVal::string(
                        "none — natively compileable; (jit-optimize name) installs it".to_string(),
                    ),
                )),
                Err(reason) => items.push(pair("BLOCKER", LispVal::string(reason))),
            }
            report(items)
        }
        None => report(vec![
            pair("TIER", sym("DYNAMIC")),
            pair("BLOCKER", LispVal::string("variadic or not a plain lambda")),
        ]),
    }
}

pub(super) fn see_type_form(name: &str, env: &Shared<Environment>) -> LispVal {
    let sym = |s: &str| LispVal::Symbol(env.intern_symbol(s));
    let live_is_plain_lambda = matches!(env.get(name), Some(LispVal::Lambda(_)));
    if !live_is_plain_lambda && let Some((params, ret)) = env.jit_named_signature(name) {
        let args = params
            .iter()
            .map(|(_, t)| crate::jit::ty_name(t))
            .collect::<Vec<_>>()
            .join(" ");
        let sig = format!("(-> ({args}) {})", crate::jit::ty_name(&ret));
        let sig_form = crate::reader::read(&sig, env).unwrap_or(LispVal::Nil);
        let status = if matches!(env.jit_is_compiled(name), Some(true)) {
            "COMPILED"
        } else {
            "INTERPRETED"
        };
        return vec_to_list(vec![sym("TYPED"), sig_form, sym(status)]);
    }
    // A **declared** scheme (experimental rows): an axiom asserted by the Lisp
    // layer (e.g. a row-polymorphic concept accessor). Reported distinctly —
    // the checker trusts it at call sites but never derived it from the body.
    if let Some(rendered) = env.jit_declared_scheme(name) {
        let form = crate::reader::read(&rendered, env).unwrap_or(LispVal::string(rendered));
        return vec_to_list(vec![sym("DECLARED"), form]);
    }
    match lambda_params_body(name, env) {
        Some((params, body)) => match env.jit_check_untyped(name, &params, &body) {
            Ok(scheme) => {
                let form =
                    crate::reader::read(&scheme, env).unwrap_or(LispVal::string(scheme.clone()));
                vec_to_list(vec![sym("CHECKED"), form])
            }
            Err(e) => vec_to_list(vec![sym("TYPE-ERROR"), LispVal::string(e)]),
        },
        None => vec_to_list(vec![
            sym("DYNAMIC"),
            LispVal::string("variadic or not a plain lambda"),
        ]),
    }
}

/// The plist key `defun*` records an inference-failure reason under (loud
/// type inference): set on a fallback-to-lambda, cleared on a successful
/// typed (re)definition. See `eval_defun_star`.
pub(super) const WHY_NOT_TYPED_KEY: &str = "why-not-typed";

pub(crate) use crate::environment::take_keep_typed_edition;

/// `(signature 'fn)` — the inferred type signature of a typed function as a
/// readable sexpr, e.g. `(INT64 INT64 -> INT64)`; `NIL` for an untyped
/// function (a plain lambda, or no such function at all). Loud type
/// inference (#134 follow-up): the live value-cell binding is authoritative,
/// exactly like `check_function`/`see_type_form` — a typed registry entry
/// left behind by an earlier `defun*`/`defun-typed` that was since
/// overwritten with a plain lambda must not be reported as still typed.
pub(super) fn signature_form(name: &str, env: &Shared<Environment>) -> LispVal {
    let live_is_plain_lambda = matches!(env.get(name), Some(LispVal::Lambda(_)));
    if live_is_plain_lambda {
        return LispVal::Nil;
    }
    // A typed host intrinsic (#430) reports its registered signature, which
    // is also how the portable HM checker (`hm-host-arrow`) learns host names.
    let sig = env.jit_named_signature(name).or_else(|| {
        env.typed_host_fn(name).map(|h| {
            (
                h.params()
                    .iter()
                    .map(|t| (String::new(), t.clone()))
                    .collect(),
                h.ret().clone(),
            )
        })
    });
    match sig {
        Some((params, ret)) => {
            let args = params
                .iter()
                .map(|(_, t)| crate::jit::ty_name(t))
                .collect::<Vec<_>>()
                .join(" ");
            let sig = if args.is_empty() {
                format!("(-> {})", crate::jit::ty_name(&ret))
            } else {
                format!("({args} -> {})", crate::jit::ty_name(&ret))
            };
            crate::reader::read(&sig, env).unwrap_or(LispVal::Nil)
        }
        None => LispVal::Nil,
    }
}

/// `(compiled-p 'fn)` — the execution tier that will actually run: `NATIVE`
/// if a Cranelift native edition exists (`jit` feature only), `CLOSURE` if
/// only the portable closure edition does, `NIL` for a plain interpreted
/// function or a name with no typed registration at all. Same live-binding
/// authority rule as `signature_form`.
pub(super) fn compiled_p_form(name: &str, env: &Shared<Environment>) -> LispVal {
    let live_is_plain_lambda = matches!(env.get(name), Some(LispVal::Lambda(_)));
    if live_is_plain_lambda {
        return LispVal::Nil;
    }
    match env.jit_tier(name) {
        Some(crate::jit::Tier::Native) => LispVal::Symbol(env.intern_symbol("NATIVE")),
        Some(crate::jit::Tier::Closure) => LispVal::Symbol(env.intern_symbol("CLOSURE")),
        None => LispVal::Nil,
    }
}

/// `(why-not-typed 'fn)` — for a `defun*` that fell back to an untyped
/// lambda, the recorded inference-failure reason (a string); `NIL` if the
/// function is currently typed, or was never a `defun*` candidate (the
/// reason is only ever recorded by `eval_defun_star`'s fallback branch, and
/// cleared on a subsequent successful typed (re)definition).
pub(super) fn why_not_typed_form(name: &str, env: &Shared<Environment>) -> LispVal {
    // If the live binding is currently typed, there is nothing to explain —
    // even if a stale reason happens to still be sitting in the plist (e.g.
    // installed by `defun-typed`/`jit-optimize` rather than `defun*` after an
    // earlier `defun*` failure for the same name).
    let live_is_plain_lambda = matches!(env.get(name), Some(LispVal::Lambda(_)));
    if !live_is_plain_lambda && env.jit_named_signature(name).is_some() {
        return LispVal::Nil;
    }
    match env
        .intern_symbol(name)
        .borrow()
        .plist
        .get(WHY_NOT_TYPED_KEY)
    {
        Some(LispVal::String(s)) => LispVal::String(s.clone()),
        _ => LispVal::Nil,
    }
}
