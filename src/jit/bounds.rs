//! Bounds-check hoisting for typed-array loops (issue #436).
//!
//! Every `aref`/`aset` the native backend emits carries a compare + branch
//! and an out-of-bounds reporter arm. For the canonical counted loop
//!
//! ```lisp
//! (while (< i n)
//!   ... (aref a i) ... (aset b i v) ...
//!   (setq i (+ i 1)))
//! ```
//!
//! or `(for (i start end) ... (aref a i) ...)`, every access `a[i]` is in
//! bounds for the whole loop exactly when it is in bounds at the extremes, and
//! the extremes are known on loop entry. This module is the pure, conservative
//! recognizer: it proves *which* accesses qualify and *what* must be checked
//! once on entry. `native.rs` then **versions** the loop — a fast copy with
//! those accesses unchecked, entered only when the one-time guard holds, and
//! the original fully-checked copy otherwise. Semantics never change: when
//! the guard fails (or when the recognizer declines), every access keeps its
//! per-access check and an out-of-range index reports exactly as before.
//!
//! The argument, for `while`: let `i0` be the counter at loop entry and
//! `c >= 1` the literal increment. Nothing in the body assigns `i` except the
//! final `(setq i (+ i c))`, so in every statement *before* that increment `i`
//! holds the value the test just saw, i.e. `i0 <= i < n`. With the entry guard
//! `i0 >= 0 && n <= (length a)` (and `n` loop-invariant, `a` never reassigned
//! in the loop — buffer lengths are immutable for a buffer's life),
//! `0 <= i < (length a)` for every such access. For `for` the counter runs
//! over `[start, end]` inclusive with a positive literal step, so the guard is
//! `start >= 0 && end < (length a)` over the once-evaluated START/END.

use super::{BinOp, CmpOp, Core, NumKind};

/// Largest literal increment the recognizer accepts. Keeps `i + c` far from
/// `i64::MAX` given `i < len <= 2^61` (a buffer of `len` 8-byte words), so the
/// fast copy's increment provably never overflows and can be a plain `iadd`.
const MAX_STEP: i64 = 1 << 32;

/// Body-size ceiling (in [`Core`] nodes) for versioning: the fast copy
/// duplicates the loop, so a very large body is left alone.
pub(super) const MAX_VERSIONED_NODES: usize = 4096;

/// The upper bound the `while` test compares the counter against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bound {
    /// A local slot not assigned anywhere in the loop.
    Var(usize),
    /// An integer literal.
    Lit(i64),
    /// `(array-length* a)` of a local array slot not assigned in the loop.
    Len(usize),
}

/// A provable `while` loop: counter `idx` in `[i0, bound)`, stepping by the
/// literal `step`, with every access `arrays[k][idx]` in the body's leading
/// statements (all but the final increment) hoistable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WhilePlan {
    pub idx: usize,
    pub bound: Bound,
    pub step: i64,
    pub arrays: Vec<usize>,
    /// Accesses `a[idx + c]` at a nonzero literal offset `c`, as
    /// `(a, c)` pairs: hoisted with the extra guard `i0 + c >= 0` (c < 0)
    /// or `n + c <= len(a)` (c > 0).
    pub offsets: Vec<(usize, i64)>,
}

/// A provable `for` loop: counter `slot` from START to END inclusive by a
/// positive literal step, every access `arrays[k][slot]` in the body
/// hoistable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ForPlan {
    pub arrays: Vec<usize>,
}

