use super::infer::Widen;
use super::*;
// ---------------------------------------------------------------------------
// Elaboration = lowering + monomorphic type checking, in one pass.
// ---------------------------------------------------------------------------

pub(super) type Scope = Vec<(String, Ty)>;

/// Source of a callee's current lambda for on-demand call-site checking
/// (#308) — backed by the environment in checker entry points. The lambda
/// itself (not a copy of its parts) is returned so its identity can
/// fingerprint a cached derivation (#702); [`lambda_parts`] gives the
/// (params, body forms) the checker reads.
pub(super) type CalleeSource<'a> = &'a dyn Fn(&str) -> Callee;

/// What the checker may know about the value a call head names.
#[derive(Clone, Debug)]
pub enum Callee {
    /// A lambda: its scheme can be derived from its body.
    Lambda(crate::Shared<crate::Lambda>),
    /// A macro, fexpr or `vau` operative: its operands are not code evaluated
    /// once in the caller's scope, so they say nothing about types (#775,
    /// #793).
    Operative,
    /// Anything else (unbound, a builtin, a native membrane, data).
    Other,
}

impl Callee {
    fn lambda(&self) -> Option<&crate::Lambda> {
        match self {
            Callee::Lambda(l) => Some(l),
            _ => None,
        }
    }

    /// Identity key for the per-run memo of dependency checks.
    fn key(&self) -> usize {
        match self {
            Callee::Lambda(l) => crate::Shared::as_ptr(l) as usize,
            Callee::Operative => 1,
            Callee::Other => 0,
        }
    }

    fn same(&self, other: &Callee) -> bool {
        match (self, other) {
            (Callee::Lambda(a), Callee::Lambda(b)) => crate::Shared::ptr_eq(a, b),
            (Callee::Operative, Callee::Operative) | (Callee::Other, Callee::Other) => true,
            _ => false,
        }
    }
}

/// The (params, body forms) of `lam` the checker derives a scheme from, or
/// `None` when it has none (a `&rest` parameter, or an empty body).
pub(super) fn lambda_parts(lam: &crate::Lambda) -> Option<(Vec<String>, Vec<LispVal>)> {
    if lam.rest_param.is_some() {
        return None;
    }
    let body_forms: Vec<LispVal> = match lam.body.as_ref() {
        LispVal::Cons(c) if matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "PROGN") => {
            let mut out = Vec::new();
            let mut cur = &c.cdr;
            while let LispVal::Cons(cell) = cur {
                out.push(cell.car.clone());
                cur = &cell.cdr;
            }
            out
        }
        other => vec![other.clone()],
    };
    if body_forms.is_empty() {
        return None;
    }
    Some((lam.params.clone(), body_forms))
}

/// One name a derivation depended on, and what it read for it.
pub(super) type Dep = (String, DepFp);

/// What a derivation read for one callee name (#702).
#[derive(Clone, Debug)]
pub(super) enum DepFp {
    /// The resolver's answer. A lambda is revalidated by pointer identity.
    Callee(Callee),
    /// A typed function, declared scheme or protocol of that name. Not
    /// revalidated: the registry drops every entry naming it when any of
    /// those changes (`Jit::forget_dependents`).
    Registry,
}

/// A callee scheme derived through the resolver, kept across checker runs
/// (#702). Valid while the registry is at `world` and every dep still
/// resolves to the same lambda; see [`DeriveTrack`].
#[derive(Clone, Debug)]
pub(super) struct CachedScheme {
    pub(super) scheme: Option<infer::Scheme>,
    pub(super) deps: Rc<[Dep]>,
    pub(super) world: u64,
}

/// The cross-run store of [`CachedScheme`]s, indexed by dependency so a
/// change to one name drops only the entries that read it. The index is
/// exact (each entry is listed once under each of its deps), and an entry
/// found invalid is removed, so the store holds at most one entry per
/// derived name.
#[derive(Debug, Default)]
pub(super) struct SchemeCache {
    entries: HashMap<String, CachedScheme>,
    by_dep: HashMap<String, std::collections::BTreeSet<String>>,
}

impl SchemeCache {
    fn insert(&mut self, name: &str, entry: CachedScheme) {
        self.remove(name);
        for (d, _) in entry.deps.iter() {
            self.by_dep
                .entry(d.clone())
                .or_default()
                .insert(name.to_string());
        }
        self.entries.insert(name.to_string(), entry);
    }

    /// Drop the entry for `name`, if any, and its index registrations.
    fn remove(&mut self, name: &str) {
        if let Some(old) = self.entries.remove(name) {
            for (d, _) in old.deps.iter() {
                if let Some(keys) = self.by_dep.get_mut(d) {
                    keys.remove(name);
                    if keys.is_empty() {
                        self.by_dep.remove(d);
                    }
                }
            }
        }
    }

    /// Drop every entry that read `name`.
    pub(super) fn forget(&mut self, name: &str) {
        if let Some(keys) = self.by_dep.get(name).cloned() {
            for k in keys {
                self.remove(&k);
            }
        }
    }

    /// Drop every entry (a registry change every derivation may read).
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.by_dep.clear();
    }
}

/// One callee derivation in flight: the names it resolved, and whether it
/// read anything that depends on the enclosing context (an enclosing
/// callee's in-flight assumption, or the top-level function's placeholder).
struct Frame {
    own: String,
    deps: HashMap<String, DepFp>,
    tainted: bool,
}

/// Cross-run caching of derived callee schemes (#702). Without it every
/// `defun` re-derived the scheme of every transitive untyped callee from
/// its body, which was most of stdlib load time.
///
/// A derived scheme is a function of (a) the typed registry, (b) the
/// lambdas the resolver returned for every name it was asked about, and
/// (c) the in-flight context: assumptions of enclosing callees and the
/// placeholder of the function being checked. A result is stored only when
/// it read nothing of (c) and its scheme is closed (every variable
/// quantified), so it is independent of the run that produced it. It is
/// reused only when (a) is unchanged (`world`, bumped by every registry
/// mutation), each name in (b) still resolves to the identical lambda, and
/// none of those names is in flight now (an assumption, or the function
/// being checked), so a fresh derivation would read the same inputs.
pub(super) struct DeriveTrack<'a> {
    pub(super) cache: &'a RefCell<SchemeCache>,
    pub(super) world: u64,
    /// The function being checked, and its placeholder registry id.
    pub(super) top: &'a str,
    pub(super) top_id: usize,
    frames: RefCell<Vec<Frame>>,
    /// In-run deps of each `derived` memo entry; `None` when it was tainted.
    meta: RefCell<HashMap<String, Option<Rc<[Dep]>>>>,
    /// In-run memo of dep checks: whether `name` resolves now to the lambda
    /// a cached entry recorded, keyed by (name, recorded lambda address).
    seen: RefCell<HashMap<(String, usize), bool>>,
}

impl<'a> DeriveTrack<'a> {
    pub(super) fn new(
        cache: &'a RefCell<SchemeCache>,
        world: u64,
        top: &'a str,
        top_id: usize,
    ) -> Self {
        DeriveTrack {
            cache,
            world,
            top,
            top_id,
            frames: RefCell::new(Vec::new()),
            meta: RefCell::new(HashMap::default()),
            seen: RefCell::new(HashMap::default()),
        }
    }

    fn taint_all(&self) {
        for f in self.frames.borrow_mut().iter_mut() {
            f.tainted = true;
        }
    }

    /// An in-flight assumption for `name` was read: every derivation nested
    /// inside `name`'s own depends on that context. `name`'s own frame does
    /// not (its self-assumption is part of any fresh derivation of it).
    fn taint_above(&self, name: &str) {
        let mut frames = self.frames.borrow_mut();
        match frames.iter().rposition(|f| f.own == name) {
            Some(i) => {
                for f in frames[i + 1..].iter_mut() {
                    f.tainted = true;
                }
            }
            None => {
                for f in frames.iter_mut() {
                    f.tainted = true;
                }
            }
        }
    }

    /// Merge `deps` into the innermost frame. Outer frames receive them
    /// when that frame finishes (its deps are merged on pop), so each
    /// resolver answer is recorded once per frame.
    fn add_deps(&self, deps: &[Dep]) {
        if let Some(f) = self.frames.borrow_mut().last_mut() {
            for (d, fp) in deps {
                f.deps.entry(d.clone()).or_insert_with(|| fp.clone());
            }
        }
    }
}

/// Elaboration context: read-only access to the signatures of all registered
/// functions, so call sites can be type-checked (and self/forward references
/// resolved) while a body is being elaborated.
pub(super) struct Cx<'a> {
    pub(super) funcs: &'a [Rc<TypedFn>],
    pub(super) by_name: &'a HashMap<String, usize>,
    /// Typed host intrinsics (#430): known typed callees with no registry id.
    pub(super) hosts: &'a HashMap<String, Rc<super::host::HostFn>>,
    pub(super) structs: &'a HashMap<String, Rc<StructDef>>,
    /// Parametric nominals (0.3 HM generics), for construction rules.
    pub(super) generics: &'a HashMap<String, Rc<GenericDef>>,
    /// Declared sum types, for the `variant-case` eliminator rule (#350):
    /// the scrutinee unifies with a clause ctor's OWNING variant, found here.
    pub(super) variants: &'a HashMap<String, Rc<VariantDef>>,
    /// Declared schemes (experimental rows): axioms from `declare-type!`,
    /// consulted by the checker for callees the typed registry doesn't know.
    pub(super) declared: &'a HashMap<String, infer::Scheme>,
    /// Protocol instance schemes (0.3): multiple per name, selected by the
    /// dispatch argument's inferred shape.
    pub(super) protocols: &'a HashMap<String, Vec<infer::Scheme>>,
    /// Which argument position a protocol dispatches on (absent = 0).
    /// Fn-first protocols like `map` dispatch on position 1.
    pub(super) protocol_dispatch: &'a HashMap<String, usize>,
    /// The inference state for this definition: fresh variables + substitution
    /// (issue #135). Held behind a `RefCell` so the elaboration methods keep
    /// their `&self` signatures while still threading one shared substitution.
    pub(super) infer: RefCell<Infer>,
    /// Checker mode (#162): when set, elaboration types the *full* checkable
    /// lattice (lists, pairs, symbols, strings) and degrades an unknown/untyped
    /// call to `Any` (the gradual frontier) instead of rejecting it. The produced
    /// [`Core`] is *not* used (the checker never compiles), only the types are.
    /// When unset (the codegen path), behavior is unchanged: every type must be
    /// compileable and unknown calls are errors.
    pub(super) checking: bool,
    /// Call-site consultation of INFERRED schemes (#308): resolves an unknown
    /// callee that is a plain lambda to its (params, body) so its scheme can
    /// be derived on demand instead of degrading the call to `Any`. `None` in
    /// codegen mode and in contexts with no environment access.
    pub(super) resolver: Option<CalleeSource<'a>>,
    /// Per-run memo of schemes derived through `resolver`. `None` records a
    /// callee that could not be derived (variadic, failed its own check, not
    /// a lambda) so it is not re-attempted; such calls stay gradual — the
    /// callee's own error is reported at its own definition, not here.
    pub(super) derived: RefCell<HashMap<String, Option<infer::Scheme>>>,
    /// Monotype arrow assumptions for callees currently being checked
    /// up-stack (self/mutual recursion), consulted before re-entering the
    /// resolver so cycles terminate.
    pub(super) assumptions: RefCell<HashMap<String, Ty>>,
    /// Type-variable ids of enclosing in-flight checks. A nested callee's
    /// scheme is generalized *avoiding* these — see
    /// [`Infer::generalize_avoiding`].
    pub(super) avoid_gen: RefCell<Vec<u32>>,
    /// Cross-run scheme cache for resolver-derived callees (#702); `None`
    /// where the caller does not keep one.
    pub(super) track: Option<DeriveTrack<'a>>,
    /// Typed cons lists (issue: typed cons transform): whether this codegen
    /// elaboration may build and take apart `(list T)`/`(pair A B)` values.
    /// Set only for `defun-typed`, so plain `defun`/`defun*` auto-compilation
    /// never changes tier because of it.
    pub(super) lists: bool,
    /// Slots proven to hold a non-empty list at the current point: the else
    /// branch of `(if (null x) ...)` that never assigns `x`. `car` compiles
    /// only on one of these (the interpreter's `(car nil)` is `NIL`, which a
    /// typed element cannot hold).
    pub(super) nonempty: RefCell<Vec<(usize, bool)>>,
    /// Checking mode (#792): slots found to receive a value their type does
    /// not cover (`setq`), or that code the checker cannot read may assign
    /// (`eval`, an operative). The form that binds the slot is then checked
    /// again with the variable as `any` ([`Cx::widening`]).
    pub(super) reassigned: RefCell<Vec<usize>>,
    /// The address of each `(make-array n)` form, with its element type.
    pub(super) new_arrays: RefCell<Vec<(usize, Ty)>>,
    /// Checking mode: what earlier attempts at the same code found.
    pub(super) attempts: RefCell<Attempts>,
}

/// Code that binds variables, as a key for what was learned about them.
#[derive(Clone)]
pub(super) enum Site {
    Function(String),
    /// A form, identified by its address; holding it keeps that unique.
    Form(LispVal),
}

impl Site {
    fn form(form: &LispVal) -> Option<Site> {
        matches!(form, LispVal::Cons(_)).then(|| Site::Form(form.clone()))
    }

    fn same(&self, other: &Site) -> bool {
        match (self, other) {
            (Site::Function(a), Site::Function(b)) => a == b,
            (Site::Form(LispVal::Cons(a)), Site::Form(LispVal::Cons(b))) => {
                crate::Shared::ptr_eq(a, b)
            }
            _ => false,
        }
    }
}

/// What the checker found out by checking code more than once (#792). It
/// outlives the attempts, or nested repeats would multiply.
#[derive(Default)]
pub(super) struct Attempts {
    /// The variables that must be `any`, by the code that binds them, and the
    /// parameters among them whose external type must be too; the last entry
    /// for a site counts.
    widened: Vec<(Site, Widened)>,
    /// The policy that accepts a function the default one rejects, or the
    /// default if none does.
    policy: HashMap<String, Widen>,
    /// Parameters, by function and position, that a call from within the
    /// function gave an unknown value although their type is specific.
    open: Vec<(String, usize)>,
    /// The memoized schemes that depend on a check in flight, oldest first.
    tainted: Vec<String>,
}

type Widened = (Vec<usize>, Vec<usize>);

impl Attempts {
    fn widened(&self, site: Option<&Site>) -> Widened {
        site.and_then(|s| self.widened.iter().rev().find(|(t, _)| s.same(t)))
            .map(|(_, w)| w.clone())
            .unwrap_or_default()
    }
}

/// Issue #476: a `boxed` handle is inert cargo — the only operations that
/// may look inside one are the boxed intrinsics (`equal`, `hash-code`,
/// `fetch`/`store`/`array-length*`). Arithmetic and ordering comparison are
/// meaningless on a handle word (it is a root-table index, not a number),
/// and critically: two DISTINCT handles can denote the SAME underlying
/// object (aliasing, `Ty::Boxed`'s own doc comment), so comparing handle
/// words with `Core::Cmp` would be outright wrong, not merely disallowed —
/// no `Core::Cmp` node may ever be elaborated at boxed type. This message is
/// shared by every arithmetic/comparison elaborator so the guard reads
/// identically everywhere it fires.
pub(super) const BOXED_ARITH_CMP_MSG: &str =
    "boxed values support only movement, equal, hash-code, and general-array access";

