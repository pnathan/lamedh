//! Closed-form evaluation of self-tail-recursive accumulator loops (0.5.1).
//!
//! A typed function whose whole body is
//!
//! ```lisp
//! (if EXIT acc (self ... (± k 1) ... (+ acc E) ...))
//! ```
//!
//! — a counter `k` stepped by exactly ±1, an accumulator `acc` updated by
//! `(+ acc E)`, `(+ E acc)` or `(- acc E)`, every other parameter passed
//! through unchanged, `EXIT` a comparison of `k` with a literal or with an
//! unchanged parameter, and `E` a polynomial (degree ≤ 3) over `k`, integer
//! literals and unchanged parameters built from `+`, `-`, `*` — computes
//! `acc ± Σ E(v)` over the counter values the loop visits. [`ClosedSpec::eval`]
//! returns that sum straight from Faulhaber's formulas, in checked `i128`.
//!
//! **Semantics are preserved exactly, by refusing rather than by modelling.**
//! The fast path answers only when it can prove that the loop it replaces
//! terminates without a single wrap: the counter never leaves `int64`, no
//! node of `E` overflows at any visited counter value (interval analysis),
//! and no partial sum of the accumulator leaves `int64`. Under those
//! conditions the loop sets no flag and its result is the exact integer sum,
//! which is what the closed form returns. In every other case — a loop that
//! would overflow, wrap the counter, or run "forever" — [`ClosedSpec::eval`]
//! returns `None` and the original loop runs unchanged, so the `OVERFLOW`
//! flag, the wrapped value and non-termination are exactly as before.
//!
//! The body is pure integer arithmetic, so there is no error to preserve
//! and no allocation. A self tail call is a loop, so call depth is
//! unaffected. Metered calls (an armed fuel budget, issue #502) never take
//! the fast path: they run the reference interpreter, which charges one
//! fuel step per iteration as before.

use super::types::{BinOp, CmpOp, Core, NumKind, Ty};
use std::cell::Cell;

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(true) };
}

/// Turn the closed-form fast path on or off for typed calls on this thread
/// (on by default). For differential testing: with it off every call runs
/// the loop it would otherwise replace.
#[doc(hidden)]
pub fn set_closed_form_enabled(on: bool) {
    ENABLED.with(|e| e.set(on));
}

/// Whether the closed-form fast path is on for this thread.
pub fn closed_form_enabled() -> bool {
    ENABLED.with(Cell::get)
}

/// A polynomial term over the counter, literals and invariant parameters.
#[derive(Debug, Clone)]
enum Expr {
    Lit(i64),
    /// The loop counter `k`.
    K,
    /// An unchanged (loop-invariant) parameter slot.
    Inv(usize),
    Bin(BinOp, Box<Expr>, Box<Expr>),
}

/// The bound the counter is compared with.
#[derive(Debug, Clone, Copy)]
enum Bound {
    Lit(i64),
    Inv(usize),
}

/// A recognized accumulator loop. See the module docs.
#[derive(Debug, Clone)]
pub struct ClosedSpec {
    k: usize,
    acc: usize,
    /// The counter step: `+1` or `-1`.
    step: i64,
    /// The loop exits (returns `acc`) when `k EXIT bound` holds.
    exit: CmpOp,
    bound: Bound,
    /// `acc - E` rather than `acc + E`.
    sub: bool,
    e: Expr,
}

const MAX_DEGREE: u32 = 3;

fn negate(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Lt => CmpOp::Ge,
        CmpOp::Le => CmpOp::Gt,
        CmpOp::Gt => CmpOp::Le,
        CmpOp::Ge => CmpOp::Lt,
        CmpOp::Eq => CmpOp::Ne,
        CmpOp::Ne => CmpOp::Eq,
    }
}

fn swap(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Lt => CmpOp::Gt,
        CmpOp::Le => CmpOp::Ge,
        CmpOp::Gt => CmpOp::Lt,
        CmpOp::Ge => CmpOp::Le,
        o => o,
    }
}