/// The direct sub-nodes of `core`, in evaluation order. Exhaustive on
/// purpose: a new [`Core`] variant must say what it contains here, or the
/// assignment analysis below would silently miss a write.
fn children(core: &Core) -> Vec<&Core> {
    match core {
        Core::LitI(_) | Core::LitF(_) | Core::Var(_) => vec![],
        Core::Bin(_, _, a, b)
        | Core::Cmp(_, _, a, b)
        | Core::And(a, b)
        | Core::Or(a, b)
        | Core::Let(_, a, b)
        | Core::ArrayGet(a, b)
        | Core::ArrayGetF32(a, b)
        | Core::FBinary(_, a, b)
        | Core::ArrayDot(_, a, b)
        | Core::While(a, b)
        | Core::FieldSet(a, _, b) => vec![a, b],
        Core::Not(a)
        | Core::ToChar(a)
        | Core::ArrayNew(a)
        | Core::ArrayLen(a)
        | Core::FieldGet(a, _)
        | Core::Assign(_, a)
        | Core::FUnary(_, a)
        | Core::Conv(_, a)
        | Core::IntToFloat(a)
        | Core::ArraySum(_, a)
        | Core::ArrayNewStride(a, _) => vec![a],
        Core::If(a, b, c)
        | Core::ArraySet(a, b, c)
        | Core::ArraySetF32(a, b, c)
        | Core::ArrayMap2(_, _, a, b, c)
        | Core::InlineFieldSet(a, b, _, _, c) => vec![a, b, c],
        Core::InlineFieldGet(a, b, _, _) => vec![a, b],
        Core::Call(_, xs)
        | Core::StructNew(xs)
        | Core::Seq(xs)
        | Core::ArrayOp(_, _, xs)
        | Core::BoxedOp(_, xs)
        | Core::HostCall(_, xs) => xs.iter().collect(),
        Core::ArraySetStride(a, i, _, fs) => {
            let mut v = vec![a.as_ref(), i.as_ref()];
            v.extend(fs.iter());
            v
        }
        Core::For {
            start,
            end,
            step,
            body,
            ..
        } => vec![start, end, step, body],
    }
}

/// [`children`] for other backends (the wasm tier, #672).
#[cfg(feature = "wasm-tier")]
pub(super) fn children_of(core: &Core) -> Vec<&Core> {
    children(core)
}

/// Whether anything in `core` (re)defines local `slot`: an `Assign`, a `Let`
/// binding it, or a `For` using it as its counter.
pub(super) fn writes_slot(core: &Core, slot: usize) -> bool {
    let here = match core {
        Core::Assign(s, _) | Core::Let(s, _, _) => *s == slot,
        Core::For { slot: s, .. } => *s == slot,
        _ => false,
    };
    here || children(core).into_iter().any(|c| writes_slot(c, slot))
}

/// Number of nodes in `core` (for the versioning size ceiling).
pub(super) fn size(core: &Core) -> usize {
    1 + children(core).into_iter().map(size).sum::<usize>()
}

/// Collect every local array slot `a` accessed as `a[idx]` (by `fetch`,
/// `store`, or the inline array-of-structs field accessors) anywhere in
/// `core`. Duplicates are removed by the caller.
fn indexed_arrays(core: &Core, idx: usize, out: &mut Vec<usize>) {
    let access = match core {
        Core::ArrayGet(a, i)
        | Core::ArraySet(a, i, _)
        | Core::ArrayGetF32(a, i)
        | Core::ArraySetF32(a, i, _)
        | Core::InlineFieldGet(a, i, _, _)
        | Core::InlineFieldSet(a, i, _, _, _)
        | Core::ArraySetStride(a, i, _, _) => Some((a.as_ref(), i.as_ref())),
        _ => None,
    };
    if let Some((Core::Var(a), Core::Var(i))) = access
        && *i == idx
        && *a != idx
    {
        out.push(*a);
    }
    for c in children(core) {
        indexed_arrays(c, idx, out);
    }
}

/// Largest literal offset `|c|` hoisted for an access `a[i + c]`.
pub(super) const MAX_OFFSET: i64 = 1 << 16;

/// `i + c` as `Some(c)` when `index` is the counter `idx` plus or minus an
/// integer literal (`(+ i c)`, `(+ c i)`, `(- i c)`), `|c| <= MAX_OFFSET`;
/// the counter itself is offset 0.
pub(super) fn index_offset(index: &Core, idx: usize) -> Option<i64> {
    let c = match index {
        Core::Var(i) if *i == idx => return Some(0),
        Core::Bin(NumKind::I, BinOp::Add, x, y) => match (x.as_ref(), y.as_ref()) {
            (Core::Var(i), Core::LitI(c)) | (Core::LitI(c), Core::Var(i)) if *i == idx => *c,
            _ => return None,
        },
        Core::Bin(NumKind::I, BinOp::Sub, x, y) => match (x.as_ref(), y.as_ref()) {
            (Core::Var(i), Core::LitI(c)) if *i == idx => c.checked_neg()?,
            _ => return None,
        },
        _ => return None,
    };
    (-MAX_OFFSET..=MAX_OFFSET).contains(&c).then_some(c)
}