impl Cx<'_> {
    /// A fresh type variable from this definition's inference state.
    fn fresh(&self) -> Ty {
        self.infer.borrow_mut().fresh()
    }

    /// Reject an operand whose WALKED type is already known to be `boxed`
    /// (issue #476). Used by every arithmetic/comparison elaborator, in both
    /// checker and codegen mode, so a boxed operand is refused uniformly —
    /// and, for comparison, so no `Core::Cmp` node is ever built over it.
    fn reject_boxed_arith_cmp(&self, t: &Ty) -> Result<(), String> {
        if self.walk_with(t, |w| matches!(w, Ty::Boxed)) {
            return Err(BOXED_ARITH_CMP_MSG.to_string());
        }
        Ok(())
    }

    /// An integer LITERAL in source (issue #530): the only int form that may
    /// be coerced to `float64`. There is no general int→float subtyping — an
    /// int-typed variable or expression is never coerced.
    fn int_literal(form: &LispVal) -> Option<i64> {
        match form {
            LispVal::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Is `t` already known to be a float — `float64` or `float32` — under
    /// the substitution?
    fn is_float(&self, t: &Ty) -> bool {
        self.walk_with(t, |w| matches!(w, Ty::Float64 | Ty::Float32))
    }

    /// The declared width of a resolved type, when it is a sized integer
    /// (issue #821).
    fn sized_ty(&self, t: &Ty) -> Option<crate::sized::IntTy> {
        self.walk_with(t, |w| match w {
            Ty::Sized(s) => Some(*s),
            _ => None,
        })
    }

    /// An integer literal beside a sized operand takes its type (issue #821);
    /// out of range is a definition-time error, exactly like a sized literal
    /// in source.
    fn check_sized_lit(&self, t: crate::sized::IntTy, n: i64, op: &str) -> Result<(), String> {
        if t.contains(i128::from(n)) {
            Ok(())
        } else {
            Err(format!(
                "`{op}`: integer literal {n} is out of range for {} ({}..={})",
                t.suffix(),
                t.min(),
                t.max()
            ))
        }
    }

    /// The Core kind of a sized type's word (issue #821): `u64` has its own
    /// unsigned kind; the widths up to 32 bits ride the int64 word, whose
    /// payload is the value sign- or zero-extended.
    fn sized_kind(t: crate::sized::IntTy) -> NumKind {
        if t == crate::sized::IntTy::U64 {
            NumKind::U64
        } else {
            NumKind::I
        }
    }

    /// Wrap a fold step of a ≤32-bit sized operation in `Core::Narrow`
    /// (issue #821): the int64 op ran on the payloads, and narrowing back
    /// sets OVERFLOW exactly when the step left the type's range — the
    /// interpreter's per-step wrap. `u64` needs no narrowing: its word
    /// already is the value.
    fn narrow_sized(t: crate::sized::IntTy, c: Core) -> Core {
        if t == crate::sized::IntTy::U64 {
            c
        } else {
            Core::Narrow(t, Box::new(c))
        }
    }

    /// Integer literal `n` as a constant of float type `ft` (issue #530 /
    /// #425): `n as f64` for float64, `n as f32` for float32 — exactly the
    /// conversion the evaluator's contagion applies to an integer operand.
    fn float_lit(ft: &Ty, n: i64) -> Core {
        match ft {
            Ty::Float32 => Core::LitI(from_f32(n as f32) as i64),
            _ => Core::LitF(n as f64),
        }
    }

    /// Ground types that can never be a list: a `cons` onto one of these
    /// is a dotted pair, not a list extension.
    fn known_non_list(w: &Ty) -> bool {
        matches!(
            w,
            Ty::Int64
                | Ty::Float64
                | Ty::Float32
                | Ty::Bool
                | Ty::Char
                | Ty::Sized(_)
                | Ty::Str
                | Ty::Symbol
                | Ty::Array(_)
                | Ty::Struct(_)
                | Ty::Variant(_)
                | Ty::Fn(_, _)
                | Ty::Record(_, _)
                | Ty::Pair(_, _)
        )
    }
    /// Unify two types, extending the substitution (or report the clash).
    pub(super) fn unify(&self, a: &Ty, b: &Ty) -> Result<(), String> {
        self.infer.borrow_mut().unify(a, b)
    }
    /// The type of a value that has one of two types ([`Infer::join`]).
    fn join(&self, a: &Ty, b: &Ty) -> Result<Ty, String> {
        self.infer.borrow_mut().join(a, b)
    }

    /// Pass arguments of types `args` to parameters of types `params`. If a
    /// type variable met one constructor of a variant and then its sibling,
    /// all constructors are read as their variant instead.
    fn pass_args(&self, name: &str, args: &[Ty], params: &[Ty]) -> Result<(), String> {
        let mut inf = self.infer.borrow_mut();
        let Err(e) = inf.unify_args(args, params) else {
            return Ok(());
        };
        let wide: Vec<Ty> = args.iter().map(|a| inf.widen_deep(a)).collect();
        inf.unify_args(&wide, params)
            .map_err(|_| format!("in call to `{name}`: {e}"))
    }

    /// [`Cx::pass_args`] of the argument forms `args`.
    fn elab_args(
        &self,
        name: &str,
        args: &[LispVal],
        params: &[Ty],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(), String> {
        let mut tys = Vec::with_capacity(args.len());
        for a in args {
            tys.push(self.elab(a, scope, max)?.1);
        }
        self.pass_args(name, &tys, params)
    }

    /// [`Cx::elab_args`] for a call of `name`, a function that is being checked.
    /// An unknown value passed for a parameter of a specific type makes that
    /// parameter `any`: the function is then checked again ([`Cx::widening`]).
    fn elab_recursive_args(
        &self,
        name: &str,
        args: &[LispVal],
        params: &[Ty],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(), String> {
        let mut tys = Vec::with_capacity(args.len());
        for a in args {
            tys.push(self.elab(a, scope, max)?.1);
        }
        self.pass_args(name, &tys, params)?;
        let inf = self.infer.borrow();
        for (i, (a, p)) in tys.iter().zip(params).enumerate() {
            if inf.loses_any(a, p) {
                self.attempts.borrow_mut().open.push((name.to_string(), i));
            }
        }
        Ok(())
    }

    /// Read a type's current representative under the substitution (for
    /// diagnostics; may still be a variable).
    pub(super) fn walk(&self, t: &Ty) -> Ty {
        self.infer.borrow().walk(t)
    }
    /// Test the representative of `t` against `f` without cloning it.
    pub(super) fn walk_with<R>(&self, t: &Ty, f: impl FnOnce(&Ty) -> R) -> R {
        let inf = self.infer.borrow();
        f(inf.walk_ref(t))
    }
    /// Resolve a type to a concrete type, erroring if it is still ambiguous.
    pub(super) fn resolve(&self, t: &Ty) -> Result<Ty, String> {
        self.infer.borrow().resolve(t)
    }

    fn elab(
        &self,
        form: &LispVal,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        match form {
            LispVal::Number(n) => Ok((Core::LitI(*n), Ty::Int64)),
            // A sized literal is its type (issue #821): the payload word of
            // `as_sized`, which is the value sign- or zero-extended to 64
            // bits (for `u64` its bits).
            LispVal::Sized(v) => Ok((Core::LitI(v.value()), Ty::Sized(v.ty()))),
            LispVal::U64(v) => Ok((Core::LitI(*v as i64), Ty::Sized(crate::sized::IntTy::U64))),
            LispVal::Float(f) => Ok((Core::LitF(*f), Ty::Float64)),
            // A float32 literal is its word: the `f32` bits in the low half.
            LispVal::Float32(f) => Ok((Core::LitI(from_f32(*f) as i64), Ty::Float32)),
            LispVal::Symbol(s) => {
                let name = &s.borrow().name;
                if name == "TRUE" {
                    return Ok((Core::LitI(1), Ty::Bool));
                }
                if name == "FALSE" {
                    return Ok((Core::LitI(0), Ty::Bool));
                }
                match scope.iter().rposition(|(n, _)| n == name) {
                    Some(slot) => Ok((Core::Var(slot), scope[slot].1.clone())),
                    // `t` is the canonical true (#505): a checker-mode `bool`,
                    // the same type a comparison or predicate produces, so a
                    // `t`/`nil` function types as `bool` instead of letting an
                    // absorbing `Any` vanish into a quantified return.
                    None if self.checking && name == "T" => Ok((Core::LitI(1), Ty::Bool)),
                    // A free symbol in checker mode is some global we don't track
                    // — the gradual frontier (`Any`). The codegen path rejects it.
                    None if self.checking => {
                        // `eval` as a value may be called, and it runs in the
                        // caller's scope (#792).
                        if name == "EVAL" {
                            self.may_assign_any(scope);
                        }
                        Ok((Core::LitI(0), Ty::Any))
                    }
                    None => Err(format!("unbound variable: {name}")),
                }
            }
            // Checker-only literals (#162): a boxed string is `string`, `nil`/`()`
            // is an empty list of some element type. The codegen path rejects them.
            LispVal::String(_) if self.checking => Ok((Core::LitI(0), Ty::Str)),
            LispVal::Char(_) if self.checking => Ok((Core::LitI(0), Ty::Char)),
            LispVal::Nil if self.checking => Ok((Core::LitI(0), Ty::List(Box::new(self.fresh())))),
            // Typed cons lists: `NIL` is the empty list, word 0.
            LispVal::Nil if self.lists => Ok((Core::LitI(0), Ty::List(Box::new(self.fresh())))),
            LispVal::Cons(_) => {
                let items = list_to_vec(form);
                let head = match items.first() {
                    Some(LispVal::Symbol(s)) => unaliased_head(&s.borrow().name),
                    // `((lambda (x) ...) a)` and other computed operators: the
                    // callee's type is not tracked, so the call is gradual.
                    Some(_) if self.checking => {
                        for part in &items {
                            self.elab(part, scope, max)?;
                        }
                        return Ok((Core::LitI(0), Ty::Any));
                    }
                    _ => return Err("typed core: call head must be a symbol".to_string()),
                };
                let args = &items[1..];
                // Small numeric predicates/successors lower to their Core
                // equivalent before dispatch (#427), in both modes.
                if let Some(d) = lower_small_numeric(&head, args) {
                    return self.elab(&d, scope, max);
                }
                match head.as_str() {
                    // `quotient` is the evaluator's classic name for `/` (the
                    // same builtin); `remainder`/`rem` are its truncated
                    // remainder (#522).
                    "+" | "-" | "*" | "/" | "QUOTIENT" | "MOD" | "REMAINDER" | "REM" => {
                        self.elab_bin(&head, args, scope, max)
                    }
                    "<" | ">" | "<=" | ">=" | "=" | "/=" => self.elab_cmp(&head, args, scope, max),
                    "NOT" => self.elab_not(args, scope, max),
                    "AND" | "OR" => self.elab_logic(&head, args, scope, max),
                    "IF" => self.elab_if(args, scope, max),
                    // `let`/`progn` compile natively (issue: "fix the language"):
                    // `elab_let` emits a real `Core::Let` and `elab_body` a real
                    // `Core::Seq`, the same nodes `LET-TYPED` already lowers, so a
                    // typed body using ordinary `let`/`progn` reaches the native
                    // tier instead of stalling at CHECKED. `LET-TYPED` stays as the
                    // explicit-annotation spelling; it and `LET` share `elab_let`.
                    // `let` binds in parallel, `let*` and `let-typed`
                    // sequentially (#789). `let*` takes only the evaluator's shapes (#522);
                    // see `check_let_star`.
                    "LET" | "LET-TYPED" => self.elab_let(&head, args, false, scope, max),
                    "LET*" => {
                        check_let_star(args)?;
                        self.elab_let("LET*", args, false, scope, max)
                    }
                    "PROGN" => self.elab_body(args, scope, max),
                    // `setq`/`while`/`for` compile natively when they only touch
                    // local slots (params/let-bindings) — codegen-only so
                    // checking (which never runs this Core) keeps whatever
                    // gradual/declared handling these forms already had.
                    "SETQ" if !self.checking => self.elab_setq(args, scope, max),
                    "WHILE" if !self.checking => self.elab_while(args, scope, max),
                    "FOR" if !self.checking => self.elab_for(args, scope, max),
                    // `cond`/`when`/`unless`/`case` compile by desugaring to
                    // nested `if` (#404); see `desugar_branch`.
                    "COND" | "WHEN" | "UNLESS" | "CASE" if !self.checking => {
                        let d = desugar_branch(&head, args, false)?;
                        self.elab(&d, scope, max)
                    }
                    // `dotimes` (a macro in lib/12-control.lisp, #403) is
                    // desugared here to exactly its expansion — `let` + `for`
                    // + optional result `let` — so a defun using it reaches the
                    // native tier like a hand-written `for`.
                    "DOTIMES" if !self.checking => self.elab_dotimes(args, scope, max),
                    "CHAR-CODE" => self.elab_char_code(args, scope, max),
                    "CODE-CHAR" => self.elab_code_char(args, scope, max),
                    "ARRAY" | "MAKE-ARRAY" => {
                        let made = self.elab_array_new(args, false, scope, max)?;
                        self.note_new_array(form, &made.1);
                        Ok(made)
                    }
                    "FETCH" | "AREF" => self.elab_fetch(args, scope, max),
                    "STORE" | "ASET" => self.elab_store(args, scope, max),
                    "ARRAY-LENGTH*" => self.elab_array_len(args, scope, max),
                    // Boxed-handle intrinsics (issue #476 phase 3b/3c):
                    // `equal`/`hash-code` dispatch to `Core::BoxedOp` only
                    // when an operand is boxed; otherwise they fall through
                    // to the same call path they'd have reached with no
                    // dispatch entry at all (see each `elab_*`'s doc comment).
                    "EQUAL" => self.in_place(form, self.elab_equal(args, scope, max)),
                    "HASH-CODE" => self.in_place(form, self.elab_hash_code(args, scope, max)),
                    // Unary float intrinsics ("fix the language"): compile to
                    // native. Codegen-only (`!checking`) so checking keeps the
                    // permissive declared schemes from lib/28-types.lisp (arg
                    // `any`); in codegen the arg must be concrete `float64` or
                    // the function stays interpreted. `sqrt` yields `float64`;
                    // `floor`/`ceiling`/`truncate` yield `int64` (like the
                    // evaluator). `round` and the transcendentals need a libm
                    // trampoline and are handled separately.
                    "SQRT" if !self.checking => {
                        self.elab_funary(FUnOp::Sqrt, Ty::Float64, args, scope, max)
                    }
                    "FLOOR" if !self.checking => {
                        self.elab_funary(FUnOp::Floor, Ty::Int64, args, scope, max)
                    }
                    "CEILING" if !self.checking => {
                        self.elab_funary(FUnOp::Ceil, Ty::Int64, args, scope, max)
                    }
                    "TRUNCATE" if !self.checking => {
                        self.elab_funary(FUnOp::Trunc, Ty::Int64, args, scope, max)
                    }
                    // Transcendentals + half-away `round` via the libm
                    // trampoline (`jit_ftrans`). Same codegen-only gating.
                    "SIN" if !self.checking => {
                        self.elab_funary(FUnOp::Sin, Ty::Float64, args, scope, max)
                    }
                    "COS" if !self.checking => {
                        self.elab_funary(FUnOp::Cos, Ty::Float64, args, scope, max)
                    }
                    "TAN" if !self.checking => {
                        self.elab_funary(FUnOp::Tan, Ty::Float64, args, scope, max)
                    }
                    "EXP" if !self.checking => {
                        self.elab_funary(FUnOp::Exp, Ty::Float64, args, scope, max)
                    }
                    // Natural `log` (1 argument; the 2-argument base form
                    // stays interpreted) and `expt` (#398).
                    "LOG" if !self.checking => {
                        self.elab_funary(FUnOp::Log, Ty::Float64, args, scope, max)
                    }
                    "EXPT" if !self.checking => self.elab_expt(args, scope, max),
                    "ROUND" if !self.checking => {
                        self.elab_funary(FUnOp::Round, Ty::Int64, args, scope, max)
                    }
                    "FLOAT" if !self.checking => self.elab_float(args, scope, max),
                    "FLOAT32" if !self.checking => self.elab_float32(args, scope, max),
                    // Bitwise ops on int64 ("fix the language"): compile to
                    // native. Variadic AND/OR/XOR fold into nested `Bin`s;
                    // `ash` compiles only for a compile-time in-range constant
                    // shift (folded to a left/right shift). Codegen-only so
                    // checking keeps the declared/variadic schemes.
                    "LOGAND" if !self.checking => {
                        self.elab_bitwise(BinOp::BitAnd, -1, args, scope, max)
                    }
                    "LOGIOR" if !self.checking => {
                        self.elab_bitwise(BinOp::BitOr, 0, args, scope, max)
                    }
                    "LOGXOR" if !self.checking => {
                        self.elab_bitwise(BinOp::BitXor, 0, args, scope, max)
                    }
                    "ASH" if !self.checking => self.elab_ash(args, scope, max),
                    // `abs`/`min`/`max` compile by DESUGARING to `if`+comparison
                    // (already-compilable Core), mirroring their Lisp definitions
                    // in lib/05-math.lisp — `(abs x)` = `(if (< x 0) (- x) x)`.
                    // `min`/`max` on int64 are the comparison select
                    // `(if (< a b) a b)` / `(if (> a b) a b)`. On float64 they
                    // implement IEEE 754-2019 `minimum`/`maximum` (NaN
                    // propagates, -0.0 < +0.0; see `float_min_max_step`), which
                    // the evaluator matches. `abs` stays a comparison select, so
                    // `(abs -0.0)` is `+0.0` via `x + 0` (#518). min/max take
                    // any arity >= 1 (#397); every argument is evaluated once
                    // into a temp slot.
                    "ABS" if !self.checking => self.elab_abs(args, scope, max),
                    // The library's `abs` infers as int64 -> int64; an operand
                    // known to be another number keeps its own type.
                    // A compound operand is bound first, so that it is
                    // elaborated once.
                    "ABS" if args.len() == 1 && matches!(args[0], LispVal::Cons(_)) => {
                        let v = synth_symbol("$ABS-ARG");
                        let binding = LispVal::list(vec![v.clone(), args[0].clone()]);
                        let call = LispVal::list(vec![items[0].clone(), v]);
                        let form = vec![LispVal::list(vec![binding]), call];
                        self.elab_let("LET", &form, false, scope, max)
                    }
                    "ABS" if args.len() == 1 => {
                        let t = self.elab(&args[0], scope, max)?.1;
                        let t = self.walk(&t);
                        if matches!(t, Ty::Sized(_) | Ty::Float64 | Ty::Float32) {
                            Ok((Core::LitI(0), t))
                        } else {
                            self.elab_call(&head, args, scope, max)
                        }
                    }
                    "MIN" if !self.checking => {
                        self.elab_min_max_compiled(CmpOp::Lt, args, scope, max)
                    }
                    "MAX" if !self.checking => {
                        self.elab_min_max_compiled(CmpOp::Gt, args, scope, max)
                    }
                    // Elementwise SIMD array ops ("fix the language"):
                    // out-param, wrapping, min-length elementwise `+`/`-`/`*`
                    // over two same-typed arrays. Codegen-only: the element
                    // type must resolve to a concrete int64/float64 or the
                    // whole function stays interpreted (same discipline as
                    // the bitwise/float-intrinsic forms above).
                    "ARRAY-ADD!" if !self.checking => {
                        self.elab_array_map2(BinOp::Add, args, scope, max)
                    }
                    "ARRAY-SUB!" if !self.checking => {
                        self.elab_array_map2(BinOp::Sub, args, scope, max)
                    }
                    "ARRAY-MUL!" if !self.checking => {
                        self.elab_array_map2(BinOp::Mul, args, scope, max)
                    }
                    // The rest of the family (#394): `Core::ArrayOp`.
                    "ARRAY-DIV!" if !self.checking => {
                        self.elab_array_op(ArrOp::Div, args, scope, max)
                    }
                    "ARRAY-SCALE!" if !self.checking => {
                        self.elab_array_op(ArrOp::Scale, args, scope, max)
                    }
                    "ARRAY-FMA!" if !self.checking => {
                        self.elab_array_op(ArrOp::Fma, args, scope, max)
                    }
                    "ARRAY-NEG!" if !self.checking => {
                        self.elab_array_op(ArrOp::Neg, args, scope, max)
                    }
                    // Allocating sugar (#394, from #393): a fresh `out` of
                    // `min(len a, len b)` elements, then the `!` op.
                    "ARRAY-ADD" if !self.checking => {
                        self.elab_array_alloc(BinOp::Add, args, scope, max)
                    }
                    "ARRAY-SUB" if !self.checking => {
                        self.elab_array_alloc(BinOp::Sub, args, scope, max)
                    }
                    "ARRAY-MUL" if !self.checking => {
                        self.elab_array_alloc(BinOp::Mul, args, scope, max)
                    }
                    // SIMD array reductions: int64 wraps; float64 follows
                    // Fortran `SUM` (addition order unspecified — see
                    // `Core::ArraySum`'s doc comment). Codegen-only, same
                    // discipline as the elementwise family above.
                    "ARRAY-SUM" | "ARRAY-DOT" if !self.checking => {
                        let reduced = if head == "ARRAY-SUM" {
                            self.elab_array_sum(args, scope, max)?
                        } else {
                            self.elab_array_dot(args, scope, max)?
                        };
                        self.note_elem(form, &reduced.1);
                        Ok(reduced)
                    }
                    // Checker-only forms (#162): list/pair processing + `quote`/
                    // `cond`/`when` whose `elab_*` emit only a placeholder
                    // `Core::LitI(0)` for type purposes — they typecheck untyped
                    // `defun` bodies but must NOT reach codegen (they would
                    // miscompile to literal 0), so they stay gated on `checking`.
                    // Typed cons lists (defun-typed only): real cells.
                    "CONS" if self.lists => self.in_place(form, self.elab_tcons(args, scope, max)),
                    "CAR" | "FIRST" if self.lists => {
                        self.in_place(form, self.elab_tcar(args, scope, max))
                    }
                    "CDR" | "REST" if self.lists => {
                        self.in_place(form, self.elab_tcdr(args, scope, max))
                    }
                    "NULL" | "ENDP" if self.lists => {
                        self.in_place(form, self.elab_tnull(args, CmpOp::Eq, scope, max))
                    }
                    "CONSP" if self.lists => {
                        self.in_place(form, self.elab_tnull(args, CmpOp::Ne, scope, max))
                    }
                    "QUOTE" if self.lists && matches!(args, [LispVal::Nil]) => {
                        Ok((Core::LitI(0), Ty::List(Box::new(self.fresh()))))
                    }
                    "CONS" if self.checking => self.elab_cons(args, scope, max),
                    "CAR" | "FIRST" if self.checking => self.elab_car(args, scope, max),
                    "CDR" | "REST" if self.checking => self.elab_cdr(args, scope, max),
                    "LIST" if self.checking => self.elab_list(args, scope, max),
                    "NULL" | "NULL?" | "ENDP" if self.checking => self.elab_null(args, scope, max),
                    "RECORD-REF" if self.checking => self.elab_record_ref(args, scope, max),
                    "RECORD-NEW" if self.checking => self.elab_record_new(args, scope, max),
                    "RECORD-WITH" if self.checking => self.elab_record_with(args, scope, max),
                    // Variadic-operator rules (0.3 census): declared schemes
                    // are fixed-arity, so these get native rules like `+`.
                    "APPEND" if self.checking => self.elab_append(args, scope, max),
                    "CONCAT" if self.checking => {
                        self.elab_mono_variadic(args, scope, max, Ty::Str, "concat")
                    }
                    // `logand`/`logior`/`logxor` of a sized operand are that
                    // width in checking mode too — `logand` of `u8` is
                    // `u8`, not int64 (issue #821) — so the types are the
                    // codegen path's; only the Core is a placeholder here.
                    "LOGAND" | "LOGIOR" | "LOGXOR" if self.checking => {
                        let (op, identity) = match head.as_str() {
                            "LOGAND" => (BinOp::BitAnd, -1),
                            "LOGIOR" => (BinOp::BitOr, 0),
                            _ => (BinOp::BitXor, 0),
                        };
                        let (_, t) = self.elab_bitwise(op, identity, args, scope, max)?;
                        Ok((Core::LitI(0), t))
                    }
                    "GCD" | "LCM" if self.checking => {
                        self.elab_mono_variadic(args, scope, max, Ty::Int64, "bitwise/gcd")
                    }
                    "MIN" | "MAX" if self.checking => self.elab_min_max(args, scope, max),
                    "QUOTE" if self.checking => self.elab_quote(args),
                    // #425: a one-argument float intrinsic on a float32 is
                    // float32; on anything else it is the declared
                    // `(-> (any) float64)` of lib/28-types.lisp.
                    "SQRT" | "SIN" | "COS" | "TAN" | "EXP" | "LOG"
                        if self.checking && args.len() == 1 =>
                    {
                        let (_, t) = self.elab(&args[0], scope, max)?;
                        let rt = match self.walk(&t) {
                            Ty::Float32 => Ty::Float32,
                            Ty::Sized(t) => {
                                return Err(format!(
                                    "`{head}` expects a float or an int64, got {}",
                                    t.suffix()
                                ));
                            }
                            _ => Ty::Float64,
                        };
                        Ok((Core::LitI(0), rt))
                    }
                    "COND" if self.checking => self.elab_cond(args, scope, max),
                    "CASE" if self.checking => self.elab_case_check(args, scope, max),
                    "VARIANT-CASE" if self.checking => self.elab_variant_case(args, scope, max),
                    "WHEN" | "UNLESS" if self.checking => self.elab_when(args, scope, max),
                    "SETQ" if self.checking => self.elab_setq_check(args, scope, max),
                    // `to-T`/`wrap-T`/`saturate-T` of an int64 or sized
                    // operand (issue #821), in both modes: codegen emits
                    // `Core::IntConv`, checking yields the result type.
                    _ if parse_int_conv_name(&head).is_some() => {
                        self.elab_int_conv(&head, args, scope, max)
                    }
                    _ if self.checking => match self.elab_scoped_form(&head, args, scope, max)? {
                        Some(res) => Ok(res),
                        None => self.elab_call(&head, args, scope, max),
                    },
                    _ => self.elab_call(&head, args, scope, max),
                }
            }
            other if self.checking => {
                // Any other literal the checker doesn't model is gradually `Any`.
                let _ = other;
                Ok((Core::LitI(0), Ty::Any))
            }
            other => Err(format!("typed core: unsupported literal {other:?}")),
        }
    }

    fn elab_bin(
        &self,
        op: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        // `+` and `*` support 0–N args; `-` requires at least 1 (unary
        // negate, or N-ary left-fold). `/` (alias `QUOTIENT`), `MOD` and
        // `REMAINDER` (alias `REM`, #522) are strictly BINARY in
        // the evaluator (`BuiltinFunc::Divide` in `apply_math_op`,
        // `builtins_core.rs`, and `mod` in `builtins_extra.rs` both reject
        // anything but exactly 2 arguments — no unary reciprocal, no
        // variadic chain division/modulus) and must be rejected at every
        // other arity here too, rather than silently accepted with a
        // made-up unary/N-ary meaning the evaluator doesn't have (issue
        // #209 — the same "checker/compiler disagrees with the evaluator on
        // what's valid" bug class as #202, but in the opposite,
        // over-permissive direction).
        let bop = match op {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "/" | "QUOTIENT" => BinOp::Div,
            "REMAINDER" | "REM" => BinOp::Rem,
            _ => BinOp::Mod,
        };
        if matches!(bop, BinOp::Div | BinOp::Mod | BinOp::Rem) && args.len() != 2 {
            return Err(format!(
                "`{op}` requires exactly 2 arguments, got {}",
                args.len()
            ));
        }
        if matches!(bop, BinOp::Sub) && args.is_empty() {
            return Err(format!("`{op}` requires at least 1 argument"));
        }

        // 0-arg identity: (+ ) = 0, (* ) = 1
        if args.is_empty() {
            let identity: i64 = if matches!(bop, BinOp::Mul) { 1 } else { 0 };
            if self.checking {
                return Ok((Core::LitI(identity), Ty::Int64));
            }
            return Ok((Core::LitI(identity), Ty::Int64));
        }

        // 1-arg: unary identity — (+ x) = x, (* x) = x, (- x) = (- 0 x).
        // (`/`/`MOD`/`REMAINDER` can never reach here: pinned to exactly 2 args above.)
        if args.len() == 1 {
            let (a, ta) = self.elab(&args[0], scope, max)?;
            self.reject_boxed_arith_cmp(&ta)?;
            if self.checking {
                return self.numeric_result(op, &[ta], false);
            }
            if matches!(bop, BinOp::Sub) {
                // negate: (- x) => (zero - x), where `zero` is `0` for int64
                // and `-0.0` for float64. `-0.0 - x` is IEEE negation for
                // every x (`0.0 - 0.0` would turn `(- 0.0)` into `+0.0`; the
                // evaluator gives `-0.0`). A sized operand negates on its
                // payload word (`0` for both kinds) and narrows back (#821).
                let rt = self
                    .resolve(&ta)
                    .map_err(|_| format!("`{op}`: cannot infer operand type"))?;
                let num = rt
                    .as_num()
                    .ok_or_else(|| format!("`{op}` expects a numeric operand, got {rt:?}"))?;
                let zero = match num {
                    NumTy::F => Core::LitF(-0.0),
                    NumTy::F32 => Core::LitI(from_f32(-0.0) as i64),
                    NumTy::I | NumTy::U64 => Core::LitI(0),
                };
                let bin = Core::Bin(num.into(), BinOp::Sub, Box::new(zero), Box::new(a));
                let bin = match &rt {
                    Ty::Sized(t) => Self::narrow_sized(*t, bin),
                    _ => bin,
                };
                return Ok((bin, rt));
            }
            // (+ x), (* x) — just return the arg
            return Ok((a, ta));
        }

        // ≥2 args: elaborate all, unify types pairwise, left-fold into BinOp
        // tree. For `/`/`MOD`/`REMAINDER` this loop runs exactly once (arity pinned to 2
        // above); only `+`/`-`/`*` ever reach a 3+-ary fold here.
        //
        // Issue #530: an integer LITERAL meeting a `float64` operand is
        // elaborated as the float constant `n as f64`. This is exactly what
        // the evaluator does (`apply_math_op`: any float operand promotes
        // every argument with `as f64`), so the compiled result is the
        // interpreter's. `+`/`*` fold left to right in both; the evaluator's
        // N-ary `-` is `a - (b + c …)`, not the fold, so `-` coerces only
        // at arity 2. `mod` is int-only and never coerces.
        let coerces = match bop {
            BinOp::Add | BinOp::Mul => true,
            BinOp::Sub | BinOp::Div => args.len() == 2,
            _ => false,
        };
        // Beside a sized operand `mod`/`remainder` take the literal too: they
        // are integer operations, of exactly two operands (#821).
        let coerces_sized = coerces || matches!(bop, BinOp::Mod | BinOp::Rem);
        let (mut acc, mut ty) = self.elab(&args[0], scope, max)?;
        self.reject_boxed_arith_cmp(&ty)?;
        // Checking mode: some operand so far is `any`.
        let mut unknown = false;
        // The operands so far while they are ALL int literals (else `None`):
        // a later `float64` operand re-elaborates this prefix as floats.
        let mut lit_prefix: Option<Vec<i64>> = Self::int_literal(&args[0]).map(|n| vec![n]);
        for arg in &args[1..] {
            let (mut b, mut tb) = self.elab(arg, scope, max)?;
            self.reject_boxed_arith_cmp(&tb)?;
            let lit = Self::int_literal(arg);
            if coerces
                && self.is_float(&ty)
                && let Some(n) = lit
            {
                let ft = self.walk(&ty);
                (b, tb) = (Self::float_lit(&ft, n), ft);
            } else if coerces
                && self.is_float(&tb)
                && let Some(ns) = lit_prefix.take()
            {
                let ft = self.walk(&tb);
                let k: NumKind = ft.as_num().expect("a float type is numeric").into();
                acc = Self::float_lit(&ft, ns[0]);
                for n in &ns[1..] {
                    acc = Core::Bin(k, bop, Box::new(acc), Box::new(Self::float_lit(&ft, *n)));
                }
                ty = ft;
            } else if coerces_sized
                && let Some(n) = lit
                && let Some(st) = self.sized_ty(&ty)
            {
                // An integer literal beside a sized operand takes its type
                // (issue #821); out of range is a definition-time error.
                self.check_sized_lit(st, n, op)?;
                tb = Ty::Sized(st);
            } else if coerces_sized
                && let Some(st) = self.sized_ty(&tb)
                && let Some(ns) = lit_prefix.take()
            {
                // A prefix of int literals re-elaborates as the sized type
                // the current operand carries (issue #821).
                for n in &ns {
                    self.check_sized_lit(st, *n, op)?;
                }
                let k = Self::sized_kind(st);
                acc = Core::LitI(ns[0]);
                for n in &ns[1..] {
                    acc = Self::narrow_sized(
                        st,
                        Core::Bin(k, bop, Box::new(acc), Box::new(Core::LitI(*n))),
                    );
                }
                ty = Ty::Sized(st);
            }
            lit_prefix = match (lit_prefix.take(), lit) {
                (Some(mut ns), Some(n)) if !self.is_float(&tb) => {
                    ns.push(n);
                    Some(ns)
                }
                _ => None,
            };
            if self.checking && (self.is_any(&ty) || self.is_any(&tb)) {
                unknown = true;
                if self.is_any(&ty) {
                    ty = tb;
                }
                continue;
            }
            if self.unify(&ty, &tb).is_err() {
                return Err(format!(
                    "`{op}` operands disagree: {:?} vs {:?}",
                    self.walk(&ty),
                    self.walk(&tb)
                ));
            }
            ty = self.walk(&ty);
            if self.checking {
                // In checker mode no codegen; keep accumulating the type.
                acc = Core::LitI(0);
                continue;
            }
            let rt = self
                .resolve(&ty)
                .map_err(|_| format!("`{op}`: cannot infer operand type"))?;
            let num = rt
                .as_num()
                .ok_or_else(|| format!("`{op}` expects numeric operands, got {rt:?}"))?;
            // `mod`/`remainder` are integer-only; `u64` takes its unsigned
            // remainder, where the two coincide (issue #821).
            if matches!(bop, BinOp::Mod) && !matches!(num, NumTy::I | NumTy::U64) {
                return Err("`mod` is int64-only".to_string());
            }
            if matches!(bop, BinOp::Rem) && !matches!(num, NumTy::I | NumTy::U64) {
                return Err("`remainder` is int64-only".to_string());
            }
            ty = rt.clone();
            acc = Core::Bin(num.into(), bop, Box::new(acc), Box::new(b));
            // A ≤32-bit sized step narrows back to its width, setting
            // OVERFLOW exactly when the step left the range (#821).
            if let Ty::Sized(t) = &rt {
                acc = Self::narrow_sized(*t, acc);
            }
        }
        if self.checking {
            return self.numeric_result(op, &[ty], unknown);
        }
        Ok((acc, ty))
    }

    fn is_any(&self, t: &Ty) -> bool {
        self.walk_with(t, |w| matches!(w, Ty::Any))
    }

    /// Checking mode: the type of an arithmetic form whose operands, already
    /// unified, have the types `tys`. The evaluator rejects anything but
    /// numbers (#322), so a type variable among them stands for a number from
    /// here on (#792). With an operand that is `any` (`unknown`) the result is
    /// `any`: it may be a float, and then the result is one too.
    fn numeric_result(&self, op: &str, tys: &[Ty], unknown: bool) -> Result<(Core, Ty), String> {
        let wanted = match op {
            "<" | ">" | "<=" | ">=" | "=" | "/=" => "comparable (numeric or char)",
            _ => "numeric",
        };
        for t in tys {
            let numeric = self.infer.borrow_mut().require_numeric(t);
            numeric.map_err(|_| {
                format!(
                    "`{op}` expects {wanted} operands, got {}",
                    super::ty_name(&self.walk(t))
                )
            })?;
        }
        let ty = if unknown { Ty::Any } else { self.walk(&tys[0]) };
        Ok((Core::LitI(0), ty))
    }

    fn elab_cmp(
        &self,
        op: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`{op}` expects 2 args, got {}", args.len()));
        }
        let (mut a, mut ta) = self.elab(&args[0], scope, max)?;
        let (mut b, mut tb) = self.elab(&args[1], scope, max)?;
        // Issue #530: an integer literal compared with a `float64` operand is
        // the float constant `n as f64`, which is the evaluator's mixed-operand
        // comparison only when the conversion is exact (issue #516: the
        // evaluator compares exactly). Beyond 2^53 the literal stays an
        // `int64`, the operands disagree, and the form is rejected.
        // A float32 operand (issue #425): exact only up to 2^24.
        let exact = |ft: &Ty, n: i64| {
            let bits = if *ft == Ty::Float32 { 24 } else { 53 };
            n.unsigned_abs() <= 1 << bits
        };
        if let Some(n) = Self::int_literal(&args[1])
            && self.is_float(&ta)
            && exact(&self.walk(&ta), n)
        {
            let ft = self.walk(&ta);
            (b, tb) = (Self::float_lit(&ft, n), ft);
        } else if let Some(n) = Self::int_literal(&args[0])
            && self.is_float(&tb)
            && exact(&self.walk(&tb), n)
        {
            let ft = self.walk(&tb);
            (a, ta) = (Self::float_lit(&ft, n), ft);
        } else if let Some(n) = Self::int_literal(&args[1])
            && let Some(st) = self.sized_ty(&ta)
        {
            // An integer literal beside a sized operand takes its type
            // (issue #821). Out of range it is still compared, by value: well
            // typed, but not compiled.
            if !self.checking {
                self.check_sized_lit(st, n, op)?;
            }
            (b, tb) = (Core::LitI(n), Ty::Sized(st));
        } else if let Some(n) = Self::int_literal(&args[0])
            && let Some(st) = self.sized_ty(&tb)
        {
            if !self.checking {
                self.check_sized_lit(st, n, op)?;
            }
            (a, ta) = (Core::LitI(n), Ty::Sized(st));
        }
        // #476: reject before unify/resolve so no `Core::Cmp` is ever built
        // over a boxed operand — two distinct handles can alias the same
        // object, so comparing handle words would be silently wrong, not
        // merely disallowed.
        self.reject_boxed_arith_cmp(&ta)?;
        self.reject_boxed_arith_cmp(&tb)?;
        let unknown = self.checking && (self.is_any(&ta) || self.is_any(&tb));
        if !unknown && self.unify(&ta, &tb).is_err() {
            return Err(format!(
                "`{op}` operands disagree: {:?} vs {:?}",
                self.walk(&ta),
                self.walk(&tb)
            ));
        }
        // Checker mode: comparison is `bool`; known non-comparable operand
        // kinds are rejected like the evaluator would at runtime (#322), and
        // a type variable stands for a number or char from here on (#792).
        if self.checking {
            let tys: &[Ty] = if unknown { &[ta, tb] } else { &[ta] };
            self.numeric_result(op, tys, false)?;
            return Ok((Core::LitI(0), Ty::Bool));
        }
        let rt = self
            .resolve(&ta)
            .map_err(|_| format!("`{op}`: cannot infer operand type"))?;
        let num = rt
            .cmp_num()
            .ok_or_else(|| format!("`{op}` expects comparable operands, got {rt:?}"))?;
        let cop = match op {
            "<" => CmpOp::Lt,
            ">" => CmpOp::Gt,
            "<=" => CmpOp::Le,
            ">=" => CmpOp::Ge,
            "=" => CmpOp::Eq,
            _ => CmpOp::Ne,
        };
        Ok((
            Core::Cmp(num.into(), cop, Box::new(a), Box::new(b)),
            Ty::Bool,
        ))
    }

    fn elab_not(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`not` expects 1 arg, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        // In checker mode `not` follows Lisp truthiness (any operand → bool); the
        // codegen path requires a real `bool`.
        if !self.checking && self.unify(&ta, &Ty::Bool).is_err() {
            return Err(format!("`not` expects bool, got {:?}", self.walk(&ta)));
        }
        Ok((Core::Not(Box::new(a)), Ty::Bool))
    }

    /// `AND`/`OR` are fully variadic special forms in the evaluator
    /// (`SpecialForm::And`/`Or`, `src/evaluator/special_forms.rs`: zero or
    /// more operands, short-circuiting left to right). This must accept any
    /// arity — rejecting `(and a b c)` as a type error would violate the
    /// checker's "never reject a program the interpreter runs" contract
    /// (issue #202) even though the compileable core only has a *binary*
    /// `Core::And`/`Or` node: 3+ operands fold right-associatively into
    /// nested binary nodes (`(and a b c)` → `And(a, And(b, c))`), which
    /// preserves the evaluator's short-circuit order exactly (evaluate left
    /// to right, stop at the first falsy/truthy operand). Every operand is
    /// required to be strictly `bool`-typed here (unlike the untyped
    /// evaluator's "returns the actual last value" semantics), so the folded
    /// result is that last operand's *boolean* value — observationally the
    /// same thing, since a `bool` word is already exactly 0 or 1.
    fn elab_logic(
        &self,
        op: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        // Checker mode follows Lisp truthiness: `and`/`or` take any number of
        // operands of any type and the result is one of them (heterogeneous)
        // → `any`. Still elaborate every operand so a genuine type error
        // nested inside one of them is reported. The codegen path below
        // requires real `bool` operands and yields `bool`.
        if self.checking {
            for a in args {
                self.elab(a, scope, max)?;
            }
            return Ok((Core::LitI(0), Ty::Any));
        }
        match args {
            // Vacuous identity: `(and)` is truthy, `(or)` is falsy — matches
            // the evaluator's zero-operand result (`T` / `NIL`).
            [] => {
                let lit = if op == "AND" { 1 } else { 0 };
                Ok((Core::LitI(lit), Ty::Bool))
            }
            // A single operand's (already-bool) value passes straight
            // through — `(and a)` and `(or a)` are both just `a`.
            [only] => {
                let (a, ta) = self.elab(only, scope, max)?;
                if self.unify(&ta, &Ty::Bool).is_err() {
                    return Err(format!(
                        "`{op}` expects bool operands, got {:?}",
                        self.walk(&ta)
                    ));
                }
                Ok((a, Ty::Bool))
            }
            [first, rest @ ..] => {
                let (a, ta) = self.elab(first, scope, max)?;
                if self.unify(&ta, &Ty::Bool).is_err() {
                    return Err(format!(
                        "`{op}` expects bool operands, got {:?}",
                        self.walk(&ta)
                    ));
                }
                // Recursively fold the remainder; bottoms out at the `[only]`
                // arm once one operand is left.
                let (b, _tb) = self.elab_logic(op, rest, scope, max)?;
                let node = if op == "AND" {
                    Core::And(Box::new(a), Box::new(b))
                } else {
                    Core::Or(Box::new(a), Box::new(b))
                };
                Ok((node, Ty::Bool))
            }
        }
    }

    fn elab_if(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 3 {
            return Err(
                "IF takes exactly three operands (test then else); for one arm use WHEN or UNLESS"
                    .to_string(),
            );
        }
        let (c, tc) = self.elab(&args[0], scope, max)?;
        // Checker mode follows Lisp truthiness: any condition is allowed. The
        // codegen path requires a real `bool`.
        if !self.checking && self.unify(&tc, &Ty::Bool).is_err() {
            return Err(format!(
                "`if` condition must be bool, got {:?}",
                self.walk(&tc)
            ));
        }
        let saved = scope.len();
        // Typed cons lists: `(if (null x) a b)` proves `x` non-empty in `b`
        // (and `(if (consp x) a b)` / `(if (not (null x)) a b)` in `a`).
        let fact = if self.lists {
            self.nonempty_fact(&args[0], scope)
        } else {
            None
        };
        let (t, tt) = self.with_fact(fact.filter(|f| f.1), &args[1], scope, max)?;
        scope.truncate(saved);
        let (e, te) = self.with_fact(fact.filter(|f| !f.1), &args[2], scope, max)?;
        scope.truncate(saved);
        // `nil` is also false (#505): a branch ending in `nil` meeting a
        // `bool` branch is that boolean's false, not a heterogeneous `any`.
        if self.nil_meets_bool(&args[1], &tt, &args[2], &te) {
            return Ok((Core::If(Box::new(c), Box::new(t), Box::new(e)), Ty::Bool));
        }
        let lhs_nil = self.is_bare_nil(&args[1]);
        let rhs_nil = self.is_bare_nil(&args[2]);
        let result_ty =
            self.join_branch_types(lhs_nil, &tt, rhs_nil, &te, "`if` branches disagree")?;
        Ok((Core::If(Box::new(c), Box::new(t), Box::new(e)), result_ty))
    }

    /// Does a checker-mode branch/clause *source expression* look like a
    /// bare `nil`/`()` literal (as opposed to a computed value that merely
    /// happens to type as a list)? Meaningless outside `self.checking`
    /// (codegen never elaborates a literal `LispVal::Nil` — see the `elab`
    /// match arm). Used by [`Cx::join_branch_types`] (#336).
    fn is_bare_nil(&self, expr: &LispVal) -> bool {
        self.checking && matches!(expr, LispVal::Nil)
    }

    /// Does a checker-mode branch/clause yield a bare `nil` literal — the
    /// literal itself, or the tail of a `progn` (#505)?
    fn ends_in_bare_nil(&self, expr: &LispVal) -> bool {
        if self.is_bare_nil(expr) {
            return true;
        }
        let items = list_to_vec(expr);
        match items.first() {
            Some(LispVal::Symbol(s)) if s.borrow().name == "PROGN" && items.len() > 1 => {
                self.ends_in_bare_nil(&items[items.len() - 1])
            }
            _ => false,
        }
    }

    /// Is this `if` a `bool` branch against a branch ending in `nil` (#505)?
    fn nil_meets_bool(&self, lhs: &LispVal, lty: &Ty, rhs: &LispVal, rty: &Ty) -> bool {
        (self.ends_in_bare_nil(lhs) && matches!(self.walk(rty), Ty::Bool))
            || (self.ends_in_bare_nil(rhs) && matches!(self.walk(lty), Ty::Bool))
    }

    /// Join the two branch result types of an `if` (#336 — the
    /// nil-on-miss honesty rule (lib/28-types.lisp rule 1) extended to the
    /// checker's on-demand DERIVED path, not just the declared layer).
    ///
    /// A bare `nil`/`()` literal types as `(list _)` — an empty list of
    /// unknown element type (see the `LispVal::Nil` arm of `elab`) — purely
    /// so that a nil branch meeting a genuine list branch still unifies as
    /// a list (e.g. `(if p (list 1 2) nil)` stays `(list int64)`, exactly
    /// as before this change). But when a literal-nil branch meets a
    /// branch that is NOT itself a list — a ground scalar, or a still-free
    /// type variable nothing has pinned to anything concrete yet — forcing
    /// that unification either hard-errors (the guard idiom,
    /// `(if (numberp n) n 10)`, where `n` flowed from a nil-on-miss
    /// function) or silently commits the other branch's free variable to
    /// "list of something" (`(if t x nil)` deriving `x`'s own parameter as
    /// `(list a)`). Both outcomes are exactly the bias the declared-layer
    /// honesty rule forbids. Mirror that rule here: such a join degrades
    /// the whole `if` to `any` (heterogeneous — the same call
    /// `elab_when` already makes for its implicit nil branch) instead of
    /// unifying or erroring. Two branches that are both nil, both
    /// non-nil, or one nil meeting an already-list-or-`any` branch are
    /// untouched — they fall through to the ordinary `unify`, so a
    /// genuine type conflict between two concrete branches still errors.
    fn join_branch_types(
        &self,
        lhs_nil: bool,
        lty: &Ty,
        rhs_nil: bool,
        rty: &Ty,
        disagreement: &str,
    ) -> Result<Ty, String> {
        if lhs_nil != rhs_nil {
            let other = self.walk(if lhs_nil { rty } else { lty });
            if !matches!(other, Ty::List(_) | Ty::Any) {
                return Ok(Ty::Any);
            }
        }
        let disagree = || {
            format!(
                "{disagreement}: {:?} vs {:?}",
                self.walk(lty),
                self.walk(rty)
            )
        };
        if self.checking {
            return self.join(lty, rty).map_err(|_| disagree());
        }
        if self.unify(lty, rty).is_err() {
            return Err(disagree());
        }
        Ok(self.walk(lty))
    }

    /// `form` is `LET`, `LET-TYPED` or `LET*`. `LET` binds in parallel: every
    /// init is elaborated in the scope outside the form, so it never sees a
    /// sibling (#789). The other two bind sequentially, each init seeing the
    /// bindings before it.
    ///
    /// Either way each binding gets its own fresh slot and the inits run in
    /// order, so a parallel `let` needs no temporaries: binding `a` never
    /// overwrites the outer `a` that a later init reads. Only the *name* has to
    /// stay hidden until every init is elaborated.
    ///
    /// `stmt`: the `let`'s value is discarded, so its last body form is
    /// elaborated in statement mode too (#513) — see [`Self::elab_stmt`].
    fn elab_let(
        &self,
        form: &str,
        args: &[LispVal],
        stmt: bool,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let site = args.first().and_then(Site::form);
        self.widening(site, &[], scope, |widened, scope| {
            self.elab_let_once(form, args, stmt, widened, scope, max)
        })
    }

    /// Run `check`, which binds slots from `scope.len()` on and gives those at
    /// the offsets it is passed the type `any`. If the code it checks turns out
    /// to put a value of another type in one of them ([`Cx::reassigned`]), run
    /// it again with that one added. In codegen mode it runs once.
    ///
    /// The slots found are kept under `site`, so a second visit of the same
    /// code starts with them: each variable costs one repeat, not one for every
    /// repeat of the forms around it.
    ///
    /// `params` are the parameters if the slots are a function's. What the
    /// body demands of a widened one on entry is lost, so if it demands
    /// anything the function's type must not claim that it takes any type.
    fn widening<R>(
        &self,
        site: Option<Site>,
        params: &[(String, Ty)],
        scope: &mut Scope,
        mut check: impl FnMut(&[usize], &mut Scope) -> Result<R, String>,
    ) -> Result<R, String> {
        let base = scope.len();
        let (mut widened, mut demanded) = self.attempts.borrow().widened(site.as_ref());
        loop {
            let mark = self.infer.borrow().mark();
            let derived = self.attempts.borrow().tainted.len();
            for i in &demanded {
                self.infer.borrow_mut().absorb_any(&params[*i].1);
            }
            let out = check(&widened, scope);
            let mut own: Vec<usize> = Vec::new();
            self.reassigned.borrow_mut().retain(|slot| {
                let mine = *slot >= base;
                if mine {
                    own.push(*slot - base);
                }
                !mine
            });
            own.retain(|i| !widened.contains(i));
            let mut open: Vec<usize> = Vec::new();
            if let Some(Site::Function(name)) = &site {
                self.attempts.borrow_mut().open.retain(|(f, i)| {
                    if f == name {
                        open.push(*i);
                    }
                    f != name
                });
            }
            open.retain(|i| !demanded.contains(i));
            if own.is_empty() && open.is_empty() {
                return out;
            }
            own.extend(open.iter().filter(|i| !widened.contains(i)));
            demanded.extend(open);
            demanded.extend(own.iter().filter(|i| {
                params
                    .get(**i)
                    .is_some_and(|(_, t)| out.is_err() || !self.infer.borrow().unconstrained(t))
            }));
            scope.truncate(base);
            self.forget_since(mark, derived);
            widened.extend(own);
            if let Some(site) = &site {
                self.attempts
                    .borrow_mut()
                    .widened
                    .push((site.clone(), (widened.clone(), demanded.clone())));
            }
        }
    }

    /// Undo what was learned since the inference state was at `mark` and
    /// `derived` schemes were tainted. A scheme that depends on nothing in
    /// flight stays good.
    fn forget_since(&self, mark: usize, derived: usize) {
        self.infer.borrow_mut().rollback(mark);
        let mut memo = self.derived.borrow_mut();
        for name in self.attempts.borrow_mut().tainted.drain(derived..) {
            memo.remove(&name);
        }
    }

    /// Run `check`, the check of the function `name`, under each policy for
    /// variables that meet a lone constructor ([`Widen`]) until one accepts it.
    /// The error is the first one's.
    pub(super) fn with_widen_policies<R>(
        &self,
        name: &str,
        check: impl Fn() -> Result<R, String>,
    ) -> Result<R, String> {
        let known = self.attempts.borrow().policy.get(name).copied();
        let policies = match &known {
            Some(p) => std::slice::from_ref(p),
            None => &[Widen::Params, Widen::Nothing, Widen::All][..],
        };
        let (saved, met) = {
            let mut inf = self.infer.borrow_mut();
            (inf.widen_vars, std::mem::take(&mut inf.met_ctor))
        };
        let mark = self.infer.borrow().mark();
        let derived = self.attempts.borrow().tainted.len();
        let mut first = None;
        let mut out = None;
        for p in policies {
            if first.is_some() {
                self.forget_since(mark, derived);
            }
            self.infer.borrow_mut().widen_vars = *p;
            match check() {
                Ok(r) => {
                    out = Some((r, *p));
                    break;
                }
                Err(e) => {
                    first.get_or_insert(e);
                }
            }
            if !self.infer.borrow().met_ctor {
                break;
            }
        }
        let mut inf = self.infer.borrow_mut();
        inf.widen_vars = saved;
        inf.met_ctor = met;
        if known.is_none() && first.is_some() {
            let p = out.as_ref().map_or(Widen::Params, |(_, p)| *p);
            self.attempts
                .borrow_mut()
                .policy
                .insert(name.to_string(), p);
        }
        match out {
            Some((r, _)) => Ok(r),
            None => Err(first.unwrap_or_default()),
        }
    }

    /// Checking mode: the type of `body` in `scope` extended with `vars`.
    fn elab_with_vars(
        &self,
        site: Option<Site>,
        vars: &[(String, Ty)],
        body: &[LispVal],
        scope: &mut Scope,
    ) -> Result<Ty, String> {
        let params = match site {
            Some(Site::Function(_)) => vars,
            _ => &[],
        };
        self.widening(site, params, scope, |widened, scope| {
            let base = scope.len();
            scope.extend(vars.iter().cloned());
            for i in widened {
                scope[base + i].1 = Ty::Any;
            }
            let mut max = scope.len();
            let (_, ty) = self.elab_body(body, scope, &mut max)?;
            scope.truncate(base);
            Ok(ty)
        })
    }

    /// The type of the body of the function `name`, whose parameters have the
    /// given types.
    pub(super) fn elab_function_body(
        &self,
        name: &str,
        params: &[(String, Ty)],
        body: &[LispVal],
    ) -> Result<Ty, String> {
        let site = Site::Function(name.to_string());
        let outer = self.infer.borrow().params.len();
        self.infer
            .borrow_mut()
            .params
            .extend(params.iter().filter_map(|(_, t)| match t {
                Ty::Var(v) => Some(*v),
                _ => None,
            }));
        let out = self.elab_with_vars(Some(site), params, body, &mut Scope::new());
        self.infer.borrow_mut().params.truncate(outer);
        out
    }

    /// Any variable of `scope` may be assigned by code the checker does not
    /// read.
    fn may_assign_any(&self, scope: &Scope) {
        self.reassigned
            .borrow_mut()
            .extend((0..scope.len()).filter(|s| !matches!(scope[*s].1, Ty::Any)));
    }

    /// Every variable of `scope` that `form` mentions may be assigned by code
    /// the checker does not read.
    fn may_assign(&self, form: &LispVal, scope: &Scope) {
        let mut cur = form;
        while let LispVal::Cons(c) = cur {
            self.may_assign(&c.car, scope);
            cur = &c.cdr;
        }
        if let LispVal::Symbol(s) = cur {
            let name = &s.borrow().name;
            if let Some(slot) = scope.iter().rposition(|(n, _)| n == name)
                && !matches!(scope[slot].1, Ty::Any)
            {
                self.reassigned.borrow_mut().push(slot);
            }
        }
    }

    /// Checking-mode `(setq x e)` (#792): the value must be of the variable's
    /// type, else the variable has no one type and is `any`.
    fn elab_setq_check(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let [LispVal::Symbol(s), value] = args else {
            self.elab_under(Vec::new(), args, scope, max)?;
            args.iter().for_each(|a| self.may_assign(a, scope));
            return Ok((Core::LitI(0), Ty::Any));
        };
        let (_, tv) = self.elab(value, scope, max)?;
        let name = &s.borrow().name;
        if let Some(slot) = scope.iter().rposition(|(n, _)| n == name) {
            let ty = scope[slot].1.clone();
            if !self.infer.borrow_mut().assign(&tv, &ty) {
                self.reassigned.borrow_mut().push(slot);
            }
        }
        // The value is `any`, not `tv`: an assignment is mostly an effect, and
        // the arms of an effect-only `if` need not agree.
        Ok((Core::LitI(0), Ty::Any))
    }

    fn elab_let_once(
        &self,
        form: &str,
        args: &[LispVal],
        stmt: bool,
        widened: &[usize],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let bindings = args
            .first()
            .map(list_to_vec)
            .ok_or_else(|| "`let-typed` needs a binding list".to_string())?;
        let body = &args[1..];
        if body.is_empty() {
            return Err("`let-typed` needs a body".to_string());
        }
        let parallel = form == "LET";
        let saved = scope.len();
        let mut hidden: Vec<(usize, String)> = Vec::new();
        let mut writes: Vec<(usize, Core, Ty)> = Vec::with_capacity(bindings.len());
        for (at, b) in bindings.iter().enumerate() {
            let parts = list_to_vec(b);
            // Two binding shapes: `(name type init)` pins the type explicitly,
            // `(name init)` leaves it to be inferred from the initializer
            // (issue #135 — the one surface-compatible inferable position).
            let mut integer = false;
            let (name, declared, init) = match parts.as_slice() {
                // The operand of `lower_small_numeric`.
                [LispVal::Symbol(n), ty, init] if is_sym(ty, "$INTEGER") => {
                    integer = true;
                    (n.borrow().name.clone(), Some(Ty::Int64), init)
                }
                [LispVal::Symbol(n), declared_ty, init] => {
                    let mut infer = self.infer.borrow_mut();
                    let ty = parse_ty(declared_ty, &mut infer, self.structs)
                        .map_err(|e| format!("binding `{}`: {e}", n.borrow().name))?;
                    (n.borrow().name.clone(), Some(ty), init)
                }
                [LispVal::Symbol(n), init] => (n.borrow().name.clone(), None, init),
                _ => {
                    return Err(binding_shape_error(form, b));
                }
            };
            let (init_core, init_ty) = match new_array_args(init) {
                Some(size) if self.compiles_defun() => {
                    let (before, after) = (&bindings[..at], &bindings[at + 1..]);
                    let hidden = if parallel { before } else { &[] };
                    let filled = matches!(size.as_slice(), [n]
                        if fills_first(&name, n, hidden, after, body));
                    self.elab_array_new(&size, filled, scope, max)?
                }
                _ => self.elab(init, scope, max)?,
            };
            // An explicit annotation is a principal-type pin: unify it with the
            // inferred initializer type (must agree). Omitting it makes a fresh
            // variable that the initializer constrains — the inference path.
            let ty = match declared {
                _ if widened.contains(&writes.len()) => Ty::Any,
                _ if integer && self.sized_ty(&init_ty).is_some() => self.walk(&init_ty),
                Some(d) => {
                    if self.unify(&init_ty, &d).is_err() {
                        return Err(format!(
                            "binding `{name}` declared {d:?} but init is {:?}",
                            self.walk(&init_ty)
                        ));
                    }
                    d
                }
                None if self.checking => init_ty,
                None => {
                    // A fresh variable constrained by the initializer. It is NOT
                    // resolved here: an array binding's element type is only fixed
                    // by later `store`/`fetch` in the body, so resolution is
                    // deferred (the var flows via `walk` to every reference).
                    let v = self.fresh();
                    self.unify(&v, &init_ty)
                        .expect("fresh variable always unifies");
                    v
                }
            };
            let slot = scope.len();
            // The slot is reserved now, so a later init's temporaries go above
            // it; a parallel binding's name is revealed after the last init.
            if parallel {
                hidden.push((slot, name));
                scope.push((String::new(), ty.clone()));
            } else {
                scope.push((name, ty.clone()));
            }
            *max = (*max).max(scope.len());
            writes.push((slot, init_core, ty));
        }
        for (slot, name) in hidden {
            scope[slot].0 = name;
        }
        let (mut body_core, body_ty) = self.elab_body_mode(body, stmt, scope, max)?;
        // Array-of-structs inline layout (jit/core-loops follow-up): for each
        // binding in this `let` whose (now fully-constrained-by-the-body)
        // type is a scalar-fields struct array, try to fuse its uses in
        // `body_core` into the stride-based primitives. Purely a layout
        // optimization — `try_stride_binding` leaves both cores unchanged
        // whenever it can't prove every use safe (see `stride_walk`).
        // Pre-compute which slots are referenced in later sibling inits,
        // so the stride rewrite refuses to fuse when a sibling's init would
        // read the array under the old (non-stride) layout.
        let sibling_unsafe: Vec<bool> = (0..writes.len())
            .map(|idx| {
                let slot = writes[idx].0;
                writes[idx + 1..]
                    .iter()
                    .any(|(_, sib_init, _)| core_references_slot(sib_init, slot))
            })
            .collect();
        for (idx, (slot, init_core, ty)) in writes.iter_mut().enumerate() {
            if sibling_unsafe[idx] {
                continue;
            }
            let taken = std::mem::replace(init_core, Core::LitI(0));
            let (new_init, new_body) = self.try_stride_binding(*slot, ty, taken, body_core);
            *init_core = new_init;
            body_core = new_body;
        }
        scope.truncate(saved);
        let mut acc = body_core;
        for (slot, init_core, _ty) in writes.into_iter().rev() {
            acc = Core::Let(slot, Box::new(init_core), Box::new(acc));
        }
        Ok((acc, body_ty))
    }

    /// Try to fuse a `let`-bound `(array Struct)` local (`slot`, of type
    /// `ty`, initialized by `init_core`) into the inline (contiguous
    /// array-of-structs) layout for `body_core` (jit/core-loops array-of-
    /// structs follow-up). Returns `(init_core, body_core)` unchanged unless
    /// ALL of the following hold, in which case it returns the rewritten
    /// pair:
    /// - `ty` (after [`Cx::resolve`], now that `body_core`'s own unifications
    ///   have run) resolves to `Ty::Array(Ty::Struct(def))`;
    /// - `def`'s fields are all scalar ([`StructDef::stride`] is `Some`);
    /// - `init_core` is exactly `Core::ArrayNew(_)` — the ordinary `(array
    ///   n)`/`(make-array n)` allocator, so upgrading it to
    ///   `Core::ArrayNewStride` is a pure allocation-strategy swap;
    /// - the struct's `MAKE-<Name>` constructor is a registered function
    ///   (always true for a `defstruct-typed`-declared struct);
    /// - every reachable use of `slot` in `body_core` matches a pattern
    ///   [`stride_walk`] recognizes as safe under the inline layout.
    fn try_stride_binding(
        &self,
        slot: usize,
        ty: &Ty,
        init_core: Core,
        body_core: Core,
    ) -> (Core, Core) {
        // `walk` only resolves the *outer* variable, not a compound type's
        // nested component (`Ty::Array`'s element) — `resolve` recurses, so
        // it is the one that can actually observe "the element type turned
        // out to be a struct" here. It is safe to call now (not just at the
        // whole function's final signature resolve): `arr`'s element type
        // can only ever be constrained by a `fetch`/`store` reached from
        // THIS let's own `body`, since the binding is lexically scoped to
        // it — every such constraint has already landed by the time
        // `elab_body` returned. An `Err` here just means some other part of
        // `body` never pinned it down (e.g. an unused/never-indexed array);
        // leave the binding as the general layout, exactly as the final
        // whole-function resolve would separately reject or accept it.
        let Ok(resolved) = self.resolve(ty) else {
            return (init_core, body_core);
        };
        let elem_def = match &resolved {
            Ty::Array(elem) => match elem.as_ref() {
                Ty::Struct(def) => def.clone(),
                _ => return (init_core, body_core),
            },
            _ => return (init_core, body_core),
        };
        let n = match &init_core {
            Core::ArrayNew(n) => n.clone(),
            _ => return (init_core, body_core),
        };
        let Some(stride) = elem_def.stride() else {
            return (init_core, body_core);
        };
        let Some(&ctor_id) = self.by_name.get(&format!("MAKE-{}", elem_def.name)) else {
            return (init_core, body_core);
        };
        let mut getters = HashMap::default();
        let mut setters = HashMap::default();
        for (i, (fname, _)) in elem_def.fields.iter().enumerate() {
            if let Some(&id) = self.by_name.get(&format!("{}-{fname}", elem_def.name)) {
                getters.insert(id, i);
            }
            if let Some(&id) = self.by_name.get(&format!("SET-{}-{fname}", elem_def.name)) {
                setters.insert(id, i);
            }
        }
        let sc = StrideCtx {
            slot,
            stride,
            ctor_id,
            getters,
            setters,
        };
        match stride_walk(&body_core, &sc, false) {
            Ok(new_body) => (Core::ArrayNewStride(n, stride), new_body),
            Err(()) => (init_core, body_core),
        }
    }

    /// `(setq var val)` on a local slot (param or `let`-binding): store the
    /// value word into the slot and evaluate to the stored word. `setq` on
    /// anything else (a dynamic/global) is not local and stays in the
    /// tree-walker — the whole function falls back to interpreted rather than
    /// misroute a dynamic assignment through a nonexistent slot.
    fn elab_setq(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err("setq in typed code takes exactly 2 arguments".to_string());
        }
        let name = match &args[0] {
            LispVal::Symbol(s) => s.borrow().name.clone(),
            _ => return Err("setq: first argument must be a symbol".to_string()),
        };
        let slot = scope.iter().rposition(|(n, _)| *n == name).ok_or_else(|| {
            format!("setq: variable {name} is not a local binding (only local setq is compileable)")
        })?;
        let slot_ty = scope[slot].1.clone();
        let (val_core, val_ty) = self.elab(&args[1], scope, max)?;
        self.unify(&slot_ty, &val_ty)
            .map_err(|e| format!("setq {name}: type mismatch: {e}"))?;
        Ok((Core::Assign(slot, Box::new(val_core)), val_ty))
    }

    /// `(while test body...)`: evaluate TEST; while truthy, evaluate BODY for
    /// side effects, then loop. Always evaluates to `0`, typed `bool`: native
    /// code carries NIL as `false`, so a loop in value position yields NIL
    /// exactly as the tree-walker does (#524), and a use of it as a number
    /// fails to unify, leaving the function interpreted.
    fn elab_while(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() < 2 {
            return Err("while requires a test and at least one body form".to_string());
        }
        let (test_core, test_ty) = self.elab(&args[0], scope, max)?;
        // The test may be a comparison (bool) or a plain int64 truthy/falsy
        // value; accept either.
        if self.unify(&test_ty, &Ty::Bool).is_err() {
            self.unify(&test_ty, &Ty::Int64)
                .map_err(|_| "while: test must be bool or int64".to_string())?;
        }
        let body_core = self.elab_loop_body(&args[1..], scope, max)?;
        Ok((
            Core::While(Box::new(test_core), Box::new(body_core)),
            Ty::Bool,
        ))
    }

    /// `(for (var start end [step]) body...)`: evaluate START/END/STEP once,
    /// in the OUTER scope (the loop variable is not yet bound — matches the
    /// tree-walker, `special_forms.rs::eval_for`), then bind VAR to a fresh
    /// slot and iterate it from START to END inclusive by STEP (default 1).
    /// Always evaluates to `0`, typed `bool` (NIL) for the same reason as
    /// `while`.
    fn elab_for(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() < 2 {
            return Err("for requires a spec list (var start end [step]) and a body".to_string());
        }
        let spec = list_to_vec(&args[0]);
        if spec.len() != 3 && spec.len() != 4 {
            return Err("for spec must be (var start end [step])".to_string());
        }
        let var_name = match &spec[0] {
            LispVal::Symbol(s) => s.borrow().name.clone(),
            _ => return Err("for: loop variable must be a symbol".to_string()),
        };

        let (start_core, start_ty) = self.elab(&spec[1], scope, max)?;
        self.unify(&start_ty, &Ty::Int64)
            .map_err(|_| "for: start must be int64".to_string())?;
        let (end_core, end_ty) = self.elab(&spec[2], scope, max)?;
        self.unify(&end_ty, &Ty::Int64)
            .map_err(|_| "for: end must be int64".to_string())?;
        let step_core = if spec.len() == 4 {
            let (step_core, step_ty) = self.elab(&spec[3], scope, max)?;
            self.unify(&step_ty, &Ty::Int64)
                .map_err(|_| "for: step must be int64".to_string())?;
            step_core
        } else {
            Core::LitI(1)
        };

        let saved = scope.len();
        let slot = scope.len();
        scope.push((var_name, Ty::Int64));
        *max = (*max).max(scope.len());
        let mut body_core = self.elab_loop_body(&args[1..], scope, max)?;
        scope.truncate(saved);

        // The tree-walker and the closure IR drive the loop from a private
        // counter and only *copy* it into VAR at the top of each pass, so a
        // `setq` of VAR in the body changes the body's view but never the
        // iteration sequence. A body that assigns VAR gets the same shape
        // here: a hidden counter slot (past every slot the body uses) drives
        // the loop and is copied into VAR before the body runs.
        let counter = if core_assigns_slot(&body_core, slot) {
            let hidden = *max;
            *max += 1;
            body_core = Core::Seq(vec![
                Core::Assign(slot, Box::new(Core::Var(hidden))),
                body_core,
            ]);
            hidden
        } else {
            slot
        };

        Ok((
            Core::For {
                slot: counter,
                start: Box::new(start_core),
                end: Box::new(end_core),
                step: Box::new(step_core),
                body: Box::new(body_core),
            },
            Ty::Bool,
        ))
    }

    /// `(dotimes (var count [result]) body...)`, desugared to the same shape
    /// lib/12-control.lisp's macro expands to:
    /// `(let ((%n count)) (for (var 0 (- %n 1)) body...) [(let ((var %n)) result)])`.
    /// The count temp is un-interned and named so user code cannot capture it.
    fn elab_dotimes(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let spec = args.first().map(list_to_vec).unwrap_or_default();
        if spec.len() != 2 && spec.len() != 3 {
            return Err("dotimes spec must be (var count [result])".to_string());
        }
        let var = spec[0].clone();
        let n = synth_symbol("%DOTIMES-COUNT");
        let limit = LispVal::list(vec![synth_symbol("-"), n.clone(), LispVal::Number(1)]);
        let mut for_form = vec![
            synth_symbol("FOR"),
            LispVal::list(vec![var.clone(), LispVal::Number(0), limit]),
        ];
        for_form.extend(args[1..].iter().cloned());
        let mut let_form = vec![
            synth_symbol("LET"),
            LispVal::list(vec![LispVal::list(vec![n.clone(), spec[1].clone()])]),
            LispVal::list(for_form),
        ];
        if let Some(result) = spec.get(2) {
            let_form.push(LispVal::list(vec![
                synth_symbol("LET"),
                LispVal::list(vec![LispVal::list(vec![var, n])]),
                result.clone(),
            ]));
        }
        self.elab(&LispVal::list(let_form), scope, max)
    }

    /// `(append l1 ... ln)` : every argument `(list a)`, result `(list a)`.
    /// (Dotted-tail append is dynamically legal but rejected in checked
    /// code — checked code keeps lists regular.)
    fn elab_append(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let mut acc = Ty::List(Box::new(self.fresh()));
        for a in args {
            let (_, ta) = self.elab(a, scope, max)?;
            acc = match self.join(&acc, &ta) {
                Ok(Ty::Any) => Ty::List(Box::new(Ty::Any)),
                Ok(joined) => joined,
                Err(e) => return Err(format!("`append`: {e}")),
            };
        }
        Ok((Core::LitI(0), acc))
    }

    /// A variadic operator whose arguments and result share one known
    /// monomorphic type (concat over strings; bitwise/gcd over int64).
    fn elab_mono_variadic(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
        ty: Ty,
        what: &str,
    ) -> Result<(Core, Ty), String> {
        for a in args {
            let (_, ta) = self.elab(a, scope, max)?;
            self.unify(&ta, &ty).map_err(|e| format!("`{what}`: {e}"))?;
        }
        Ok((Core::LitI(0), ty))
    }

    /// `(min a b ...)` / `(max ...)`: a numeric chain like `+`.
    fn elab_min_max(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.is_empty() {
            return Err("`min`/`max` require at least one argument".to_string());
        }
        // An integer literal beside a float is that float, as for `+` (#530).
        let (_, mut ty) = self.elab(&args[0], scope, max)?;
        self.reject_boxed_arith_cmp(&ty)?;
        let mut unknown = false;
        let mut literals = Self::int_literal(&args[0]).is_some();
        for a in &args[1..] {
            let (_, mut tb) = self.elab(a, scope, max)?;
            self.reject_boxed_arith_cmp(&tb)?;
            let literal = Self::int_literal(a).is_some();
            if literal && self.is_float(&ty) {
                tb = ty.clone();
            } else if literals && self.is_float(&tb) {
                ty = tb.clone();
            } else if literal && let Some(st) = self.sized_ty(&ty) {
                self.check_sized_lit(st, Self::int_literal(a).unwrap_or(0), "min`/`max")?;
                tb = Ty::Sized(st);
            } else if literals && let Some(st) = self.sized_ty(&tb) {
                for n in args.iter().map_while(Self::int_literal) {
                    self.check_sized_lit(st, n, "min`/`max")?;
                }
                ty = Ty::Sized(st);
            }
            literals &= literal;
            if self.is_any(&ty) || self.is_any(&tb) {
                unknown = true;
                if self.is_any(&ty) {
                    ty = tb;
                }
                continue;
            }
            self.unify(&ty, &tb)
                .map_err(|e| format!("`min`/`max`: {e}"))?;
            ty = self.walk(&ty);
        }
        self.numeric_result("min`/`max", &[ty], unknown)
    }

    /// Does an argument's WALKED type structurally match an instance
    /// scheme's first-parameter shape? (Selection only — real unification
    /// follows once an instance is chosen.)
    fn instance_shape_matches(param: &Ty, arg: &Ty) -> bool {
        match (param, arg) {
            (Ty::List(_), Ty::List(_))
            | (Ty::Str, Ty::Str)
            | (Ty::Array(_), Ty::Array(_))
            | (Ty::Pair(_, _), Ty::Pair(_, _))
            | (Ty::Int64, Ty::Int64)
            | (Ty::Float64, Ty::Float64)
            | (Ty::Float32, Ty::Float32)
            | (Ty::Bool, Ty::Bool)
            | (Ty::Char, Ty::Char)
            | (Ty::Symbol, Ty::Symbol)
            | (Ty::Record(_, _), Ty::Record(_, _)) => true,
            (Ty::Struct(p), Ty::Struct(a)) => p.name == a.name,
            (Ty::App(p, _), Ty::App(a, _)) => {
                p.name == a.name || a.variant.as_deref() == Some(p.name.as_str())
            }
            (Ty::Variant(p), Ty::Variant(a)) => p.name == a.name,
            (Ty::Variant(p), Ty::Struct(a)) => p.ctors.iter().any(|c| *c == a.name),
            _ => false,
        }
    }

    /// Elaborate a call to a protocol name: select the instance whose
    /// dispatch-position parameter shape matches the corresponding
    /// argument, then unify all arguments against the instantiated
    /// instance scheme. Fn-first protocols (`map`) dispatch on 1.
    fn elab_protocol_call(
        &self,
        name: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let instances = &self.protocols[name];
        let d = self.protocol_dispatch.get(name).copied().unwrap_or(0);
        if args.len() <= d {
            return Err(format!(
                "`{name}`: protocol calls need at least {} arguments",
                d + 1
            ));
        }
        let arg_tys: Vec<Ty> = args
            .iter()
            .map(|a| self.elab(a, scope, max).map(|(_, t)| t))
            .collect::<Result<_, _>>()?;
        let w = self.walk(&arg_tys[d]);
        // Unresolved dispatch argument: gradual — but when every instance
        // agrees on one GROUND result type, the result is still known.
        if matches!(w, Ty::Var(_) | Ty::Any) {
            let mut shared: Option<Ty> = None;
            for inst in instances {
                if let Ty::Fn(_, ret) = &inst.ty {
                    let r = ret.as_ref();
                    let ground = !matches!(r, Ty::Var(_));
                    match (&shared, ground) {
                        (None, true) => shared = Some(r.clone()),
                        (Some(prev), true) if prev == r => {}
                        _ => return Ok((Core::LitI(0), Ty::Any)),
                    }
                }
            }
            return Ok((Core::LitI(0), shared.unwrap_or(Ty::Any)));
        }
        // Resolved: select by shape, then unify against the instance. An
        // instance for a type variable stands for the protocol's fallback and
        // comes last.
        let dispatch_ty = |inst: &super::infer::Scheme| match &inst.ty {
            Ty::Fn(ps, _) => ps.get(d).cloned(),
            _ => None,
        };
        let by_shape = instances
            .iter()
            .filter(|i| dispatch_ty(i).is_some_and(|p| Self::instance_shape_matches(&p, &w)));
        let fallback = instances
            .iter()
            .filter(|i| matches!(dispatch_ty(i), Some(Ty::Var(_))));
        for inst in by_shape.chain(fallback) {
            let ty = self.infer.borrow_mut().instantiate(inst);
            let Ty::Fn(ps, ret) = ty else { continue };
            if ps.len() != args.len() {
                return Err(format!(
                    "`{name}`: this instance expects {} args, got {}",
                    ps.len(),
                    args.len()
                ));
            }
            self.pass_args(name, &arg_tys, &ps)?;
            return Ok((Core::LitI(0), *ret));
        }
        Err(format!("no `{name}` instance for {}", super::ty_name(&w)))
    }

    /// The derived-scheme path for an unknown callee (#308). Returns
    /// `Ok(None)` when nothing can be derived (the caller stays gradual).
    fn derived_call(
        &self,
        name: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<Option<(Core, Ty)>, String> {
        // A callee currently being checked up-stack: use its in-flight
        // monotype arrow (standard monomorphic-recursion assumption).
        let assumed = self.assumptions.borrow().get(name).cloned();
        if let Some(Ty::Fn(ps, ret)) = assumed {
            if let Some(t) = &self.track {
                t.taint_above(name);
            }
            if ps.len() != args.len() {
                return Ok(None);
            }
            self.elab_recursive_args(name, args, &ps, scope, max)?;
            return Ok(Some((Core::LitI(0), self.walk(&ret))));
        }
        let memo = self.derived.borrow().get(name).cloned();
        let scheme = match memo {
            Some(cached) => {
                if let Some(t) = &self.track {
                    match t.meta.borrow().get(name) {
                        Some(Some(deps)) => t.add_deps(deps),
                        _ => t.taint_all(),
                    }
                }
                cached
            }
            None => {
                let Some(resolver) = self.resolver else {
                    return Ok(None);
                };
                let derived = match &self.track {
                    Some(t) => self.derive_tracked(t, resolver, name),
                    None => match resolver(name).lambda().and_then(lambda_parts) {
                        Some((params, body)) => self.check_callee(name, &params, &body).ok(),
                        None => None,
                    },
                };
                self.derived
                    .borrow_mut()
                    .insert(name.to_string(), derived.clone());
                let clean = self
                    .track
                    .as_ref()
                    .is_some_and(|t| matches!(t.meta.borrow().get(name), Some(Some(_))));
                if !clean {
                    self.attempts.borrow_mut().tainted.push(name.to_string());
                }
                derived
            }
        };
        let Some(scheme) = scheme else {
            return Ok(None);
        };
        let inst = self.infer.borrow_mut().instantiate(&scheme);
        match inst {
            Ty::Fn(ps, ret) => {
                if ps.len() != args.len() {
                    return Err(format!(
                        "`{name}` expects {} args, got {} (inferred type)",
                        ps.len(),
                        args.len()
                    ));
                }
                self.elab_args(name, args, &ps, scope, max)?;
                Ok(Some((Core::LitI(0), *ret)))
            }
            _ => Ok(None),
        }
    }

    /// Record that the derivation in flight read `name`'s typed signature,
    /// declared scheme or protocol (#702).
    fn note_decl_dep(&self, name: &str) {
        if let Some(t) = &self.track {
            t.add_deps(&[(name.to_string(), DepFp::Registry)]);
        }
    }

    /// [`Self::derived_call`]'s memo miss with a [`DeriveTrack`]: reuse a
    /// still-valid cross-run result, or derive and record one (#702).
    fn derive_tracked(
        &self,
        t: &DeriveTrack<'_>,
        resolver: CalleeSource<'_>,
        name: &str,
    ) -> Option<infer::Scheme> {
        // A cached result is valid only if a fresh derivation here would read
        // exactly what the cached one read.
        let hit = t.cache.borrow().entries.get(name).cloned().filter(|e| {
            e.world == t.world && {
                let assumptions = self.assumptions.borrow();
                e.deps.iter().all(|(d, fp)| {
                    if d == t.top || assumptions.contains_key(d) {
                        return false;
                    }
                    let DepFp::Callee(fp) = fp else {
                        return true;
                    };
                    let key = (d.clone(), fp.key());
                    if let Some(ok) = t.seen.borrow().get(&key) {
                        return *ok;
                    }
                    let ok = resolver(d).same(fp);
                    t.seen.borrow_mut().insert(key, ok);
                    ok
                })
            }
        });
        if let Some(e) = hit {
            if verify_scheme_cache() {
                // A from-scratch derivation: no cache, no memo, and no
                // in-flight assumptions (validation above ensured none of
                // the entry's names is in flight).
                let scratch = Cx {
                    funcs: self.funcs,
                    by_name: self.by_name,
                    hosts: self.hosts,
                    structs: self.structs,
                    generics: self.generics,
                    variants: self.variants,
                    declared: self.declared,
                    protocols: self.protocols,
                    protocol_dispatch: self.protocol_dispatch,
                    infer: RefCell::new(Infer::checking(self.variants, self.generics)),
                    checking: true,
                    resolver: Some(resolver),
                    derived: RefCell::new(HashMap::default()),
                    assumptions: RefCell::new(HashMap::default()),
                    avoid_gen: RefCell::new(Vec::new()),
                    track: None,
                    lists: false,
                    nonempty: RefCell::new(Vec::new()),
                    reassigned: RefCell::new(Vec::new()),
                    new_arrays: RefCell::new(Vec::new()),
                    attempts: RefCell::default(),
                };
                let fresh = resolver(name)
                    .lambda()
                    .and_then(lambda_parts)
                    .and_then(|(params, body)| scratch.check_callee(name, &params, &body).ok());
                assert_eq!(
                    fresh.as_ref().map(infer::scheme_name),
                    e.scheme.as_ref().map(infer::scheme_name),
                    "scheme cache (#702): stale derived scheme for `{name}`"
                );
            }
            t.add_deps(&e.deps);
            t.meta
                .borrow_mut()
                .insert(name.to_string(), Some(e.deps.clone()));
            return e.scheme;
        }
        // Whatever was cached for `name` no longer holds: drop it now, so a
        // tainted re-derivation below cannot leave it behind.
        t.cache.borrow_mut().remove(name);
        let callee = resolver(name);
        let parts = callee.lambda().and_then(lambda_parts);
        let mut own_deps = HashMap::default();
        own_deps.insert(name.to_string(), DepFp::Callee(callee));
        t.frames.borrow_mut().push(Frame {
            own: name.to_string(),
            deps: own_deps,
            tainted: false,
        });
        let derived = match parts {
            Some((params, body)) => self.check_callee(name, &params, &body).ok(),
            None => None,
        };
        let frame = t.frames.borrow_mut().pop().expect("derive frame");
        let deps: Rc<[Dep]> = frame.deps.into_iter().collect();
        t.add_deps(&deps);
        let clean = !frame.tainted && derived.as_ref().is_none_or(infer::Scheme::is_closed);
        if clean {
            t.cache.borrow_mut().insert(
                name,
                CachedScheme {
                    scheme: derived.clone(),
                    deps: deps.clone(),
                    world: t.world,
                },
            );
            t.meta.borrow_mut().insert(name.to_string(), Some(deps));
        } else {
            t.meta.borrow_mut().insert(name.to_string(), None);
        }
        derived
    }

    /// Check a callee's own body inside this run and return its generalized
    /// scheme. The callee's fresh variables join `avoid_gen` for the duration
    /// (so deeper callees don't quantify them), and its arrow is generalized
    /// avoiding every *enclosing* in-flight variable.
    fn check_callee(
        &self,
        name: &str,
        params: &[String],
        body: &[LispVal],
    ) -> Result<infer::Scheme, String> {
        if body.is_empty() {
            return Err("empty body".to_string());
        }
        let ptys: Vec<Ty> = params.iter().map(|_| self.fresh()).collect();
        let ret = self.fresh();
        let own_vars: Vec<u32> = ptys
            .iter()
            .chain(std::iter::once(&ret))
            .filter_map(|t| match t {
                Ty::Var(v) => Some(*v),
                _ => None,
            })
            .collect();
        let assumed = Ty::Fn(ptys.clone(), Box::new(ret.clone()));
        self.assumptions
            .borrow_mut()
            .insert(name.to_string(), assumed);
        self.avoid_gen.borrow_mut().extend(own_vars.iter().copied());
        let vars: Scope = params.iter().cloned().zip(ptys.iter().cloned()).collect();
        let mark = self.infer.borrow().mark();
        let tainted = self.attempts.borrow().tainted.len();
        // The slots of the caller's scope are not this body's.
        let pending = self.reassigned.take();
        let check = || {
            let bt = self.elab_function_body(name, &vars, body)?;
            let wbt = self.walk(&bt);
            // #336: for a SELF-RECURSIVE callee, a recursive call site
            // unifies against `ret` *while the body is still being
            // elaborated* — an ordinary sibling clause can concretize
            // `ret` before the body's OWN top-level honesty-rule join
            // (an outer nil-vs-non-list `if`, see `join_branch_types`)
            // gets to decide the honest answer is `any`. When that
            // happens, `bt` (the body's final, authoritative type) is
            // `any` even though `ret` already got pinned to something
            // concrete along the way; `unify(any, ret)` alone cannot
            // undo that (`any` only absorbs a *still-free* variable).
            // Trust `bt` and force `ret` back to `any` rather than let
            // the internal concretization leak into the generalized
            // scheme.
            // #505: the same holds when `ret` is still free — `unify(any,
            // ret)` would leave it free and generalization would turn the
            // gradual `any` into a `∀` any caller could instantiate.
            if matches!(wbt, Ty::Any) {
                if let Ty::Var(id) = &ret {
                    self.infer.borrow_mut().force_any(*id);
                }
            } else {
                self.unify(&bt, &ret)
                    .map_err(|_| "return type mismatch across branches".to_string())?;
            }
            Ok(bt)
        };
        let outcome = self.with_widen_policies(name, check);
        if outcome.is_err() {
            // The call is gradual, so nothing half learned may remain.
            self.forget_since(mark, tainted);
        }
        *self.reassigned.borrow_mut() = pending;
        self.assumptions.borrow_mut().remove(name);
        {
            let mut avoid = self.avoid_gen.borrow_mut();
            avoid.retain(|v| !own_vars.contains(v));
        }
        // The body's own type, not `ret`: a nested `any` that met a specific
        // assumption is in the former only.
        let arrow = Ty::Fn(ptys, Box::new(outcome?));
        let inf = self.infer.borrow();
        Ok(inf.generalize_avoiding(&arrow, &self.avoid_gen.borrow()))
    }

    /// Whether `name` resolves to an operative or macro, recorded as a
    /// dependency of the derivation in flight.
    fn operative_head(&self, name: &str) -> bool {
        let Some(callee @ Callee::Operative) = self.resolver.map(|r| r(name)) else {
            return false;
        };
        if let Some(t) = &self.track {
            t.add_deps(&[(name.to_string(), DepFp::Callee(callee))]);
        }
        true
    }

    /// Elaborate `forms` in `scope` extended with `vars` as `any` (nothing is
    /// known of them), discarding the types.
    fn elab_under(
        &self,
        vars: Vec<String>,
        forms: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(), String> {
        let saved = scope.len();
        scope.extend(vars.into_iter().map(|v| (v, Ty::Any)));
        *max = (*max).max(scope.len());
        for f in forms {
            self.elab(f, scope, max)?;
        }
        scope.truncate(saved);
        Ok(())
    }

    /// The names a list of binders introduces: a symbol, the symbol a
    /// `(name ...)` element starts with, and a rest variable in tail position
    /// (`(a . r)`, or `r` alone). Lambda-list markers are harmless.
    fn binder_names(list: &LispVal) -> Vec<String> {
        let mut names = Vec::new();
        let mut cur = list;
        while let LispVal::Cons(c) = cur {
            match &c.car {
                LispVal::Symbol(s) => names.push(s.borrow().name.clone()),
                LispVal::Cons(b) => {
                    if let LispVal::Symbol(s) = &b.car {
                        names.push(s.borrow().name.clone());
                    }
                }
                _ => {}
            }
            cur = &c.cdr;
        }
        if let LispVal::Symbol(s) = cur {
            names.push(s.borrow().name.clone());
        }
        names
    }

    /// The evaluated parts of a quasiquote template: the operand of every
    /// `unquote`/`unquote-splicing`. There is no nesting level (KERNEL.md
    /// Part VI).
    fn elab_template(
        &self,
        form: &LispVal,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(), String> {
        let mut cur = form;
        while let LispVal::Cons(c) = cur {
            if let LispVal::Symbol(s) = &c.car
                && matches!(s.borrow().name.as_str(), "UNQUOTE" | "UNQUOTE-SPLICING")
                && let LispVal::Cons(rest) = &c.cdr
                && matches!(rest.cdr, LispVal::Nil)
            {
                self.elab(&rest.car, scope, max)?;
                return Ok(());
            }
            self.elab_template(&c.car, scope, max)?;
            cur = &c.cdr;
        }
        Ok(())
    }

    /// Checker-mode forms whose operands are not all code evaluated in the
    /// caller's scope (#793): binders, templates and definitions. `None` for
    /// any other head. The value is always `any`. Mirrored by
    /// `hm-elab-scoped-form` in lib/46-hm-check.lisp.
    fn elab_scoped_form(
        &self,
        head: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<Option<(Core, Ty)>, String> {
        let any = Ok(Some((Core::LitI(0), Ty::Any)));
        let special = matches!(
            head,
            "LAMBDA"
                | "QUASIQUOTE"
                | "FOR"
                | "PROG"
                | "HANDLER-CASE"
                | "VAU"
                | "$VAU"
                | "FEXPR"
                | "MACRO"
                | "LABEL"
                | "DEFINE"
                | "DEFEXPR"
                | "DEFMACRO"
                | "DEFUN*"
                | "DEFUN-TYPED"
                | "DECLARE-TYPED"
                | "DEFSTRUCT-TYPED"
        );
        // A local variable in head position is what gets called, whatever its
        // global namesake is, and nothing is known about its signature.
        if !special && scope.iter().any(|(n, _)| n == head) {
            for a in args {
                self.elab(a, scope, max)?;
            }
            return any;
        }
        match (head, args) {
            // `eval` runs in the caller's scope, so it may assign any variable
            // the code it is given names (#792).
            ("EVAL", [code, ..]) => {
                self.elab_under(Vec::new(), args, scope, max)?;
                match code {
                    LispVal::Number(_) | LispVal::Float(_) | LispVal::String(_) => {}
                    LispVal::Cons(c) if is_sym(&c.car, "QUOTE") => {
                        self.may_assign(&c.cdr, scope);
                    }
                    _ => self.may_assign_any(scope),
                }
            }
            ("LAMBDA", [params, body @ ..]) => {
                self.elab_under(Self::binder_names(params), body, scope, max)?;
            }
            ("QUASIQUOTE", [template]) => self.elab_template(template, scope, max)?,
            // (for (var start end [step]) body...), (dotimes (var count
            // [result]) body...), (dolist (var list [result]) body...): the
            // variable is bound in the body only, and in the result form.
            ("FOR" | "DOTIMES" | "DOLIST", [spec, body @ ..]) => {
                let parts = list_to_vec(spec);
                let [LispVal::Symbol(var), rest @ ..] = parts.as_slice() else {
                    return any;
                };
                let outer = if head == "FOR" {
                    rest.len()
                } else {
                    rest.len().min(1)
                };
                let var = var.borrow().name.clone();
                self.elab_under(Vec::new(), &rest[..outer], scope, max)?;
                self.elab_under(vec![var.clone()], body, scope, max)?;
                self.elab_under(vec![var], &rest[outer..], scope, max)?;
            }
            ("PROG", [vars, body @ ..]) => {
                self.elab_under(Self::binder_names(vars), body, scope, max)?;
            }
            ("HANDLER-CASE", [form, clauses @ ..]) => {
                self.elab(form, scope, max)?;
                for clause in clauses {
                    if let [_, vars, body @ ..] = list_to_vec(clause).as_slice() {
                        self.elab_under(Self::binder_names(vars), body, scope, max)?;
                    }
                }
            }
            _ if special => args.iter().for_each(|a| self.may_assign(a, scope)),
            _ => return Ok(None),
        }
        any
    }

    fn elab_call(
        &self,
        name: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let id = match self.by_name.get(name) {
            Some(id) => {
                // The function being checked, through its placeholder: a
                // callee derivation that reads it depends on this run (#702).
                if let Some(t) = &self.track
                    && *id == t.top_id
                {
                    t.taint_all();
                }
                self.note_decl_dep(name);
                *id
            }
            // A typed host intrinsic (#430): a known callee with a native
            // signature. Lisp-defined typed functions of the same name win
            // (they are the later, in-image definition).
            None if self.hosts.contains_key(name) => {
                // A typed definition of this name would take precedence.
                self.note_decl_dep(name);
                return self.elab_host_call(&self.hosts[name].clone(), args, scope, max);
            }
            // A typed PROTOCOL (0.3): several instance schemes, selected by
            // the first argument's inferred shape. A resolved argument with
            // no matching instance is the census's promised misuse error;
            // an unresolved argument falls back to the shared result type
            // when the instances agree on one, else Any.
            None if self.checking && self.protocols.contains_key(name) => {
                self.note_decl_dep(name);
                return self.elab_protocol_call(name, args, scope, max);
            }
            // A **declared** scheme (experimental rows): the Lisp layer asserted
            // this callee's type (e.g. a row-polymorphic concept accessor), so
            // instantiate it, demand it of the arguments, and yield its result
            // type. Checker-only: codegen still rejects unknown calls.
            None if self.checking && self.declared.contains_key(name) => {
                self.note_decl_dep(name);
                let inst = {
                    let mut inf = self.infer.borrow_mut();
                    inf.instantiate(&self.declared[name])
                };
                match inst {
                    Ty::Fn(ps, ret) => {
                        if ps.len() != args.len() {
                            return Err(format!(
                                "`{name}` expects {} args, got {} (declared type)",
                                ps.len(),
                                args.len()
                            ));
                        }
                        self.elab_args(name, args, &ps, scope, max)?;
                        return Ok((Core::LitI(0), *ret));
                    }
                    // A declared non-arrow type says nothing useful about a
                    // call; stay gradual.
                    _ => {
                        for a in args {
                            self.elab(a, scope, max)?;
                        }
                        return Ok((Core::LitI(0), Ty::Any));
                    }
                }
            }
            // A macro, fexpr or `vau` operative with no rule of its own
            // (#775, #793): nothing says its operands are evaluated once, in
            // this scope, or at all. They are not elaborated, and the result
            // is unknown. A macro is not expanded here: expansion runs user
            // code, and the registry is borrowed for the whole check.
            None if self.checking && self.operative_head(name) => {
                args.iter().for_each(|a| self.may_assign(a, scope));
                return Ok((Core::LitI(0), Ty::Any));
            }
            // Derived schemes (#308): before conceding the gradual frontier,
            // try to derive the callee's own scheme — a recursion assumption,
            // a memoized result, or an on-demand check of its lambda body via
            // the resolver. This is what lets row types flow through helper
            // functions with no declare-type! axioms.
            None if self.checking => {
                if let Some(res) = self.derived_call(name, args, scope, max)? {
                    return Ok(res);
                }
                // Gradual frontier (#162): an unknown/untyped callee yields
                // `Any`. We still elaborate the arguments so type errors
                // *inside* them surface, but leave them unconstrained (the
                // callee makes no demand). The codegen path keeps rejecting
                // unknown calls.
                for a in args {
                    self.elab(a, scope, max)?;
                }
                return Ok((Core::LitI(0), Ty::Any));
            }
            // FUNCALL/APPLY are higher-order; they can't be compiled to native code
            // because the callee is a runtime value with no static type. Bounce the
            // call: elaborate args so inner type errors surface, yield Any. In
            // codegen mode the containing defun-typed will fail to resolve Any to a
            // concrete return type — use an untyped defun wrapper instead.
            None if matches!(name, "FUNCALL" | "APPLY") => {
                for a in args {
                    self.elab(a, scope, max)?;
                }
                return Ok((Core::LitI(0), Ty::Any));
            }
            // A builtin the checker types but codegen has no lowering for is
            // not an unknown function (#512): say what it is.
            None if checking_only_builtin(name) => {
                return Err(format!(
                    "builtin `{name}` is not supported in compiled code"
                ));
            }
            None => return Err(format!("call to unknown function `{name}`")),
        };
        let callee = &self.funcs[id];
        let params = callee.params.borrow().clone();
        let ret = callee.ret.borrow().clone();
        // Typed cons lists exist only in `defun-typed` code: any other codegen
        // path calling a list-typed function would put a list on its own
        // membrane, which only `defun-typed` opts into.
        if !self.checking
            && !self.lists
            && (mentions_list(&ret) || params.iter().any(|(_, t)| mentions_list(t)))
        {
            return Err(format!(
                "`{name}` takes or returns a typed list; only defun-typed code may call it natively"
            ));
        }
        if args.len() != params.len() {
            return Err(format!(
                "`{name}` expects {} args, got {}",
                params.len(),
                args.len()
            ));
        }
        // The function being checked, whose parameter types are still open.
        if self.checking && params.iter().any(|(_, t)| matches!(t, Ty::Var(_))) {
            let ps: Vec<Ty> = params.into_iter().map(|(_, t)| t).collect();
            self.elab_recursive_args(name, args, &ps, scope, max)?;
            return Ok((Core::LitI(0), ret));
        }
        let mut arg_cores = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let (ac, at) = self.elab(a, scope, max)?;
            if self.unify(&at, &params[i].1).is_err() {
                return Err(format!(
                    "`{name}` arg {i} expects {}, got {}",
                    ty_name(&params[i].1),
                    ty_name(&self.infer.borrow().zonk(&at))
                ));
            }
            arg_cores.push(ac);
        }
        Ok((Core::Call(id, arg_cores), ret))
    }

    /// A call to a typed host intrinsic (#430): arguments are elaborated and
    /// unified against the host signature (left to right, so inner type
    /// errors surface in source order); the node pins the [`HostFn`].
    fn elab_host_call(
        &self,
        h: &Rc<super::host::HostFn>,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let name = h.name();
        if args.len() != h.params().len() {
            return Err(format!(
                "`{name}` expects {} args, got {}",
                h.params().len(),
                args.len()
            ));
        }
        let mut cores = Vec::with_capacity(args.len());
        for (i, (a, pt)) in args.iter().zip(h.params()).enumerate() {
            let (ac, at) = self.elab(a, scope, max)?;
            if self.unify(&at, pt).is_err() {
                return Err(format!(
                    "`{name}` arg {i} expects {}, got {}",
                    ty_name(pt),
                    ty_name(&self.infer.borrow().zonk(&at))
                ));
            }
            cores.push(ac);
        }
        Ok((Core::HostCall(h.clone(), cores), h.ret().clone()))
    }

    /// `(char-code c)` : char -> int64. Widening: the char word already holds
    /// the byte value, so the core is reused unchanged, only its type changes.
    fn elab_char_code(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`char-code` expects 1 arg, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        // The evaluator's CHAR-CODE (`src/evaluator/builtins_core.rs`) accepts
        // a char *or* any non-empty string (the first char's code point). In
        // checker mode (`check-type`) that generosity must be preserved so the
        // checker never rejects a program the interpreter would run (#202,
        // #281): also accept a string / `(array char)` operand. In codegen
        // mode only a scalar `char` lowers to an unboxed word (a boxed
        // `LispVal::String`/array is not a scalar char), so the strict
        // char-only requirement stays there.
        if self.checking {
            let w = self.walk(&ta);
            let accepts = match &w {
                Ty::Char | Ty::Str | Ty::Any => true,
                Ty::Array(e) => matches!(**e, Ty::Char | Ty::Any | Ty::Var(_)),
                // An unconstrained variable defaults to char, as before.
                Ty::Var(_) => self.unify(&ta, &Ty::Char).is_ok(),
                _ => false,
            };
            if !accepts {
                return Err(format!(
                    "`char-code` expects char or string, got {:?}",
                    self.walk(&ta)
                ));
            }
            return Ok((a, Ty::Int64));
        }
        if self.unify(&ta, &Ty::Char).is_err() {
            return Err(format!(
                "`char-code` expects char, got {:?}",
                self.walk(&ta)
            ));
        }
        Ok((a, Ty::Int64))
    }

    /// `(code-char n)` : int64 -> char. Narrowing: mask the word to a byte.
    fn elab_code_char(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`code-char` expects 1 arg, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        if self.unify(&ta, &Ty::Int64).is_err() {
            return Err(format!(
                "`code-char` expects int64, got {:?}",
                self.walk(&ta)
            ));
        }
        // The evaluator returns a one-character string. Only `defun-typed`
        // code has the byte `char` instead.
        if self.checking {
            return Ok((a, Ty::Str));
        }
        if self.compiles_defun() {
            return Err(
                "`code-char` returns a string, which has no compiled form in a plain defun"
                    .to_string(),
            );
        }
        Ok((Core::ToChar(Box::new(a)), Ty::Char))
    }

    /// Is this the compilation of code that must behave exactly as it does
    /// interpreted, rather than of the typed dialect of `defun-typed`?
    fn compiles_defun(&self) -> bool {
        !self.checking && !self.lists
    }

    /// Record the element type of the array that `form` makes.
    fn note_new_array(&self, form: &LispVal, ty: &Ty) {
        if let Ty::Array(elem) = ty {
            self.note_elem(form, elem);
        }
    }

    /// Record the element type of the array that `form` makes or reduces.
    fn note_elem(&self, form: &LispVal, elem: &Ty) {
        if let (false, LispVal::Cons(cell)) = (self.checking, form) {
            let at = crate::Shared::as_ptr(cell) as usize;
            self.new_arrays.borrow_mut().push((at, elem.clone()));
        }
    }

    /// Note that `form`, whose head is one of [`SOMETIMES_FIXED`], was compiled
    /// in place, unless it became a call.
    fn in_place(
        &self,
        form: &LispVal,
        compiled: Result<(Core, Ty), String>,
    ) -> Result<(Core, Ty), String> {
        if matches!(&compiled, Ok((core, _)) if !matches!(core, Core::Call(..))) {
            self.note_elem(form, &Ty::Boxed);
        }
        compiled
    }

    /// The `(make-array n)` forms and array reductions met, with their element types resolved.
    pub(super) fn resolved_arrays(&self) -> Vec<(usize, Ty)> {
        self.new_arrays
            .borrow()
            .iter()
            .filter_map(|(at, elem)| Some((*at, self.resolve(elem).ok()?)))
            .collect()
    }

    /// `(array n)` / `(make-array n)` : int64 -> (array α). The element type is a
    /// fresh variable, unified at each `fetch`/`store` site and resolved before
    /// codegen (#137/#138 — element types are inferred, never annotated here).
    ///
    /// The slots of a new array are `()`, but compiled code has a word there
    /// that reads as 0. `filled` says that every slot is stored before the
    /// array is used ([`fills_first`]); a plain `defun` compiles only then.
    fn elab_array_new(
        &self,
        args: &[LispVal],
        filled: bool,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`array` expects 1 arg (size), got {}", args.len()));
        }
        let (n, tn) = self.elab(&args[0], scope, max)?;
        if self.unify(&tn, &Ty::Int64).is_err() {
            return Err(format!(
                "`array` size must be int64, got {:?}",
                self.walk(&tn)
            ));
        }
        if self.compiles_defun() && !filled {
            return Err("a new array's slots are (), which compiled code cannot \
                        represent; fill the array first, in a loop over its size"
                .to_string());
        }
        let elem = self.fresh();
        Ok((Core::ArrayNew(Box::new(n)), Ty::Array(Box::new(elem))))
    }

    /// `(fetch a i)` : (array α) int64 -> α. Bounds-checked at runtime.
    ///
    /// Issue #476: at a BOXED receiver, `a` is a handle to a general
    /// `LispVal::Array` (not the flat arena buffer this function otherwise
    /// indexes) — dispatches to [`Core::BoxedOp`]`(`[`BoxedOp::Aref`]`)`
    /// instead, per §1(a): the array crosses the boundary as one handle
    /// word, so indexing it is itself an intrinsic, never a
    /// materialize-then-`Core::ArrayGet` desugaring.
    fn elab_fetch(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`fetch` expects 2 args, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        let (i, ti) = self.elab(&args[1], scope, max)?;
        if matches!(self.walk(&ta), Ty::Boxed) {
            if self.unify(&ti, &Ty::Int64).is_err() {
                return Err(format!(
                    "`fetch` index must be int64, got {:?}",
                    self.walk(&ti)
                ));
            }
            return Ok((Core::BoxedOp(BoxedOp::Aref, vec![a, i]), Ty::Boxed));
        }
        let elem = self.fresh();
        if self.unify(&ta, &Ty::Array(Box::new(elem.clone()))).is_err() {
            return Err(format!(
                "`fetch` expects an array, got {:?}",
                self.walk(&ta)
            ));
        }
        if self.unify(&ti, &Ty::Int64).is_err() {
            return Err(format!(
                "`fetch` index must be int64, got {:?}",
                self.walk(&ti)
            ));
        }
        let rt = self.walk(&elem);
        if rt == Ty::Float32 {
            return Ok((Core::ArrayGetF32(Box::new(a), Box::new(i)), rt));
        }
        self.note_word_access(&rt);
        Ok((Core::ArrayGet(Box::new(a), Box::new(i)), rt))
    }

    /// Record a one-word-layout array access whose element type is not yet
    /// known (issue #425): it must not turn out to be the packed `float32`.
    fn note_word_access(&self, elem: &Ty) {
        if matches!(elem, Ty::Var(_)) {
            self.infer.borrow_mut().word_elems.push(elem.clone());
        }
    }

    /// After a codegen elaboration (issue #425): reject the definition if an
    /// array access was lowered with the one-word element layout before its
    /// element type was known and that type later resolved to the packed
    /// `float32`. The definition then stays interpreted (correct, slower);
    /// an annotation such as `(array float32)` on the array fixes it.
    pub(super) fn check_word_accesses(&self) -> Result<(), String> {
        let infer = self.infer.borrow();
        for t in &infer.word_elems {
            if infer.walk(t) == Ty::Float32 {
                return Err(
                    "an array is accessed before its element type is known to be \
                            float32 (packed); annotate it as (array float32)"
                        .to_string(),
                );
            }
        }
        Ok(())
    }

    /// `(store a i v)` : (array α) int64 α -> α. Evaluates to the stored value.
    ///
    /// Issue #476: at a BOXED receiver, dispatches to
    /// [`Core::BoxedOp`]`(`[`BoxedOp::Aset`]`)` — see [`Self::elab_fetch`]'s
    /// doc comment for why. `v` must itself be boxed (no silent int/float
    /// auto-boxing: `boxed` is never inferred, only where a signature writes
    /// it).
    fn elab_store(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 3 {
            return Err(format!("`store` expects 3 args, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        let (i, ti) = self.elab(&args[1], scope, max)?;
        let (v, tv) = self.elab(&args[2], scope, max)?;
        if matches!(self.walk(&ta), Ty::Boxed) {
            if self.unify(&ti, &Ty::Int64).is_err() {
                return Err(format!(
                    "`store` index must be int64, got {:?}",
                    self.walk(&ti)
                ));
            }
            if self.unify(&tv, &Ty::Boxed).is_err() {
                return Err(format!(
                    "`store` value type {:?} does not match element type boxed",
                    self.walk(&tv)
                ));
            }
            return Ok((Core::BoxedOp(BoxedOp::Aset, vec![a, i, v]), Ty::Boxed));
        }
        let elem = self.fresh();
        if self.unify(&ta, &Ty::Array(Box::new(elem.clone()))).is_err() {
            return Err(format!(
                "`store` expects an array, got {:?}",
                self.walk(&ta)
            ));
        }
        if self.unify(&ti, &Ty::Int64).is_err() {
            return Err(format!(
                "`store` index must be int64, got {:?}",
                self.walk(&ti)
            ));
        }
        // Issue #821: a store returns the value it was given and an ordinary
        // array keeps it as given, so a plain literal does not take the
        // element's type here as an operand of `+` does: `(aset a 0 5)` is
        // the plain 5. Well typed (a typed array converts it) unless out of
        // range, but not compiled: compiled code would answer, and write back
        // to an ordinary array, `5u8`.
        if let Ty::Sized(t) = self.walk(&elem)
            && let LispVal::Number(n) = &args[2]
        {
            self.check_sized_lit(t, *n, "store")?;
            if !self.checking {
                return Err(format!(
                    "`store` of the plain integer {n} into an array of {0}; write it as {n}{0}",
                    t.suffix()
                ));
            }
            return Ok((v, Ty::Int64));
        }
        if self.unify(&tv, &elem).is_err() {
            return Err(format!(
                "`store` value type {:?} does not match element type {:?}",
                self.walk(&tv),
                self.walk(&elem)
            ));
        }
        // An unknown value among specific ones: the array has no one element
        // type, under whatever names it is known here (#792).
        if self.checking && self.infer.borrow().loses_any(&tv, &elem) {
            let inf = self.infer.borrow();
            let shared = match inf.walk(&ta) {
                Ty::Array(e) => inf.last_var(&e),
                _ => None,
            };
            let mut reassigned = self.reassigned.borrow_mut();
            for (slot, (_, t)) in scope.iter().enumerate() {
                if shared.is_some_and(|v| inf.mentions(v, t)) {
                    reassigned.push(slot);
                }
            }
        }
        let rt = self.walk(&elem);
        if rt == Ty::Float32 {
            return Ok((Core::ArraySetF32(Box::new(a), Box::new(i), Box::new(v)), rt));
        }
        self.note_word_access(&rt);
        Ok((Core::ArraySet(Box::new(a), Box::new(i), Box::new(v)), rt))
    }

    /// `(array-length* a)` : (array α) -> int64.
    ///
    /// Issue #476: at a BOXED receiver, dispatches to
    /// [`Core::BoxedOp`]`(`[`BoxedOp::Len`]`)` — see [`Self::elab_fetch`]'s
    /// doc comment for why.
    fn elab_array_len(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`array-length*` expects 1 arg, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        if matches!(self.walk(&ta), Ty::Boxed) {
            return Ok((Core::BoxedOp(BoxedOp::Len, vec![a]), Ty::Int64));
        }
        let elem = self.fresh();
        if self.unify(&ta, &Ty::Array(Box::new(elem))).is_err() {
            return Err(format!(
                "`array-length*` expects an array, got {:?}",
                self.walk(&ta)
            ));
        }
        Ok((Core::ArrayLen(Box::new(a)), Ty::Int64))
    }

    /// `(equal a b)` at boxed operands (issue #476): `PartialEq for LispVal`
    /// (`src/lib.rs`) is the exact relation, so dispatches to
    /// [`Core::BoxedOp`]`(`[`BoxedOp::Equal`]`)`. Any other operand type
    /// combination is unchanged from before this dispatch existed — falls
    /// through to the ordinary call path (`EQUAL` has no declared/registered
    /// scheme, so codegen still rejects it and checking still degrades to
    /// `Any`, exactly as if this arm were absent).
    fn elab_equal(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() == 2 {
            let (a, ta) = self.elab(&args[0], scope, max)?;
            let (b, tb) = self.elab(&args[1], scope, max)?;
            if matches!(self.walk(&ta), Ty::Boxed) || matches!(self.walk(&tb), Ty::Boxed) {
                if self.unify(&ta, &Ty::Boxed).is_err() || self.unify(&tb, &Ty::Boxed).is_err() {
                    return Err(format!(
                        "`equal` operands disagree: {:?} vs {:?}",
                        self.walk(&ta),
                        self.walk(&tb)
                    ));
                }
                return Ok((Core::BoxedOp(BoxedOp::Equal, vec![a, b]), Ty::Bool));
            }
        }
        self.elab_call("EQUAL", args, scope, max)
    }

    /// `(hash-code x)` at a boxed operand (issue #476): calls
    /// `crate::hash_code` (the #474 implementation, extracted so the
    /// interpreter builtin and every typed tier agree bit-for-bit) via
    /// [`Core::BoxedOp`]`(`[`BoxedOp::Hash`]`)`. Any other operand type falls
    /// through to the ordinary call path, unchanged from before this
    /// dispatch existed.
    fn elab_hash_code(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() == 1 {
            let (a, ta) = self.elab(&args[0], scope, max)?;
            if matches!(self.walk(&ta), Ty::Boxed) {
                return Ok((Core::BoxedOp(BoxedOp::Hash, vec![a]), Ty::Int64));
            }
        }
        self.elab_call("HASH-CODE", args, scope, max)
    }

    /// `(array-add!/-sub!/-mul! out a b)` : (array α) (array α) (array α) ->
    /// (array α), α ∈ {int64, float64}. All three arrays must unify to the
    /// SAME element type; the op iterates `min(len out, len a, len b)`,
    /// wrapping (int) or ordinary (float) elementwise arithmetic, mutating
    /// `out` in place. Codegen-only: `α` must resolve to a concrete
    /// `int64`/`float64` here (not just unify — [`Self::resolve`] forces it),
    /// or this returns `Err` and the whole function falls back to
    /// interpreted, exactly like [`Self::elab_float`]/[`Self::elab_ash`]
    /// never silently coercing an unresolved/`any` operand.
    fn elab_array_map2(
        &self,
        op: BinOp,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 3 {
            return Err(format!(
                "array op expects 3 args (out a b), got {}",
                args.len()
            ));
        }
        let (out, tout) = self.elab(&args[0], scope, max)?;
        let (a, ta) = self.elab(&args[1], scope, max)?;
        let (b, tb) = self.elab(&args[2], scope, max)?;
        let elem = self.fresh();
        let arr_ty = Ty::Array(Box::new(elem.clone()));
        if self.unify(&tout, &arr_ty).is_err() {
            return Err(format!(
                "array op `out` must be an array, got {:?}",
                self.walk(&tout)
            ));
        }
        if self.unify(&ta, &arr_ty).is_err() {
            return Err(format!(
                "array op `a` must be an array of the same element type as `out`, got {:?}",
                self.walk(&ta)
            ));
        }
        if self.unify(&tb, &arr_ty).is_err() {
            return Err(format!(
                "array op `b` must be an array of the same element type as `out`, got {:?}",
                self.walk(&tb)
            ));
        }
        let elem_ty = self
            .resolve(&elem)
            .map_err(|e| format!("array op: cannot infer element type: {e}"))?;
        let kind = match elem_ty {
            Ty::Int64 => NumKind::I,
            Ty::Float64 => NumKind::F,
            Ty::Float32 => NumKind::F32,
            other => {
                return Err(format!(
                    "array op element type must resolve to int64, float64 or float32, got {other:?}"
                ));
            }
        };
        Ok((
            Core::ArrayMap2(op, kind, Box::new(out), Box::new(a), Box::new(b)),
            Ty::Array(Box::new(elem_ty)),
        ))
    }

    /// `(array-div!/-scale!/-fma!/-neg! out …)` (#394): every array operand
    /// unifies with one `(array α)`, the `array-scale!` factor with `α`;
    /// `α` must RESOLVE to int64/float64 (as for [`Self::elab_array_map2`]),
    /// and `array-div!` to float64 — int64 division stays interpreted, where
    /// the tree-walker rejects it.
    fn elab_array_op(
        &self,
        op: ArrOp,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        const NAMES: [&str; 4] = ["out", "a", "b", "c"];
        if args.len() != op.arity() {
            return Err(format!(
                "array op expects {} args, got {}",
                op.arity(),
                args.len()
            ));
        }
        let elem = self.fresh();
        let arr_ty = Ty::Array(Box::new(elem.clone()));
        let mut cores = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let (c, t) = self.elab(a, scope, max)?;
            if !op.operand_is_array(i) {
                if self.unify(&t, &elem).is_err() {
                    return Err(format!(
                        "array-scale! factor must have the array element type, got {:?}",
                        self.walk(&t)
                    ));
                }
            } else if self.unify(&t, &arr_ty).is_err() {
                return Err(format!(
                    "array op `{}` must be an array of the same element type as `out`, got {:?}",
                    NAMES[i],
                    self.walk(&t)
                ));
            }
            cores.push(c);
        }
        let elem_ty = self
            .resolve(&elem)
            .map_err(|e| format!("array op: cannot infer element type: {e}"))?;
        let kind = match elem_ty {
            Ty::Int64 if op == ArrOp::Div => {
                return Err("array-div! is float64-only; int64 stays interpreted".to_string());
            }
            Ty::Int64 => NumKind::I,
            Ty::Float64 => NumKind::F,
            Ty::Float32 => NumKind::F32,
            other => {
                return Err(format!(
                    "array op element type must resolve to int64, float64 or float32, got {other:?}"
                ));
            }
        };
        Ok((Core::ArrayOp(op, kind, cores), Ty::Array(Box::new(elem_ty))))
    }

    /// `(array-add/-sub/-mul a b)` (#394): a fresh array of
    /// `min(len a, len b)` elements holding `a[i] OP b[i]`, i.e.
    /// `(array-OP! (make-array (min (array-length* a) (array-length* b))) a b)`
    /// with `a`/`b` each evaluated once into a temp slot. Same element-type
    /// rule as [`Self::elab_array_map2`].
    fn elab_array_alloc(
        &self,
        op: BinOp,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!(
                "allocating array op expects 2 args (a b), got {}",
                args.len()
            ));
        }
        // Reserve the two temp slots BEFORE elaborating `a`/`b` (#501): `sa`
        // is live while `b` runs, so a temp user nested in `b` must take
        // slots above it rather than overwrite it.
        let base = scope.len();
        for _ in 0..2 {
            scope.push((String::new(), self.fresh()));
        }
        *max = (*max).max(scope.len());
        let (a, ta) = self.elab(&args[0], scope, max)?;
        let (b, tb) = self.elab(&args[1], scope, max)?;
        scope.truncate(base);
        let elem = self.fresh();
        let arr_ty = Ty::Array(Box::new(elem.clone()));
        if self.unify(&ta, &arr_ty).is_err() {
            return Err(format!(
                "array op `a` must be an array, got {:?}",
                self.walk(&ta)
            ));
        }
        if self.unify(&tb, &arr_ty).is_err() {
            return Err(format!(
                "array op `b` must be an array of the same element type as `a`, got {:?}",
                self.walk(&tb)
            ));
        }
        let elem_ty = self
            .resolve(&elem)
            .map_err(|e| format!("array op: cannot infer element type: {e}"))?;
        let kind = match elem_ty {
            Ty::Int64 => NumKind::I,
            Ty::Float64 => NumKind::F,
            Ty::Float32 => NumKind::F32,
            other => {
                return Err(format!(
                    "array op element type must resolve to int64, float64 or float32, got {other:?}"
                ));
            }
        };
        let rt = Ty::Array(Box::new(elem_ty));
        let (sa, sb) = (base, base + 1);
        let len = |s: usize| Box::new(Core::ArrayLen(Box::new(Core::Var(s))));
        let n = Core::If(
            Box::new(Core::Cmp(NumKind::I, CmpOp::Lt, len(sa), len(sb))),
            len(sa),
            len(sb),
        );
        let map = Core::ArrayMap2(
            op,
            kind,
            Box::new(Core::ArrayNew(Box::new(n))),
            Box::new(Core::Var(sa)),
            Box::new(Core::Var(sb)),
        );
        Ok((
            Core::Let(
                sa,
                Box::new(a),
                Box::new(Core::Let(sb, Box::new(b), Box::new(map))),
            ),
            rt,
        ))
    }

    /// Resolve the element type of an array reduction operand to a
    /// [`NumKind`]. The element type must already be determined by the
    /// function's other constraints, exactly as for `+` and the elementwise
    /// array ops: an unconstrained element is an elaboration error (the
    /// function stays interpreted) rather than a guess, so a reduction never
    /// commits to int64 for an array that turns out to hold floats.
    fn reduce_elem_kind(&self, elem: &Ty, what: &str) -> Result<(NumKind, Ty), String> {
        let elem_ty = self
            .resolve(elem)
            .map_err(|e| format!("{what}: cannot infer element type: {e}"))?;
        match elem_ty {
            Ty::Int64 => Ok((NumKind::I, Ty::Int64)),
            Ty::Float64 => Ok((NumKind::F, Ty::Float64)),
            Ty::Float32 => Ok((NumKind::F32, Ty::Float32)),
            other => Err(format!(
                "{what} element type must resolve to int64, float64 or float32, got {other:?}"
            )),
        }
    }

    /// `(array-sum a)` : (array int64) -> int64 | (array float64) -> float64.
    /// int64 wraps (exact in any order). float64 follows Fortran's `SUM`: the
    /// result approximates the mathematical sum and the order of additions is
    /// unspecified (see [`Core::ArraySum`]).
    fn elab_array_sum(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`array-sum` expects 1 arg, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        let elem = self.fresh();
        if self.unify(&ta, &Ty::Array(Box::new(elem.clone()))).is_err() {
            return Err(format!(
                "`array-sum` expects an (array int64) or (array float64) argument, got {:?}",
                self.walk(&ta)
            ));
        }
        let (kind, ty) = self.reduce_elem_kind(&elem, "`array-sum`")?;
        Ok((Core::ArraySum(kind, Box::new(a)), ty))
    }

    /// `(array-dot a b)` : (array T) (array T) -> T for T in {int64, float64}.
    /// Sum over `i in 0..min(len a, len b)` of `a[i] * b[i]`; same contract as
    /// [`Self::elab_array_sum`] (float: unspecified addition order, no FMA
    /// required or forbidden by the language).
    fn elab_array_dot(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`array-dot` expects 2 args, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        let (b, tb) = self.elab(&args[1], scope, max)?;
        let elem = self.fresh();
        let arr = Ty::Array(Box::new(elem.clone()));
        if self.unify(&ta, &arr).is_err() {
            return Err(format!(
                "`array-dot` expects an (array int64) or (array float64) first argument, got {:?}",
                self.walk(&ta)
            ));
        }
        if self.unify(&tb, &arr).is_err() {
            return Err(format!(
                "`array-dot` expects its second argument to have the first's element type, got {:?}",
                self.walk(&tb)
            ));
        }
        let (kind, ty) = self.reduce_elem_kind(&elem, "`array-dot`")?;
        Ok((Core::ArrayDot(kind, Box::new(a), Box::new(b)), ty))
    }

    // --- typed cons lists (defun-typed codegen) -------------------------------
    // A list is word 0 (`NIL`) or a pointer to a cell laid out like a 2-field
    // struct buffer: car at +8, cdr at +16, built by `Core::StructNew`. A
    // pair is the same cell, never `NIL`. Only scalar elements are allowed
    // (`is_list_elem`), so no cell ever points at another arena buffer except
    // through a cdr or a pair's list half.

    /// `(null x)` / `(endp x)` / `(consp x)` / `(not (null x))` on a local:
    /// `Some((slot, true))` when the slot is non-empty in the THEN branch,
    /// `Some((slot, false))` when in the ELSE branch.
    fn nonempty_fact(&self, cond: &LispVal, scope: &Scope) -> Option<(usize, bool)> {
        let items = list_to_vec(cond);
        let head = |v: &LispVal| match v {
            LispVal::Symbol(s) => Some(unaliased_head(&s.borrow().name)),
            _ => None,
        };
        let slot_of = |v: &LispVal| match v {
            LispVal::Symbol(s) => {
                let n = s.borrow().name.clone();
                scope.iter().rposition(|(m, _)| *m == n)
            }
            _ => None,
        };
        match items.as_slice() {
            [h, x] => match head(h)?.as_str() {
                "NULL" | "ENDP" => Some((slot_of(x)?, false)),
                "CONSP" => Some((slot_of(x)?, true)),
                "NOT" => {
                    let inner = list_to_vec(x);
                    match inner.as_slice() {
                        [h2, y] if matches!(head(h2)?.as_str(), "NULL" | "ENDP") => {
                            Some((slot_of(y)?, true))
                        }
                        _ => None,
                    }
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Elaborate `form` with `fact`'s slot known non-empty. The fact holds
    /// only if `form` never assigns the slot (checked on the produced Core,
    /// which sees every assignment however it was spelled); if it does and
    /// a `car` relied on the fact, the definition is rejected.
    fn with_fact(
        &self,
        fact: Option<(usize, bool)>,
        form: &LispVal,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let Some((slot, _)) = fact else {
            return self.elab(form, scope, max);
        };
        let depth = {
            let mut ne = self.nonempty.borrow_mut();
            ne.push((slot, false));
            ne.len()
        };
        let res = self.elab(form, scope, max);
        let used = {
            let mut ne = self.nonempty.borrow_mut();
            let used = ne.get(depth - 1).is_some_and(|f| f.1);
            ne.truncate(depth - 1);
            used
        };
        let (core, ty) = res?;
        if used && core_assigns_slot(&core, slot) {
            return Err(
                "`car` of a list not proven non-empty: the branch guarded by `null` also assigns the list"
                    .to_string(),
            );
        }
        Ok((core, ty))
    }

    /// Whether `slot` is proven non-empty here; marks the fact used.
    fn proven_nonempty(&self, core: &Core) -> bool {
        let Core::Var(slot) = core else {
            return false;
        };
        let mut ne = self.nonempty.borrow_mut();
        match ne.iter_mut().rev().find(|f| f.0 == *slot) {
            Some(f) => {
                f.1 = true;
                true
            }
            None => false,
        }
    }

    /// `(cons x y)`: a list cell, or a pair cell when the head is itself a
    /// list or the tail a known non-list (lists of lists do not compile, so
    /// a list head can only mean a pair).
    fn elab_tcons(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`cons` expects 2 args, got {}", args.len()));
        }
        let (a, ta) = self.elab(&args[0], scope, max)?;
        let (b, tb) = self.elab(&args[1], scope, max)?;
        let wa = self.walk(&ta);
        let wb = self.walk(&tb);
        let ty = if matches!(wa, Ty::List(_)) || Self::known_non_list(&wb) {
            Ty::Pair(Box::new(wa), Box::new(wb))
        } else {
            let lst = Ty::List(Box::new(ta));
            if self.unify(&tb, &lst).is_err() {
                return Err(format!(
                    "`cons`: tail {} is not a list of the head's type",
                    ty_name(&self.walk(&tb))
                ));
            }
            self.walk(&lst)
        };
        Ok((Core::StructNew(vec![a, b]), ty))
    }

    /// `(car x)`: a pair's first half, or a list's head — the latter only on
    /// a local proven non-empty (see [`Cx::nonempty_fact`]).
    fn elab_tcar(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`car` expects 1 arg, got {}", args.len()));
        }
        let (x, tx) = self.elab(&args[0], scope, max)?;
        if let Ty::Pair(a, _) = self.walk(&tx) {
            return Ok((Core::FieldGet(Box::new(x), 0), *a));
        }
        let elem = self.fresh();
        if self.unify(&tx, &Ty::List(Box::new(elem.clone()))).is_err() {
            return Err(format!(
                "`car` expects a list, got {}",
                ty_name(&self.walk(&tx))
            ));
        }
        if !self.proven_nonempty(&x) {
            return Err(
                "`car` of a list not proven non-empty (guard it: (if (null x) ... (car x)))"
                    .to_string(),
            );
        }
        Ok((Core::FieldGet(Box::new(x), 0), self.walk(&elem)))
    }

    /// `(cdr x)`: a pair's second half, or a list's tail (`NIL` of `NIL`).
    fn elab_tcdr(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`cdr` expects 1 arg, got {}", args.len()));
        }
        // Reserve the temp slot first (#501): it is live while `x` runs.
        let tmp = scope.len();
        scope.push((String::new(), self.fresh()));
        *max = (*max).max(scope.len());
        let res = self.elab(&args[0], scope, max);
        scope.truncate(tmp);
        let (x, tx) = res?;
        if let Ty::Pair(_, b) = self.walk(&tx) {
            return Ok((Core::FieldGet(Box::new(x), 1), *b));
        }
        let lst = Ty::List(Box::new(self.fresh()));
        if self.unify(&tx, &lst).is_err() {
            return Err(format!(
                "`cdr` expects a list, got {}",
                ty_name(&self.walk(&tx))
            ));
        }
        let ty = self.walk(&lst);
        if self.proven_nonempty(&x) {
            return Ok((Core::FieldGet(Box::new(x), 1), ty));
        }
        let var = || Box::new(Core::Var(tmp));
        Ok((
            Core::Let(
                tmp,
                Box::new(x),
                Box::new(Core::If(
                    Box::new(Core::Cmp(
                        NumKind::I,
                        CmpOp::Eq,
                        var(),
                        Box::new(Core::LitI(0)),
                    )),
                    Box::new(Core::LitI(0)),
                    Box::new(Core::FieldGet(var(), 1)),
                )),
            ),
            ty,
        ))
    }

    /// `(null x)` (`Eq`) / `(consp x)` (`Ne`): compare the list word with 0.
    fn elab_tnull(
        &self,
        args: &[LispVal],
        op: CmpOp,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`null` expects 1 arg, got {}", args.len()));
        }
        let (x, tx) = self.elab(&args[0], scope, max)?;
        if self.unify(&tx, &Ty::List(Box::new(self.fresh()))).is_err() {
            return Err(format!(
                "`null` expects a list, got {}",
                ty_name(&self.walk(&tx))
            ));
        }
        Ok((
            Core::Cmp(NumKind::I, op, Box::new(x), Box::new(Core::LitI(0))),
            Ty::Bool,
        ))
    }

    // --- checker-only list/pair forms (#162) -------------------------------
    // These run only in `checking` mode; the produced `Core` is a placeholder
    // (`LitI(0)`) since the checker never compiles — only the *types* matter.

    /// `(cons x xs)` : α (list α) -> (list α). The list-cons view (lamedh lists
    /// are nested conses); proper homogeneous lists are the useful case to check.
    fn elab_cons(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`cons` expects 2 args, got {}", args.len()));
        }
        let (_, tx) = self.elab(&args[0], scope, max)?;
        let (_, txs) = self.elab(&args[1], scope, max)?;
        // Dotted-pair view: a tail already known to be a non-list ground
        // type makes an improper pair, `(cons 'k 2)` : (pair symbol int64)
        // — the alist-cell case. An unknown tail keeps the list-cons view
        // (the useful default for inference through recursion).
        if Self::known_non_list(&self.walk(&txs)) {
            return Ok((Core::LitI(0), Ty::Pair(Box::new(tx), Box::new(txs))));
        }
        let lst = Ty::List(Box::new(tx));
        match self.join(&lst, &txs) {
            Ok(Ty::Any) => Ok((Core::LitI(0), Ty::List(Box::new(Ty::Any)))),
            Ok(joined) => Ok((Core::LitI(0), joined)),
            Err(_) => Err(format!(
                "`cons`: tail {:?} is not a list of the head's type",
                self.walk(&txs)
            )),
        }
    }

    /// `(car xs)` : (list α) -> α.
    fn elab_car(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`car` expects 1 arg, got {}", args.len()));
        }
        let (_, txs) = self.elab(&args[0], scope, max)?;
        // Pair view: `(car cell)` on a known (pair a b) is a.
        if let Ty::Pair(a, _) = self.walk(&txs) {
            return Ok((Core::LitI(0), *a));
        }
        let elem = self.fresh();
        if self.unify(&txs, &Ty::List(Box::new(elem.clone()))).is_err() {
            return Err(format!("`car` expects a list, got {:?}", self.walk(&txs)));
        }
        Ok((Core::LitI(0), self.walk(&elem)))
    }

    /// `(cdr xs)` : (list α) -> (list α).
    fn elab_cdr(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`cdr` expects 1 arg, got {}", args.len()));
        }
        let (_, txs) = self.elab(&args[0], scope, max)?;
        // Pair view: `(cdr cell)` on a known (pair a b) is b.
        if let Ty::Pair(_, b) = self.walk(&txs) {
            return Ok((Core::LitI(0), *b));
        }
        let lst = Ty::List(Box::new(self.fresh()));
        if self.unify(&txs, &lst).is_err() {
            return Err(format!("`cdr` expects a list, got {:?}", self.walk(&txs)));
        }
        Ok((Core::LitI(0), self.walk(&lst)))
    }

    /// `(list e0 e1 …)` : all elements unified to α -> (list α). Empty → (list α).
    fn elab_list(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let mut tys = Vec::with_capacity(args.len());
        for a in args {
            tys.push(self.elab(a, scope, max)?.1);
        }
        let elem = self.infer.borrow_mut().join_all(&tys);
        let elem = elem.map_or(Ty::Any, |t| self.walk(&t));
        Ok((Core::LitI(0), Ty::List(Box::new(elem))))
    }

    /// `(null xs)` : (list α) -> bool.
    fn elab_null(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`null` expects 1 arg, got {}", args.len()));
        }
        let (_, txs) = self.elab(&args[0], scope, max)?;
        if self.unify(&txs, &Ty::List(Box::new(self.fresh()))).is_err() {
            return Err(format!("`null` expects a list, got {:?}", self.walk(&txs)));
        }
        Ok((Core::LitI(0), Ty::Bool))
    }

    /// Extract the quoted field symbol from a `record-ref`/`record-with`
    /// field position: `(quote f)`. A computed field expression falls back
    /// to the dynamic path (return None -> caller degrades to `Any`).
    fn quoted_field(arg: &LispVal) -> Option<String> {
        let items = list_to_vec(arg);
        match items.as_slice() {
            [LispVal::Symbol(q), LispVal::Symbol(f)] if q.borrow().name == "QUOTE" => {
                Some(f.borrow().name.clone())
            }
            _ => None,
        }
    }

    /// `(record-new 'brand v1 … vn)` : the branded constructor rule (issue
    /// #308) — looks the brand up in the registry, unifies each argument
    /// with its field type, and returns the NOMINAL Ty::Struct. This is
    /// what makes `record-new` values carry their brand in checked code:
    /// passing a same-shaped-but-differently-branded record where a
    /// specific brand is demanded is a static error. An unquoted/unknown
    /// brand degrades to `Any` (the dynamic frontier).
    fn elab_record_new(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.is_empty() {
            return Err("`record-new` expects a brand and field values".to_string());
        }
        let Some(brand) = Self::quoted_field(&args[0]) else {
            for a in &args[1..] {
                self.elab(a, scope, max)?;
            }
            return Ok((Core::LitI(0), Ty::Any));
        };
        let Some(def) = self.structs.get(&brand).cloned() else {
            // Parametric brand (0.3 HM generics): instantiate fresh type
            // arguments, demand the substituted field types, return the
            // application — `(record-new 'some v)` : (some α) with α = v's
            // type, absorbing into (option α) where demanded.
            if let Some(gdef) = self.generics.get(&brand).cloned() {
                if args.len() - 1 != gdef.fields.len() {
                    return Err(format!(
                        "`record-new`: {} has {} field(s), got {} value(s)",
                        brand,
                        gdef.fields.len(),
                        args.len() - 1
                    ));
                }
                let fresh: Vec<Ty> = (0..gdef.arity).map(|_| self.fresh()).collect();
                let m: HashMap<u32, Ty> =
                    (0..gdef.arity as u32).zip(fresh.iter().cloned()).collect();
                for (arg, (fname, fty)) in args[1..].iter().zip(gdef.fields.iter()) {
                    let (_, ta) = self.elab(arg, scope, max)?;
                    let want = Infer::subst_vars(fty, &m);
                    self.unify(&ta, &want).map_err(|e| {
                        format!("`record-new`: field {}: {e}", fname.to_lowercase())
                    })?;
                }
                return Ok((Core::LitI(0), Ty::App(gdef, fresh)));
            }
            // Unregistered at check time (e.g. forward use): dynamic frontier.
            for a in &args[1..] {
                self.elab(a, scope, max)?;
            }
            return Ok((Core::LitI(0), Ty::Any));
        };
        if args.len() - 1 != def.fields.len() {
            return Err(format!(
                "`record-new`: {} has {} field(s), got {} value(s)",
                brand,
                def.fields.len(),
                args.len() - 1
            ));
        }
        for (arg, (fname, fty)) in args[1..].iter().zip(def.fields.iter()) {
            let (_, ta) = self.elab(arg, scope, max)?;
            self.unify(&ta, fty)
                .map_err(|e| format!("`record-new`: field {}: {e}", fname.to_lowercase()))?;
        }
        Ok((Core::LitI(0), Ty::Struct(def)))
    }

    /// `(record-ref x 'f)` : (record ((f α)) ρ) → α — the checker-native row
    /// rule (issue #308). This is what makes row types DERIVED end-to-end:
    /// any function reading a field through the primitive infers an open
    /// record requirement with no declare-type! axioms. A struct argument
    /// satisfies it via subsumption (#299); a computed (non-quoted) field
    /// name degrades to `Any` like other dynamic frontiers.
    fn elab_record_ref(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`record-ref` expects 2 args, got {}", args.len()));
        }
        let (_, tx) = self.elab(&args[0], scope, max)?;
        let Some(field) = Self::quoted_field(&args[1]) else {
            return Ok((Core::LitI(0), Ty::Any));
        };
        let alpha = self.fresh();
        let rho = self.fresh();
        self.unify(
            &tx,
            &Ty::Record(vec![(field, alpha.clone())], Some(Box::new(rho))),
        )
        .map_err(|e| format!("`record-ref`: {e}"))?;
        Ok((Core::LitI(0), self.walk(&alpha)))
    }

    /// `(record-with x 'f v)` : (record ((f α)) ρ) α → same record type —
    /// typed functional update (issue #308).
    fn elab_record_with(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 3 {
            return Err(format!("`record-with` expects 3 args, got {}", args.len()));
        }
        let (_, tx) = self.elab(&args[0], scope, max)?;
        let (_, tv) = self.elab(&args[2], scope, max)?;
        let Some(field) = Self::quoted_field(&args[1]) else {
            return Ok((Core::LitI(0), Ty::Any));
        };
        let alpha = self.fresh();
        let rho = self.fresh();
        self.unify(
            &tx,
            &Ty::Record(vec![(field, alpha.clone())], Some(Box::new(rho))),
        )
        .map_err(|e| format!("`record-with`: {e}"))?;
        self.unify(&tv, &alpha)
            .map_err(|e| format!("`record-with`: replacement value: {e}"))?;
        Ok((Core::LitI(0), self.walk(&tx)))
    }

    /// `(cond (test body…) …)` : every clause body unifies to one result type;
    /// tests follow Lisp truthiness (any type). With no clause, `any`.
    ///
    /// #336 investigated extending the `if`-branch honesty-rule degrade
    /// (see `join_branch_types`) to `cond` too, but a self-recursive
    /// nil-on-miss helper's OWN clause join happens *before* `cond`'s
    /// result type is even computed: `check_callee`'s pre-allocated
    /// recursion-assumption return variable gets bound the moment a
    /// concrete sibling clause (e.g. `(equal … ) i)`) unifies with the
    /// recursive call's placeholder, which is exactly the ordinary,
    /// desired behavior for recursion — but it means the honesty-rule
    /// degrade (applied only to `cond`'s own *result*) arrives too late to
    /// keep that variable free, and downstream callers that legitimately
    /// relied on the pre-#336 all-gradual fallback (a failed derivation
    /// degrading the *caller's* call site to a free var) regress from
    /// CHECKED to a hard TYPE-ERROR (`string-index-of-aux` chains into
    /// `contains-p`, `$require-load`, `$module-qualified-p`). `if` has no
    /// such accumulator to corrupt (each `if` is a single two-way join), so
    /// it stays fixed; `cond` is deliberately left untouched here — a
    /// correct `cond` fix needs the self-recursion assumption itself to
    /// stay honest about nil-on-miss bodies (the ticket's own 0.4 direction
    /// "derive nil-on-miss bodies as no-result"), not a change local to the
    /// join. See the PR body for the full trace.
    fn elab_cond(
        &self,
        clauses: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let mut result = None;
        let mut had_clause = false;
        let mut nil_bodies = Vec::new();
        for clause in clauses {
            let parts = list_to_vec(clause);
            if parts.is_empty() {
                continue;
            }
            let saved = scope.len();
            let (_, test_ty) = self.elab(&parts[0], scope, max)?;
            // A clause with no body yields the test value; otherwise the body.
            let bt = if parts.len() == 1 {
                test_ty
            } else {
                self.elab_body(&parts[1..], scope, max)?.1
            };
            scope.truncate(saved);
            had_clause = true;
            if parts.len() > 1 && self.ends_in_bare_nil(&parts[parts.len() - 1]) {
                nil_bodies.push(bt);
                continue;
            }
            self.join_clause("cond", &mut result, &bt)?;
        }
        self.join_nil_clauses("cond", &mut result, nil_bodies)?;
        if had_clause {
            Ok((Core::LitI(0), result.unwrap_or(Ty::Any)))
        } else {
            Ok((Core::LitI(0), Ty::Any))
        }
    }

    /// Checker-mode `(case key (data body…) …)` (#404): the key is
    /// elaborated, the clause selectors are quoted data (never evaluated),
    /// and every clause body joins to one result type — as `cond` does. An
    /// empty clause body yields nil at runtime and is `Any`. Previously the
    /// selectors were elaborated as calls, a false TYPE-ERROR.
    fn elab_case_check(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let Some(key) = args.first() else {
            return Err("`case` needs a key".to_string());
        };
        self.elab(key, scope, max)?;
        let mut result = None;
        let mut had_clause = false;
        let mut nil_bodies = Vec::new();
        for clause in &args[1..] {
            let parts = list_to_vec(clause);
            if parts.is_empty() {
                continue;
            }
            let saved = scope.len();
            let bt = if parts.len() == 1 {
                Ty::Any
            } else {
                self.elab_body(&parts[1..], scope, max)?.1
            };
            scope.truncate(saved);
            had_clause = true;
            if parts.len() > 1 && self.ends_in_bare_nil(&parts[parts.len() - 1]) {
                nil_bodies.push(bt);
                continue;
            }
            self.join_clause("case", &mut result, &bt)?;
        }
        self.join_nil_clauses("case", &mut result, nil_bodies)?;
        if had_clause {
            Ok((Core::LitI(0), result.unwrap_or(Ty::Any)))
        } else {
            Ok((Core::LitI(0), Ty::Any))
        }
    }

    /// Join the bare-`nil` clause bodies of a `cond`/`case` (#505), deferred
    /// until every other clause has joined: `nil` is also false, so once the
    /// other clauses settled on `bool` a nil clause is that boolean's false.
    /// Otherwise each unifies as an empty list exactly as an in-order clause
    /// would (unification order does not change the outcome).
    fn join_nil_clauses(
        &self,
        form: &str,
        result: &mut Option<Ty>,
        nil_bodies: Vec<Ty>,
    ) -> Result<(), String> {
        for bt in nil_bodies {
            if !matches!(result, Some(t) if matches!(self.walk(t), Ty::Bool)) {
                self.join_clause(form, result, &bt)?;
            }
        }
        Ok(())
    }

    /// Join one more clause body, of type `bt`, into `result`.
    fn join_clause(&self, form: &str, result: &mut Option<Ty>, bt: &Ty) -> Result<(), String> {
        let joined = match result.as_ref() {
            None => self.walk(bt),
            Some(r) => self.join(r, bt).map_err(|_| {
                format!(
                    "`{form}` clauses disagree: {:?} vs {:?}",
                    self.walk(bt),
                    self.walk(r)
                )
            })?,
        };
        *result = Some(joined);
        Ok(())
    }

    /// `(variant-case x (ctor (vars…) body…) … [(else body…)])` — the sum
    /// eliminator (#350). The scrutinee unifies with each clause ctor's
    /// OWNING variant (so mixed-variant clauses clash and constructing a
    /// wrong-variant scrutinee is caught); clause vars bind positionally to
    /// the ctor's field types; every clause body joins to one result type.
    /// Exhaustiveness stays a runtime concern — the vau errors, naming the
    /// missing brands. A ctor unknown at check time binds its vars `Any`
    /// (the gradual frontier) but its body is still checked and joined.
    fn elab_variant_case(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.is_empty() {
            return Err("`variant-case` expects a scrutinee and clauses".to_string());
        }
        let (_, tx) = self.elab(&args[0], scope, max)?;
        let mut result = None;
        let mut had_clause = false;
        for clause in &args[1..] {
            let parts = list_to_vec(clause);
            let Some(LispVal::Symbol(s)) = parts.first() else {
                return Err(
                    "`variant-case`: clause must start with a constructor or `else`".to_string(),
                );
            };
            let ctor = s.borrow().name.clone();
            let mut bound = Vec::new();
            let body = if ctor == "ELSE" {
                &parts[1..]
            } else {
                if parts.len() < 2 {
                    return Err(format!(
                        "`variant-case`: clause for {ctor} needs a binding list"
                    ));
                }
                let mut vars = Vec::new();
                for v in list_to_vec(&parts[1]) {
                    match v {
                        LispVal::Symbol(ref n) => vars.push(n.borrow().name.clone()),
                        other => {
                            return Err(format!(
                                "`variant-case`: clause for {ctor} binds a non-symbol {other:?}"
                            ));
                        }
                    }
                }
                let field_tys: Vec<Ty> = if let Some(def) = self.structs.get(&ctor) {
                    let owner = self.variants.values().find(|v| v.ctors.contains(&ctor));
                    let want = match owner {
                        Some(vd) => Ty::Variant(vd.clone()),
                        // A brand outside any variant (a plain record case
                        // via the same eliminator): demand the record itself.
                        None => Ty::Struct(def.clone()),
                    };
                    self.unify(&tx, &want)
                        .map_err(|e| format!("`variant-case`: scrutinee: {e}"))?;
                    def.fields.iter().map(|(_, t)| t.clone()).collect()
                } else if let Some(gdef) = self.generics.get(&ctor).cloned() {
                    // Parametric ctor (0.3 HM generics): instantiate the
                    // variant's parameters fresh; the scrutinee is the owning
                    // variant's application over them, and the clause's field
                    // types are the ctor's fields under the same instantiation.
                    let fresh: Vec<Ty> = (0..gdef.arity).map(|_| self.fresh()).collect();
                    let m: HashMap<u32, Ty> =
                        (0..gdef.arity as u32).zip(fresh.iter().cloned()).collect();
                    let want = match gdef.variant.as_deref().and_then(|v| self.generics.get(v)) {
                        Some(vg) => Ty::App(vg.clone(), fresh),
                        None => Ty::App(gdef.clone(), fresh),
                    };
                    self.unify(&tx, &want)
                        .map_err(|e| format!("`variant-case`: scrutinee: {e}"))?;
                    gdef.fields
                        .iter()
                        .map(|(_, t)| Infer::subst_vars(t, &m))
                        .collect()
                } else {
                    // Unregistered at check time: the gradual frontier.
                    vars.iter().map(|_| Ty::Any).collect()
                };
                if vars.len() != field_tys.len() {
                    return Err(format!(
                        "`variant-case`: clause for {ctor} binds {} var(s) but {ctor} has {} field(s)",
                        vars.len(),
                        field_tys.len()
                    ));
                }
                bound.extend(vars.into_iter().zip(field_tys));
                &parts[2..]
            };
            // An empty clause body yields nil at runtime; its type is `Any`.
            let bt = if body.is_empty() {
                Ty::Any
            } else {
                self.elab_with_vars(Site::form(clause), &bound, body, scope)?
            };
            self.join_clause("variant-case", &mut result, &bt)?;
            had_clause = true;
        }
        if had_clause {
            Ok((Core::LitI(0), result.unwrap_or(Ty::Any)))
        } else {
            Ok((Core::LitI(0), Ty::Any))
        }
    }

    /// `(when test body…)` / `(unless test body…)`: the test follows truthiness
    /// and the body is checked, but the value is the body *or* `nil`
    /// (heterogeneous), so the result is `any`.
    fn elab_when(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.is_empty() {
            return Err("`when`/`unless` need a condition".to_string());
        }
        self.elab(&args[0], scope, max)?;
        if args.len() > 1 {
            self.elab_body(&args[1..], scope, max)?;
        }
        Ok((Core::LitI(0), Ty::Any))
    }

    /// `(quote x)`: a quoted symbol is `symbol`, quoted `()` is a list, any other
    /// quoted datum is `any` (the checker does not model quoted structure).
    fn elab_quote(&self, args: &[LispVal]) -> Result<(Core, Ty), String> {
        let ty = match args.first() {
            Some(LispVal::Symbol(_)) => Ty::Symbol,
            Some(LispVal::Nil) => Ty::List(Box::new(self.fresh())),
            _ => Ty::Any,
        };
        Ok((Core::LitI(0), ty))
    }

    /// A unary float intrinsic `(op x)`: the argument must unify with
    /// `float64`, the result type is `result` (float64 or int64 per op). If the
    /// argument is not concretely float (e.g. an int-typed expression), the
    /// unify fails and the whole function falls back to interpreted — the
    /// argument is never silently coerced.
    fn elab_funary(
        &self,
        op: FUnOp,
        result: Ty,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`{op:?}` expects 1 argument, got {}", args.len()));
        }
        let (arg_core, arg_ty) = self.elab(&args[0], scope, max)?;
        // float32 (issue #425): the op runs in float64 on the exact widening
        // and a float result rounds once back to `f32` — what the evaluator
        // computes for a float32 argument. An int64 result needs no rounding.
        if self.walk(&arg_ty) == Ty::Float32 {
            let wide = Core::FUnary(op, Box::new(Self::widen32(arg_core)));
            return Ok(if result == Ty::Float64 {
                (Self::narrow32(wide), Ty::Float32)
            } else {
                (wide, result)
            });
        }
        self.unify(&arg_ty, &Ty::Float64)
            .map_err(|e| format!("float intrinsic argument must be float64: {e}"))?;
        Ok((Core::FUnary(op, Box::new(arg_core)), result))
    }

    /// `float32 -> float64`, exact (issue #425).
    fn widen32(c: Core) -> Core {
        Core::Conv(ConvOp::F32ToF64, Box::new(c))
    }

    /// `float64 -> float32`, round to nearest even (issue #425).
    fn narrow32(c: Core) -> Core {
        Core::Conv(ConvOp::F64ToF32, Box::new(c))
    }

    /// `(expt b e)` (#398) over concrete operand kinds, each combination
    /// mirroring one arm of the evaluator's `BuiltinFunc::Expt`:
    /// float^float = `powf`, float^int = `float_powi(b, e)` (#507), int^float =
    /// `(b as f64).powf(e)` — all `float64`, via the `jit_ftrans2` libm
    /// trampoline. int^int is not compiled: the evaluator returns an integer
    /// (or a float for a negative exponent) and raises on overflow.
    fn elab_expt(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`expt` expects 2 arguments, got {}", args.len()));
        }
        let (bc, tb) = self.elab(&args[0], scope, max)?;
        let (ec, te) = self.elab(&args[1], scope, max)?;
        let (bc, ec) = (Box::new(bc), Box::new(ec));
        let core = match (self.walk(&tb), self.walk(&te)) {
            (Ty::Float64, Ty::Float64) => Core::FBinary(FBinOp::Pow, bc, ec),
            (Ty::Float64, Ty::Int64) => Core::FBinary(FBinOp::PowI, bc, ec),
            (Ty::Int64, Ty::Float64) => {
                Core::FBinary(FBinOp::Pow, Box::new(Core::IntToFloat(bc)), ec)
            }
            // float32 (issue #425): float64 `pow` on the exact widenings,
            // rounded once to `f32` — the evaluator's float32 `expt` arms.
            (Ty::Float32, Ty::Int64) => {
                return Ok((
                    Self::narrow32(Core::FBinary(
                        FBinOp::PowI,
                        Box::new(Self::widen32(*bc)),
                        ec,
                    )),
                    Ty::Float32,
                ));
            }
            (Ty::Float32, Ty::Float32) => {
                return Ok((
                    Self::narrow32(Core::FBinary(
                        FBinOp::Pow,
                        Box::new(Self::widen32(*bc)),
                        Box::new(Self::widen32(*ec)),
                    )),
                    Ty::Float32,
                ));
            }
            (Ty::Int64, Ty::Float32) => {
                return Ok((
                    Self::narrow32(Core::FBinary(
                        FBinOp::Pow,
                        Box::new(Core::IntToFloat(bc)),
                        Box::new(Self::widen32(*ec)),
                    )),
                    Ty::Float32,
                ));
            }
            (Ty::Int64, Ty::Int64) => {
                return Err("`expt` of int64 by int64 stays interpreted".to_string());
            }
            (b, e) => {
                return Err(format!(
                    "`expt` needs concrete int64 or float64 operands, got {b:?} and {e:?}"
                ));
            }
        };
        Ok((core, Ty::Float64))
    }

    /// `(float x)`: int→float conversion, identity on a float. The argument's
    /// resolved kind decides: a `float64` argument elaborates to itself (no
    /// node); an `int64` argument gets an `IntToFloat` widening; anything else
    /// (unresolved/`any`) cannot be compiled, so the function stays interpreted.
    fn elab_float(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`float` expects 1 argument, got {}", args.len()));
        }
        let (arg_core, arg_ty) = self.elab(&args[0], scope, max)?;
        match self.walk(&arg_ty) {
            Ty::Float64 => Ok((arg_core, Ty::Float64)),
            Ty::Float32 => Ok((Self::widen32(arg_core), Ty::Float64)),
            Ty::Int64 => Ok((Core::IntToFloat(Box::new(arg_core)), Ty::Float64)),
            Ty::Sized(t) => Ok(Self::elab_float_sized(arg_core, t)),
            other => Err(format!(
                "`float` needs a concrete int64, float64, float32 or sized argument, got {other:?}"
            )),
        }
    }

    /// `(float x)` of a sized value (issue #821): the payload of a ≤32-bit
    /// width is the value sign- or zero-extended, so the signed widening is
    /// exact; `u64` converts its bits unsigned.
    fn elab_float_sized(arg_core: Core, t: crate::sized::IntTy) -> (Core, Ty) {
        if t == crate::sized::IntTy::U64 {
            (
                Core::Conv(ConvOp::U64ToF64, Box::new(arg_core)),
                Ty::Float64,
            )
        } else {
            (Core::IntToFloat(Box::new(arg_core)), Ty::Float64)
        }
    }

    /// `(float32 x)` (issue #425): round to the nearest `f32`. Identity on a
    /// `float32`; `F64ToF32` on a `float64`; a single `IntToF32` rounding on
    /// an `int64` (never via float64, which could round twice).
    fn elab_float32(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`float32` expects 1 argument, got {}", args.len()));
        }
        let (arg_core, arg_ty) = self.elab(&args[0], scope, max)?;
        match self.walk(&arg_ty) {
            Ty::Float32 => Ok((arg_core, Ty::Float32)),
            Ty::Float64 => Ok((Self::narrow32(arg_core), Ty::Float32)),
            Ty::Int64 => Ok((
                Core::Conv(ConvOp::IntToF32, Box::new(arg_core)),
                Ty::Float32,
            )),
            // A sized operand rounds once, from its exact payload (#821).
            Ty::Sized(crate::sized::IntTy::U64) => Ok((
                Core::Conv(ConvOp::U64ToF32, Box::new(arg_core)),
                Ty::Float32,
            )),
            Ty::Sized(_) => Ok((
                Core::Conv(ConvOp::IntToF32, Box::new(arg_core)),
                Ty::Float32,
            )),
            other => Err(format!(
                "`float32` needs a concrete int64, float64, float32 or sized argument, got {other:?}"
            )),
        }
    }

    /// Variadic bitwise fold (`logand`/`logior`/`logxor`): every argument must
    /// be `int64`, or all of one declared width (issue #821) — an integer
    /// literal beside a sized operand takes its type, out of range a
    /// definition-time error. Fold left into nested `Bin`s; a ≤32-bit sized
    /// fold narrows after every step. Zero args yields the op's identity
    /// element (`-1` for AND, `0` for OR/XOR), matching the evaluator.
    fn elab_bitwise(
        &self,
        op: BinOp,
        identity: i64,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.is_empty() {
            return Ok((Core::LitI(identity), Ty::Int64));
        }
        let name = match op {
            BinOp::BitAnd => "logand",
            BinOp::BitOr => "logior",
            _ => "logxor",
        };
        // Elaborate every argument first: the fold's width is the first sized
        // operand's, wherever it stands (`(logand a 200u8)` is a `u8` fold);
        // an int literal beside it takes that type, out of range a
        // definition-time error. No sized operand: the int64 fold as before.
        let mut elabed: Vec<(Core, Ty)> = Vec::with_capacity(args.len());
        for a in args {
            elabed.push(self.elab(a, scope, max)?);
        }
        let st = elabed.iter().find_map(|(_, t)| self.sized_ty(t));
        if let Some(st) = st {
            let k = Self::sized_kind(st);
            // Every argument, the first included, is of that width.
            let mut acc: Option<Core> = None;
            for (a, (c, mut t)) in args.iter().zip(elabed) {
                if let Some(n) = Self::int_literal(a) {
                    self.check_sized_lit(st, n, name)?;
                    t = Ty::Sized(st);
                }
                self.unify(&t, &Ty::Sized(st))
                    .map_err(|e| format!("bitwise op argument must be {}: {e}", st.suffix()))?;
                acc = Some(match acc {
                    None => c,
                    Some(acc) => {
                        Self::narrow_sized(st, Core::Bin(k, op, Box::new(acc), Box::new(c)))
                    }
                });
            }
            let acc = acc.ok_or("bitwise op without arguments")?;
            return Ok((acc, Ty::Sized(st)));
        }
        self.unify(&elabed[0].1, &Ty::Int64)
            .map_err(|e| format!("bitwise op argument must be int64: {e}"))?;
        let mut acc = elabed[0].0.clone();
        for (c, t) in elabed.iter().skip(1) {
            self.unify(t, &Ty::Int64)
                .map_err(|e| format!("bitwise op argument must be int64: {e}"))?;
            acc = Core::Bin(NumKind::I, op, Box::new(acc), Box::new(c.clone()));
        }
        Ok((acc, Ty::Int64))
    }

    /// `(ash n k)` — arithmetic shift. Compiles only when `k` is a compile-time
    /// integer constant in `-63..=63`: a positive `k` folds to a left shift, a
    /// negative to an arithmetic right shift by `-k`, `0` is the identity. A
    /// runtime or out-of-range shift is not compiled (the evaluator's `ash`
    /// masks/overflows/sign-fills past 63 — semantics the constant path sidesteps
    /// entirely), so the function stays interpreted.
    fn elab_ash(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 2 {
            return Err(format!("`ash` expects 2 arguments, got {}", args.len()));
        }
        let (n_core, n_ty) = self.elab(&args[0], scope, max)?;
        let k = match &args[1] {
            LispVal::Number(k) => *k,
            _ => {
                return Err(
                    "`ash` shift must be a compile-time integer constant to compile".to_string(),
                );
            }
        };
        // A sized value shifts on its payload word (issue #821): the count is
        // a plain integer, a positive count a left shift (flagging when bits
        // are lost, as the evaluator's `ash` does), a negative an arithmetic
        // — logical for `u64` — right shift that never flags. A ≤32-bit
        // width narrows back after the shift.
        if let Some(st) = self.sized_ty(&n_ty) {
            let kind = Self::sized_kind(st);
            if k == 0 {
                return Ok((n_core, Ty::Sized(st)));
            } else if (1..=63).contains(&k) {
                let bin = Core::Bin(kind, BinOp::Shl, Box::new(n_core), Box::new(Core::LitI(k)));
                return Ok((Self::narrow_sized(st, bin), Ty::Sized(st)));
            } else if (-63..=-1).contains(&k) {
                let bin = Core::Bin(
                    kind,
                    BinOp::AShr,
                    Box::new(n_core),
                    Box::new(Core::LitI(-k)),
                );
                return Ok((Self::narrow_sized(st, bin), Ty::Sized(st)));
            } else {
                return Err(format!(
                    "`ash` shift {k} outside the compilable range -63..=63"
                ));
            }
        }
        self.unify(&n_ty, &Ty::Int64)
            .map_err(|e| format!("`ash` value must be int64: {e}"))?;
        if k == 0 {
            Ok((n_core, Ty::Int64))
        } else if (1..=63).contains(&k) {
            Ok((
                Core::Bin(
                    NumKind::I,
                    BinOp::Shl,
                    Box::new(n_core),
                    Box::new(Core::LitI(k)),
                ),
                Ty::Int64,
            ))
        } else if (-63..=-1).contains(&k) {
            Ok((
                Core::Bin(
                    NumKind::I,
                    BinOp::AShr,
                    Box::new(n_core),
                    Box::new(Core::LitI(-k)),
                ),
                Ty::Int64,
            ))
        } else {
            Err(format!(
                "`ash` shift {k} outside the compilable range -63..=63"
            ))
        }
    }

    /// `(abs x)` → `(if (< x 0) (- x) x)` over `int64`/`float64`, as compilable
    /// Core. `Core::LitI(0)` is the zero for both kinds (all-zero bits bitcast
    /// to `+0.0`). Comparison-select, so `(abs NaN)` = `NaN` unchanged,
    /// matching the evaluator. The float else-branch is `x + 0`, as in
    /// lib/05-math.lisp, so `(abs -0.0)` = `+0.0` (#518).
    /// `x` is evaluated once into a temp slot (#397), so a compound argument
    /// (or one with a side effect, e.g. a `setq`) runs exactly once.
    fn elab_abs(
        &self,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.len() != 1 {
            return Err(format!("`abs` expects 1 argument, got {}", args.len()));
        }
        let (xc, tx) = self.elab(&args[0], scope, max)?;
        self.reject_boxed_arith_cmp(&tx)?;
        let rt = self
            .resolve(&tx)
            .map_err(|_| "`abs`: cannot infer operand type".to_string())?;
        let num = rt
            .as_num()
            .ok_or_else(|| format!("`abs` expects a numeric operand, got {rt:?}"))?;
        let k: NumKind = num.into();
        // Evaluate the argument once into a fresh slot (#397): a compound
        // argument is not recomputed in the test and both branches.
        let slot = self.temp_slot(scope, max, &rt);
        let x = || Box::new(Core::Var(slot));
        let cond = Core::Cmp(k, CmpOp::Lt, x(), Box::new(Core::LitI(0)));
        let neg = Core::Bin(k, BinOp::Sub, Box::new(Core::LitI(0)), x());
        // A ≤32-bit sized width negates on the payload and narrows back,
        // flagging when `-x` leaves the range (issue #821); `u64` is never
        // negative, so the else branch always runs there.
        let neg = match &rt {
            Ty::Sized(t) => Self::narrow_sized(*t, neg),
            _ => neg,
        };
        let pos = match k {
            NumKind::I | NumKind::U64 => x(),
            NumKind::F | NumKind::F32 => {
                Box::new(Core::Bin(k, BinOp::Add, x(), Box::new(Core::LitI(0))))
            }
        };
        let sel = Core::If(Box::new(cond), Box::new(neg), pos);
        Ok((Core::Let(slot, Box::new(xc), Box::new(sel)), rt))
    }

    /// `to-T`/`wrap-T`/`saturate-T` of an int64 or sized operand (issue
    /// #821). Codegen emits `Core::IntConv` — the range-checked `to-T`
    /// reports the evaluator's own out-of-range error (which names the
    /// value) from every tier; checking mode yields the result type.
    fn elab_int_conv(
        &self,
        head: &str,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        let Some((kind, target)) = parse_int_conv_name(head) else {
            return Err(format!("`{head}`: not an integer conversion"));
        };
        if args.len() != 1 {
            return Err(format!("`{head}` expects 1 argument, got {}", args.len()));
        }
        let (c, t) = self.elab(&args[0], scope, max)?;
        let spec = IntConvSpec {
            kind,
            target,
            src_u64: self.walk_with(&t, |w| matches!(w, Ty::Sized(crate::sized::IntTy::U64))),
        };
        let integer = self.walk_with(&t, |w| matches!(w, Ty::Int64 | Ty::Sized(_)));
        if self.checking && self.walk_with(&t, |w| matches!(w, Ty::Var(_) | Ty::Any)) {
            // Its type is not known: only that it is a number.
            self.infer.borrow_mut().require_numeric(&t)?;
        } else if !integer {
            return Err(format!(
                "`{head}` expects an integer operand, got {}",
                super::ty_name(&self.walk(&t))
            ));
        }
        if self.checking {
            return Ok((Core::LitI(0), spec.result_ty()));
        }
        Ok((Core::IntConv(spec, Box::new(c)), spec.result_ty()))
    }

    /// A fresh, never-named slot for a desugaring temp (#397). It is not left
    /// in `scope` (no source name can reach it); `max` grows so the frame
    /// reserves it.
    fn temp_slot(&self, scope: &mut Scope, max: &mut usize, ty: &Ty) -> usize {
        let slot = scope.len();
        scope.push((String::new(), ty.clone()));
        *max = (*max).max(scope.len());
        scope.pop();
        slot
    }

    /// One fold step of compiled float64 `max`/`min` (#530): IEEE 754-2019
    /// `maximum`/`minimum` on `a` (the argument) and `m` (the fold of the
    /// rest), both already in slots. A NaN on either side propagates; otherwise
    /// the larger (`max`) or smaller (`min`) value wins, and between `-0.0`
    /// and `+0.0` the sign decides (`-0.0 < +0.0`). The sign test is
    /// `(1.0 / a) < 0.0`, which is `-inf` exactly for `a = -0.0`; float
    /// division by zero is IEEE in every edition, so no branch is needed.
    ///
    /// ```text
    /// max: if a != a then a  elif m != m then m  elif a > m then a
    ///      elif m > a then m  elif 1/a < 0 then m  else a
    /// min: if a != a then a  elif m != m then m  elif a < m then a
    ///      elif m < a then m  elif 1/a < 0 then a  else m
    /// ```
    fn float_min_max_step(k: NumKind, is_max: bool, a: usize, m: usize) -> Core {
        let var = |s: usize| Box::new(Core::Var(s));
        let cmp = |op: CmpOp, x: usize, y: usize| Box::new(Core::Cmp(k, op, var(x), var(y)));
        let (strict, neg_zero_pick, other) = if is_max {
            (CmpOp::Gt, m, a)
        } else {
            (CmpOp::Lt, a, m)
        };
        // `1.0` and `0.0` at the operands' width (issue #425: a float32
        // step stays in f32; `1/a < 0` has the same answer in either width).
        let (one, zero) = match k {
            NumKind::F32 => (Core::LitI(from_f32(1.0) as i64), Core::LitI(0)),
            _ => (Core::LitF(1.0), Core::LitF(0.0)),
        };
        let recip = Box::new(Core::Bin(k, BinOp::Div, Box::new(one), var(a)));
        let a_is_neg_zero = Box::new(Core::Cmp(k, CmpOp::Lt, recip, Box::new(zero)));
        Core::If(
            cmp(CmpOp::Ne, a, a),
            var(a),
            Box::new(Core::If(
                cmp(CmpOp::Ne, m, m),
                var(m),
                Box::new(Core::If(
                    cmp(strict, a, m),
                    var(a),
                    Box::new(Core::If(
                        cmp(strict, m, a),
                        var(m),
                        Box::new(Core::If(a_is_neg_zero, var(neg_zero_pick), var(other))),
                    )),
                )),
            )),
        )
    }

    /// Variadic `(max a b …)` / `(min a b …)` over a shared `int64`/`float64`
    /// type, as compilable Core (`cmp` = `Gt` for max, `Lt` for min). Mirrors
    /// the evaluator's `max`/`min` in lib/05-math.lisp: arguments are evaluated
    /// once, left to right, then folded from the RIGHT, `acc[i] = step(arg[i],
    /// acc[i+1])`; one argument is itself. On `int64` each step is the plain
    /// comparison select `(if (cmp a m) a m)`. On `float64` each step is the
    /// IEEE 754-2019 `maximum`/`minimum` rule of `float_min_max_step`, which
    /// the evaluator also implements, so NaN and `-0.0`/`+0.0` agree. Every
    /// argument and every partial result lives in its own slot (#397), so
    /// nothing is recomputed. The arguments must share one type: an int
    /// literal beside a float64 operand is a type error, not a coercion (#530).
    fn elab_min_max_compiled(
        &self,
        cmp: CmpOp,
        args: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if args.is_empty() {
            return Err("compiled min/max needs at least 1 argument".to_string());
        }
        // Reserve one slot per argument, then one per fold step, BEFORE
        // elaborating the arguments (#501): a nested min/max/abs (or any
        // other temp user) then takes slots above these, so its lets cannot
        // overwrite an argument slot that is still live. The slots stay
        // reserved together while the nested lets are built.
        let base = scope.len();
        let n = args.len();
        for _ in 0..(2 * n) {
            scope.push((String::new(), self.fresh()));
        }
        *max = (*max).max(scope.len());
        let mut elabs = Vec::with_capacity(n);
        for a in args {
            elabs.push(self.elab(a, scope, max)?);
        }
        scope.truncate(base);
        for (_, t) in &elabs {
            self.reject_boxed_arith_cmp(t)?;
        }
        // Issue #530: an integer literal is NOT coerced beside a float64
        // operand. The operands must share one type, so `(max x 1)` with
        // `x: float64` is a type error in typed code (the untyped evaluator's
        // float contagion, `(max 0.5 1)` = `1.0`, is a separate path).
        // Beside a sized operand it takes that type, as for `+` (#821).
        if let Some(st) = elabs.iter().find_map(|(_, t)| self.sized_ty(t)) {
            for (a, (_, t)) in args.iter().zip(&mut elabs) {
                if let Some(n) = Self::int_literal(a) {
                    self.check_sized_lit(st, n, "min`/`max")?;
                    *t = Ty::Sized(st);
                }
            }
        }
        let ta = elabs[0].1.clone();
        for (_, t) in &elabs[1..] {
            self.unify(&ta, t)
                .map_err(|e| format!("min/max operands disagree: {e}"))?;
        }
        let rt = self
            .resolve(&ta)
            .map_err(|_| "min/max: cannot infer operand type".to_string())?;
        let num = rt
            .as_num()
            .ok_or_else(|| format!("min/max expects numeric operands, got {rt:?}"))?;
        let k: NumKind = num.into();
        let arg_slot = |i: usize| base + i;
        let acc_slot = |i: usize| base + n + i;
        // Innermost: fold from the right. acc[n-1] = arg[n-1];
        // acc[i] = step(arg[i], acc[i+1]). Int64: the comparison select
        // `if arg[i] cmp acc[i+1] then arg[i] else acc[i+1]`. Float64: the
        // IEEE maximum/minimum step (`float_min_max_step`).
        let is_max = matches!(cmp, CmpOp::Gt);
        let mut body = Core::Var(acc_slot(0));
        for i in 0..n - 1 {
            let sel = match k {
                // The comparison select is exact for a sized width too,
                // including `u64`'s unsigned kind (issue #821).
                NumKind::I | NumKind::U64 => {
                    let a = || Box::new(Core::Var(arg_slot(i)));
                    let m = || Box::new(Core::Var(acc_slot(i + 1)));
                    Core::If(Box::new(Core::Cmp(k, cmp, a(), m())), a(), m())
                }
                NumKind::F | NumKind::F32 => {
                    Self::float_min_max_step(k, is_max, arg_slot(i), acc_slot(i + 1))
                }
            };
            body = Core::Let(acc_slot(i), Box::new(sel), Box::new(body));
        }
        body = Core::Let(
            acc_slot(n - 1),
            Box::new(Core::Var(arg_slot(n - 1))),
            Box::new(body),
        );
        for (i, (c, _)) in elabs.into_iter().enumerate().rev() {
            body = Core::Let(arg_slot(i), Box::new(c), Box::new(body));
        }
        Ok((body, rt))
    }

    /// Elaborate a form whose value is discarded (a non-final body form, or
    /// any form of a `while`/`for` body). A `cond`/`when`/`unless`/`case`
    /// there desugars in statement mode (#404): every branch yields `false`,
    /// so branches of any type join and the nil-on-miss is representable.
    /// A `let`/`let*`/`let-typed`/`progn` there discards its last form's
    /// value too, so statement mode reaches through it (#513).
    fn elab_stmt(
        &self,
        form: &LispVal,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if !self.checking
            && let LispVal::Cons(_) = form
        {
            let items = list_to_vec(form);
            if let Some(LispVal::Symbol(s)) = items.first() {
                let head = s.borrow().name.clone();
                match head.as_str() {
                    "COND" | "WHEN" | "UNLESS" | "CASE" => {
                        let d = desugar_branch(&head, &items[1..], true)?;
                        return self.elab(&d, scope, max);
                    }
                    "LET" | "LET-TYPED" | "LET*" => {
                        if head == "LET*" {
                            check_let_star(&items[1..])?;
                        }
                        return self.elab_let(&head, &items[1..], true, scope, max);
                    }
                    "PROGN" => return self.elab_body_mode(&items[1..], true, scope, max),
                    // A discarded `if` need not join its branch types (#427):
                    // each arm becomes `(progn arm... false)`, so both are
                    // `bool` whatever the arms computed. Tail-position `if`
                    // still goes through `elab_if`'s join.
                    "IF" if items.len() == 4 => {
                        let arm = |a: &LispVal| branch_body(std::slice::from_ref(a), true);
                        let d = LispVal::list(vec![
                            items[0].clone(),
                            items[1].clone(),
                            arm(&items[2]),
                            arm(&items[3]),
                        ]);
                        return self.elab(&d, scope, max);
                    }
                    _ => {}
                }
            }
        }
        self.elab(form, scope, max)
    }

    /// A loop body: every form's value is discarded.
    fn elab_loop_body(
        &self,
        forms: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<Core, String> {
        if forms.is_empty() {
            return Err("empty body".to_string());
        }
        let mut cores = Vec::with_capacity(forms.len());
        for f in forms {
            cores.push(self.elab_stmt(f, scope, max)?.0);
        }
        Ok(if cores.len() == 1 {
            cores.pop().unwrap()
        } else {
            Core::Seq(cores)
        })
    }

    pub(super) fn elab_body(
        &self,
        forms: &[LispVal],
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        self.elab_body_mode(forms, false, scope, max)
    }

    /// A body whose last form is in statement mode when `stmt` (the body's
    /// own value is discarded, #513), else in value position.
    fn elab_body_mode(
        &self,
        forms: &[LispVal],
        stmt: bool,
        scope: &mut Scope,
        max: &mut usize,
    ) -> Result<(Core, Ty), String> {
        if forms.is_empty() {
            return Err("empty body".to_string());
        }
        let mut cores = Vec::with_capacity(forms.len());
        let mut last_ty = Ty::Int64;
        for (i, f) in forms.iter().enumerate() {
            let (c, t) = if stmt || i + 1 < forms.len() {
                self.elab_stmt(f, scope, max)?
            } else {
                self.elab(f, scope, max)?
            };
            cores.push(c);
            last_ty = t;
        }
        // A single form needs no wrapper; multiple forms sequence (earlier ones
        // run for their side effects, e.g. `store`), yielding the last's type.
        let core = if cores.len() == 1 {
            cores.pop().unwrap()
        } else {
            Core::Seq(cores)
        };
        Ok((core, last_ty))
    }
}