/// Recognize `core` (the body of function `self_id`, with parameter types
/// `params` and return type `ret`) as a closed-form accumulator loop.
pub fn recognize(core: &Core, self_id: usize, params: &[Ty], ret: &Ty) -> Option<ClosedSpec> {
    if *ret != Ty::Int64 {
        return None;
    }
    let int = |s: usize| params.get(s) == Some(&Ty::Int64);
    let Core::If(cond, then, els) = core else {
        return None;
    };
    // Which branch is the base case, and the condition under which it runs.
    let (base, step_call, exit_when_true) = match (&**then, &**els) {
        (Core::Var(a), c @ Core::Call(..)) => (*a, c, true),
        (c @ Core::Call(..), Core::Var(a)) => (*a, c, false),
        _ => return None,
    };
    let Core::Call(id, args) = step_call else {
        return None;
    };
    if *id != self_id || args.len() != params.len() {
        return None;
    }
    let acc = base;
    if !int(acc) {
        return None;
    }
    // Classify every argument: exactly one counter, the accumulator, and
    // pass-throughs.
    let mut k: Option<(usize, i64)> = None;
    let mut update: Option<(bool, &Core)> = None;
    for (i, a) in args.iter().enumerate() {
        if matches!(a, Core::Var(j) if *j == i) {
            continue;
        }
        if i == acc {
            update = Some(match a {
                Core::Bin(NumKind::I, BinOp::Add, x, y) => match (&**x, &**y) {
                    (Core::Var(j), e) if *j == acc => (false, e),
                    (e, Core::Var(j)) if *j == acc => (false, e),
                    _ => return None,
                },
                Core::Bin(NumKind::I, BinOp::Sub, x, e) if matches!(&**x, Core::Var(j) if *j == acc) => {
                    (true, &**e)
                }
                _ => return None,
            });
            continue;
        }
        if k.is_some() || !int(i) {
            return None;
        }
        let d = match a {
            Core::Bin(NumKind::I, op @ (BinOp::Add | BinOp::Sub), x, y) => match (op, &**x, &**y) {
                (BinOp::Add, Core::Var(j), Core::LitI(c))
                | (BinOp::Add, Core::LitI(c), Core::Var(j))
                    if *j == i =>
                {
                    *c
                }
                (BinOp::Sub, Core::Var(j), Core::LitI(c)) if *j == i => c.checked_neg()?,
                _ => return None,
            },
            _ => return None,
        };
        if d != 1 && d != -1 {
            return None;
        }
        k = Some((i, d));
    }
    let (k, step) = k?;
    let (sub, e) = update?;
    if k == acc {
        return None;
    }
    let inv = |s: usize| s != k && s != acc && int(s) && s < params.len();
    // The exit test, normalized to `k OP bound`.
    let (mut op, mut cmp) = (None, cond.as_ref());
    let mut negated = false;
    while let Core::Not(x) = cmp {
        negated = !negated;
        cmp = x;
    }
    if let Core::Cmp(NumKind::I, o, x, y) = cmp {
        let bound_of = |c: &Core| match c {
            Core::LitI(n) => Some(Bound::Lit(*n)),
            Core::Var(s) if inv(*s) => Some(Bound::Inv(*s)),
            _ => None,
        };
        match (&**x, &**y) {
            (Core::Var(s), b) if *s == k => op = bound_of(b).map(|b| (*o, b)),
            (b, Core::Var(s)) if *s == k => op = bound_of(b).map(|b| (swap(*o), b)),
            _ => {}
        }
    }
    let (mut exit, bound) = op?;
    if negated {
        exit = negate(exit);
    }
    if !exit_when_true {
        exit = negate(exit);
    }
    let e = expr(e, k, &inv)?;
    if degree(&e)? > MAX_DEGREE {
        return None;
    }
    Some(ClosedSpec {
        k,
        acc,
        step,
        exit,
        bound,
        sub,
        e,
    })
}

fn expr(c: &Core, k: usize, inv: &dyn Fn(usize) -> bool) -> Option<Expr> {
    Some(match c {
        Core::LitI(n) => Expr::Lit(*n),
        Core::Var(s) if *s == k => Expr::K,
        Core::Var(s) if inv(*s) => Expr::Inv(*s),
        Core::Bin(NumKind::I, op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), x, y) => {
            Expr::Bin(*op, Box::new(expr(x, k, inv)?), Box::new(expr(y, k, inv)?))
        }
        _ => return None,
    })
}

