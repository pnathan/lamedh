//! HM-lite type inference substrate for the typed JIT (issue #135).
//!
//! The typed-core elaborator (`super::Cx`) is a bidirectional checker, but the
//! *types it cannot see in the surface syntax* — most importantly an array's
//! element type (#137/#138) — have to be **inferred**. This module is that
//! foundation: type variables, a substitution, `unify` with an occurs-check,
//! and a `resolve` pass that monomorphizes a type before codegen.
//!
//! It is deliberately tiny and self-contained so it can be hardened and
//! adversarially unit-tested in isolation (per #135): every downstream type
//! (`char`, `string = (array char)`, numeric arrays) monomorphizes on top of
//! it, so a bug here would masquerade as a codegen bug everywhere else.
//!
//! ## Model
//!
//! - [`Infer`] holds a monotonic fresh-variable counter and a substitution
//!   (`var-id → Ty`). A type variable is a [`Ty::Var`] carrying that id.
//! - [`Infer::unify`] makes two types equal by binding variables, walking under
//!   the current substitution first, and **occurs-checking** every bind so it
//!   can never build an infinite type.
//! - [`Infer::resolve`] reads a type back under the final substitution and
//!   requires it to be concrete; a still-free variable is a def-time error
//!   ("cannot infer …"), because codegen needs a concrete representation.

use super::Ty;
use crate::fxhash::FxHashMap as HashMap;
use std::collections::BTreeSet;

/// A type **scheme** `∀ vars. ty` — a generalized (polymorphic) type produced by
/// the checker (#162). `(defun id (x) x)` checks as `∀α. α → α`; the compiler
/// path never generalizes (it monomorphizes), so schemes live only on the
/// checking side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Scheme {
    pub vars: Vec<u32>,
    pub ty: Ty,
    /// The members of `vars` that stand for a numeric type only (#792).
    pub numeric: Vec<u32>,
}

impl Scheme {
    /// Every type variable of `ty` is quantified: the scheme refers to no
    /// variable of the inference run that produced it (#702).
    pub(crate) fn is_closed(&self) -> bool {
        let mut free = Vec::new();
        Infer::free_vars(&self.ty, &mut free);
        free.iter().all(|v| self.vars.contains(v))
    }
}

/// The inference state threaded through one elaboration: a fresh-variable
/// counter (deterministic — no `gensym` randomness) and the substitution built
/// up by [`unify`](Infer::unify).
#[derive(Debug, Default)]
pub(crate) struct Infer {
    next: u32,
    subst: HashMap<u32, Ty>,
    /// The variables bound so far, in order, so that a trial unification can
    /// be undone ([`rollback`](Infer::rollback)).
    trail: Vec<Step>,
    /// The variables that stand for a numeric type only (#792).
    numeric: BTreeSet<u32>,
    /// Checking mode (#792): [`unify`](Infer::unify) reads its arguments as
    /// "a value of the first type goes where the second is expected". Codegen
    /// mode treats them alike.
    directed: bool,
    /// The policy of [`join`](Infer::join), and whether it was ever used.
    pub(crate) widen_vars: Widen,
    pub(crate) met_ctor: bool,
    /// The parameter variables of the functions being checked.
    pub(crate) params: Vec<u32>,
    /// Snapshot of the variant registry: which variant owns a constructor.
    variants: Option<std::rc::Rc<HashMap<String, std::rc::Rc<super::VariantDef>>>>,
    /// Snapshot of the struct registry (#308 recursive records): when set,
    /// struct-into-row expansion re-resolves a struct by NAME before reading
    /// its fields, so provisional/stale defs embedded in recursive field
    /// types always expand to the current definition.
    structs: Option<std::rc::Rc<HashMap<String, std::rc::Rc<super::StructDef>>>>,
    /// Snapshot of the generic-nominal registry (0.3 HM generics): same
    /// re-resolution role for parametric records/variants.
    generics: Option<std::rc::Rc<HashMap<String, std::rc::Rc<super::GenericDef>>>>,
    /// Element types of the array accesses elaborated with the one-word
    /// element layout while the element type was still unknown (issue
    /// #425). `(array float32)` is packed, so none of these may resolve to
    /// `float32`; see `Cx::check_word_accesses`.
    pub(crate) word_elems: Vec<Ty>,
}

/// Which variables that meet a lone constructor in a [`join`](Infer::join)
/// are bound to its variant rather than to the constructor itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Widen {
    /// Those a caller chooses: a function should accept the whole variant.
    #[default]
    Params,
    All,
    Nothing,
}

/// One undoable step of an [`Infer`].
#[derive(Debug)]
enum Step {
    Bind(u32),
    Numeric(u32),
}

impl Infer {
    pub(crate) fn new() -> Infer {
        Infer::default()
    }

    /// Checking mode (see `directed`), with snapshots of the registries that
    /// say which variant owns a constructor.
    pub(crate) fn checking(
        variants: &HashMap<String, std::rc::Rc<super::VariantDef>>,
        generics: &HashMap<String, std::rc::Rc<super::GenericDef>>,
    ) -> Infer {
        Infer {
            directed: true,
            variants: Some(std::rc::Rc::new(variants.clone())),
            generics: Some(std::rc::Rc::new(generics.clone())),
            ..Infer::default()
        }
    }

    /// Attach a struct-registry snapshot (see the `structs` field).
    pub(crate) fn with_structs(
        mut self,
        structs: std::rc::Rc<HashMap<String, std::rc::Rc<super::StructDef>>>,
    ) -> Infer {
        self.structs = Some(structs);
        self
    }

    /// Attach a generic-registry snapshot (see the `generics` field).
    pub(crate) fn with_generics(
        mut self,
        generics: std::rc::Rc<HashMap<String, std::rc::Rc<super::GenericDef>>>,
    ) -> Infer {
        self.generics = Some(generics);
        self
    }

    /// The CURRENT def for a generic name (snapshot re-resolution for
    /// recursion), falling back to the embedded def.
    fn resolve_generic(
        &self,
        d: &std::rc::Rc<super::GenericDef>,
    ) -> std::rc::Rc<super::GenericDef> {
        self.generics
            .as_ref()
            .and_then(|m| m.get(&d.name))
            .cloned()
            .unwrap_or_else(|| d.clone())
    }

    /// A fresh, currently-unbound type variable.
    pub(crate) fn fresh(&mut self) -> Ty {
        let v = self.next;
        self.next += 1;
        Ty::Var(v)
    }

    /// Follow the substitution to `t`'s representative: chase a bound variable's
    /// chain until reaching a non-variable or an unbound variable. Shallow at the
    /// top level — it does not descend into a compound type's *components* (those
    /// are walked by `unify`/`resolve` as needed).
    pub(crate) fn walk(&self, t: &Ty) -> Ty {
        let mut cur = t.clone();
        while let Ty::Var(v) = cur {
            match self.subst.get(&v) {
                Some(next) => cur = next.clone(),
                None => break,
            }
        }
        cur
    }

    /// Borrowing form of [`walk`](Infer::walk): the same representative, with
    /// no clone of the (possibly deep) type. Prefer this for inspection.
    pub(crate) fn walk_ref<'a>(&'a self, t: &'a Ty) -> &'a Ty {
        let mut cur = t;
        while let Ty::Var(v) = cur {
            match self.subst.get(v) {
                Some(next) => cur = next,
                None => break,
            }
        }
        cur
    }