/// Every `(a, c)` with an access `a[idx + c]`, `c != 0`, in `core`.
fn offset_accesses(core: &Core, idx: usize, out: &mut Vec<(usize, i64)>) {
    let access = match core {
        Core::ArrayGet(a, i)
        | Core::ArraySet(a, i, _)
        | Core::ArrayGetF32(a, i)
        | Core::ArraySetF32(a, i, _)
        | Core::InlineFieldGet(a, i, _, _)
        | Core::InlineFieldSet(a, i, _, _, _)
        | Core::ArraySetStride(a, i, _, _) => Some((a.as_ref(), i.as_ref())),
        _ => None,
    };
    if let Some((Core::Var(a), i)) = access
        && *a != idx
        && let Some(c) = index_offset(i, idx)
        && c != 0
    {
        out.push((*a, c));
    }
    for c in children(core) {
        offset_accesses(c, idx, out);
    }
}

/// Arrays indexed by `idx` in `stmts` whose slot nothing in `whole` writes.
fn hoistable_arrays(stmts: &[&Core], whole: &[&Core], idx: usize) -> Vec<usize> {
    let mut arrays = Vec::new();
    for s in stmts {
        indexed_arrays(s, idx, &mut arrays);
    }
    arrays.sort_unstable();
    arrays.dedup();
    arrays.retain(|a| !whole.iter().any(|w| writes_slot(w, *a)));
    arrays
}

/// `(setq idx (+ idx c))` (either operand order) with `1 <= c <= MAX_STEP`.
fn counter_increment(core: &Core, idx: usize) -> Option<i64> {
    let Core::Assign(s, v) = core else {
        return None;
    };
    if *s != idx {
        return None;
    }
    let Core::Bin(NumKind::I, BinOp::Add, x, y) = v.as_ref() else {
        return None;
    };
    let c = match (x.as_ref(), y.as_ref()) {
        (Core::Var(v), Core::LitI(c)) | (Core::LitI(c), Core::Var(v)) if *v == idx => *c,
        _ => return None,
    };
    (1..=MAX_STEP).contains(&c).then_some(c)
}

/// Recognize a hoistable `while` loop. `None` means "emit as today".
pub(super) fn plan_while(test: &Core, body: &Core) -> Option<WhilePlan> {
    let (idx, bound) = match test {
        Core::Cmp(NumKind::I, CmpOp::Lt, i, b) => (i.as_ref(), b.as_ref()),
        Core::Cmp(NumKind::I, CmpOp::Gt, b, i) => (i.as_ref(), b.as_ref()),
        _ => return None,
    };
    let Core::Var(idx) = *idx else {
        return None;
    };
    let bound = match *bound {
        Core::Var(n) if n != idx => Bound::Var(n),
        Core::LitI(k) => Bound::Lit(k),
        Core::ArrayLen(ref a) => match **a {
            Core::Var(a) if a != idx => Bound::Len(a),
            _ => return None,
        },
        _ => return None,
    };
    let Core::Seq(stmts) = body else {
        return None;
    };
    let (last, init) = stmts.split_last()?;
    let step = counter_increment(last, idx)?;
    if init.iter().any(|s| writes_slot(s, idx)) {
        return None;
    }
    if let Bound::Var(n) | Bound::Len(n) = bound
        && writes_slot(body, n)
    {
        return None;
    }
    if size(body) > MAX_VERSIONED_NODES {
        return None;
    }
    let init: Vec<&Core> = init.iter().collect();
    let arrays = hoistable_arrays(&init, &[body], idx);
    let mut offsets = Vec::new();
    for s in &init {
        offset_accesses(s, idx, &mut offsets);
    }
    offsets.sort_unstable();
    offsets.dedup();
    offsets.retain(|(a, _)| !writes_slot(body, *a));
    (!arrays.is_empty() || !offsets.is_empty()).then_some(WhilePlan {
        idx,
        bound,
        step,
        arrays,
        offsets,
    })
}

#[cfg(feature = "jit")]
/// Whether `core` only computes: it reads locals and arrays but stores to
/// no array or struct, calls nothing, allocates nothing and runs no nested
/// loop. An allowlist, so a new [`Core`] variant is impure until listed.
fn computes_only(core: &Core) -> bool {
    let here = matches!(
        core,
        Core::LitI(_)
            | Core::LitF(_)
            | Core::Var(_)
            | Core::Bin(..)
            | Core::Cmp(..)
            | Core::Not(_)
            | Core::And(..)
            | Core::Or(..)
            | Core::If(..)
            | Core::Let(..)
            | Core::Seq(_)
            | Core::Assign(..)
            | Core::ArrayGet(..)
            | Core::ArrayLen(_)
            | Core::FieldGet(..)
            | Core::FUnary(..)
            | Core::FBinary(..)
            | Core::IntToFloat(_)
            | Core::Conv(..)
    );
    here && children(core).into_iter().all(computes_only)
}

