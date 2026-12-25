use super::*;
use smallvec::SmallVec;
/// Default maximum recursion depth (number of nested `eval` frames) before a
/// recoverable error is returned instead of overflowing the native stack.
///
/// The tree-walking interpreter uses large stack frames, so this is calibrated
/// to fit comfortably within the large stack provided by [`crate::with_large_stack`]
/// (~512 MiB). Hosts that run the interpreter on a smaller stack should lower it
/// via [`set_eval_depth_limit`]. See issues #61 (this guard) and #62 (TCO).
///
/// On `wasm32` the host owns the stack and a `with_large_stack` thread cannot
/// exist, so the default there is 500. Two stacks are in play (#619): the
/// shadow stack in linear memory, which [`crate::stack`] guards directly, and
/// the engine's own stack, which holds the WebAssembly frames and cannot be
/// read from inside the module. The second is the tighter one in a Chromium
/// Worker, where an `eval` recursion trapped at about 1,170 frames; 500 leaves
/// more than 2x headroom there. Measurements: `docs/wasm.md`. Raise it with
/// [`set_eval_depth_limit`] only on a host you have measured. Typed code has
/// its own cap, [`crate::set_typed_call_depth_limit`].
#[cfg(not(target_arch = "wasm32"))]
pub const DEFAULT_EVAL_DEPTH_LIMIT: usize = 10_000;
/// See the non-wasm32 constant of the same name.
#[cfg(target_arch = "wasm32")]
pub const DEFAULT_EVAL_DEPTH_LIMIT: usize = 500;