    /// Does variable `v` occur anywhere in `t` (under the current
    /// substitution)? The occurs-check that keeps [`bind`](Infer::bind) from
    /// constructing a cyclic (infinite) type such as `α = (array α)`.
    pub(crate) fn occurs(&self, v: u32, t: &Ty) -> bool {
        match self.walk_ref(t) {
            Ty::Var(w) => v == *w,
            // A variant is a set of brand names — no component types.
            Ty::Variant(_) => false,
            // A parametric application recurses into its arguments.
            Ty::App(_, args) => args.iter().any(|a| self.occurs(v, a)),
            // Compound types recurse into their components.
            Ty::Array(elem) | Ty::List(elem) => self.occurs(v, elem),
            Ty::Pair(a, b) => self.occurs(v, a) || self.occurs(v, b),
            Ty::Fn(ps, r) => ps.iter().any(|p| self.occurs(v, p)) || self.occurs(v, r),
            Ty::Record(fields, rest) => {
                fields.iter().any(|(_, ft)| self.occurs(v, ft))
                    || rest.as_ref().map(|r| self.occurs(v, r)).unwrap_or(false)
            }
            Ty::Struct(def) => def.fields.iter().any(|(_, ft)| self.occurs(v, ft)),
            // Scalars and nullary checkable types contain no variables.
            Ty::Int64
            | Ty::Float64
            | Ty::Float32
            | Ty::Bool
            | Ty::Char
            | Ty::Sized(_)
            | Ty::Symbol
            | Ty::Str
            | Ty::Any
            | Ty::Boxed => false,
        }
    }

    /// Bind variable `v` to `t`, rejecting a cyclic binding via the occurs-check.
    fn bind(&mut self, v: u32, t: Ty) -> Result<(), String> {
        if self.occurs(v, &t) {
            return Err(format!("occurs-check: type variable ?{v} occurs in itself"));
        }
        if self.numeric.contains(&v) {
            self.require_numeric(&t)?;
        }
        self.subst.insert(v, t);
        self.trail.push(Step::Bind(v));
        Ok(())
    }

    /// Is `v` part of the type of a parameter, which callers choose?
    fn of_parameter(&self, v: u32) -> bool {
        self.params.iter().any(|p| self.occurs(v, &Ty::Var(*p)))
    }

    /// Assign a value of type `value` to a variable of type `place` (checking
    /// mode). False, with nothing bound, if the variable's type does not cover
    /// it, or would only by restricting what callers may pass: the value a
    /// parameter comes with need not be of the type it is assigned.
    pub(crate) fn assign(&mut self, value: &Ty, place: &Ty) -> bool {
        let mark = self.mark();
        if self.unify(value, place).is_err() || self.loses_any(value, place) {
            self.rollback(mark);
            return false;
        }
        let touched: Vec<u32> = self.trail[mark..]
            .iter()
            .map(|s| match s {
                Step::Bind(v) | Step::Numeric(v) => *v,
            })
            .collect();
        if touched.is_empty() {
            return true;
        }
        self.rollback(mark);
        !touched.iter().any(|v| self.of_parameter(*v)) && self.unify(value, place).is_ok()
    }

    /// The last variable on the way to what `t` stands for: the identity of a
    /// type that several places share.
    pub(crate) fn last_var(&self, t: &Ty) -> Option<u32> {
        let mut last = None;
        let mut cur = t;
        while let Ty::Var(v) = cur {
            last = Some(*v);
            match self.subst.get(v) {
                Some(next) => cur = next,
                None => break,
            }
        }
        last
    }

    /// Is variable `v` a part of `t`, bound or not?
    pub(crate) fn mentions(&self, v: u32, t: &Ty) -> bool {
        match t {
            Ty::Var(w) => v == *w || self.subst.get(w).is_some_and(|n| self.mentions(v, n)),
            Ty::Array(e) | Ty::List(e) => self.mentions(v, e),
            Ty::Pair(a, b) => self.mentions(v, a) || self.mentions(v, b),
            Ty::App(_, args) => args.iter().any(|a| self.mentions(v, a)),
            Ty::Fn(ps, r) => ps.iter().any(|p| self.mentions(v, p)) || self.mentions(v, r),
            Ty::Record(fields, rest) => {
                fields.iter().any(|(_, f)| self.mentions(v, f))
                    || rest.as_ref().is_some_and(|r| self.mentions(v, r))
            }
            _ => false,
        }
    }

    /// Is `t` a variable that nothing was demanded of?
    pub(crate) fn unconstrained(&self, t: &Ty) -> bool {
        matches!(t, Ty::Var(v) if !self.subst.contains_key(v) && !self.numeric.contains(v))
    }

    /// The current point of the binding history, for [`rollback`](Infer::rollback).
    pub(crate) fn mark(&self) -> usize {
        self.trail.len()
    }

    /// Undo every binding and numeric constraint made since `mark`.
    pub(crate) fn rollback(&mut self, mark: usize) {
        for step in self.trail.drain(mark..) {
            match step {
                Step::Bind(v) => self.subst.remove(&v).is_some(),
                Step::Numeric(v) => self.numeric.remove(&v),
            };
        }
    }

    /// Constrain variable `v` to the numeric types.
    fn mark_numeric(&mut self, v: u32) {
        if self.numeric.insert(v) {
            self.trail.push(Step::Numeric(v));
        }
    }

    /// Demand a number (checking mode, #792): a variable becomes a numeric
    /// one, so a polymorphic `(+ x y)` cannot be instantiated at `string`.
    pub(crate) fn require_numeric(&mut self, t: &Ty) -> Result<(), String> {
        match self.walk(t) {
            Ty::Var(v) => {
                self.mark_numeric(v);
                Ok(())
            }
            Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Char | Ty::Sized(_) | Ty::Any => Ok(()),
            w => Err(format!("expected a number, got {}", super::ty_name(&w))),
        }
    }

    /// An unknown value reached a place of type `t` (checking mode): every
    /// variable the value may fill is `any`, not a type a caller could choose
    /// (#792).
    pub(crate) fn absorb_any(&mut self, t: &Ty) {
        match self.walk(t) {
            Ty::Var(v) => {
                self.subst.insert(v, Ty::Any);
                self.trail.push(Step::Bind(v));
            }
            Ty::List(e) | Ty::Array(e) | Ty::Fn(_, e) => self.absorb_any(&e),
            Ty::Pair(a, b) => {
                self.absorb_any(&a);
                self.absorb_any(&b);
            }
            Ty::App(_, args) => args.iter().for_each(|a| self.absorb_any(a)),
            Ty::Record(fields, rest) => {
                fields.iter().for_each(|(_, f)| self.absorb_any(f));
                if let Some(r) = rest {
                    self.absorb_any(&r);
                }
            }
            _ => {}
        }
    }

    /// The variant a constructor type belongs to, else `t` itself.
    fn widen(&self, t: &Ty) -> Ty {
        let owner = match t {
            Ty::Struct(d) => self.variants.as_ref().and_then(|vs| {
                vs.values()
                    .find(|v| v.ctors.contains(&d.name))
                    .map(|v| Ty::Variant(v.clone()))
            }),
            Ty::App(d, args) => d
                .variant
                .as_ref()
                .and_then(|v| self.generics.as_ref()?.get(v))
                .map(|v| Ty::App(v.clone(), args.clone())),
            _ => None,
        };
        owner.unwrap_or_else(|| t.clone())
    }

    /// `t` with every constructor type in a covariant position widened to its
    /// variant.
    pub(crate) fn widen_deep(&self, t: &Ty) -> Ty {
        match self.walk(t) {
            Ty::List(e) => Ty::List(Box::new(self.widen_deep(&e))),
            Ty::Pair(a, b) => {
                Ty::Pair(Box::new(self.widen_deep(&a)), Box::new(self.widen_deep(&b)))
            }
            Ty::App(d, args) => self.widen(&Ty::App(
                d,
                args.iter().map(|a| self.widen_deep(a)).collect(),
            )),
            w => self.widen(&w),
        }
    }