#[cfg(feature = "jit")]
/// A first-order recurrence the fast copy of a step-1 [`WhilePlan`] can run
/// with the previous element in a register: the body's leading statements
/// read `a[i - 1]` and store `a[i]` exactly once, unconditionally, as a
/// statement of their own, and otherwise only compute
/// ([`computes_only`]: no other store, call or allocation). Then the value
/// `a[i - 1]` holds during iteration `i` is the value iteration `i - 1`
/// stored, for every iteration after the first: arrays alias exactly or not
/// at all, so no other array write exists to change it, and the store to
/// `a[i]` never touches element `i - 1`. Returns `a`.
///
/// The first iteration still loads `a[i0 - 1]`, which the plan's offset
/// guard (`(a, -1)`, `i0 - 1 >= 0`) proves in bounds whenever the loop runs.
pub(super) fn plan_carry(body: &Core, plan: &WhilePlan) -> Option<usize> {
    if plan.step != 1 {
        return None;
    }
    let Core::Seq(stmts) = body else {
        return None;
    };
    let (_, init) = stmts.split_last()?;
    let mut store = None;
    for st in init {
        match st {
            Core::ArraySet(a, i, e) if store.is_none() => {
                let (Core::Var(a), Core::Var(i)) = (a.as_ref(), i.as_ref()) else {
                    return None;
                };
                if *i != plan.idx || !computes_only(e) {
                    return None;
                }
                store = Some(*a);
            }
            _ if computes_only(st) => {}
            _ => return None,
        }
    }
    let a = store?;
    plan.offsets.contains(&(a, -1)).then_some(a)
}

#[cfg(feature = "jit")]
/// An index-local elementwise loop the native backend may run in SIMD lanes
/// (layer 1 of the vectorization plan): the leading statements of a hoisted
/// [`WhilePlan`] with step 1 are all `out[i] = e` stores whose expression
/// reads arrays only at `i`, uses only `+ - * /` of one float kind, and
/// otherwise only loop-invariant scalars.
///
/// Why lanes are sound here, aliasing included: every statement touches each
/// array at index `i` only, so iteration `i` reads nothing another iteration
/// writes. Arrays alias exactly or not at all (no views), so even `out == a`
/// keeps that property. Running iterations `i..i+L` statement by statement
/// therefore stores the same bits as running them one at a time: the float
/// operations are IEEE lane-wise ops with no flags or conditions, and the
/// evaluation order *within* an element is unchanged. Nothing is
/// reassociated, so there is no reduction here; a loop-carried scalar
/// (`(setq acc ...)`) is not a store and disqualifies the loop.
#[derive(Clone, Debug)]
pub(super) struct VecPlan<'a> {
    /// [`NumKind::F`] (`F64X2`, 2 lanes) or [`NumKind::F32`] (`F32X4`, 4).
    pub kind: NumKind,
    /// `(out slot, element expression)` per statement, in order.
    pub stores: Vec<(usize, &'a Core)>,
}

#[cfg(feature = "jit")]
fn same_kind(a: NumKind, b: NumKind) -> bool {
    std::mem::discriminant(&a) == std::mem::discriminant(&b)
}

#[cfg(feature = "jit")]
/// A loop-invariant scalar leaf of a vectorizable expression: a literal, a
/// local other than the counter (the loop body assigns nothing but the
/// counter, which [`plan_vector`] guarantees), or a pure conversion of one.
fn invariant_leaf(e: &Core, idx: usize) -> bool {
    match e {
        Core::LitI(_) | Core::LitF(_) => true,
        Core::Var(s) => *s != idx,
        Core::Conv(_, x) => invariant_leaf(x, idx),
        _ => false,
    }
}

#[cfg(feature = "jit")]
/// Whether `e` is a lane-wise expression of float kind `kind` over
/// `arrays[i]` reads and invariant leaves.
fn vector_expr(e: &Core, idx: usize, kind: NumKind, arrays: &[usize]) -> bool {
    match (e, kind) {
        (Core::Bin(k, op, x, y), _) if same_kind(*k, kind) => {
            matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
                && vector_expr(x, idx, kind, arrays)
                && vector_expr(y, idx, kind, arrays)
        }
        (Core::ArrayGet(a, i), NumKind::F) | (Core::ArrayGetF32(a, i), NumKind::F32) => {
            matches!((a.as_ref(), i.as_ref()),
                (Core::Var(a), Core::Var(i)) if *i == idx && arrays.contains(a))
        }
        _ => invariant_leaf(e, idx),
    }
}

