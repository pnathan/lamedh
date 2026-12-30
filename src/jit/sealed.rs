//! Sealed kernels and sealed bulk ops (issue #437, epic #427).
//!
//! Design ruling: **rayon never meets the interpreter.** A *sealed kernel* is
//! a typed function whose whole reachable call graph is native code that
//! needs nothing but a per-call [`Ctx`] for flags, arena and error reporting:
//!
//! - it and every function it can reach has a native (Cranelift) edition;
//! - no native body in that graph keeps a call that could route through the
//!   host trampoline (`jit_trampoline` → `Ctx::call`, which needs the
//!   registry's `Rc<TypedFn>` table) — so no stale-arity call site;
//! - no boxed (`LispVal`) operation (issue #476), whose root table holds
//!   reference-counted interpreter values.
//!
//! Self tail calls are loops inside one edition and ordinary non-tail calls
//! are direct `call_indirect`s through the callee's entry cell, so both are
//! allowed. A cross-function tail call parks its target on `Ctx`, where the
//! registry's dispatch loop would resolve it; a sealed worker resolves it
//! instead through its [`HopTable`] of pinned editions ([`resolve_tail`]),
//! the same loop `TypedFn::invoke` runs, minus the table it cannot touch. The classification is computed from [`NativeFacts`], recorded at
//! the moment each native edition is compiled from the exact (inlined) core
//! it was generated from, so it describes the machine code, not a later
//! re-derivation of it.
//!
//! A sealed kernel's code is therefore safe to run on any thread with its own
//! [`Ctx::worker`]: that is what `par-map!`/`par-fill!` do, splitting a typed
//! array's words into disjoint chunks across a rayon pool (with the
//! `parallel` feature) and calling the same native entry on each element.
//! Lisp semantics stay single-threaded — the calling thread is blocked in the
//! builtin for the whole region and holds the registry borrow, so nothing can
//! redefine a function mid-region (the epoch guard is structural), and every
//! reachable edition is additionally pinned by `Arc` in the
//! [`SealedKernel`].
//!
//! Should anything in a region record a condition (overflow, division by
//! zero, an index/range error, the recursion cap — or, defensively, a call
//! that reaches the trampoline anyway), the bulk op reports a
//! [`BulkFault`] and the caller discards the parallel result and replays the
//! whole op element by element on the calling thread through the ordinary
//! membrane, which raises exactly the condition a sequential map would.

use super::native::NativeEdition;
use super::registry::{Jit, TypedFn};
use super::runtime::Ctx;
use super::types::{Core, Ty, ty_name};
use crate::fxhash::FxHashSet as HashSet;
use core::ffi::c_void;
use std::mem::MaybeUninit;
use std::rc::Rc;
use std::sync::Arc;

/// What a native edition's compiled body does that matters for sealing,
/// recorded when that edition is built (see `TypedFn::compile_now`).
#[derive(Clone, Debug, Default)]
pub(crate) struct NativeFacts {
    /// Distinct non-tail callee ids with the call-site argument counts
    /// (direct native-to-native calls when the callee is native).
    pub(crate) calls: Vec<(usize, usize)>,
    /// Distinct cross-function tail-call targets with argument counts
    /// (parked on `Ctx`, resolved by a dispatch loop).
    pub(crate) cross_tail: Vec<(usize, usize)>,
    /// Callee ids whose call site disagreed with the callee's arity at
    /// compile time (always routed through the trampoline).
    pub(crate) arity_mismatch: Vec<usize>,
    /// The body uses a boxed (`LispVal`) operation.
    pub(crate) boxed: bool,
    /// Typed host intrinsics (#430) the body calls that were not registered
    /// as thread-safe (`register_typed_host_fn_send`): a worker thread must
    /// not call them.
    pub(crate) unsend_host: Vec<String>,
}

impl NativeFacts {
    /// Facts about `core` (the inlined body a native edition is compiled
    /// from) for function `self_id`, against the arities native codegen
    /// bakes in. Tail position propagates exactly as `native::Emitter::emit`
    /// propagates it: through `if` arms, `let` bodies, the last form of a
    /// sequence, and the right operand of `and`/`or`.
    pub(crate) fn of(core: &Core, self_id: usize, param_counts: &[usize]) -> NativeFacts {
        let mut f = NativeFacts::default();
        let mut seen_calls = HashSet::default();
        walk(core, true, self_id, param_counts, &mut f, &mut seen_calls);
        f.cross_tail.sort_unstable();
        f.cross_tail.dedup();
        f.arity_mismatch.sort_unstable();
        f.arity_mismatch.dedup();
        f.calls.sort_unstable();
        f
    }
}