    /// The type of a value that has type `a` or type `b` (checking mode): the
    /// branches of an `if`, the elements of a list. `any` in one of them is
    /// `any` in the result, and constructors of one variant meet at it.
    pub(crate) fn join(&mut self, a: &Ty, b: &Ty) -> Result<Ty, String> {
        match (self.settle(a), self.settle(b)) {
            (Ty::Any, _) | (_, Ty::Any) => Ok(Ty::Any),
            (Ty::Var(x), Ty::Var(y)) if x == y => Ok(Ty::Var(x)),
            (Ty::Var(v), t) | (t, Ty::Var(v)) => {
                let wide = self.widen_deep(&t);
                let t = if wide == self.zonk(&t) {
                    t
                } else {
                    self.met_ctor = true;
                    match self.widen_vars {
                        Widen::All => wide,
                        Widen::Params if self.of_parameter(v) => wide,
                        _ => t,
                    }
                };
                self.bind(v, t.clone())?;
                Ok(t)
            }
            (Ty::List(x), Ty::List(y)) => Ok(Ty::List(Box::new(self.join(&x, &y)?))),
            (Ty::Pair(p, q), Ty::Pair(r, s)) => Ok(Ty::Pair(
                Box::new(self.join(&p, &r)?),
                Box::new(self.join(&q, &s)?),
            )),
            (Ty::App(da, xs), Ty::App(db, ys)) => {
                let (wa, wb) = if da.name == db.name {
                    (Ty::App(da, xs), Ty::App(db, ys))
                } else {
                    (self.widen(&Ty::App(da, xs)), self.widen(&Ty::App(db, ys)))
                };
                match (wa, wb) {
                    (Ty::App(da, xs), Ty::App(db, ys)) if da.name == db.name => {
                        let args = xs
                            .iter()
                            .zip(&ys)
                            .map(|(x, y)| self.join(x, y))
                            .collect::<Result<_, _>>()?;
                        Ok(Ty::App(da, args))
                    }
                    (wa, wb) => Err(Self::clash(&wa, &wb)),
                }
            }
            (a @ (Ty::Struct(_) | Ty::Variant(_)), b @ (Ty::Struct(_) | Ty::Variant(_))) => {
                if self.unify(&a, &b).is_ok() {
                    return Ok(b);
                }
                let (wa, wb) = (self.widen(&a), self.widen(&b));
                self.unify(&wa, &wb).map_err(|_| Self::clash(&a, &b))?;
                Ok(wb)
            }
            // Arrays, functions, records: one of the two, whichever promises
            // less, or `any` if each promises something the other does not.
            (a, b) => {
                self.unify(&a, &b)?;
                Ok(match (self.loses_any(&a, &b), self.loses_any(&b, &a)) {
                    (true, true) => Ty::Any,
                    (true, false) => self.settle(&a),
                    _ => self.settle(&b),
                })
            }
        }
    }

    /// The [`join`](Infer::join) of all of `tys`, or `None` if they have none,
    /// in which case no variable is bound.
    pub(crate) fn join_all(&mut self, tys: &[Ty]) -> Option<Ty> {
        let mark = self.mark();
        let Some((first, rest)) = tys.split_first() else {
            return Some(self.fresh());
        };
        let mut acc = self.settle(first);
        for t in rest {
            match self.join(&acc, t) {
                Ok(t) => acc = t,
                Err(_) => {
                    self.rollback(mark);
                    return None;
                }
            }
        }
        Some(acc)
    }

    /// Does a value of type `from` say less than `to` promises: `any` where
    /// `to` is specific? Meaningful after `from` was unified into `to`.
    pub(crate) fn loses_any(&self, from: &Ty, to: &Ty) -> bool {
        match (self.settle(from), self.settle(to)) {
            (_, Ty::Any) => false,
            (Ty::Any, _) => true,
            (Ty::List(x), Ty::List(y)) | (Ty::Array(x), Ty::Array(y)) => self.loses_any(&x, &y),
            (Ty::Pair(p, q), Ty::Pair(r, s)) => self.loses_any(&p, &r) || self.loses_any(&q, &s),
            (Ty::App(_, xs), Ty::App(_, ys)) => {
                xs.iter().zip(&ys).any(|(x, y)| self.loses_any(x, y))
            }
            (Ty::Fn(ps, x), Ty::Fn(qs, y)) => {
                ps.iter().zip(&qs).any(|(p, q)| self.loses_any(q, p)) || self.loses_any(&x, &y)
            }
            (Ty::Record(fs, _), Ty::Record(gs, _)) => fs
                .iter()
                .any(|(n, f)| gs.iter().any(|(m, g)| n == m && self.loses_any(f, g))),
            _ => false,
        }
    }

