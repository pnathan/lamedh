//! Typed functions under a fuel budget (`docs/fuel.md` F1, F10).
//!
//! Compiled code does not count steps. While a budget is armed, a call of a
//! typed function therefore runs the Lisp source it was compiled from, so it
//! costs what its source costs whether or not this host compiled it.
//!
//! The source runs with typed semantics: arguments are converted as the typed
//! membrane converts them, a `(make-array n)` starts with the zero of its
//! element type, calls between typed functions go straight to the callee, and
//! the operators of typed code keep the library's meaning.

use super::*;
use crate::NativeFn;
use crate::environment::SlotVec;
use crate::jit::{Ty, Value};

/// What a call of a native function runs while fuel is armed.
#[derive(Clone, Debug)]
pub(crate) enum MeteredCall {
    /// A `defun` that was compiled on its own account: its closure.
    Closure(LispVal),
    /// A typed function called from dynamic code: its source, after its
    /// arguments are converted. Holds the registry id.
    Typed(usize),
    /// A typed function called from a typed body: its source, as is.
    Inner(usize),
}

/// The metered edition of a typed function, by registry id.
#[derive(Clone, Debug)]
pub(crate) enum TypedSource {
    /// Its source as a closure (see [`typed_source`]).
    Closure(LispVal),
    /// The constructor of the record type `name`, which has this many fields.
    Construct(String, usize),
    /// Reads the field with this index of a record.
    Field(usize),
    /// It changes a record in place, which only compiled code can do.
    Unpriced,
}

type NativeObj = Shared<Box<NativeFn>>;

/// The step of a call of the native `f` while fuel is armed, or `None` for a
/// native that has no Lisp source (a host function).
pub(super) fn call(
    f: &NativeObj,
    args: SlotVec,
    env: &Shared<Environment>,
) -> Result<Result<TcoStep, SlotVec>, LispError> {
    let step = match env.metered_call(f) {
        None => return Ok(Err(args)),
        Some(MeteredCall::Closure(source)) => apply_values_step(&source, args, env)?,
        Some(MeteredCall::Typed(id)) => typed_call(id, args, env)?,
        Some(MeteredCall::Inner(id)) => match source_of(id, env)? {
            TypedSource::Closure(source) => apply_values_step(&source, args, env)?,
            TypedSource::Construct(name, fields) => {
                construct_steps(fields)?;
                TcoStep::Done(Ok(record(&name, args.into_vec())))
            }
            TypedSource::Field(index) => {
                charge_kernel_fuel_n(FIELD_STEPS)?;
                TcoStep::Done(field(&args, index).cloned().ok_or_else(no_field))
            }
            TypedSource::Unpriced => return Err(unpriced(id, env)),
        },
    };
    Ok(Ok(step))
}

/// The steps of `(record-ref self 'field)`, the body that a getter has when its
/// record is not compiled.
const FIELD_STEPS: u64 = 4;

/// The steps of `(record-new 'name field...)`, and its size price.
fn construct_steps(fields: usize) -> Result<(), LispError> {
    charge_kernel_fuel_n(3 + 2 * fields as u64)
}

fn record(name: &str, fields: Vec<LispVal>) -> LispVal {
    LispVal::Struct(Shared::new(crate::StructObj::new(name, fields)))
}

fn field(args: &[LispVal], index: usize) -> Option<&LispVal> {
    match args.first() {
        Some(LispVal::Struct(obj)) => obj.fields.get(index),
        _ => None,
    }
}

fn no_field() -> LispError {
    crate::type_error("record field access: not a record of the declared type".to_string())
}

fn name_of(id: usize, env: &Shared<Environment>) -> String {
    env.jit_name_of(id).unwrap_or_default()
}

fn unpriced(id: usize, env: &Shared<Environment>) -> LispError {
    LispError::Generic(format!(
        "{}: a typed function that sets a record field has no fuel price, so it cannot be called under a fuel budget",
        name_of(id, env)
    ))
}

/// The source of `id`, or the error that a call of it gives without a budget.
fn source_of(id: usize, env: &Shared<Environment>) -> Result<TypedSource, LispError> {
    env.jit_callable(id).map_err(LispError::Generic)?;
    env.typed_source(id).ok_or_else(|| {
        LispError::Generic(format!(
            "{}: this typed function has no Lisp source to run under a fuel budget",
            name_of(id, env)
        ))
    })
}

