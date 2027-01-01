//! Native twins of hot stdlib list leaves (issue #724).
//!
//! `null`, `consp`, `listp`, the `c[ad]{2,4}r` family, `first`/`rest`/
//! `second`, `equal`, `member`, `reverse`, `filter`, `foldl-aux` ... are
//! DEFUNs in `lib/`, so every use used to be a full interpreted call. Their
//! Lisp definitions stay the source of truth (the portable checker, the SBCL
//! and asm ports and `see-type` all read them); what changes is the call:
//! [`Environment::register_stdlib_intrinsics`] records, per symbol, the exact
//! stdlib closure it holds after boot, and a compiled call site whose callee
//! is still *that* closure (`Shared::ptr_eq`) runs the native twin instead.
//! Redefining the name, shadowing it locally, or binding it to another
//! function makes the identity check fail and the call goes through the
//! ordinary path, so user-visible semantics are the Lisp definitions'.
//!
//! Each twin returns `None` when it does not cover the arguments (a string
//! for `reverse`): the caller then makes the ordinary call. Errors carry the
//! same messages the Lisp bodies raise (`CAR: expected a list, got …`).

use super::*;
use crate::Lambda;

/// Which native twin a registered stdlib closure has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intrinsic {
    /// `(null x)` = `(eq x nil)`.
    Null,
    /// `(consp x)` = `(not (atom x))`.
    Consp,
    /// `(listp x)` = `(or (null x) (consp x))`.
    Listp,
    /// A car/cdr composition; the bytes are the `a`/`d` letters of the
    /// name in order (`cadr` = `b"ad"`), applied right to left.
    Cxr(&'static [u8]),
    /// `(equal a b)`: structural equality, `eq` on atoms.
    Equal,
    /// `(member item list)`: the first tail whose car is EQUAL to `item`.
    Member,
    /// `(reverse seq)` on a list (strings fall back to the Lisp body).
    Reverse,
    /// `(reverse-aux lst acc)` / `(cl-reverse-aux lst acc)`.
    ReverseAux,
    /// `(filter pred lst)` / `(remove-if-not pred lst)`.
    Filter,
    /// `(foldl-aux fn acc lst)`.
    FoldlAux,
    /// `(length x)` through the stock LENGTH protocol (issue #725): with
    /// only the stdlib's own instances installed, every kind ends in the
    /// kernel `$length`.
    ProtocolLength,
}

