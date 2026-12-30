use super::*;
// Introspection operations: describe, see-source, disassemble.
#[inline(never)]
pub(super) fn apply_introspection(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match op {
        BuiltinFunc::Describe => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "describe requires exactly one argument".to_string(),
                ));
            }
            crate::host_stdout::write(format_args!("{}", describe_text(&args[0], env)))?;
            crate::host_stdout::flush()?;
            Ok(LispVal::Symbol(env.intern_symbol("T")))
        }
        BuiltinFunc::SeeSource => {
            if args.is_empty() || args.len() > 2 {
                return Err(crate::argument_count_error(
                    "see-source takes one or two arguments".to_string(),
                ));
            }
            let form = see_source_form(&args[0], env)?;
            let as_tree = args.len() == 2 && args[1] != LispVal::Nil;
            if as_tree {
                let mut s = String::new();
                render_form_tree(&form, 0, &mut s, usize::MAX);
                crate::host_stdout::write(format_args!("{s}"))?;
                crate::host_stdout::flush()?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            } else {
                Ok(form)
            }
        }
        BuiltinFunc::SeeType => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "see-type requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "see-type requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            Ok(see_type_form(&name, env))
        }
        BuiltinFunc::ExplainCompile => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "explain-compile requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "explain-compile requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            Ok(explain_compile_form(&name, env))
        }
        BuiltinFunc::Signature => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "signature requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "signature requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            Ok(signature_form(&name, env))
        }
        BuiltinFunc::CompiledP => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "compiled-p requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "compiled-p requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            Ok(compiled_p_form(&name, env))
        }
        BuiltinFunc::WhyNotTyped => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "why-not-typed requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "why-not-typed requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            Ok(why_not_typed_form(&name, env))
        }
        BuiltinFunc::ReadString => {
            // (read-string "text") — parse TEXT and return the list of forms it
            // contains. Pure (no I/O): the inverse of PRINC-TO-STRING for code.
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "read-string requires exactly one argument".to_string(),
                ));
            }
            let text = match &args[0] {
                LispVal::String(s) => s.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "read-string requires a string, got {}",
                        err_val(other)
                    )));
                }
            };
            let forms = crate::reader::read_all(&text, env)
                .map_err(|e| LispError::Generic(format!("read-string: {e}")))?;
            Ok(vec_to_list(forms))
        }
        BuiltinFunc::DeclareType => {
            // (declare-type! 'name '(forall (r) (-> (...) ...))) — register a
            // declared scheme (experimental rows) for NAME. The declaration is
            // an axiom the checker will trust at call sites; the caller is
            // responsible for keeping the implementation in lockstep.
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "declare-type! requires a symbol and a type form".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "declare-type! requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            match env.jit_declare_scheme(&name, &args[1]) {
                Ok(rendered) => {
                    let form =
                        crate::reader::read(&rendered, env).unwrap_or(LispVal::string(rendered));
                    Ok(form)
                }
                Err(e) => Err(LispError::Generic(format!("declare-type!: {e}"))),
            }
        }
        BuiltinFunc::Disassemble => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "disassemble requires exactly one argument".to_string(),
                ));
            }
            let name = match &args[0] {
                LispVal::Symbol(s) => s.borrow().name.clone(),
                other => {
                    return Err(crate::type_error(format!(
                        "disassemble requires a symbol, got {}",
                        err_val(other)
                    )));
                }
            };
            match env.jit_disassemble(&name) {
                Some(text) => crate::host_stdout::write(format_args!("{text}"))?,
                None => {
                    crate::host_stdout::write(format_args!(
                        "{name} has no typed (JIT) edition — nothing to disassemble.\n  \
                         (define one with (defun-typed (name ret) ((arg ty)...) body...) to jot it.)\n"
                    ))?;
                }
            }
            crate::host_stdout::flush()?;
            Ok(LispVal::Symbol(env.intern_symbol("T")))
        }
        _ => Err(LispError::Generic(
            "Not an introspection operation".to_string(),
        )),
    }
}