#[cfg(feature = "jit")]
/// Recognize a [`VecPlan`] in the body of a loop [`plan_while`] accepted
/// with `step == 1`. `arrays` is that plan's hoisted (bounds-proven) arrays:
/// every array the vector loop touches must be among them. `None` means
/// "keep the scalar loop".
pub(super) fn plan_vector<'a>(body: &'a Core, idx: usize, arrays: &[usize]) -> Option<VecPlan<'a>> {
    let Core::Seq(stmts) = body else {
        return None;
    };
    let (_, init) = stmts.split_last()?;
    if init.is_empty() {
        return None;
    }
    let mut kind = None;
    let mut stores = Vec::with_capacity(init.len());
    for st in init {
        let (k, out, i, e) = match st {
            Core::ArraySet(o, i, e) => (NumKind::F, o, i, e),
            Core::ArraySetF32(o, i, e) => (NumKind::F32, o, i, e),
            _ => return None,
        };
        let (Core::Var(out), Core::Var(i)) = (out.as_ref(), i.as_ref()) else {
            return None;
        };
        if *i != idx || !arrays.contains(out) || !same_kind(*kind.get_or_insert(k), k) {
            return None;
        }
        if !vector_expr(e, idx, k, arrays) {
            return None;
        }
        stores.push((*out, e.as_ref()));
    }
    // At least one statement must do lane work (an array read): a pure
    // fill of invariants gains little and is left to the scalar loop.
    fn reads_array(e: &Core) -> bool {
        matches!(e, Core::ArrayGet(..) | Core::ArrayGetF32(..))
            || children(e).into_iter().any(reads_array)
    }
    if !stores.iter().any(|(_, e)| reads_array(e)) {
        return None;
    }
    Some(VecPlan {
        kind: kind?,
        stores,
    })
}

/// Recognize a hoistable `for` loop. `None` means "emit as today".
pub(super) fn plan_for(
    slot: usize,
    start: &Core,
    end: &Core,
    step: &Core,
    body: &Core,
) -> Option<ForPlan> {
    let Core::LitI(c) = step else {
        return None;
    };
    if !(1..=MAX_STEP).contains(c) || writes_slot(body, slot) {
        return None;
    }
    if size(body) > MAX_VERSIONED_NODES {
        return None;
    }
    // The guard reads each array slot after START/END are evaluated, so a
    // write in either (however unlikely) disqualifies it too.
    let arrays = hoistable_arrays(&[body], &[start, end, body], slot);
    (!arrays.is_empty()).then_some(ForPlan { arrays })
}

/// Which local slots hold `float64` words, inferred from Core for the native
/// backend's Variable types (a loop-carried float accumulator then stays in
/// an FP register). A slot counts as float if any definition of it (`let`,
/// `setq`) is a float-producing node, or any read of it is a direct operand
/// of a float arithmetic or comparison node. Representation only: the
/// emitter converts every access with a bit-exact bitcast, so a wrong guess
/// costs speed, never correctness. `for` counters are always integers.
pub(super) fn float_slots(core: &Core, n_slots: usize) -> Vec<bool> {
    fn float_valued(c: &Core) -> bool {
        matches!(
            c,
            Core::LitF(_)
                | Core::Bin(NumKind::F, _, _, _)
                | Core::IntToFloat(_)
                | Core::FBinary(_, _, _)
        )
    }
    fn walk(c: &Core, out: &mut [bool]) {
        let mut mark = |s: usize| {
            if let Some(f) = out.get_mut(s) {
                *f = true;
            }
        };
        match c {
            Core::Let(s, init, _) | Core::Assign(s, init) if float_valued(init) => mark(*s),
            Core::Bin(NumKind::F, _, a, b) | Core::Cmp(NumKind::F, _, a, b) => {
                for x in [a, b] {
                    if let Core::Var(s) = x.as_ref() {
                        mark(*s);
                    }
                }
            }
            _ => {}
        }
        for ch in children(c) {
            walk(ch, out);
        }
    }
    let mut out = vec![false; n_slots];
    walk(core, &mut out);
    out
}

