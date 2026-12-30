use super::*;
/// Mnemonic for an arithmetic [`BinOp`] at numeric kind `k` (`i*` vs `f*`).
pub(super) fn bin_mnemonic(k: NumKind, op: BinOp) -> &'static str {
    if matches!(k, NumKind::U64) {
        return match op {
            BinOp::Add => "uadd",
            BinOp::Sub => "usub",
            BinOp::Mul => "umul",
            BinOp::Div => "udiv",
            BinOp::Mod | BinOp::Rem => "urem",
            BinOp::BitAnd => "iand",
            BinOp::BitOr => "ior",
            BinOp::BitXor => "ixor",
            BinOp::Shl => "ishl",
            BinOp::AShr => "ushr",
        };
    }
    let p = matches!(k, NumKind::I);
    match (op, p) {
        (BinOp::Add, true) => "iadd",
        (BinOp::Add, false) => "fadd",
        (BinOp::Sub, true) => "isub",
        (BinOp::Sub, false) => "fsub",
        (BinOp::Mul, true) => "imul",
        (BinOp::Mul, false) => "fmul",
        (BinOp::Div, true) => "idiv",
        (BinOp::Div, false) => "fdiv",
        (BinOp::Mod, true) => "imod",
        (BinOp::Mod, false) => "fmod",
        (BinOp::Rem, true) => "irem",
        (BinOp::Rem, false) => "frem",
        // Bitwise/shift ops are int64-only (no float form).
        (BinOp::BitAnd, _) => "iand",
        (BinOp::BitOr, _) => "ior",
        (BinOp::BitXor, _) => "ixor",
        (BinOp::Shl, _) => "ishl",
        (BinOp::AShr, _) => "isshr",
    }
}

/// Disassembly note for an `array-sum`/`array-dot` reduction at kind `k`:
/// int64 wraps (associative, so any order is exact); float64 is summed in
/// an unspecified order (see [`Core::ArraySum`]).
pub(super) fn reduce_note(k: NumKind) -> &'static str {
    match k {
        NumKind::I => "wrapping",
        NumKind::F => "float, unspecified order",
        NumKind::F32 => "float32, unspecified order",
        NumKind::U64 => "wrapping unsigned",
    }
}

/// Mnemonic for a comparison [`CmpOp`] at numeric kind `k` (`icmp.*`/`fcmp.*`).
pub(super) fn cmp_mnemonic(k: NumKind, op: CmpOp) -> &'static str {
    if matches!(k, NumKind::U64) {
        return match op {
            CmpOp::Lt => "icmp.ult",
            CmpOp::Gt => "icmp.ugt",
            CmpOp::Le => "icmp.ule",
            CmpOp::Ge => "icmp.uge",
            CmpOp::Eq => "icmp.eq",
            CmpOp::Ne => "icmp.ne",
        };
    }
    let p = matches!(k, NumKind::I);
    match (op, p) {
        (CmpOp::Lt, true) => "icmp.lt",
        (CmpOp::Lt, false) => "fcmp.lt",
        (CmpOp::Gt, true) => "icmp.gt",
        (CmpOp::Gt, false) => "fcmp.gt",
        (CmpOp::Le, true) => "icmp.le",
        (CmpOp::Le, false) => "fcmp.le",
        (CmpOp::Ge, true) => "icmp.ge",
        (CmpOp::Ge, false) => "fcmp.ge",
        (CmpOp::Eq, true) => "icmp.eq",
        (CmpOp::Eq, false) => "fcmp.eq",
        (CmpOp::Ne, true) => "icmp.ne",
        (CmpOp::Ne, false) => "fcmp.ne",
    }
}

/// A parsed typed signature: function name, return type, parameter `(name, type)`s.
pub(super) type ParsedSig = (String, Ty, Vec<(String, Ty)>);