/// Format a `&REST`-aware parameter list as `(p1 p2 &REST r)`.
pub(super) fn arity_string(params: &[String], rest: Option<&String>) -> String {
    let mut parts: Vec<String> = params.to_vec();
    if let Some(r) = rest {
        parts.push("&REST".to_string());
        parts.push(r.clone());
    }
    format!("({})", parts.join(" "))
}

/// Build the human-readable summary printed by `describe`.
///
/// A symbol is described by its current binding; a typed (jotted) function
/// takes precedence over its membrane `Native` binding as the more informative
/// view. Any other value is described directly.
pub(super) fn describe_text(arg: &LispVal, env: &Shared<Environment>) -> String {
    let mut out = String::new();
    if let LispVal::Symbol(s) = arg {
        let name = s.borrow().name.clone();
        // A typed function shadows the membrane Native binding as the richer view.
        if let Some((ptys, ret)) = env.jit_signature(&name) {
            let sig = ptys
                .iter()
                .map(crate::jit::ty_name)
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!("{name} is a typed (JIT) function.\n"));
            out.push_str(&format!(
                "  Signature: ({sig}) -> {}\n",
                crate::jit::ty_name(&ret)
            ));
            let compiled = matches!(env.jit_is_compiled(&name), Some(true));
            out.push_str(&format!(
                "  Compiled:  {}\n",
                if compiled { "yes" } else { "no (interpreted)" }
            ));
            push_docstring(&mut out, s);
            return out;
        }
        match env.get(&name) {
            None => out.push_str(&format!("{name} is unbound.\n")),
            Some(val) => {
                out.push_str(&format!("{name} is {}.\n", describe_kind(&val)));
                push_value_detail(&mut out, &val, env);
                push_docstring(&mut out, s);
            }
        }
    } else {
        out.push_str(&format!("This is {}.\n", describe_kind(arg)));
        push_value_detail(&mut out, arg, env);
    }
    out
}

/// A short noun phrase naming what kind of thing `val` is.
pub(super) fn describe_kind(val: &LispVal) -> &'static str {
    match val {
        LispVal::Builtin(_) => "a built-in function",
        LispVal::Lambda(_) => "a lambda (function)",
        LispVal::Fexpr(_) => "a fexpr (unevaluated-argument operative)",
        LispVal::Macro(_) => "a macro",
        LispVal::Vau(_) => "a vau operative",
        LispVal::Wrapped(_) => "an applicative made by WRAP (function)",
        LispVal::Unwrapped(_) => "an operative made by UNWRAP",
        LispVal::Code(_) => "compiled code",
        LispVal::Native(_) => "a host-native function",
        LispVal::Number(_) => "bound to an integer",
        LispVal::Float(_) => "bound to a float",
        LispVal::Float32(_) => "bound to a float32",
        LispVal::Sized(_) | LispVal::U64(_) => "bound to a sized integer",
        LispVal::Char(_) => "bound to a character",
        LispVal::String(_) => "bound to a string",
        LispVal::Symbol(_) => "bound to a symbol",
        LispVal::Cons(_) => "bound to a list",
        LispVal::Nil => "bound to NIL (the empty list / false)",
        LispVal::HashTable(_) => "bound to a hash table",
        LispVal::Array(_) => "bound to an array",
        LispVal::TypedArray(_) => "bound to a typed array",
        LispVal::Struct(_) => "bound to a typed struct",
        LispVal::Environment(_) => "bound to an environment",
        LispVal::Error(_) => "bound to an error/condition object",
        LispVal::Extension(_) => "bound to a host extension value",
        LispVal::Port(_) => "bound to a port",
        LispVal::NetHandle(_) => "bound to a network handle",
        LispVal::OsChild(_) => "bound to a child-process handle",
        #[cfg(feature = "concurrency")]
        LispVal::Channel(_) => "bound to a channel",
    }
}

/// The operands parameter of a vau as written: its symbol, or its tree.
fn operands_form(v: &crate::Vau, env: &Shared<Environment>) -> LispVal {
    match &v.operands_tree {
        Some(tree) => super::vau_tree::tree_form(tree, env),
        None => LispVal::Symbol(env.intern_symbol(&v.operands_param)),
    }
}