/// An un-interned symbol for elaborator-internal desugarings. The elaborator
/// resolves heads and variables by name, so no interning is needed.
fn synth_symbol(name: &str) -> LispVal {
    LispVal::Symbol(Shared::new(SharedCell::new(crate::Symbol {
        name: name.to_string(),
        plist: crate::ordered::OrderedMap::new(),
        value: None,
        id: 0,
        is_keyword: false,
        is_dynamic: false,
        proclaimed_at: 0,
        special_form: None,
        is_core: false,
    })))
}

fn is_sym(v: &LispVal, name: &str) -> bool {
    matches!(v, LispVal::Symbol(s) if s.borrow().name == name)
}

/// A branch body as one form. In statement mode (`stmt`) the value is
/// discarded, so the body is followed by `false` and every branch is `bool`.
/// An empty body is NIL, i.e. `false`.
fn branch_body(body: &[LispVal], stmt: bool) -> LispVal {
    if body.is_empty() {
        return synth_symbol("FALSE");
    }
    let mut v = vec![synth_symbol("PROGN")];
    v.extend(body.iter().cloned());
    if stmt {
        v.push(synth_symbol("FALSE"));
    }
    LispVal::list(v)
}

/// The name an operator head stands for. The library's macros name functions
/// through `$HYG-` aliases so a caller's local binding cannot capture them
/// (#794); to the checker and compiler `$HYG-CAR` is `CAR`. Mirrored by
/// `hm-unalias`.
fn unaliased_head(name: &str) -> String {
    name.strip_prefix("$HYG-").unwrap_or(name).to_string()
}