fn walk(
    core: &Core,
    tail: bool,
    self_id: usize,
    pc: &[usize],
    f: &mut NativeFacts,
    seen: &mut HashSet<(usize, usize)>,
) {
    let v = |c: &Core, t: bool, f: &mut NativeFacts, seen: &mut HashSet<(usize, usize)>| {
        walk(c, t, self_id, pc, f, seen)
    };
    match core {
        Core::LitI(_) | Core::LitF(_) | Core::Var(_) => {}
        Core::Call(id, args) => {
            for a in args {
                v(a, false, f, seen);
            }
            if tail && *id == self_id {
                // Self tail call: a jump back to the loop header.
            } else if pc.get(*id).is_some_and(|&n| n != args.len()) {
                f.arity_mismatch.push(*id);
            } else if tail {
                f.cross_tail.push((*id, args.len()));
            } else if seen.insert((*id, args.len())) {
                f.calls.push((*id, args.len()));
            }
        }
        Core::And(a, b) | Core::Or(a, b) => {
            v(a, false, f, seen);
            v(b, tail, f, seen);
        }
        Core::If(c, t, e) => {
            v(c, false, f, seen);
            v(t, tail, f, seen);
            v(e, tail, f, seen);
        }
        Core::Let(_, init, body) => {
            v(init, false, f, seen);
            v(body, tail, f, seen);
        }
        Core::Seq(items) => {
            if let Some((last, init)) = items.split_last() {
                for c in init {
                    v(c, false, f, seen);
                }
                v(last, tail, f, seen);
            }
        }
        Core::BoxedOp(_, args) => {
            f.boxed = true;
            for a in args {
                v(a, false, f, seen);
            }
        }
        Core::HostCall(h, args) => {
            if !h.is_send() && !f.unsend_host.iter().any(|n| n == h.name()) {
                f.unsend_host.push(h.name().to_string());
            }
            for a in args {
                v(a, false, f, seen);
            }
        }
        Core::Not(a)
        | Core::ToChar(a)
        | Core::FUnary(_, a)
        | Core::Conv(_, a)
        | Core::IntToFloat(a)
        | Core::Narrow(_, a)
        | Core::IntConv(_, a)
        | Core::ArrayNew(a)
        | Core::ArrayLen(a)
        | Core::FieldGet(a, _)
        | Core::ArraySum(_, a)
        | Core::Assign(_, a)
        | Core::ArrayNewStride(a, _) => v(a, false, f, seen),
        Core::Bin(_, _, a, b)
        | Core::FBinary(_, a, b)
        | Core::Cmp(_, _, a, b)
        | Core::ArrayGet(a, b)
        | Core::ArrayGetF32(a, b)
        | Core::FieldSet(a, _, b)
        | Core::ArrayDot(_, a, b)
        | Core::While(a, b)
        | Core::InlineFieldGet(a, b, _, _) => {
            v(a, false, f, seen);
            v(b, false, f, seen);
        }
        Core::ArraySet(a, b, c)
        | Core::ArraySetF32(a, b, c)
        | Core::ArrayMap2(_, _, a, b, c)
        | Core::InlineFieldSet(a, b, _, _, c) => {
            v(a, false, f, seen);
            v(b, false, f, seen);
            v(c, false, f, seen);
        }
        Core::For {
            start,
            end,
            step,
            body,
            ..
        } => {
            v(start, false, f, seen);
            v(end, false, f, seen);
            v(step, false, f, seen);
            v(body, false, f, seen);
        }
        Core::StructNew(items) | Core::ArrayOp(_, _, items) => {
            for c in items {
                v(c, false, f, seen);
            }
        }
        Core::ArraySetStride(a, i, _, fields) => {
            v(a, false, f, seen);
            v(i, false, f, seen);
            for c in fields {
                v(c, false, f, seen);
            }
        }
    }
}

/// A sealed kernel, pinned for a bulk region: its own native edition plus
/// every native edition its code can reach (so the machine code stays mapped
/// however long the region runs), and its signature.
pub struct SealedKernel {
    name: String,
    entry: Arc<NativeEdition>,
    /// Every reachable edition, pinned and indexed by function id.
    hops: HopTable,
    params: Vec<Ty>,
    ret: Ty,
}

impl std::fmt::Debug for SealedKernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealedKernel")
            .field("name", &self.name)
            .field("params", &self.params)
            .field("ret", &self.ret)
            .finish()
    }
}

/// One pinned edition of a sealed kernel's graph.
#[derive(Clone)]
struct Hop {
    edition: Arc<NativeEdition>,
    /// The function's signature is all-scalar (`TypedFn::reclaim_sig`).
    reclaim: bool,
}