/// The operands parameter as text, for `describe`: a symbol's name as it is,
/// a tree as the printer writes it.
fn operands_text(v: &crate::Vau, env: &Shared<Environment>) -> String {
    match &v.operands_tree {
        Some(_) => crate::printer::print(&operands_form(v, env)),
        None => v.operands_param.clone(),
    }
}

/// Append type-specific detail lines (parameters, value, etc.) for `describe`.
pub(super) fn push_value_detail(out: &mut String, val: &LispVal, env: &Shared<Environment>) {
    match val {
        LispVal::Lambda(l) => out.push_str(&format!(
            "  Parameters: {}\n",
            arity_string(&l.params, l.rest_param.as_ref())
        )),
        LispVal::Fexpr(f) => {
            let argname = f.params.first().map(String::as_str).unwrap_or("?");
            out.push_str(&format!("  Unevaluated arg list bound to: {argname}\n"));
        }
        LispVal::Macro(m) => out.push_str(&format!(
            "  Parameters: {}\n",
            arity_string(&m.params, m.rest_param.as_ref())
        )),
        LispVal::Vau(v) => out.push_str(&format!(
            "  Operands: {}, Environment: {}\n",
            operands_text(v, env),
            v.env_param
        )),
        LispVal::Wrapped(op) => out.push_str(&format!(
            "  Of: {}, Environment view: {}\n",
            describe_kind(op),
            match &**op {
                LispVal::Vau(v) if v.receives_environment() => ":READ",
                _ => ":IGNORE",
            }
        )),
        LispVal::Unwrapped(func) => {
            out.push_str(&format!("  Of: {}\n", describe_kind(func)));
        }
        LispVal::Error(e) => out.push_str(&format!("  Message: {}\n", e.message)),
        LispVal::Array(a) => out.push_str(&format!("  Length: {}\n", a.borrow().len())),
        LispVal::TypedArray(a) => out.push_str(&format!(
            "  Element type: {}\n  Length: {}\n",
            a.elem,
            a.len()
        )),
        LispVal::Struct(s) => out.push_str(&format!(
            "  Type: {}\n  Fields: {}\n",
            s.type_name,
            s.fields.len()
        )),
        // Self-representing scalars/aggregates: show the value itself.
        LispVal::Number(_)
        | LispVal::Float(_)
        | LispVal::Float32(_)
        | LispVal::Sized(_)
        | LispVal::U64(_)
        | LispVal::Char(_)
        | LispVal::String(_)
        | LispVal::Symbol(_)
        | LispVal::Cons(_) => {
            out.push_str(&format!("  Value: {}\n", crate::printer::print(val)));
        }
        _ => {}
    }
}

/// Append a `Doc:` line if the symbol carries a `"docstring"` plist entry.
pub(super) fn push_docstring(out: &mut String, s: &Shared<SharedCell<crate::Symbol>>) {
    if let Some(LispVal::String(doc)) = s.borrow().plist.get("docstring") {
        out.push_str(&format!("  Doc: {doc}\n"));
    }
}

/// Reconstruct the source form for `see-source`. A symbol is resolved to its
/// binding first; the binding (or a directly-passed value) must be a
/// user-defined operative (lambda/fexpr/macro/vau).
pub(super) fn see_source_form(
    arg: &LispVal,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    // defun-typed / defun-typed-opt annotate the symbol's plist with the
    // original defining form; check that first before falling back to closure
    // reconstruction.
    if let LispVal::Symbol(s) = arg {
        if let Some(form) = s.borrow().plist.get("source-form").cloned() {
            return Ok(form);
        }
        let name = s.borrow().name.clone();
        let val = env
            .get(&name)
            .ok_or_else(|| LispError::Generic(format!("see-source: {name} is unbound")))?;
        return reconstruct_source(&val, env).ok_or_else(|| {
            LispError::Generic(
                "see-source: value has no inspectable source (built-in, host-native, typed, \
                 or not a function)"
                    .to_string(),
            )
        });
    }
    reconstruct_source(arg, env).ok_or_else(|| {
        LispError::Generic(
            "see-source: value has no inspectable source (built-in, host-native, typed, \
             or not a function)"
                .to_string(),
        )
    })
}