/// The arguments of `(array n)` / `(make-array n)`.
fn new_array_args(form: &LispVal) -> Option<Vec<LispVal>> {
    let LispVal::Cons(c) = form else { return None };
    (is_sym(&c.car, "ARRAY") || is_sym(&c.car, "MAKE-ARRAY")).then(|| list_to_vec(&c.cdr))
}

fn mentions_name(form: &LispVal, name: &str) -> bool {
    let mut cur = form;
    while let LispVal::Cons(c) = cur {
        if mentions_name(&c.car, name) {
            return true;
        }
        cur = &c.cdr;
    }
    is_sym(cur, name)
}

/// Does `form` contain `(setq name ...)`?
fn assigns_name(form: &LispVal, name: &str) -> bool {
    let LispVal::Cons(c) = form else { return false };
    if is_sym(&c.car, "SETQ") && matches!(&c.cdr, LispVal::Cons(d) if is_sym(&d.car, name)) {
        return true;
    }
    assigns_name(&c.car, name) || assigns_name(&c.cdr, name)
}

/// The variables of an array size that has the same value wherever they do:
/// an integer, a variable, or a sum, difference or product of those.
fn size_vars(size: &LispVal, out: &mut Vec<String>) -> bool {
    match size {
        LispVal::Number(_) => true,
        LispVal::Symbol(s) => {
            out.push(s.borrow().name.clone());
            true
        }
        LispVal::Cons(c) => {
            ["+", "-", "*", "1+", "1-"]
                .iter()
                .any(|op| is_op(&c.car, op))
                && list_to_vec(&c.cdr).iter().all(|a| size_vars(a, out))
        }
        _ => false,
    }
}