/// Stdlib names with a native twin, and the fixed arity the twin covers.
pub(crate) const STDLIB_INTRINSICS: &[(&str, Intrinsic, usize)] = &[
    ("NULL", Intrinsic::Null, 1),
    ("CONSP", Intrinsic::Consp, 1),
    ("LISTP", Intrinsic::Listp, 1),
    ("FIRST", Intrinsic::Cxr(b"a"), 1),
    ("REST", Intrinsic::Cxr(b"d"), 1),
    ("SECOND", Intrinsic::Cxr(b"ad"), 1),
    ("CAAR", Intrinsic::Cxr(b"aa"), 1),
    ("CADR", Intrinsic::Cxr(b"ad"), 1),
    ("CDAR", Intrinsic::Cxr(b"da"), 1),
    ("CDDR", Intrinsic::Cxr(b"dd"), 1),
    ("CAAAR", Intrinsic::Cxr(b"aaa"), 1),
    ("CAADR", Intrinsic::Cxr(b"aad"), 1),
    ("CADAR", Intrinsic::Cxr(b"ada"), 1),
    ("CADDR", Intrinsic::Cxr(b"add"), 1),
    ("CDAAR", Intrinsic::Cxr(b"daa"), 1),
    ("CDADR", Intrinsic::Cxr(b"dad"), 1),
    ("CDDAR", Intrinsic::Cxr(b"dda"), 1),
    ("CDDDR", Intrinsic::Cxr(b"ddd"), 1),
    ("CAAAAR", Intrinsic::Cxr(b"aaaa"), 1),
    ("CAAADR", Intrinsic::Cxr(b"aaad"), 1),
    ("CAADAR", Intrinsic::Cxr(b"aada"), 1),
    ("CAADDR", Intrinsic::Cxr(b"aadd"), 1),
    ("CADAAR", Intrinsic::Cxr(b"adaa"), 1),
    ("CADADR", Intrinsic::Cxr(b"adad"), 1),
    ("CADDAR", Intrinsic::Cxr(b"adda"), 1),
    ("CADDDR", Intrinsic::Cxr(b"addd"), 1),
    ("CDAAAR", Intrinsic::Cxr(b"daaa"), 1),
    ("CDAADR", Intrinsic::Cxr(b"daad"), 1),
    ("CDADAR", Intrinsic::Cxr(b"dada"), 1),
    ("CDADDR", Intrinsic::Cxr(b"dadd"), 1),
    ("CDDAAR", Intrinsic::Cxr(b"ddaa"), 1),
    ("CDDADR", Intrinsic::Cxr(b"ddad"), 1),
    ("CDDDAR", Intrinsic::Cxr(b"ddda"), 1),
    ("CDDDDR", Intrinsic::Cxr(b"dddd"), 1),
    ("EQUAL", Intrinsic::Equal, 2),
    ("MEMBER", Intrinsic::Member, 2),
    ("REVERSE", Intrinsic::Reverse, 1),
    ("REVERSE-AUX", Intrinsic::ReverseAux, 2),
    ("CL-REVERSE-AUX", Intrinsic::ReverseAux, 2),
    ("FILTER", Intrinsic::Filter, 2),
    ("REMOVE-IF-NOT", Intrinsic::Filter, 2),
    ("FOLDL-AUX", Intrinsic::FoldlAux, 3),
    // Hygienic aliases stdlib macro expansions call (lib/04-predicates.lisp).
    ("$HYG-CONSP", Intrinsic::Consp, 1),
    ("$HYG-NULL", Intrinsic::Null, 1),
    ("$HYG-EQUAL", Intrinsic::Equal, 2),
    // The alias library functions call (lib/13-functional.lisp).
    ("$HYG-FILTER", Intrinsic::Filter, 2),
];

/// True iff `lambda` has exactly `arity` fixed parameters and no `&rest`.
pub(crate) fn fits_arity(lambda: &Lambda, arity: usize) -> bool {
    lambda.rest_param.is_none() && lambda.params.len() == arity
}

fn bool_val(b: bool, env: &Shared<Environment>) -> LispVal {
    if b { env.t_value() } else { LispVal::Nil }
}

fn car_of(v: &LispVal) -> Result<LispVal, LispError> {
    match v {
        LispVal::Cons(cell) => {
            let car = &cell.car;
            Ok(car.clone())
        }
        LispVal::Nil => Ok(LispVal::Nil),
        other => Err(LispError::Generic(format!(
            "CAR: expected a list, got {}",
            err_val(other)
        ))),
    }
}

fn cdr_of(v: &LispVal) -> Result<LispVal, LispError> {
    match v {
        LispVal::Cons(cell) => {
            let cdr = &cell.cdr;
            Ok(cdr.clone())
        }
        LispVal::Nil => Ok(LispVal::Nil),
        other => Err(LispError::Generic(format!(
            "CDR: expected a list, got {}",
            err_val(other)
        ))),
    }
}

/// How deep `equal`'s twin follows nested cars before handing the call
/// back to the Lisp body. The Lisp `equal` recurses on the car (and loops on
/// the cdr), so nesting is bounded by the eval depth limit there; the twin
/// gives up well inside any limit, and the Lisp body then answers (or raises
/// the depth error) exactly as before, never overflowing the native stack.
const EQUAL_CAR_DEPTH: usize = 256;

/// The stdlib `equal`: conses compare structurally, everything else as `eq`
/// does (which on non-cons atoms is `PartialEq`). Iterative along the cdr.
/// `None` when the car nesting exceeds [`EQUAL_CAR_DEPTH`].
pub(crate) fn lisp_equal(a: &LispVal, b: &LispVal) -> Option<bool> {
    equal_at(a, b, 0)
}