/// A call of the typed function `id` from dynamic code.
fn typed_call(id: usize, args: SlotVec, env: &Shared<Environment>) -> Result<TcoStep, LispError> {
    let (types, ret) = env.jit_signature_by_id(id).ok_or_else(|| {
        LispError::Generic(format!(
            "typed function {} is not defined",
            name_of(id, env)
        ))
    })?;
    if args.len() != types.len() {
        return Err(arity_error(
            &name_of(id, env),
            types.len(),
            false,
            args.len(),
        ));
    }
    let source = match source_of(id, env)? {
        TypedSource::Closure(source) => source,
        TypedSource::Construct(name, fields) => {
            construct_steps(fields)?;
            let fields = args
                .iter()
                .zip(&types)
                .map(|(arg, ty)| fresh(arg, ty, env))
                .collect::<Result<_, _>>()?;
            return Ok(TcoStep::Done(Ok(record(&name, fields))));
        }
        TypedSource::Field(index) => {
            charge_kernel_fuel_n(FIELD_STEPS)?;
            // Only the field that is read is converted, not the record.
            let of_type = matches!(
                (&args[0], &types[0]),
                (LispVal::Struct(obj), Ty::Struct(def)) if *obj.type_name == *def.name
            );
            return match field(&args, index) {
                Some(value) if of_type => Ok(TcoStep::Done(fresh(value, &ret, env))),
                // The membrane's own error.
                _ => Err(lispval_to_typed(&args[0], &types[0])
                    .err()
                    .map_or_else(no_field, LispError::Generic)),
            };
        }
        TypedSource::Unpriced => return Err(unpriced(id, env)),
    };

    let mut passed = SlotVec::with_capacity(args.len());
    // Arrays and records of which the source gets a copy.
    let mut copied: Vec<(usize, LispVal)> = Vec::new();
    // Every record that was converted, wherever it was in the arguments.
    let mut records = Records::default();
    for (i, (arg, ty)) in args.iter().zip(&types).enumerate() {
        // One array passed twice is one array inside too.
        let twin = copied.iter().find(|(j, _)| {
            types[*j] == *ty
                && matches!((&args[*j], arg), (LispVal::Array(a), LispVal::Array(b)) if Shared::ptr_eq(a, b))
        });
        if let Some((_, value)) = twin {
            passed.push(value.clone());
            continue;
        }
        let value = argument(arg, ty, env, &mut records)?;
        if let (LispVal::Array(new), LispVal::Array(old)) = (&value, arg)
            && !Shared::ptr_eq(new, old)
        {
            copied.push((i, value.clone()));
        }
        passed.push(value);
    }
    if copied.is_empty() && records.is_empty() && !holds_text(&ret) {
        return apply_values_step(&source, passed, env);
    }
    // What the body stored stands even if it then failed or ran out of fuel.
    let outcome = apply(&source, &passed, env);
    let may_write = env.jit_may_mutate(id);
    for (i, copy) in &copied {
        if let (LispVal::Array(new), LispVal::Array(old)) = (copy, &args[*i]) {
            // The body may store through any parameter that got this array.
            let written = args.iter().enumerate().any(|(j, arg)| {
                may_write.get(j).copied().unwrap_or(true)
                    && matches!(arg, LispVal::Array(a) if Shared::ptr_eq(a, old))
            });
            if written {
                let elem = match &types[*i] {
                    Ty::Array(elem) => elem,
                    _ => &Ty::Any,
                };
                let items = new
                    .borrow()
                    .iter()
                    .map(|item| records.outside(item, elem))
                    .collect();
                *old.borrow_mut() = items;
            }
            if matches!(&outcome, Ok(LispVal::Array(r)) if Shared::ptr_eq(r, new)) {
                return Ok(TcoStep::Done(Ok(args[*i].clone())));
            }
        }
    }
    let result = outcome?;
    let returns_argument = matches!(
        &result,
        LispVal::Array(r) if args.iter().any(|a| matches!(a, LispVal::Array(a) if Shared::ptr_eq(a, r)))
    );
    if returns_argument {
        return Ok(TcoStep::Done(Ok(result)));
    }
    if holds_text(&ret) && !records.converted(&result) {
        prices::charge_tree(&result)?;
    }
    Ok(TcoStep::Done(Ok(records.outside(&result, &ret))))
}

