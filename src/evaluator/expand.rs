//! Macro expansion at definition time (#814).
//!
//! A macro call is expanded when the code that contains it is elaborated: a
//! `lambda` body when the `lambda` form is evaluated, a top-level form or the
//! argument of `EVAL` just before it runs. A call counts as a macro call when
//! its head is a symbol that is then globally bound to a macro and that no
//! enclosing form or environment frame binds.
//!
//! The compiler (`compile.rs`) does the expansion while it lowers a form, and
//! leaves a [`crate::Code::MacroCall`] that remembers which macro it expanded.
//! A form that the compiler hands to the tree-walker is *sealed* first: each
//! evaluated subform that contains a macro call is replaced by its compiled
//! code ([`LispVal::Code`]), so the tree-walker never expands it again.

use super::*;
use crate::{Code, MacroSite, SpecialForm, Symbol};

/// Expansions nested deeper than this are left for the call to make. It bounds
/// the native stack for a macro whose expansion never ends.
const MAX_NESTED_EXPANSIONS: usize = 400;

/// One elaboration makes at most this many expansions inside other expansions;
/// the rest are left for the calls to make. It bounds the work for a macro
/// that expands to several calls of itself and tests the end at run time.
const MAX_EXPANSIONS_INSIDE: usize = 4_000;

/// The elaboration in progress.
struct Context {
    /// The environment in which the code will run.
    env: Shared<Environment>,
    /// Names bound by enclosing forms that have no compile-time scope level.
    shadowed: Vec<u32>,
    /// How many expansions contain the form being compiled.
    nesting: usize,
    /// How many expansions were made inside other expansions.
    inside: usize,
    /// An exit that must not wait until the call runs: fuel exhaustion or a
    /// non-local exit out of a macro body.
    abort: Option<LispError>,
}

thread_local! {
    static CONTEXT: std::cell::RefCell<Option<Context>> =
        const { std::cell::RefCell::new(None) };
}

/// Restores the enclosing elaboration, which a macro body that evaluates a
/// definition interrupts.
struct ContextGuard(Option<Context>);

impl Drop for ContextGuard {
    fn drop(&mut self) {
        CONTEXT.set(self.0.take());
    }
}

