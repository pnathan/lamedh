//! Typed functions under a fuel budget (`docs/fuel.md` F1, F10).
//!
//! Compiled code does not count steps. While a budget is armed, a call of a
//! typed function therefore runs the Lisp source it was compiled from, so it
//! costs what its source costs whether or not this host compiled it.
//!
//! The source runs with typed semantics: arguments are converted as the typed
//! membrane converts them, a `(make-array n)` starts with the zero of its
//! element type, and calls between typed functions go straight to the callee.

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
    LispError::Generic("record field access: not a record of the declared type".to_string())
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
    // Arrays of which the source gets a converted copy.
    let mut copied: Vec<(usize, LispVal)> = Vec::new();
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
        let value = argument(arg, ty, env)?;
        if let (LispVal::Array(new), LispVal::Array(old)) = (&value, arg)
            && !Shared::ptr_eq(new, old)
        {
            copied.push((i, value.clone()));
        }
        passed.push(value);
    }
    if copied.is_empty() && !holds_text(&ret) {
        return apply_values_step(&source, passed, env);
    }
    let result = apply(&source, &passed, env)?;
    let may_write = env.jit_may_mutate(id);
    for (i, copy) in &copied {
        if let (LispVal::Array(new), LispVal::Array(old)) = (copy, &args[*i]) {
            if may_write.get(*i).copied().unwrap_or(true) {
                let items = new.borrow().clone();
                *old.borrow_mut() = items;
            }
            if matches!(&result, LispVal::Array(r) if Shared::ptr_eq(r, new)) {
                return Ok(TcoStep::Done(Ok(args[*i].clone())));
            }
        }
    }
    let returns_argument = matches!(
        &result,
        LispVal::Array(r) if args.iter().any(|a| matches!(a, LispVal::Array(a) if Shared::ptr_eq(a, r)))
    );
    if returns_argument || !holds_text(&ret) {
        return Ok(TcoStep::Done(Ok(result)));
    }
    Ok(TcoStep::Done(fresh(&result, &ret, env)))
}

/// Whether values of `ty` contain an `(array char)`, which is a string outside
/// typed code and an array of characters inside.
fn holds_text(ty: &Ty) -> bool {
    match ty {
        Ty::Array(elem) => matches!(**elem, Ty::Char) || holds_text(elem),
        Ty::Struct(def) => def.fields.iter().any(|(_, t)| holds_text(t)),
        _ => false,
    }
}

/// Whether a value of `ty` is one word, so that converting it costs nothing.
fn is_word(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Bool | Ty::Char | Ty::Boxed
    )
}

/// `arg` as the typed body sees it: the object itself when it already has the
/// type `ty`, otherwise a converted copy. Anything but a word or a numeric
/// typed array costs its size.
fn argument(arg: &LispVal, ty: &Ty, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    if !is_word(ty) && !matches!(arg, LispVal::TypedArray(_)) {
        prices::charge_tree(arg)?;
    }
    if !holds_text(ty) && lispval_to_typed_exact(arg, ty).is_some() {
        return Ok(arg.clone());
    }
    let value = lispval_to_typed(arg, ty).map_err(LispError::Generic)?;
    Ok(inside(value, ty, env))
}

/// A fresh copy of `value`, which has the type `ty`, as dynamic code sees it.
fn fresh(value: &LispVal, ty: &Ty, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    if !is_word(ty) {
        prices::charge_tree(value)?;
    }
    let typed = lispval_to_typed(value, ty).map_err(LispError::Generic)?;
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
/// text stays an array of characters.
fn inside(value: Value, ty: &Ty, env: &Shared<Environment>) -> LispVal {
    match (value, ty) {
        (Value::Array(items), Ty::Array(elem)) => LispVal::Array(Shared::new(SharedCell::new(
            items.into_iter().map(|v| inside(v, elem, env)).collect(),
        ))),
        (Value::Struct(fields), Ty::Struct(def)) => record(
            &def.name,
            fields
                .into_iter()
                .zip(&def.fields)
                .map(|(v, (_, t))| inside(v, t, env))
                .collect(),
        ),
        (value, _) => typed_to_lispval(value, ty, env),
    }
}

/// Record the metered edition of the typed function `id`: a closure over
/// `params` and `body` in `env`.
pub(super) fn record_typed(
    id: usize,
    params: &LispVal,
    body: &[LispVal],
    env: &Shared<Environment>,
) -> Result<(), LispError> {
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
    /// The address of each `(make-array n)` form, with its element type.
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
            "MAKE-ARRAY" | "ARRAY" => {
                let at = Shared::as_ptr(cell) as usize;
                let maker = self.arrays.get(&at).map_or(head, array_maker);
                LispVal::cons(maker, self.forms(rest))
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
            "DOTIMES" | "FOR" => self.with_first(head, rest, |walk, spec| match spec {
                LispVal::Cons(c) => LispVal::cons(c.car.clone(), walk.forms(&c.cdr)),
                _ => spec.clone(),
            }),
            "COND" => LispVal::cons(head, map_list(rest, |clause| self.forms(clause))),
            "CASE" => match rest {
                LispVal::Cons(c) => {
                    let key = self.form(&c.car);
                    let clauses = map_list(&c.cdr, |clause| match clause {
                        LispVal::Cons(c) => LispVal::cons(c.car.clone(), self.forms(&c.cdr)),
                        _ => clause.clone(),
                    });
                    LispVal::cons(head, LispVal::cons(key, clauses))
                }
                _ => form.clone(),
            },
            _ => {
                // A name that is a special form is never a typed callee.
                let callee = if matches!(&head, LispVal::Symbol(s) if s.borrow().special_form.is_some())
                {
                    None
                } else {
                    self.env.jit_id(name)
                };
                let head = match callee {
                    Some(id) => self.env.inner_call(id),
                    None => match (self.env.typed_host_fn(name), self.env.get(name)) {
                        (Some(host), Some(face)) if *host.ret() == Ty::Bool => host_test(face),
                        _ => head,
                    },
                };
                LispVal::cons(head, self.forms(rest))
            }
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

/// `make-array` for typed code: the elements start as the zero of `elem`
/// instead of NIL. It costs what `make-array` costs.
fn array_maker(elem: &Ty) -> LispVal {
    let zero = match elem {
        Ty::Int64 => LispVal::Number(0),
        Ty::Float64 => LispVal::Float(0.0),
        Ty::Float32 => LispVal::Float32(0.0),
        Ty::Char => LispVal::Char(0),
        _ => return LispVal::Builtin(BuiltinFunc::MakeArray),
    };
    LispVal::Native(Shared::new(Box::new(
        move |args: &[LispVal], env: &Shared<Environment>| {
            let array = apply(&LispVal::Builtin(BuiltinFunc::MakeArray), args, env)?;
            if let LispVal::Array(items) = &array {
                items.borrow_mut().fill(zero.clone());
            }
            Ok(array)
        },
    )))
}