/// Is `v` the operator `name`, or the library macros' alias of it?
fn is_op(v: &LispVal, name: &str) -> bool {
    matches!(v, LispVal::Symbol(s) if unaliased_head(&s.borrow().name) == name)
}

/// `(store name i v)` with a value that does not read `name`: its index.
fn plain_store(form: &LispVal, name: &str) -> Option<LispVal> {
    match list_to_vec(form).as_slice() {
        [op, a, i, v]
            if (is_op(op, "STORE") || is_op(op, "ASET"))
                && is_sym(a, name)
                && !mentions_name(v, name) =>
        {
            Some(i.clone())
        }
        _ => None,
    }
}

/// Does a `let` body store every slot of the array bound to `name`, of size
/// `size`, before it uses the array in any other way? `hidden` are bindings
/// whose names the size does not see but the body does, `later` those after
/// the array's. Recognized, also inside `progn` and `let`: a loop over the
/// size that stores at its variable, and stores at each index of a literal
/// size.
fn fills_first(
    name: &str,
    size: &LispVal,
    hidden: &[LispVal],
    later: &[LispVal],
    body: &[LispVal],
) -> bool {
    let mut vars = Vec::new();
    if !size_vars(size, &mut vars) {
        return false;
    }
    let mut fill = Fill {
        name,
        sizes: vec![size.clone()],
        vars,
    };
    // The hidden bindings' initializers run before the array exists.
    hidden.iter().all(|b| fill.names_free(b)) && fill.bind(later) && fill.body(body)
}