/// Run the compilation `f` for code that will run in `env`. When a macro body
/// evaluates code in the middle of another compilation, the names bound there
/// mean nothing to that code.
pub(super) fn elaborate<T>(
    env: &Shared<Environment>,
    f: impl FnOnce() -> T,
) -> Result<T, LispError> {
    let _outer = ContextGuard(CONTEXT.replace(Some(Context {
        env: env.clone(),
        shadowed: Vec::new(),
        nesting: 0,
        inside: 0,
        abort: None,
    })));
    let out = outside_scope(|_| f());
    match CONTEXT.with_borrow_mut(|c| c.as_mut().and_then(|c| c.abort.take())) {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

/// The macro that `sym` names as the head of a call in `env`, when it is a
/// global name there.
pub(super) fn global_macro(
    sym: &Shared<SharedCell<Symbol>>,
    env: &Shared<Environment>,
) -> Option<Shared<crate::Macro>> {
    {
        let s = sym.borrow();
        if s.special_form.is_some() || s.is_dynamic {
            return None;
        }
    }
    match env.resolve(sym) {
        Some(LispVal::Macro(ref m)) if env.local_get_lexical(sym).is_none() => Some(m.clone()),
        _ => None,
    }
}

/// [`global_macro`] for a head met by the compiler, which also knows the names
/// that enclosing forms bind.
pub(super) fn macro_at_compile_time(
    sym: &Shared<SharedCell<Symbol>>,
) -> Option<Shared<crate::Macro>> {
    let id = sym.borrow().id;
    if scope_binds(id) {
        return None;
    }
    CONTEXT.with_borrow(|c| {
        let c = c.as_ref()?;
        if c.abort.is_some() || c.shadowed.contains(&id) {
            return None;
        }
        global_macro(sym, &c.env)
    })
}

/// Lower the call `form` of the macro `m`, named by `sym`: expand it now and
/// compile the expansion in the current scope. An expansion that signals an
/// error is left to the call, which expands again and signals it there.
pub(super) fn compile_macro_call(
    sym: &Shared<SharedCell<Symbol>>,
    m: Shared<crate::Macro>,
    form: &LispVal,
) -> Code {
    let nested = CONTEXT.with_borrow_mut(|c| {
        c.as_mut().and_then(|c| {
            let within = c.nesting < MAX_NESTED_EXPANSIONS && c.inside < MAX_EXPANSIONS_INSIDE;
            within.then(|| {
                c.inside += usize::from(c.nesting > 0);
                c.nesting += 1;
                c.env.clone()
            })
        })
    });
    let mut code = None;
    if let Some(env) = nested {
        match expand_call(sym, &m, form, &env) {
            Ok(expansion) => code = Some(compile(&expansion)),
            Err(LispError::Generic(_) | LispError::Signaled(_)) => {}
            Err(exit) => CONTEXT.with_borrow_mut(|c| {
                if let Some(c) = c {
                    c.abort = Some(exit);
                }
            }),
        }
        CONTEXT.with_borrow_mut(|c| {
            if let Some(c) = c {
                c.nesting -= 1;
            }
        });
    }
    Code::MacroCall {
        sym: sym.clone(),
        original: form.clone(),
        site: SharedCell::new(MacroSite {
            expanded: Some(m),
            code,
        }),
    }
}

/// The price of evaluating a definition form (docs/fuel.md F8), less the unit
/// that every form costs.
pub(super) const DEFINITION_PRICE: u64 = 1;

/// Expand the macro call `form` once. Whoever causes it pays for the expander's
/// work and for the size of the result, which is new code (docs/fuel.md F9). A
/// definition macro of the library is part of the price of the definition.
fn expand_call(
    sym: &Shared<SharedCell<Symbol>>,
    m: &Shared<crate::Macro>,
    form: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let operands = match form {
        LispVal::Cons(c) => list_to_vec_ctx(&c.cdr, "MACRO")?,
        _ => Vec::new(),
    };
    check_named_arity(
        &LispVal::Symbol(sym.clone()),
        &LispVal::Macro(m.clone()),
        operands.len(),
    )?;
    let _depth = DepthGuard::enter()?;
    if kernel_fuel_armed() {
        return expand_metered(m, &operands, env);
    }
    expand_macro(m, &operands, env)
}

/// [`expand_call`] under a fuel budget.
#[inline(never)]
fn expand_metered(
    m: &Shared<crate::Macro>,
    operands: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if is_priced_definition(m, env)? {
        let _paid = PaidWork::enter(librarys(m, env));
        return expand_macro(m, operands, env);
    }
    charged_part(|| entered(expand_macro(m, operands, env)?))
}

/// `form`, new code that is about to be evaluated, once its entry price is paid
/// (docs/fuel.md F9).
pub(super) fn entered(form: LispVal) -> Result<LispVal, LispError> {
    prices::charge_tree(&form)?;
    Ok(form)
}

/// Is this, under a fuel budget, the call of a definition macro that runs only
/// the library's own code? The answer takes a search for each name the macro
/// uses, so the environments that a search passes are paid for.
#[inline(never)]
fn is_priced_definition(
    m: &Shared<crate::Macro>,
    env: &Shared<Environment>,
) -> Result<bool, LispError> {
    if !kernel_fuel_armed() || !env.is_definition_macro(m) {
        return Ok(false);
    }
    charge_kernel_fuel_n(u64::from(env.made_above()))?;
    Ok(env.definition_is_the_librarys(m))
}

/// Does the definition macro `m`, called in `env`, still run only the library's
/// own code? A macro in the body can change that.
fn librarys(m: &Shared<crate::Macro>, env: &Shared<Environment>) -> impl Fn() -> bool + 'static {
    let (m, env) = (m.clone(), env.clone());
    move || env.definition_is_the_librarys(&m)
}

/// Run a definition: the rest of its price, then `run`, which evaluates the
/// expansion of a definition macro of the library.
#[inline(never)]
fn run_definition(
    m: &Shared<crate::Macro>,
    env: &Shared<Environment>,
    run: impl FnOnce() -> Result<LispVal, LispError>,
) -> Result<TcoStep, LispError> {
    charge_kernel_fuel_n(DEFINITION_PRICE)?;
    let _paid = PaidWork::enter(librarys(m, env));
    Ok(TcoStep::Done(run()))
}

/// Run a macro call: its expansion, made again when the name has been given
/// another value since.
pub(super) fn macro_call_step(
    sym: &Shared<SharedCell<Symbol>>,
    original: &LispVal,
    site: &SharedCell<MacroSite>,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    let now = match env.resolve(sym) {
        Some(LispVal::Macro(ref m)) => Some(m.clone()),
        _ => None,
    };
    {
        let s = site.borrow();
        let same = match (&s.expanded, &now) {
            (Some(a), Some(b)) => Shared::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same && let Some(code) = &s.code {
            let code = code.clone();
            drop(s);
            return run_expansion(now.as_ref(), code, env);
        }
    }
    let code = match &now {
        Some(m) => {
            let expansion = expand_call(sym, m, original, env)?;
            compile_form(&expansion, env)?
        }
        // The name is a macro no longer: the form is a call.
        None => elaborate(env, || {
            with_compile_number(env.elaboration_number(), || {
                Shared::new(compile_plain_call(original))
            })
        })?,
    };
    *site.borrow_mut() = MacroSite {
        expanded: now.clone(),
        code: Some(code.clone()),
    };
    run_expansion(now.as_ref(), code, env)
}

/// Run `code`, the expansion of a call of the macro `m`.
fn run_expansion(
    m: Option<&Shared<crate::Macro>>,
    code: Shared<Code>,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    if let Some(m) = m
        && is_priced_definition(m, env)?
    {
        return run_definition(m, env, || {
            trampoline_loop(TcoStep::ExecTail(code, env.clone()))
        });
    }
    Ok(TcoStep::ExecTail(code, env.clone()))
}

/// The head of a call names a macro. An error unless a local variable holds it:
/// a global name was no macro yet when the call was elaborated, so the call was
/// taken for a function call.
pub(super) fn check_macro_head(head: &LispVal, env: &Shared<Environment>) -> Result<(), LispError> {
    if let LispVal::Symbol(s) = head
        && global_macro(s, env).is_some()
    {
        let name = s.borrow().name.clone();
        return Err(LispError::Generic(format!(
            "{name} is a macro defined after the code that calls it was read as a function call; \
             define {name} first, then define the caller again"
        )));
    }
    Ok(())
}

/// Compile `form`, to run in `env`, with every macro call expanded.
fn compile_form(form: &LispVal, env: &Shared<Environment>) -> Result<Shared<Code>, LispError> {
    elaborate(env, || {
        with_compile_number(env.elaboration_number(), || compile(form))
    })
}

/// Evaluate a whole form, as opposed to a part of one: a top-level form, or
/// data given to `EVAL`. Its macro calls are expanded before it runs.
///
/// The forms of a `PROGN`, and of an expansion that is a `PROGN`, are whole
/// forms themselves, each expanded when the ones before it have run, so
/// `(progn (defmacro m ...) (m))` works, as in Common Lisp.
///
/// Under a fuel budget the form costs its size first, because it is new code
/// (docs/fuel.md F9).
pub fn eval(form: &LispVal, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    prices::charge_tree(form)?;
    eval_entered(form, env)
}

/// [`eval`] for a part of code whose entry price is paid.
pub(super) fn eval_entered(
    form: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let _depth_guard = DepthGuard::enter()?;
    let bt_prev = bt_enter();
    let r = match whole_form_step(form, env) {
        Ok(TcoStep::Done(result)) => result,
        Ok(step) => trampoline_loop(step),
        Err(e) => Err(e),
    };
    bt_exit(bt_prev, r.is_ok());
    r
}

/// The step that evaluates the whole form `form` ([`eval_entered`]) on the
/// current trampoline.
pub(super) fn whole_form_step(
    form: &LispVal,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    let mut form = form.clone();
    loop {
        let LispVal::Cons(cell) = &form else {
            return Ok(TcoStep::TailCall(form, env.clone()));
        };
        let LispVal::Symbol(head) = &cell.car else {
            break;
        };
        if let Some(m) = global_macro(head, env) {
            charge_kernel_fuel()?;
            form = expand_call(head, &m, &form, env)?;
            if is_priced_definition(&m, env)? {
                return run_definition(&m, env, || eval_entered(&form, env));
            }
            continue;
        }
        if head.borrow().special_form == Some(SpecialForm::Progn)
            && let Ok(mut forms) = list_to_vec(&cell.cdr)
            && let Some(last) = forms.pop()
        {
            charge_kernel_fuel()?;
            for f in &forms {
                eval_entered(f, env)?;
            }
            form = last;
            continue;
        }
        break;
    }
    // Under a budget all of the form is compiled, for the same reason as in
    // `seal`.
    if !kernel_fuel_armed() && !mentions_macro(&form, env) {
        return Ok(TcoStep::TailCall(form, env.clone()));
    }
    Ok(TcoStep::ExecTail(compile_form(&form, env)?, env.clone()))
}

/// Could `form` contain a macro call? True for a list anywhere in it, quoted
/// or not, whose first element names a global macro.
fn mentions_macro(form: &LispVal, env: &Shared<Environment>) -> bool {
    let mut stack = vec![form];
    while let Some(v) = stack.pop() {
        let LispVal::Cons(cell) = v else { continue };
        if let LispVal::Symbol(s) = &cell.car
            && global_macro(s, env).is_some()
        {
            return true;
        }
        let mut cur = v;
        while let LispVal::Cons(c) = cur {
            if matches!(c.car, LispVal::Cons(_)) {
                stack.push(&c.car);
            }
            cur = &c.cdr;
        }
    }
    false
}

// ─── sealing forms for the tree-walker ───────────────────────────────────────

/// The symbol `name` in the environment of the elaboration in progress.
pub(super) fn elaborated_symbol(name: &str) -> Option<LispVal> {
    CONTEXT.with_borrow(|c| Some(LispVal::Symbol(c.as_ref()?.env.intern_symbol(name))))
}

/// `form`, which the compiler leaves to the tree-walker, with every evaluated
/// subform replaced by its code: a macro call in it is expanded once, and
/// running it again does not split or compile its parts again. A malformed form
/// comes back unchanged and reports its error when it runs.
pub(super) fn seal(form: &LispVal) -> LispVal {
    if !CONTEXT.with_borrow(|c| c.as_ref().is_some_and(|c| c.abort.is_none())) {
        return form.clone();
    }
    seal_parts(form).unwrap_or_else(|| form.clone())
}

/// One evaluated subform of a sealed form.
fn seal_expr(form: &LispVal) -> LispVal {
    match form {
        LispVal::Cons(_) => LispVal::Code(compile(form)),
        _ => form.clone(),
    }
}

fn seal_all(forms: &[LispVal]) -> Vec<LispVal> {
    forms.iter().map(seal_expr).collect()
}

/// Run `f` with the symbols in `names` bound by the form being sealed.
fn binding<T>(names: &[LispVal], f: impl FnOnce() -> T) -> T {
    let ids = names
        .iter()
        .filter_map(|n| match n {
            LispVal::Symbol(s) => Some(s.borrow().id),
            _ => None,
        })
        .collect();
    binding_ids(ids, f)
}

fn binding_ids<T>(ids: Vec<u32>, f: impl FnOnce() -> T) -> T {
    let mark = CONTEXT.with_borrow_mut(|c| {
        c.as_mut().map(|c| {
            let mark = c.shadowed.len();
            c.shadowed.extend(ids);
            mark
        })
    });
    let out = f();
    CONTEXT.with_borrow_mut(|c| {
        if let (Some(c), Some(mark)) = (c.as_mut(), mark) {
            c.shadowed.truncate(mark);
        }
    });
    out
}

/// Seal the evaluated positions of a special form. `None` when the form is
/// malformed, or evaluates nothing that is elaborated with it.
fn seal_parts(form: &LispVal) -> Option<LispVal> {
    let LispVal::Cons(cell) = form else {
        return None;
    };
    let head = cell.car.clone();
    let LispVal::Symbol(s) = &head else {
        return None;
    };
    let tag = s.borrow().special_form?;
    let args = list_to_vec(&cell.cdr).ok()?;
    // The code of a sealed subform runs in frames that the tree-walker makes,
    // so it addresses every variable by name.
    outside_scope(|bound| {
        binding_ids(bound, || {
            let mut out = vec![head.clone()];
            out.extend(seal_args(tag, &args)?);
            Some(vec_to_list(out))
        })
    })
}

fn seal_args(tag: SpecialForm, args: &[LispVal]) -> Option<Vec<LispVal>> {
    use SpecialForm::*;
    let first = args.first()?;
    let keep_first = |rest: Vec<LispVal>| {
        let mut v = vec![first.clone()];
        v.extend(rest);
        v
    };
    Some(match tag {
        And | Or | If | Progn | UnwindProtect | Catch | Throw | Return | While | WithFuel
        | WithCapabilities => seal_all(args),
        Block | ReturnFrom | Def | Defdynamic => keep_first(seal_all(&args[1..])),
        Quasiquote => {
            let mut v = vec![seal_template(first)];
            v.extend(args[1..].iter().cloned());
            v
        }
        Cond => args
            .iter()
            .map(|clause| match list_to_vec(clause) {
                Ok(forms) => vec_to_list(seal_all(&forms)),
                Err(_) => clause.clone(),
            })
            .collect(),
        HandlerCase => {
            let mut v = vec![seal_expr(first)];
            for clause in &args[1..] {
                v.push(match list_to_vec(clause) {
                    Ok(parts) if parts.len() >= 2 => {
                        let vars = list_to_vec(&parts[1]).unwrap_or_default();
                        let mut c = parts[..2].to_vec();
                        c.extend(binding(&vars, || seal_all(&parts[2..])));
                        vec_to_list(c)
                    }
                    _ => clause.clone(),
                });
            }
            v
        }
        Label => keep_first(binding(&args[..1], || seal_all(&args[1..]))),
        Define => {
            let defs = list_to_vec(first).ok()?;
            if matches!(&defs.first(), Some(LispVal::Symbol(_))) {
                // (define '(...)): the definitions are data.
                return None;
            }
            let defs = defs
                .iter()
                .map(|d| match list_to_vec(d) {
                    Ok(pair) if pair.len() == 2 => {
                        vec_to_list(vec![pair[0].clone(), seal_expr(&pair[1])])
                    }
                    _ => d.clone(),
                })
                .collect();
            vec![vec_to_list(defs)]
        }
        Setq => args
            .iter()
            .enumerate()
            .map(|(i, a)| if i % 2 == 1 { seal_expr(a) } else { a.clone() })
            .collect(),
        Prog => {
            let vars = list_to_vec(first).ok()?;
            keep_first(binding(&vars, || seal_all(&args[1..])))
        }
        For => {
            let spec = list_to_vec(first).ok()?;
            let var = spec.first()?.clone();
            let mut new_spec = vec![var.clone()];
            new_spec.extend(seal_all(&spec[1..]));
            let mut v = vec![vec_to_list(new_spec)];
            v.extend(binding(&[var], || seal_all(&args[1..])));
            v
        }
        Let | LetStar => {
            let pairs = list_to_vec(first)
                .ok()?
                .iter()
                .map(|b| list_to_vec(b).ok().filter(|p| p.len() == 2))
                .collect::<Option<Vec<_>>>()?;
            let names: Vec<LispVal> = pairs.iter().map(|p| p[0].clone()).collect();
            let sealed = pairs
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let visible = if tag == LetStar { &names[..i] } else { &[] };
                    let init = binding(visible, || seal_expr(&p[1]));
                    vec_to_list(vec![p[0].clone(), init])
                })
                .collect();
            let mut v = vec![vec_to_list(sealed)];
            v.extend(binding(&names, || seal_all(&args[1..])));
            v
        }
        // A definition form elaborates its own body when it runs; the rest
        // evaluate none of their operands, or are compiled.
        Quote | Lambda | Function | Defexpr | Defmacro | DefunTyped | DefunStar | JitOptimize
        | CheckType | DefstructTyped | DeclareTyped | Go | Macro | Fexpr | Vau => return None,
    })
}

