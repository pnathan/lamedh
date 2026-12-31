//! Compile → execute intermediate representation (Milestone 1).
//!
//! [`compile`] translates a lambda body into a [`Code`] IR tree once at
//! definition time.  [`exec`] runs it with an internal TCO trampoline that
//! preserves tail-call optimisation for chains of compiled lambdas.
//!
//! **Fallback rule**: anything the compiler does not yet handle is wrapped in
//! [`crate::Code::Interp`], which delegates transparently to the existing
//! tree-walking `eval`.  Correctness is therefore unconditional — a wider
//! `Interp` coverage just gives up some speed, never correctness.

use super::*;

// ─── helpers ─────────────────────────────────────────────────────────────────

/// Parse the CDR chain of a Lisp form into a fixed-length `Vec`, or return
/// `None` on error.  Used where falling back to `Code::Interp` is the caller's
/// responsibility.
fn safe_list_to_vec(list: &LispVal) -> Option<Vec<LispVal>> {
    list_to_vec(list).ok()
}

// ─── compile ─────────────────────────────────────────────────────────────────

/// Compile a Lisp form into a [`Code`] IR node wrapped in a shared pointer.
///
/// Conservative: any form or pattern that isn't explicitly recognised falls
/// through to [`crate::Code::Interp`].
/// Compile-time lexical scope stack (issue #200 M3). One level per frame
/// the compiled code will create at run time, innermost last:
/// - `Slot(ids)` — a lambda call frame with slot storage; a variable
///   resolving here becomes `Code::LocalGet`.
/// - `Opaque(ids)` — a frame without slots (`&rest` lambdas, duplicate
///   `let` binders); a variable resolving here reads that frame's map.
///
/// Thread-local because `compile` is a pure single-threaded recursion; the
/// guard restores the stack on every exit path.
enum ScopeLevel {
    Slot(Vec<u32>),
    Opaque(Vec<u32>),
    /// A compiled `LET*` slot frame part-way through initialisation: ids
    /// before `filled` are bound (slot reads); later ids are binders of
    /// this frame that are not yet bound and have no slot address. The
    /// executor searches the frames from this one outward, which finds the
    /// slot once filled (e.g. from a closure an earlier init created) and
    /// the outer binding before.
    SlotPrefix(Vec<u32>, usize),
}