#[cfg(feature = "jit")]
/// [`float_slots`] for `float32` (#678): slots defined by, or read as an
/// operand of, `float32` arithmetic or comparison. Representation only, like
/// `float_slots`.
pub(super) fn f32_slots(core: &Core, n_slots: usize) -> Vec<bool> {
    fn f32_valued(c: &Core) -> bool {
        matches!(
            c,
            Core::Bin(NumKind::F32, _, _, _)
                | Core::ArrayGetF32(_, _)
                | Core::Conv(super::ConvOp::F64ToF32 | super::ConvOp::IntToF32, _)
        )
    }
    fn walk(c: &Core, out: &mut [bool]) {
        let mut mark = |s: usize| {
            if let Some(f) = out.get_mut(s) {
                *f = true;
            }
        };
        match c {
            Core::Let(s, init, _) | Core::Assign(s, init) if f32_valued(init) => mark(*s),
            Core::Bin(NumKind::F32, _, a, b) | Core::Cmp(NumKind::F32, _, a, b) => {
                for x in [a, b] {
                    if let Core::Var(s) = x.as_ref() {
                        mark(*s);
                    }
                }
            }
            _ => {}
        }
        for ch in children(c) {
            walk(ch, out);
        }
    }
    // Slots are reused: the elaborator frees a `let`'s slot when its scope
    // closes, so one slot can hold a `float32` in one `let` and an `int64`
    // (or a pointer, or a float64) in a later sibling. An `F32` Variable
    // keeps only the low 32 bits of a word, so a candidate stays `F32` only
    // when every write to it is f32-safe: an f32-valued expression, a
    // literal whose upper 32 bits are zero (an f32 literal's bits, or a small
    // non-negative int, either way the word round-trips exactly), or a copy
    // of another slot that stays `F32`. A `for` counter is never f32.
    // Greatest fixpoint: drop candidates with an unsafe write until stable.
    fn writes<'a>(c: &'a Core, out: &mut Vec<(usize, Option<&'a Core>)>) {
        match c {
            Core::Let(s, init, _) | Core::Assign(s, init) => out.push((*s, Some(init))),
            Core::For { slot, .. } => out.push((*slot, None)),
            _ => {}
        }
        for ch in children(c) {
            writes(ch, out);
        }
    }
    fn safe(init: &Core, marks: &[bool]) -> bool {
        match init {
            Core::LitI(v) => (0..=i64::from(u32::MAX)).contains(v),
            Core::Var(t) => marks.get(*t).copied().unwrap_or(false),
            c => f32_valued(c),
        }
    }
    let mut out = vec![false; n_slots];
    walk(core, &mut out);
    let mut ws = Vec::new();
    writes(core, &mut ws);
    loop {
        let mut changed = false;
        for &(s, init) in &ws {
            if out.get(s).copied().unwrap_or(false) && !init.is_some_and(|i| safe(i, &out)) {
                out[s] = false;
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

#[cfg(all(test, feature = "jit"))]
mod tests {
    use super::*;

    fn b(c: Core) -> Box<Core> {
        Box::new(c)
    }
    fn var(s: usize) -> Core {
        Core::Var(s)
    }
    fn get(a: usize, i: usize) -> Core {
        Core::ArrayGet(b(var(a)), b(var(i)))
    }
    fn inc(i: usize, c: i64) -> Core {
        Core::Assign(
            i,
            b(Core::Bin(
                NumKind::I,
                BinOp::Add,
                b(var(i)),
                b(Core::LitI(c)),
            )),
        )
    }
    fn lt(i: usize, n: Core) -> Core {
        Core::Cmp(NumKind::I, CmpOp::Lt, b(var(i)), b(n))
    }

    // slots: 0 = a, 1 = b, 2 = n, 3 = i, 4 = acc
    fn dot_body() -> Core {
        Core::Seq(vec![
            Core::Assign(
                4,
                b(Core::Bin(
                    NumKind::F,
                    BinOp::Add,
                    b(var(4)),
                    b(Core::Bin(
                        NumKind::F,
                        BinOp::Mul,
                        b(get(0, 3)),
                        b(get(1, 3)),
                    )),
                )),
            ),
            inc(3, 1),
        ])
    }

    fn fbin(op: BinOp, x: Core, y: Core) -> Core {
        Core::Bin(NumKind::F, op, b(x), b(y))
    }
    fn set(a: usize, i: usize, v: Core) -> Core {
        Core::ArraySet(b(var(a)), b(var(i)), b(v))
    }
    fn vplan(body: &Core) -> Option<VecPlan<'_>> {
        let p = plan_while(&lt(3, var(2)), body)?;
        plan_vector(body, p.idx, &p.arrays)
    }

    // slots: 0 = out, 1 = x, 2 = n, 3 = i, 4 = s
    #[test]
    fn elementwise_loop_vectorizes() {
        let axpy = Core::Seq(vec![
            set(
                0,
                3,
                fbin(BinOp::Add, fbin(BinOp::Mul, var(4), get(1, 3)), get(0, 3)),
            ),
            inc(3, 1),
        ]);
        let vp = vplan(&axpy).expect("axpy is index-local");
        assert!(matches!(vp.kind, NumKind::F));
        assert_eq!(vp.stores.len(), 1);
        assert_eq!(vp.stores[0].0, 0);
    }

    #[test]
    fn non_index_local_loops_stay_scalar() {
        // A reduction: the loop-carried accumulator is not a store.
        assert!(vplan(&dot_body()).is_none());
        // A shift `out[i] = x[i-1]`: reads another index (and could alias).
        let prev = Core::ArrayGet(
            b(var(1)),
            b(Core::Bin(
                NumKind::I,
                BinOp::Sub,
                b(var(3)),
                b(Core::LitI(1)),
            )),
        );
        let shift = Core::Seq(vec![set(0, 3, prev), inc(3, 1)]);
        assert!(vplan(&shift).is_none());
        // Integer arithmetic sets OVERFLOW per element: not lane-wise here.
        let iadd = Core::Seq(vec![
            set(
                0,
                3,
                Core::Bin(NumKind::I, BinOp::Add, b(get(1, 3)), b(get(0, 3))),
            ),
            inc(3, 1),
        ]);
        assert!(vplan(&iadd).is_none());
        // A step of 2 is hoisted but not vectorized.
        let step2 = Core::Seq(vec![
            set(0, 3, fbin(BinOp::Add, get(1, 3), get(0, 3))),
            inc(3, 2),
        ]);
        let p = plan_while(&lt(3, var(2)), &step2).unwrap();
        assert_eq!(p.step, 2);
        // A pure fill reads no array: left to the scalar loop.
        let fill = Core::Seq(vec![set(0, 3, Core::LitF(1.0)), inc(3, 1)]);
        assert!(vplan(&fill).is_none());
    }

    #[test]
    fn dot_loop_is_hoisted() {
        let p = plan_while(&lt(3, var(2)), &dot_body()).unwrap();
        assert_eq!(
            p,
            WhilePlan {
                idx: 3,
                bound: Bound::Var(2),
                step: 1,
                arrays: vec![0, 1],
                offsets: vec![],
            }
        );
    }

    #[test]
    fn literal_offset_accesses_are_hoisted() {
        // a[i] = a[i] + a[i-1] + x[i+2]; i += 1   (slots: 0 = a, 1 = x)
        let at = |a: usize, op: BinOp, c: i64| {
            Core::ArrayGet(
                b(var(a)),
                b(Core::Bin(NumKind::I, op, b(var(3)), b(Core::LitI(c)))),
            )
        };
        let ibin = |x: Core, y: Core| Core::Bin(NumKind::I, BinOp::Add, b(x), b(y));
        let body = Core::Seq(vec![
            Core::ArraySet(
                b(var(0)),
                b(var(3)),
                b(ibin(
                    ibin(get(0, 3), at(0, BinOp::Sub, 1)),
                    at(1, BinOp::Add, 2),
                )),
            ),
            inc(3, 1),
        ]);
        let p = plan_while(&lt(3, var(2)), &body).unwrap();
        assert_eq!(p.arrays, vec![0]);
        assert_eq!(p.offsets, vec![(0, -1), (1, 2)]);
        // Offsets past MAX_OFFSET, or on a non-literal, are left checked.
        let far = Core::Seq(vec![
            Core::ArraySet(b(var(0)), b(var(3)), b(at(1, BinOp::Add, MAX_OFFSET + 1))),
            inc(3, 1),
        ]);
        assert_eq!(plan_while(&lt(3, var(2)), &far).unwrap().offsets, vec![]);
        let neg_min = Core::Bin(NumKind::I, BinOp::Sub, b(var(3)), b(Core::LitI(i64::MIN)));
        assert_eq!(index_offset(&neg_min, 3), None);
    }

    #[test]
    fn length_bound_and_literal_bound() {
        let len = Core::ArrayLen(b(var(0)));
        assert_eq!(
            plan_while(&lt(3, len), &dot_body()).unwrap().bound,
            Bound::Len(0)
        );
        assert_eq!(
            plan_while(&lt(3, Core::LitI(10)), &dot_body())
                .unwrap()
                .bound,
            Bound::Lit(10)
        );
    }

    #[test]
    fn declines_when_counter_written_elsewhere() {
        let body = Core::Seq(vec![inc(3, 1), Core::Seq(vec![get(0, 3)]), inc(3, 1)]);
        assert!(plan_while(&lt(3, var(2)), &body).is_none());
    }

    #[test]
    fn declines_when_access_follows_increment() {
        // (setq i (+ i 1)) then (aref a i): i can equal n there.
        let body = Core::Seq(vec![inc(3, 1), get(0, 3)]);
        assert!(plan_while(&lt(3, var(2)), &body).is_none());
    }

    #[test]
    fn declines_when_bound_or_array_written() {
        let mut stmts = vec![Core::Assign(2, b(Core::LitI(5))), get(0, 3), inc(3, 1)];
        assert!(plan_while(&lt(3, var(2)), &Core::Seq(stmts.clone())).is_none());
        stmts[0] = Core::Assign(0, b(var(1)));
        assert!(plan_while(&lt(3, var(2)), &Core::Seq(stmts.clone())).is_none());
        // Writing only `a` still lets `b` hoist.
        stmts.insert(1, get(1, 3));
        let p = plan_while(&lt(3, var(2)), &Core::Seq(stmts)).unwrap();
        assert_eq!(p.arrays, vec![1]);
    }

    #[test]
    fn declines_bad_steps_and_tests() {
        for c in [0, -1, MAX_STEP + 1] {
            let body = Core::Seq(vec![get(0, 3), inc(3, c)]);
            assert!(plan_while(&lt(3, var(2)), &body).is_none());
        }
        let le = Core::Cmp(NumKind::I, CmpOp::Le, b(var(3)), b(var(2)));
        assert!(plan_while(&le, &dot_body()).is_none());
    }

    #[test]
    fn float_slot_inference() {
        // acc (4) is float via its float update; i (3) stays int.
        let f = float_slots(&dot_body(), 5);
        assert_eq!(f, vec![false, false, false, false, true]);
    }

    #[test]
    fn f32_accesses_hoist_and_f32_slots() {
        // slots: 0 = a, 1 = b, 2 = n, 3 = i, 4 = acc (float32)
        let g = |a: usize| Core::ArrayGetF32(b(var(a)), b(var(3)));
        let body = Core::Seq(vec![
            Core::Assign(
                4,
                b(Core::Bin(
                    NumKind::F32,
                    BinOp::Add,
                    b(var(4)),
                    b(Core::Bin(NumKind::F32, BinOp::Mul, b(g(0)), b(g(1)))),
                )),
            ),
            inc(3, 1),
        ]);
        assert_eq!(
            plan_while(&lt(3, var(2)), &body).unwrap().arrays,
            vec![0, 1]
        );
        assert_eq!(f32_slots(&body, 5), vec![false, false, false, false, true]);
        assert_eq!(float_slots(&body, 5), vec![false; 5]);
    }

    #[test]
    fn for_plan() {
        let body = Core::Seq(vec![get(0, 3), get(0, 2)]);
        let p = plan_for(3, &Core::LitI(0), &var(2), &Core::LitI(1), &body).unwrap();
        assert_eq!(p.arrays, vec![0]);
        assert!(plan_for(3, &Core::LitI(0), &var(2), &Core::LitI(-1), &body).is_none());
        let writes = Core::Seq(vec![get(0, 3), Core::Assign(3, b(Core::LitI(0)))]);
        assert!(plan_for(3, &Core::LitI(0), &var(2), &Core::LitI(1), &writes).is_none());
    }

    #[test]
    fn f32_slots_drop_a_slot_reused_for_a_wide_word() {
        let f32_acc = Core::Let(
            0,
            b(Core::LitI(0)),
            b(Core::Assign(
                0,
                b(Core::Bin(NumKind::F32, BinOp::Add, b(var(0)), b(var(0)))),
            )),
        );
        assert_eq!(f32_slots(&f32_acc, 1), vec![true]);
        let wide = Core::Let(
            0,
            b(Core::Bin(
                NumKind::I,
                BinOp::Mul,
                b(Core::LitI(3)),
                b(Core::LitI(1 << 32)),
            )),
            b(var(0)),
        );
        assert_eq!(f32_slots(&Core::Seq(vec![f32_acc, wide]), 1), vec![false]);
    }
}
