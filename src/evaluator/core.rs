use super::*;
use smallvec::SmallVec;
use std::cell::RefCell;
use std::rc::Rc;
/// Default maximum recursion depth (number of pending non-tail Lisp calls)
/// before a recoverable error is returned instead of overflowing the native
/// stack.
///
/// The unit is one pending non-tail call of a function written in Lisp
/// (issue #820): builtins, special forms and argument evaluation cost
/// nothing. The tree-walking interpreter uses large stack frames, so the
/// default is calibrated to fit comfortably within the large stack provided
/// by [`crate::with_large_stack`] ([`crate::INTERPRETER_STACK_SIZE`]). Hosts
/// that run the interpreter on a smaller stack should lower it via
/// [`set_eval_depth_limit`]. See issues #61 (this guard) and #62 (TCO).
///
/// On `wasm32` the host owns the stack and a `with_large_stack` thread cannot
/// exist, so the default there is 500. Two stacks are in play (#619): the
/// shadow stack in linear memory, which [`crate::stack`] guards directly, and
/// the engine's own stack, which holds the WebAssembly frames and cannot be
/// read from inside the module. The second is the tighter one in a Chromium
/// Worker, where an `eval` recursion trapped at about 1,170 frames; 500 leaves
/// more than 2x headroom there. Measurements: `docs/wasm.md`. Raise it with
/// [`set_eval_depth_limit`] only on a host you have measured. On native
/// targets compiled (typed) code shares this one limit — see
/// [`crate::set_typed_call_depth_limit`], which is an alias of this setter
/// there; on `wasm32` typed code keeps its own smaller cap.
///
/// The default is profile-dependent on native targets (#820 part 3): a debug
/// frame costs roughly ten times a release frame (measured: the most
/// expensive recursion shape, through `mapcar`, exhausts a 512 MiB stack at
/// ~36,500 pending calls in release but at ~4,100 in debug), so reaching
/// 50,000 in a debug build would mean touching ~6.5 GiB of real memory. The
/// release default is 50,000 on a 2 GiB interpreter stack (~2.9x headroom
/// over the worst measured shape); the debug default is 4,000 on a 1 GiB
/// stack (~2x headroom). The exact number is a host detail, not part of the
/// language; boundary tests read it at runtime.
#[cfg(all(not(target_arch = "wasm32"), not(debug_assertions)))]
pub const DEFAULT_EVAL_DEPTH_LIMIT: usize = 50_000;
/// See the release constant of the same name: debug frames are ~10x larger,
/// so the debug default is smaller and its stack smaller with it.
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
pub const DEFAULT_EVAL_DEPTH_LIMIT: usize = 4_000;
/// See the non-wasm32 constant of the same name.
#[cfg(target_arch = "wasm32")]
pub const DEFAULT_EVAL_DEPTH_LIMIT: usize = 500;

thread_local! {
    /// Pending non-tail Lisp calls (#820): one per lambda/fexpr/vau/macro
    /// expander/compiled function call that has not returned and was not
    /// replaced by a tail call. This is the one counter the eval-depth limit
    /// is compared against, shared by the tree-walker and compiled code.
    static EVAL_DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Whether the current trampoline run already holds its one unit
    /// (`EVAL_DEPTH` incremented for a body it entered). A run holds at most
    /// one: later tail calls in the same run take nothing. This is the
    /// run's field, not a plain thread-local, because `apply` hands a body
    /// step to a new run whose caller already took the unit.
    static RUN_HOLDS_UNIT: Cell<bool> = const { Cell::new(false) };
    static EVAL_DEPTH_LIMIT: Cell<usize> = const { Cell::new(DEFAULT_EVAL_DEPTH_LIMIT) };
    /// The most Lisp code may raise the limit to with `SET-EVAL-DEPTH-LIMIT!`
    /// (issue #520): whatever the host last set via [`set_eval_depth_limit`].
    /// Only the host knows how big the native stack is, so Lisp — possibly
    /// sandboxed — may lower the limit and restore it, never exceed this.
    static EVAL_DEPTH_CEILING: Cell<usize> = const { Cell::new(DEFAULT_EVAL_DEPTH_LIMIT) };
}

thread_local! {
    /// Kernel fuel (issue #284 Phase 2): a per-thread step budget charged
    /// once per trampoline iteration in `run_trampoline` — i.e. once per
    /// `eval`/`exec` entry *and* once per TCO tail step, in both the
    /// tree-walking and compiled-code worlds. `-1` means unarmed (the
    /// default; one predictable load+branch on the hot path). This is the
    /// step-granular backstop under `lib/22-guard.lisp`'s WITH-FUEL, closing
    /// the Phase-1 leaks (closures defined outside the fence, user macros
    /// expanding to loops, quasiquote bodies): the Lisp fence arms it at
    /// `budget * $guard-kernel-step-multiplier` and restores it on exit.
    static KERNEL_FUEL: Cell<i64> = const { Cell::new(-1) };
}

/// The most units `UNWIND-PROTECT` cleanup forms may use after a fence is
/// exhausted (docs/fuel.md F6).
const CLEANUP_ALLOWANCE: u64 = 256;