/// The array that [`fills_first`] follows.
struct Fill<'a> {
    name: &'a str,
    /// Forms equal to its size.
    sizes: Vec<LispVal>,
    /// The variables they consist of.
    vars: Vec<String>,
}

impl Fill<'_> {
    /// Does the binding `b` leave the array and its size their names?
    fn names_free(&self, b: &LispVal) -> bool {
        let LispVal::Cons(c) = b else { return false };
        !is_sym(&c.car, self.name) && !self.vars.iter().any(|v| is_sym(&c.car, v))
    }

    fn changes_size(&self, form: &LispVal) -> bool {
        self.vars.iter().any(|v| assigns_name(form, v))
    }

    /// Enter the scope of `bindings`, unless they use the array or change what
    /// its size means. A variable bound to the size is another form of it, but
    /// not for its siblings: in a parallel `let` they do not see it.
    fn bind(&mut self, bindings: &[LispVal]) -> bool {
        let known = self.sizes.len();
        for b in bindings {
            if !self.names_free(b) || mentions_name(b, self.name) || self.changes_size(b) {
                return false;
            }
            if let [LispVal::Symbol(v), init] = list_to_vec(b).as_slice()
                && self.sizes[..known].contains(init)
            {
                self.sizes.push(LispVal::Symbol(v.clone()));
                self.vars.push(v.borrow().name.clone());
            }
        }
        true
    }

    fn body(&mut self, forms: &[LispVal]) -> bool {
        let literal = match self.sizes[0] {
            LispVal::Number(n) => Some(n),
            _ => None,
        };
        let mut stored = std::collections::BTreeSet::new();
        for form in forms {
            if literal == Some(stored.len() as i64) {
                return true;
            }
            if mentions_name(form, self.name) {
                match (plain_store(form, self.name), literal) {
                    (Some(LispVal::Number(i)), Some(n)) if (0..n).contains(&i) => {
                        stored.insert(i);
                    }
                    _ => return self.form(form),
                }
            }
            if self.changes_size(form) {
                return false;
            }
        }
        literal == Some(stored.len() as i64)
    }

    /// Does the one form `form` fill the array?
    fn form(&mut self, form: &LispVal) -> bool {
        match list_to_vec(form).as_slice() {
            [op, body @ ..] if is_op(op, "PROGN") => self.body(body),
            [op, bindings, body @ ..] if is_op(op, "LET") || is_op(op, "LET*") => {
                self.bind(&list_to_vec(bindings)) && self.body(body)
            }
            [op, spec, body @ ..] => self.fill_loop(op, &list_to_vec(spec), body),
            _ => false,
        }
    }

    /// Is this a `dotimes` or `for` over all indexes, each pass of which
    /// stores at the loop's variable and uses no other slot?
    fn fill_loop(&self, op: &LispVal, spec: &[LispVal], body: &[LispVal]) -> bool {
        let var = match spec {
            [LispVal::Symbol(v), count, ..] if is_op(op, "DOTIMES") && self.is_length(count) => v,
            [LispVal::Symbol(v), LispVal::Number(0), end, step @ ..]
                if is_op(op, "FOR")
                    && self.is_last(end)
                    && matches!(step, [] | [LispVal::Number(1)]) =>
            {
                v
            }
            _ => return false,
        };
        let var = &var.borrow().name;
        var != self.name
            && !body
                .iter()
                .any(|f| assigns_name(f, var) || rebinds_name(f, var))
            && self.pass_stores(body, var)
    }

    fn is_length(&self, form: &LispVal) -> bool {
        self.sizes.contains(form)
            || matches!(list_to_vec(form).as_slice(), [op, a]
                if is_op(op, "ARRAY-LENGTH*") && is_sym(a, self.name))
    }

    /// Is `form` the length minus one?
    fn is_last(&self, form: &LispVal) -> bool {
        let below = match list_to_vec(form).as_slice() {
            [op, n, LispVal::Number(1)] if is_op(op, "-") => self.is_length(n),
            [op, n] if is_op(op, "1-") => self.is_length(n),
            _ => false,
        };
        below
            || self
                .sizes
                .iter()
                .any(|size| match (form, size, list_to_vec(size).as_slice()) {
                    (LispVal::Number(last), LispVal::Number(n), _) => {
                        last.checked_add(1) == Some(*n)
                    }
                    (_, _, [op, n, LispVal::Number(1)] | [op, LispVal::Number(1), n])
                        if is_op(op, "+") =>
                    {
                        n == form
                    }
                    (_, _, [op, n]) if is_op(op, "1+") => n == form,
                    _ => false,
                })
    }

    /// Do `forms`, one pass of a loop over `var`, store at `var` before any
    /// other use of the array, and use only that slot afterwards?
    fn pass_stores(&self, forms: &[LispVal], var: &str) -> bool {
        let mut stored = false;
        for form in forms {
            if !mentions_name(form, self.name) {
                continue;
            }
            if stored {
                if !self.uses_only(form, var) {
                    return false;
                }
                continue;
            }
            stored = matches!(plain_store(form, self.name), Some(i) if is_sym(&i, var))
                || match list_to_vec(form).as_slice() {
                    [op, body @ ..] if is_op(op, "PROGN") => self.pass_stores(body, var),
                    [op, bindings, body @ ..] if is_op(op, "LET") || is_op(op, "LET*") => {
                        !mentions_name(bindings, self.name) && self.pass_stores(body, var)
                    }
                    [op, test, yes, no] if is_op(op, "IF") => {
                        !mentions_name(test, self.name)
                            && self.pass_stores(std::slice::from_ref(yes), var)
                            && self.pass_stores(std::slice::from_ref(no), var)
                    }
                    _ => false,
                };
            if !stored {
                return false;
            }
        }
        stored
    }

    /// Is every use of the array in `form` a `fetch` or `store` at `var`?
    fn uses_only(&self, form: &LispVal, var: &str) -> bool {
        if !mentions_name(form, self.name) {
            return true;
        }
        let items = list_to_vec(form);
        match items.as_slice() {
            [op, a, i]
                if (is_op(op, "FETCH") || is_op(op, "AREF"))
                    && is_sym(a, self.name)
                    && is_sym(i, var) =>
            {
                true
            }
            [op, a, i, v]
                if (is_op(op, "STORE") || is_op(op, "ASET"))
                    && is_sym(a, self.name)
                    && is_sym(i, var) =>
            {
                self.uses_only(v, var)
            }
            _ => !items.is_empty() && items.iter().all(|f| self.uses_only(f, var)),
        }
    }
}