/// Build a `(p1 p2 &REST r)` parameter list as a `LispVal` of interned symbols.
pub(super) fn param_list_form(
    params: &[String],
    rest: Option<&String>,
    env: &Shared<Environment>,
) -> LispVal {
    let mut syms: Vec<LispVal> = params
        .iter()
        .map(|p| LispVal::Symbol(env.intern_symbol(p)))
        .collect();
    if let Some(r) = rest {
        syms.push(LispVal::Symbol(env.intern_symbol("&REST")));
        syms.push(LispVal::Symbol(env.intern_symbol(r)));
    }
    vec_to_list(syms)
}

/// Splice a closure body into its top-level forms. Multi-form bodies are stored
/// wrapped in `(PROGN ...)`; a single-form body is returned as one element.
pub(super) fn body_forms(body: &LispVal) -> Vec<LispVal> {
    if let LispVal::Cons(c) = body
        && let LispVal::Symbol(s) = &c.car
        && s.borrow().name == "PROGN"
        && let Ok(forms) = list_to_vec_ctx(&c.cdr, "PROGN body")
    {
        return forms;
    }
    vec![body.clone()]
}

/// Reconstruct an approximate defining form for an operative value. Returns
/// `None` for values with no Lisp-level source (builtins, natives, scalars).
pub(super) fn reconstruct_source(val: &LispVal, env: &Shared<Environment>) -> Option<LispVal> {
    let head = |tag: &str| LispVal::Symbol(env.intern_symbol(tag));
    match val {
        LispVal::Lambda(l) => {
            let mut items = vec![
                head("LAMBDA"),
                param_list_form(&l.params, l.rest_param.as_ref(), env),
            ];
            items.extend(body_forms(&l.body));
            Some(vec_to_list(items))
        }
        LispVal::Fexpr(f) => {
            let mut items = vec![head("FEXPR"), param_list_form(&f.params, None, env)];
            items.extend(body_forms(&f.body));
            Some(vec_to_list(items))
        }
        LispVal::Macro(m) => {
            let mut items = vec![
                head("MACRO"),
                param_list_form(&m.params, m.rest_param.as_ref(), env),
            ];
            items.extend(body_forms(&m.body));
            Some(vec_to_list(items))
        }
        LispVal::Vau(v) => {
            // `(VAU (OPS ENV) body...)`, where OPS is a symbol or a
            // parameter tree (#776).
            let params = vec_to_list(vec![
                operands_form(v, env),
                LispVal::Symbol(env.intern_symbol(&v.env_param)),
            ]);
            let mut items = vec![head("VAU"), params];
            items.extend(body_forms(&v.body));
            Some(vec_to_list(items))
        }
        _ => None,
    }
}

/// Render `form` as an indented tree of forms. Lists whose elements are all
/// atoms are kept on one line; lists containing sub-lists are expanded.
/// Rendering stops once `out` is longer than `limit` bytes.
pub(super) fn render_form_tree(form: &LispVal, depth: usize, out: &mut String, limit: usize) {
    if out.len() > limit {
        return;
    }
    let pad = "  ".repeat(depth);
    if let LispVal::Cons(_) = form {
        match list_to_vec_ctx(form, "form tree") {
            Ok(items) if items.iter().any(|i| matches!(i, LispVal::Cons(_))) => {
                out.push_str(&format!("{pad}(\n"));
                for it in &items {
                    render_form_tree(it, depth + 1, out, limit);
                }
                out.push_str(&format!("{pad})\n"));
            }
            // Flat list (all atoms) or improper list: print on one line.
            _ => out.push_str(&format!("{pad}{}\n", crate::printer::print(form))),
        }
    } else {
        out.push_str(&format!("{pad}{}\n", crate::printer::print(form)));
    }
}