/// Parse a type annotation: a scalar keyword, the bare `array` keyword (element
/// type left as a fresh inference variable), or `(array T)` with the element
/// pinned. The `infer` supplies fresh variables for unpinned array elements.
pub(super) fn parse_ty(
    form: &LispVal,
    infer: &mut Infer,
    structs: &HashMap<String, Rc<StructDef>>,
) -> Result<Ty, String> {
    match form {
        LispVal::Symbol(s) => {
            let name = s.borrow().name.clone();
            if name == "ARRAY" {
                return Ok(Ty::Array(Box::new(infer.fresh())));
            }
            if let Some(def) = structs.get(&name) {
                return Ok(Ty::Struct(def.clone()));
            }
            Ty::parse(&name).ok_or_else(|| format!("unknown type `{name}`"))
        }
        LispVal::Cons(_) => {
            let items = list_to_vec(form);
            match items.as_slice() {
                [LispVal::Symbol(h), elem] if h.borrow().name == "ARRAY" => {
                    // `(array u8)` keeps its meaning of `(array char)` (issue
                    // #821); the other declared widths are refused here, as an
                    // unknown type is.
                    if let LispVal::Symbol(e) = elem
                        && e.borrow().name == "U8"
                    {
                        return Ok(Ty::Array(Box::new(Ty::Char)));
                    }
                    let inner = parse_ty(elem, infer, structs)?;
                    if let Ty::Sized(t) = &inner {
                        return Err(format!(
                            "arrays of the declared width {} are not supported (only `(array u8)` = `(array char)`)",
                            t.suffix()
                        ));
                    }
                    Ok(Ty::Array(Box::new(inner)))
                }
                // Typed cons lists: `(list T)` and `(pair A B)`.
                [LispVal::Symbol(h), elem] if h.borrow().name == "LIST" => {
                    Ok(Ty::List(Box::new(parse_ty(elem, infer, structs)?)))
                }
                [LispVal::Symbol(h), a, b] if h.borrow().name == "PAIR" => Ok(Ty::Pair(
                    Box::new(parse_ty(a, infer, structs)?),
                    Box::new(parse_ty(b, infer, structs)?),
                )),
                _ => Err(
                    "type must be a scalar, struct, `array`, `(array T)`, `(list T)`, or `(pair A B)`"
                        .to_string(),
                ),
            }
        }
        other => Err(format!("bad type annotation: {other:?}")),
    }
}

/// Parse `items[1]` = `(name ret)` and `items[2]` = `((arg ty)...)` shared by
/// `defun-typed` and `declare-typed`. Array element types may be inferred, so
/// the `infer` provides fresh variables; `define` resolves them after the body.
pub(super) fn parse_signature(
    items: &[LispVal],
    infer: &mut Infer,
    structs: &HashMap<String, Rc<StructDef>>,
) -> Result<ParsedSig, String> {
    let sig = list_to_vec(&items[1]);
    let (name, ret) = match sig.as_slice() {
        [LispVal::Symbol(n), rty] => {
            let ret = parse_ty(rty, infer, structs).map_err(|e| match rty {
                LispVal::Symbol(r) => format!("unknown return type `{}`", r.borrow().name),
                _ => e,
            })?;
            (n.borrow().name.clone(), ret)
        }
        _ => return Err("typed signature must be (name return-type)".to_string()),
    };
    let mut params = Vec::new();
    for p in list_to_vec(&items[2]) {
        let parts = list_to_vec(&p);
        match parts.as_slice() {
            [LispVal::Symbol(a), t] => {
                let pt = parse_ty(t, infer, structs).map_err(|e| match t {
                    LispVal::Symbol(s) => format!("unknown param type `{}`", s.borrow().name),
                    _ => e,
                })?;
                if matches!(pt, Ty::Pair(_, _)) {
                    return Err(format!(
                        "parameter `{}`: a `pair` cannot be a parameter (copying the cell in would lose its identity); pass its halves",
                        a.borrow().name
                    ));
                }
                params.push((a.borrow().name.clone(), pt));
            }
            _ => return Err("each parameter must be (name type)".to_string()),
        }
    }
    Ok((name, ret, params))
}

/// Type-directed `LispVal` → [`Value`] at the convenience membrane
/// ([`Jit::call_lisp`]). A `(array char)` accepts a string; arrays/structs
/// convert element/field-wise. `bool` follows Lisp truthiness.
pub(super) fn char_byte_from_number(n: i64, context: &str) -> Result<u8, String> {
    u8::try_from(n).map_err(|_| format!("{context}: {n} out of range 0-255"))
}