/// Does `form` contain a list element `(name ...)`, the shape of a binding or
/// a loop's spec?
fn rebinds_name(form: &LispVal, name: &str) -> bool {
    list_to_vec(form)
        .iter()
        .any(|f| matches!(f, LispVal::Cons(c) if is_sym(&c.car, name)) || rebinds_name(f, name))
}

/// Parse a `to-T`/`wrap-T`/`saturate-T` conversion builtin name (issue #821):
/// `TO-U8`, `WRAP-S16`, `SATURATE-U64`, … Symbols are uppercased, so the
/// target suffix matches case-insensitively.
fn parse_int_conv_name(
    name: &str,
) -> Option<(crate::sized::IntConvKind, crate::sized::IntConvTarget)> {
    let (kind, suffix) = name.split_once('-')?;
    let kind = match kind {
        "TO" => crate::sized::IntConvKind::To,
        "WRAP" => crate::sized::IntConvKind::Wrap,
        "SATURATE" => crate::sized::IntConvKind::Saturate,
        _ => return None,
    };
    let target = crate::sized::IntConvTarget::ALL
        .into_iter()
        .find(|t| t.suffix().eq_ignore_ascii_case(suffix))?;
    Some((kind, target))
}

/// Lowering of the stdlib's small numeric predicates and successors to forms
/// the elaborator already types (#427): `zerop`, `plusp`, `minusp`, `onep`,
/// `evenp`, `oddp`, `1+`/`add1`, `1-`/`sub1`. Exactly one argument only (any
/// other arity keeps the ordinary unknown-call rejection). `zerop`/`evenp`/
/// `oddp` are integer-only in the evaluator, so their operand is pinned to
/// int64 and a float operand stays out of the typed tier.
/// Same stability assumption as `+`, `=` and `abs`: the names are treated as
/// the builtins (see #673 for redefinition). Mirrored by `hm-lower-small-numeric`.
fn lower_small_numeric(head: &str, args: &[LispVal]) -> Option<LispVal> {
    let [x] = args else { return None };
    let sym = |n: &str| synth_symbol(n);
    let int = |n: i64| LispVal::Number(n);
    let call = |h: &str, a: Vec<LispVal>| {
        let mut v = vec![sym(h)];
        v.extend(a);
        LispVal::list(v)
    };
    // `zerop`/`evenp`/`oddp` error on a float in the evaluator, so the operand
    // is pinned to int64, or to its own declared width (#821), by the
    // binding type `$INTEGER`: `(let-typed (($P $INTEGER x)) ...)`.
    let pin = |body: &dyn Fn(LispVal) -> LispVal| {
        let v = sym("$LOWER-ARG");
        let binding = LispVal::list(vec![v.clone(), sym("$INTEGER"), x.clone()]);
        call("LET-TYPED", vec![LispVal::list(vec![binding]), body(v)])
    };
    let x = x.clone();
    Some(match head {
        "ZEROP" => pin(&|v| call("=", vec![v, int(0)])),
        "PLUSP" => call(">", vec![x, int(0)]),
        "MINUSP" => call("<", vec![x, int(0)]),
        "ONEP" => call("=", vec![x, int(1)]),
        "1+" | "ADD1" => call("+", vec![x, int(1)]),
        "1-" | "SUB1" => call("-", vec![x, int(1)]),
        "EVENP" => pin(&|v| call("=", vec![call("REMAINDER", vec![v, int(2)]), int(0)])),
        "ODDP" => pin(&|v| {
            call(
                "NOT",
                vec![call("=", vec![call("REMAINDER", vec![v, int(2)]), int(0)])],
            )
        }),
        _ => return None,
    })
}