/// The records of one call that have another form inside the typed body than
/// outside it, because a field is text or an array: by the address of the
/// inside record, that record and the one that dynamic code sees (#816).
#[derive(Default)]
struct Records(HashMap<usize, (LispVal, LispVal)>);

impl Records {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn key(record: &Shared<StructObj>) -> usize {
        Shared::as_ptr(record) as usize
    }

    /// The caller's record `own` is `copy` inside.
    fn note(&mut self, copy: &LispVal, own: LispVal) {
        if let LispVal::Struct(record) = copy {
            self.0.insert(Self::key(record), (copy.clone(), own));
        }
    }

    /// Whether `value` is itself a converted record of the caller.
    fn converted(&self, value: &LispVal) -> bool {
        matches!(value, LispVal::Struct(r) if self.0.contains_key(&Self::key(r)))
    }

    /// Whether a value of `ty` can differ inside and outside.
    fn converts(&self, ty: &Ty) -> bool {
        holds_text(ty) || (!self.is_empty() && holds_record(ty))
    }

    /// `value`, of type `ty` and made or received by the typed body, as
    /// dynamic code sees it. A record of the caller is the caller's own object
    /// unless the body changed it; another record is converted once, so it
    /// stays one object.
    fn outside(&mut self, value: &LispVal, ty: &Ty) -> LispVal {
        match (value, ty) {
            (LispVal::Array(items), Ty::Array(elem)) if **elem == Ty::Char => {
                let bytes: Vec<u8> = items
                    .borrow()
                    .iter()
                    .map(|c| match c {
                        LispVal::Char(b) => *b,
                        LispVal::Number(n) => *n as u8,
                        _ => 0,
                    })
                    .collect();
                LispVal::string(String::from_utf8_lossy(&bytes).into_owned())
            }
            (LispVal::Array(items), Ty::Array(elem)) if self.converts(elem) => {
                let items = items.borrow().clone();
                LispVal::Array(Shared::new(SharedCell::new(
                    items.iter().map(|v| self.outside(v, elem)).collect(),
                )))
            }
            (LispVal::Struct(obj), Ty::Struct(def)) => {
                let key = Self::key(obj);
                if let Some((_, own)) = self.0.get(&key)
                    && unchanged(value, own, ty)
                {
                    return own.clone();
                }
                if !self.0.contains_key(&key) && !def.fields.iter().any(|(_, t)| self.converts(t)) {
                    return value.clone();
                }
                let fields = obj
                    .fields
                    .iter()
                    .zip(&def.fields)
                    .map(|(v, (_, t))| self.outside(v, t))
                    .collect();
                let out = record(&def.name, fields);
                self.0.insert(key, (value.clone(), out.clone()));
                out
            }
            (LispVal::Cons(cell), Ty::Pair(a, b)) if self.converts(ty) => {
                LispVal::cons(self.outside(&cell.car, a), self.outside(&cell.cdr, b))
            }
            _ => value.clone(),
        }
    }
}

/// Whether the inside form `copy` still has the content of `own`, the caller's
/// value that it was converted from.
fn unchanged(copy: &LispVal, own: &LispVal, ty: &Ty) -> bool {
    match (copy, own, ty) {
        (LispVal::Array(c), LispVal::String(s), Ty::Array(_)) => {
            let c = c.borrow();
            c.len() == s.len()
                && c.iter()
                    .zip(s.bytes())
                    .all(|(c, b)| matches!(c, LispVal::Char(c) if *c == b))
        }
        (LispVal::Array(c), LispVal::Array(o), Ty::Array(elem)) => {
            Shared::ptr_eq(c, o) || {
                let (c, o) = (c.borrow(), o.borrow());
                c.len() == o.len() && c.iter().zip(o.iter()).all(|(c, o)| unchanged(c, o, elem))
            }
        }
        (LispVal::Array(c), LispVal::TypedArray(_), Ty::Array(elem)) => {
            let (c, o) = (c.borrow(), elements(own));
            c.len() == o.len() && c.iter().zip(&o).all(|(c, o)| unchanged(c, o, elem))
        }
        (LispVal::Struct(c), LispVal::Struct(o), Ty::Struct(def)) => {
            Shared::ptr_eq(c, o)
                || c.fields
                    .iter()
                    .zip(&o.fields)
                    .zip(&def.fields)
                    .all(|((c, o), (_, t))| unchanged(c, o, t))
        }
        // The conversions of a strict typed parameter.
        (LispVal::Float(c), LispVal::Number(n), Ty::Float64) => *c == *n as f64,
        (LispVal::Char(c), LispVal::Number(n), Ty::Char) => i64::from(*c) == *n,
        (_, _, Ty::Bool) => matches!(copy, LispVal::Nil) == matches!(own, LispVal::Nil),
        _ => crate::lisp_eq(copy, own),
    }
}