thread_local! {
    static EVAL_DEPTH: Cell<usize> = const { Cell::new(0) };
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

/// Small, fixed, non-renewable grace allowance (issue #457) granted the
/// instant the kernel fuel counter first hits zero, so `UNWIND-PROTECT`
/// cleanup forms and the owning `WITH-FUEL` frame's own bookkeeping can
/// still take metered steps after exhaustion, without disarming the counter
/// (`-1`, unlimited) the way the pre-#457 implementation did. It is charged
/// against the enclosing fence's budget like any other step — see
/// `charge_kernel_fuel` and `SpecialForm::WithFuel`.
const KERNEL_FUEL_GRACE_ALLOWANCE: i64 = 256;

thread_local! {
    /// `None` outside any post-exhaustion grace window. `Some(n)` once the
    /// main counter has hit zero: `n` counts down from
    /// [`KERNEL_FUEL_GRACE_ALLOWANCE`] and, once it reaches zero, is never
    /// regranted for this exhaustion (`charge_kernel_fuel` keeps re-signalling
    /// `FuelExhausted` with no further steps). Reset to `None` by
    /// [`set_kernel_fuel`] every time the counter is (re)armed — i.e. on
    /// every `WITH-FUEL` entry and exit — so each dynamic extent of the
    /// counter gets its own independent grace budget.
    static FUEL_GRACE: Cell<Option<i64>> = const { Cell::new(None) };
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

thread_local! {
    /// Nesting depth of active WITH-FUEL fences: KERNEL-FUEL-SET! is
    /// narrow-only while inside one (widening from Lisp would be a fence
    /// escape) but unrestricted at the host/top level.
    static FUEL_FENCE_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Enter/leave a WITH-FUEL fence extent (special-form RAII only).
pub(crate) fn fuel_fence_enter() {
    FUEL_FENCE_DEPTH.with(|d| d.set(d.get() + 1));
}
pub(crate) fn fuel_fence_leave() {
    FUEL_FENCE_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
}
/// Are we inside an active WITH-FUEL fence?
pub(crate) fn fuel_fenced() -> bool {
    FUEL_FENCE_DEPTH.with(|d| d.get() > 0)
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
/// The grace state is restored too, so the call grants no new grace. `f` must
/// evaluate no code of the caller's.
#[cfg(feature = "concurrency")]
pub(crate) fn with_limits_suspended<T>(f: impl FnOnce() -> T) -> T {
    let fuel = KERNEL_FUEL.with(|c| c.replace(-1));
    let grace = FUEL_GRACE.with(|c| c.take());
    let depth = EVAL_DEPTH.with(|c| c.replace(0));
    let limit = EVAL_DEPTH_LIMIT.with(|c| c.replace(DEFAULT_EVAL_DEPTH_LIMIT));
    let out = f();
    EVAL_DEPTH_LIMIT.with(|c| c.set(limit));
    EVAL_DEPTH.with(|c| c.set(depth));
    FUEL_GRACE.with(|c| c.set(grace));
    KERNEL_FUEL.with(|c| c.set(fuel));
    out
}

/// Arm (Some) or disarm (None) the current thread's kernel fuel budget,
/// returning the previous state so callers can restore it on scope exit.
pub fn set_kernel_fuel(fuel: Option<u64>) -> Option<u64> {
    // Every (re)arm starts a fresh dynamic extent for the counter, so any
    // leftover post-exhaustion grace state from a previous extent must not
    // leak into this one (issue #457).
    FUEL_GRACE.with(|g| g.set(None));
    KERNEL_FUEL.with(|f| {
        let prev = f.get();
        f.set(match fuel {
            Some(n) => n.min(i64::MAX as u64) as i64,
            None => -1,
        });
        if prev < 0 { None } else { Some(prev as u64) }
    })
}

/// Is a kernel fuel budget armed on this thread (`with-fuel`, `step-count`,
/// a host budget)? One thread-local load.
#[inline]
pub(crate) fn kernel_fuel_armed() -> bool {
    KERNEL_FUEL.with(|f| f.get() >= 0)
}

/// The current thread's remaining kernel fuel, or `None` when unarmed.
pub fn kernel_fuel_remaining() -> Option<u64> {
    KERNEL_FUEL.with(|f| {
        let v = f.get();
        if v < 0 { None } else { Some(v as u64) }
    })
}

/// Charge one kernel fuel step; error when the armed budget is spent.
///
/// Exhaustion signals [`LispError::FuelExhausted`] — a control-flow signal,
/// not an ordinary error, riding the same propagation path as `Return`/
/// `Go`/`Throw`/`ReturnFrom` (issue #457). Ordinary guest `HANDLER-CASE`
/// does not intercept it, so code positioned *inside* the very fence that
/// exhausted cannot catch its own exhaustion and loop past it. Only the
/// owning `WITH-FUEL` special form converts it back into an ordinary
/// catchable [`LispError::Generic`] for code outside the fence.
///
/// Unlike the pre-#457 implementation, exhaustion does **not** disarm the
/// counter (`-1`, unlimited): the counter stays at `0` ("armed, exhausted"),
/// and a small, fixed, [`KERNEL_FUEL_GRACE_ALLOWANCE`]-sized, non-renewable
/// grace allowance is granted instead, so Rust-level `UNWIND-PROTECT`
/// cleanup forms and `HANDLER-CASE`/`BLOCK`/`CATCH` unwinding on the way
/// back up to the owning fence can still take metered steps. Once the grace
/// allowance is itself spent, every further step re-signals
/// `FuelExhausted` with no further grant — grace is charged against the
/// enclosing fence's budget, never free, and it is not regranted until the
/// counter is next (re)armed by [`set_kernel_fuel`].
#[inline]
pub(crate) fn charge_kernel_fuel() -> Result<(), LispError> {
    KERNEL_FUEL.with(|f| {
        let v = f.get();
        if v < 0 {
            Ok(())
        } else if v > 0 {
            f.set(v - 1);
            Ok(())
        } else {
            FUEL_GRACE.with(|g| match g.get() {
                None => {
                    g.set(Some(KERNEL_FUEL_GRACE_ALLOWANCE));
                    Err(LispError::FuelExhausted)
                }
                Some(remaining) if remaining > 0 => {
                    g.set(Some(remaining - 1));
                    Ok(())
                }
                Some(_) => Err(LispError::FuelExhausted),
            })
        }
    })
}

/// Charge `n` kernel fuel steps one at a time, with exactly the
/// exhaustion and grace semantics of `n` calls to [`charge_kernel_fuel`]
/// (used to replay a cached macro expansion's cost, #427).
pub(crate) fn charge_kernel_fuel_n(n: u64) -> Result<(), LispError> {
    for _ in 0..n {
        charge_kernel_fuel()?;
    }
    Ok(())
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

/// Set the maximum `eval` recursion depth for the current thread. This is
/// also the ceiling Lisp code may raise the limit back up to with
/// `(set-eval-depth-limit! n)`.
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

/// Get the current thread's maximum `eval` recursion depth.
pub fn eval_depth_limit() -> usize {
    EVAL_DEPTH_LIMIT.with(|l| l.get())
}

/// RAII guard that bumps the recursion depth on entry to `eval` and restores it
/// on every exit path (including `?` early returns and caught errors).
pub(super) struct DepthGuard;

impl DepthGuard {
    pub(super) fn enter() -> Result<DepthGuard, LispError> {
        if crate::stack::exhausted() {
            return Err(LispError::Generic(
                crate::stack::EXHAUSTED_MESSAGE.to_string(),
            ));
        }
        EVAL_DEPTH.with(|depth| {
            let next = depth.get() + 1;
            let limit = EVAL_DEPTH_LIMIT.with(|l| l.get());
            if next > limit {
                Err(depth_limit_error(limit))
            } else {
                depth.set(next);
                Ok(DepthGuard)
            }
        })
    }
}

impl DepthGuard {
    /// The check [`DepthGuard::enter`] makes, without taking a frame: for an
    /// evaluation that runs no Lisp code (a leaf read), entering and
    /// immediately leaving the guard is exactly this check.
    #[inline]
    pub(super) fn check() -> Result<(), LispError> {
        if crate::stack::exhausted() {
            return Err(LispError::Generic(
                crate::stack::EXHAUSTED_MESSAGE.to_string(),
            ));
        }
        let next = EVAL_DEPTH.with(|depth| depth.get()) + 1;
        let limit = EVAL_DEPTH_LIMIT.with(|l| l.get());
        if next > limit {
            return Err(depth_limit_error(limit));
        }
        Ok(())
    }
}

#[cold]
#[inline(never)]
fn depth_limit_error(limit: usize) -> LispError {
    LispError::Generic(format!(
        "recursion limit exceeded ({limit} eval frames); \
         rewrite iteratively or raise it with `lamedh --max-depth N`"
    ))
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        EVAL_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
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
                return Err(LispError::Generic(format!(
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
        out.push(eval(car, env)?);
        cur = cdr;
    }
    if *cur != LispVal::Nil {
        return Err(LispError::Generic(format!(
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
    if name == crate::environment::LOCKED_CHECK && inside_fence() {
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
