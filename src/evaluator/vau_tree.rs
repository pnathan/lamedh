//! Operands parameter trees of `vau` (#776).
//!
//! `(vau (TREE ENV) body...)` matches the unevaluated operand list against
//! TREE. The symbol form stays in `special_forms.rs`; this module handles the
//! list form. A symbol binds the value it meets. A list matches an operand list
//! of the same length item by item. `&rest s`, or a dotted tail `. s`, binds
//! the remaining operands. `()` matches no operands. `#ignore` matches anything
//! and binds nothing.
//!
//! [`parse`] runs at definition time. [`match_operands`] runs at every call and
//! returns the bindings without installing any, so a mismatch leaves the
//! caller's environment as it was.

use super::*;
use crate::{ParamTree, Symbol};

/// How deep a tree may nest. Parsing and matching recurse on the tree, so a
/// tree that a program builds must not be able to overflow the host's stack.
const MAX_DEPTH: usize = 1000;

/// Parse a tree written as the operands parameter (`()` or a list, or a
/// symbol). Each binder other than `#ignore` is pushed onto `leaves` as its
/// canonical binder id and name, for the duplicate check and the dynamic
/// check at definition time.
pub(super) fn parse(
    form: &LispVal,
    env: &Shared<Environment>,
    leaves: &mut Vec<(u32, String)>,
) -> Result<ParamTree, LispError> {
    parse_at(form, env, leaves, 1)
}

fn parse_at(
    form: &LispVal,
    env: &Shared<Environment>,
    leaves: &mut Vec<(u32, String)>,
    depth: usize,
) -> Result<ParamTree, LispError> {
    match form {
        LispVal::Symbol(s) => leaf(s, env, leaves),
        LispVal::Nil | LispVal::Cons(_) if depth > MAX_DEPTH => Err(LispError::Generic(format!(
            "vau operands parameter: nested more than {MAX_DEPTH} deep"
        ))),
        LispVal::Nil | LispVal::Cons(_) => parse_list(form, env, leaves, depth),
        other => Err(crate::type_error(format!(
            "vau operands parameter must be a symbol or a parameter list, found {}",
            crate::printer::print(other)
        ))),
    }
}

fn leaf(
    s: &Shared<SharedCell<Symbol>>,
    env: &Shared<Environment>,
    leaves: &mut Vec<(u32, String)>,
) -> Result<ParamTree, LispError> {
    let name = s.borrow().name.clone();
    if name == "&REST" {
        return Err(rest_error(
            "&rest must be followed by exactly one symbol, ending its list",
        ));
    }
    super::core::check_param_name(&name, "vau")?;
    let id = env.binder_id(s);
    if name != crate::IGNORE_MARKER {
        leaves.push((id, name.clone()));
    }
    Ok(ParamTree::Leaf { name, id })
}

fn parse_list(
    form: &LispVal,
    env: &Shared<Environment>,
    leaves: &mut Vec<(u32, String)>,
    depth: usize,
) -> Result<ParamTree, LispError> {
    let mut items = Vec::new();
    let mut rest = form;
    loop {
        match rest {
            LispVal::Nil => return Ok(ParamTree::List { items, tail: None }),
            // A dotted tail.
            LispVal::Symbol(s) => {
                let tail = leaf(s, env, leaves)?;
                return Ok(ParamTree::List {
                    items,
                    tail: Some(Box::new(tail)),
                });
            }
            LispVal::Cons(c) => {
                if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "&REST") {
                    let tail = rest_tail(&c.cdr, env, leaves)?;
                    return Ok(ParamTree::List {
                        items,
                        tail: Some(Box::new(tail)),
                    });
                }
                items.push(parse_at(&c.car, env, leaves, depth + 1)?);
                rest = &c.cdr;
            }
            other => {
                return Err(crate::type_error(format!(
                    "vau operands parameter: a dotted tail must be a symbol, found {}",
                    crate::printer::print(other)
                )));
            }
        }
    }
}

/// The tail after `&rest`: exactly one symbol, and nothing after it.
fn rest_tail(
    after: &LispVal,
    env: &Shared<Environment>,
    leaves: &mut Vec<(u32, String)>,
) -> Result<ParamTree, LispError> {
    match after {
        LispVal::Cons(c) if matches!(c.cdr, LispVal::Nil) => match &c.car {
            LispVal::Symbol(s) => leaf(s, env, leaves),
            other => Err(rest_error(&format!(
                "&rest must be followed by a symbol, found {}",
                crate::printer::print(other)
            ))),
        },
        _ => Err(rest_error(
            "&rest must be followed by exactly one symbol, ending its list",
        )),
    }
}

fn rest_error(detail: &str) -> LispError {
    LispError::Generic(format!("vau operands parameter: {detail}"))
}

/// Where a mismatch is reported: the operator form, when it is a symbol, names
/// the operative (`vau` otherwise), and `env` interns the tree for its text.
struct Ctx<'a> {
    head: Option<&'a LispVal>,
    env: &'a Shared<Environment>,
}