/// Whether values of `ty` contain a record.
fn holds_record(ty: &Ty) -> bool {
    crate::jit::mentions_struct(ty)
}

/// Whether values of `ty` contain an `(array char)`, which is a string outside
/// typed code and an array of characters inside.
fn holds_text(ty: &Ty) -> bool {
    match ty {
        Ty::Array(elem) => matches!(**elem, Ty::Char) || holds_text(elem),
        Ty::Struct(def) => def.fields.iter().any(|(_, t)| holds_text(t)),
        Ty::Pair(a, b) => holds_text(a) || holds_text(b),
        _ => false,
    }
}

/// Whether a value of `ty` is one word, so that converting it costs nothing.
fn is_word(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Bool | Ty::Char | Ty::Sized(_) | Ty::Boxed
    )
}

/// `arg` as the typed body sees it: a word, a numeric typed array itself, or a
/// converted copy of anything else, which costs its size.
fn argument(
    arg: &LispVal,
    ty: &Ty,
    env: &Shared<Environment>,
    records: &mut Records,
) -> Result<LispVal, LispError> {
    if !is_word(ty) && !matches!(arg, LispVal::TypedArray(_)) {
        prices::charge_tree(arg)?;
    }
    Ok(
        match lispval_to_typed(arg, ty).map_err(crate::type_error)? {
            Value::TypedArray(_) => arg.clone(),
            value => inside(value, ty, env, records),
        },
    )
}

/// A fresh copy of `value`, which has the type `ty`, as dynamic code sees it.
fn fresh(value: &LispVal, ty: &Ty, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    if !is_word(ty) {
        prices::charge_tree(value)?;
    }
    let typed = lispval_to_typed(value, ty).map_err(crate::type_error)?;
    Ok(match typed {
        // The membrane copies a typed array out as a general one.
        Value::TypedArray(_) => LispVal::Array(Shared::new(SharedCell::new(elements(value)))),
        typed => typed_to_lispval(typed, ty, env),
    })
}

/// The elements of a typed array.
fn elements(value: &LispVal) -> Vec<LispVal> {
    match value {
        LispVal::TypedArray(ta) => (0..ta.len()).filter_map(|i| ta.get(i)).collect(),
        _ => Vec::new(),
    }
}

/// A converted value as typed code sees it: [`typed_to_lispval`], except that
/// text stays an array of characters, and a typed array is copied.
fn inside(value: Value, ty: &Ty, env: &Shared<Environment>, records: &mut Records) -> LispVal {
    match (value, ty) {
        (Value::TypedArray(items), _) => LispVal::Array(Shared::new(SharedCell::new(elements(
            &LispVal::TypedArray(items),
        )))),
        (Value::Array(items), Ty::Array(elem)) => LispVal::Array(Shared::new(SharedCell::new(
            items
                .into_iter()
                .map(|v| inside(v, elem, env, records))
                .collect(),
        ))),
        (Value::Struct { fields, origin }, Ty::Struct(def)) => {
            let copy = record(
                &def.name,
                fields
                    .into_iter()
                    .zip(&def.fields)
                    .map(|(v, (_, t))| inside(v, t, env, records))
                    .collect(),
            );
            // A record that the conversion leaves as it was is the caller's
            // own object, as in compiled code (#816).
            match origin {
                Some(own) if own == copy => own,
                Some(own) => {
                    records.note(&copy, own);
                    copy
                }
                None => copy,
            }
        }
        (value, _) => typed_to_lispval(value, ty, env),
    }
}