fn degree(e: &Expr) -> Option<u32> {
    Some(match e {
        Expr::Lit(_) | Expr::Inv(_) => 0,
        Expr::K => 1,
        Expr::Bin(BinOp::Mul, x, y) => degree(x)?.checked_add(degree(y)?)?,
        Expr::Bin(_, x, y) => degree(x)?.max(degree(y)?),
    })
}

const MIN: i128 = i64::MIN as i128;
const MAX: i128 = i64::MAX as i128;

fn fits(v: i128) -> bool {
    (MIN..=MAX).contains(&v)
}

/// Polynomial in `k`, coefficients `c[0] + c[1] k + c[2] k^2 + c[3] k^3`.
type Poly = [i128; MAX_DEGREE as usize + 1];

/// Trip counts below this run the loop itself: the closed form's entry
/// (an extern call that walks boxed `Expr` trees in `i128`, ~35-40 ns) costs
/// more than a short loop, whose crossover measured ~30 iterations (#730).
pub const MIN_CLOSED_TRIPS: u64 = 32;

/// The bound side of an [`EntryGate`].
#[derive(Debug, Clone, Copy)]
pub enum GateBound {
    Lit(i64),
    /// An unchanged `int64` parameter slot.
    Slot(usize),
}

/// The cheap trip-count test a caller runs before [`ClosedSpec::eval`]
/// (inline in the native prologue): the closed form is worth asking only
/// when the counter starts strictly on the far side of the bound, at least
/// [`MIN_CLOSED_TRIPS`] steps away. See [`ClosedSpec::gate`].
#[derive(Debug, Clone, Copy)]
pub struct EntryGate {
    /// The counter slot.
    pub k: usize,
    pub bound: GateBound,
    /// The counter steps up (`+1`): far means `k < bound` and
    /// `bound - k >= MIN_CLOSED_TRIPS`; stepping down, `k > bound` and
    /// `k - bound >= MIN_CLOSED_TRIPS` (differences taken as `u64`, which
    /// is exact once the order test holds).
    pub up: bool,
}

impl EntryGate {
    /// The gate over the parameter words, as the native prologue emits it.
    pub fn far(&self, args: &[u64]) -> bool {
        let Some(&kw) = args.get(self.k) else {
            return false;
        };
        let k = kw as i64;
        let b = match self.bound {
            GateBound::Lit(n) => n,
            GateBound::Slot(s) => match args.get(s) {
                Some(&w) => w as i64,
                None => return false,
            },
        };
        let (lo, hi) = if self.up { (k, b) } else { (b, k) };
        lo < hi && (hi as u64).wrapping_sub(lo as u64) >= MIN_CLOSED_TRIPS
    }
}

impl ClosedSpec {
    /// The entry gate, or `None` when the closed form can never save a
    /// trip, so the caller should not ask it at all.
    ///
    /// Exactness: both paths are exact, so the gate only routes. Restate the
    /// exit over `s = d*(k - bound)`, which rises by one per iteration (see
    /// [`iterations`]). An exit `<`/`<=` over `s` either holds at entry or
    /// never does before the counter wraps, and `/=` holds within one step:
    /// the closed form answers those only with zero or one trip (or
    /// declines), so they always run the loop. For `>`, `>=`, `=` the loop
    /// runs `-s0` or `1 - s0` trips when `s0 < 0` (the counter starts on the
    /// far side), else at most one: a gate that is not far therefore routes
    /// only loops of at most `MIN_CLOSED_TRIPS` trips, or loops the closed
    /// form would decline anyway, to the loop itself.
    pub fn gate(&self) -> Option<EntryGate> {
        let up = self.step == 1;
        let op = if up { self.exit } else { swap(self.exit) };
        if !matches!(op, CmpOp::Gt | CmpOp::Ge | CmpOp::Eq) {
            return None;
        }
        Some(EntryGate {
            k: self.k,
            bound: match self.bound {
                Bound::Lit(n) => GateBound::Lit(n),
                Bound::Inv(s) => GateBound::Slot(s),
            },
            up,
        })
    }