/// How the current budget was armed, which decides who may lift it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Armed {
    /// No budget.
    Not,
    /// By `kernel-fuel-set!` where no budget was imposed: the program limited
    /// itself and may raise or disarm it.
    ByProgram,
    /// By the host, for a whole top-level unit.
    ByHost,
    /// By `with-fuel`, or as a spawned child's budget.
    ByFence,
}

/// Everything about the current budget except the units left, which are in
/// [`KERNEL_FUEL`]. After exhaustion that counter holds the cleanup allowance,
/// so charging needs no second case.
#[derive(Clone, Copy)]
struct Budget {
    armed: Armed,
    /// Which budget this is, for returning a child's unused fuel to the one
    /// that paid (F7). Unique in the process.
    #[cfg_attr(not(feature = "concurrency"), allow(dead_code))]
    id: u64,
    exhausted: bool,
    /// The allowance granted at exhaustion.
    allowance: u64,
    /// What the enclosing budget has left if this one is spent to 0; `None`
    /// when nothing encloses it.
    enclosing_left: Option<u64>,
    /// In a child that a budget paid for, the units held back from the start as
    /// its cleanup allowance (F7).
    reserve: Option<u64>,
}

const NO_BUDGET: Budget = Budget {
    armed: Armed::Not,
    id: 0,
    exhausted: false,
    allowance: 0,
    enclosing_left: None,
    reserve: None,
};

fn new_budget(armed: Armed, enclosing_left: Option<u64>) -> Budget {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Budget {
        armed,
        id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        enclosing_left,
        ..NO_BUDGET
    }
}