pub(super) fn lispval_to_value(lv: &LispVal, ty: &Ty) -> Result<Value, String> {
    match ty {
        Ty::Int64 => match lv {
            LispVal::Number(n) => Ok(Value::Int(*n)),
            other => Err(format!("expected int64, got {other:?}")),
        },
        Ty::Float64 => match lv {
            LispVal::Float(f) => Ok(Value::Float(*f)),
            LispVal::Number(n) => Ok(Value::Float(*n as f64)),
            other => Err(format!("expected float64, got {other:?}")),
        },
        // A float32 parameter takes only a float32 (issue #425): an integer
        // or float64 argument would need a rounding the caller did not ask
        // for. (A float64 parameter likewise never silently takes a float32.)
        Ty::Float32 => match lv {
            LispVal::Float32(f) => Ok(Value::Float32(*f)),
            other => Err(format!("expected float32, got {other:?}")),
        },
        // A sized parameter takes a sized value of exactly its type (issue
        // #821): a plain integer or another width does not fit.
        Ty::Sized(t) => match lv.as_sized() {
            Some((got, payload)) if got == *t => Ok(Value::Sized(got, payload)),
            _ => Err(format!("expected {}, got {lv:?}", ty_name(ty))),
        },
        Ty::Bool => Ok(Value::Bool(!matches!(lv, LispVal::Nil))),
        Ty::Char => match lv {
            LispVal::Char(b) => Ok(Value::Char(*b)),
            LispVal::Number(n) => Ok(Value::Char(char_byte_from_number(*n, "char")?)),
            other => Err(format!("expected char, got {other:?}")),
        },
        // `boxed` (issue #476) accepts any `LispVal` unconditionally — see
        // `lispval_to_typed`'s matching arm in `src/evaluator/functions.rs`.
        Ty::Boxed => Ok(Value::Boxed(lv.clone())),
        Ty::Array(elem) => match lv {
            LispVal::String(s) if matches!(**elem, Ty::Char) => {
                Ok(Value::Array(s.bytes().map(Value::Char).collect()))
            }
            // Zero-copy: see `Value::to_word`'s `TypedArray` arm.
            LispVal::TypedArray(ta) if elem_ty_matches(ta.elem, elem) => {
                Ok(Value::TypedArray(ta.clone()))
            }
            LispVal::TypedArray(ta) => Err(format!(
                "expected array of {}, got typed array of {}",
                ty_name(elem),
                ta.elem
            )),
            LispVal::Array(a) => {
                let mut out = Vec::new();
                for it in a.borrow().iter() {
                    out.push(lispval_to_value(it, elem)?);
                }
                Ok(Value::Array(out))
            }
            other => Err(format!("expected array, got {other:?}")),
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
                        "expected {} fields for struct {}, got {}",
                        def.fields.len(),
                        def.name,
                        obj.fields.len()
                    ));
                }
                let mut out = Vec::new();
                for (it, (_, ft)) in obj.fields.iter().zip(def.fields.iter()) {
                    out.push(lispval_to_value(it, ft)?);
                }
                // `origin` keeps the caller's own record so a result that
                // still points at the copied-in buffer maps back to it
                // (issue #816: `eq` is identity).
                Ok(Value::Struct {
                    fields: out,
                    origin: Some(lv.clone()),
                })
            }
            other => Err(format!("expected struct {}, got {other:?}", def.name)),
        },
        Ty::List(elem) => lisp_list_to_value(lv, elem),
        // Non-compileable types (#162) never back a native edition.
        _ => Err(format!("type {} is not compileable", ty_name(ty))),
    }
}

/// Most cells one typed-list argument may have: its arena buffer holds two
/// words per cell, under the arena's per-buffer cap.
pub const MAX_TYPED_LIST_CELLS: usize = 8 * 1024 * 1024;