    /// The loop's result from the closed form, or `None` when the loop
    /// would wrap anywhere (or not terminate within `int64`), in which case
    /// the caller must run the loop. Never answers differently from the
    /// loop: see the module docs.
    pub fn eval(&self, args: &[u64]) -> Option<u64> {
        if !closed_form_enabled() {
            return None;
        }
        let arg = |s: usize| args.get(s).map(|&w| w as i64 as i128);
        let k0 = arg(self.k)?;
        let acc0 = arg(self.acc)?;
        let b = match self.bound {
            Bound::Lit(n) => n as i128,
            Bound::Inv(s) => arg(s)?,
        };
        let d = self.step as i128;
        let m = iterations(self.exit, k0, b, d)?;
        if m == 0 {
            return Some(acc0 as i64 as u64);
        }
        // The counter takes k0, k0+d, ..., k0+m*d (the last only tested);
        // monotone, so the end points bound it.
        if !fits(k0 + m * d) {
            return None;
        }
        let last = k0 + (m - 1) * d;
        let (lo, hi) = (k0.min(last), k0.max(last));
        // No node of E overflows at any visited counter value.
        let (elo, ehi) = interval(&self.e, lo, hi, &arg)?;
        // Exact sum over v in [lo, hi] by Faulhaber.
        let p = poly(&self.e, &arg)?;
        let mut total: i128 = 0;
        for (deg, &c) in p.iter().enumerate() {
            if c == 0 {
                continue;
            }
            let s = faulhaber(deg, hi)?.checked_sub(faulhaber(deg, lo - 1)?)?;
            total = total.checked_add(c.checked_mul(s)?)?;
        }
        // No partial sum of the accumulator leaves int64. When E keeps one
        // sign over the visited values the partial sums are monotone, so
        // they lie between acc0 and the final sum (checked below).
        // Otherwise each lies between acc0 + m*min(E,0) and acc0 +
        // m*max(E,0) — conservative; failing it just runs the loop.
        if elo < 0 && ehi > 0 {
            let (down, up) = (m.checked_mul(elo)?, m.checked_mul(ehi)?);
            let (a, b) = if self.sub {
                (acc0.checked_sub(up)?, acc0.checked_sub(down)?)
            } else {
                (acc0.checked_add(down)?, acc0.checked_add(up)?)
            };
            if !fits(a) || !fits(b) {
                return None;
            }
        }
        let r = if self.sub {
            acc0.checked_sub(total)?
        } else {
            acc0.checked_add(total)?
        };
        // The final sum bounds the monotone case; checked for all.
        fits(r).then_some(r as i64 as u64)
    }
}

/// The number of loop iterations: the least `j >= 0` with
/// `(k0 + j*d) EXIT b`, or `None` if the counter would have to wrap first.
fn iterations(exit: CmpOp, k0: i128, b: i128, d: i128) -> Option<i128> {
    // s(j) = d*(k(j) - b) = s0 + j increases by one per iteration.
    let s0 = d * (k0 - b);
    // `k OP b` restated over s (an order flips when d = -1).
    let op = if d == 1 { exit } else { swap(exit) };
    let holds = |s: i128| match op {
        CmpOp::Lt => s < 0,
        CmpOp::Le => s <= 0,
        CmpOp::Gt => s > 0,
        CmpOp::Ge => s >= 0,
        CmpOp::Eq => s == 0,
        CmpOp::Ne => s != 0,
    };
    if holds(s0) {
        return Some(0);
    }
    // First j >= 1 at which it holds, as s rises from s0.
    let m = match op {
        CmpOp::Lt | CmpOp::Le => return None, // only gets further from true
        CmpOp::Gt => 1 - s0,                  // s0 <= 0
        CmpOp::Ge | CmpOp::Eq => -s0,         // need s0 < 0
        CmpOp::Ne => 1,                       // s0 == 0
    };
    (m >= 1 && holds(s0 + m)).then_some(m)
}

/// Interval of `e` over `k` in `[lo, hi]`; `None` if any node can leave
/// `int64` (the loop would wrap there).
fn interval(
    e: &Expr,
    lo: i128,
    hi: i128,
    arg: &dyn Fn(usize) -> Option<i128>,
) -> Option<(i128, i128)> {
    let r = match e {
        Expr::Lit(n) => (*n as i128, *n as i128),
        Expr::K => (lo, hi),
        Expr::Inv(s) => {
            let v = arg(*s)?;
            (v, v)
        }
        Expr::Bin(op, x, y) => {
            let (a, b) = interval(x, lo, hi, arg)?;
            let (c, d) = interval(y, lo, hi, arg)?;
            // Operands are within int64, so none of these overflow i128.
            match op {
                BinOp::Add => (a + c, b + d),
                BinOp::Sub => (a - d, b - c),
                BinOp::Mul => {
                    let ps = [a * c, a * d, b * c, b * d];
                    (*ps.iter().min()?, *ps.iter().max()?)
                }
                _ => return None,
            }
        }
    };
    (fits(r.0) && fits(r.1)).then_some(r)
}