/// The pinned editions of a sealed kernel's reachable graph, indexed by
/// function id: what a sealed worker's [`Ctx`] resolves parked
/// cross-function tail calls against, in place of the registry's table.
pub(crate) struct HopTable {
    hops: Vec<Option<Hop>>,
    /// Some function in the graph makes a cross-function tail call, so a
    /// kernel call may return with one parked on the context.
    parks: bool,
}

/// Resolve a cross-function tail call parked on a table-less `ctx` — the
/// worker's version of `TypedFn::invoke`'s dispatch loop: call the pinned
/// target, and keep going while each hop parks another, reclaiming the arena
/// between hops whose both ends are all-scalar exactly as `invoke` does.
/// Without a hop table (a raw-entry leaf context), or for a target outside
/// it, the call is re-parked so the caller observes a fault. `raw` is the
/// placeholder word the parking function returned.
pub(super) fn resolve_tail(ctx: &Ctx, id: usize, args: Vec<u64>, raw: u64) -> u64 {
    let Some(table) = ctx.sealed else {
        ctx.set_pending_tail(id, &args);
        return raw;
    };
    let ctx_ptr = ctx as *const Ctx as *const c_void;
    let (mut id, mut args) = (id, args);
    // The hop that parked this call is not known here, so the first hop
    // keeps the arena; later hops follow `invoke`'s qualifying rule.
    let mut mark = ctx.arena_mark();
    let mut cur_ok = false;
    loop {
        let Some(Some(hop)) = table.hops.get(id) else {
            ctx.set_pending_error(super::runtime::UNSEALED_CALL.to_string());
            return raw;
        };
        if cur_ok && hop.reclaim {
            ctx.arena_reclaim(mark);
        } else {
            mark = ctx.arena_mark();
        }
        // SAFETY: as for `run_range`; `seal` checked this target's arity
        // against the call site, so the prologue reads exactly `args`.
        let result = unsafe { hop.edition.call(&args, ctx_ptr) };
        cur_ok = hop.reclaim;
        match ctx.take_pending_tail() {
            None => return result,
            Some((next, next_args)) => {
                id = next;
                args = next_args;
            }
        }
    }
}

/// A sealed bulk op recorded a condition (or reached code it should not
/// have); the caller must discard the partial result and replay the op on
/// the calling thread through the membrane to get sequential semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BulkFault;

impl Jit {
    /// Why `name` is not a sealed kernel: an empty list exactly when it is.
    /// Each entry is a human-readable reason naming the function (in the
    /// reachable call graph) it concerns.
    pub fn sealed_blockers(&self, name: &str) -> Vec<String> {
        match self.seal(name) {
            Ok(_) => Vec::new(),
            Err(why) => why,
        }
    }

    /// Seal `name` for a bulk region: check the whole reachable call graph
    /// (see the module docs for the rules) and pin every native edition in
    /// it. `Err` lists every reason it is not sealed.
    pub fn seal(&self, name: &str) -> Result<SealedKernel, Vec<String>> {
        self.finish_deferred();
        let Some(root) = self.id(name) else {
            return Err(vec![format!(
                "`{}` is not a typed function",
                name.to_uppercase()
            )]);
        };
        let funcs = &self.funcs;
        let mut why = Vec::new();
        let mut pins = Vec::new();
        let mut parks = false;
        let mut seen = HashSet::default();
        let mut work = vec![root];
        while let Some(id) = work.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(f) = funcs.get(id) else {
                why.push(format!("call to unknown function #{id}"));
                continue;
            };
            if let Some((ed, callees)) = seal_one(f, funcs, &mut why) {
                parks |= f
                    .native_facts
                    .borrow()
                    .as_ref()
                    .is_some_and(|x| !x.cross_tail.is_empty());
                pins.push((id, ed, f.reclaim_sig()));
                work.extend(callees);
            }
        }
        if !why.is_empty() {
            return Err(why);
        }
        let f = &funcs[root];
        let entry = pins[0].1.clone();
        let mut hops = HopTable {
            hops: vec![None; funcs.len()],
            parks,
        };
        for (id, ed, reclaim) in pins {
            hops.hops[id] = Some(Hop {
                edition: ed,
                reclaim,
            });
        }
        Ok(SealedKernel {
            name: f.name.clone(),
            entry,
            hops,
            params: f.params.borrow().iter().map(|(_, t)| t.clone()).collect(),
            ret: f.ret.borrow().clone(),
        })
    }
}