thread_local! {
    static BUDGET: Cell<Budget> = const { Cell::new(NO_BUDGET) };
    /// The budgets around the current one, outermost first: one entry per
    /// active `with-fuel`. Their counters are not kept, because each is found
    /// from `enclosing_left` of the next one in.
    static ENCLOSING: std::cell::RefCell<Vec<Budget>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The most an enclosing budget with `left` units may hand to a nested fence or
/// a child: all but 1/64 (F5, F7).
fn grantable(left: u64) -> u64 {
    left - left / 64
}

// ---------------------------------------------------------------------------
// Capability mask (#320): DYNAMIC-EXTENT attenuation. `None` = unmasked
// (host grants only). WITH-CAPABILITIES (a kernel special form) arms the
// mask around its body with RAII restore, and every kernel capability check
// consults it — so attenuation follows the call, not the lexical fence
// body: helpers called from inside a fence are fenced too, and there is no
// Lisp-callable way to widen it.
// ---------------------------------------------------------------------------

thread_local! {
    static CAP_MASK: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Open a `with-fuel` fence that asked for `requested` units (F5).
pub(crate) fn fuel_fence_enter(requested: u64) {
    end_paid_work();
    let left = kernel_fuel_remaining();
    let grant = left.map_or(requested, |r| requested.min(grantable(r)));
    let grant = grant.min(i64::MAX as u64);
    let outer = BUDGET.with(|b| b.replace(new_budget(Armed::ByFence, left.map(|r| r - grant))));
    ENCLOSING.with(|e| e.borrow_mut().push(outer));
    KERNEL_FUEL.with(|f| f.set(grant as i64));
}

/// Close the innermost `with-fuel` fence. Its unused units return to the
/// enclosing budget; if it was exhausted, that budget also pays for what the
/// cleanup forms used (F6).
pub(crate) fn fuel_fence_leave() {
    let outer = ENCLOSING
        .with(|e| e.borrow_mut().pop())
        .unwrap_or(NO_BUDGET);
    let inner = BUDGET.with(|b| b.replace(outer));
    KERNEL_FUEL.with(|f| {
        let left = f.get().max(0) as u64;
        f.set(match inner.enclosing_left {
            None => {
                super::parts::forget();
                -1
            }
            Some(k) if inner.exhausted => (k + left).saturating_sub(inner.allowance) as i64,
            Some(k) => (k + left) as i64,
        });
    });
}

/// Arm a spawned child's budget on its own thread. It is a fence, not only a
/// budget: the child may not raise or disarm it. The thread ends with it.
///
/// When a parent `paid` for the child, `units` must cover its cleanup too, so
/// the allowance is held back from them. Otherwise each child would bring 256
/// units that no budget pays for.
#[cfg(feature = "concurrency")]
pub(crate) fn fuel_arm_child(units: u64, paid: bool) {
    let units = units.min(i64::MAX as u64);
    let reserve = paid.then(|| CLEANUP_ALLOWANCE.min(units / 64));
    BUDGET.with(|b| {
        b.set(Budget {
            reserve,
            ..new_budget(Armed::ByFence, None)
        });
    });
    KERNEL_FUEL.with(|f| f.set((units - reserve.unwrap_or(0)) as i64));
}

/// What a child has not used, to return to its parent: 0 once exhausted.
#[cfg(feature = "concurrency")]
pub(crate) fn fuel_unused() -> u64 {
    let budget = BUDGET.with(|b| b.get());
    if budget.exhausted {
        0
    } else {
        kernel_fuel_remaining().unwrap_or(0) + budget.reserve.unwrap_or(0)
    }
}

/// Take a child's budget from the current one (F7). `None` for `requested`
/// asks for as much as possible. Returns the child's units, `None` for an
/// unlimited child, and the budget that paid, if one is armed.
#[cfg(feature = "concurrency")]
pub(crate) fn fuel_take_for_child(requested: Option<u64>) -> (Option<u64>, Option<u64>) {
    let Some(left) = kernel_fuel_remaining() else {
        return (requested, None);
    };
    let grant = requested.unwrap_or(u64::MAX).min(grantable(left));
    KERNEL_FUEL.with(|f| f.set((left - grant) as i64));
    (Some(grant), Some(BUDGET.with(|b| b.get().id)))
}

/// Return `units` that a child did not use to the budget `payer` (F7). They are
/// lost if that budget has ended or is exhausted.
#[cfg(feature = "concurrency")]
pub(crate) fn fuel_refund(payer: u64, units: u64) {
    let current = BUDGET.with(|b| b.get());
    if current.id == payer {
        if !current.exhausted {
            KERNEL_FUEL.with(|f| f.set(f.get() + units as i64));
        }
        return;
    }
    ENCLOSING.with(|e| {
        let mut enclosing = e.borrow_mut();
        let Some(i) = enclosing.iter().position(|b| b.id == payer) else {
            return;
        };
        if enclosing[i].exhausted {
            return;
        }
        // The payer's units are held by the next budget in.
        if let Some(next) = enclosing.get_mut(i + 1) {
            next.enclosing_left = next.enclosing_left.map(|k| k + units);
        } else {
            BUDGET.with(|b| {
                let mut inner = b.get();
                inner.enclosing_left = inner.enclosing_left.map(|k| k + units);
                b.set(inner);
            });
        }
    });
}

/// `(kernel-fuel-set! n)`: set the current budget from Lisp. A program may
/// lower a budget that something else imposed, never raise or disarm it (F5);
/// what it gives up counts as spent. Returns the previous count, or `Err` when
/// refused.
pub(crate) fn fuel_set_from_lisp(requested: Option<u64>) -> Result<Option<u64>, ()> {
    end_paid_work();
    let previous = kernel_fuel_remaining();
    match (BUDGET.with(|b| b.get().armed), previous) {
        (Armed::ByHost | Armed::ByFence, Some(left)) => match requested {
            Some(n) if n <= left => KERNEL_FUEL.with(|f| f.set(n as i64)),
            _ => return Err(()),
        },
        _ => {
            BUDGET.with(|b| {
                b.set(match requested {
                    Some(_) => new_budget(Armed::ByProgram, None),
                    None => NO_BUDGET,
                });
            });
            KERNEL_FUEL.with(|f| {
                f.set(requested.map_or(-1, |n| n.min(i64::MAX as u64) as i64));
            });
        }
    }
    Ok(previous)
}

/// Are we inside a `with-fuel` fence, or in a child with a budget?
pub(crate) fn fuel_fenced() -> bool {
    BUDGET.with(|b| b.get().armed == Armed::ByFence)
}

/// Is any guard fence active: a `WITH-FUEL` extent or a capability mask?
pub(crate) fn inside_fence() -> bool {
    fuel_fenced() || CAP_MASK.with(|m| m.borrow().is_some())
}

/// Does the current mask allow capability `name`? Unmasked = yes.
pub fn cap_mask_allows(name: &str) -> bool {
    CAP_MASK.with(|m| match &*m.borrow() {
        None => true,
        Some(mask) => mask.iter().any(|c| c == name),
    })
}

/// Replace the mask, returning the previous state. `pub(crate)`: only the
/// WITH-CAPABILITIES special form (RAII) may call this — deliberately no
/// Lisp-facing setter exists.
pub(crate) fn cap_mask_set(mask: Option<Vec<String>>) -> Option<Vec<String>> {
    CAP_MASK.with(|m| std::mem::replace(&mut *m.borrow_mut(), mask))
}

/// The current mask (for `capabilities-effective` introspection).
pub(crate) fn cap_mask_get() -> Option<Vec<String>> {
    CAP_MASK.with(|m| m.borrow().clone())
}

/// Run `f`, which builds a new world from the embedded library, outside the
/// caller's fuel budget and recursion depth, and restore both afterwards.
///
/// Library boot code treats any failure as a broken build and panics, so a
/// caller who is short of fuel or deep in recursion must not be able to make
/// it fail: `(with-fuel 2000 (clone-interpreter))` ended the process (#783).
/// `f` must evaluate no code of the caller's.
#[cfg(feature = "concurrency")]
pub(crate) fn with_limits_suspended<T>(f: impl FnOnce() -> T) -> T {
    let fuel = KERNEL_FUEL.with(|c| c.replace(-1));
    let depth = EVAL_DEPTH.with(|c| c.replace(0));
    let holds = RUN_HOLDS_UNIT.with(|c| c.replace(false));
    let limit = EVAL_DEPTH_LIMIT.with(|c| c.replace(DEFAULT_EVAL_DEPTH_LIMIT));
    let out = f();
    EVAL_DEPTH_LIMIT.with(|c| c.set(limit));
    RUN_HOLDS_UNIT.with(|c| c.set(holds));
    EVAL_DEPTH.with(|c| c.set(depth));
    KERNEL_FUEL.with(|c| c.set(fuel));
    out
}

/// Arm (Some) or disarm (None) the current thread's kernel fuel budget from the
/// host, returning the previous state so callers can restore it on scope exit.
///
/// A budget armed here is a fence for the Lisp code that runs under it:
/// `kernel-fuel-set!` can lower it, not raise or disarm it (docs/fuel.md F5).
pub fn set_kernel_fuel(fuel: Option<u64>) -> Option<u64> {
    end_paid_work();
    super::parts::forget();
    BUDGET.with(|b| {
        let mut budget = b.get();
        // Inside a `with-fuel` the fence stays, with a new count.
        if budget.armed != Armed::ByFence {
            budget = match fuel {
                Some(_) => new_budget(Armed::ByHost, None),
                None => NO_BUDGET,
            };
        }
        budget.exhausted = false;
        b.set(budget);
    });
    KERNEL_FUEL.with(|f| {
        let prev = f.get();
        f.set(match fuel {
            Some(n) => n.min(i64::MAX as u64) as i64,
            None => -1,
        });
        if prev < 0 { None } else { Some(prev as u64) }
    })
}

/// Work of the host with a price of its own (docs/fuel.md F8, F10): while this
/// lives, the budget stays armed and is not charged. Only for work that runs no
/// code of the program, except within a [`charged_part`].
pub(crate) struct PaidWork {
    entered: bool,
}

/// The paid work in progress.
struct Paid {
    /// The budget, by [`Budget::id`].
    budget: u64,
    /// The units left of it.
    left: i64,
    /// Is the rest of the work still the library's own? Asked again whenever
    /// code of the program has run.
    librarys: Rc<dyn Fn() -> bool>,
}

thread_local! {
    static PAID: RefCell<Option<Paid>> = const { RefCell::new(None) };
}

/// End the paid work in progress, if any: the budget is charged again.
fn end_paid_work() -> Option<Paid> {
    let budget = BUDGET.get();
    let paid = PAID
        .take()
        .filter(|p| kernel_fuel_armed() && !budget.exhausted && budget.id == p.budget)?;
    KERNEL_FUEL.set(paid.left);
    Some(paid)
}

impl PaidWork {
    /// `librarys` tells, after code of the program has run in a
    /// [`charged_part`], whether the rest still has a price of its own.
    pub(crate) fn enter(librarys: impl Fn() -> bool + 'static) -> PaidWork {
        let entered =
            kernel_fuel_armed() && PAID.with_borrow(|p| p.is_none()) && !BUDGET.get().exhausted;
        if entered {
            suspend_charges(Rc::new(librarys));
        }
        PaidWork { entered }
    }
}

/// Stop charging the current budget.
fn suspend_charges(librarys: Rc<dyn Fn() -> bool>) {
    PAID.set(Some(Paid {
        budget: BUDGET.get().id,
        left: KERNEL_FUEL.get(),
        librarys,
    }));
    KERNEL_FUEL.set(i64::MAX);
}

impl Drop for PaidWork {
    fn drop(&mut self) {
        if self.entered {
            end_paid_work();
        }
    }
}

/// Run a part of paid work that is charged all the same: the program's own
/// code. It can redefine what the rest of the work uses, and then the rest is
/// charged too.
pub(crate) fn charged_part<T>(f: impl FnOnce() -> T) -> T {
    let outer = end_paid_work();
    let out = f();
    if let Some(p) = outer {
        let budget = BUDGET.get();
        let same = kernel_fuel_armed() && !budget.exhausted && budget.id == p.budget;
        if same && (p.librarys)() {
            suspend_charges(p.librarys);
        }
    }
    out
}

/// Is a kernel fuel budget armed on this thread (`with-fuel`, `step-count`,
/// a host budget)? One thread-local load.
#[inline]
pub(crate) fn kernel_fuel_armed() -> bool {
    KERNEL_FUEL.with(|f| f.get() >= 0)
}

/// The current thread's remaining kernel fuel, or `None` when unarmed. After
/// exhaustion, what is left of the cleanup allowance.
pub fn kernel_fuel_remaining() -> Option<u64> {
    KERNEL_FUEL.with(|f| {
        let v = f.get();
        if v < 0 { None } else { Some(v as u64) }
    })
}

/// Return units charged for data that did not arrive.
pub(crate) fn fuel_give_back(units: u64) {
    KERNEL_FUEL.with(|f| {
        if f.get() >= 0 {
            f.set(f.get() + units as i64);
        }
    });
}

/// Charge one kernel fuel step; error when the armed budget is spent.
#[inline]
pub(crate) fn charge_kernel_fuel() -> Result<(), LispError> {
    charge_kernel_fuel_n(1)
}

/// Charge `n` units before the work they pay for (F2). If fewer are left, none
/// of the work may run: the budget is exhausted.
///
/// Exhaustion signals [`LispError::FuelExhausted`] — a control-flow signal,
/// not an ordinary error, riding the same propagation path as `Return`/
/// `Go`/`Throw`/`ReturnFrom` (issue #457). Ordinary guest `HANDLER-CASE`
/// does not intercept it, so code positioned *inside* the very fence that
/// exhausted cannot catch its own exhaustion and loop past it. Only the
/// owning `WITH-FUEL` special form converts it back into an ordinary
/// catchable [`LispError::Generic`] for code outside the fence.
///
/// The counter stays armed. It then holds the cleanup allowance, granted once
/// per budget, on which `UNWIND-PROTECT` cleanup forms run (F6). A charge that
/// the allowance cannot pay spends all of it.
#[inline]
pub(crate) fn charge_kernel_fuel_n(n: u64) -> Result<(), LispError> {
    KERNEL_FUEL.with(|f| {
        let left = f.get();
        if left < 0 {
            Ok(())
        } else if left as u64 >= n {
            f.set(left - n as i64);
            Ok(())
        } else {
            f.set(exhaust());
            Err(LispError::FuelExhausted)
        }
    })
}

/// The budget cannot pay: what the counter holds from now on.
#[cold]
fn exhaust() -> i64 {
    BUDGET.with(|b| {
        let mut budget = b.get();
        if budget.exhausted {
            return 0;
        }
        budget.exhausted = true;
        budget.allowance = match (budget.reserve, budget.enclosing_left) {
            (Some(reserve), _) => reserve,
            (None, Some(k)) => CLEANUP_ALLOWANCE.min(k / 2),
            (None, None) => CLEANUP_ALLOWANCE,
        };
        b.set(budget);
        budget.allowance as i64
    })
}

// ---------------------------------------------------------------------------
// Backtraces (pay-mostly-on-error). A thread-local stack of NAMED call
// frames: each `run_trampoline` entry is one potential frame slot (its base
// recorded in BT_BASES); a named application in tail position writes the
// callee's name into the current trampoline's slot (`bt_note_tail` — a tail
// call REPLACES the frame, exactly the TCO semantics). On success the
// trampoline truncates back to its base; on error the frames are left in
// place for the catcher (ERRORSET / HANDLER-CASE / the CLI toplevel) to
// snapshot into LAST_BACKTRACE and then truncate. Control-flow unwinds
// (THROW/RETURN/GO) that skip truncation self-heal at the next enclosing
// successful frame, because every exit truncates to its own saved base.
// ---------------------------------------------------------------------------

thread_local! {
    /// Named frames as symbol IDS (resolved to names only at capture).
    static BT_STACK: std::cell::RefCell<Vec<u32>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Packed control word: high 32 bits = mirror of BT_STACK.len(), low 32
    /// bits = the CURRENT trampoline's frame base. One thread-local access
    /// per operation on the hot path; the RefCell is touched only when a
    /// named frame actually exists.
    static BT_CTL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static BT_LAST: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[inline]
fn ctl_len(v: u64) -> usize {
    (v >> 32) as usize
}
#[inline]
fn ctl_base(v: u64) -> usize {
    (v & 0xffff_ffff) as usize
}
#[inline]
fn ctl_pack(len: usize, base: usize) -> u64 {
    ((len as u64) << 32) | (base as u64 & 0xffff_ffff)
}

/// Current frame-stack depth (a catcher records this at entry).
pub(crate) fn bt_depth() -> usize {
    BT_CTL.with(|c| ctl_len(c.get()))
}

/// Drop the frames above `depth` without reporting them.
pub(crate) fn bt_truncate(depth: usize) {
    BT_CTL.with(|c| {
        let v = c.get();
        if ctl_len(v) > depth {
            BT_STACK.with(|s| s.borrow_mut().truncate(depth));
            c.set(ctl_pack(depth, ctl_base(v)));
        }
    });
}

/// Trampoline entry: open a frame slot. Returns the token to pass to
/// [`bt_exit`] (the enclosing trampoline's base).
#[inline]
pub(super) fn bt_enter() -> usize {
    BT_CTL.with(|c| {
        let v = c.get();
        let len = ctl_len(v);
        c.set(ctl_pack(len, len));
        ctl_base(v)
    })
}

/// Trampoline exit with the token from [`bt_enter`]. On success the slot
/// (and anything a control-flow unwind left behind) is discarded; on error
/// the frames stay for the catcher.
#[inline]
pub(super) fn bt_exit(prev_base: usize, ok: bool) {
    let v = BT_CTL.with(|c| c.get());
    let here = ctl_base(v);
    let len = ctl_len(v);
    if ok && len > here {
        bt_exit_truncate(here, prev_base);
    } else {
        BT_CTL.with(|c| c.set(ctl_pack(len, prev_base)));
    }
}

/// [`bt_exit`] on a successful exit that discards named frames (every
/// exit of a trampoline that ran a named call).
#[inline(never)]
fn bt_exit_truncate(here: usize, prev_base: usize) {
    BT_STACK.with(|s| s.borrow_mut().truncate(here));
    BT_CTL.with(|c| c.set(ctl_pack(here, prev_base)));
}

/// A named call in tail position: write the callee's symbol id into the
/// current trampoline's frame slot (replacing a previous tail callee — TCO
/// frames collapse, like Scheme traces).
#[inline]
pub(super) fn bt_note_tail(id: u32) {
    BT_CTL.with(|c| {
        let v = c.get();
        let len = ctl_len(v);
        let base = ctl_base(v);
        BT_STACK.with(|s| {
            let mut s = s.borrow_mut();
            if len > base {
                s[len - 1] = id;
            } else {
                s.push(id);
                c.set(ctl_pack(len + 1, base));
            }
        });
    });
}

/// Snapshot the frames above `base` (innermost first) into LAST_BACKTRACE
/// and truncate the stack back to `base`. Called by catchers; `env`
/// resolves the symbol ids back to names.
pub(crate) fn bt_capture(
    base: usize,
    env: &crate::Shared<crate::environment::Environment>,
) -> Vec<String> {
    bt_capture_runs(base, env)
        .into_iter()
        .flat_map(|(name, n)| std::iter::repeat_n(name, n))
        .take(64)
        .collect()
}

/// [`bt_capture`], with runs of identical adjacent frames collapsed into
/// `(name, count)` (issue #520: runaway recursion is one `F (×9998)` entry,
/// not a wall of `F ← F ← …`). Counts span the whole stack; at most 64 runs
/// are kept. LAST-BACKTRACE still gets the first 64 frames, uncollapsed.
pub(crate) fn bt_capture_runs(
    base: usize,
    env: &crate::Shared<crate::environment::Environment>,
) -> Vec<(String, usize)> {
    let runs = BT_STACK.with(|s| {
        let mut s = s.borrow_mut();
        let mut runs: Vec<(u32, usize)> = Vec::new();
        for &id in s[base.min(s.len())..].iter().rev() {
            if let Some((last, n)) = runs.last_mut()
                && *last == id
            {
                *n += 1;
            } else if runs.len() == 64 {
                break;
            } else {
                runs.push((id, 1));
            }
        }
        s.truncate(base);
        runs
    });
    BT_CTL.with(|c| {
        let v = c.get();
        c.set(ctl_pack(base.min(ctl_len(v)), ctl_base(v)));
    });
    let runs: Vec<(String, usize)> = runs
        .into_iter()
        .filter_map(|(id, n)| {
            env.symbol_by_id(id)
                .map(|sym| (sym.borrow().name.clone(), n))
        })
        .collect();
    let names: Vec<String> = runs
        .iter()
        .flat_map(|(name, n)| std::iter::repeat_n(name.clone(), *n))
        .take(64)
        .collect();
    BT_LAST.with(|l| *l.borrow_mut() = names);
    runs
}

/// The most recently captured backtrace (innermost frame first).
pub(crate) fn bt_last() -> Vec<String> {
    BT_LAST.with(|l| l.borrow().clone())
}

/// Set the maximum recursion depth — pending non-tail Lisp calls — for the
/// current thread. This is also the ceiling Lisp code may raise the limit
/// back up to with `(set-eval-depth-limit! n)`.
///
/// On native targets this one limit bounds the tree-walker and compiled
/// (typed) code alike (#820 part 3): a compiled call entered from the
/// interpreter continues the caller's count against the same limit.
/// `set_typed_call_depth_limit` is an alias of this setter there. On `wasm32`
/// the two tiers keep separate limits (500 interpreted / 200 compiled by
/// default) and this setter moves only the interpreted one.
pub fn set_eval_depth_limit(limit: usize) {
    EVAL_DEPTH_LIMIT.with(|l| l.set(limit));
    EVAL_DEPTH_CEILING.with(|c| c.set(limit));
}

/// The Lisp-level setter behind `(set-eval-depth-limit! n)`: set the current
/// thread's limit to `limit`, which must be in `1..=` the host ceiling.
/// Returns the previous limit.
pub(crate) fn set_eval_depth_limit_from_lisp(limit: i64) -> Result<usize, LispError> {
    let ceiling = EVAL_DEPTH_CEILING.with(|c| c.get());
    let Some(limit) = usize::try_from(limit)
        .ok()
        .filter(|&l| l >= 1 && l <= ceiling)
    else {
        return Err(LispError::Generic(format!(
            "SET-EVAL-DEPTH-LIMIT!: limit must be between 1 and {ceiling} (the host's \
             ceiling; raise it with `lamedh --max-depth N`), got {limit}"
        )));
    };
    Ok(EVAL_DEPTH_LIMIT.with(|l| l.replace(limit)))
}

/// Get the current thread's maximum recursion depth, in pending non-tail
/// Lisp calls. On native targets this is the one limit compiled code shares;
/// on `wasm32` it is the interpreted tier's own limit.
pub fn eval_depth_limit() -> usize {
    EVAL_DEPTH_LIMIT.with(|l| l.get())
}

/// The error for a stack that is nearly used up, for code that recurses over
/// data without an `eval` frame (#820).
#[inline(always)]
pub(super) fn check_stack() -> Result<(), LispError> {
    if crate::stack::exhausted() {
        return Err(stack_error());
    }
    Ok(())
}

#[cold]
pub(super) fn stack_error() -> LispError {
    LispError::native(
        crate::ConditionClass::ResourceExhausted,
        crate::stack::EXHAUSTED_MESSAGE.to_string(),
    )
}

/// The current number of pending non-tail Lisp calls — the one counter the
/// eval-depth limit and the compiled code's `Ctx::depth` share (#820).
pub(crate) fn pending_calls() -> usize {
    EVAL_DEPTH.with(|d| d.get())
}

/// Take the unit of the current trampoline run: the first function body the run
/// enters. Later tail calls in the same run find the flag set and take
/// nothing; a run that evaluates only arguments or forms never calls this.
#[inline]
pub(super) fn enter_body() -> Result<(), LispError> {
    if RUN_HOLDS_UNIT.with(|c| c.get()) {
        return Ok(());
    }
    EVAL_DEPTH.with(|depth| {
        let next = depth.get() + 1;
        let limit = EVAL_DEPTH_LIMIT.with(|l| l.get());
        if next > limit {
            Err(depth_limit_error(limit))
        } else {
            depth.set(next);
            Ok(())
        }
    })?;
    RUN_HOLDS_UNIT.with(|c| c.set(true));
    Ok(())
}

/// A scope of one trampoline run. `caller_holds` says whether the unit a body
/// of this run enters was already taken by the caller (e.g. `apply` of a
/// lambda takes one for the body it runs and starts the run with
/// `caller_holds = true`). On exit, a run that took its own unit gives it
/// back; a run whose caller held it does not.
struct RunScope {
    prev: bool,
    caller_holds: bool,
}

impl RunScope {
    fn new(caller_holds: bool) -> RunScope {
        let prev = RUN_HOLDS_UNIT.with(|c| c.replace(caller_holds));
        RunScope { prev, caller_holds }
    }
}

impl Drop for RunScope {
    fn drop(&mut self) {
        let held = RUN_HOLDS_UNIT.with(|c| c.replace(self.prev));
        if held && !self.caller_holds {
            EVAL_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        }
    }
}

/// Run `f` as one trampoline run holding at most one depth unit.
pub(super) fn run_scope<T>(caller_holds: bool, f: impl FnOnce() -> T) -> T {
    let scope = RunScope::new(caller_holds);
    let out = f();
    drop(scope);
    out
}

/// RAII guard that takes one depth unit for a call whose body runs in a new
/// trampoline while its caller waits (e.g. `apply` of a lambda, a macro
/// expander invoked by the evaluator): the unit is a pending non-tail call
/// until the guard drops.
pub(super) struct CallUnit;

impl CallUnit {
    pub(super) fn take() -> Result<CallUnit, LispError> {
        EVAL_DEPTH.with(|depth| {
            let next = depth.get() + 1;
            let limit = EVAL_DEPTH_LIMIT.with(|l| l.get());
            if next > limit {
                Err(depth_limit_error(limit))
            } else {
                depth.set(next);
                Ok(CallUnit)
            }
        })
    }
}

impl Drop for CallUnit {
    fn drop(&mut self) {
        EVAL_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// The recursion-limit error message, shared by the tree-walker and the
/// compiled tiers (#820 part 3: one counter, one limit, one message).
pub(crate) fn depth_limit_message(limit: usize) -> String {
    format!(
        "recursion limit exceeded ({limit} pending calls); \
         rewrite iteratively or raise it with `lamedh --max-depth N`"
    )
}

#[cold]
#[inline(never)]
fn depth_limit_error(limit: usize) -> LispError {
    LispError::native(
        crate::ConditionClass::ResourceExhausted,
        depth_limit_message(limit),
    )
}

// Helper function to convert a Lisp list (Cons chain) to a Rust Vec.
pub(super) fn list_to_vec(list: &LispVal) -> Result<Vec<LispVal>, LispError> {
    list_to_vec_ctx(list, "")
}

pub(super) fn list_to_vec_ctx(list: &LispVal, context: &str) -> Result<Vec<LispVal>, LispError> {
    let mut vec = Vec::new();
    let mut current = list;
    while let LispVal::Cons(cell) = current {
        let car = &cell.car;
        let cdr = &cell.cdr;
        vec.push(car.clone());
        current = cdr;
    }
    if *current != LispVal::Nil {
        let ctx = if context.is_empty() {
            format!("; form: {}", err_val(list))
        } else {
            format!(" (in {context}); form: {}", err_val(list))
        };
        return Err(LispError::Generic(format!(
            "not a proper list: dotted pair ending in {}{ctx}",
            err_val(current)
        )));
    }
    Ok(vec)
}

// Helper function to convert a Rust Vec to a Lisp list.
pub(super) fn vec_to_list(vec: Vec<LispVal>) -> LispVal {
    vec.into_iter()
        .rev()
        .fold(LispVal::Nil, |cdr, car| LispVal::cons(car, cdr))
}

/// The list bound to a `&rest` parameter: 1 unit per element (docs/fuel.md).
pub(super) fn rest_list(args: Vec<LispVal>) -> Result<LispVal, LispError> {
    charge_kernel_fuel_n(args.len() as u64)?;
    Ok(vec_to_list(args))
}

pub(super) fn proper_list_len(list: &LispVal) -> Result<usize, LispError> {
    let mut len = 0;
    let mut current = list;
    loop {
        match current {
            LispVal::Nil => return Ok(len),
            LispVal::Cons(cell) => {
                let cdr = &cell.cdr;
                len += 1;
                current = cdr;
            }
            other => {
                return Err(crate::type_error(format!(
                    "length: argument must be a proper list, got tail {}",
                    err_val(other)
                )));
            }
        }
    }
}

/// Evaluate a call's operands directly off the cons chain.
///
/// This is the hot path for ordinary function/lambda/builtin application. It
/// replaces the older `list_to_vec(rest)` + `.iter().map(eval).collect()` pair,
/// which allocated **two** vectors per call (one of cloned argument *expressions*,
/// one of evaluated results) and cloned every argument expression. Walking the
/// cons cells and evaluating each `car` in place does the same work with a
/// single allocation and no expression clones while still rejecting malformed
/// dotted argument lists.
pub(super) fn eval_operands(
    rest: &LispVal,
    env: &Shared<Environment>,
) -> Result<SmallVec<[LispVal; 4]>, LispError> {
    let mut out = SmallVec::new();
    let mut cur = rest;
    while let LispVal::Cons(cell) = cur {
        let car = &cell.car;
        let cdr = &cell.cdr;
        out.push(interp(car, env)?);
        cur = cdr;
    }
    if *cur != LispVal::Nil {
        return Err(crate::type_error(format!(
            "function call arguments must be a proper list, got tail {}",
            err_val(cur)
        )));
    }
    Ok(out)
}

/// Render a value for inclusion in an error message, truncated so a huge
/// list or string cannot flood the output (issue #247).
pub(super) fn err_val(v: &LispVal) -> String {
    let s = crate::printer::print_limited(v, 60);
    if s.chars().count() > 60 {
        let head: String = s.chars().take(57).collect();
        format!("{head}...")
    } else {
        s
    }
}

/// Reject binding/assignment targets that must stay constant.
///
/// `T` is the canonical truth constant and keywords are self-evaluating;
/// rebinding either silently corrupts truth tests far from the mistake
/// (issue #237). `NIL` needs no check here — it reads as the `Nil` value,
/// not a symbol, so it can never reach a binder as a name.
pub(super) fn check_bindable(name: &str, context: &str) -> Result<(), LispError> {
    if name == "T" {
        Err(LispError::Generic(format!(
            "{context}: cannot rebind the constant T"
        )))
    } else if name.starts_with(':') {
        Err(LispError::Generic(format!(
            "{context}: cannot bind the keyword {name}"
        )))
    } else {
        Ok(())
    }
}

/// [`check_bindable`] for a form that writes a global binding: also reject the
/// name a guard fence locks while one is active (#783). The write itself is
/// refused in `environment.rs`; this turns the refusal into an error.
pub(super) fn check_definable(name: &str, context: &str) -> Result<(), LispError> {
    check_bindable(name, context)?;
    if crate::environment::fence_refuses(name) {
        return Err(locked_error(context));
    }
    Ok(())
}

/// The error for a refused write to the name a fence locks.
pub(super) fn locked_error(context: &str) -> LispError {
    LispError::Generic(format!(
        "{context}: cannot rebind {} inside a with-fuel or with-capabilities fence",
        crate::environment::LOCKED_CHECK
    ))
}

/// Reject unsupported lambda-list keywords (`&OPTIONAL`, `&KEY`, ...) so they
/// fail loudly at definition time instead of silently becoming parameters
/// literally named `&OPTIONAL` (issue #242). Callers handle `&REST` before
/// this check, so any `&`-name reaching here is unsupported.
pub(super) fn check_param_name(name: &str, kind: &str) -> Result<(), LispError> {
    if name.starts_with('&') {
        return Err(LispError::Generic(format!(
            "{name} is not supported in {kind} parameter lists (only &REST is)"
        )));
    }
    check_bindable(name, kind)
}

/// Reject duplicate parameter names at definition time (issue #803).
/// `(lambda (x x) x)` was accepted, and the slot path and the tree-walker
/// bound the two `x` slots in different orders, so the same call returned
/// different values on different paths. KERNEL.md already makes malformed
/// parameter lists definition-time errors.
pub(super) fn check_duplicate_params<'a>(
    params: impl IntoIterator<Item = (u32, &'a str)>,
    kind: &str,
) -> Result<(), LispError> {
    // Compare canonical binder ids, not printed names: a gensym and an
    // interned symbol can share a name while binding separately (#285).
    // Hash set, not a scan of every preceding id: a long parameter list
    // must not add quadratic work to a single (fuel-charged) step.
    let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for (id, name) in params {
        if !seen.insert(id) {
            return Err(LispError::Generic(format!(
                "duplicate parameter {name} in {kind} parameter list"
            )));
        }
    }
    Ok(())
}

/// Wrap a body of one or more forms into a single evaluable expression.
///
/// A lone form is returned as-is; several forms are wrapped in `(PROGN ...)`
/// so the existing `PROGN` trampoline sequences them and keeps TCO on the last
/// form. Used by the binding special forms (`LET`/`LET*`) to accept multi-form
/// bodies. `forms` is expected to be non-empty; an empty slice yields `(PROGN)`,
/// which evaluates to `NIL`.
pub(super) fn wrap_body_forms(forms: &[LispVal], env: &Shared<Environment>) -> LispVal {
    if forms.len() == 1 {
        forms[0].clone()
    } else {
        let mut list = Vec::with_capacity(forms.len() + 1);
        list.push(LispVal::Symbol(env.intern_symbol("PROGN")));
        list.extend_from_slice(forms);
        vec_to_list(list)
    }
}