/// Record the metered edition of the typed function `id`: a closure over
/// `params` and `body` in `env`.
///
/// No fuel is charged, so it cannot stop halfway, after the function was
/// installed. The work is in proportion to the size of the form, which the
/// definition pays for.
pub(super) fn record_typed(
    id: usize,
    params: &LispVal,
    body: &[LispVal],
    env: &Shared<Environment>,
) -> Result<(), LispError> {
    let _paid = super::core::PaidWork::enter(|| true);
    let mut walk = Rewrite {
        arrays: env.jit_new_arrays(id).into_iter().collect(),
        env,
    };
    let forms: Vec<LispVal> = body.iter().map(|f| walk.form(f)).collect();
    let body = match forms.as_slice() {
        [one] => one.clone(),
        _ => LispVal::cons(symbol("PROGN", env), vec_to_list(forms)),
    };
    let source = make_lambda(params, &body, env)?;
    env.set_typed_source(id, TypedSource::Closure(source));
    Ok(())
}

/// Record the metered editions of the functions that `defstruct-typed`
/// generated.
pub(super) fn record_struct(names: &[String], env: &Shared<Environment>) {
    for name in names {
        let Some(id) = env.jit_id(name) else { continue };
        let Some((params, ret)) = env.jit_signature_by_id(id) else {
            continue;
        };
        let source = match (params.as_slice(), &ret) {
            (_, Ty::Struct(def)) if *name == format!("MAKE-{}", def.name) => {
                TypedSource::Construct(def.name.clone(), def.fields.len())
            }
            ([Ty::Struct(def)], _) => match def
                .fields
                .iter()
                .position(|(field, _)| *name == format!("{}-{field}", def.name))
            {
                Some(index) => TypedSource::Field(index),
                None => TypedSource::Unpriced,
            },
            _ => TypedSource::Unpriced,
        };
        env.set_typed_source(id, source);
    }
}

fn symbol(name: &str, env: &Shared<Environment>) -> LispVal {
    LispVal::Symbol(env.intern_symbol(name))
}

/// Turns a typed body into Lisp that does the same.
struct Rewrite<'a> {
    /// The address of each form that the compiler noted, with its element type:
    /// `(make-array n)`, an array reduction, or an operator compiled in place.
    arrays: HashMap<usize, Ty>,
    env: &'a Shared<Environment>,
}