fn equal_at(mut a: &LispVal, mut b: &LispVal, depth: usize) -> Option<bool> {
    loop {
        match (a, b) {
            // The same cell: equal (conses are immutable, `==` is reflexive).
            (LispVal::Cons(cell2), LispVal::Cons(cell1)) if Shared::ptr_eq(cell2, cell1) => {
                return Some(true);
            }
            (LispVal::Cons(cell2), LispVal::Cons(cell1)) => {
                let car1 = &cell2.car;
                let cdr1 = &cell2.cdr;
                let car2 = &cell1.car;
                let cdr2 = &cell1.cdr;
                if matches!(car1, LispVal::Cons(_)) {
                    if depth >= EQUAL_CAR_DEPTH {
                        return None;
                    }
                    if !equal_at(car1, car2, depth + 1)? {
                        return Some(false);
                    }
                } else if !equal_at(car1, car2, depth)? {
                    return Some(false);
                }
                a = cdr1;
                b = cdr2;
            }
            (LispVal::Cons(_), _) | (_, LispVal::Cons(_)) => return Some(false),
            _ => return Some(a == b),
        }
    }
}

/// The function argument of a higher-order twin (`filter`, `foldl-aux`),
/// or `None` when the twin cannot stand for the Lisp body with it.
///
/// The Lisp bodies `funcall` their function argument from inside their own
/// frame, so a symbol designator resolves there: past the body's own
/// parameters (`fn`, `acc`, `lst`, `pred` ...), not in the caller's
/// environment. Only a closure is taken: applying it ignores the dynamic
/// environment entirely (its frame hangs off its own lexical env), so the
/// result is the Lisp body's whatever env it is applied from. A symbol, a
/// builtin (some read the environment they are applied in: `eval`,
/// `symbol-value` ...), a fexpr or an operative declines, and the Lisp body
/// runs.
fn closure_arg(f: &LispVal) -> Option<LispVal> {
    match f {
        LispVal::Lambda(_) => Some(f.clone()),
        _ => None,
    }
}

fn reverse_onto(lst: &LispVal, mut acc: LispVal) -> Result<LispVal, LispError> {
    let mut cur = lst;
    loop {
        match cur {
            LispVal::Nil => return Ok(acc),
            LispVal::Cons(cell) => {
                let car = &cell.car;
                let cdr = &cell.cdr;
                acc = LispVal::cons(car.clone(), acc);
                cur = cdr;
            }
            // The Lisp body evaluates (cdr lst) first.
            other => return cdr_of(other),
        }
    }
}