fn poly(e: &Expr, arg: &dyn Fn(usize) -> Option<i128>) -> Option<Poly> {
    let mut out: Poly = [0; MAX_DEGREE as usize + 1];
    match e {
        Expr::Lit(n) => out[0] = *n as i128,
        Expr::K => out[1] = 1,
        Expr::Inv(s) => out[0] = arg(*s)?,
        Expr::Bin(op, x, y) => {
            let (p, q) = (poly(x, arg)?, poly(y, arg)?);
            match op {
                BinOp::Add | BinOp::Sub => {
                    for i in 0..out.len() {
                        out[i] = if matches!(op, BinOp::Add) {
                            p[i].checked_add(q[i])?
                        } else {
                            p[i].checked_sub(q[i])?
                        };
                    }
                }
                BinOp::Mul => {
                    for (i, &a) in p.iter().enumerate() {
                        for (j, &b) in q.iter().enumerate() {
                            if a == 0 || b == 0 {
                                continue;
                            }
                            let t = out.get_mut(i + j)?;
                            *t = t.checked_add(a.checked_mul(b)?)?;
                        }
                    }
                }
                _ => return None,
            }
        }
    }
    Some(out)
}

/// `F_p(n)` with `F_p(n) - F_p(n-1) = n^p` for every integer `n`
/// (Faulhaber), so `Σ_{v=lo}^{hi} v^p = F_p(hi) - F_p(lo-1)`.
fn faulhaber(p: usize, n: i128) -> Option<i128> {
    let n1 = n.checked_add(1)?;
    match p {
        0 => Some(n),
        1 => Some(n.checked_mul(n1)? / 2),
        2 => Some(
            n.checked_mul(n1)?
                .checked_mul(n.checked_mul(2)?.checked_add(1)?)?
                / 6,
        ),
        3 => {
            let t = n.checked_mul(n1)? / 2;
            t.checked_mul(t)
        }
        _ => None,
    }
}