impl Rewrite<'_> {
    fn form(&mut self, form: &LispVal) -> LispVal {
        let LispVal::Cons(cell) = form else {
            return match form {
                LispVal::Symbol(s) if s.borrow().name == "TRUE" => symbol("T", self.env),
                LispVal::Symbol(s) if s.borrow().name == "FALSE" => LispVal::Nil,
                _ => form.clone(),
            };
        };
        let LispVal::Symbol(head) = &cell.car else {
            return form.clone();
        };
        let written = head.borrow().name.clone();
        let name = written.strip_prefix("$HYG-").unwrap_or(&written);
        let rest = &cell.cdr;
        let head = cell.car.clone();
        match name {
            "QUOTE" => form.clone(),
            "MAKE-ARRAY" | "ARRAY" | "ARRAY-SUM" | "ARRAY-DOT" => {
                let at = Shared::as_ptr(cell) as usize;
                let fixed = self.env.fixed_operator(name).unwrap_or(head);
                let operator = match self.arrays.get(&at) {
                    Some(elem) if name.starts_with("ARRAY-") => reduction(elem, fixed),
                    Some(elem) => array_maker(elem, fixed),
                    None => fixed,
                };
                LispVal::cons(operator, self.forms(rest))
            }
            "CODE-CHAR" => {
                let fixed = self.env.fixed_operator(name).unwrap_or(head);
                LispVal::cons(byte_char(fixed), self.forms(rest))
            }
            // Bindings are `(name value)`, or `(name type value)` in
            // LET-TYPED, which binds in sequence.
            "LET" | "LET*" | "LET-TYPED" => {
                let head = if name == "LET-TYPED" {
                    symbol("LET*", self.env)
                } else {
                    head
                };
                self.with_first(head, rest, |walk, bindings| {
                    map_list(bindings, |b| match b {
                        LispVal::Cons(_) => {
                            let mut parts = list_to_vec(b).unwrap_or_default();
                            if name == "LET-TYPED" && parts.len() == 3 {
                                parts.remove(1);
                            }
                            for part in parts.iter_mut().skip(1) {
                                *part = walk.form(part);
                            }
                            vec_to_list(parts)
                        }
                        _ => b.clone(),
                    })
                })
            }
            // `(var form...)`
            "FOR" => self.with_first(head, rest, |walk, spec| match spec {
                LispVal::Cons(c) => LispVal::cons(c.car.clone(), walk.forms(&c.cdr)),
                _ => spec.clone(),
            }),
            "COND" => LispVal::cons(head, map_list(rest, |clause| self.forms(clause))),
            // Macros of the library, expanded here so that a macro of the
            // program with the same name does not take their place.
            "WHEN" | "UNLESS" | "CASE" | "DOTIMES" => {
                let library = matches!(self.env.fixed_operator(name), Some(LispVal::Macro(_)));
                match self.expansion(name, rest).filter(|_| library) {
                    // The PROGN costs what running the macro call costs.
                    Some(expansion) => {
                        let body = LispVal::cons(self.form(&expansion), LispVal::Nil);
                        LispVal::cons(symbol("PROGN", self.env), body)
                    }
                    None => LispVal::cons(head, self.forms(rest)),
                }
            }
            _ => {
                let noted = self.arrays.contains_key(&(Shared::as_ptr(cell) as usize));
                let operator = self.operator(name, head, name != written, noted);
                LispVal::cons(operator, self.forms(rest))
            }
        }
    }

    /// What the library's macro `name` makes of these operands, in typed code,
    /// which has no closures. The library's own expanders are not run: they
    /// call functions that a program can redefine, and expand its macros.
    fn expansion(&self, name: &str, operands: &LispVal) -> Option<LispVal> {
        let sym = |name| symbol(name, self.env);
        let list = |parts: Vec<LispVal>| vec_to_list(parts);
        let LispVal::Cons(cell) = operands else {
            return None;
        };
        let (first, rest) = (cell.car.clone(), cell.cdr.clone());
        let progn = || LispVal::cons(sym("PROGN"), rest.clone());
        Some(match name {
            "WHEN" => list(vec![sym("IF"), first, progn(), LispVal::Nil]),
            "UNLESS" => list(vec![sym("IF"), first, LispVal::Nil, progn()]),
            "CASE" => {
                let key = LispVal::Symbol(self.env.gensym());
                let clauses = map_list(&rest, |clause| {
                    let LispVal::Cons(clause) = clause else {
                        return clause.clone();
                    };
                    let test = match &clause.car {
                        LispVal::Symbol(s)
                            if matches!(s.borrow().name.as_str(), "T" | "OTHERWISE") =>
                        {
                            sym("T")
                        }
                        datum => {
                            let test = match datum {
                                LispVal::Cons(_) => "$HYG-MEMBER",
                                _ => "$HYG-EQUAL",
                            };
                            let datum = list(vec![sym("QUOTE"), datum.clone()]);
                            list(vec![sym(test), key.clone(), datum])
                        }
                    };
                    LispVal::cons(test, clause.cdr.clone())
                });
                let bindings = list(vec![list(vec![key.clone(), first])]);
                list(vec![
                    sym("LET"),
                    bindings,
                    LispVal::cons(sym("COND"), clauses),
                ])
            }
            "DOTIMES" => {
                let spec = list_to_vec(&first).ok()?;
                let [var, count, result @ ..] = spec.as_slice() else {
                    return None;
                };
                let n = LispVal::Symbol(self.env.gensym());
                let one = LispVal::Number(1);
                let last = list(vec![sym("$HYG--"), n.clone(), one]);
                let range = list(vec![var.clone(), LispVal::Number(0), last]);
                let result = match result {
                    [result, ..] => {
                        let bindings = list(vec![list(vec![var.clone(), n.clone()])]);
                        list(vec![sym("LET"), bindings, result.clone()])
                    }
                    [] => LispVal::Nil,
                };
                let bindings = list(vec![list(vec![n, count.clone()])]);
                let body = LispVal::cons(sym("FOR"), LispVal::cons(range, rest));
                list(vec![sym("LET"), bindings, body, result])
            }
            _ => return None,
        })
    }

    /// What typed code calls by the name `name`, written `head`: `hygienic` when
    /// a library macro wrote it, `in_place` when the compiler noted the call.
    fn operator(&self, name: &str, head: LispVal, hygienic: bool, in_place: bool) -> LispVal {
        if matches!(&head, LispVal::Symbol(s) if s.borrow().special_form.is_some()) {
            return head;
        }
        let callee = self
            .env
            .jit_id(name)
            .filter(|_| !hygienic && !in_place && crate::jit::SOMETIMES_FIXED.contains(&name));
        if callee.is_none()
            && let Some(fixed) = self.env.fixed_operator(name)
        {
            return fixed;
        }
        // A name out of a library macro is the library's, never a typed
        // function of the program.
        if hygienic {
            return head;
        }
        if let Some(id) = self.env.jit_id(name) {
            return self.env.inner_call(id);
        }
        match (self.env.typed_host_fn(name), self.env.get(name)) {
            (Some(host), Some(face)) if *host.ret() == Ty::Bool => host_test(face),
            _ => head,
        }
    }

    fn forms(&mut self, list: &LispVal) -> LispVal {
        map_list(list, |f| self.form(f))
    }

    /// `(head first form...)` with its own treatment of `first`.
    fn with_first(
        &mut self,
        head: LispVal,
        rest: &LispVal,
        first: impl FnOnce(&mut Self, &LispVal) -> LispVal,
    ) -> LispVal {
        let LispVal::Cons(c) = rest else {
            return LispVal::cons(head, rest.clone());
        };
        let first = first(self, &c.car);
        LispVal::cons(head, LispVal::cons(first, self.forms(&c.cdr)))
    }
}

