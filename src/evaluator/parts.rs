//! The parts of a form that the tree-walker runs.
//!
//! Splitting a form into its parts takes time in proportion to all of them,
//! reached or not. Under a fuel budget that work is paid for once, when the
//! form enters (docs/fuel.md F9), so a long form is split once and the result
//! is kept (F10). Conses are immutable, so it stays valid while the form lives.

use super::*;
use crate::ConsCell;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// A form with no more parts than this is split each time it runs: that takes
/// less than finding the kept result.
const SHORT: usize = 8;

/// A form split into its parts, and what running it makes of them.
pub(super) struct Split {
    parts: Vec<LispVal>,
    body: OnceCell<LispVal>,
    bindings: OnceCell<Vec<(LispVal, LispVal)>>,
    labels: OnceCell<HashMap<String, usize>>,
}

/// The parts of a form.
#[derive(Clone)]
pub(super) struct Parts(Rc<Split>);

impl std::ops::Deref for Parts {
    type Target = [LispVal];
    fn deref(&self) -> &[LispVal] {
        &self.0.parts
    }
}

struct Kept {
    form: Shared<ConsCell>,
    parts: Parts,
}

/// The long forms that ran under the budget, by address. Each is held, so that
/// no other form gets its address, until nothing else holds it.
#[derive(Default)]
struct Table {
    forms: HashMap<usize, Kept>,
    /// How many parts were added since the dead forms were last dropped, and
    /// how many may be: as many as the forms left then had. So dropping them
    /// takes no longer than splitting did, and the dead forms never have more
    /// parts than the living ones, or than [`SWEEP`].
    added: usize,
    allowed: usize,
}

impl Table {
    /// Add a form. Returns forms to drop.
    fn add(&mut self, key: usize, kept: Kept) -> Vec<Kept> {
        let mut dead = Vec::new();
        self.added += kept.parts.len();
        if self.added > self.allowed.max(SWEEP) {
            let keys: Vec<usize> = self
                .forms
                .iter()
                .filter(|(_, kept)| Shared::strong_count(&kept.form) == 1)
                .map(|(key, _)| *key)
                .collect();
            dead.extend(keys.iter().filter_map(|key| self.forms.remove(key)));
            self.added = kept.parts.len();
            self.allowed = self.forms.values().map(|kept| kept.parts.len()).sum();
        }
        self.forms.insert(key, kept);
        dead
    }
}

/// The dead forms are not looked for before this many parts are added. Small,
/// because a part can hold a large value.
const SWEEP: usize = 256;

thread_local! {
    static KEPT: RefCell<Table> = RefCell::default();
}

/// Forget the forms: no budget is armed any more.
pub(super) fn forget() {
    // The values are dropped after the borrow ends.
    let kept = KEPT.take();
    drop(kept);
}

/// The parts of `form`, a proper list. `context` names the form in the error
/// for any other value.
pub(super) fn parts(form: &LispVal, context: &str) -> Result<Parts, LispError> {
    let mut parts = Vec::new();
    let mut rest = form;
    if kernel_fuel_armed() {
        while let LispVal::Cons(cell) = rest
            && parts.len() < SHORT
        {
            parts.push(cell.car.clone());
            rest = &cell.cdr;
        }
        if let (LispVal::Cons(_), LispVal::Cons(cell)) = (rest, form) {
            return long_parts(form, cell, context);
        }
        if *rest == LispVal::Nil {
            return Ok(Parts::new(parts));
        }
    }
    Ok(Parts::new(list_to_vec_ctx(form, context)?))
}

/// The two elements of the list `form`, or `None` for any other value.
pub(super) fn pair(form: &LispVal) -> Option<(&LispVal, &LispVal)> {
    let LispVal::Cons(first) = form else {
        return None;
    };
    let LispVal::Cons(second) = &first.cdr else {
        return None;
    };
    (second.cdr == LispVal::Nil).then_some((&first.car, &second.car))
}

#[inline(never)]
fn long_parts(form: &LispVal, cell: &Shared<ConsCell>, context: &str) -> Result<Parts, LispError> {
    let key = Shared::as_ptr(cell) as usize;
    if let Some(parts) = KEPT.with_borrow(|t| t.forms.get(&key).map(|k| k.parts.clone())) {
        return Ok(parts);
    }
    let parts = match list_to_vec_ctx(form, context) {
        Ok(parts) => Parts::new(parts),
        Err(e) => {
            // Not kept, so a program can have it searched again.
            super::prices::charge_length(form)?;
            return Err(e);
        }
    };
    let kept = Kept {
        form: cell.clone(),
        parts: parts.clone(),
    };
    let dead = KEPT.with_borrow_mut(|t| t.add(key, kept));
    drop(dead);
    Ok(parts)
}

impl Parts {
    fn new(parts: Vec<LispVal>) -> Parts {
        Parts(Rc::new(Split {
            parts,
            body: OnceCell::new(),
            bindings: OnceCell::new(),
            labels: OnceCell::new(),
        }))
    }

    /// The parts after the first as one form ([`wrap_body_forms`]).
    pub(super) fn body(&self, env: &Shared<Environment>) -> LispVal {
        self.0
            .body
            .get_or_init(|| wrap_body_forms(&self.0.parts[1..], env))
            .clone()
    }

    /// These parts as `(name value)` bindings of the form `context`.
    pub(super) fn bindings(&self, context: &str) -> Result<&[(LispVal, LispVal)], LispError> {
        if let Some(bindings) = self.0.bindings.get() {
            return Ok(bindings);
        }
        let mut bindings = Vec::with_capacity(self.len());
        for binding in self.iter() {
            match pair(binding) {
                Some((name, value)) => bindings.push((name.clone(), value.clone())),
                None => {
                    if self.len() > SHORT {
                        charge_kernel_fuel_n(bindings.len() as u64)?;
                    }
                    return Err(LispError::Generic(format!(
                        "{context}: each binding must be (NAME VALUE), got {}",
                        err_val(binding)
                    )));
                }
            }
        }
        Ok(self.0.bindings.get_or_init(|| bindings))
    }

    /// Where each label of these parts, a `PROG` form, is in its body. A label
    /// that is there twice is reported when the table is made; the later one
    /// counts.
    pub(super) fn labels(&self) -> &HashMap<String, usize> {
        self.0.labels.get_or_init(|| {
            let mut labels = HashMap::new();
            for (i, item) in self.iter().skip(1).enumerate() {
                if let LispVal::Symbol(s) = item {
                    let name = s.borrow().name.clone();
                    if let Some(old) = labels.insert(name.clone(), i) {
                        crate::host_stdout::warn(format_args!(
                            "Warning: PROG has duplicate label '{name}' at positions {old} and {i}. Later label (position {i}) will be used."
                        ));
                    }
                }
            }
            labels
        })
    }
}