/// Seal the unquoted expressions of a quasiquote template: the positions that
/// [`quasiquote_eval`] evaluates, and no others, because the rest is data.
fn seal_template(t: &LispVal) -> LispVal {
    let LispVal::Cons(cell) = t else {
        return t.clone();
    };
    let sealed = |arg: &LispVal| vec_to_list(vec![seal_expr(arg)]);
    if let LispVal::Symbol(s) = &cell.car
        && s.borrow().name == "UNQUOTE"
    {
        return match &cell.cdr {
            LispVal::Cons(arg) if arg.cdr == LispVal::Nil => {
                LispVal::cons(cell.car.clone(), sealed(&arg.car))
            }
            _ => t.clone(),
        };
    }
    let car = match (unquote_splicing_arg(&cell.car), &cell.car) {
        (Some(arg), LispVal::Cons(c)) => LispVal::cons(c.car.clone(), sealed(arg)),
        _ => seal_template(&cell.car),
    };
    LispVal::cons(car, seal_template(&cell.cdr))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every call in `code` that names a macro but was not expanded when it
    /// was elaborated: the macro came later, or expanding it failed.
    fn unexpanded(code: &Code, env: &Shared<Environment>, out: &mut Vec<String>) {
        let mut all = |codes: &[&Shared<Code>]| codes.iter().for_each(|c| unexpanded(c, env, out));
        match code {
            Code::Const(_) | Code::Var(_) | Code::LocalGet { .. } => {}
            Code::If(a, b, c) => all(&[a, b, c]),
            Code::Cond { clauses, otherwise } => {
                for (test, body) in clauses {
                    all(&[test]);
                    all(&body.iter().collect::<Vec<_>>());
                }
                all(&[otherwise]);
            }
            Code::Seq(forms) | Code::And(forms) | Code::Or(forms) => {
                all(&forms.iter().collect::<Vec<_>>());
            }
            Code::Let { bindings, body, .. } | Code::LetStar { bindings, body, .. } => {
                all(&bindings.iter().map(|(_, c)| c).collect::<Vec<_>>());
                all(&[body]);
            }
            Code::Call { callee, args, .. } => {
                all(&[callee]);
                all(&args.iter().collect::<Vec<_>>());
                if let Code::Var(s) = &**callee
                    && global_macro(s, env).is_some()
                {
                    out.push(format!("{} (defined later)", s.borrow().name));
                }
            }
            Code::MacroCall { sym, site, .. } => match &site.borrow().code {
                Some(c) => all(&[c]),
                None => out.push(format!("{} (failed)", sym.borrow().name)),
            },
            Code::SetVar(pairs) => all(&pairs.iter().map(|(_, c)| c).collect::<Vec<_>>()),
            Code::UnwindProtect { body, cleanups } => {
                all(&[body]);
                all(&cleanups.iter().collect::<Vec<_>>());
            }
            Code::While { cond, body } => {
                all(&[cond]);
                all(&body.iter().collect::<Vec<_>>());
            }
            Code::For {
                start,
                end,
                step,
                body,
                ..
            } => {
                all(&[start, end]);
                all(&step.iter().collect::<Vec<_>>());
                all(&body.iter().collect::<Vec<_>>());
            }
            Code::MakeLambda { compiled_body, .. } => all(&[compiled_body]),
            Code::MakeOperative { .. } => {}
            Code::Interp(form) => {
                let mut stack = vec![form.clone()];
                while let Some(v) = stack.pop() {
                    match &v {
                        LispVal::Cons(c) => {
                            stack.push(c.car.clone());
                            stack.push(c.cdr.clone());
                        }
                        LispVal::Code(c) => unexpanded(c, env, out),
                        _ => {}
                    }
                }
            }
        }
    }

    /// The library defines every macro before the code that calls it.
    #[test]
    fn library_macros_are_defined_before_use() {
        crate::with_large_stack(|| {
            let env = Environment::with_stdlib_fresh();
            let mut found = Vec::new();
            for sym in env.all_symbols() {
                let s = sym.borrow();
                let code = match &s.value {
                    Some(LispVal::Lambda(l)) => l.compiled.clone(),
                    Some(LispVal::Macro(m)) => m.compiled.clone(),
                    Some(LispVal::Fexpr(f)) => f.compiled.clone(),
                    Some(LispVal::Vau(v)) => v.compiled.clone(),
                    _ => None,
                };
                if let Some(code) = code {
                    let mut out = Vec::new();
                    unexpanded(&code, &env, &mut out);
                    found.extend(out.iter().map(|m| format!("{} calls {m}", s.name)));
                }
            }
            found.sort();
            assert!(found.is_empty(), "{}", found.join("\n"));
        });
    }
}