fn map_list(list: &LispVal, f: impl FnMut(&LispVal) -> LispVal) -> LispVal {
    vec_to_list(
        list_to_vec(list)
            .unwrap_or_default()
            .iter()
            .map(f)
            .collect(),
    )
}

/// A host function that returns a truth value, as typed code calls it. Its
/// Lisp face returns 1 or 0, which are both true.
fn host_test(face: LispVal) -> LispVal {
    LispVal::Native(Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| {
            Ok(match apply(&face, args, env)? {
                LispVal::Number(0) => LispVal::Nil,
                _ => LispVal::Symbol(env.intern_symbol("T")),
            })
        },
    )))
}

/// The zero of the scalar type `ty`.
fn zero_of(ty: &Ty) -> Option<LispVal> {
    Some(match ty {
        Ty::Int64 => LispVal::Number(0),
        Ty::Float64 => LispVal::Float(0.0),
        Ty::Float32 => LispVal::Float32(0.0),
        Ty::Char => LispVal::Char(0),
        Ty::Sized(t) => LispVal::sized(*t, 0),
        _ => return None,
    })
}

/// `operator`, with its result passed through `change`. It costs what
/// `operator` costs.
fn adapted(
    operator: LispVal,
    change: impl Fn(LispVal) -> Result<LispVal, LispError> + 'static,
) -> LispVal {
    LispVal::Native(Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| change(apply(&operator, args, env)?),
    )))
}

/// `make-array` for typed code: the elements start as the zero of `elem`
/// instead of NIL.
fn array_maker(elem: &Ty, make: LispVal) -> LispVal {
    let Some(zero) = zero_of(elem) else {
        return make;
    };
    adapted(make, move |array| {
        if let LispVal::Array(items) = &array {
            items.borrow_mut().fill(zero.clone());
        }
        Ok(array)
    })
}

/// `array-sum` or `array-dot` for typed code: without elements the result is the
/// zero of `elem`, where the function gives the integer 0.
fn reduction(elem: &Ty, reduce: LispVal) -> LispVal {
    let Some(zero) = zero_of(elem) else {
        return reduce;
    };
    adapted(reduce, move |sum| {
        Ok(match sum {
            LispVal::Number(0) => zero.clone(),
            sum => sum,
        })
    })
}

/// `code-char` for typed code: a byte character, where the function gives a
/// string.
fn byte_char(code_char: LispVal) -> LispVal {
    LispVal::Native(Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| match args {
            [LispVal::Number(n)] => {
                apply(&code_char, &[LispVal::Number((*n).min(255))], env)?;
                let byte = u8::try_from(*n)
                    .map_err(|_| crate::range_error(crate::jit::char_range_error(*n)))?;
                Ok(LispVal::Char(byte))
            }
            _ => apply(&code_char, args, env),
        },
    )))
}