/// Check one function of the graph; on success its pinned edition and the
/// callees to visit next.
fn seal_one(
    f: &Rc<TypedFn>,
    funcs: &[Rc<TypedFn>],
    why: &mut Vec<String>,
) -> Option<(Arc<NativeEdition>, Vec<usize>)> {
    if !f.is_defined() {
        why.push(format!("`{}` is declared but not defined", f.name));
        return None;
    }
    let (Some(ed), Some(facts)) = (f.native.borrow().clone(), f.native_facts.borrow().clone())
    else {
        why.push(format!(
            "`{}` has no native edition (it runs on the closure tier)",
            f.name
        ));
        return None;
    };
    let name_of = |id: usize| {
        funcs
            .get(id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format!("#{id}"))
    };
    let ok_before = why.len();
    if facts.boxed {
        why.push(format!(
            "`{}` uses boxed (interpreter) values, which only the calling thread may touch",
            f.name
        ));
    }
    for host in &facts.unsend_host {
        why.push(format!(
            "`{}` calls host function `{host}`, which is not registered as thread-safe",
            f.name
        ));
    }
    for &id in &facts.arity_mismatch {
        why.push(format!(
            "`{}` calls `{}` with a stale arity, which routes through the interpreter",
            f.name,
            name_of(id)
        ));
    }
    let mut next = Vec::new();
    for &(id, argc) in facts.calls.iter().chain(&facts.cross_tail) {
        match funcs.get(id) {
            Some(c) if c.params.borrow().len() != argc => why.push(format!(
                "`{}` calls `{}` with {argc} argument(s) but it now takes {}",
                f.name,
                c.name,
                c.params.borrow().len()
            )),
            Some(_) => next.push(id),
            None => why.push(format!("`{}` calls unknown function #{id}", f.name)),
        }
    }
    (why.len() == ok_before).then_some((ed, next))
}

impl SealedKernel {
    /// The kernel's (uppercased) name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Parameter types, in order.
    pub fn params(&self) -> &[Ty] {
        &self.params
    }

    /// Return type.
    pub fn ret(&self) -> &Ty {
        &self.ret
    }

    /// `"(a b) -> r"`, for error messages.
    pub fn signature_string(&self) -> String {
        let ps: Vec<String> = self.params.iter().map(ty_name).collect();
        format!("({}) -> {}", ps.join(" "), ty_name(&self.ret))
    }

    /// Run the bulk op `out[i] = kernel(x_i)` for every `i` in
    /// `0..out.len()`, where `x_i` is `src[i]` when `src` is given (a map)
    /// and the index `i` as an `int64` word otherwise (a fill). The kernel
    /// must take exactly one word; the caller checks the types.
    ///
    /// With the `parallel` feature and more than one chunk's worth of work,
    /// chunks of `chunk` elements (a default sized to the pool when `None`)
    /// run on the shared rayon pool, each with its own [`Ctx::worker`];
    /// otherwise the whole range runs on the calling thread. Either way the
    /// words written are identical. `Err(BulkFault)` if any element recorded
    /// a condition — `out` is then unspecified and must be discarded.
    pub fn run_bulk(
        &self,
        src: Option<&[u64]>,
        out: &mut [u64],
        chunk: Option<usize>,
    ) -> Result<(), BulkFault> {
        // SAFETY: `MaybeUninit<u64>` has `u64`'s layout, and the bulk op only
        // ever writes initialized words through the view, so `out` stays
        // fully initialized whatever happens.
        let out = unsafe { &mut *(out as *mut [u64] as *mut [MaybeUninit<u64>]) };
        self.run_bulk_uninit(src, out, chunk)
    }

    /// [`run_bulk`](Self::run_bulk) into uninitialized memory (e.g. a
    /// `Vec`'s spare capacity), sparing a large destination its zeroing and
    /// first-touch cost. On `Ok(())` every element of `out` is initialized;
    /// on `Err` an unspecified subset is.
    pub fn run_bulk_uninit(
        &self,
        src: Option<&[u64]>,
        out: &mut [MaybeUninit<u64>],
        chunk: Option<usize>,
    ) -> Result<(), BulkFault> {
        assert_eq!(self.params.len(), 1, "run_bulk: kernel must be unary");
        if let Some(s) = src {
            assert_eq!(s.len(), out.len(), "run_bulk: src/out length mismatch");
        }
        let max_depth = super::typed_call_depth_limit();
        #[cfg(feature = "parallel")]
        {
            let n = out.len();
            let chunk = chunk.unwrap_or_else(|| default_chunk(n)).max(1);
            if n > chunk
                && let Some(pool) = pool()
                && pool.current_num_threads() > 1
            {
                return self.run_parallel(pool, src, out, chunk, max_depth);
            }
        }
        #[cfg(not(feature = "parallel"))]
        let _ = chunk;
        run_range(&self.entry, &self.hops, src, 0, out, max_depth)
    }