/// Codegen desugaring of `cond`/`when`/`unless`/`case` to nested `if` (#404),
/// matching lib/12-control.lisp. A missed branch is NIL, which native code
/// carries as `false`; so in value position a branch-form compiles only when
/// every branch is `bool` (otherwise `if` rejects the join and the function
/// stays interpreted). `case` compiles only for integer literal keys (EQUAL
/// on int64 is `=`). Mirrored by `hm-desugar-branch` in lib/46-hm-check.lisp.
fn desugar_branch(head: &str, args: &[LispVal], stmt: bool) -> Result<LispVal, String> {
    let if_ = |c: LispVal, t: LispVal, e: LispVal| LispVal::list(vec![synth_symbol("IF"), c, t, e]);
    match head {
        "WHEN" | "UNLESS" => {
            let Some(test) = args.first() else {
                return Err("`when`/`unless` need a condition".to_string());
            };
            let body = branch_body(&args[1..], stmt);
            Ok(if head == "WHEN" {
                if_(test.clone(), body, synth_symbol("FALSE"))
            } else {
                if_(test.clone(), synth_symbol("FALSE"), body)
            })
        }
        "COND" => {
            let mut acc = synth_symbol("FALSE");
            for clause in args.iter().rev() {
                let parts = list_to_vec(clause);
                let Some(test) = parts.first() else {
                    return Err("`cond`: empty clause".to_string());
                };
                acc = if is_sym(test, "T") {
                    if parts.len() == 1 {
                        synth_symbol("TRUE")
                    } else {
                        branch_body(&parts[1..], stmt)
                    }
                } else if parts.len() == 1 {
                    // A test-only clause yields the (bool) test value: true.
                    if_(test.clone(), synth_symbol("TRUE"), acc)
                } else {
                    if_(test.clone(), branch_body(&parts[1..], stmt), acc)
                };
            }
            Ok(acc)
        }
        "CASE" => {
            let Some(key) = args.first() else {
                return Err("`case` needs a key".to_string());
            };
            let k = synth_symbol("%CASE-KEY");
            // `case` compares with `eql`, `=` converts: they agree when the
            // key has the type of every datum, so the key is pinned to it
            // (#821). Without the pin, `(case 4.0 (4 …))` matched.
            let pin = std::cell::RefCell::new(None);
            let eq = |d: &LispVal| -> Result<LispVal, String> {
                let ty = match d {
                    LispVal::Number(_) => "INT64".to_string(),
                    LispVal::Sized(_) | LispVal::U64(_) => {
                        d.as_sized().map_or("INT64", |(t, _)| t.name()).to_string()
                    }
                    _ => return Err("`case`: only integer keys compile".to_string()),
                };
                if pin.borrow_mut().get_or_insert_with(|| ty.clone()) != &ty {
                    return Err("`case`: keys of different types".to_string());
                }
                Ok(LispVal::list(vec![synth_symbol("="), k.clone(), d.clone()]))
            };
            let mut clauses = vec![synth_symbol("COND")];
            for clause in &args[1..] {
                let parts = list_to_vec(clause);
                let Some(sel) = parts.first() else {
                    return Err("`case`: empty clause".to_string());
                };
                let test = if is_sym(sel, "T") || is_sym(sel, "OTHERWISE") {
                    synth_symbol("T")
                } else if let LispVal::Cons(_) = sel {
                    let mut or = vec![synth_symbol("OR")];
                    for d in list_to_vec(sel) {
                        or.push(eq(&d)?);
                    }
                    LispVal::list(or)
                } else {
                    eq(sel)?
                };
                let mut c = vec![test];
                if parts.len() == 1 {
                    // `(datum)` with no body yields NIL.
                    c.push(synth_symbol("FALSE"));
                } else {
                    c.extend(parts[1..].iter().cloned());
                }
                clauses.push(LispVal::list(c));
            }
            let cond = desugar_branch("COND", &list_to_vec(&LispVal::list(clauses))[1..], stmt)?;
            let (form, binding) = match pin.into_inner() {
                Some(ty) => ("LET-TYPED", vec![k, synth_symbol(&ty), key.clone()]),
                None => ("LET", vec![k, key.clone()]),
            };
            Ok(LispVal::list(vec![
                synth_symbol(form),
                LispVal::list(vec![LispVal::list(binding)]),
                cond,
            ]))
        }
        _ => unreachable!("desugar_branch: {head}"),
    }
}

/// The functions and macros that [`Cx::elab`] compiles in place: in typed code
/// their names keep the library's meaning when a program binds them to something
/// else. Special forms are left out, as they cannot be redefined. A call of a
/// typed function that runs as Lisp under a fuel budget uses this list.
pub(crate) const FIXED_OPERATORS: &[&str] = &[
    "+",
    "-",
    "*",
    "/",
    "QUOTIENT",
    "MOD",
    "REMAINDER",
    "REM",
    "<",
    ">",
    "<=",
    ">=",
    "=",
    "/=",
    "NOT",
    "WHEN",
    "UNLESS",
    "CASE",
    "DOTIMES",
    "CHAR-CODE",
    "CODE-CHAR",
    "ARRAY",
    "MAKE-ARRAY",
    "FETCH",
    "AREF",
    "STORE",
    "ASET",
    "ARRAY-LENGTH*",
    "EQUAL",
    "HASH-CODE",
    "SQRT",
    "FLOOR",
    "CEILING",
    "TRUNCATE",
    "SIN",
    "COS",
    "TAN",
    "EXP",
    "LOG",
    "EXPT",
    "ROUND",
    "FLOAT",
    "FLOAT32",
    "LOGAND",
    "LOGIOR",
    "LOGXOR",
    "ASH",
    "ABS",
    "MIN",
    "MAX",
    "ARRAY-ADD!",
    "ARRAY-SUB!",
    "ARRAY-MUL!",
    "ARRAY-DIV!",
    "ARRAY-SCALE!",
    "ARRAY-FMA!",
    "ARRAY-NEG!",
    "ARRAY-ADD",
    "ARRAY-SUB",
    "ARRAY-MUL",
    "ARRAY-SUM",
    "ARRAY-DOT",
    "CONS",
    "CAR",
    "FIRST",
    "CDR",
    "REST",
    "NULL",
    "ENDP",
    "CONSP",
    "ZEROP",
    "PLUSP",
    "MINUSP",
    "ONEP",
    "EVENP",
    "ODDP",
    "1+",
    "ADD1",
    "1-",
    "SUB1",
];

/// The [`FIXED_OPERATORS`] that are compiled in place only for some operand
/// types or in some definitions, and are calls of a typed function of that name
/// otherwise ([`Cx::in_place`] tells which).
pub(crate) const SOMETIMES_FIXED: &[&str] = &[
    "EQUAL",
    "HASH-CODE",
    "CONS",
    "CAR",
    "FIRST",
    "CDR",
    "REST",
    "NULL",
    "ENDP",
    "CONSP",
];

/// The builtins [`Cx::elab`] types only in checking mode (#162) — list/pair,
/// record, variant and string forms with no codegen lowering. In codegen mode
/// they fall through to the call rule, which reports them as unsupported in
/// compiled code rather than as unknown functions (#512). Heads with a codegen
/// arm of their own (`MIN`, `LOGAND`, `COND`, ...) never get here.
/// `lib/46-hm-check.lisp`'s `$hm-checking-only-builtins` is the portable twin.
pub(super) fn checking_only_builtin(name: &str) -> bool {
    matches!(
        name,
        "CONS"
            | "CAR"
            | "FIRST"
            | "CDR"
            | "REST"
            | "LIST"
            | "NULL"
            | "NULL?"
            | "ENDP"
            | "RECORD-REF"
            | "RECORD-NEW"
            | "RECORD-WITH"
            | "APPEND"
            | "CONCAT"
            | "GCD"
            | "LCM"
            | "QUOTE"
            | "VARIANT-CASE"
    )
}

/// The malformed-binding diagnostic, matching the interpreter's wording
/// (#830) and naming the offending binding. `LET-TYPED` also accepts the
/// three-element `(NAME TYPE VALUE)` shape, so its message says so. The
/// binding is rendered with the bounded printer: a shared structure must
/// not expand in full before truncation.
fn binding_shape_error(form: &str, binding: &LispVal) -> String {
    let s = crate::printer::print_limited(binding, 60);
    let shown = if s.chars().count() > 60 {
        format!("{}...", s.chars().take(57).collect::<String>())
    } else {
        s
    };
    if form == "LET-TYPED" {
        format!("LET-TYPED: each binding must be (NAME TYPE VALUE) or (NAME VALUE), got {shown}")
    } else {
        format!("{form}: each binding must be (NAME VALUE), got {shown}")
    }
}

/// Rejects `let*` shapes the evaluator's LET* does not accept (#522): it
/// needs a binding list and a body, and every binding is a `(name init)` pair,
/// so the typed `(name type init)` shape of `let-typed` does not leak into
/// `let*` (`elab_let`, which `let*` shares, accepts both).
/// Mirrored by `hm-check-let-star` in lib/46-hm-check.lisp.
fn check_let_star(args: &[LispVal]) -> Result<(), String> {
    if args.len() < 2 || !matches!(args[0], LispVal::Nil | LispVal::Cons(_)) {
        return Err("let* requires a binding list and at least one body form".to_string());
    }
    for b in list_to_vec(&args[0]) {
        if !matches!(list_to_vec(&b).as_slice(), [LispVal::Symbol(_), _]) {
            return Err(binding_shape_error("LET*", &b));
        }
    }
    Ok(())
}

thread_local! {
    static VERIFY_SCHEME_CACHE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SCHEME_CACHE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test hook (#702): while set on this thread, checker runs neither read nor
/// write the derived-scheme cache — the behavior before it existed, for
/// differential tests.
#[doc(hidden)]
pub fn set_scheme_cache_off(off: bool) {
    SCHEME_CACHE_OFF.with(|c| c.set(off));
}

pub(super) fn scheme_cache_off() -> bool {
    SCHEME_CACHE_OFF.with(std::cell::Cell::get)
}

/// Test hook (#702): while set on this thread, every reuse of a cached
/// derived scheme also derives it afresh and panics if the two differ.
#[doc(hidden)]
pub fn set_verify_scheme_cache(on: bool) {
    VERIFY_SCHEME_CACHE.with(|c| c.set(on));
}

fn verify_scheme_cache() -> bool {
    VERIFY_SCHEME_CACHE.with(std::cell::Cell::get)
}