/// A caller's list as a typed `(list elem)` argument (issue: typed cons
/// transform). Elements must already *be* the element type — no coercion,
/// unlike a scalar parameter — because a cell the typed body copies keeps
/// the converted value, and a `float64` list holding `1` would come back
/// holding `1.0`. The list must be proper. `origin` keeps the caller's list
/// so a result suffix can be mapped back to it (see [`Value::List`]).
pub fn lisp_list_to_value(lv: &LispVal, elem: &Ty) -> Result<Value, String> {
    let mut items = Vec::new();
    let mut cur = lv;
    loop {
        match cur {
            LispVal::Nil => break,
            LispVal::Cons(cell) => {
                let (car, cdr) = (&cell.car, &cell.cdr);
                if items.len() == MAX_TYPED_LIST_CELLS {
                    return Err(format!(
                        "list argument longer than the typed-list limit of {MAX_TYPED_LIST_CELLS} elements"
                    ));
                }
                let v = match (elem, car) {
                    (Ty::Int64, LispVal::Number(n)) => Value::Int(*n),
                    (Ty::Float64, LispVal::Float(f)) => Value::Float(*f),
                    (Ty::Float32, LispVal::Float32(f)) => Value::Float32(*f),
                    (Ty::Char, LispVal::Char(b)) => Value::Char(*b),
                    (_, other) => {
                        return Err(format!(
                            "expected (list {}) argument, element {} is {other:?}",
                            ty_name(elem),
                            items.len()
                        ));
                    }
                };
                items.push(v);
                cur = cdr;
            }
            other => {
                return Err(format!(
                    "expected a proper (list {}) argument, got a list ending in {other:?}",
                    ty_name(elem)
                ));
            }
        }
    }
    Ok(Value::List {
        origin: if items.is_empty() {
            None
        } else {
            Some(lv.clone())
        },
        items,
        tail: None,
    })
}

/// Rebuild a typed list result: `items` consed onto `tail` (the caller's own
/// suffix, or `NIL`), each element through `conv`.
pub fn value_list_to_lisp(
    items: &[Value],
    tail: &Option<LispVal>,
    mut conv: impl FnMut(&Value) -> LispVal,
) -> LispVal {
    let mut acc = tail.clone().unwrap_or(LispVal::Nil);
    for it in items.iter().rev() {
        acc = LispVal::cons(conv(it), acc);
    }
    acc
}

/// Type-directed [`Value`] → `LispVal` ([`Jit::call_lisp`]). `bool` maps to
/// `0`/`1` (no environment here for `T`); `(array char)` becomes a string.
pub(super) fn value_to_lispval(v: &Value, ty: &Ty) -> LispVal {
    match v {
        Value::Int(n) => LispVal::Number(*n),
        Value::Float(f) => LispVal::Float(*f),
        Value::Float32(f) => LispVal::Float32(*f),
        Value::Sized(t, n) => LispVal::sized(*t, *n),
        Value::Bool(b) => LispVal::Number(*b as i64),
        Value::Char(b) => LispVal::Char(*b),
        // `Value::from_word`'s `Ty::Boxed` arm already resolved the handle
        // against `Ctx.boxed`, so this is a plain unwrap, matching
        // `typed_to_lispval`'s counterpart arm.
        Value::Boxed(lv) => lv.clone(),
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
            Ty::Array(elem) => LispVal::Array(Shared::new(SharedCell::new(
                items.iter().map(|x| value_to_lispval(x, elem)).collect(),
            ))),
            _ => LispVal::Nil,
        },
        Value::Struct { fields, origin } => match ty {
            Ty::Struct(def) => {
                // A copied-in argument's buffer maps back to the caller's
                // own record (issue #816); `fields` is empty in that case.
                if let Some(lv) = origin {
                    return lv.clone();
                }
                LispVal::Struct(Shared::new(StructObj {
                    type_name: def.name.as_str().into(),
                    fields: fields
                        .iter()
                        .zip(def.fields.iter())
                        .map(|(fv, (_, ft))| value_to_lispval(fv, ft))
                        .collect(),
                }))
            }
            _ => LispVal::Nil,
        },
        // `from_word` never rebuilds a `TypedArray` (it always produces a
        // plain `Value::Array`), but round-trip it rather than asserting
        // unreachable in case a future caller constructs one directly.
        Value::TypedArray(ta) => LispVal::TypedArray(ta.clone()),
        Value::List { items, tail, .. } => match ty {
            Ty::List(elem) => value_list_to_lisp(items, tail, |x| value_to_lispval(x, elem)),
            _ => LispVal::Nil,
        },
        Value::Pair(a, b) => match ty {
            Ty::Pair(ta, tb) => LispVal::cons(value_to_lispval(a, ta), value_to_lispval(b, tb)),
            _ => LispVal::Nil,
        },
    }
}

/// Collect a proper list into a vector (improper tails are ignored).
pub(super) fn list_to_vec(list: &LispVal) -> Vec<LispVal> {
    let mut out = Vec::new();
    let mut cur = list;
    while let LispVal::Cons(cell) = cur {
        let car = &cell.car;
        let cdr = &cell.cdr;
        out.push(car.clone());
        cur = cdr;
    }
    out
}