/// Match `operands` (the unevaluated operand list of a call) against `tree`.
/// Returns the (binder id, value) pairs to bind, in tree order. `head` is the
/// operator form, when it is known. Nothing is cloned unless an error is made.
pub(super) fn match_operands(
    tree: &ParamTree,
    operands: &LispVal,
    head: Option<&LispVal>,
    env: &Shared<Environment>,
) -> Result<Vec<(u32, LispVal)>, LispError> {
    let mut out = Vec::new();
    bind(tree, operands, &Ctx { head, env }, true, &mut out)?;
    Ok(out)
}

/// The name a mismatch error gives the operative: its operator symbol, or
/// `vau` when the call has no name.
fn callee_name(head: Option<&LispVal>) -> String {
    match head {
        Some(LispVal::Symbol(s)) => s.borrow().name.clone(),
        _ => "vau".to_string(),
    }
}

/// The tree as written, for a message: `(A (B &REST C))`.
fn tree_text(tree: &ParamTree, env: &Shared<Environment>) -> String {
    crate::printer::print(&tree_form(tree, env))
}

/// The tree as a Lisp form, as written: a leaf is its symbol, a list is the
/// list of its items, and a tail is `&REST s`. `()` is NIL.
pub(super) fn tree_form(tree: &ParamTree, env: &Shared<Environment>) -> LispVal {
    match tree {
        ParamTree::Leaf { name, .. } => LispVal::Symbol(env.intern_symbol(name)),
        ParamTree::List { items, tail } => {
            let mut out: Vec<LispVal> = items.iter().map(|t| tree_form(t, env)).collect();
            if let Some(t) = tail {
                out.push(LispVal::Symbol(env.intern_symbol("&REST")));
                out.push(tree_form(t, env));
            }
            vec_to_list(out)
        }
    }
}

fn bind(
    tree: &ParamTree,
    value: &LispVal,
    ctx: &Ctx,
    top: bool,
    out: &mut Vec<(u32, LispVal)>,
) -> Result<(), LispError> {
    match tree {
        ParamTree::Leaf { name, id } => {
            if name != crate::IGNORE_MARKER {
                out.push((*id, value.clone()));
            }
            Ok(())
        }
        ParamTree::List { items, tail } => {
            if !matches!(value, LispVal::Cons(_) | LispVal::Nil) {
                let what = what_text(tree, ctx, top);
                return Err(crate::type_error(format!(
                    "{}: {what} must be a list, found {}",
                    callee_name(ctx.head),
                    crate::printer::print(value)
                )));
            }
            let want = items.len();
            let at_least = tail.is_some();
            let mut cur = value;
            for item in items {
                match cur {
                    LispVal::Cons(c) => {
                        bind(item, &c.car, ctx, false, out)?;
                        cur = &c.cdr;
                    }
                    _ => {
                        return Err(count_error(
                            ctx,
                            tree,
                            top,
                            want,
                            at_least,
                            count_operands(value),
                        ));
                    }
                }
            }
            match (tail, cur) {
                (Some(t), _) => bind(t, cur, ctx, false, out),
                (None, LispVal::Nil) => Ok(()),
                (None, LispVal::Cons(_)) => Err(count_error(
                    ctx,
                    tree,
                    top,
                    want,
                    false,
                    count_operands(value),
                )),
                (None, other) => {
                    let what = what_text(tree, ctx, top);
                    Err(crate::type_error(format!(
                        "{}: {what} must be a proper list, found a dotted tail {}",
                        callee_name(ctx.head),
                        crate::printer::print(other)
                    )))
                }
            }
        }
    }
}

/// How a message names the operand list at `tree`: the whole operand list at
/// top level, else the sub-tree as written.
fn what_text(tree: &ParamTree, ctx: &Ctx, top: bool) -> String {
    if top {
        "operands".to_string()
    } else {
        format!("operand {}", tree_text(tree, ctx.env))
    }
}

/// The error for an operand list of the wrong length. At top level it is the
/// arity error every named callee gets; nested, it names the sub-tree.
fn count_error(
    ctx: &Ctx,
    tree: &ParamTree,
    top: bool,
    want: usize,
    at_least: bool,
    got: usize,
) -> LispError {
    let callee = callee_name(ctx.head);
    if top {
        return super::functions::arity_error(&callee, want, at_least, got);
    }
    let what = what_text(tree, ctx, top);
    let at_least = if at_least { "at least " } else { "" };
    let plural = if want == 1 { "" } else { "s" };
    crate::argument_count_error(format!(
        "{callee}: {what} expected {at_least}{want} argument{plural}, got {got}"
    ))
}

fn count_operands(list: &LispVal) -> usize {
    let mut n = 0;
    let mut rest = list;
    while let LispVal::Cons(c) = rest {
        n += 1;
        rest = &c.cdr;
    }
    n
}