thread_local! {
    /// The proclamation number of the elaboration in progress (#819).
    static COMPILE_NUMBER: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
    /// While the tree-walker runs a [`crate::Code::MakeOperative`]: its
    /// compiled body and proclamation number, until [`operative_body`] takes
    /// them.
    static OPERATIVE_BODY: std::cell::RefCell<Option<(Shared<crate::Code>, u32)>> =
        const { std::cell::RefCell::new(None) };
    /// How many calls of [`compile`] are running.
    static NESTING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static COMPILE_SCOPE: std::cell::RefCell<Vec<ScopeLevel>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

struct ScopeGuard;

impl ScopeGuard {
    fn push(level: ScopeLevel) -> ScopeGuard {
        COMPILE_SCOPE.with(|s| s.borrow_mut().push(level));
        ScopeGuard
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        COMPILE_SCOPE.with(|s| {
            s.borrow_mut().pop();
        });
    }
}

/// Slot of a binding that has no compile-time slot address: the slot read
/// misses and the executor looks the symbol up in the frames themselves.
const NO_SLOT: u16 = u16::MAX;

/// Resolve a variable use against the compile-time scope stack: `Some` with
/// (depth, slot) when an enclosing form binds it lexically, `None` when it
/// is dynamic now, unbound (global/free), or out of u16 range. The slot is
/// [`NO_SLOT`] when the nearest binder is a map frame or a `LET*` variable
/// that is not yet bound.
fn scope_lookup(sym: &crate::Symbol) -> Option<(u16, u16)> {
    // A parameter that is dynamic now is bound in the symbol cell, never in
    // a frame.
    if is_special(sym) {
        return None;
    }
    COMPILE_SCOPE.with(|s| {
        let stack = s.borrow();
        for (depth, level) in stack.iter().rev().enumerate() {
            let (ids, filled) = match level {
                ScopeLevel::Slot(ids) => (ids, usize::MAX),
                ScopeLevel::Opaque(ids) => (ids, 0),
                ScopeLevel::SlotPrefix(ids, filled) => (ids, *filled),
            };
            if let Some(pos) = ids.iter().position(|p| *p == sym.id) {
                let slot = if pos < filled {
                    u16::try_from(pos).ok()?
                } else {
                    NO_SLOT
                };
                return Some((u16::try_from(depth).ok()?, slot));
            }
        }
        None
    })
}

/// Raw symbol ids of a lambda parameter list, for scope tracking. `None`
/// when the list contains `&REST` or non-symbols — such lambdas keep plain
/// `Code::Var` resolution for their body (the call path may bind through
/// the map), which is always sound.
fn param_scope_ids(params: &LispVal) -> Option<Vec<u32>> {
    let list = safe_list_to_vec(params)?;
    let mut ids = Vec::with_capacity(list.len());
    for p in &list {
        let LispVal::Symbol(s) = p else { return None };
        if s.borrow().name == "&REST" {
            return None;
        }
        ids.push(s.borrow().id);
    }
    Some(ids)
}

/// Every parameter symbol of a proper or dotted parameter list, without the
/// `&REST` marker.
fn param_symbols(params: &LispVal) -> Vec<&Shared<SharedCell<crate::Symbol>>> {
    let mut out = Vec::new();
    let mut rest = params;
    while let LispVal::Cons(cell) = rest {
        if let LispVal::Symbol(s) = &cell.car
            && s.borrow().name != "&REST"
        {
            out.push(s);
        }
        rest = &cell.cdr;
    }
    if let LispVal::Symbol(s) = rest {
        out.push(s);
    }
    out
}

/// The scope level a lambda's call frame contributes. Simple parameter
/// lists get a `Slot` level (direct slot addressing). `&REST` (and other
/// non-simple) lists still create ONE runtime frame per call — apply binds
/// through the map — so the body must compile under an `Opaque` level:
/// its own params resolve through that frame's map, while references to ENCLOSING
/// slot frames count this frame in their `LocalGet` depth. Compiling such
/// a body scopeless made every outer `LocalGet` one frame short — a
/// closure with `&rest` under an intervening `LET` read the let's slots
/// instead of the outer variable (found by TRACE's wrapper, 0.3).
fn param_scope_level(params: &LispVal) -> ScopeLevel {
    if let Some(ids) = param_scope_ids(params) {
        return ScopeLevel::Slot(ids);
    }
    let ids = param_symbols(params)
        .iter()
        .map(|s| s.borrow().id)
        .collect();
    ScopeLevel::Opaque(ids)
}

/// Compile a lambda body under its parameter scope (issue #200 M3): the
/// raw-`(lambda …)` path in `make_lambda` enters here so its body gets the
/// same lexical addressing as bodies compiled via `MakeLambda`.
pub(super) fn compile_lambda_body(
    params: &LispVal,
    body: &LispVal,
    number: u32,
    env: &Shared<Environment>,
) -> Result<Shared<crate::Code>, LispError> {
    compile_body_in(param_scope_level(params), body, number, env)
}

/// Compile `body` under the parameter scope `level`, as of proclamation
/// `number`.
fn compile_body_in(
    level: ScopeLevel,
    body: &LispVal,
    number: u32,
    env: &Shared<Environment>,
) -> Result<Shared<crate::Code>, LispError> {
    elaborate(env, || {
        with_compile_number(number, || {
            let _g = ScopeGuard::push(level);
            compile(body)
        })
    })
}

/// The scope level of a vau's parameter frame (#776). The symbol form is
/// [`param_scope_level`]. A parameter tree is bound through the frame's map,
/// not in slots, so every leaf (and the environment parameter) is a binder of
/// an `Opaque` level: a body reference to a leaf resolves to the frame, and
/// not to an outer variable or builtin of the same name.
fn vau_scope_level(params: &LispVal) -> ScopeLevel {
    let Some(list) = safe_list_to_vec(params) else {
        return param_scope_level(params);
    };
    match list.as_slice() {
        [tree, LispVal::Symbol(env)] if !matches!(tree, LispVal::Symbol(_)) => {
            let mut ids = Vec::new();
            tree_leaf_ids(tree, &mut ids);
            let env = env.borrow();
            if env.name != crate::IGNORE_MARKER {
                ids.push(env.id);
            }
            ScopeLevel::Opaque(ids)
        }
        _ => param_scope_level(params),
    }
}

/// The raw ids of the binders of a vau parameter tree (`#ignore` and the
/// `&rest` marker excepted). It keeps its own stack: this runs before the tree
/// is checked, so its depth is not bounded yet.
fn tree_leaf_ids(tree: &LispVal, ids: &mut Vec<u32>) {
    let mut pending = vec![tree];
    while let Some(next) = pending.pop() {
        match next {
            LispVal::Symbol(s) => {
                let s = s.borrow();
                if s.name != "&REST" && s.name != crate::IGNORE_MARKER {
                    ids.push(s.id);
                }
            }
            LispVal::Cons(c) => {
                pending.push(&c.cdr);
                pending.push(&c.car);
            }
            _ => {}
        }
    }
}

/// The compiled body of a macro, fexpr or vau that is made in `env`, and the
/// proclamation number it was elaborated at: what the
/// [`crate::Code::MakeOperative`] being run holds, or compiled now.
pub(super) fn operative_body(
    params: &LispVal,
    body: &LispVal,
    env: &Shared<Environment>,
) -> Result<(Shared<crate::Code>, u32), LispError> {
    operative_body_in(param_scope_level(params), body, env)
}

/// [`operative_body`] for a vau: its parameters may be a tree (#776).
pub(super) fn vau_body(
    params: &LispVal,
    body: &LispVal,
    env: &Shared<Environment>,
) -> Result<(Shared<crate::Code>, u32), LispError> {
    operative_body_in(vau_scope_level(params), body, env)
}

fn operative_body_in(
    level: ScopeLevel,
    body: &LispVal,
    env: &Shared<Environment>,
) -> Result<(Shared<crate::Code>, u32), LispError> {
    if let Some(made) = OPERATIVE_BODY.take() {
        return Ok(made);
    }
    let number = env.elaboration_number();
    Ok((compile_body_in(level, body, number, env)?, number))
}

/// Does a form around the one being compiled bind the symbol `id`?
pub(super) fn scope_binds(id: u32) -> bool {
    COMPILE_SCOPE.with_borrow(|stack| {
        stack.iter().any(|level| {
            let (ScopeLevel::Slot(ids) | ScopeLevel::Opaque(ids) | ScopeLevel::SlotPrefix(ids, _)) =
                level;
            ids.contains(&id)
        })
    })
}

/// Run `f` with an empty scope stack and no nesting, and give it the ids that the stack
/// bound.
pub(super) fn outside_scope<T>(f: impl FnOnce(Vec<u32>) -> T) -> T {
    let saved = SavedScope(COMPILE_SCOPE.take(), NESTING.replace(0));
    let ids = saved
        .0
        .iter()
        .flat_map(|level| {
            let (ScopeLevel::Slot(ids) | ScopeLevel::Opaque(ids) | ScopeLevel::SlotPrefix(ids, _)) =
                level;
            ids.iter().copied()
        })
        .collect();
    f(ids)
}

/// Puts a scope stack and the nesting back.
struct SavedScope(Vec<ScopeLevel>, usize);

impl Drop for SavedScope {
    fn drop(&mut self) {
        COMPILE_SCOPE.set(std::mem::take(&mut self.0));
        NESTING.set(self.1);
    }
}

/// Compile as of proclamation `number`.
pub(super) fn with_compile_number<T>(number: u32, f: impl FnOnce() -> T) -> T {
    let outer = COMPILE_NUMBER.replace(number);
    let out = f();
    COMPILE_NUMBER.set(outer);
    out
}

/// `true` when `sym` is dynamic for the code being compiled.
fn is_special(sym: &crate::Symbol) -> bool {
    sym.is_dynamic && sym.proclaimed_at <= COMPILE_NUMBER.get()
}

/// Forms nested deeper than this are compiled when they are reached, so that
/// the size of a form does not decide how much stack compiling it takes.
const MAX_NESTING: usize = 10_000;

pub(super) fn compile(form: &LispVal) -> Shared<crate::Code> {
    let depth = NESTING.get();
    if depth >= MAX_NESTING || crate::stack::exhausted() {
        return Shared::new(crate::Code::Deferred {
            form: form.clone(),
            code: SharedCell::new(None),
        });
    }
    NESTING.set(depth + 1);
    let code = compile_inner(form);
    NESTING.set(depth);
    Shared::new(code)
}

fn compile_inner(form: &LispVal) -> crate::Code {
    use crate::Code;
    match form {
        // Self-evaluating atoms
        LispVal::Nil
        | LispVal::Number(_)
        | LispVal::Float(_)
        | LispVal::Float32(_)
        | LispVal::Sized(_)
        | LispVal::U64(_)
        | LispVal::String(_)
        | LispVal::Char(_) => Code::Const(form.clone()),

        LispVal::Symbol(s) => {
            // Read the cached flags and drop the borrow before doing anything
            // that might re-borrow the same symbol (issue #156 pattern).
            let is_keyword = s.borrow().is_keyword;
            let has_special = s.borrow().special_form.is_some();
            if is_keyword {
                // Keywords self-evaluate.
                Code::Const(form.clone())
            } else if has_special {
                // A bare special-form name used as a value — very rare, fall back.
                Code::Interp(seal(form))
            } else if let Some((depth, slot)) = scope_lookup(&s.borrow()) {
                // Compile-time-resolved lexical parameter (issue #200 M3).
                Code::LocalGet {
                    depth,
                    slot,
                    sym: s.clone(),
                }
            } else {
                // Ordinary symbol → variable reference.
                Code::Var(s.clone())
            }
        }

        LispVal::Cons(cell) => {
            let car = &cell.car;
            let cdr = &cell.cdr;
            compile_cons(car, cdr, form)
        }

        // Lambdas, builtins, etc. that appear as source forms are unusual;
        // the tree-walker handles them correctly so just fall back.
        _ => crate::Code::Interp(seal(form)),
    }
}

/// Compile a cons-cell form `(car . rest)`.
fn compile_cons(car: &LispVal, rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    match car {
        LispVal::Symbol(s) => {
            // Read the special-form tag and immediately drop the borrow so
            // that any subsequent code can safely re-borrow the same symbol.
            let sf = s.borrow().special_form;
            match sf {
                Some(SpecialForm::Quote) => {
                    // (quote datum)
                    if let LispVal::Cons(cell) = rest
                        && cell.cdr == LispVal::Nil
                    {
                        Code::Const(cell.car.clone())
                    } else {
                        Code::Interp(seal(form))
                    }
                }
                Some(SpecialForm::If) => compile_if(rest, form),
                Some(SpecialForm::Progn) => compile_progn(rest, form),
                Some(SpecialForm::Cond) => compile_cond(rest, form),
                Some(SpecialForm::Let) => compile_let(rest, form),
                Some(SpecialForm::LetStar) => compile_let_star(rest, form),
                Some(SpecialForm::And) => match safe_list_to_vec(rest) {
                    Some(v) => Code::And(v.iter().map(compile).collect()),
                    None => Code::Interp(seal(form)),
                },
                Some(SpecialForm::Or) => match safe_list_to_vec(rest) {
                    Some(v) => Code::Or(v.iter().map(compile).collect()),
                    None => Code::Interp(seal(form)),
                },
                Some(SpecialForm::Setq) => compile_setq(rest, form),
                Some(SpecialForm::UnwindProtect) => compile_unwind_protect(rest, form),
                Some(SpecialForm::While) => compile_while(rest, form),
                Some(SpecialForm::For) => compile_for(rest, form),
                Some(SpecialForm::Lambda) => compile_lambda(rest, form),
                Some(SpecialForm::Function) => match rest {
                    // `#'(lambda ...)` is the lambda.
                    LispVal::Cons(arg)
                        if arg.cdr == LispVal::Nil
                            && let LispVal::Cons(l) = &arg.car
                            && let LispVal::Symbol(s) = &l.car
                            && s.borrow().special_form == Some(SpecialForm::Lambda) =>
                    {
                        compile_lambda(&l.cdr, form)
                    }
                    _ => Code::Interp(form.clone()),
                },
                Some(
                    tag @ (SpecialForm::Macro
                    | SpecialForm::Fexpr
                    | SpecialForm::Vau
                    | SpecialForm::Defmacro
                    | SpecialForm::Defexpr),
                ) => compile_operative(tag, rest, form),
                Some(_) => {
                    // All other special forms (defmacro, catch, prog, …):
                    // fall back to the tree-walker.
                    Code::Interp(seal(form))
                }
                None => {
                    if let Some(m) = macro_at_compile_time(s) {
                        return compile_macro_call(s, m, form);
                    }
                    // Ordinary symbol in head position → function call.
                    compile_call(car, rest, form)
                }
            }
        }
        // Non-symbol head (e.g. a lambda literal in call position): compile
        // as a call — exec will evaluate it and apply the result.
        other => compile_call(other, rest, form),
    }
}

/// Compile `(if cond then else)`.
///
/// `IF` takes exactly three operands (KERNEL.md); a one-armed `(if c t)` is
/// an error on every path, not an implicit `NIL` else (#506).
fn compile_if(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let forms = match safe_list_to_vec(rest) {
        Some(v) => v,
        None => return Code::Interp(seal(form)),
    };
    match forms.len() {
        3 => {
            let cond = compile(&forms[0]);
            let then = compile(&forms[1]);
            let els = compile(&forms[2]);
            Code::If(cond, then, els)
        }
        // Wrong number of sub-forms — tree-walker will give the right error.
        _ => Code::Interp(seal(form)),
    }
}

/// Compile `(progn f1 … fn)`.
fn compile_progn(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let forms = match safe_list_to_vec(rest) {
        Some(v) => v,
        None => return Code::Interp(seal(form)),
    };
    if forms.is_empty() {
        Code::Const(LispVal::Nil)
    } else {
        Code::Seq(forms.iter().map(compile).collect())
    }
}

/// Compile `(cond (t1 r1…) (t2 r2…) …)` to one `Code::Cond` node.
///
/// Clauses with a single form `(condition)` — which return the condition value
/// when truthy — cannot be compiled without evaluating the condition twice, so
/// that clause and every clause after it run on the tree-walker, inside the
/// same step.
fn compile_cond(rest: &LispVal, form: &LispVal) -> crate::Code {
    let clauses = match safe_list_to_vec(rest) {
        Some(v) => v,
        None => return crate::Code::Interp(seal(form)),
    };
    compile_cond_clauses(&clauses, form)
}

/// `(COND . clauses)` for only the not-yet-evaluated clauses, so a fallback
/// never re-runs tests of earlier clauses.
fn cond_remainder(clauses: &[LispVal], form: &LispVal) -> LispVal {
    let head = match form {
        LispVal::Cons(cell) => {
            let car = &cell.car;
            car.clone()
        }
        _ => return form.clone(),
    };
    let mut items = vec![head];
    items.extend(clauses.iter().cloned());
    vec_to_list(items)
}

fn compile_cond_clauses(clauses: &[LispVal], form: &LispVal) -> crate::Code {
    use crate::Code;
    let mut compiled = Vec::new();
    let mut rest: Option<LispVal> = None;
    for (i, clause) in clauses.iter().enumerate() {
        let clause_forms = match safe_list_to_vec(clause) {
            Some(v) if !v.is_empty() => v,
            _ => {
                rest = Some(cond_remainder(&clauses[i..], form));
                break;
            }
        };
        // Clause `(test)` with no result returns the test value when
        // truthy; the tree-walker handles it and every clause after it.
        if clause_forms.len() == 1 {
            rest = Some(cond_remainder(&clauses[i..], form));
            break;
        }
        compiled.push((
            compile(&clause_forms[0]),
            clause_forms[1..].iter().map(compile).collect(),
        ));
    }
    let otherwise = match rest {
        Some(remainder) => Code::Interp(seal(&remainder)),
        None => Code::Const(LispVal::Nil),
    };
    if compiled.is_empty() {
        return otherwise;
    }
    Code::Cond {
        clauses: compiled,
        otherwise: Shared::new(otherwise),
    }
}

/// Compile `(let ((v1 e1) …) body…)` for lexical (non-dynamic) variables.
///
/// Init expressions are evaluated in the outer environment (standard `let`
/// semantics).  Any binding that refers to a dynamic variable causes the whole
/// form to fall back to `Code::Interp` so the tree-walker's `DynamicBinding`
/// RAII guards are applied correctly.
fn compile_let(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;

    let args = match safe_list_to_vec(rest) {
        Some(v) if v.len() >= 2 => v,
        // Missing binding list or body → fall back (tree-walker gives a good error).
        _ => return Code::Interp(seal(form)),
    };

    let binding_forms = match safe_list_to_vec(&args[0]) {
        Some(v) => v,
        None => return Code::Interp(seal(form)),
    };

    // Validate every binder before compiling any init: compiling expands
    // macros, which must happen once.
    let mut inits: Vec<(u32, LispVal)> = Vec::with_capacity(binding_forms.len());
    for binding in &binding_forms {
        let pair = match safe_list_to_vec(binding) {
            Some(v) if v.len() == 2 => v,
            _ => return Code::Interp(seal(form)),
        };
        if let LispVal::Symbol(s) = &pair[0] {
            let sb = s.borrow();
            if is_special(&sb) || check_bindable(&sb.name, "LET").is_err() {
                // Dynamic bindings require RAII guards; constant/keyword
                // targets must error via the tree-walker (#237) — fall back.
                return Code::Interp(seal(form));
            }
            let id = sb.id;
            drop(sb);
            inits.push((id, pair[1].clone()));
        } else {
            return Code::Interp(seal(form));
        }
    }
    let bindings: Vec<(u32, Shared<Code>)> = inits
        .iter()
        .map(|(id, init)| (*id, compile(init)))
        .collect();

    // Body: single form is compiled directly; multiple forms become a Seq
    // so the last is in tail position. The body sees one new run-time
    // frame. With distinct binders that frame is a slot frame (issue #200
    // M3 slice 2): binder reads become LocalGet and the level is a Slot
    // scope. Duplicate binder ids (degenerate `(let ((x 1) (x 2)) …)`)
    // keep the map path — position-based slots would resolve the first
    // occurrence where map semantics keep the last.
    let ids: Vec<u32> = bindings.iter().map(|(id, _)| *id).collect();
    let distinct = {
        let mut seen = ids.clone();
        seen.sort_unstable();
        seen.dedup();
        seen.len() == ids.len()
    };
    let routing = if distinct {
        Some(Shared::new(ids.clone()))
    } else {
        None
    };
    let body = {
        let _g = ScopeGuard::push(if distinct {
            ScopeLevel::Slot(ids)
        } else {
            ScopeLevel::Opaque(ids)
        });
        if args.len() == 2 {
            compile(&args[1])
        } else {
            Shared::new(Code::Seq(args[1..].iter().map(compile).collect()))
        }
    };

    Code::Let {
        bindings,
        routing,
        body,
    }
}

/// Compile `(let* ((v1 e1) …) body…)` for lexical (non-dynamic) variables.
///
/// Mirrors the tree-walker's `LET*` (one frame, sequential): init `i` runs
/// inside the child frame with binders `0..i` bound. The fallback rules are
/// `compile_let`'s: a malformed form, or any dynamic or unbindable binder,
/// hands the whole form to the tree-walker, which installs the
/// `DynamicBinding` guards and reports the canonical errors in its order.
fn compile_let_star(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;

    let args = match safe_list_to_vec(rest) {
        Some(v) if v.len() >= 2 => v,
        _ => return Code::Interp(seal(form)),
    };
    let binding_forms = match safe_list_to_vec(&args[0]) {
        Some(v) => v,
        None => return Code::Interp(seal(form)),
    };

    // Validate every binder before compiling any init, so the scope levels
    // below know the full binder list.
    let mut pairs: Vec<(u32, LispVal)> = Vec::with_capacity(binding_forms.len());
    for binding in &binding_forms {
        let pair = match safe_list_to_vec(binding) {
            Some(v) if v.len() == 2 => v,
            _ => return Code::Interp(seal(form)),
        };
        let LispVal::Symbol(s) = &pair[0] else {
            return Code::Interp(seal(form));
        };
        let sb = s.borrow();
        if is_special(&sb) || check_bindable(&sb.name, "LET*").is_err() {
            return Code::Interp(seal(form));
        }
        pairs.push((sb.id, pair[1].clone()));
    }

    let ids: Vec<u32> = pairs.iter().map(|(id, _)| *id).collect();
    let distinct = {
        let mut seen = ids.clone();
        seen.sort_unstable();
        seen.dedup();
        seen.len() == ids.len()
    };

    // Each init executes inside the let* frame (one level deeper than the
    // enclosing scope). With distinct binders, binders before it are slot
    // reads and the rest shadow without being addressable; duplicate
    // binders keep the map path and an Opaque level throughout.
    let mut bindings: Vec<(u32, Shared<Code>)> = Vec::with_capacity(pairs.len());
    for (i, (id, init)) in pairs.iter().enumerate() {
        let _g = ScopeGuard::push(if distinct {
            ScopeLevel::SlotPrefix(ids.clone(), i)
        } else {
            ScopeLevel::Opaque(ids.clone())
        });
        bindings.push((*id, compile(init)));
    }

    let routing = if distinct {
        Some(Shared::new(ids.clone()))
    } else {
        None
    };
    let body = {
        let _g = ScopeGuard::push(if distinct {
            ScopeLevel::Slot(ids)
        } else {
            ScopeLevel::Opaque(ids)
        });
        if args.len() == 2 {
            compile(&args[1])
        } else {
            Shared::new(Code::Seq(args[1..].iter().map(compile).collect()))
        }
    };

    Code::LetStar {
        bindings,
        routing,
        body,
    }
}

/// Compile `(setq v1 e1 v2 e2 …)`.
///
/// Each `vi` must be a bare symbol; a malformed (odd-length, or non-symbol
/// variable) form falls back so the tree-walker reports the right error.
/// A target the compile-time scope stack resolves to a slot frame is
/// recorded in the [`crate::SetTarget`]: the write goes to that slot, so it
/// stays with the lexical binding the way the function's reads do under the
/// elaboration-time rule (#800, #819) — a later proclamation of the name
/// must not divert the write to the dynamic cell while reads stay lexical.
/// Unresolved targets (free, or dynamic now) go through
/// [`Environment::update_sym`], which already handles dynamic vs. lexical resolution (and creates the
/// variable in the current environment if unbound), matching the
/// tree-walker's `SETQ` semantics exactly — no dynamic-binding RAII is
/// needed because `setq` mutates an existing cell rather than installing
/// one.
fn compile_setq(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let forms = match safe_list_to_vec(rest) {
        Some(v) if v.len() % 2 == 0 => v,
        // Odd arg count or dotted list — tree-walker gives the right error.
        _ => return Code::Interp(seal(form)),
    };
    let mut pairs = Vec::with_capacity(forms.len() / 2);
    for pair in forms.as_chunks::<2>().0 {
        match &pair[0] {
            // Constant/keyword targets (T, :FOO) fall back to the tree-walker
            // so the SETQ arm raises its "cannot rebind" error (issue #237).
            LispVal::Symbol(s) if check_bindable(&s.borrow().name, "SETQ").is_ok() => {
                let slot = scope_lookup(&s.borrow());
                pairs.push((
                    crate::SetTarget {
                        sym: s.clone(),
                        slot,
                    },
                    compile(&pair[1]),
                ))
            }
            _ => return Code::Interp(seal(form)),
        }
    }
    Code::SetVar(pairs)
}

/// Compile `(unwind-protect body cleanup…)`.
fn compile_unwind_protect(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let forms = match safe_list_to_vec(rest) {
        Some(v) if !v.is_empty() => v,
        _ => return Code::Interp(seal(form)),
    };
    let body = compile(&forms[0]);
    let cleanups = forms[1..].iter().map(compile).collect();
    Code::UnwindProtect { body, cleanups }
}

/// Compile `(while cond body…)`.
fn compile_while(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let forms = match safe_list_to_vec(rest) {
        Some(v) if !v.is_empty() => v,
        _ => return Code::Interp(seal(form)),
    };
    let cond = compile(&forms[0]);
    let body = forms[1..].iter().map(compile).collect();
    Code::While { cond, body }
}

/// Compile `(for (var start end [step]) body…)`.
fn compile_for(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let args = match safe_list_to_vec(rest) {
        Some(v) if !v.is_empty() => v,
        _ => return Code::Interp(seal(form)),
    };
    let spec = match safe_list_to_vec(&args[0]) {
        Some(v) if v.len() == 3 || v.len() == 4 => v,
        _ => return Code::Interp(seal(form)),
    };
    let var_id = match &spec[0] {
        LispVal::Symbol(s) => {
            let sb = s.borrow();
            if is_special(&sb) || check_bindable(&sb.name, "FOR").is_err() {
                return Code::Interp(seal(form));
            }
            sb.id
        }
        _ => return Code::Interp(seal(form)),
    };
    let start = compile(&spec[1]);
    let end = compile(&spec[2]);
    let step = if spec.len() == 4 {
        Some(compile(&spec[3]))
    } else {
        None
    };
    // INVARIANT (issue #200 M3): every compiled construct whose exec arm
    // creates a run-time frame must push a scope level around the code
    // compiled to run inside that frame, or LocalGet depths go stale —
    // For's exec binds `var` in slot 0 of a `loop_env` slot frame, so its
    // body compiles under a Slot level and reads `var` as a LocalGet.
    // (Bounds/step evaluate in the OUTER env and compile outside it.) An
    // earlier omission of the scope level mis-addressed
    // enclosing params from inside `for` bodies — caught by the stdlib
    // suite's `subarray` and pinned by tests/test_slot_frames.rs.
    let body = {
        let _g = ScopeGuard::push(ScopeLevel::Slot(vec![var_id]));
        args[1..].iter().map(compile).collect()
    };
    Code::For {
        var_id,
        start,
        end,
        step,
        body,
    }
}

/// Compile a `(lambda (params…) body…)` literal.
///
/// The body is compiled **once** here (at the enclosing definition's compile
/// time) into a [`Code::MakeLambda`] node.  Executing that node only builds the
/// closure — capturing the current environment and interning parameter ids —
/// and reuses this pre-compiled body, instead of handing the literal back to
/// the tree-walker (which re-ran `compile` on every call before issue #233).
///
/// The pre-compiled body mirrors what `make_lambda`'s `compile(final_body)`
/// would produce: a single body expression compiles directly; multiple
/// expressions become a `Code::Seq` (identical to compiling a `PROGN` wrapper).
fn compile_lambda(rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    // rest = (params . body_list)
    let LispVal::Cons(cell) = rest else {
        return Code::Interp(seal(form));
    };
    let params = &cell.car;
    let body_list = &cell.cdr;
    let body_forms = match safe_list_to_vec(body_list) {
        // An empty or dotted body is a malformed lambda — let the tree-walker
        // produce the canonical error message.
        Some(v) if !v.is_empty() => v,
        _ => return Code::Interp(seal(form)),
    };
    // The body as one form, which introspection shows: a lone expression, or a
    // PROGN, as in `make_lambda`.
    let body = match (
        body_forms.as_slice(),
        super::expand::elaborated_symbol("PROGN"),
    ) {
        ([one], _) => one.clone(),
        (_, Some(progn)) => LispVal::cons(progn, body_list.clone()),
        _ => return Code::Interp(seal(form)),
    };
    // The inner body compiles under the lambda's own parameter scope,
    // stacked over the enclosing scope — a reference from the inner body to
    // an enclosing lambda's parameter becomes a LocalGet whose depth counts
    // through this level (issue #200 M3). Non-simple parameter lists
    // (&REST, non-symbols) compile scopeless: their call frames may bind
    // through the map, and plain Var is always sound.
    let compiled_body = {
        let _g = ScopeGuard::push(param_scope_level(params));
        if body_forms.len() == 1 {
            compile(&body_forms[0])
        } else {
            Shared::new(Code::Seq(body_forms.iter().map(compile).collect()))
        }
    };
    // Parameter specialness is fixed now, when the enclosing body is
    // elaborated, not when the closure is later constructed (#800, #819).
    let elaborated_at = COMPILE_NUMBER.get();
    Code::MakeLambda {
        elaborated_at,
        params: params.clone(),
        body,
        compiled_body,
    }
}

/// Compile a form that makes or defines a macro, a fexpr or a vau. The body is
/// elaborated here, with the code around the form, as that of a `lambda` is.
fn compile_operative(tag: SpecialForm, rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    // The tree-walker reports the error of a malformed form.
    let Some(args) = safe_list_to_vec(rest) else {
        return Code::Interp(form.clone());
    };
    let (params, body) = match (tag, args.as_slice()) {
        (SpecialForm::Defmacro | SpecialForm::Defexpr, [_, params, .., _])
            if args.len() == 3 || args.len() == 4 =>
        {
            (params, &args[args.len() - 1..])
        }
        (SpecialForm::Macro | SpecialForm::Fexpr | SpecialForm::Vau, [params, body @ ..]) => {
            (params, body)
        }
        _ => return Code::Interp(form.clone()),
    };
    // The frame that the operative closes over can be one that the tree-walker
    // made, so the body addresses the variables around it by name.
    let scope = if tag == SpecialForm::Vau {
        vau_scope_level(params)
    } else {
        param_scope_level(params)
    };
    let compiled_body = super::expand::outside_frames(|| {
        let _g = ScopeGuard::push(scope);
        match body {
            [] => Shared::new(Code::Const(LispVal::Nil)),
            [one] => compile(one),
            many => Shared::new(Code::Seq(many.iter().map(compile).collect())),
        }
    });
    Code::MakeOperative {
        form: form.clone(),
        compiled_body,
        elaborated_at: COMPILE_NUMBER.get(),
    }
}

/// Compile the list `form` as a call, whatever its head names.
pub(super) fn compile_plain_call(form: &LispVal) -> crate::Code {
    match form {
        LispVal::Cons(c) => compile_call(&c.car, &c.cdr, form),
        _ => crate::Code::Interp(form.clone()),
    }
}

/// Compile a generic function call `(head arg1 … argN)`.
fn compile_call(head: &LispVal, rest: &LispVal, form: &LispVal) -> crate::Code {
    use crate::Code;
    let arg_forms = match safe_list_to_vec(rest) {
        Some(v) => v,
        // Dotted argument list — the tree-walker will signal the right error.
        None => return Code::Interp(seal(form)),
    };
    let callee = compile(head);
    let args = arg_forms.iter().map(compile).collect();
    // Store the original form so exec can fall back to eval when the callee
    // turns out to be a macro, fexpr, or vau (which need unevaluated args).
    Code::Call {
        callee,
        args,
        original: form.clone(),
    }
}

// ─── exec ────────────────────────────────────────────────────────────────────

/// Execute a compiled [`Code`] tree with a TCO trampoline.
///
/// This is a thin entry point around the *same* trampoline `eval()` uses
/// (see [`super::functions::exec_entry`]) — the two share one loop so that a
/// tail call crossing between compiled `Code` and an uncompiled `Code::Interp`
/// form (and back) costs no native stack depth. Splitting them into
/// independent trampolines was the root cause of issue #200 M1's TCO
/// regression: each crossing was a plain (non-tail) Rust call, so both the
/// native stack and the eval-depth counter grew per iteration.
///
/// A run that enters a function body holds one unit of the recursion limit
/// ([`super::core::enter_body`]), as in the tree-walker. Tail calls, whether
/// they stay in `Code` or hand off to a raw AST form, stay in the same run
/// and take no more.
pub(super) fn exec(
    code: &Shared<crate::Code>,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    exec_held(code, env, false)
}

/// [`exec`] for a run whose caller already took the depth unit for the body it
/// enters (`apply` of a lambda with a compiled body, a macro expander run;
/// #820).
pub(super) fn exec_held(
    code: &Shared<crate::Code>,
    env: &Shared<Environment>,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    use crate::Code;
    // Leaf fast path: a constant or variable read finishes in one step and
    // never tail-calls or pushes a backtrace frame, so the trampoline (code
    // and env refcount bumps, backtrace slot bookkeeping, the loop) is pure
    // overhead. The one fuel step is kept. A leaf runs no Lisp code, so it
    // makes no pending call and needs no stack check (issue #703, #820).
    match &**code {
        Code::Const(v) => {
            super::core::charge_kernel_fuel()?;
            Ok(v.clone())
        }
        Code::LocalGet { depth, slot, sym } => {
            super::core::charge_kernel_fuel()?;
            local_get_value(*depth, *slot, sym, env)
        }
        Code::Var(sym) => {
            super::core::charge_kernel_fuel()?;
            var_value(sym, env)
        }
        // A non-tail call through a named callee: the same stack check,
        // backtrace slot and fuel step `exec_entry` takes, but a builtin
        // callee returns its value directly instead of round-tripping a
        // `TcoStep` through the trampoline. Any other callee continues
        // exactly as the trampoline would.
        Code::Call {
            callee,
            args,
            original,
        } if matches!(**callee, Code::Var(_) | Code::LocalGet { .. }) => {
            super::core::check_stack()?;
            let bt_prev = super::core::bt_enter();
            let r = exec_call(callee, args, original, env, caller_holds);
            super::core::bt_exit(bt_prev, r.is_ok());
            r
        }
        _ => exec_entry_held(code, env, caller_holds),
    }
}

/// Body of the named-callee fast path in [`exec`], run after its stack
/// check, in its backtrace slot: the trampoline's fuel step, then the callee.
/// A builtin is applied here; anything else takes the `Code::Call` step
/// and, if that tail-calls, the trampoline loop, as `exec_entry` would.
#[inline]
fn exec_call(
    callee: &Shared<crate::Code>,
    args: &[Shared<crate::Code>],
    original: &LispVal,
    env: &Shared<Environment>,
    caller_holds: bool,
) -> Result<LispVal, LispError> {
    super::core::charge_kernel_fuel()?;
    let func = exec(callee, env)?;
    if let LispVal::Builtin(_) = func {
        let mut eval_args = crate::environment::SlotVec::new();
        for a in args {
            eval_args.push(exec(a, env)?);
        }
        return apply(&func, &eval_args, env);
    }
    match call_step(func, args, original, env)? {
        TcoStep::Done(r) => r,
        step => super::functions::trampoline_loop_held(step, caller_holds),
    }
}

/// Value of a `Code::LocalGet`: the direct slot read, or the nearest frame
/// binding, or full resolution on the rare fallbacks (see the variant's
/// docs).
#[inline]
fn local_get_value(
    depth: u16,
    slot: u16,
    sym: &Shared<SharedCell<crate::Symbol>>,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // Fast path: direct slot read, no symbol resolution, no hashing. The
    // read is final even when the symbol has been proclaimed dynamic since
    // compilation: the binding was elaborated lexically and, per the
    // elaboration-time rule (#800, #819), the reference stays lexical with
    // it — a late proclamation redirects nothing already elaborated.
    if let Some(v) = env.local_get(depth, slot) {
        return Ok(v);
    }
    // The frame at `depth` keeps the binding in its map (a tree-walker
    // `apply` call path builds no routing), or is a `LET*` frame that has
    // not bound it yet: search the frames, still lexically.
    prices::variable(sym, env)?;
    if let Some(v) = env.local_get_lexical(sym) {
        return Ok(v);
    }
    // No frame binds the symbol (a `LET*` init that reads a global of the
    // same name): full resolution reads the symbol cell.
    env.resolve(sym).ok_or_else(|| unbound_variable(sym, env))
}

/// Value of a `Code::Var`: resolve the symbol, or the unbound-variable error.
#[inline]
fn var_value(
    sym: &Shared<SharedCell<crate::Symbol>>,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    prices::variable(sym, env)?;
    match env.resolve(sym) {
        Some(v) => Ok(v),
        None => Err(unbound_variable(sym, env)),
    }
}

#[cold]
#[inline(never)]
fn unbound_variable(
    sym: &Shared<SharedCell<crate::Symbol>>,
    env: &Shared<Environment>,
) -> LispError {
    let name = sym.borrow().name.clone();
    let suffix = crate::boot::unbound_suffix(&name, env);
    LispError::native(
        crate::ConditionClass::UnboundVariable,
        format!("unbound variable: {name}{suffix}"),
    )
}

/// Perform one exec trampoline step.
pub(super) fn exec_step(
    code: &crate::Code,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    use crate::Code;
    match code {
        Code::Const(v) => Ok(TcoStep::Done(Ok(v.clone()))),

        Code::LocalGet { depth, slot, sym } => {
            Ok(TcoStep::Done(local_get_value(*depth, *slot, sym, env)))
        }

        Code::Var(sym) => Ok(TcoStep::Done(var_value(sym, env))),

        Code::MakeLambda {
            params,
            body,
            compiled_body,
            elaborated_at,
        } => Ok(TcoStep::Done(super::functions::build_lambda(
            params,
            body,
            compiled_body.clone(),
            *elaborated_at,
            env,
        ))),

        Code::MakeOperative {
            form,
            compiled_body,
            elaborated_at,
        } => {
            OPERATIVE_BODY.set(Some((compiled_body.clone(), *elaborated_at)));
            let step = super::special_forms::eval_step(form, env);
            // Still there if the form is malformed.
            OPERATIVE_BODY.take();
            step
        }

        Code::Deferred { form, code } => {
            let made = code.borrow().clone();
            let made = match made {
                Some(made) => made,
                None => {
                    let made = super::expand::compile_form(form, env)?;
                    // No stack was left to compile it, now or on a new try.
                    if matches!(&*made, Code::Deferred { .. }) {
                        return Err(super::core::stack_error());
                    }
                    *code.borrow_mut() = Some(made.clone());
                    made
                }
            };
            Ok(TcoStep::ExecTail(made, env.clone(), false))
        }

        // Fallback: hand the original AST form to the tree-walker side of the
        // *same* trampoline. This must be a tail hand-off (not a plain `eval`
        // call) because `Interp` can legitimately sit in tail position (e.g. a
        // dynamic `let` the compiler couldn't lower) — see issue #200 M1'.
        //
        // The form's first step runs here, in this step, exactly as the
        // tree-walker would run it: the same fuel is charged for a form in
        // either tier (Paul, 2026-12-11: compiled and interpreted code must
        // reckon fuel the same).
        Code::Interp(form) => super::special_forms::eval_step(form, env),

        Code::Cond { clauses, otherwise } => {
            for (test, body) in clauses {
                if exec(test, env)?.is_truthy() {
                    let (last, init) = match body.split_last() {
                        Some(split) => split,
                        None => return Ok(TcoStep::Done(Ok(LispVal::Nil))),
                    };
                    for f in init {
                        exec(f, env)?;
                    }
                    return Ok(TcoStep::ExecTail(last.clone(), env.clone(), false));
                }
            }
            match &**otherwise {
                Code::Const(v) => Ok(TcoStep::Done(Ok(v.clone()))),
                Code::Interp(form) => super::special_forms::eval_step(form, env),
                _ => Ok(TcoStep::ExecTail(otherwise.clone(), env.clone(), false)),
            }
        }

        Code::If(cond, then, els) => {
            // Condition is non-tail — evaluate it via exec so compiled
            // sub-expressions still benefit from the fast path.
            let test = exec(cond, env)?;
            let branch = if test.is_truthy() {
                then.clone()
            } else {
                els.clone()
            };
            // Then/else branch is tail — loop.
            Ok(TcoStep::ExecTail(branch, env.clone(), false))
        }

        Code::Seq(forms) => {
            match forms.len() {
                0 => Ok(TcoStep::Done(Ok(LispVal::Nil))),
                1 => {
                    // Single form — it is the tail.
                    Ok(TcoStep::ExecTail(forms[0].clone(), env.clone(), false))
                }
                n => {
                    // Evaluate all but the last (non-tail).
                    for f in &forms[..n - 1] {
                        exec(f, env)?;
                    }
                    // Last form is the tail.
                    Ok(TcoStep::ExecTail(forms[n - 1].clone(), env.clone(), false))
                }
            }
        }

        Code::Let {
            bindings,
            routing,
            body,
        } => {
            // Evaluate all init expressions in the *outer* env (standard let
            // semantics: bindings do not see each other), then bind — into a
            // slot frame when the compiler built a routing table (#200 M3).
            let let_env = match routing {
                Some(rt) => {
                    let mut values = crate::environment::SlotVec::with_capacity(bindings.len());
                    for (_, init_code) in bindings {
                        values.push(exec(init_code, env)?);
                    }
                    Environment::new_child_with_slots(env, rt.clone(), values)
                }
                None => {
                    let let_env = Environment::new_child(env);
                    for (id, init_code) in bindings {
                        let val = exec(init_code, env)?;
                        let_env.set_id(*id, val);
                    }
                    let_env
                }
            };
            // Body is in tail position — loop with the child env.
            Ok(TcoStep::ExecTail(body.clone(), let_env, false))
        }

        Code::LetStar {
            bindings,
            routing,
            body,
        } => {
            // One child frame; each init runs inside it, then binds.
            let let_env = match routing {
                Some(rt) => {
                    let let_env = Environment::new_child_with_pending_slots(env, rt.clone());
                    for (_, init_code) in bindings {
                        let val = exec(init_code, &let_env)?;
                        let_env.push_slot(val);
                    }
                    let_env
                }
                None => {
                    let let_env = Environment::new_child(env);
                    for (id, init_code) in bindings {
                        let val = exec(init_code, &let_env)?;
                        let_env.set_id(*id, val);
                    }
                    let_env
                }
            };
            Ok(TcoStep::ExecTail(body.clone(), let_env, false))
        }

        // AND / OR: every operand is a non-tail `exec`, matching the
        // tree-walker's per-operand `eval` (same depth and fuel per operand).
        Code::And(forms) => {
            if forms.is_empty() {
                return Ok(TcoStep::Done(Ok(LispVal::Symbol(env.intern_symbol("T")))));
            }
            let mut last = LispVal::Nil;
            for f in forms {
                last = exec(f, env)?;
                if !last.is_truthy() {
                    return Ok(TcoStep::Done(Ok(LispVal::Nil)));
                }
            }
            Ok(TcoStep::Done(Ok(last)))
        }

        Code::Or(forms) => {
            for f in forms {
                let v = exec(f, env)?;
                if v.is_truthy() {
                    return Ok(TcoStep::Done(Ok(v)));
                }
            }
            Ok(TcoStep::Done(Ok(LispVal::Nil)))
        }

        Code::SetVar(pairs) => {
            // Not a tail position: SETQ's result is the last assigned value,
            // an ordinary (non-tail) expression result.
            let mut last = None;
            for (target, init) in pairs {
                let val = exec(init, env)?;
                // A compile-time-resolved target writes its slot directly
                // (#800, #819), or the nearest frame binding when that slot
                // does not exist at run time; when no frame binds the
                // symbol, fall back to the symbol-aware update, which
                // handles dynamic vs. lexical resolution. Symbol-aware update (issue #285): a gensym
                // target writes its own cell/frame entry, not an interned
                // twin. update_sym takes only short-lived borrows of `sym`
                // internally, so the issue #156 borrow-discipline concern
                // does not apply.
                // A slot hit passes no made environment, so it pays nothing.
                prices::variable(&target.sym, env)?;
                match target.slot {
                    Some((depth, slot)) if env.local_set(depth, slot, &target.sym, &val) => {}
                    _ => {
                        if !Environment::try_update_sym(env, &target.sym, val.clone()) {
                            return Err(locked_error("SETQ"));
                        }
                    }
                }
                last = Some(val);
            }
            Ok(TcoStep::Done(Ok(last.unwrap_or(LispVal::Nil))))
        }

        Code::UnwindProtect { body, cleanups } => {
            // BODY is non-tail: cleanups must always run after it, even if it
            // errors or performs a non-local exit (matches `eval`'s handling).
            // Exhaustion inside a cleanup ends the fence, and the cleanups left
            // run on the allowance (F4, F6).
            let mut result = exec(body, env);
            for cleanup in cleanups {
                if let Err(LispError::FuelExhausted) = exec(cleanup, env) {
                    result = Err(LispError::FuelExhausted);
                }
            }
            Ok(TcoStep::Done(result))
        }

        Code::While { cond, body } => {
            loop {
                if !exec(cond, env)?.is_truthy() {
                    break;
                }
                for f in body {
                    exec(f, env)?;
                }
            }
            Ok(TcoStep::Done(Ok(LispVal::Nil)))
        }

        Code::For {
            var_id,
            start,
            end,
            step,
            body,
        } => {
            let as_int = |v: &LispVal, who: &str| -> Result<i64, LispError> {
                match v {
                    LispVal::Number(n) => Ok(*n),
                    other => Err(crate::type_error(format!(
                        "for {who} must be an integer, got {}",
                        err_val(other)
                    ))),
                }
            };
            let start_i = as_int(&exec(start, env)?, "start")?;
            let end_i = as_int(&exec(end, env)?, "end")?;
            let step_i = match step {
                Some(s) => as_int(&exec(s, env)?, "step")?,
                None => 1,
            };
            if step_i == 0 {
                return Ok(TcoStep::Done(Err(crate::range_error(
                    crate::jit::FOR_STEP_ZERO.to_string(),
                ))));
            }

            // One slot frame for the whole loop; `var` lives in slot 0 and
            // is overwritten in place each pass (the same storage `set_id`
            // and SETQ of `var` reach through the routing table), so the
            // body reads it as a LocalGet instead of a frame-map probe.
            let mut first = crate::environment::SlotVec::new();
            first.push(LispVal::Number(start_i));
            let loop_env =
                Environment::new_child_with_slots(env, Shared::new(vec![*var_id]), first);
            let mut i = start_i;
            loop {
                // Inclusive bound; direction depends on the sign of step.
                if (step_i > 0 && i > end_i) || (step_i < 0 && i < end_i) {
                    break;
                }
                loop_env.set_slot(0, LispVal::Number(i));
                if body.is_empty() {
                    // A round is work, so it is not free (docs/fuel.md).
                    charge_kernel_fuel()?;
                }
                for f in body {
                    exec(f, &loop_env)?;
                }
                match i.checked_add(step_i) {
                    Some(n) => i = n,
                    None => break,
                }
            }
            Ok(TcoStep::Done(Ok(LispVal::Nil)))
        }

        Code::MacroCall {
            sym,
            original,
            site,
        } => macro_call_step(sym, original, site, env),

        Code::Call {
            callee,
            args,
            original,
        } => {
            // Evaluate callee (non-tail).
            let func = exec(callee, env)?;
            call_step(func, args, original, env)
        }
    }
}

/// The operator of a call form, for naming an operative in an error.
fn head_of(form: &LispVal) -> Option<&LispVal> {
    match form {
        LispVal::Cons(c) => Some(&c.car),
        _ => None,
    }
}

/// The rest of a `Code::Call` step once its callee has been evaluated.
#[inline]
fn call_step(
    func: LispVal,
    args: &[Shared<crate::Code>],
    original: &LispVal,
    env: &Shared<Environment>,
) -> Result<TcoStep, LispError> {
    // A macro value that no global name denoted when this code was
    // elaborated: a local variable holds it, or an expression returned it. It
    // behaves as an operative, expanded and evaluated by every call (#814).
    if let LispVal::Macro(_) = &func {
        let rest = match original {
            LispVal::Cons(c) => {
                check_macro_head(&c.car, env)?;
                super::functions::check_named_arity_unevaluated(&c.car, &func, &c.cdr)?;
                c.cdr.clone()
            }
            _ => LispVal::Nil,
        };
        return apply_unevaluated(&func, &rest, head_of(original), env);
    }

    // Fexprs and vau operatives need their arguments *unevaluated*
    // and must stay fresh every call (never cached). The operator
    // (`func`) is already evaluated above; dispatch it directly with
    // the unevaluated operand tail so we don't re-evaluate the
    // operator expression (#226).
    if super::special_forms::takes_operands(&func) {
        let rest = match original {
            LispVal::Cons(c) => {
                super::functions::check_named_arity_unevaluated(&c.car, &func, &c.cdr)?;
                c.cdr.clone()
            }
            _ => LispVal::Nil,
        };
        return apply_unevaluated(&func, &rest, head_of(original), env);
    }

    // Evaluate all arguments (non-tail).
    // Inline for up to 4 arguments: a builtin call (the common case
    // at leaves) then allocates nothing; a lambda call moves the buffer
    // into its slot frame (issue #703: inline there too).
    let mut eval_args: crate::environment::SlotVec = if args.len() <= 4 {
        crate::environment::SlotVec::new()
    } else {
        crate::environment::SlotVec::with_capacity(args.len())
    };
    for a in args {
        eval_args.push(exec(a, env)?);
    }
    if let LispVal::Cons(c) = original {
        super::functions::check_named_arity(&c.car, &func, eval_args.len())?;
    }

    // A compiled lambda with a dynamic parameter: bind with guards and hand
    // body and guards to the running trampoline, so tail calls stay tail
    // calls. `apply` would start a nested `exec` for each iteration.
    if let LispVal::Lambda(ref lambda) = func
        && lambda.compiled.is_some()
        && lambda_params_dynamic(lambda)
    {
        if let LispVal::Cons(c) = original
            && let LispVal::Symbol(name) = &c.car
        {
            let id = name.borrow().id;
            if let Some(op) = env.intrinsic_for(id, lambda, eval_args.len())
                && let Some(r) = super::intrinsics::call_intrinsic(op, &eval_args, env)
            {
                return Ok(TcoStep::Done(r));
            }
            crate::evaluator::core::bt_note_tail(id);
        }
        return super::special_forms::enter_lambda(lambda, eval_args, env);
    }

    // TCO for compiled lambdas (fixed-arity or `&rest`): skip the Rust
    // frame entirely by setting up the child env and looping.
    // Skip the fast path when one of THIS lambda's params is dynamic —
    // fall through to `apply` which installs DynamicBinding guards
    // correctly. (This used to gate on the world-global
    // has_any_dynamic() flag alone, which silently disabled compiled
    // TCO everywhere the moment the stdlib defined its first dynamic
    // variable — *RESTARTS* exposed it. The global flag remains as
    // the cheap first check.)
    if let LispVal::Lambda(ref lambda) = func
        && let Some(ref compiled_body) = lambda.compiled
        && !lambda_params_dynamic(lambda)
    {
        // Backtrace frame for the compiled fast path (see
        // eval_application for the tree-walker twin).
        if let LispVal::Cons(c) = original
            && let LispVal::Symbol(name) = &c.car
        {
            let id = name.borrow().id;
            // Native twin of a stdlib list leaf (#724): only while
            // the callee is still the registered stdlib closure.
            if let Some(op) = env.intrinsic_for(id, lambda, eval_args.len())
                && let Some(r) = super::intrinsics::call_intrinsic(op, &eval_args, env)
            {
                return Ok(TcoStep::Done(r));
            }
            crate::evaluator::core::bt_note_tail(id);
        }
        match lambda.rest_param_id {
            None if lambda.params.len() == eval_args.len() => {
                // Slot frame (issue #200 M3): parameter values land
                // directly in slots, ready for LocalGet.
                // The trampoline builds the frame, or reuses the
                // one it owns when nothing else holds it (#727).
                return Ok(TcoStep::ExecSlots(
                    compiled_body.clone(),
                    lambda.env.clone(),
                    lambda.param_routing.clone(),
                    eval_args,
                    lambda.elaborated_at,
                    true,
                ));
            }
            Some(rest_param_id) if eval_args.len() >= lambda.params.len() => {
                // Fixed params in slots; the &REST list binds through
                // the map (its id is not in the routing table).
                let n_fixed = lambda.params.len();
                let mut eval_args = eval_args;
                let rest: Vec<LispVal> = eval_args.drain(n_fixed..).collect();
                let new_env = Environment::new_child_with_slots(
                    &lambda.env,
                    lambda.param_routing.clone(),
                    eval_args,
                );
                new_env.set_id(rest_param_id, rest_list(rest)?);
                new_env.set_horizon(lambda.elaborated_at);
                return Ok(TcoStep::ExecTail(compiled_body.clone(), new_env, true));
            }
            // Arity mismatch — fall through to `apply` for the error.
            _ => {}
        }
    }

    // Builtins, natives, wrapped operatives, uncompiled lambdas, and arity
    // mismatches.
    super::special_forms::apply_values_step(&func, eval_args, env)
}

/// True when any of `lambda`'s parameters (fixed or `&rest`) was dynamic when
/// the closure was elaborated — the case the compiled TCO fast path must
/// leave to `apply`'s DynamicBinding guards.
pub(super) fn lambda_params_dynamic(lambda: &crate::Lambda) -> bool {
    !lambda.dynamic_params.is_empty()
}