/// The native prologue's entry to [`ClosedSpec::eval`]: `args` holds the
/// `n` parameter words; on a hit the result is written to `out` and `1` is
/// returned, else `0` (run the loop).
///
/// # Safety
/// `spec` points to a live [`ClosedSpec`] (owned by the calling
/// [`NativeEdition`](super::native::NativeEdition)), `args` to `n` readable
/// words and `out` to one writable word.
#[cfg(feature = "jit")]
pub(crate) unsafe extern "C" fn jit_closed_form(
    spec: *const ClosedSpec,
    args: *const u64,
    n: u64,
    out: *mut u64,
) -> u64 {
    let spec = unsafe { &*spec };
    let args = unsafe { std::slice::from_raw_parts(args, n as usize) };
    match spec.eval(args) {
        Some(w) => {
            unsafe { *out = w };
            1
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faulhaber_matches_brute_force() {
        for p in 0..=3usize {
            for lo in -12i128..12 {
                for hi in lo..14 {
                    let want: i128 = (lo..=hi).map(|v| v.pow(p as u32)).sum();
                    let got = faulhaber(p, hi).unwrap() - faulhaber(p, lo - 1).unwrap();
                    assert_eq!(got, want, "p={p} [{lo},{hi}]");
                }
            }
        }
    }

    #[test]
    fn iterations_match_brute_force() {
        let ops = [
            CmpOp::Lt,
            CmpOp::Le,
            CmpOp::Gt,
            CmpOp::Ge,
            CmpOp::Eq,
            CmpOp::Ne,
        ];
        for op in ops {
            for d in [-1i128, 1] {
                for k0 in -6i128..6 {
                    for b in -6i128..6 {
                        let brute = (0..40).find(|&j| {
                            let v = k0 + j * d;
                            match op {
                                CmpOp::Lt => v < b,
                                CmpOp::Le => v <= b,
                                CmpOp::Gt => v > b,
                                CmpOp::Ge => v >= b,
                                CmpOp::Eq => v == b,
                                CmpOp::Ne => v != b,
                            }
                        });
                        assert_eq!(
                            iterations(op, k0, b, d),
                            brute,
                            "{op:?} d={d} k0={k0} b={b}"
                        );
                    }
                }
            }
        }
    }

    // --- differential: fast path on vs off, every tier -------------------

    use crate::environment::Environment;
    use crate::jit::{Jit, Value};
    use crate::reader::read;

    struct Shape {
        name: &'static str,
        src: &'static str,
        /// Counter slot and step, and the exit test over (k, args).
        k: usize,
        step: i64,
        exit: fn(i64, &[i64]) -> bool,
    }

    const SHAPES: &[Shape] = &[
        Shape {
            name: "tsum",
            src: "(defun-typed (tsum int64) ((n int64) (acc int64)) \
                  (if (= n 0) acc (tsum (- n 1) (+ acc n))))",
            k: 0,
            step: -1,
            exit: |k, _| k == 0,
        },
        Shape {
            name: "sq-up",
            src: "(defun-typed (sq-up int64) ((k int64) (b int64) (acc int64)) \
                  (if (> k b) acc (sq-up (+ k 1) b (+ acc (* k k)))))",
            k: 0,
            step: 1,
            exit: |k, a| k > a[1],
        },
        Shape {
            name: "cube-down",
            src: "(defun-typed (cube-down int64) ((acc int64) (k int64) (b int64)) \
                  (if (<= k b) acc (cube-down (- acc (* (* k k) k)) (- k 1) b)))",
            k: 1,
            step: -1,
            exit: |k, a| k <= a[2],
        },
        Shape {
            name: "affine",
            src: "(defun-typed (affine int64) ((k int64) (a int64) (c int64) (acc int64)) \
                  (if (not (< k 100)) acc (affine (+ 1 k) a c (+ (- (* a k) c) acc))))",
            k: 0,
            step: 1,
            exit: |k, _| k >= 100,
        },
        Shape {
            name: "swapped",
            src: "(defun-typed (swapped int64) ((k int64) (b int64) (acc int64)) \
                  (if (< k b) (swapped (+ k 1) b (+ acc k)) acc))",
            k: 0,
            step: 1,
            exit: |k, a| k >= a[1],
        },
        Shape {
            name: "eq-up",
            src: "(defun-typed (eq-up int64) ((k int64) (b int64) (acc int64)) \
                  (if (= b k) acc (eq-up (+ k 1) b (+ acc (- k 5)))))",
            k: 0,
            step: 1,
            exit: |k, a| k == a[1],
        },
        Shape {
            name: "ne-down",
            src: "(defun-typed (ne-down int64) ((k int64) (acc int64)) \
                  (if (/= k 7) acc (ne-down (+ k -1) (- acc (* 3 k)))))",
            k: 0,
            step: -1,
            exit: |k, _| k != 7,
        },
    ];

    fn xorshift(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }

    /// Does the loop stop within `cap` iterations (counter wrapping as
    /// the compiled code wraps)?
    fn terminates(sh: &Shape, args: &[i64], cap: u32) -> bool {
        let mut k = args[sh.k];
        for _ in 0..=cap {
            if (sh.exit)(k, args) {
                return true;
            }
            k = k.wrapping_add(sh.step);
        }
        false
    }

    fn interesting(s: &mut u64) -> i64 {
        const EDGES: [i64; 9] = [
            0,
            1,
            -1,
            i64::MAX,
            i64::MIN,
            1 << 31,
            -(1 << 31),
            3_037_000_499, // ~sqrt(MAX)
            2_097_151,     // ~cbrt(MAX)
        ];
        let r = xorshift(s);
        let base = match r % 4 {
            0 => EDGES[(r >> 8) as usize % EDGES.len()],
            1 => (r >> 3) as i64,
            2 => ((r >> 20) as i64) % 1000,
            _ => -(((r >> 1) as i64) % (1i64 << 62)),
        };
        base.wrapping_add(((xorshift(s) % 7) as i64) - 3)
    }

    #[test]
    fn differential_on_off_all_tiers() {
        let env = Environment::new_with_builtins();
        // `j` is compiled (native prologue under `jit`, else the closure
        // edition's entry); `r` is never compiled, so it runs the reference
        // interpreter with no closed form at all.
        let (mut j, mut r) = (Jit::new(), Jit::new());
        for sh in SHAPES {
            for x in [&mut j, &mut r] {
                x.define(&read(sh.src, &env).unwrap())
                    .unwrap_or_else(|e| panic!("{}: {e}", sh.name));
            }
        }
        j.compile_all();
        for sh in SHAPES {
            assert!(
                j.get(sh.name).unwrap().closed.borrow().is_some(),
                "{} not recognized",
                sh.name
            );
        }
        let run = |j: &Jit, name: &str, args: &[i64]| {
            let vals: Vec<Value> = args.iter().map(|&a| Value::Int(a)).collect();
            let (v, _, f) = j.call_with_array_writeback(name, &vals).unwrap();
            (v, f.overflow, f.div_by_zero)
        };
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let (mut hits, mut cases) = (0, 0);
        for sh in SHAPES {
            let arity = j.get(sh.name).unwrap().params.borrow().len();
            let mut tried = 0;
            while tried < 400 {
                let mut args: Vec<i64> = (0..arity).map(|_| interesting(&mut seed)).collect();
                // Put the bound within reach of the counter about half the time.
                if arity > 1 && xorshift(&mut seed).is_multiple_of(2) {
                    let k = args[sh.k];
                    let delta = (xorshift(&mut seed) % 3000) as i64 - 1500;
                    for (p, a) in args.iter_mut().enumerate() {
                        if p != sh.k && (xorshift(&mut seed).is_multiple_of(2)) {
                            *a = k.wrapping_add(delta);
                        }
                    }
                }
                if sh.name == "tsum" || sh.name == "ne-down" || sh.name == "affine" {
                    // Counter near its exit.
                    let near = match sh.name {
                        "tsum" => 0,
                        "ne-down" => 7,
                        _ => 100,
                    };
                    if xorshift(&mut seed).is_multiple_of(2) {
                        args[sh.k] = near + (xorshift(&mut seed) % 3000) as i64 - 10;
                    }
                }
                if !terminates(sh, &args, 4000) {
                    continue;
                }
                tried += 1;
                cases += 1;
                let words: Vec<u64> = args.iter().map(|&a| a as u64).collect();
                let spec = j.get(sh.name).unwrap().closed.borrow().clone().unwrap();
                set_closed_form_enabled(true);
                if spec.eval(&words).is_some() {
                    hits += 1;
                }
                let on = run(&j, sh.name, &args);
                set_closed_form_enabled(false);
                let off = run(&j, sh.name, &args);
                let reference = run(&r, sh.name, &args);
                set_closed_form_enabled(true);
                assert_eq!(on, off, "{}{args:?}: native on vs off", sh.name);
                assert_eq!(on, reference, "{}{args:?}: on vs reference", sh.name);
            }
        }
        set_closed_form_enabled(true);
        // The fast path must actually be exercised, not just declined.
        eprintln!("closed-form hits: {hits}/{cases}");
        assert!(hits * 3 > cases, "only {hits}/{cases} closed-form hits");
    }

    /// Exact overflow boundaries: the fast path answers right up to the
    /// last representable sum and declines from the first wrap on.
    #[test]
    fn tsum_boundary_is_exact() {
        let env = Environment::new_with_builtins();
        let mut j = Jit::new();
        j.define(&read(SHAPES[0].src, &env).unwrap()).unwrap();
        j.compile_all();
        let spec = j.get("tsum").unwrap().closed.borrow().clone().unwrap();
        let n = 4_294_967_295i64; // n(n+1)/2 = MAX - 2147483647
        let tri = (n as i128) * (n as i128 + 1) / 2;
        let slack = (i64::MAX as i128 - tri) as i64;
        let ev = |n: i64, acc: i64| spec.eval(&[n as u64, acc as u64]).map(|w| w as i64);
        assert_eq!(ev(n, slack), Some(i64::MAX));
        assert_eq!(ev(n, slack + 1), None, "first wrapping input must decline");
        assert_eq!(ev(n + 1, 0), None);
        assert_eq!(ev(-1, 0), None, "a negative count wraps the counter");
        assert_eq!(ev(0, i64::MIN), Some(i64::MIN));
        assert_eq!(ev(10, i64::MIN), Some(i64::MIN + 55));
        // The native edition agrees, flag clear, at the last good input.
        let (v, _, f) = j
            .call_with_array_writeback("tsum", &[Value::Int(n), Value::Int(slack)])
            .unwrap();
        assert_eq!(v, Value::Int(i64::MAX));
        assert!(!f.overflow);
    }

    /// #730: the entry gate only routes. A call it keeps away from the
    /// closed form runs at most `MIN_CLOSED_TRIPS` trips, or is one the
    /// closed form declines anyway; a call it lets through is a long loop.
    /// Swept across the threshold for every shape, both directions.
    #[test]
    fn entry_gate_routes_only_short_or_declined_loops() {
        let env = Environment::new_with_builtins();
        let mut j = Jit::new();
        for sh in SHAPES {
            j.define(&read(sh.src, &env).unwrap()).unwrap();
        }
        j.compile_all();
        let cap = MIN_CLOSED_TRIPS as i64 + 8;
        for sh in SHAPES {
            let spec = j.get(sh.name).unwrap().closed.borrow().clone().unwrap();
            let arity = j.get(sh.name).unwrap().params.borrow().len();
            let Some(gate) = spec.gate() else {
                // `<`/`<=`/`/=` exits: the closed form never saves a trip.
                assert_eq!(sh.name, "ne-down", "{} lost its gate", sh.name);
                continue;
            };
            for k0 in -cap..cap {
                for b in -cap..cap {
                    let mut args = vec![2i64; arity];
                    args[sh.k] = k0;
                    for (p, a) in args.iter_mut().enumerate() {
                        if p != sh.k && p != spec.acc {
                            *a = b;
                        }
                    }
                    args[spec.acc] = 0;
                    let words: Vec<u64> = args.iter().map(|&a| a as u64).collect();
                    let trips = (0..=4 * cap as u32).find(|&t| {
                        let k = k0 + t as i64 * sh.step;
                        let mut at = args.clone();
                        at[sh.k] = k;
                        (sh.exit)(k, &at)
                    });
                    if gate.far(&words) {
                        let t = trips.unwrap_or_else(|| panic!("{}{args:?}", sh.name));
                        assert!(t as u64 >= MIN_CLOSED_TRIPS, "{}{args:?}: {t}", sh.name);
                    } else {
                        assert!(
                            trips.is_some_and(|t| t as u64 <= MIN_CLOSED_TRIPS)
                                || spec.eval(&words).is_none(),
                            "{}{args:?}: gate kept a long answered loop",
                            sh.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn unrecognized_shapes_decline() {
        let env = Environment::new_with_builtins();
        let mut j = Jit::new();
        for src in [
            // step of 2
            "(defun-typed (s2 int64) ((n int64) (acc int64)) (if (<= n 0) acc (s2 (- n 2) (+ acc n))))",
            // accumulator multiplied
            "(defun-typed (fact int64) ((n int64) (acc int64)) (if (= n 0) acc (fact (- n 1) (* acc n))))",
            // division in E
            "(defun-typed (dv int64) ((n int64) (acc int64)) (if (= n 0) acc (dv (- n 1) (+ acc (/ 100 n)))))",
            // degree 4
            "(defun-typed (q4 int64) ((n int64) (acc int64)) (if (= n 0) acc (q4 (- n 1) (+ acc (* (* n n) (* n n))))))",
            // E reads the accumulator
            "(defun-typed (ea int64) ((n int64) (acc int64)) (if (= n 0) acc (ea (- n 1) (+ acc (* acc n)))))",
            // second parameter changes too
            "(defun-typed (two int64) ((n int64) (m int64) (acc int64)) (if (= n 0) acc (two (- n 1) (+ m 1) (+ acc m))))",
        ] {
            j.define(&read(src, &env).unwrap()).unwrap();
        }
        j.compile_all();
        for name in ["s2", "fact", "dv", "q4", "ea", "two"] {
            assert!(
                j.get(name).unwrap().closed.borrow().is_none(),
                "{name} must not be recognized"
            );
        }
    }
}