    #[cfg(feature = "parallel")]
    fn run_parallel(
        &self,
        pool: &rayon::ThreadPool,
        src: Option<&[u64]>,
        out: &mut [MaybeUninit<u64>],
        chunk: usize,
        max_depth: usize,
    ) -> Result<(), BulkFault> {
        use rayon::prelude::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        let faulted = AtomicBool::new(false);
        let entry: &NativeEdition = &self.entry;
        let hops = &self.hops;
        pool.install(|| {
            out.par_chunks_mut(chunk).enumerate().for_each(|(ci, dst)| {
                // First thing on this worker thread: record its stack bounds
                // (the pool was built with INTERPRETER_STACK_SIZE), so a
                // recursive sealed kernel running deep here is refused with
                // an ordinary error instead of overflowing the native stack.
                crate::stack::note_stack(crate::INTERPRETER_STACK_SIZE);
                if faulted.load(Ordering::Relaxed) {
                    return;
                }
                let base = ci * chunk;
                let s = src.map(|s| &s[base..base + dst.len()]);
                if run_range(entry, hops, s, base, dst, max_depth).is_err() {
                    faulted.store(true, Ordering::Relaxed);
                }
            });
        });
        if faulted.into_inner() {
            Err(BulkFault)
        } else {
            Ok(())
        }
    }
}

/// Default elements per task: about sixteen tasks per pool thread, so
/// uneven per-element cost (a recursive kernel) still load-balances, while a
/// cheap kernel over a large array amortizes each task's setup over
/// thousands of elements.
#[cfg(feature = "parallel")]
fn default_chunk(n: usize) -> usize {
    n.div_ceil(bulk_threads() * 16).max(1)
}

/// Run one contiguous range on the current thread with one worker context.
/// `base` is the index of `dst[0]` (a fill's argument).
fn run_range(
    entry: &NativeEdition,
    hops: &HopTable,
    src: Option<&[u64]>,
    base: usize,
    dst: &mut [MaybeUninit<u64>],
    max_depth: usize,
) -> Result<(), BulkFault> {
    let ctx = Ctx::worker(max_depth, hops);
    let ctx_ptr = &ctx as *const Ctx as *const c_void;
    for (k, slot) in dst.iter_mut().enumerate() {
        let x = match src {
            Some(s) => s[k],
            None => (base + k) as u64,
        };
        // SAFETY: `ctx` is a live `Ctx` that outlives the call, and the
        // kernel is sealed: its code (and everything it reaches) touches
        // only this context's flags/arena/error state, never a function
        // table (see the module docs; `Ctx::call` records a fault rather
        // than indexing the empty table should that ever be wrong). The
        // argument buffer holds exactly the one word the prologue reads.
        let raw = unsafe { entry.call(std::slice::from_ref(&x), ctx_ptr) };
        // A kernel ending in a cross-function tail call parked it.
        let word = if hops.parks
            && let Some((id, args)) = ctx.take_pending_tail()
        {
            resolve_tail(&ctx, id, args, raw)
        } else {
            raw
        };
        slot.write(word);
        if ctx.arena_live.get() != 0 {
            // The kernel allocated; its result is a scalar, so nothing it
            // allocated is reachable any more.
            ctx.arena_reclaim(0);
        }
    }
    // Every fault is sticky (and a pending error also stops further calls
    // at their depth guard), so one check per range suffices.
    if ctx.faulted() {
        Err(BulkFault)
    } else {
        Ok(())
    }
}

/// The worker pool sealed bulk ops share: one per process, built on first
/// use, with the interpreter's own stack size so a recursive sealed kernel
/// has exactly the native-stack headroom (and the same non-tail depth cap)
/// it has on the calling thread. Thread count follows rayon's default
/// (`RAYON_NUM_THREADS`, else the number of logical CPUs). `None` if the
/// pool could not be built (e.g. the OS refused the thread stacks): bulk ops
/// then run on the calling thread, with identical results.
#[cfg(feature = "parallel")]
fn pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .stack_size(crate::INTERPRETER_STACK_SIZE)
            .thread_name(|i| format!("lamedh-par-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

/// Number of worker threads sealed bulk ops spread over: the pool's size
/// with the `parallel` feature (`1` if it could not be built), else `1`.
pub fn bulk_threads() -> usize {
    #[cfg(feature = "parallel")]
    {
        pool().map_or(1, |p| p.current_num_threads())
    }
    #[cfg(not(feature = "parallel"))]
    {
        1
    }
}