    /// The variables written in the parameter type `param` that an argument of
    /// type `arg` fills with `any` although another argument made them
    /// specific. Meaningful after the arguments were unified.
    fn lossy_vars(&self, arg: &Ty, param: &Ty, out: &mut Vec<u32>) {
        if let Ty::Var(v) = param {
            if self.loses_any(arg, param) {
                out.push(*v);
            }
            return;
        }
        match (self.settle(arg), param) {
            (Ty::List(a), Ty::List(p)) | (Ty::Array(a), Ty::Array(p)) => {
                self.lossy_vars(&a, p, out)
            }
            (Ty::Pair(a, b), Ty::Pair(p, q)) => {
                self.lossy_vars(&a, p, out);
                self.lossy_vars(&b, q, out);
            }
            (Ty::App(_, xs), Ty::App(_, ps)) => {
                for (x, p) in xs.iter().zip(ps) {
                    self.lossy_vars(x, p, out);
                }
            }
            (Ty::Fn(_, a), Ty::Fn(_, p)) => self.lossy_vars(&a, p, out),
            (Ty::Record(fs, _), Ty::Record(ps, _)) => {
                for (n, f) in &fs {
                    for (_, p) in ps.iter().filter(|(m, _)| m == n) {
                        self.lossy_vars(f, p, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// Unify the argument types `args` with the parameter types `params`. A
    /// type variable that receives `any` from one argument is `any`, whatever
    /// the others are and whichever comes first. On failure no variable stays
    /// bound.
    pub(crate) fn unify_args(&mut self, args: &[Ty], params: &[Ty]) -> Result<(), String> {
        let mark = self.mark();
        let mut unknown: Vec<u32> = Vec::new();
        loop {
            for v in &unknown {
                self.absorb_any(&Ty::Var(*v));
            }
            for (a, p) in args.iter().zip(params) {
                if let Err(e) = self.unify(a, p) {
                    self.rollback(mark);
                    return Err(e);
                }
            }
            let mut lossy = Vec::new();
            for (a, p) in args.iter().zip(params) {
                self.lossy_vars(a, p, &mut lossy);
            }
            if lossy.is_empty() {
                return Ok(());
            }
            let done = self.mark();
            let bound = self.trail[mark..done]
                .iter()
                .filter_map(|s| match s {
                    Step::Bind(v) => Some(*v),
                    Step::Numeric(_) => None,
                })
                .collect::<Vec<_>>();
            // One bound before this call is some other expression's type.
            lossy.retain(|v| bound.contains(v) && !unknown.contains(v));
            if lossy.is_empty() {
                return Ok(());
            }
            self.rollback(mark);
            unknown.extend(lossy);
        }
    }

    /// [`walk`](Infer::walk), reading a record whose row tail turned out to be
    /// a nominal type (or `any`) as that type: the brand a row variable was
    /// instantiated with is not forgotten (#792).
    pub(crate) fn settle(&self, t: &Ty) -> Ty {
        let w = self.walk(t);
        if let Ty::Record(fields, rest) = &w {
            let mut tail = rest.as_ref().map(|r| self.walk(r));
            while let Some(Ty::Record(_, next)) = tail {
                tail = next.map(|r| self.walk(&r));
            }
            match tail {
                Some(brand @ (Ty::Struct(_) | Ty::App(..) | Ty::Any)) => return brand,
                _ => return Ty::Record(fields.clone(), rest.clone()),
            }
        }
        w
    }

    fn clash(a: &Ty, b: &Ty) -> String {
        format!(
            "cannot unify {} with {}",
            super::ty_name(a),
            super::ty_name(b)
        )
    }

    /// Force variable `v`'s binding to `any`, OVERWRITING any existing
    /// binding (#336). Used only by `check_callee`'s self-recursion
    /// assumption: a recursive call site unifies against the assumed
    /// return variable *before* the body's own honesty-rule join (an outer
    /// nil-vs-non-list `if`) can decide the honest answer is `any` — an
    /// ordinary sibling clause (e.g. the non-recursive branch of a
    /// self-recursive nil-on-miss helper) can concretize that variable in
    /// the meantime. `unify(any, v)` alone cannot undo that concretization
    /// (`any` absorbs without binding, so it only stays a no-op once `v` is
    /// already bound). Safe here specifically because `v` is a fresh,
    /// definition-scoped variable with no other consumer relying on its
    /// prior (wrong) binding surviving.
    pub(crate) fn force_any(&mut self, v: u32) {
        self.subst.insert(v, Ty::Any);
    }

    /// Unify two types, extending the substitution so that they become equal,
    /// or returning an error describing the clash. Variables bind (with an
    /// occurs-check); `Any` (the gradual top, #162) absorbs anything without
    /// binding; equal scalars succeed; arrays/lists/pairs/arrows unify
    /// structurally; structs unify by identity; everything else is a mismatch.
    pub(crate) fn unify(&mut self, a: &Ty, b: &Ty) -> Result<(), String> {
        // Fast path: two already-equal scalars (the overwhelmingly common
        // case) unify with no substitution change and no type clone.
        {
            let (ra, rb) = (self.walk_ref(a), self.walk_ref(b));
            if matches!(
                (ra, rb),
                (Ty::Int64, Ty::Int64)
                    | (Ty::Float64, Ty::Float64)
                    | (Ty::Float32, Ty::Float32)
                    | (Ty::Bool, Ty::Bool)
                    | (Ty::Char, Ty::Char)
                    | (Ty::Symbol, Ty::Symbol)
                    | (Ty::Str, Ty::Str)
                    | (Ty::Boxed, Ty::Boxed)
            ) {
                return Ok(());
            }
            // Two equal declared widths unify (issue #821); different ones
            // fall through to the clash below.
            if let (Ty::Sized(a), Ty::Sized(b)) = (ra, rb) {
                return if a == b {
                    Ok(())
                } else {
                    Err(Self::clash(ra, rb))
                };
            }
        }
        let a = self.settle(a);
        let b = self.settle(b);
        match (a, b) {
            (Ty::Var(x), Ty::Var(y)) if x == y => Ok(()),
            (Ty::Any, t) if self.directed => {
                self.absorb_any(&t);
                Ok(())
            }
            // `Any` is absorbing — the operative/`eval` frontier makes no claim
            // and unifies with everything. Checked *before* variable binding so a
            // variable meeting `Any` is left free rather than pinned to `Any`.
            (Ty::Any, _) | (_, Ty::Any) => Ok(()),
            (Ty::Var(x), t) | (t, Ty::Var(x)) => self.bind(x, t),
            (Ty::Int64, Ty::Int64)
            | (Ty::Float64, Ty::Float64)
            | (Ty::Float32, Ty::Float32)
            | (Ty::Bool, Ty::Bool)
            | (Ty::Char, Ty::Char)
            | (Ty::Symbol, Ty::Symbol)
            | (Ty::Str, Ty::Str)
            | (Ty::Boxed, Ty::Boxed) => Ok(()),
            // A declared width unifies only with itself (issue #821); a
            // plain `int64`, a float or a char beside it is a clash.
            (Ty::Sized(a), Ty::Sized(b)) if a == b => Ok(()),
            (Ty::List(ea), Ty::List(eb)) => self.unify(&ea, &eb),
            // An array is mutable: its element type goes both ways.
            (Ty::Array(ea), Ty::Array(eb)) => {
                self.unify(&ea, &eb)?;
                if self.directed && !matches!(self.walk_ref(&eb), Ty::Any) {
                    self.unify(&eb, &ea)?;
                }
                Ok(())
            }
            (Ty::Pair(a1, a2), Ty::Pair(b1, b2)) => {
                self.unify(&a1, &b1)?;
                self.unify(&a2, &b2)
            }
            (Ty::Fn(pa, ra), Ty::Fn(pb, rb)) if pa.len() == pb.len() => {
                for (x, y) in pa.iter().zip(pb.iter()) {
                    self.unify(y, x)?;
                }
                self.unify(&ra, &rb)
            }
            // Sum types: two variants are the same type iff same name; a
            // constructor brand is a member of its variant, so a CIRCLE
            // unifies where a SHAPE is demanded. In checking mode the reverse
            // is an error: a SHAPE need not be a CIRCLE (#792).
            (Ty::Variant(va), Ty::Variant(vb)) if va.name == vb.name => Ok(()),
            (Ty::Variant(vd), Ty::Struct(sd)) if self.directed => Err(format!(
                "a {} may not be a {}",
                vd.name.to_lowercase(),
                sd.name.to_lowercase()
            )),
            (Ty::Struct(sd), Ty::Variant(vd)) | (Ty::Variant(vd), Ty::Struct(sd)) => {
                if vd.ctors.iter().any(|c| *c == sd.name) {
                    Ok(())
                } else {
                    Err(format!(
                        "{} is not a constructor of variant {}",
                        sd.name, vd.name
                    ))
                }
            }
            // Parametric nominals (0.3 HM generics): same name — arguments
            // unify pairwise; a constructor application absorbs into its
            // owning variant's application (both orders), arguments pairwise.
            (Ty::App(da, aa), Ty::App(db, ab)) if da.name == db.name => {
                for (x, y) in aa.iter().zip(ab.iter()) {
                    self.unify(x, y)?;
                }
                Ok(())
            }
            (Ty::App(da, aa), Ty::App(db, ab))
                if self.directed && da.variant.as_deref() != Some(db.name.as_str()) =>
            {
                Err(Self::clash(&Ty::App(da, aa), &Ty::App(db, ab)))
            }
            (Ty::App(da, aa), Ty::App(db, ab)) => {
                let (ctor, cargs, var, vargs) = if da.variant.as_deref() == Some(db.name.as_str()) {
                    (da, aa, db, ab)
                } else if db.variant.as_deref() == Some(da.name.as_str()) {
                    (db, ab, da, aa)
                } else if da.variant.is_some() && da.variant == db.variant {
                    // SIBLING constructors of one variant (e.g. an IF whose
                    // branches build (some x) and (none)): they meet at their
                    // variant — arguments unify pairwise, and the result
                    // absorbs wherever the variant is demanded.
                    (da, aa, db, ab)
                } else {
                    return Err(format!(
                        "cannot unify {} with {}",
                        super::ty_name(&Ty::App(da.clone(), aa.clone())),
                        super::ty_name(&Ty::App(db.clone(), ab.clone()))
                    ));
                };
                let _ = (ctor, var);
                for (x, y) in cargs.iter().zip(vargs.iter()) {
                    self.unify(x, y)?;
                }
                Ok(())
            }
            // A parametric record application meets a row: expand its fields
            // with the arguments substituted (re-resolved through the
            // snapshot for recursion). Variants do not row-subsume.
            (Ty::App(d, args), Ty::Record(fields, rest))
            | (Ty::Record(fields, rest), Ty::App(d, args)) => {
                let def = self.resolve_generic(&d);
                if !def.ctors.is_empty() {
                    return Err(format!(
                        "variant {} does not subsume into a record row",
                        def.name
                    ));
                }
                let m: HashMap<u32, Ty> = (0..def.arity as u32).zip(args.iter().cloned()).collect();
                let sfields: Vec<(String, Ty)> = def
                    .fields
                    .iter()
                    .map(|(n, t)| (n.clone(), Self::subst_vars(t, &m)))
                    .collect();
                self.unify_fields_row(&def.name, Ty::App(d, args), &sfields, &fields, &rest)
            }
            // Nominal identity is the NAME (#308): a provisional/stale def and
            // the current def of the same record are the same type, which is
            // what makes recursive field types (self- and forward-references
            // carrying provisional defs) unify with values of the real type.
            (Ty::Struct(sa), Ty::Struct(sb)) if sa.name == sb.name => Ok(()),
            (Ty::Record(fa, ra), Ty::Record(fb, rb)) => self.unify_rows(fa, ra, fb, rb),
            // A nominal struct meets a row (#297 stage 2): the struct IS its
            // closed row of fields plus identity, so it subsumes into any
            // record it structurally satisfies — this is what lets one
            // row-typed function accept every conforming defstruct-typed
            // value while `Foo`/`Bar` with identical fields stay distinct
            // nominally (the Struct/Struct arm above is untouched).
            (Ty::Struct(def), Ty::Record(fields, rest))
            | (Ty::Record(fields, rest), Ty::Struct(def)) => {
                self.unify_struct_row(&def, &fields, &rest)
            }
            (x, y) => Err(format!(
                "cannot unify {} with {}",
                super::ty_name(&x),
                super::ty_name(&y)
            )),
        }
    }

    /// A struct against a record row (#297 stage 2): every record field must
    /// exist on the struct with a unifying type; the struct's remaining
    /// fields form a CLOSED remainder (a struct has nothing beyond its
    /// definition) bound to the record's row tail. A closed record therefore
    /// requires an exact field-set match.
    fn unify_struct_row(
        &mut self,
        def: &std::rc::Rc<super::StructDef>,
        fields: &[(String, Ty)],
        rest: &Option<Box<Ty>>,
    ) -> Result<(), String> {
        // Re-resolve the def by name (#308 recursive records): a recursive
        // field type embeds the provisional def registered before the record's
        // own fields were parsed; the registry snapshot has the finished one.
        let def = self
            .structs
            .as_ref()
            .and_then(|m| m.get(&def.name))
            .cloned()
            .unwrap_or_else(|| def.clone());
        let def = &def;
        let name = def.name.clone();
        let sfields = def.fields.clone();
        self.unify_fields_row(&name, Ty::Struct(def.clone()), &sfields, fields, rest)
    }

    /// The shared half of nominal-into-row subsumption: `sfields` (a struct's
    /// or an instantiated generic's fields) against a record row.
    fn unify_fields_row(
        &mut self,
        name: &str,
        nominal: Ty,
        sfields: &[(String, Ty)],
        fields: &[(String, Ty)],
        rest: &Option<Box<Ty>>,
    ) -> Result<(), String> {
        let (fields, rest) = self.flatten_row(fields.to_vec(), rest.clone());
        for (label, ty) in &fields {
            match sfields.iter().find(|(n, _)| n == label) {
                Some((_, sty)) => self.unify(sty, ty)?,
                None => {
                    return Err(format!(
                        "struct {} has no field {}",
                        name,
                        label.to_lowercase()
                    ));
                }
            }
        }
        let mut remainder: Vec<(String, Ty)> = sfields
            .iter()
            .filter(|(n, _)| !fields.iter().any(|(l, _)| l == n))
            .map(|(n, t)| (n.clone(), t.clone()))
            .collect();
        remainder.sort_by(|a, b| a.0.cmp(&b.0));
        match rest {
            None => {
                if remainder.is_empty() {
                    Ok(())
                } else {
                    Err(format!(
                        "closed record does not mention struct {}'s field {}",
                        name,
                        remainder[0].0.to_lowercase()
                    ))
                }
            }
            Some(tail) => match self.walk(&tail) {
                // The tail keeps the nominal type itself, so the row reads as it
                // from here on (see `settle`).
                Ty::Var(v) if self.directed => self.bind(v, nominal),
                Ty::Var(v) => self.bind(v, Ty::Record(remainder, None)),
                Ty::Record(more, next) => {
                    // Tail already partially resolved: recurse against the
                    // remainder as a synthetic closed struct-row.
                    self.unify_rows(remainder, None, more, next)
                }
                other => Err(format!("malformed record row tail: {other:?}")),
            },
        }
    }

    /// Flatten a record under the substitution: walk a row tail bound to
    /// another record and merge its fields, until the tail is an unbound
    /// variable or absent. Returns the merged fields (sorted) and the tail.
    fn flatten_row(
        &self,
        fields: Vec<(String, Ty)>,
        rest: Option<Box<Ty>>,
    ) -> (Vec<(String, Ty)>, Option<Ty>) {
        let mut fs = fields;
        let mut tail = rest.map(|r| self.walk(&r));
        while let Some(Ty::Record(more, next)) = tail {
            fs.extend(more);
            tail = next.map(|r| self.walk(&r));
        }
        fs.sort_by(|a, b| a.0.cmp(&b.0));
        (fs, tail)
    }

    /// Row unification (Rémy-style, experimental): shared labels unify
    /// pointwise; each side's missing labels must be absorbed by the other
    /// side's row tail, with both remainders sharing one fresh tail so the
    /// "rest" stays a single row. A closed record absorbs nothing.
    fn unify_rows(
        &mut self,
        fa: Vec<(String, Ty)>,
        ra: Option<Box<Ty>>,
        fb: Vec<(String, Ty)>,
        rb: Option<Box<Ty>>,
    ) -> Result<(), String> {
        let (fa, ra) = self.flatten_row(fa, ra);
        let (fb, rb) = self.flatten_row(fb, rb);
        for (label, ta) in &fa {
            if let Some((_, tb)) = fb.iter().find(|(l, _)| l == label) {
                self.unify(ta, tb)?;
            }
        }
        let only_a: Vec<(String, Ty)> = fa
            .iter()
            .filter(|(l, _)| !fb.iter().any(|(m, _)| m == l))
            .cloned()
            .collect();
        let only_b: Vec<(String, Ty)> = fb
            .iter()
            .filter(|(l, _)| !fa.iter().any(|(m, _)| m == l))
            .cloned()
            .collect();
        let missing = |side: &[(String, Ty)]| {
            side.iter()
                .map(|(l, _)| l.to_lowercase())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (ra, rb) {
            (None, None) => {
                if only_a.is_empty() && only_b.is_empty() {
                    Ok(())
                } else {
                    Err(format!(
                        "record fields disagree: {{{}}} vs {{{}}}",
                        missing(&only_a),
                        missing(&only_b)
                    ))
                }
            }
            (Some(Ty::Var(va)), None) => {
                if !only_a.is_empty() {
                    return Err(format!("closed record lacks field(s) {}", missing(&only_a)));
                }
                self.bind(va, Ty::Record(only_b, None))
            }
            (None, Some(Ty::Var(vb))) => {
                if !only_b.is_empty() {
                    return Err(format!("closed record lacks field(s) {}", missing(&only_b)));
                }
                self.bind(vb, Ty::Record(only_a, None))
            }
            (Some(Ty::Var(va)), Some(Ty::Var(vb))) => {
                if va == vb {
                    if only_a.is_empty() && only_b.is_empty() {
                        Ok(())
                    } else {
                        Err("record rows with a shared tail disagree on fields".to_string())
                    }
                } else {
                    let shared = self.fresh();
                    self.bind(va, Ty::Record(only_b, Some(Box::new(shared.clone()))))?;
                    self.bind(vb, Ty::Record(only_a, Some(Box::new(shared))))
                }
            }
            // flatten_row only leaves a Var (or nothing) in tail position.
            (a, b) => Err(format!("malformed record row tail: {a:?} / {b:?}")),
        }
    }

    /// Resolve `t` to a concrete monomorphic **compileable** type under the final
    /// substitution — the codegen gate. Errors on an unresolved variable (no
    /// representation) *or* any checkable-but-not-compileable type (#162), so the
    /// native backend only ever sees the unboxable lattice.
    pub(crate) fn resolve(&self, t: &Ty) -> Result<Ty, String> {
        let w = self.walk_ref(t);
        match w {
            Ty::Var(v) => Err(format!(
                "cannot infer type (ambiguous: type variable ?{v} is unconstrained)"
            )),
            Ty::Int64
            | Ty::Float64
            | Ty::Float32
            | Ty::Bool
            | Ty::Char
            | Ty::Sized(_)
            | Ty::Struct(_)
            | Ty::Boxed => Ok(w.clone()),
            Ty::Array(elem) => Ok(Ty::Array(Box::new(self.resolve(elem)?))),
            // Typed cons lists: compileable only over the scalar halves
            // `is_compileable` admits (the elaborator's `lists` flag decides
            // whether a definition may use them at all).
            Ty::List(elem) => {
                let t = Ty::List(Box::new(self.resolve(elem)?));
                if super::is_compileable(&t) {
                    Ok(t)
                } else {
                    Err(format!("type {} is not compileable", super::ty_name(&t)))
                }
            }
            Ty::Pair(a, b) => {
                let t = Ty::Pair(Box::new(self.resolve(a)?), Box::new(self.resolve(b)?));
                if super::is_compileable(&t) {
                    Ok(t)
                } else {
                    Err(format!("type {} is not compileable", super::ty_name(&t)))
                }
            }
            Ty::Any => Err(format!(
                "type {} is not compileable (write an explicit `boxed` annotation in a defun-typed/declare-typed signature to carry it through typed code opaquely)",
                super::ty_name(w)
            )),
            other => Err(format!("type {} is not compileable", super::ty_name(other))),
        }
    }

    /// Resolve `t` to any concrete **checkable** type (the checker's resolve,
    /// #162), descending into every compound. Only an unresolved variable is an
    /// error (until generalization lands, Stage 2). Unlike [`resolve`], it
    /// accepts the non-compileable types (`List`/`Pair`/`Symbol`/`Str`/`Fn`/
    /// `Any`) — a value can be *well-typed* without having a *compileable* type.
    #[allow(dead_code)] // wired to the checking surface in a later stage (#162)
    pub(crate) fn resolve_checked(&self, t: &Ty) -> Result<Ty, String> {
        match self.walk(t) {
            Ty::Var(v) => Err(format!("cannot infer type (unresolved type variable ?{v})")),
            Ty::Array(e) => Ok(Ty::Array(Box::new(self.resolve_checked(&e)?))),
            Ty::List(e) => Ok(Ty::List(Box::new(self.resolve_checked(&e)?))),
            Ty::Pair(a, b) => Ok(Ty::Pair(
                Box::new(self.resolve_checked(&a)?),
                Box::new(self.resolve_checked(&b)?),
            )),
            Ty::Fn(ps, r) => {
                let mut rps = Vec::with_capacity(ps.len());
                for p in &ps {
                    rps.push(self.resolve_checked(p)?);
                }
                Ok(Ty::Fn(rps, Box::new(self.resolve_checked(&r)?)))
            }
            Ty::Record(fields, rest) => {
                let (fs, tail) = self.flatten_row(fields, rest);
                let mut rfs = Vec::with_capacity(fs.len());
                for (n, ft) in &fs {
                    rfs.push((n.clone(), self.resolve_checked(ft)?));
                }
                // An open row tail is fine on the checking side: the record is
                // well-typed for these fields whatever else it carries.
                Ok(Ty::Record(rfs, tail.map(Box::new)))
            }
            concrete => Ok(concrete),
        }
    }

    /// Deeply apply the substitution, **keeping free variables in place** (no
    /// error). Unlike [`resolve`]/[`resolve_checked`], `zonk` is total — it is
    /// the read-back the checker uses before generalizing a still-polymorphic
    /// type.
    pub(crate) fn zonk(&self, t: &Ty) -> Ty {
        match self.settle(t) {
            Ty::Array(e) => Ty::Array(Box::new(self.zonk(&e))),
            Ty::List(e) => Ty::List(Box::new(self.zonk(&e))),
            Ty::Pair(a, b) => Ty::Pair(Box::new(self.zonk(&a)), Box::new(self.zonk(&b))),
            Ty::Fn(ps, r) => Ty::Fn(
                ps.iter().map(|p| self.zonk(p)).collect(),
                Box::new(self.zonk(&r)),
            ),
            Ty::Record(fields, rest) => {
                let (fs, tail) = self.flatten_row(fields, rest);
                Ty::Record(
                    fs.iter()
                        .map(|(n, ft)| (n.clone(), self.zonk(ft)))
                        .collect(),
                    tail.map(Box::new),
                )
            }
            Ty::App(d, args) => Ty::App(d, args.iter().map(|a| self.zonk(a)).collect()),
            other => other, // scalars, Struct, Symbol, Str, Any, free Var
        }
    }

    /// Collect the free type variables of a (zonked) type, in first-seen order.
    fn free_vars(t: &Ty, out: &mut Vec<u32>) {
        match t {
            Ty::Var(v) => {
                if !out.contains(v) {
                    out.push(*v);
                }
            }
            Ty::Array(e) | Ty::List(e) => Self::free_vars(e, out),
            Ty::Pair(a, b) => {
                Self::free_vars(a, out);
                Self::free_vars(b, out);
            }
            Ty::Fn(ps, r) => {
                for p in ps {
                    Self::free_vars(p, out);
                }
                Self::free_vars(r, out);
            }
            Ty::Record(fields, rest) => {
                for (_, ft) in fields {
                    Self::free_vars(ft, out);
                }
                if let Some(r) = rest {
                    Self::free_vars(r, out);
                }
            }
            Ty::App(_, args) => {
                for a in args {
                    Self::free_vars(a, out);
                }
            }
            _ => {}
        }
    }

    /// Generalize a type into a [`Scheme`], closing over its free variables. The
    /// checker generalizes a function's whole principal type, so there is no
    /// outer environment to subtract.
    pub(crate) fn generalize(&self, t: &Ty) -> Scheme {
        let z = self.zonk(t);
        let mut vars = Vec::new();
        Self::free_vars(&z, &mut vars);
        self.scheme(vars, z)
    }

    fn scheme(&self, vars: Vec<u32>, ty: Ty) -> Scheme {
        let numeric = vars
            .iter()
            .filter(|v| self.numeric.contains(v))
            .copied()
            .collect();
        Scheme { vars, ty, numeric }
    }

    /// Like [`generalize`], but never quantifies a variable reachable from
    /// AVOID (each avoid entry is expanded through the current substitution).
    /// Used when generalizing a callee checked *inside* another check (#308):
    /// variables entangled with the enclosing in-flight function must stay
    /// free monotypes, or instantiation would sever the link.
    pub(crate) fn generalize_avoiding(&self, t: &Ty, avoid: &[u32]) -> Scheme {
        let z = self.zonk(t);
        let mut vars = Vec::new();
        Self::free_vars(&z, &mut vars);
        let mut blocked = Vec::new();
        for v in avoid {
            Self::free_vars(&self.zonk(&Ty::Var(*v)), &mut blocked);
        }
        vars.retain(|v| !blocked.contains(v));
        self.scheme(vars, z)
    }

    /// Instantiate a scheme with fresh variables for each bound variable.
    #[allow(dead_code)] // used by tests; call sites instantiate generalized callees (#162)
    pub(crate) fn instantiate(&mut self, s: &Scheme) -> Ty {
        let mapping: HashMap<u32, Ty> = s.vars.iter().map(|v| (*v, self.fresh())).collect();
        for v in &s.numeric {
            if let Ty::Var(fresh) = mapping[v] {
                self.mark_numeric(fresh);
            }
        }
        Self::subst_vars(&s.ty, &mapping)
    }

    pub(crate) fn subst_vars(t: &Ty, m: &HashMap<u32, Ty>) -> Ty {
        match t {
            Ty::Var(v) => m.get(v).cloned().unwrap_or(Ty::Var(*v)),
            Ty::Array(e) => Ty::Array(Box::new(Self::subst_vars(e, m))),
            Ty::List(e) => Ty::List(Box::new(Self::subst_vars(e, m))),
            Ty::Pair(a, b) => Ty::Pair(
                Box::new(Self::subst_vars(a, m)),
                Box::new(Self::subst_vars(b, m)),
            ),
            Ty::Fn(ps, r) => Ty::Fn(
                ps.iter().map(|p| Self::subst_vars(p, m)).collect(),
                Box::new(Self::subst_vars(r, m)),
            ),
            Ty::App(d, args) => Ty::App(
                d.clone(),
                args.iter().map(|a| Self::subst_vars(a, m)).collect(),
            ),
            Ty::Record(fields, rest) => Ty::Record(
                fields
                    .iter()
                    .map(|(n, ft)| (n.clone(), Self::subst_vars(ft, m)))
                    .collect(),
                rest.as_ref().map(|r| Box::new(Self::subst_vars(r, m))),
            ),
            other => other.clone(),
        }
    }
}

/// Render a [`Scheme`] for display, renaming its bound variables to `a, b, c…`
/// so the printed type is stable and readable (`∀a. (-> (a) a)`).
pub(crate) fn scheme_name(s: &Scheme) -> String {
    let names: HashMap<u32, String> = s
        .vars
        .iter()
        .enumerate()
        .map(|(i, v)| (*v, var_letter(i)))
        .collect();
    let body = ty_name_vars(&s.ty, &names);
    if s.vars.is_empty() {
        body
    } else {
        let bound = s
            .vars
            .iter()
            .map(|v| names[v].clone())
            .collect::<Vec<_>>()
            .join(" ");
        // `(forall (a) (-> (a a) a) (num a))`: `a` is a number.
        let num = if s.numeric.is_empty() {
            String::new()
        } else {
            let of: Vec<String> = s.numeric.iter().map(|v| names[v].clone()).collect();
            format!(" (num {})", of.join(" "))
        };
        format!("(forall ({bound}) {body}{num})")
    }
}

fn var_letter(i: usize) -> String {
    let c = (b'a' + (i % 26) as u8) as char;
    if i < 26 {
        c.to_string()
    } else {
        format!("{c}{}", i / 26)
    }
}

/// Like [`super::ty_name`] but renders variables via the `names` map (for scheme
/// display), falling back to `?v` for any free variable not in the map.
fn ty_name_vars(t: &Ty, names: &HashMap<u32, String>) -> String {
    match t {
        Ty::Var(v) => names.get(v).cloned().unwrap_or_else(|| format!("?{v}")),
        Ty::Array(e) => format!("(array {})", ty_name_vars(e, names)),
        Ty::List(e) => format!("(list {})", ty_name_vars(e, names)),
        Ty::Pair(a, b) => format!(
            "(pair {} {})",
            ty_name_vars(a, names),
            ty_name_vars(b, names)
        ),
        Ty::Fn(ps, r) => {
            let args = ps
                .iter()
                .map(|p| ty_name_vars(p, names))
                .collect::<Vec<_>>()
                .join(" ");
            format!("(-> ({args}) {})", ty_name_vars(r, names))
        }
        Ty::Record(fields, rest) => {
            let fs = fields
                .iter()
                .map(|(n, t)| format!("({} {})", n.to_lowercase(), ty_name_vars(t, names)))
                .collect::<Vec<_>>()
                .join(" ");
            match rest {
                Some(r) => format!("(record ({fs}) {})", ty_name_vars(r, names)),
                None => format!("(record ({fs}))"),
            }
        }
        Ty::App(d, args) => format!(
            "({} {})",
            d.name.to_lowercase(),
            args.iter()
                .map(|a| ty_name_vars(a, names))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        other => super::ty_name(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_variables_are_distinct() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        let b = inf.fresh();
        assert_ne!(a, b);
        assert!(matches!(a, Ty::Var(0)));
        assert!(matches!(b, Ty::Var(1)));
    }

    #[test]
    fn unify_binds_variable_to_scalar() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        inf.unify(&a, &Ty::Int64).unwrap();
        assert_eq!(inf.resolve(&a).unwrap(), Ty::Int64);
    }

    #[test]
    fn unify_propagates_through_a_chain() {
        // a = b, b = c, c = float64  ⇒  all three resolve to float64.
        let mut inf = Infer::new();
        let (a, b, c) = (inf.fresh(), inf.fresh(), inf.fresh());
        inf.unify(&a, &b).unwrap();
        inf.unify(&b, &c).unwrap();
        inf.unify(&c, &Ty::Float64).unwrap();
        assert_eq!(inf.resolve(&a).unwrap(), Ty::Float64);
        assert_eq!(inf.resolve(&b).unwrap(), Ty::Float64);
        assert_eq!(inf.resolve(&c).unwrap(), Ty::Float64);
    }

    #[test]
    fn unify_same_variable_is_noop() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        inf.unify(&a, &a).unwrap();
        assert!(inf.resolve(&a).is_err(), "still unconstrained");
    }

    #[test]
    fn conflicting_unification_is_rejected() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        inf.unify(&a, &Ty::Int64).unwrap();
        let err = inf.unify(&a, &Ty::Float64).unwrap_err();
        assert!(err.contains("cannot unify"), "got: {err}");
    }

    #[test]
    fn scalar_mismatch_is_rejected() {
        let mut inf = Infer::new();
        let err = inf.unify(&Ty::Bool, &Ty::Char).unwrap_err();
        assert!(err.contains("cannot unify"), "got: {err}");
    }

    #[test]
    fn arrays_unify_element_wise() {
        // (array α) ~ (array int64)  ⇒  α = int64.
        let mut inf = Infer::new();
        let a = inf.fresh();
        let arr_a = Ty::Array(Box::new(a.clone()));
        inf.unify(&arr_a, &Ty::Array(Box::new(Ty::Int64))).unwrap();
        assert_eq!(inf.resolve(&a).unwrap(), Ty::Int64);
        assert_eq!(inf.resolve(&arr_a).unwrap(), Ty::Array(Box::new(Ty::Int64)));
    }

    #[test]
    fn array_element_conflict_is_rejected() {
        let mut inf = Infer::new();
        let err = inf
            .unify(
                &Ty::Array(Box::new(Ty::Int64)),
                &Ty::Array(Box::new(Ty::Float64)),
            )
            .unwrap_err();
        assert!(err.contains("cannot unify"), "got: {err}");
    }

    #[test]
    fn occurs_check_rejects_cyclic_array_type() {
        // α ~ (array α) must be rejected (infinite type).
        let mut inf = Infer::new();
        let a = inf.fresh();
        let arr_a = Ty::Array(Box::new(a.clone()));
        let err = inf.unify(&a, &arr_a).unwrap_err();
        assert!(err.contains("occurs-check"), "got: {err}");
    }

    #[test]
    fn occurs_check_is_local() {
        // A scalar never contains a variable.
        let mut inf = Infer::new();
        let a = inf.fresh();
        assert!(!inf.occurs(0, &Ty::Int64));
        // A variable occurs in itself.
        assert!(matches!(a, Ty::Var(0)));
        assert!(inf.occurs(0, &a));
    }

    #[test]
    fn resolve_unconstrained_variable_errors() {
        let inf = {
            let mut inf = Infer::new();
            let _ = inf.fresh();
            inf
        };
        assert!(inf.resolve(&Ty::Var(0)).is_err());
    }

    #[test]
    fn resolve_passes_concrete_through() {
        let inf = Infer::new();
        for t in [Ty::Int64, Ty::Float64, Ty::Bool, Ty::Char] {
            assert_eq!(inf.resolve(&t).unwrap(), t);
        }
    }

    // --- checker type language (#162) --------------------------------------

    #[test]
    fn any_is_absorbing_and_does_not_bind() {
        let mut inf = Infer::new();
        // Any ~ scalar succeeds without constraining anything.
        inf.unify(&Ty::Any, &Ty::Int64).unwrap();
        inf.unify(&Ty::Str, &Ty::Any).unwrap();
        // A variable meeting Any stays free (not pinned to Any), so it can still
        // be constrained to a real type afterwards.
        let a = inf.fresh();
        inf.unify(&a, &Ty::Any).unwrap();
        inf.unify(&a, &Ty::Bool).unwrap();
        assert_eq!(inf.resolve(&a).unwrap(), Ty::Bool);
    }

    #[test]
    fn lists_and_pairs_unify_structurally() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        inf.unify(
            &Ty::List(Box::new(a.clone())),
            &Ty::List(Box::new(Ty::Int64)),
        )
        .unwrap();
        assert_eq!(inf.resolve_checked(&a).unwrap(), Ty::Int64);

        let mut inf = Infer::new();
        let (x, y) = (inf.fresh(), inf.fresh());
        inf.unify(
            &Ty::Pair(Box::new(x.clone()), Box::new(y.clone())),
            &Ty::Pair(Box::new(Ty::Symbol), Box::new(Ty::Str)),
        )
        .unwrap();
        assert_eq!(inf.resolve_checked(&x).unwrap(), Ty::Symbol);
        assert_eq!(inf.resolve_checked(&y).unwrap(), Ty::Str);
    }

    #[test]
    fn arrow_types_unify_by_arity_and_components() {
        let mut inf = Infer::new();
        let r = inf.fresh();
        let lhs = Ty::Fn(vec![Ty::Int64], Box::new(r.clone()));
        let rhs = Ty::Fn(vec![Ty::Int64], Box::new(Ty::Bool));
        inf.unify(&lhs, &rhs).unwrap();
        assert_eq!(inf.resolve_checked(&r).unwrap(), Ty::Bool);
        // Arity mismatch is a clash.
        let mut inf = Infer::new();
        assert!(
            inf.unify(
                &Ty::Fn(vec![Ty::Int64], Box::new(Ty::Bool)),
                &Ty::Fn(vec![Ty::Int64, Ty::Int64], Box::new(Ty::Bool)),
            )
            .is_err()
        );
    }

    #[test]
    fn occurs_check_rejects_cyclic_list_and_pair() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        assert!(
            inf.unify(&a, &Ty::List(Box::new(a.clone())))
                .unwrap_err()
                .contains("occurs-check")
        );
        let mut inf = Infer::new();
        let b = inf.fresh();
        assert!(
            inf.unify(&b, &Ty::Pair(Box::new(Ty::Int64), Box::new(b.clone())))
                .is_err()
        );
    }

    #[test]
    fn compileable_resolve_accepts_scalar_lists_and_pairs() {
        let inf = Infer::new();
        for t in [
            Ty::List(Box::new(Ty::Int64)),
            Ty::List(Box::new(Ty::Float64)),
            Ty::Pair(Box::new(Ty::Int64), Box::new(Ty::Int64)),
            Ty::Pair(
                Box::new(Ty::List(Box::new(Ty::Int64))),
                Box::new(Ty::List(Box::new(Ty::Int64))),
            ),
        ] {
            assert_eq!(inf.resolve(&t), Ok(t.clone()));
        }
    }

    #[test]
    fn compileable_resolve_rejects_checkable_only_types() {
        let inf = Infer::new();
        // resolve (codegen gate) rejects non-compileable types...
        for t in [
            Ty::Symbol,
            Ty::Str,
            // Typed cons lists compile only over scalar elements.
            Ty::List(Box::new(Ty::Bool)),
            Ty::List(Box::new(Ty::Symbol)),
            Ty::Pair(Box::new(Ty::Int64), Box::new(Ty::Str)),
            Ty::Any,
        ] {
            assert!(inf.resolve(&t).is_err(), "resolve should reject {t:?}");
            // ...but resolve_checked accepts them.
            assert!(
                inf.resolve_checked(&t).is_ok(),
                "resolve_checked should accept {t:?}"
            );
        }
    }

    #[test]
    fn generalize_closes_over_free_variables() {
        // `id : α -> α` generalizes to `∀α. α -> α` (one bound var).
        let mut inf = Infer::new();
        let a = inf.fresh();
        let id_ty = Ty::Fn(vec![a.clone()], Box::new(a.clone()));
        let sch = inf.generalize(&id_ty);
        assert_eq!(sch.vars.len(), 1);
        assert_eq!(scheme_name(&sch), "(forall (a) (-> (a) a))");
    }

    #[test]
    fn instantiate_gives_fresh_independent_copies() {
        let mut inf = Infer::new();
        let a = inf.fresh();
        let sch = inf.generalize(&Ty::Fn(vec![a.clone()], Box::new(a)));
        let i1 = inf.instantiate(&sch);
        let i2 = inf.instantiate(&sch);
        // Two instantiations use distinct variables: constraining one does not
        // constrain the other (let-polymorphism).
        if let (Ty::Fn(p1, _), Ty::Fn(p2, _)) = (&i1, &i2) {
            inf.unify(&p1[0], &Ty::Int64).unwrap();
            inf.unify(&p2[0], &Ty::Bool).unwrap();
            assert_eq!(inf.resolve(&p1[0]).unwrap(), Ty::Int64);
            assert_eq!(inf.resolve(&p2[0]).unwrap(), Ty::Bool);
        } else {
            panic!("expected arrow types");
        }
    }

    #[test]
    fn monomorphic_type_generalizes_to_itself() {
        let inf = Infer::new();
        let sch = inf.generalize(&Ty::Fn(vec![Ty::Int64], Box::new(Ty::Int64)));
        assert!(sch.vars.is_empty());
        assert_eq!(scheme_name(&sch), "(-> (int64) int64)");
    }

    #[test]
    fn zonk_keeps_free_vars_but_resolves_bound() {
        let mut inf = Infer::new();
        let (a, b) = (inf.fresh(), inf.fresh());
        inf.unify(&a, &Ty::Int64).unwrap(); // a := int64, b free
        let z = inf.zonk(&Ty::Pair(Box::new(a), Box::new(b.clone())));
        assert_eq!(z, Ty::Pair(Box::new(Ty::Int64), Box::new(b)));
    }

    #[test]
    fn is_compileable_partitions_the_lattice() {
        use super::super::{StructDef, is_compileable};
        use std::rc::Rc;
        assert!(is_compileable(&Ty::Int64));
        assert!(is_compileable(&Ty::Array(Box::new(Ty::Char))));
        assert!(is_compileable(&Ty::Struct(Rc::new(StructDef {
            name: "P".into(),
            fields: vec![("X".into(), Ty::Int64)],
        }))));
        assert!(is_compileable(&Ty::List(Box::new(Ty::Int64))));
        assert!(!is_compileable(&Ty::List(Box::new(Ty::Bool))));
        assert!(!is_compileable(&Ty::List(Box::new(Ty::List(Box::new(
            Ty::Int64
        ))))));
        assert!(!is_compileable(&Ty::Symbol));
        assert!(!is_compileable(&Ty::Any));
        assert!(!is_compileable(&Ty::Var(0)));
        // An array of a non-compileable element is not compileable.
        assert!(!is_compileable(&Ty::Array(Box::new(Ty::Symbol))));
    }
}