/// Run the native twin of `op` on `args`, or `None` to make the ordinary call.
///
/// A twin charges no fuel, so while a fuel budget is armed (`with-fuel`,
/// `step-count`, a host [`super::core::set_kernel_fuel`]) every twin
/// declines and the Lisp definition runs: both tiers then reckon exactly the
/// steps the Lisp body takes (fuel parity, #427).
pub(crate) fn call_intrinsic(
    op: Intrinsic,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Option<Result<LispVal, LispError>> {
    if super::core::kernel_fuel_armed() {
        return None;
    }
    Some(match op {
        Intrinsic::Null => Ok(bool_val(matches!(args[0], LispVal::Nil), env)),
        Intrinsic::Consp => Ok(bool_val(matches!(args[0], LispVal::Cons(_)), env)),
        Intrinsic::Listp => Ok(bool_val(
            matches!(args[0], LispVal::Nil | LispVal::Cons(_)),
            env,
        )),
        Intrinsic::Cxr(ops) => {
            let mut v = args[0].clone();
            for op in ops.iter().rev() {
                v = match if *op == b'a' { car_of(&v) } else { cdr_of(&v) } {
                    Ok(x) => x,
                    Err(e) => return Some(Err(e)),
                };
            }
            Ok(v)
        }
        Intrinsic::Equal => Ok(bool_val(lisp_equal(&args[0], &args[1])?, env)),
        Intrinsic::Member => {
            let item = &args[0];
            let mut cur = &args[1];
            loop {
                match cur {
                    LispVal::Nil => break Ok(LispVal::Nil),
                    LispVal::Cons(cell3) => {
                        let car = &cell3.car;
                        let cdr = &cell3.cdr;
                        if lisp_equal(item, car)? {
                            break Ok(cur.clone());
                        }
                        cur = cdr;
                    }
                    other => break car_of(other),
                }
            }
        }
        Intrinsic::Reverse => match &args[0] {
            LispVal::Nil | LispVal::Cons(_) => reverse_onto(&args[0], LispVal::Nil),
            // Strings (and the error for other atoms) stay with the Lisp body.
            _ => return None,
        },
        Intrinsic::ReverseAux => reverse_onto(&args[0], args[1].clone()),
        Intrinsic::ProtocolLength => apply(&LispVal::Builtin(BuiltinFunc::Length), args, env),
        Intrinsic::Filter => {
            let pred = closure_arg(&args[0])?;
            let mut kept: Vec<LispVal> = Vec::new();
            let mut cur = &args[1];
            loop {
                match cur {
                    LispVal::Nil => break,
                    LispVal::Cons(cell2) => {
                        let car = &cell2.car;
                        let cdr = &cell2.cdr;
                        match apply(&pred, std::slice::from_ref(car), env) {
                            Ok(v) if v.is_truthy() => kept.push(car.clone()),
                            Ok(_) => {}
                            Err(e) => return Some(Err(e)),
                        }
                        cur = cdr;
                    }
                    other => return Some(car_of(other)),
                }
            }
            Ok(vec_to_list(kept))
        }
        Intrinsic::FoldlAux => {
            let f = closure_arg(&args[0])?;
            let mut acc = args[1].clone();
            let mut cur = &args[2];
            loop {
                match cur {
                    LispVal::Nil => break Ok(acc),
                    LispVal::Cons(cell1) => {
                        let car = &cell1.car;
                        let cdr = &cell1.cdr;
                        acc = match apply(&f, &[acc, car.clone()], env) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        };
                        cur = cdr;
                    }
                    other => break car_of(other),
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// The registry: which closure has a twin, and what the twin assumes.
// ---------------------------------------------------------------------------

type Cell = Shared<SharedCell<crate::Symbol>>;
type Table = Shared<SharedCell<HashMap<LispVal, LispVal>>>;

/// Most global bindings one twin may depend on. A Lisp definition that
/// reaches more than this is left to the interpreter.
const MAX_PINS: usize = 128;

/// One registered twin. The twin stands for its Lisp definition only while
/// everything that definition reaches is unchanged: the callee closure
/// itself (checked by the call site), every global binding its body (and,
/// transitively, the bodies of the closures those bindings hold) refers to,
/// and, for a protocol, the protocol's table entries. Redefining any of
/// them -- `(defun car ...)`, `(definstance length ...)` -- makes
/// [`Self::holds`] false and the call goes through the Lisp definition.
pub(crate) struct IntrinsicEntry {
    pub(crate) lambda: Shared<Lambda>,
    pub(crate) op: Intrinsic,
    pub(crate) arity: usize,
    /// Global bindings and the value each held at registration.
    pins: Box<[(Cell, LispVal)]>,
    /// Hash-table entries (table, key, value at registration).
    slots: Box<[(Table, LispVal, LispVal)]>,
    /// The write epoch at which the pins and slots last held: until the
    /// next recorded write ([`crate::environment::note_global_write`])
    /// nothing they cover can have changed.
    checked: std::cell::Cell<u64>,
}

/// Identity of two global values: the same heap object (or the same
/// immediate). Snapshots keep their object alive, so an address is never
/// reused while it is compared against.
fn same(a: &LispVal, b: &LispVal) -> bool {
    use LispVal as V;
    match (a, b) {
        (V::Lambda(x), V::Lambda(y)) => Shared::ptr_eq(x, y),
        (V::Macro(x), V::Macro(y)) => Shared::ptr_eq(x, y),
        (V::Builtin(x), V::Builtin(y)) => x == y,
        (V::HashTable(x), V::HashTable(y)) => Shared::ptr_eq(x, y),
        (V::Array(x), V::Array(y)) => Shared::ptr_eq(x, y),
        (V::Native(x), V::Native(y)) => Shared::ptr_eq(x, y),
        (V::Symbol(x), V::Symbol(y)) => Shared::ptr_eq(x, y),
        (V::Cons(x), V::Cons(y)) => Shared::ptr_eq(x, y),
        (V::Nil, V::Nil) => true,
        (V::Number(x), V::Number(y)) => x == y,
        // Boxed operatives and other values have no shared identity: the
        // structural comparison is exact, and rare on these paths.
        _ => a == b,
    }
}

impl std::fmt::Debug for IntrinsicEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntrinsicEntry")
            .field("op", &self.op)
            .field("arity", &self.arity)
            .field("pins", &self.pins.len())
            .field("slots", &self.slots.len())
            .finish()
    }
}

impl IntrinsicEntry {
    /// True while every binding and table entry the twin assumes is as it
    /// was at registration.
    #[inline]
    pub(crate) fn holds(&self) -> bool {
        let epoch = crate::environment::global_write_epoch();
        if self.checked.get() == epoch {
            return true;
        }
        let ok = self.holds_now();
        if ok {
            self.checked.set(epoch);
        }
        ok
    }

    #[cold]
    fn holds_now(&self) -> bool {
        self.pins
            .iter()
            .all(|(sym, snap)| match &sym.borrow().value {
                Some(v) => same(v, snap),
                None => false,
            })
            && self
                .slots
                .iter()
                .all(|(table, key, snap)| table.borrow().get(key).is_some_and(|v| same(v, snap)))
    }
}

/// Collects the global bindings a set of closures depends on.
struct PinWalk<'a> {
    symbols: &'a crate::environment::SymbolTable,
    pins: Vec<(Cell, LispVal)>,
    seen: crate::fxhash::FxHashSet<u32>,
    walked: Vec<*const Lambda>,
    overflow: bool,
}

impl<'a> PinWalk<'a> {
    fn new(symbols: &'a crate::environment::SymbolTable) -> Self {
        PinWalk {
            symbols,
            pins: Vec::new(),
            seen: Default::default(),
            walked: Vec::new(),
            overflow: false,
        }
    }

    /// Pin every global binding `lambda`'s body refers to (its own
    /// parameters excepted), and walk the closures those bindings hold.
    fn lambda(&mut self, lambda: &Shared<Lambda>) {
        let p = Shared::as_ptr(lambda);
        if self.walked.contains(&p) {
            return;
        }
        self.walked.push(p);
        let mut params: Vec<u32> = lambda.param_ids.clone();
        params.extend(lambda.rest_param_id);
        let mut found = Vec::new();
        collect_symbols(&lambda.body, &mut found, 0);
        for id in found {
            if params.contains(&id) || !self.seen.insert(id) {
                continue;
            }
            let Some(sym) = self.symbols.symbol_by_id(id) else {
                continue;
            };
            let value = sym.borrow().value.clone();
            let Some(value) = value else { continue };
            if self.pins.len() >= MAX_PINS {
                self.overflow = true;
                return;
            }
            self.pins.push((sym, value.clone()));
            if let LispVal::Lambda(l) = &value {
                self.lambda(l);
            }
        }
    }
}

/// Symbol ids mentioned anywhere in `form` (quoted data included: a pin on
/// a quoted name is merely conservative).
fn collect_symbols(form: &LispVal, out: &mut Vec<u32>, depth: usize) {
    if depth > 10_000 {
        return;
    }
    let mut cur = form;
    loop {
        match cur {
            LispVal::Symbol(s) => {
                out.push(s.borrow().id);
                return;
            }
            LispVal::Cons(cell) => {
                let car = &cell.car;
                let cdr = &cell.cdr;
                collect_symbols(car, out, depth + 1);
                cur = cdr;
            }
            _ => return,
        }
    }
}

fn global(symbols: &crate::environment::SymbolTable, name: &str) -> Option<(Cell, LispVal)> {
    let sym = symbols.get_symbol(name)?;
    let value = sym.borrow().value.clone()?;
    Some((sym, value))
}

fn global_lambda(
    symbols: &crate::environment::SymbolTable,
    name: &str,
) -> Option<(Cell, Shared<Lambda>)> {
    match global(symbols, name)? {
        (sym, LispVal::Lambda(ref l)) => Some((sym.clone(), l.clone())),
        _ => None,
    }
}

fn global_table(symbols: &crate::environment::SymbolTable, name: &str) -> Option<Table> {
    match global(symbols, name)? {
        (_, LispVal::HashTable(ref t)) => Some(t.clone()),
        _ => None,
    }
}

/// Build the registry from the current global bindings: one entry per
/// stdlib name in [`STDLIB_INTRINSICS`] whose binding is a closure of the
/// expected arity, plus the stock LENGTH protocol. Indexed by symbol id.
pub(crate) fn build_registry(
    symbols: &crate::environment::SymbolTable,
) -> Vec<Option<IntrinsicEntry>> {
    let mut table: Vec<Option<IntrinsicEntry>> = Vec::new();
    let mut put = |id: u32, entry: IntrinsicEntry| {
        let id = id as usize;
        if table.len() <= id {
            table.resize_with(id + 1, || None);
        }
        table[id] = Some(entry);
    };
    for (name, op, arity) in STDLIB_INTRINSICS {
        let Some((sym, l)) = global_lambda(symbols, name) else {
            continue;
        };
        if !fits_arity(&l, *arity) {
            continue;
        }
        let mut walk = PinWalk::new(symbols);
        walk.lambda(&l);
        if walk.overflow {
            continue;
        }
        let id = sym.borrow().id;
        put(
            id,
            IntrinsicEntry {
                lambda: l,
                op: *op,
                arity: *arity,
                pins: walk.pins.into_boxed_slice(),
                slots: Box::new([]),
                checked: std::cell::Cell::new(0),
            },
        );
    }
    if let Some((id, entry)) = protocol_length(symbols) {
        put(id, entry);
    }
    table
}

/// The stock LENGTH protocol (lib/29-protocols.lisp): the dispatcher, its
/// three stdlib instances (list, string, array) and the fallback, all of
/// which end in `$length`. Registered only when the protocol is in exactly
/// that state.
fn protocol_length(symbols: &crate::environment::SymbolTable) -> Option<(u32, IntrinsicEntry)> {
    let (sym, dispatcher) = global_lambda(symbols, "LENGTH")?;
    if dispatcher.rest_param.is_none() || !dispatcher.params.is_empty() {
        return None;
    }
    let key = LispVal::Symbol(sym.clone());
    let mut slots = Vec::new();
    let mut roots = vec![dispatcher.clone()];
    for (table_name, want) in [
        ("$PROTOCOL-INSTANCES", "instances"),
        ("$PROTOCOL-FALLBACKS", "fallback"),
        ("$PROTOCOL-DISPATCH", "dispatch"),
    ] {
        let table = global_table(symbols, table_name)?;
        let value = table.borrow().get(&key)?.clone();
        match want {
            "instances" => {
                let mut kinds = Vec::new();
                let mut cur = &value;
                while let LispVal::Cons(cell2) = cur {
                    let car = &cell2.car;
                    let cdr = &cell2.cdr;
                    let LispVal::Cons(cell1) = car else {
                        return None;
                    };
                    let k = &cell1.car;
                    let f = &cell1.cdr;
                    let (LispVal::Symbol(k), LispVal::Lambda(f)) = (k, f) else {
                        return None;
                    };
                    kinds.push(k.borrow().name.clone());
                    roots.push(f.clone());
                    cur = cdr;
                }
                kinds.sort();
                if kinds != ["ARRAY", "LIST", "STRING"] {
                    return None;
                }
            }
            "fallback" => {
                let LispVal::Lambda(f) = &value else {
                    return None;
                };
                roots.push(f.clone());
            }
            _ => {
                if !matches!(value, LispVal::Number(0)) {
                    return None;
                }
            }
        }
        slots.push((table, key.clone(), value));
    }
    let mut walk = PinWalk::new(symbols);
    for root in &roots {
        walk.lambda(root);
    }
    if walk.overflow {
        return None;
    }
    // The stock instances and the fallback end in the kernel `$length`;
    // the twin is that builtin, so it must still be what they call.
    if !walk.pins.iter().any(|(s, v)| {
        s.borrow().name == "$LENGTH" && matches!(v, LispVal::Builtin(BuiltinFunc::Length))
    }) {
        return None;
    }
    let id = sym.borrow().id;
    Some((
        id,
        IntrinsicEntry {
            lambda: dispatcher,
            op: Intrinsic::ProtocolLength,
            arity: 1,
            pins: walk.pins.into_boxed_slice(),
            slots: slots.into_boxed_slice(),
            checked: std::cell::Cell::new(0),
        },
    ))
}
