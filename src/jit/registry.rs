use super::*;
use crate::fxhash::FxHashSet as HashSet;
#[cfg(feature = "jit")]
use std::sync::Arc;

// ---------------------------------------------------------------------------
// The function cell.
// ---------------------------------------------------------------------------

/// A typed function: its signature (the ABI), the typed core (reference
/// interpreter), and an optional hot-swappable compiled edition.
pub struct TypedFn {
    pub name: String,
    /// This function's own id in the registry — needed at compile time to
    /// recognize a *self* tail call (issue #133 Tier 1) as distinct from an
    /// ordinary call to another function.
    pub(super) id: usize,
    pub(super) params: RefCell<Vec<(String, Ty)>>,
    pub(super) ret: RefCell<Ty>,
    pub(super) core: RefCell<Option<Core>>,
    /// Per-parameter may-mutate verdict (issue #216 follow-up), recomputed
    /// whenever `core` is (re)installed: `may_mutate[i]` is `false` only when
    /// `core_may_mutate_slot` proves slot `i` is never written through. The
    /// membrane's write-back skips the post-call copy-out for a flat-scalar-
    /// array parameter whose slot is `false` here — see `call_inner`.
    pub(super) may_mutate: RefCell<Vec<bool>>,
    /// Callee ids currently spliced into this function's own compiled
    /// editions by Core-level inlining (jit/core-loops), recomputed on every
    /// `compile_now`. Used only for dependent invalidation: when a function
    /// in this set is redefined, this function's cached editions embed a now
    /// stale copy of its old body and must be recompiled — see
    /// `Jit::recompile_inline_dependents`.
    pub(super) inlined_from: RefCell<HashSet<usize>>,
    /// Issue #438: this function's current compiled editions (native and
    /// closure, both built from the inlined body) contain no `Core::Call` —
    /// a *leaf*. A call to it can neither recurse nor park a pending
    /// cross-function tail call, so native callers drop the depth guard and
    /// pending-tail resolve around it, and [`TypedFn::invoke`] skips its
    /// pending-tail drain. Set by `compile_now`, cleared by `deoptimize`.
    pub(super) leaf: Cell<bool>,
    /// Issue #709: a leaf whose body can never record a pending error (no
    /// bounds-checked access, boxed op, `code-char` narrowing, allocation or
    /// `for` step), so a native caller can skip the abort check after
    /// calling it. Set by `compile_now`, cleared by `deoptimize`; a caller
    /// relying on it is in the callee's `leaf_assumed` set and is rebuilt
    /// when the callee stops being quiet.
    pub(super) quiet: Cell<bool>,
    /// Issue #438: the callee ids this function's native edition was
    /// compiled *assuming* they are leaves (guards elided at those call
    /// sites). When one of them is recompiled into a non-leaf,
    /// `compile_now` rebuilds this function so the guards come back.
    #[cfg(feature = "jit")]
    pub(super) leaf_assumed: RefCell<HashSet<usize>>,
    pub(super) slots: Cell<usize>,
    /// Why this function's body was dropped, when it was invalidated because
    /// a callee it was compiled against changed signature (see
    /// `Jit::invalidate_callers`); `None` for every other function. Such a
    /// function has no `core`, so it reads as undefined until redefined.
    pub(super) stale: RefCell<Option<String>>,
    /// Whether the name's live binding is an auto-typed membrane (one-door
    /// `defun`, a first-call specialization) that declines to a dynamic
    /// closure. Reset by every (re)definition ([`Jit::intern`]) and set by
    /// [`Jit::mark_fallback`] once the membrane is installed. When such a
    /// function is dropped because a callee changed, it is retired outright
    /// (see [`Jit::invalidate_callers_because`]) instead of left stale.
    pub(super) has_fallback: Cell<bool>,
    pub(super) compiled: RefCell<Option<Compiled>>,
    /// Native (Cranelift) edition. Like `compiled`, a call pins (`Arc`-clones)
    /// it, so a redefinition that swaps it out keeps the old code mapped until
    /// in-flight callers return (the `NativeEdition` owns its `JITModule`).
    ///
    /// Stored behind an `Arc` (not `Rc`) so a raw native-entry handle
    /// (`Jit::native_entry`, issue #424) can pin a *specific* edition and call
    /// it from any thread: the handle snapshot outlives redefinition and never
    /// touches this cell again. See `NativeEdition`'s `Send`/`Sync` audit in
    /// `native.rs`.
    #[cfg(feature = "jit")]
    pub(super) native: RefCell<Option<Arc<native::NativeEdition>>>,
    /// In-flight calls running the edition in `native` (issue #427). A call
    /// pins by bumping this plain counter instead of cloning the `Arc`
    /// (an atomic RMW pair per call); [`TypedFn::set_native`] parks a
    /// replaced edition in `retired` while any pin is live, so the code
    /// stays mapped until the in-flight callers return.
    #[cfg(feature = "jit")]
    pub(super) native_pins: Cell<u32>,
    /// Editions replaced while pinned; dropped by the next `set_native`
    /// that finds no live pin.
    #[cfg(feature = "jit")]
    pub(super) native_retired: RefCell<Vec<Arc<native::NativeEdition>>>,
    /// Stable heap word holding this function's current native entry pointer (or
    /// `0`). Other compiled functions bake this cell's *address* and load it to
    /// make direct calls; it is updated on (re)compile and cleared on deopt. A
    /// heap `Box` so the address is stable across registry `Vec` growth.
    #[cfg(feature = "jit")]
    pub(super) entry: Box<Cell<usize>>,
    /// What the current native edition's code does that decides sealing
    /// (issue #437), recorded from the exact inlined core it was compiled
    /// from; `None` whenever `native` is.
    #[cfg(feature = "jit")]
    pub(super) native_facts: RefCell<Option<super::sealed::NativeFacts>>,
    /// A recognized closed-form accumulator loop (0.5.1), set by
    /// `compile_now` from the body its editions are built from and cleared
    /// by `deoptimize`. Every unmetered entry tries it first and runs the
    /// loop only when it declines (see `closed.rs`).
    pub(super) closed: RefCell<Option<std::sync::Arc<super::closed::ClosedSpec>>>,
    /// The address of each `(make-array n)` form in the defining body, with its
    /// element type: read once, right after the definition, to build what the
    /// function runs under a fuel budget.
    pub(super) new_arrays: RefCell<Vec<(usize, Ty)>>,
    /// This function was defined, or something it was compiled against changed,
    /// under a fuel budget: it is compiled at the next call without one
    /// ([`Jit::finish_deferred`]).
    pub(super) deferred: Cell<bool>,
    pub(super) generation: Cell<u64>,
}

impl std::fmt::Debug for TypedFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedFn")
            .field("name", &self.name)
            .field("params", &self.params.borrow())
            .field("ret", &self.ret.borrow())
            .field("defined", &self.core.borrow().is_some())
            .field("compiled", &self.compiled.borrow().is_some())
            .field("generation", &self.generation.get())
            .field("inlined_from", &self.inlined_from.borrow())
            .finish()
    }
}

impl TypedFn {
    fn placeholder(id: usize, name: String, params: Vec<(String, Ty)>, ret: Ty) -> TypedFn {
        let slots = params.len();
        TypedFn {
            name,
            id,
            params: RefCell::new(params),
            ret: RefCell::new(ret),
            core: RefCell::new(None),
            may_mutate: RefCell::new(Vec::new()),
            inlined_from: RefCell::new(HashSet::default()),
            leaf: Cell::new(false),
            quiet: Cell::new(false),
            #[cfg(feature = "jit")]
            leaf_assumed: RefCell::new(HashSet::default()),
            slots: Cell::new(slots),
            stale: RefCell::new(None),
            has_fallback: Cell::new(false),
            compiled: RefCell::new(None),
            #[cfg(feature = "jit")]
            native: RefCell::new(None),
            #[cfg(feature = "jit")]
            native_pins: Cell::new(0),
            #[cfg(feature = "jit")]
            native_retired: RefCell::new(Vec::new()),
            #[cfg(feature = "jit")]
            entry: Box::new(Cell::new(0)),
            #[cfg(feature = "jit")]
            native_facts: RefCell::new(None),
            closed: RefCell::new(None),
            new_arrays: RefCell::new(Vec::new()),
            deferred: Cell::new(false),
            generation: Cell::new(0),
        }
    }

    /// Address of this function's native-entry cell (stable; baked into other
    /// functions' compiled code for direct calls).
    #[cfg(feature = "jit")]
    fn entry_cell_addr(&self) -> usize {
        &*self.entry as *const Cell<usize> as usize
    }

    pub fn ret(&self) -> Ty {
        self.ret.borrow().clone()
    }
    pub fn params(&self) -> Vec<(String, Ty)> {
        self.params.borrow().clone()
    }
    pub fn is_compiled(&self) -> bool {
        self.compiled.borrow().is_some()
    }
    /// Whether a Cranelift native edition currently exists (`jit` feature
    /// only; a redefinition or a failed codegen attempt clears it — see
    /// `deoptimize`/`compile_now`).
    #[cfg(feature = "jit")]
    pub fn has_native(&self) -> bool {
        self.native.borrow().is_some()
    }
    /// The error for a call to a function with no body: a stale caller names
    /// the callee whose redefinition invalidated it; anything else was only
    /// ever declared.
    fn undefined_message(&self) -> String {
        match self.stale.borrow().as_ref() {
            Some(why) => format!("{}: stale: {why}", self.name),
            None => format!("{}: declared but not defined", self.name),
        }
    }

    pub fn is_defined(&self) -> bool {
        self.core.borrow().is_some()
    }
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }
    /// The number of slots in this function's activation frame (params + lets).
    pub fn n_slots(&self) -> usize {
        self.slots.get()
    }
    /// A clone of this function's typed-core IR, for structural inspection/verification.
    pub fn core_clone(&self) -> Option<Core> {
        self.core.borrow().clone()
    }

    /// Recompute the per-parameter may-mutate verdicts (issue #216
    /// follow-up) from the current `core`/`params`. Call this right after
    /// installing a new `core` body (every definition site does). Absent a
    /// body (a placeholder), every slot is conservatively `true`.
    pub(super) fn recompute_may_mutate(&self) {
        let n_params = self.params.borrow().len();
        let core = self.core.borrow();
        let mm = match core.as_ref() {
            Some(c) => (0..n_params)
                .map(|slot| core_may_mutate_slot(c, slot))
                .collect(),
            None => vec![true; n_params],
        };
        *self.may_mutate.borrow_mut() = mm;
    }

    /// Which callees directly referenced (anywhere, not just tail position)
    /// by `core` are eligible for Core-level inlining into this function's
    /// own compiled editions (jit/core-loops): already defined, under the
    /// node-count budget, and not — transitively, through the static call
    /// graph — recursive through themselves or back into this function. The
    /// budget and recursion checks both walk `funcs[..].core`, i.e. the raw
    /// (never already-inlined) source bodies, so this decision is unaffected
    /// by any other function's own inlining.
    fn inline_candidates(&self, core: &Core, funcs: &[Rc<TypedFn>]) -> HashSet<usize> {
        const INLINE_NODE_BUDGET: usize = 30;
        let mut called = HashSet::default();
        inline_call_ids(core, &mut called);
        called
            .into_iter()
            .filter(|&id| {
                if id == self.id {
                    return false; // a self-call is recursion, not inlining.
                }
                let Some(callee) = funcs.get(id) else {
                    return false;
                };
                let Some(callee_core) = callee.core.borrow().clone() else {
                    return false; // declared but not (yet) defined.
                };
                if core_node_count(&callee_core) >= INLINE_NODE_BUDGET {
                    return false;
                }
                // Reject a callee that (transitively) calls itself — inlining
                // it would just relocate its recursion, not remove any call
                // overhead, and the loop-header optimization already owns
                // that case. Also reject a callee that (transitively) calls
                // back into `self` — inlining it would re-introduce a cycle
                // this single-level pass is not designed to reason about.
                let mut seen_self_recursion = HashSet::default();
                if inline_reaches(funcs, &callee_core, id, &mut seen_self_recursion) {
                    return false;
                }
                let mut seen_back_edge = HashSet::default();
                !inline_reaches(funcs, &callee_core, self.id, &mut seen_back_edge)
            })
            .collect()
    }

    /// Build the *inlined* body this function's compiled editions are generated
    /// from: splice small (< 30 Core nodes), already-defined, non-recursive
    /// callees' bodies directly into `core` (one level only — see
    /// [`inline_calls`]). Returns the transformed core, its slot count, and the
    /// set of callee ids that were spliced in. Pure — mutates no `self` state,
    /// so it is reused for a read-only structural check (`native_residual_calls`)
    /// as well as by `compile_now`, guaranteeing the leaf check reasons about
    /// the *exact* body the native edition was compiled from.
    fn inlined_body(&self, core: &Core, funcs: &[Rc<TypedFn>]) -> (Core, usize, HashSet<usize>) {
        let inline_ids = self.inline_candidates(core, funcs);
        if inline_ids.is_empty() {
            return (core.clone(), self.slots.get(), inline_ids);
        }
        let owned_callees: Vec<(usize, Core, usize)> = inline_ids
            .iter()
            .filter_map(|&id| {
                let f = funcs.get(id)?;
                let callee_core = f.core.borrow().clone()?;
                Some((id, callee_core, f.slots.get()))
            })
            .collect();
        let registry: Vec<(usize, &Core, usize)> = owned_callees
            .iter()
            .map(|(id, c, n)| (*id, c, *n))
            .collect();
        let (out, n_slots) = inline_calls(core, &registry, self.slots.get());
        (out, n_slots, inline_ids)
    }

    /// The distinct callee ids that survive as real `Core::Call` nodes in this
    /// function's compiled (inlined) native body — empty exactly when the native
    /// edition is a *leaf* (issue #424): its machine code never touches the
    /// entry cells, the host trampoline, or the pending-tail machinery, so it can
    /// be invoked from a raw entry point with only a per-call [`Ctx`] for flags/
    /// arena/error reporting. Recomputes the same inlining `compile_now` did, so
    /// the answer matches the actual native code (a redefinition always
    /// recompiles inline dependents, keeping `core`/`funcs` in step with the
    /// current native edition).
    #[cfg(feature = "jit")]
    fn native_residual_calls(&self, funcs: &[Rc<TypedFn>]) -> Vec<usize> {
        let core = match self.core.borrow().as_ref() {
            Some(c) => c.clone(),
            None => return Vec::new(),
        };
        let (inlined, _slots, _ids) = self.inlined_body(&core, funcs);
        let mut set = HashSet::default();
        inline_call_ids(&inlined, &mut set);
        let mut ids: Vec<usize> = set.into_iter().collect();
        ids.sort_unstable();
        ids
    }

    pub(super) fn compile_now(&self, funcs: &[Rc<TypedFn>]) {
        self.deferred.set(false);
        let core_owned = match self.core.borrow().as_ref() {
            Some(core) => core.clone(),
            None => return,
        };

        // Core-level inlining (jit/core-loops): splice small (< 30 Core
        // nodes), already-defined, non-recursive callees' bodies directly
        // into this function's own body before building either compiled
        // edition, so a tiny helper's call overhead — an entry-cell
        // `call_indirect`, or a `Ctx::call` re-entry for the closure edition
        // — disappears entirely at its call sites. See `inline_candidates`
        // and `inline_calls`.
        let (core, n_slots, inline_ids) = self.inlined_body(&core_owned, funcs);
        *self.inlined_from.borrow_mut() = inline_ids;
        self.slots.set(n_slots);

        // Issue #438: the residual calls of the body both editions are built
        // from. None means this function is a leaf. Published before the
        // native compile below, so the leaf table it reads is current.
        let mut residual = HashSet::default();
        inline_call_ids(&core, &mut residual);
        let leaf = residual.is_empty();
        self.leaf.set(leaf);
        let quiet = leaf && !super::runtime::core_may_abort(&core);
        self.quiet.set(quiet);

        // Issue #212: a self tail loop in an all-scalar function reclaims its
        // per-iteration arena buffers. Only worth the bookkeeping when the
        // body actually calls itself.
        let reclaim = self.reclaim_sig() && has_self_tail_call(&core, self.id);
        let param_tys: Vec<Ty> = self
            .params
            .borrow()
            .iter()
            .map(|(_, t)| t.clone())
            .collect();
        let closed = super::closed::recognize(&core, self.id, &param_tys, &self.ret.borrow())
            .map(std::sync::Arc::new);
        *self.closed.borrow_mut() = closed.clone();
        *self.compiled.borrow_mut() = Some(compile_with_tco(&core, self.id, reclaim));
        // With the `jit` feature, also build a native edition. If Cranelift
        // codegen fails for any reason, fall back to the closure edition
        // rather than failing the definition. The entry cell is updated so
        // other compiled functions call this one's native code directly.
        #[cfg(feature = "jit")]
        {
            let n_params = self.params.borrow().len();
            let cell_addrs: Vec<usize> = funcs.iter().map(|f| f.entry_cell_addr()).collect();
            let param_counts: Vec<usize> = funcs.iter().map(|f| f.params.borrow().len()).collect();
            let leaf_callees: Vec<bool> = funcs
                .iter()
                .map(|f| f.id != self.id && f.leaf.get())
                .collect();
            let quiet_callees: Vec<bool> = funcs
                .iter()
                .map(|f| f.id != self.id && f.quiet.get())
                .collect();
            match native::compile_native(
                &core,
                self.id,
                n_params,
                self.slots.get(),
                &cell_addrs,
                &param_counts,
                &leaf_callees,
                &quiet_callees,
                reclaim,
                closed,
            ) {
                Ok(ed) => {
                    self.entry.set(ed.entry_addr());
                    self.set_native(Some(Arc::new(ed)));
                    *self.native_facts.borrow_mut() = Some(super::sealed::NativeFacts::of(
                        &core,
                        self.id,
                        &param_counts,
                    ));
                    *self.leaf_assumed.borrow_mut() = residual
                        .iter()
                        .copied()
                        .filter(|&c| leaf_callees.get(c).copied().unwrap_or(false))
                        .collect();
                }
                Err(e) => {
                    // Never silent: a typed-checked function that fails
                    // native codegen is a bug (the closure edition keeps
                    // things running, but a silent fallback hid the float
                    // bitcast regression for a full release).
                    crate::host_stdout::warn(format_args!(
                        "; {}: native codegen failed ({e}); using closure edition",
                        self.name
                    ));
                    self.entry.set(0);
                    self.set_native(None);
                    *self.native_facts.borrow_mut() = None;
                    self.leaf_assumed.borrow_mut().clear();
                }
            }
        }
        self.generation.set(self.generation.get() + 1);

        // Issue #438: a non-leaf now sits behind this function's entry cell,
        // so every native caller that elided its guards on the assumption
        // that this function is a leaf must be rebuilt with them. One level
        // suffices: such a caller calls this function, so it is itself a
        // non-leaf and no one has assumed otherwise of it. (A caller that
        // assumed nothing keeps its guards and stays correct; becoming a
        // leaf only forgoes the elision until the caller next recompiles.)
        // #709: likewise for a caller that skipped the abort check after
        // calling this function while it was quiet (it is in `leaf_assumed`
        // too, since quiet implies leaf).
        #[cfg(feature = "jit")]
        if !quiet {
            for f in funcs {
                let assumed = f.id != self.id && f.leaf_assumed.borrow().contains(&self.id);
                if assumed && f.core.borrow().is_some() {
                    f.deoptimize();
                    f.compile_now(funcs);
                }
            }
        }
    }

    /// Swap the native edition. A replaced edition is kept alive (in
    /// `native_retired`) while any in-flight call has it pinned; otherwise
    /// it is dropped here, along with anything retired earlier.
    #[cfg(feature = "jit")]
    pub(super) fn set_native(&self, ed: Option<Arc<native::NativeEdition>>) {
        let old = std::mem::replace(&mut *self.native.borrow_mut(), ed);
        if self.native_pins.get() == 0 {
            self.native_retired.borrow_mut().clear();
        } else if let Some(old) = old {
            self.native_retired.borrow_mut().push(old);
        }
    }

    pub(super) fn deoptimize(&self) {
        *self.compiled.borrow_mut() = None;
        *self.closed.borrow_mut() = None;
        self.leaf.set(false);
        self.quiet.set(false);
        #[cfg(feature = "jit")]
        {
            self.set_native(None);
            *self.native_facts.borrow_mut() = None;
            self.entry.set(0);
            self.leaf_assumed.borrow_mut().clear();
        }
    }

    /// Invoke with already-unboxed words. Runs this function's own edition
    /// once, then drives the cross-function tail-call trampoline (issue
    /// #133 Tier 2a) until a call completes without leaving a pending tail
    /// call behind — O(1) native Rust stack for arbitrarily deep mutual/
    /// general tail recursion, since every iteration is a fresh top-level
    /// dispatch through [`Ctx::call`]'s own machinery (redefinition safety,
    /// entry-cell pinning, edition selection — all reused unchanged; no
    /// `Ctx`-level state persists between iterations except the one pending
    /// call being handed off).
    pub(super) fn invoke(&self, args: &[u64], ctx: &Ctx) -> u64 {
        // Issue #438: a leaf's native/closure edition contains no call, so
        // it cannot leave a tail call pending — skip the drain loop and its
        // arena bookkeeping. Not under metering: a metered call runs the
        // reference interpreter over the un-inlined body, which may still
        // call (and tail-call) the helpers the editions inlined.
        if self.leaf.get() && !ctx.metered {
            return self.invoke_once(args, ctx);
        }
        // Issue #212: between hops, free the arena buffers the finished hop
        // rooted — but only when both ends of the hop are all-scalar (see
        // `reclaim_sig`), so the hop's argument words and the chain's final
        // result cannot be arena pointers and no older buffer is reachable
        // for a fresh one to have been stored into. A hop that does not
        // qualify keeps everything and re-bases the mark above it, so a
        // later qualifying hop can never free a buffer an earlier,
        // non-qualifying function may have linked into older memory.
        let mut mark = ctx.arena_mark();
        let mut result = self.invoke_once(args, ctx);
        let mut cur_ok = self.reclaim_sig();
        while let Some((id, tail_args)) = ctx.take_pending_tail() {
            // #709: a failed hop ends the chain (mutual tail recursion over
            // an out-of-range read would otherwise never stop).
            if ctx.is_aborted() {
                return ctx.abort_sentinel();
            }
            let next = &ctx.funcs[id];
            let next_ok = next.reclaim_sig();
            if cur_ok && next_ok {
                ctx.arena_reclaim(mark);
            } else {
                mark = ctx.arena_mark();
            }
            result = next.invoke_once(&tail_args, ctx);
            cur_ok = next_ok;
        }
        result
    }

    /// Every parameter and the return type are scalar
    /// ([`Ty::is_reclaim_scalar`]): the precondition for reclaiming arena
    /// buffers at a tail-call edge ([`Ctx::arena_reclaim`], issue #212).
    pub(super) fn reclaim_sig(&self) -> bool {
        self.ret.borrow().is_reclaim_scalar()
            && self
                .params
                .borrow()
                .iter()
                .all(|(_, t)| t.is_reclaim_scalar())
    }

    /// Run this function's own edition (native/closure/interpreter) exactly
    /// once, without following any pending cross-function tail call it may
    /// leave behind — that is [`TypedFn::invoke`]'s job. Builds the callee
    /// frame, dispatches to the compiled edition if present (pinning it for
    /// the call), else interprets.
    fn invoke_once(&self, args: &[u64], ctx: &Ctx) -> u64 {
        // A context refused at the root — the entered function's own unit
        // would already exceed the one shared limit (#820 part 3) — runs no
        // body at all: the membrane raises the recorded recursion-limit
        // error in place of the result.
        if ctx.is_aborted() {
            return ctx.abort_sentinel();
        }
        // A metered call (issue #502) charges one fuel step per function
        // entry and runs only the reference interpreter below: native and
        // closure editions loop internally without ever charging fuel.
        if !ctx.charge_fuel() {
            return ctx.alloc_buffer(0) as u64;
        }
        // Native edition first (pinned for the call so a redefinition can't free
        // the code out from under us). `args` are the parameter words directly;
        // the native function builds its own local frame.
        #[cfg(feature = "jit")]
        {
            // Pin without an `Arc` clone: a plain counter, released by a
            // guard (so a panic unwinding through native code still
            // unpins). `set_native` parks any edition replaced while
            // pinned, so `ed` stays valid for the whole call.
            let ed: Option<*const native::NativeEdition> =
                self.native.borrow().as_ref().map(Arc::as_ptr);
            if !ctx.metered
                && let Some(ed) = ed
            {
                // The native prologue reads exactly `n_params` words from the
                // args pointer.  A stale caller compiled against an old signature
                // may pass the wrong count; skip native (fall through to the
                // interpreter edition) instead of reading out-of-bounds.
                if args.len() == self.params.borrow().len() {
                    struct Unpin<'a>(&'a Cell<u32>);
                    impl Drop for Unpin<'_> {
                        fn drop(&mut self) {
                            self.0.set(self.0.get() - 1);
                        }
                    }
                    self.native_pins.set(self.native_pins.get() + 1);
                    let _unpin = Unpin(&self.native_pins);
                    let ctx_ptr = ctx as *const Ctx as *const core::ffi::c_void;
                    // SAFETY: `ed` came from the live `Arc` in `native`; the
                    // pin keeps that edition mapped until `_unpin` drops.
                    return unsafe { (*ed).call(args, ctx_ptr) };
                }
            }
        }
        // Interpreter/closure fallthrough. Guard against exactly the same
        // stale-arity hazard the native path above guards against (issue
        // #271): without this, a redefinition that changed this function's
        // arity could leave an old compiled caller (native or closure) still
        // passing the previous argument count until it is invalidated
        // (`invalidate_callers`), and `env[..args.len()].copy_from_slice`
        // below would index out of bounds and panic.
        if args.len() != self.params.borrow().len() {
            ctx.set_pending_error(format!(
                "{}: expected {} argument(s), got {} (stale call site after redefinition)",
                self.name,
                self.params.borrow().len(),
                args.len()
            ));
            return ctx.alloc_buffer(0) as u64;
        }
        // 0.5.1: a recognized accumulator loop answers in closed form when
        // it can prove the loop never wraps (a native edition does this in
        // its own prologue). Metered calls run the loop and charge fuel.
        if !ctx.metered
            && let Some(spec) = self.closed.borrow().as_ref()
            && spec.gate().is_some_and(|g| g.far(args))
            && let Some(w) = spec.eval(args)
        {
            return w;
        }
        // A function that is only declared has no slots yet.
        let mut env = vec![0u64; self.slots.get().max(args.len())];
        env[..args.len()].copy_from_slice(args);
        let edition = self.compiled.borrow().clone();
        match edition {
            Some(f) if !ctx.metered => f(&mut env, ctx),
            _ => {
                let core = self.core.borrow();
                match core.as_ref() {
                    Some(core) => eval_core(core, &mut env, ctx, self.id, self.reclaim_sig()),
                    None => {
                        // Reached only for a `declare-typed`d forward
                        // reference that was never actually defined (issue
                        // #271); the public membrane's `call_inner` already
                        // guards this with `is_defined()`, but an internal
                        // `ctx.call` from another typed function's body has
                        // no such check.
                        ctx.set_pending_error(match self.stale.borrow().as_ref() {
                            Some(why) => format!("typed function `{}` is stale: {why}", self.name),
                            None => format!(
                                "typed function `{}` called before it was defined",
                                self.name
                            ),
                        });
                        ctx.alloc_buffer(0) as u64
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The registry / front end.
// ---------------------------------------------------------------------------

/// A registry of typed functions, with the define/declare front end. Functions
/// are addressed by a stable id so calls survive redefinition.
#[derive(Default, Debug)]
pub struct Jit {
    pub(super) funcs: Vec<Rc<TypedFn>>,
    pub(super) by_name: HashMap<String, usize>,
    /// Bumped on every `by_name` mutation (a definition or redefinition of
    /// any typed function). Lets a pinned-id caller ([`Jit::call_by_id`]
    /// via `Environment::jit_call_handle`) validate its cached id with one
    /// integer compare instead of a name hash: ids are NOT stable across
    /// redefinition (a redefine allocates a new id and repoints the name).
    pub(super) defs_generation: Cell<u64>,
    /// Bumped (and `scheme_cache` cleared) by registry changes any checker
    /// derivation may read: host intrinsics, records, generics, variants,
    /// typed structs. Changes keyed by one name — a typed function's
    /// signature, a declared scheme, protocol instances or dispatch — instead
    /// drop only the cache entries that read that name
    /// (`forget_dependents`). A checker's own transient placeholder, always
    /// rolled back, does neither. Part of every cache entry's key (#702).
    pub(super) world_gen: Cell<u64>,
    /// Resolver-derived callee schemes kept across checker runs (#702); see
    /// [`super::elaboration::DeriveTrack`] for when an entry is valid.
    pub(super) scheme_cache: RefCell<super::elaboration::SchemeCache>,
    /// Registered typed struct definitions, by (uppercased) name. A struct name
    /// is usable as a type in `defun-typed` signatures, and its accessor
    /// functions (`make-NAME`, `NAME-FIELD`, `set-NAME-FIELD`) are generated as
    /// ordinary typed functions over the [`Core`] struct ops.
    pub(super) structs: HashMap<String, Rc<StructDef>>,
    /// Typed PROTOCOLS (0.3 census): a name with MULTIPLE declared
    /// instance schemes, selected at call sites by the shape of the first
    /// argument's inferred type. The runtime half (dispatch by value kind)
    /// lives in lib/29-protocols.lisp; this is the checker half.
    pub(super) protocol_instances: HashMap<String, Vec<infer::Scheme>>,
    /// Which argument position each protocol dispatches on (absent = 0).
    pub(super) protocol_dispatch: HashMap<String, usize>,
    /// Parametric nominals (0.3 HM generics): records and variant
    /// constructors with type parameters, plus parametric variants
    /// themselves. Uses appear as [`Ty::App`].
    pub(super) generics: HashMap<String, Rc<GenericDef>>,
    /// Declared sum types (variants): name -> closed constructor-brand set.
    /// A variant name is denotable in declared schemes; its constructors are
    /// ordinary registered records that absorb into the variant on unify.
    pub(super) variants: HashMap<String, Rc<VariantDef>>,
    /// **Declared** type schemes (experimental rows, `declare-type!`): axioms
    /// asserted by the Lisp layer for dynamically-implemented functions (e.g.
    /// concept accessors declared row-polymorphic). Consulted by the *checker*
    /// when a callee is otherwise unknown; never by codegen, so nothing here
    /// can reach the native tier.
    pub(super) declared: HashMap<String, infer::Scheme>,
    /// Typed host intrinsics (#430), by uppercased name: host functions
    /// registered with a native signature, elaborated as [`Core::HostCall`].
    /// Plain data (an address + signature + word shim), so it forks freely.
    pub(super) hosts: HashMap<String, Rc<super::host::HostFn>>,
    /// Auto-typed functions retired by [`Jit::invalidate_callers_because`]
    /// because a callee changed under them, in cascade order (a callee before
    /// its callers). The evaluator drains it after a definition and
    /// re-analyzes each one against the new world, so a caller that still
    /// types is recompiled with the new signature (see
    /// [`Jit::take_retired_auto`]).
    pub(super) retired_auto: Vec<String>,
    /// Whether some function's [`TypedFn::deferred`] is set.
    pub(super) deferred: Cell<bool>,
}

impl Jit {
    pub fn new() -> Jit {
        Jit::default()
    }

    /// Clone this registry for a forked interpreter world (the stdlib
    /// prototype fork; see `Environment::with_stdlib`).
    ///
    /// The declaration plane — declared schemes, protocol instances and
    /// dispatch positions, struct/variant/generic definitions — is immutable
    /// plain data behind `Rc`s and clones freely: each fork gets its own
    /// *maps*, so later registrations diverge per world while the shared
    /// definitions themselves are never mutated in place.
    ///
    /// Registered typed **functions** (`funcs`) are different: a `TypedFn`
    /// carries interior mutability (compiled/native editions, generation
    /// counters), so sharing one across worlds would leak redefinition state
    /// between them. Each fork therefore gets its own `TypedFn` cells with
    /// the signature/core/generation copied. The *closure* compiled edition
    /// is shared — `compile_with_tco` closures capture only the (immutable)
    /// core IR and the function's own id, and dispatch every cross-function
    /// call through the per-invocation `Ctx`, so they are world-free. The
    /// *native* (Cranelift) edition is **not** shared: its machine code
    /// bakes in the addresses of the prototype's entry cells, so carrying it
    /// over would route direct calls through the other world after a
    /// redefinition. Forked worlds start with no native edition (the
    /// portable closure tier serves calls, bit-identically); any
    /// `defun-typed` in the fork rebuilds native editions against the
    /// fork's own cells, exactly as a redefinition already does.
    pub(crate) fn clone_for_fork(&self) -> Option<Jit> {
        let funcs: Vec<Rc<TypedFn>> = self
            .funcs
            .iter()
            .map(|f| {
                Rc::new(TypedFn {
                    name: f.name.clone(),
                    id: f.id,
                    params: RefCell::new(f.params.borrow().clone()),
                    ret: RefCell::new(f.ret.borrow().clone()),
                    core: RefCell::new(f.core.borrow().clone()),
                    may_mutate: RefCell::new(f.may_mutate.borrow().clone()),
                    inlined_from: RefCell::new(f.inlined_from.borrow().clone()),
                    // The shared closure edition is call-free exactly when
                    // the prototype's was; the fork has no native edition,
                    // so it has assumed nothing about any callee yet.
                    leaf: Cell::new(f.leaf.get()),
                    quiet: Cell::new(f.quiet.get()),
                    #[cfg(feature = "jit")]
                    leaf_assumed: RefCell::new(HashSet::default()),
                    slots: Cell::new(f.slots.get()),
                    stale: RefCell::new(f.stale.borrow().clone()),
                    has_fallback: Cell::new(f.has_fallback.get()),
                    compiled: RefCell::new(f.compiled.borrow().clone()),
                    #[cfg(feature = "jit")]
                    native: RefCell::new(None),
                    #[cfg(feature = "jit")]
                    native_pins: Cell::new(0),
                    #[cfg(feature = "jit")]
                    native_retired: RefCell::new(Vec::new()),
                    #[cfg(feature = "jit")]
                    entry: Box::new(Cell::new(0)),
                    #[cfg(feature = "jit")]
                    native_facts: RefCell::new(None),
                    closed: RefCell::new(f.closed.borrow().clone()),
                    new_arrays: RefCell::new(Vec::new()),
                    deferred: Cell::new(f.deferred.get()),
                    generation: Cell::new(f.generation.get()),
                })
            })
            .collect();
        Some(Jit {
            funcs,
            by_name: self.by_name.clone(),
            defs_generation: Cell::new(self.defs_generation.get()),
            // The forked world's lambdas are new values: start empty.
            world_gen: Cell::new(self.world_gen.get()),
            scheme_cache: RefCell::new(Default::default()),
            structs: self.structs.clone(),
            protocol_instances: self.protocol_instances.clone(),
            protocol_dispatch: self.protocol_dispatch.clone(),
            generics: self.generics.clone(),
            variants: self.variants.clone(),
            declared: self.declared.clone(),
            hosts: self.hosts.clone(),
            retired_auto: self.retired_auto.clone(),
            deferred: Cell::new(self.deferred.get()),
        })
    }

    /// Register a typed host intrinsic (#430) under `name`, replacing any
    /// earlier registration of that name (already-elaborated callers keep the
    /// function they pinned). See `host.rs` for the contract.
    pub fn register_host_fn(&mut self, host: super::host::HostFn) -> Rc<super::host::HostFn> {
        self.touch();
        let h = Rc::new(host);
        self.hosts.insert(h.name().to_string(), h.clone());
        h
    }

    /// Every typed host intrinsic reachable from typed function `name`
    /// through its static call graph (the function's own body plus all typed
    /// callees, transitively), deduplicated by name and sorted. Host calls are
    /// opaque effects, so a parallel runner (#437) must treat a kernel as
    /// sealed only if every entry here is [`HostFn::is_send`].
    pub fn host_calls(&self, name: &str) -> Result<Vec<Rc<super::host::HostFn>>, String> {
        let root = *self
            .by_name
            .get(&name.to_uppercase())
            .ok_or_else(|| format!("unknown function `{name}`"))?;
        let mut seen = HashSet::default();
        let mut found: HashMap<String, Rc<super::host::HostFn>> = HashMap::default();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let core = self.funcs[id].core.borrow();
            let Some(core) = core.as_ref() else { continue };
            let mut work = vec![core];
            while let Some(c) = work.pop() {
                match c {
                    Core::Call(callee, _) => stack.push(*callee),
                    Core::HostCall(h, _) => {
                        found
                            .entry(h.name().to_string())
                            .or_insert_with(|| h.clone());
                    }
                    _ => {}
                }
                work.extend(super::types::core_children(c));
            }
        }
        let mut out: Vec<_> = found.into_values().collect();
        out.sort_by(|a, b| a.name().cmp(b.name()));
        Ok(out)
    }

    /// The typed host intrinsic registered as `name`, if any.
    pub fn host_fn(&self, name: &str) -> Option<Rc<super::host::HostFn>> {
        self.hosts.get(&name.to_uppercase()).cloned()
    }

    /// Register a **declared** scheme for `name` from its surface form, e.g.
    /// `(forall (r) (-> ((record ((amount int64)) r)) int64))`. Returns the
    /// rendered scheme. The declaration is an axiom, not a checked fact — the
    /// caller (the condensation layer) is responsible for generating the
    /// implementation in lockstep.
    pub fn declare_scheme(&mut self, name: &str, form: &LispVal) -> Result<String, String> {
        self.forget_dependents(name);
        let scheme = parse_scheme_form(form, &self.structs, &self.variants, &self.generics)?;
        let rendered = infer::scheme_name(&scheme);
        self.declared.insert(name.to_string(), scheme);
        Ok(rendered)
    }

    /// Register one INSTANCE scheme for protocol `name` (additive — a
    /// protocol accumulates instances). The scheme's first parameter type
    /// is the instance's selection shape.
    pub fn declare_instance(&mut self, name: &str, form: &LispVal) -> Result<String, String> {
        self.forget_dependents(name);
        let scheme = parse_scheme_form(form, &self.structs, &self.variants, &self.generics)?;
        let rendered = infer::scheme_name(&scheme);
        self.protocol_instances
            .entry(name.to_string())
            .or_default()
            .push(scheme);
        Ok(rendered)
    }

    /// Set which argument position protocol `name` dispatches on (fn-first
    /// protocols like `map` dispatch on 1; the default is 0).
    pub fn declare_protocol_dispatch(&mut self, name: &str, idx: usize) {
        self.forget_dependents(name);
        self.protocol_dispatch.insert(name.to_string(), idx);
    }

    /// Register a record type WITHOUT installing typed functions (issue
    /// #308 stage B): the branded StructDef enters the type language — the
    /// name becomes denotable, nominal in the checker, and row-subsumable
    /// (#299) — while field types may be ANY checkable type (list, pair,
    /// nested record, ...), not just the natively-storable set. Records
    /// whose fields all happen to be storable should use `define_struct`
    /// (the compiled tier) instead; `is_compileable` reports which tier a
    /// registered def actually supports.
    pub fn declare_record(&mut self, name: &str, field_specs: &LispVal) -> Result<(), String> {
        self.touch();
        // Two-phase registration (recursive records): first register a
        // provisional def for the record itself and a forward stub for any
        // bare-symbol field type that is neither a builtin type word nor a
        // known type, so self- and mutual references resolve NOMINALLY
        // instead of degrading. Unification is by name and struct-into-row
        // expansion re-resolves through the registry snapshot, so the
        // provisional defs embedded in recursive field types stay honest.
        let specs = list_to_vec(field_specs);
        self.structs.entry(name.to_string()).or_insert_with(|| {
            Rc::new(StructDef {
                name: name.to_string(),
                fields: Vec::new(),
            })
        });
        for f in &specs {
            if let [_, LispVal::Symbol(t)] = list_to_vec(f).as_slice() {
                let tn = t.borrow().name.clone();
                // Words parse_declared_ty resolves itself (scalars, string,
                // symbol, any) and structural heads must never become stubs.
                let reserved = matches!(
                    tn.as_str(),
                    "INT64"
                        | "FLOAT64"
                        | "FLOAT32"
                        | "BOOL"
                        | "CHAR"
                        | "S8"
                        | "U8"
                        | "S16"
                        | "U16"
                        | "S32"
                        | "U32"
                        | "S64"
                        | "U64"
                        | "BYTE"
                        | "SYMBOL"
                        | "STRING"
                        | "ANY"
                        | "LIST"
                        | "ARRAY"
                        | "PAIR"
                        | "RECORD"
                );
                if !reserved
                    && !self.structs.contains_key(&tn)
                    && !self.variants.contains_key(&tn)
                    && !self.generics.contains_key(&tn)
                {
                    self.structs.insert(
                        tn.clone(),
                        Rc::new(StructDef {
                            name: tn,
                            fields: Vec::new(),
                        }),
                    );
                }
            }
        }
        let mut fields: Vec<(String, Ty)> = Vec::new();
        let vars = HashMap::default();
        for f in &specs {
            let parts = list_to_vec(f);
            match parts.as_slice() {
                [LispVal::Symbol(fname), fty] => {
                    let ty = parse_declared_ty(
                        fty,
                        &vars,
                        &self.structs,
                        &self.variants,
                        &self.generics,
                    )
                    .map_err(|e| format!("record `{name}`: {e}"))?;
                    fields.push((fname.borrow().name.clone(), ty));
                }
                _ => return Err(format!("record `{name}`: each field must be (name type)")),
            }
        }
        self.structs.insert(
            name.to_string(),
            Rc::new(StructDef {
                name: name.to_string(),
                fields,
            }),
        );
        Ok(())
    }

    /// Declare a PARAMETRIC record or variant constructor (0.3 HM
    /// generics): `params` are the type-parameter names (canonical ids in
    /// field types by position). Two-phase like `declare_record`, so
    /// self-referential fields ((defrecord (node a) ... (next (node a))))
    /// resolve. If `name` is a constructor of an already-declared
    /// parametric variant, the back-reference is recorded (App-into-App
    /// absorption).
    pub fn declare_generic_record(
        &mut self,
        name: &str,
        params: &[String],
        field_specs: &LispVal,
    ) -> Result<(), String> {
        self.touch();
        reject_reserved_type_name(name)?;
        let arity = params.len();
        let variant = self
            .generics
            .values()
            .find(|g| !g.ctors.is_empty() && g.ctors.iter().any(|c| c == name))
            .map(|g| g.name.clone());
        // Provisional def: self-references resolve by name.
        self.generics.entry(name.to_string()).or_insert_with(|| {
            Rc::new(GenericDef {
                name: name.to_string(),
                arity,
                fields: Vec::new(),
                ctors: Vec::new(),
                variant: variant.clone(),
            })
        });
        let mut vars: HashMap<String, u32> = HashMap::default();
        for (i, p) in params.iter().enumerate() {
            if vars.insert(p.clone(), i as u32).is_some() {
                return Err(format!("record `{name}`: duplicate type parameter {p}"));
            }
        }
        let mut fields: Vec<(String, Ty)> = Vec::new();
        for f in list_to_vec(field_specs) {
            let parts = list_to_vec(&f);
            match parts.as_slice() {
                [LispVal::Symbol(fname), fty] => {
                    let ty = self
                        .parse_ty_with_generics(fty, &vars)
                        .map_err(|e| format!("record `{name}`: {e}"))?;
                    fields.push((fname.borrow().name.clone(), ty));
                }
                _ => return Err(format!("record `{name}`: each field must be (name type)")),
            }
        }
        self.generics.insert(
            name.to_string(),
            Rc::new(GenericDef {
                name: name.to_string(),
                arity,
                fields,
                ctors: Vec::new(),
                variant,
            }),
        );
        Ok(())
    }

    /// Declare a PARAMETRIC variant: the union name with its arity and
    /// constructor brands. Constructors are declared separately (with the
    /// same parameter list) via [`Self::declare_generic_record`].
    pub fn declare_generic_variant(
        &mut self,
        name: &str,
        arity: usize,
        ctors: Vec<String>,
    ) -> Result<(), String> {
        self.touch();
        reject_reserved_type_name(name)?;
        for c in &ctors {
            reject_reserved_type_name(c)?;
        }
        if self.structs.contains_key(name) || self.variants.contains_key(name) {
            return Err(format!(
                "generic variant `{name}` collides with an existing type"
            ));
        }
        self.generics.insert(
            name.to_string(),
            Rc::new(GenericDef {
                name: name.to_string(),
                arity,
                fields: Vec::new(),
                ctors,
                variant: None,
            }),
        );
        Ok(())
    }

    /// `parse_declared_ty` with this registry's maps (helper for the
    /// generic-declaration path).
    fn parse_ty_with_generics(
        &self,
        form: &LispVal,
        vars: &HashMap<String, u32>,
    ) -> Result<Ty, String> {
        parse_declared_ty(form, vars, &self.structs, &self.variants, &self.generics)
    }

    /// Declare a sum type: `name` becomes the checker-level union of the
    /// constructor brands `ctors`. Constructors are registered separately as
    /// records (before or after — membership is by name). The variant name
    /// must not collide with a record name.
    pub fn declare_variant(&mut self, name: &str, ctors: Vec<String>) -> Result<(), String> {
        self.touch();
        if self.structs.contains_key(name) {
            return Err(format!(
                "variant `{name}` collides with an existing record type"
            ));
        }
        self.variants.insert(
            name.to_string(),
            Rc::new(VariantDef {
                name: name.to_string(),
                ctors,
            }),
        );
        Ok(())
    }

    /// Constructor brand names of the registered variant `name`, if any.
    pub fn variant_ctors(&self, name: &str) -> Option<Vec<String>> {
        self.variants.get(name).map(|v| v.ctors.clone())
    }

    /// Whether the registered record/struct `name` is natively compileable
    /// (every field storable in the typed island) — the tier introspection
    /// behind `record-compiled-p`.
    pub fn record_compileable(&self, name: &str) -> Option<bool> {
        self.structs
            .get(name)
            .map(|d| is_compileable(&Ty::Struct(d.clone())))
            .or_else(|| self.generics.get(name).map(|_| false))
    }

    /// Ordered field names of the registered struct/record `name`, if any
    /// (issue #308: the field table behind the `record-ref` primitive).
    pub fn struct_field_names(&self, name: &str) -> Option<Vec<String>> {
        self.structs
            .get(name)
            .map(|def| def.fields.iter().map(|(n, _)| n.clone()).collect())
            .or_else(|| {
                self.generics
                    .get(name)
                    .map(|def| def.fields.iter().map(|(n, _)| n.clone()).collect())
            })
    }

    /// Field count of record/struct type `name` (the `record-new` hot
    /// path), without materialising the name list.
    pub fn struct_field_count(&self, name: &str) -> Option<usize> {
        match self.structs.get(name) {
            Some(def) => Some(def.fields.len()),
            None => self.generics.get(name).map(|def| def.fields.len()),
        }
    }

    /// Index of `field` in record/struct type `name`, without
    /// materialising the name list (the `record-ref` / `record-with` hot
    /// path). `None` when `name` is not a registered type; `Some(None)`
    /// when it is but has no such field.
    pub fn struct_field_index(&self, name: &str, field: &str) -> Option<Option<usize>> {
        let fields = match self.structs.get(name) {
            Some(def) => &def.fields,
            None => &self.generics.get(name)?.fields,
        };
        Some(fields.iter().position(|(n, _)| n == field))
    }

    /// The rendered declared scheme for `name`, if one was registered.
    pub fn declared_scheme_name(&self, name: &str) -> Option<String> {
        self.declared.get(name).map(infer::scheme_name)
    }

    /// Register (or update) the signature for `name`.  Returns `(id, arity_changed)`.
    /// `arity_changed` is true only when this is a *redefinition* of an existing
    /// function whose parameter count differs.
    fn intern(&mut self, name: &str, params: Vec<(String, Ty)>, ret: Ty) -> (usize, bool) {
        self.forget_dependents(name);
        if let Some(&id) = self.by_name.get(name) {
            let f = &self.funcs[id];
            let arity_changed = f.params.borrow().len() != params.len();
            *f.params.borrow_mut() = params;
            *f.ret.borrow_mut() = ret;
            if arity_changed {
                // Zero the entry cell immediately so any compiled caller that
                // tries the fast path before its own recompilation falls through
                // to the trampoline instead of calling native code with the wrong
                // number of argument words in the stack buffer.
                f.deoptimize();
            }
            (id, arity_changed)
        } else {
            let id = self.funcs.len();
            self.funcs.push(Rc::new(TypedFn::placeholder(
                id,
                name.to_string(),
                params,
                ret,
            )));
            self.by_name.insert(name.to_string(), id);
            self.defs_generation.set(self.defs_generation.get() + 1);
            (id, false)
        }
    }

    /// The registered signature of `name`, if any, for [`Self::restore_signature`].
    fn signature_snapshot(&self, name: &str) -> Option<(Vec<(String, Ty)>, Ty)> {
        let f = &self.funcs[*self.by_name.get(name)?];
        Some((f.params.borrow().clone(), f.ret.borrow().clone()))
    }

    /// Undo [`Self::intern`]'s signature overwrite after a redefinition was
    /// rejected: the old body is still installed, so the old signature must
    /// be too (the membrane and every compiled caller read it). A brand-new
    /// name has nothing to restore. `arity_changed` made `intern` deoptimize
    /// the function; its editions are rebuilt against the restored signature.
    fn restore_signature(
        &self,
        id: usize,
        prior: Option<(Vec<(String, Ty)>, Ty)>,
        arity_changed: bool,
    ) {
        let Some((params, ret)) = prior else { return };
        let f = &self.funcs[id];
        self.forget_dependents(&f.name);
        *f.params.borrow_mut() = params;
        *f.ret.borrow_mut() = ret;
        if arity_changed && f.core.borrow().is_some() {
            f.compile_now(&self.funcs);
        }
    }

    /// `id` was redefined with other parameter or return types, or another
    /// number of parameters. A compiled caller's `Core` was elaborated against the
    /// old ABI (`Bin(I, ..)` over a call that now returns a `float64` word, an
    /// `int64` argument handed to a `float64` parameter), and cannot be
    /// re-elaborated: no source is kept. Running it would reinterpret words,
    /// so drop each direct caller's body instead (docs/typed-jit-design.md
    /// §3.5): it reads as stale, a strict membrane call errors naming `id`,
    /// an auto-typed entry declines to its dynamic closure, and redefining
    /// the caller revives it. Functions that spliced a dropped caller's body
    /// in are rebuilt so they stop doing so; their own calls to it then fail
    /// as stale at run time. Callers of the callee's *callers* need nothing:
    /// those signatures did not change.
    ///
    /// `keep` is the function just defined, when it is strict. If it calls a
    /// function that is retired here, only that call fails, and only when it is
    /// reached.
    fn invalidate_callers(&mut self, id: usize, keep: Option<usize>) {
        self.invalidate_callers_because(id, "was redefined with a different signature", keep);
    }

    /// [`Self::invalidate_callers`] with the reason the callee's ABI is gone
    /// spelled out in each dropped caller's stale message.
    ///
    /// A dropped caller whose name is bound to an auto-typed membrane
    /// ([`TypedFn::has_fallback`]) is *retired*, exactly as [`Self::retire`]
    /// retires a function redefined as untyped: its name is unbound, so its
    /// membrane declines to the dynamic closure and later typed definitions
    /// see it as the dynamic function it now behaves as, and its own typed
    /// callers are dropped in turn (transitively). Left in `by_name` with its
    /// old signature it would keep attracting native calls by id that fail
    /// as stale only after entry, where an auto-typed caller can no longer
    /// fall back. A strict (`defun-typed`/`defun*`) caller has no fallback:
    /// it stays registered and stale until redefined, and its callers keep
    /// calling it by id, so redefining it revives them.
    fn invalidate_callers_because(&mut self, id: usize, why: &str, keep: Option<usize>) {
        let funcs: Vec<Rc<TypedFn>> = self.funcs.to_vec();
        let mut dropped = Vec::new();
        for f in &funcs {
            if f.id == id || keep == Some(f.id) {
                continue;
            }
            let calls_id = f.core.borrow().as_ref().is_some_and(|core| {
                let mut callees = HashSet::default();
                inline_call_ids(core, &mut callees);
                callees.contains(&id)
            });
            if calls_id {
                *f.stale.borrow_mut() = Some(format!(
                    "its callee `{}` {why}; redefine `{}`",
                    funcs[id].name, f.name
                ));
                *f.core.borrow_mut() = None;
                f.deoptimize();
                dropped.push(f.id);
            }
        }
        let mut retired = Vec::new();
        for &dropped_id in &dropped {
            self.recompile_inline_dependents(dropped_id);
            let f = &funcs[dropped_id];
            if f.has_fallback.get() && self.by_name.get(&f.name) == Some(&dropped_id) {
                self.by_name.remove(&f.name);
                self.forget_dependents(&f.name);
                self.defs_generation.set(self.defs_generation.get() + 1);
                self.retired_auto.push(f.name.clone());
                retired.push(dropped_id);
            }
        }
        for retired_id in retired {
            self.invalidate_callers_because(
                retired_id,
                "was retired after one of its own callees changed",
                keep,
            );
        }
    }

    /// Take the auto-typed functions retired since the last call, callees
    /// before callers (see [`Jit::retired_auto`]).
    pub fn take_retired_auto(&mut self) -> Vec<String> {
        std::mem::take(&mut self.retired_auto)
    }

    /// `name`'s live binding is now an auto-typed membrane with a dynamic
    /// fallback (see [`TypedFn::has_fallback`]).
    pub fn mark_fallback(&mut self, name: &str) {
        if let Some(&id) = self.by_name.get(name) {
            self.funcs[id].has_fallback.set(true);
        }
    }

    /// Recompile every function whose compiled editions previously spliced
    /// `id`'s body in via Core-level inlining (jit/core-loops): after `id` is
    /// redefined, or its body is dropped, such a dependent's cached editions
    /// embed a now-stale copy of `id`'s *old* core, so they must be rebuilt against the new one — or
    /// simply stop inlining `id`, if it no longer qualifies (recursive, too
    /// big, ...). Cheap in practice: only functions that actually inlined
    /// `id` are recompiled, and single-level inlining means this never
    /// cascades transitively (a function that inlined a caller of `id`, but
    /// not `id` itself, kept an ordinary — still-correct — call to `id`).
    fn recompile_inline_dependents(&self, id: usize) {
        let funcs: Vec<Rc<TypedFn>> = self.funcs.to_vec();
        for f in &funcs {
            if f.id != id && f.core.borrow().is_some() && f.inlined_from.borrow().contains(&id) {
                f.deoptimize();
                self.compile(f, &funcs);
            }
        }
    }

    /// `name` was redefined as a plain (dynamic) function that does not type:
    /// take its typed edition out of service. Without this, typed callers
    /// compiled against it keep running the old body by id, so a redefinition
    /// silently does not take effect for them. Each such caller is dropped
    /// exactly as a signature change drops it (§3.5): an auto-typed caller
    /// declines to its dynamic closure, which calls the new definition, and a
    /// strict one errors naming the redefined callee. The name is unbound, so
    /// later typed definitions see it as the dynamic function it now is.
    ///
    /// A bare `declare-typed` placeholder (no body yet) is left alone: a
    /// forward declaration is a promise about a definition still to come.
    /// Returns whether a typed edition was retired.
    pub fn retire(&mut self, name: &str) -> bool {
        let Some(&id) = self.by_name.get(name) else {
            return false;
        };
        let f = self.funcs[id].clone();
        if f.core.borrow().is_none() {
            return false;
        }
        self.invalidate_callers_because(id, "was redefined as an untyped function", None);
        *f.stale.borrow_mut() = Some(format!("`{name}` was redefined as an untyped function"));
        *f.core.borrow_mut() = None;
        f.deoptimize();
        self.recompile_inline_dependents(id);
        self.by_name.remove(name);
        self.forget_dependents(name);
        self.defs_generation.set(self.defs_generation.get() + 1);
        true
    }

    /// `name`'s global binding was replaced by `def`/`setq`/`set` (#673):
    /// unbind the name from its typed edition and drop every typed caller
    /// compiled against it (as [`Self::retire`] does), but leave the edition
    /// itself compiled and callable *by id*. The old function value may still
    /// be live, captured by the very form that rebound the name (a `trace`
    /// wrapper, `defrecord`'s invariant-checking constructor), and it must
    /// keep running the body it was created with, exactly as a captured
    /// interpreted lambda would. Returns whether there was an edition.
    pub fn detach(&mut self, name: &str) -> bool {
        let Some(&id) = self.by_name.get(name) else {
            return false;
        };
        if self.funcs[id].core.borrow().is_none() {
            return false;
        }
        self.invalidate_callers_because(id, "was rebound", None);
        self.by_name.remove(name);
        self.forget_dependents(name);
        self.defs_generation.set(self.defs_generation.get() + 1);
        true
    }

    /// Forward-declare a signature so mutually-recursive functions can reference
    /// each other before their bodies exist.
    pub fn declare(&mut self, name: &str, params: &[(&str, Ty)], ret: Ty) -> usize {
        let params = params
            .iter()
            .map(|(n, t)| ((*n).to_string(), t.clone()))
            .collect();
        self.intern_declaration(name, params, ret)
    }

    /// Register a declared signature. When it differs from the one that `name` was
    /// defined with, the body is gone: the function is only declared until it is
    /// defined again, and its callers are stale.
    fn intern_declaration(&mut self, name: &str, params: Vec<(String, Ty)>, ret: Ty) -> usize {
        let prior = self.signature_snapshot(name);
        let changed = prior.is_some_and(|old| !same_types(&old, &params, &ret));
        let (id, _) = self.intern(name, params, ret);
        // `declare-typed` binds the name to a strict membrane.
        self.funcs[id].has_fallback.set(false);
        if changed {
            let f = &self.funcs[id];
            *f.core.borrow_mut() = None;
            *f.stale.borrow_mut() = None;
            f.deoptimize();
            self.recompile_inline_dependents(id);
            self.invalidate_callers(id, None);
        }
        id
    }

    /// Forward-declare from a `(declare-typed (name ret) ((arg ty)...))` form.
    /// Returns the (uppercased) name.
    pub fn declare_form(&mut self, form: &LispVal) -> Result<String, String> {
        let items = list_to_vec(form);
        match items.first() {
            Some(LispVal::Symbol(s)) if s.borrow().name == "DECLARE-TYPED" => {}
            _ => return Err("expected a (declare-typed ...) form".to_string()),
        }
        if items.len() != 3 {
            return Err("declare-typed: (declare-typed (name ret) ((arg ty)...))".to_string());
        }
        // A forward declaration has no body to infer from, so its types must be
        // concrete — reject a bare `array` (unpinned element) here.
        let mut infer = Infer::new();
        let (name, ret, params) = parse_signature(&items, &mut infer, &self.structs)?;
        if infer.resolve(&ret).is_err() || params.iter().any(|(_, t)| infer.resolve(t).is_err()) {
            return Err(format!(
                "{name}: a declaration needs concrete types; pin array elements as `(array T)`"
            ));
        }
        self.intern_declaration(&name, params, ret);
        Ok(name)
    }

    /// The (parameter types, return type) of a registered function.
    pub fn signature(&self, name: &str) -> Option<(Vec<Ty>, Ty)> {
        let id = self.id(name)?;
        let f = &self.funcs[id];
        let ptys = f.params.borrow().iter().map(|(_, t)| t.clone()).collect();
        Some((ptys, f.ret.borrow().clone()))
    }

    /// [`Self::signature`] by registry id: still answers for an edition
    /// [`Self::detach`]ed from its name.
    /// Whether the function `id` has a body to run, or the error that a call of
    /// it gives.
    pub(crate) fn callable(&self, id: usize) -> Result<(), String> {
        match self.funcs.get(id) {
            Some(f) if f.is_defined() => Ok(()),
            Some(f) => Err(f.undefined_message()),
            None => Err(format!("unknown function id {id}")),
        }
    }

    /// Which parameters of the function `id` its body may write through.
    pub(crate) fn may_mutate(&self, id: usize) -> Vec<bool> {
        self.funcs
            .get(id)
            .map(|f| f.may_mutate.borrow().clone())
            .unwrap_or_default()
    }

    /// The `(make-array n)` forms of the body that defined `id` (see
    /// [`TypedFn::new_arrays`]). They are given out once.
    pub(crate) fn new_arrays(&self, id: usize) -> Vec<(usize, Ty)> {
        self.funcs
            .get(id)
            .map(|f| f.new_arrays.take())
            .unwrap_or_default()
    }

    pub fn signature_by_id(&self, id: usize) -> Option<(Vec<Ty>, Ty)> {
        let f = self.funcs.get(id)?;
        let ptys = f.params.borrow().iter().map(|(_, t)| t.clone()).collect();
        Some((ptys, f.ret.borrow().clone()))
    }

    pub fn named_signature(&self, name: &str) -> Option<(Vec<(String, Ty)>, Ty)> {
        let id = self.id(name)?;
        let f = &self.funcs[id];
        Some((f.params.borrow().clone(), f.ret.borrow().clone()))
    }

    /// The execution tier a registered typed function will actually run on
    /// (the `compiled-p` introspection builtin): `Some(Tier::Native)` when a
    /// Cranelift edition exists, `Some(Tier::Closure)` when only the portable
    /// closure edition does, `None` if `name` is not a defined typed function
    /// (unregistered, or a forward `declare-typed` never given a body).
    pub fn tier(&self, name: &str) -> Option<Tier> {
        self.finish_deferred();
        let id = self.id(name)?;
        let f = &self.funcs[id];
        if !f.is_defined() {
            return None;
        }
        #[cfg(feature = "jit")]
        {
            if f.has_native() {
                return Some(Tier::Native);
            }
        }
        if f.is_compiled() {
            Some(Tier::Closure)
        } else {
            None
        }
    }

    /// Extract a raw native entry point for a NATIVE leaf `defun*` kernel
    /// (issue #424): a [`NativeFnHandle`](super::entry::NativeFnHandle) that
    /// calls the JIT-compiled machine code directly, with no boxing, no membrane
    /// type-conversion, and no dispatch, for per-sample host hot loops.
    ///
    /// The handle pins the *specific* native edition current at extraction time
    /// (an `Arc` snapshot): a later redefinition neither invalidates nor
    /// redirects it — it keeps running the snapshot, and the host re-extracts
    /// when it cares (compare [`NativeFnHandle::generation`](super::entry::NativeFnHandle::generation)
    /// against [`Jit::generation`]). This is what makes the raw pointer safe to
    /// hold across redefinition.
    ///
    /// Extraction fails (with a message naming the reason) when:
    /// - `name` is not a defined typed function;
    /// - any parameter or the return type is not a raw scalar
    ///   (`int64`/`float64`/`bool`) — compound and boxed types cannot cross a
    ///   raw entry;
    /// - the function has no native edition (it runs on the closure tier);
    /// - the function is **not a leaf**: its compiled body still contains a
    ///   cross-function call (the error names the callees). Only leaf kernels
    ///   are extractable in v1 — a leaf's native code never touches the entry
    ///   cells, the trampoline, or the pending-tail machinery, so it runs with
    ///   only a per-call [`Ctx`] for flags/arena/error reporting and is safe to
    ///   call from any thread. A small callee often inlines away automatically,
    ///   turning a call-graph into a leaf; if not, shrink or restructure it.
    #[cfg(feature = "jit")]
    pub fn native_entry(&self, name: &str) -> Result<super::entry::NativeFnHandle, String> {
        self.finish_deferred();
        let id = self
            .id(name)
            .ok_or_else(|| format!("native-entry: no typed function named `{name}`"))?;
        let f = &self.funcs[id];
        if !f.is_defined() {
            return Err(format!(
                "native-entry: `{}` is declared but not defined",
                f.name
            ));
        }

        // Signature must be all raw scalars (int64/float64/bool) — the shape a
        // raw entry point can pass and return without boxing.
        let mut ptys = Vec::with_capacity(f.params.borrow().len());
        for (pname, ty) in f.params.borrow().iter() {
            let nt = super::entry::NativeTy::from_ty(ty).ok_or_else(|| {
                format!(
                    "native-entry: `{}` parameter `{}` has type `{}`, which is not a raw scalar (int64/float64/bool); only scalar leaf kernels can be extracted",
                    f.name,
                    pname,
                    ty_name(ty)
                )
            })?;
            ptys.push(nt);
        }
        let ret = super::entry::NativeTy::from_ty(&f.ret.borrow()).ok_or_else(|| {
            format!(
                "native-entry: `{}` returns `{}`, which is not a raw scalar (int64/float64/bool); only scalar leaf kernels can be extracted",
                f.name,
                ty_name(&f.ret.borrow())
            )
        })?;

        // A native edition must exist (a closure-tier function has none).
        let edition = f.native.borrow().clone().ok_or_else(|| {
            format!(
                "native-entry: `{}` has no native edition (it runs on the closure tier); only NATIVE-tier defun* kernels can be extracted",
                f.name
            )
        })?;

        // Leaf restriction (v1): reject anything whose compiled body still
        // performs a cross-function call, naming the callees.
        let residual = f.native_residual_calls(&self.funcs);
        if !residual.is_empty() {
            let names: Vec<String> = residual
                .iter()
                .map(|&cid| {
                    self.funcs
                        .get(cid)
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| format!("#{cid}"))
                })
                .collect();
            return Err(format!(
                "native-entry: `{}` is not a leaf kernel — its compiled code calls: {}. Only leaf kernels (no cross-function calls) can be extracted in v1; a small callee may inline automatically, so try shrinking it or restructuring `{}` not to call it",
                f.name,
                names.join(", "),
                f.name
            ));
        }

        Ok(super::entry::NativeFnHandle::new(
            f.name.clone(),
            edition,
            ptys,
            ret,
            f.generation.get(),
        ))
    }

    /// Type-check and (eagerly) compile a `(defun-typed ...)` form. Returns the
    /// stable function id.
    pub fn define(&mut self, form: &LispVal) -> Result<usize, String> {
        let items = list_to_vec(form);
        match items.first() {
            Some(LispVal::Symbol(s)) if s.borrow().name == "DEFUN-TYPED" => {}
            _ => return Err("expected a (defun-typed ...) form".to_string()),
        }
        if items.len() < 4 {
            return Err("defun-typed: (defun-typed (name ret) ((arg ty)...) body...)".to_string());
        }

        // One inference state spans signature parsing and the body, so an array
        // parameter's element type (a fresh variable from `parse_ty`) is unified
        // by `fetch`/`store` in the body and resolved into the stored signature.
        let mut infer = Infer::new();
        let (name, ret, params) = parse_signature(&items, &mut infer, &self.structs)?;
        let mut scope: Scope = params.clone();

        // Register the signature *before* elaborating the body so a function can
        // call itself (and any already-declared peer). The previous signature
        // is kept so a rejected redefinition can put it back.
        let prior = self.signature_snapshot(&name);
        let (id, arity_changed) = self.intern(&name, params.clone(), ret.clone());

        let mut max_slots = scope.len();
        let mut arrays = Vec::new();
        let elaborated = (|| -> Result<_, String> {
            let cx = Cx {
                declared: &self.declared,
                funcs: &self.funcs,
                by_name: &self.by_name,
                hosts: &self.hosts,
                structs: &self.structs,
                generics: &self.generics,
                protocols: &self.protocol_instances,
                protocol_dispatch: &self.protocol_dispatch,
                variants: &self.variants,
                infer: RefCell::new(infer),
                checking: false,
                resolver: None,
                derived: RefCell::new(HashMap::default()),
                assumptions: RefCell::new(HashMap::default()),
                avoid_gen: RefCell::new(Vec::new()),
                track: None,
                lists: true,
                nonempty: RefCell::new(Vec::new()),
                reassigned: RefCell::new(Vec::new()),
                new_arrays: RefCell::new(Vec::new()),
                attempts: RefCell::default(),
            };
            let (core, body_ty) = cx.elab_body(&items[3..], &mut scope, &mut max_slots)?;
            // The declared return type is a principal-type pin: the body's
            // inferred type must unify with it.
            if cx.unify(&body_ty, &ret).is_err() {
                return Err(format!(
                    "{name}: declared return {ret:?} but body has type {:?}",
                    cx.walk(&body_ty)
                ));
            }
            // Final resolve: drive the signature (params + return) to concrete
            // types, baking any inferred array element types. A still-ambiguous
            // type (e.g. an array param the body never indexes) is rejected here.
            let resolved_ret = cx
                .resolve(&ret)
                .map_err(|e| format!("{name} return type: {e}"))?;
            let mut resolved_params = Vec::with_capacity(params.len());
            for (pn, pt) in &params {
                let rt = cx
                    .resolve(pt)
                    .map_err(|e| format!("{name} parameter `{pn}`: {e}"))?;
                resolved_params.push((pn.clone(), rt));
            }
            cx.check_word_accesses()?;
            arrays = cx.resolved_arrays();
            Ok((core, resolved_params, resolved_ret))
        })();
        let (core, resolved_params, resolved_ret) = match elaborated {
            Ok(v) => v,
            Err(e) => {
                self.restore_signature(id, prior, arity_changed);
                return Err(e);
            }
        };

        self.commit_definition(
            id,
            prior,
            (core, resolved_params, resolved_ret),
            max_slots,
            true,
        );
        *self.funcs[id].new_arrays.borrow_mut() = arrays;
        Ok(id)
    }

    /// Install a successfully elaborated body into `id`, the slot
    /// [`Self::intern`] reserved (or reused) for it, and bring every other
    /// typed function in line with the redefinition. Shared by every path that
    /// defines a typed function from source (`defun-typed`, `defun*`, and HM
    /// firing under `defun`), so a redefinition is always an edition swap in
    /// the function's existing slot: callers compiled against `id` see the new
    /// body (docs/typed-jit-design.md §3.4) instead of the old one, and a
    /// `declare-typed` forward reference is filled in rather than shadowed.
    ///
    /// `prior` is the signature `id` had before `intern` overwrote it (`None`
    /// for a brand-new name). A changed signature invalidates direct callers
    /// (§3.5); otherwise only functions that inlined the old body are rebuilt.
    /// `strict` is false for a plain `defun`, which has its closure to fall back
    /// on.
    fn commit_definition(
        &mut self,
        id: usize,
        prior: Option<(Vec<(String, Ty)>, Ty)>,
        (core, resolved_params, resolved_ret): (Core, Vec<(String, Ty)>, Ty),
        max_slots: usize,
        strict: bool,
    ) {
        // Bake the resolved (concrete) signature so the membrane and callers see
        // monomorphic types, never variables.
        let f = self.funcs[id].clone();
        let signature_changed =
            prior.is_some_and(|old| !same_types(&old, &resolved_params, &resolved_ret));
        *f.params.borrow_mut() = resolved_params;
        *f.ret.borrow_mut() = resolved_ret;
        f.slots.set(max_slots);
        self.forget_dependents(&f.name);
        *f.core.borrow_mut() = Some(core);
        *f.stale.borrow_mut() = None;
        f.has_fallback.set(false);
        f.recompute_may_mutate();
        self.compile(&f, &self.funcs);
        // The callers were elaborated against the old signature.
        if signature_changed {
            self.invalidate_callers(id, strict.then_some(id));
        } else {
            // Only a function that had actually inlined this one's *old* body
            // needs to be rebuilt (jit/core-loops).
            self.recompile_inline_dependents(id);
        }
    }

    /// Undo a provisional [`Self::intern`] after a body was rejected: an
    /// existing (or forward-declared) function gets its old signature back,
    /// and a brand-new name is unbound again (its pushed slot is orphaned and
    /// never reached).
    fn abandon_definition(
        &mut self,
        name: &str,
        id: usize,
        prior: Option<(Vec<(String, Ty)>, Ty)>,
        arity_changed: bool,
    ) {
        if prior.is_some() {
            self.restore_signature(id, prior, arity_changed);
        } else {
            self.by_name.remove(name);
            self.forget_dependents(name);
            self.defs_generation.set(self.defs_generation.get() + 1);
        }
    }

    /// Install a typed function from a *prebuilt* core (no surface elaboration),
    /// used for generated struct accessors. Eagerly compiles like `define`.
    fn install(
        &mut self,
        name: &str,
        params: Vec<(String, Ty)>,
        ret: Ty,
        core: Core,
        slots: usize,
    ) -> usize {
        let prior = self.signature_snapshot(name);
        let signature_changed = prior.is_some_and(|old| !same_types(&old, &params, &ret));
        let (id, _) = self.intern(name, params, ret);
        let f = self.funcs[id].clone();
        f.slots.set(slots);
        *f.core.borrow_mut() = Some(core);
        f.has_fallback.set(false);
        f.recompute_may_mutate();
        self.compile(&f, &self.funcs);
        if signature_changed {
            self.invalidate_callers(id, None);
        } else {
            self.recompile_inline_dependents(id);
        }
        id
    }

    /// Attempt to type and compile an **un-annotated** function — HM firing
    /// invisibly under `defun` (#134 stretch goal). Every parameter starts as a
    /// fresh type variable; the body is elaborated under inference and the
    /// parameter + return types are resolved. It succeeds *only* if the whole
    /// body is a fully-inferable typed island (scalars/arrays/structs, arithmetic,
    /// and calls to already-typed functions) and every type resolves to a
    /// concrete monomorphic type. Anything outside the island — an untyped call,
    /// a `cons`, an ambiguous (polymorphic) numeric type — makes it fail, and the
    /// caller keeps the dynamic definition.
    ///
    /// On failure the registry is left exactly as it was (the provisional
    /// self-reference registration is rolled back), so this is a safe, silent,
    /// best-effort optimization.
    pub fn infer_untyped(
        &mut self,
        name: &str,
        params: &[String],
        body: &[LispVal],
    ) -> Result<usize, String> {
        self.infer_untyped_pinned(name, params, body, None)
    }

    /// [`Self::infer_untyped`] with the signature optionally PINNED (#512):
    /// `Some(pins)` seeds the parameter and return slots with the concrete
    /// types the checker already inferred (see [`mono_pins`]) instead of fresh
    /// variables. Codegen resolves operand types eagerly, left to right, so
    /// without pins a recursive call's still-unsolved return type (`fib`'s
    /// `(+ (fib ..) (fib ..))`) is "cannot infer operand type" even though the
    /// whole body pins it; the pins are exactly what `island-forms` hands the
    /// kernel via `declare-typed`. Codegen still elaborates the body strictly
    /// against them, so a pin the body does not honor is rejected, not trusted.
    fn infer_untyped_pinned(
        &mut self,
        name: &str,
        params: &[String],
        body: &[LispVal],
        pins: Option<&MonoPins>,
    ) -> Result<usize, String> {
        if body.is_empty() {
            return Err("empty body".to_string());
        }
        let mut infer = Infer::new()
            .with_structs(std::rc::Rc::new(self.structs.clone()))
            .with_generics(std::rc::Rc::new(self.generics.clone()));
        let (param_tys, ret_var) = seed_signature(&mut infer, params, pins);

        // Provisionally register under the name so a self-recursive call resolves
        // during elaboration. An existing (or `declare-typed`) function keeps its
        // slot, so callers already compiled against it see the new body; a
        // rejected body restores the old signature (`abandon_definition`).
        let prior = self.signature_snapshot(name);
        let (new_id, arity_changed) = self.intern(name, param_tys.clone(), ret_var.clone());

        let mut scope: Scope = param_tys.clone();
        let mut max_slots = scope.len();
        // (core, resolved params, resolved return) of a successful inference.
        type Inferred = (Core, Vec<(String, Ty)>, Ty);
        let outcome: Result<Inferred, String> = (|| {
            let cx = Cx {
                declared: &self.declared,
                funcs: &self.funcs,
                by_name: &self.by_name,
                hosts: &self.hosts,
                structs: &self.structs,
                generics: &self.generics,
                protocols: &self.protocol_instances,
                protocol_dispatch: &self.protocol_dispatch,
                variants: &self.variants,
                infer: RefCell::new(infer),
                checking: false,
                resolver: None,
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
            let (core, body_ty) = cx.elab_body(body, &mut scope, &mut max_slots)?;
            cx.unify(&body_ty, &ret_var)
                .map_err(|_| "return type mismatch".to_string())?;
            let resolved_ret = cx.resolve(&ret_var)?;
            let mut resolved_params = Vec::with_capacity(param_tys.len());
            for (pn, pt) in &param_tys {
                resolved_params.push((pn.clone(), cx.resolve(pt)?));
            }
            cx.check_word_accesses()?;
            Ok((core, resolved_params, resolved_ret))
        })();

        match outcome {
            Ok(inferred) => {
                self.commit_definition(new_id, prior, inferred, max_slots, false);
                Ok(new_id)
            }
            Err(e) => {
                self.abandon_definition(name, new_id, prior, arity_changed);
                Err(e)
            }
        }
    }

    /// The CODEGEN-path verdict for an un-annotated function WITHOUT
    /// installing anything: `Ok(())` when it would compile natively,
    /// `Err(reason)` with the concrete blocker otherwise. The dry-run twin
    /// of [`Self::infer_untyped`], powering `explain-compile`.
    ///
    /// `resolver` is the checker's lambda source: the checker runs first, and
    /// a monomorphic compileable scheme is pinned exactly as
    /// [`Self::analyze_untyped`] pins it, so the verdict is the one the
    /// install path would reach.
    pub fn compile_reason(
        &mut self,
        name: &str,
        params: &[String],
        body: &[LispVal],
        resolver: Option<super::elaboration::CalleeSource<'_>>,
    ) -> Result<(), String> {
        if body.is_empty() {
            return Err("empty body".to_string());
        }
        let pins = self
            .check_untyped_scheme(name, params, body, resolver)
            .ok()
            .and_then(|s| mono_pins(&s));
        let mut infer = Infer::new()
            .with_structs(std::rc::Rc::new(self.structs.clone()))
            .with_generics(std::rc::Rc::new(self.generics.clone()));
        let (param_tys, ret_var) = seed_signature(&mut infer, params, pins.as_ref());
        let new_id = self.funcs.len();
        self.funcs.push(Rc::new(TypedFn::placeholder(
            new_id,
            name.to_string(),
            param_tys.clone(),
            ret_var.clone(),
        )));
        self.defs_generation.set(self.defs_generation.get() + 1);
        let prev = self.by_name.insert(name.to_string(), new_id);
        let mut scope: Scope = param_tys.clone();
        let mut max_slots = scope.len();
        let outcome: Result<(), String> = (|| {
            let cx = Cx {
                declared: &self.declared,
                funcs: &self.funcs,
                by_name: &self.by_name,
                hosts: &self.hosts,
                structs: &self.structs,
                generics: &self.generics,
                protocols: &self.protocol_instances,
                protocol_dispatch: &self.protocol_dispatch,
                variants: &self.variants,
                infer: RefCell::new(infer),
                checking: false,
                resolver: None,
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
            let (_core, body_ty) = cx.elab_body(body, &mut scope, &mut max_slots)?;
            cx.unify(&body_ty, &ret_var)
                .map_err(|_| "return type mismatch".to_string())?;
            cx.resolve(&ret_var)?;
            for (_, pt) in &param_tys {
                cx.resolve(pt)?;
            }
            cx.check_word_accesses()?;
            Ok(())
        })();
        // ALWAYS roll back — explanation is side-effect-free.
        match prev {
            Some(p) => {
                self.by_name.insert(name.to_string(), p);
            }
            None => {
                self.by_name.remove(name);
            }
        }
        outcome
    }

    /// Like [`Self::infer_untyped`] but accepts **partial type hints** per param and
    /// for the return type. `Some(ty)` pins the slot to that type; `None` inserts
    /// a fresh inference variable. This is the compilation back-end for `defun*`.
    ///
    /// Returns `(id, sig_string)` on success, where `sig_string` is the resolved
    /// full signature (params + return) formatted as surface-syntax text, so the
    /// caller can emit a note when types were inferred. Rolls back on failure.
    ///
    /// An unspecified slot is first filled from the checker's scheme when that
    /// is monomorphic and compileable ([`mono_pins`], #512) — `resolver` is the
    /// checker's lambda source — and only otherwise left a fresh variable.
    pub fn define_partial(
        &mut self,
        name: &str,
        params: &[(String, Option<Ty>)],
        ret_hint: Option<Ty>,
        body: &[LispVal],
        resolver: Option<super::elaboration::CalleeSource<'_>>,
    ) -> Result<(usize, String), String> {
        if body.is_empty() {
            return Err("empty body".to_string());
        }
        let unspecified = params.iter().any(|(_, t)| t.is_none()) || ret_hint.is_none();
        let pins = if unspecified {
            let names: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();
            self.check_untyped_scheme(name, &names, body, resolver)
                .ok()
                .and_then(|s| mono_pins(&s))
                .filter(|(ps, _)| ps.len() == params.len())
                // They were inferred without the annotations, so they say
                // nothing about a definition whose annotations differ.
                .filter(|(ps, r)| {
                    let agrees = |t: &Ty, hint: &Option<Ty>| hint.as_ref().is_none_or(|h| h == t);
                    agrees(r, &ret_hint) && ps.iter().zip(params).all(|(t, (_, h))| agrees(t, h))
                })
        } else {
            None
        };
        let mut infer = Infer::new();
        // Pin specified slots; then the checker's pins; fresh var otherwise.
        let param_tys: Vec<(String, Ty)> = params
            .iter()
            .enumerate()
            .map(|(i, (n, opt))| {
                let ty = opt
                    .clone()
                    .or_else(|| pins.as_ref().map(|(ps, _)| ps[i].clone()))
                    .unwrap_or_else(|| infer.fresh());
                (n.clone(), ty)
            })
            .collect();
        let ret_var = ret_hint
            .or_else(|| pins.map(|(_, r)| r))
            .unwrap_or_else(|| infer.fresh());

        // Same slot discipline as `infer_untyped_pinned`: reuse an existing or
        // forward-declared function's id so its callers see the new body.
        let prior = self.signature_snapshot(name);
        let (new_id, arity_changed) = self.intern(name, param_tys.clone(), ret_var.clone());

        let mut scope: Scope = param_tys.clone();
        let mut max_slots = scope.len();
        type Inferred = (Core, Vec<(String, Ty)>, Ty);
        let outcome: Result<Inferred, String> = (|| {
            let cx = Cx {
                declared: &self.declared,
                funcs: &self.funcs,
                by_name: &self.by_name,
                hosts: &self.hosts,
                structs: &self.structs,
                generics: &self.generics,
                protocols: &self.protocol_instances,
                protocol_dispatch: &self.protocol_dispatch,
                variants: &self.variants,
                infer: RefCell::new(infer),
                checking: false,
                resolver: None,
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
            let (core, body_ty) = cx.elab_body(body, &mut scope, &mut max_slots)?;
            cx.unify(&body_ty, &ret_var)
                .map_err(|_| "return type mismatch".to_string())?;
            let resolved_ret = cx.resolve(&ret_var)?;
            let mut resolved_params = Vec::with_capacity(param_tys.len());
            for (pn, pt) in &param_tys {
                resolved_params.push((pn.clone(), cx.resolve(pt)?));
            }
            cx.check_word_accesses()?;
            Ok((core, resolved_params, resolved_ret))
        })();

        match outcome {
            Ok((core, resolved_params, resolved_ret)) => {
                let sig = resolved_params
                    .iter()
                    .map(|(n, t)| format!("({n} {})", ty_name(t)))
                    .collect::<Vec<_>>()
                    .join(" ");
                let sig_str = format!("{sig} -> {}", ty_name(&resolved_ret));
                self.commit_definition(
                    new_id,
                    prior,
                    (core, resolved_params, resolved_ret),
                    max_slots,
                    true,
                );
                Ok((new_id, sig_str))
            }
            Err(e) => {
                self.abandon_definition(name, new_id, prior, arity_changed);
                Err(e)
            }
        }
    }

    /// **Type-check** an un-annotated function without compiling it (#162) — the
    /// non-compiled checker. Runs full HM inference (checker mode: lists, pairs,
    /// symbols, strings, and a gradual `Any` at the operative/untyped frontier)
    /// and returns the function's generalized type as a printable scheme, or a
    /// type error. Catches software type errors even when the type is *not*
    /// compileable. Installs nothing and leaves the registry untouched (the
    /// provisional self-reference is rolled back).
    pub fn check_untyped(
        &mut self,
        name: &str,
        params: &[String],
        body: &[LispVal],
        resolver: Option<super::elaboration::CalleeSource<'_>>,
    ) -> Result<String, String> {
        self.check_untyped_scheme(name, params, body, resolver)
            .map(|s| infer::scheme_name(&s))
    }

    /// [`Self::check_untyped`]'s generalized scheme, unrendered.
    fn check_untyped_scheme(
        &mut self,
        name: &str,
        params: &[String],
        body: &[LispVal],
        resolver: Option<super::elaboration::CalleeSource<'_>>,
    ) -> Result<infer::Scheme, String> {
        if body.is_empty() {
            return Err("empty body".to_string());
        }
        let mut infer = Infer::checking(&self.variants, &self.generics);
        let param_tys: Vec<(String, Ty)> =
            params.iter().map(|p| (p.clone(), infer.fresh())).collect();
        let ret_var = infer.fresh();

        // Provisional self-reference so recursive calls type against this function
        // (rolled back unconditionally — the checker never installs anything).
        let new_id = self.funcs.len();
        self.funcs.push(Rc::new(TypedFn::placeholder(
            new_id,
            name.to_string(),
            param_tys.clone(),
            ret_var.clone(),
        )));
        self.defs_generation.set(self.defs_generation.get() + 1);
        let prev = self.by_name.insert(name.to_string(), new_id);

        let outcome: Result<infer::Scheme, String> = (|| {
            // This function's own in-flight variables seed `avoid_gen` so a
            // callee checked on demand (via `resolver`) never quantifies them.
            let own_vars: Vec<u32> = param_tys
                .iter()
                .map(|(_, t)| t)
                .chain(std::iter::once(&ret_var))
                .filter_map(|t| match t {
                    Ty::Var(v) => Some(*v),
                    _ => None,
                })
                .collect();
            let cx = Cx {
                declared: &self.declared,
                funcs: &self.funcs,
                by_name: &self.by_name,
                hosts: &self.hosts,
                structs: &self.structs,
                generics: &self.generics,
                protocols: &self.protocol_instances,
                protocol_dispatch: &self.protocol_dispatch,
                variants: &self.variants,
                infer: RefCell::new(infer),
                checking: true,
                resolver,
                derived: RefCell::new(HashMap::default()),
                assumptions: RefCell::new(HashMap::default()),
                avoid_gen: RefCell::new(own_vars),
                track: (!super::elaboration::scheme_cache_off()).then(|| {
                    super::elaboration::DeriveTrack::new(
                        &self.scheme_cache,
                        self.world_gen.get(),
                        name,
                        new_id,
                    )
                }),
                lists: false,
                nonempty: RefCell::new(Vec::new()),
                reassigned: RefCell::new(Vec::new()),
                new_arrays: RefCell::new(Vec::new()),
                attempts: RefCell::default(),
            };
            let body_ty = cx.with_widen_policies(name, || {
                let body_ty = cx.elab_function_body(name, &param_tys, body)?;
                // A gradual `any` body is an `any` return (#505): `unify(any, ret)`
                // leaves `ret` free, and generalizing it would claim `∀a. … -> a`.
                if matches!(cx.walk(&body_ty), Ty::Any) {
                    if let Ty::Var(id) = &ret_var {
                        cx.infer.borrow_mut().force_any(*id);
                    }
                } else {
                    cx.unify(&body_ty, &ret_var)
                        .map_err(|_| "return type mismatch across branches".to_string())?;
                }
                Ok(body_ty)
            })?;
            let inf = cx.infer.borrow();
            let arrow = Ty::Fn(
                param_tys.iter().map(|(_, t)| inf.zonk(t)).collect(),
                Box::new(inf.zonk(&body_ty)),
            );
            Ok(inf.generalize(&arrow))
        })();

        // Always roll back — checking is side-effect-free.
        match prev {
            Some(p) => {
                self.by_name.insert(name.to_string(), p);
            }
            None => {
                self.by_name.remove(name);
            }
        }
        outcome
    }

    /// One-pass analysis of an un-annotated function (#162 stage 4): run the
    /// **checker** first (so a genuine type error is reported even when nothing
    /// compiles), then gate native codegen on compileability. The two pipelines
    /// are intentionally separate — the checker is permissive (gradual `Any`,
    /// lists), the compiler is strict (compileable monomorphic types only) — so a
    /// function can be *checked* without being *compiled*.
    pub fn analyze_untyped(
        &mut self,
        name: &str,
        params: &[String],
        body: &[LispVal],
        resolver: Option<super::elaboration::CalleeSource<'_>>,
    ) -> Analysis {
        match self.check_untyped_scheme(name, params, body, resolver) {
            Err(e) => Analysis::TypeError(e),
            Ok(scheme) => {
                let pins = mono_pins(&scheme);
                let rendered = infer::scheme_name(&scheme);
                if self
                    .infer_untyped_pinned(name, params, body, pins.as_ref())
                    .is_ok()
                {
                    Analysis::Native(rendered)
                } else if array_specializable(&scheme) {
                    Analysis::Specializable(rendered)
                } else {
                    Analysis::Checked(rendered)
                }
            }
        }
    }

    /// Type-check a **single expression** without wrapping it in a function.
    /// Elaborates `expr` in checker mode with an empty scope and returns its
    /// inferred type as a human-readable string (e.g. `"int64"`, `"float64"`,
    /// `"(forall (a) (list a))"`) or an error. Used by `(check-type <expr>)`.
    pub fn check_expr(
        &mut self,
        expr: &LispVal,
        resolver: Option<super::elaboration::CalleeSource<'_>>,
    ) -> Result<String, String> {
        let infer = Infer::checking(&self.variants, &self.generics)
            .with_structs(std::rc::Rc::new(self.structs.clone()));
        let mut scope = Scope::new();
        let mut max_slots = 0;
        let cx = Cx {
            declared: &self.declared,
            funcs: &self.funcs,
            by_name: &self.by_name,
            hosts: &self.hosts,
            structs: &self.structs,
            generics: &self.generics,
            protocols: &self.protocol_instances,
            protocol_dispatch: &self.protocol_dispatch,
            variants: &self.variants,
            infer: RefCell::new(infer),
            checking: true,
            resolver,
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
        let (_, ty) = cx.elab_body(std::slice::from_ref(expr), &mut scope, &mut max_slots)?;
        let resolved = cx.infer.borrow().zonk(&ty);
        let scheme = cx.infer.borrow().generalize(&resolved);
        Ok(super::infer::scheme_name(&scheme))
    }

    /// Define a typed struct from `(defstruct-typed Name (field type)...)`.
    /// Registers the struct type (usable in `defun-typed` signatures) and
    /// generates its accessor functions over the [`Core`] struct ops:
    /// `make-NAME`, `NAME-FIELD` (getter), `set-NAME-FIELD` (setter). Returns the
    /// generated (uppercased) function names so the caller can install membrane
    /// entries. Fields are laid out as a flat one-word-per-field buffer.
    pub fn define_struct(&mut self, form: &LispVal) -> Result<Vec<String>, String> {
        self.touch();
        let items = list_to_vec(form);
        match items.first() {
            Some(LispVal::Symbol(s)) if s.borrow().name == "DEFSTRUCT-TYPED" => {}
            _ => return Err("expected a (defstruct-typed ...) form".to_string()),
        }
        if items.len() < 2 {
            return Err("defstruct-typed: (defstruct-typed Name (field type)...)".to_string());
        }
        let name = match &items[1] {
            LispVal::Symbol(s) => s.borrow().name.clone(),
            _ => return Err("defstruct-typed: struct name must be a symbol".to_string()),
        };
        // Field types must be concrete (a struct's layout is fixed); arrays may
        // pin or be elided, but an elided element here has nothing to infer it.
        let mut infer = Infer::new();
        let mut fields: Vec<(String, Ty)> = Vec::new();
        for f in &items[2..] {
            let parts = list_to_vec(f);
            match parts.as_slice() {
                [LispVal::Symbol(fname), fty] => {
                    let ty = parse_ty(fty, &mut infer, &self.structs)?;
                    let ty = infer.resolve(&ty).map_err(|_| {
                        format!(
                            "struct `{name}` field `{}` needs a concrete type",
                            fname.borrow().name
                        )
                    })?;
                    fields.push((fname.borrow().name.clone(), ty));
                }
                _ => return Err("each field must be (field-name type)".to_string()),
            }
        }
        if fields.is_empty() {
            return Err(format!("struct `{name}` must have at least one field"));
        }
        // Before anything is registered: an accessor in the registry answers
        // for its name in compiled callers, whatever the global holds (#783).
        for (field, _) in &fields {
            let accessor = format!("{name}-{field}");
            if crate::environment::fence_refuses(&accessor) {
                return Err(format!(
                    "struct `{name}`: accessor {accessor} is locked inside a fence"
                ));
            }
        }

        let def = Rc::new(StructDef {
            name: name.clone(),
            fields: fields.clone(),
        });
        self.structs.insert(name.clone(), def.clone());
        let struct_ty = Ty::Struct(def);

        let mut generated = Vec::new();

        // Constructor: make-NAME : (f0 .. fn) -> NAME.
        let ctor = format!("MAKE-{name}");
        let ctor_core = Core::StructNew((0..fields.len()).map(Core::Var).collect());
        self.install(
            &ctor,
            fields.clone(),
            struct_ty.clone(),
            ctor_core,
            fields.len(),
        );
        generated.push(ctor);

        // Per-field getter NAME-FIELD and setter set-NAME-FIELD.
        for (i, (fname, fty)) in fields.iter().enumerate() {
            let getter = format!("{name}-{fname}");
            self.install(
                &getter,
                vec![("SELF".to_string(), struct_ty.clone())],
                fty.clone(),
                Core::FieldGet(Box::new(Core::Var(0)), i),
                1,
            );
            generated.push(getter);

            let setter = format!("SET-{name}-{fname}");
            self.install(
                &setter,
                vec![
                    ("SELF".to_string(), struct_ty.clone()),
                    ("V".to_string(), fty.clone()),
                ],
                fty.clone(),
                Core::FieldSet(Box::new(Core::Var(0)), i, Box::new(Core::Var(1))),
                2,
            );
            generated.push(setter);
        }
        Ok(generated)
    }

    /// Record a registry mutation: cached derived schemes (#702) from before
    /// it are no longer trusted.
    fn touch(&self) {
        self.world_gen.set(self.world_gen.get() + 1);
        self.scheme_cache.borrow_mut().clear();
    }

    /// What the checker reads for the callee `name` is changing — its typed
    /// signature, declared scheme, protocol instances or dispatch position:
    /// drop every cached derivation (#702) that read `name`, by any route.
    /// Narrower than [`Self::touch`], which drops every entry.
    fn forget_dependents(&self, name: &str) {
        self.scheme_cache.borrow_mut().forget(name);
    }

    /// Current definitions generation — see the field docs.
    pub fn defs_generation(&self) -> u64 {
        self.defs_generation.get()
    }

    pub fn id(&self, name: &str) -> Option<usize> {
        // Names are case-normalized to uppercase (matching the reader), so
        // callers may use either case.
        self.by_name.get(&name.to_uppercase()).copied()
    }

    /// The (uppercased) name of the function with the given id.
    pub fn name_of(&self, id: usize) -> Option<String> {
        self.funcs.get(id).map(|f| f.name.clone())
    }
    pub fn get(&self, name: &str) -> Option<&Rc<TypedFn>> {
        self.id(name).map(|i| &self.funcs[i])
    }

    pub(super) fn ctx(&self) -> Ctx<'_> {
        // One counter across the boundary (#820): a compiled function
        // entered from the interpreter starts at the interpreter's pending
        // call count plus one for the entered function, and the gate is a
        // value of that depth, not a number of further calls.
        let start = crate::evaluator::core::pending_calls() + 1;
        // Native targets: ONE limit shared with the tree-walker (#820 part
        // 3) — typed_call_depth_limit() reads the interpreter's own cell, so
        // --max-depth, set-eval-depth-limit! and the Rust setters move both
        // tiers together. wasm32 keeps the tiers' separate limits (500 /
        // 200), so the compiled tier is given its own budget BEYOND the entry
        // depth: at least what it had before #820 part 2 sealed the counter
        // across the boundary, where a compiled call below ~200 interpreted
        // calls could make no non-tail call at all.
        #[cfg(not(target_arch = "wasm32"))]
        let max_depth = typed_call_depth_limit();
        #[cfg(target_arch = "wasm32")]
        let max_depth = start.saturating_add(typed_call_depth_limit());
        // The root call is not guarded by Ctx::enter_call (invoke runs the
        // body directly), so refuse it here when the entered function's own
        // unit would already exceed the limit: mark the context aborted with
        // the recursion-limit error and invoke_once stops before running any
        // body, which makes the 50,000 / 50,001 boundary exact at the
        // interpreted->compiled crossing too. On wasm32 max_depth >= start
        // always, so this never fires there.
        let root_refused = start > max_depth;
        let ctx = Ctx {
            funcs: &self.funcs,
            arena: RefCell::new(Vec::new()),
            arena_live: Cell::new(0),
            arena_peak: Cell::new(0),
            arena_len: Cell::new(0),
            pending_tail: RefCell::new(None),
            pending_flag: Cell::new(0),
            overflow: Cell::new(false),
            div_by_zero: Cell::new(false),
            depth: Cell::new(start),
            max_depth,
            call_gate: Cell::new(super::runtime::entry_gate(max_depth, start)),
            start,
            pending_error: RefCell::new(None),
            boxed: RefCell::new(Vec::new()),
            lists: super::runtime::ListSideCell::new(),
            structs: super::runtime::StructSideCell::new(),
            struct_origins: Cell::new(false),
            cell_top: Cell::new(0),
            cell_end: Cell::new(0),
            metered: crate::evaluator::core::kernel_fuel_remaining().is_some(),
            fuel_out: Cell::new(false),
            aborted: Cell::new(false),
            #[cfg(feature = "jit")]
            sealed: None,
        };
        if root_refused {
            ctx.set_pending_error(crate::evaluator::core::depth_limit_message(max_depth));
            ctx.aborted.set(true);
            ctx.call_gate.set(0);
        }
        ctx
    }

    /// Call a function by name with boxed [`Value`]s; type-checks the arguments
    /// against the signature and re-boxes the result. This is the public membrane.
    pub fn call(&self, name: &str, args: &[Value]) -> Result<Value, String> {
        Ok(self.call_inner(name, args)?.0)
    }

    /// Call by pre-resolved id (see [`Jit::id`]) with an allocation-free fast
    /// path for all-scalar signatures — the "Call Me Maybe" membrane rung
    /// (issue #427). [`Jit::call`] pays a name-hash lookup, three heap
    /// allocations (`words`, per-arg `Ty` clones, and the write-back vector —
    /// built even when every parameter is a by-value scalar that cannot be
    /// mutated), and a return-`Ty` clone on every call; for a one-float
    /// NATIVE callee that bookkeeping was ~185 ns against an 11 ns raw entry.
    /// Here scalar calls run with a stack word buffer, borrowed types, and no
    /// write-back machinery. Anything non-scalar (or with more than
    /// [`Self::FAST_ARGS`] parameters) falls back to the full membrane,
    /// preserving exact array-write-back semantics.
    ///
    /// The id stays valid across redefinition (ids are stable); arity/type
    /// validation happens against the LIVE signature on every call, so a
    /// handle held across a redefinition behaves exactly like calling by
    /// name.
    pub fn call_by_id(&self, id: usize, args: &[Value]) -> Result<Value, String> {
        self.finish_deferred();
        let f = self
            .funcs
            .get(id)
            .ok_or_else(|| format!("unknown typed function id {id}"))?;
        if !f.is_defined() {
            return Err(f.undefined_message());
        }
        {
            let params = f.params.borrow();
            if args.len() != params.len() {
                return Err(crate::arity_message(
                    &f.name,
                    params.len(),
                    false,
                    args.len(),
                ));
            }
            let all_scalar = args.len() <= Self::FAST_ARGS
                && params.iter().all(|(_, t)| {
                    matches!(
                        t,
                        Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Bool | Ty::Char | Ty::Sized(_)
                    )
                });
            if all_scalar {
                let ctx = self.ctx();
                let mut words = [0u64; Self::FAST_ARGS];
                for (i, (a, (_, ty))) in args.iter().zip(params.iter()).enumerate() {
                    words[i] = a.to_word(ty, &ctx)?;
                }
                let ret = f.ret.borrow();
                drop(params);
                let w = f.invoke(&words[..args.len()], &ctx);
                publish_arena_peak(ctx.arena_peak.get());
                if let Some(msg) = ctx.pending_error.borrow_mut().take() {
                    return Err(msg);
                }
                return Ok(Value::from_word(w, &ret, &ctx));
            }
        }
        // Compound signature: the full membrane (write-back and all).
        let name = f.name.clone();
        Ok(self.call_inner(&name, args)?.0)
    }

    /// Value-free sibling of [`Jit::call_by_id`] (issue #427): arguments and
    /// result are raw machine words (an `int64` as its own word, a `float64`
    /// via `f64::to_bits`, a `float32` as `f32::to_bits() as u64`, a `bool`
    /// as `0`/`1`), so no `Value` is built or matched on either side. Only
    /// all-scalar signatures (at most [`Self::FAST_ARGS`] parameters) are
    /// accepted; anything else is an `Err` (use [`Jit::call_by_id`]).
    /// Arity, definedness and the live signature are checked on every call;
    /// integer overflow and division by zero are reported as `Err`, as the
    /// raw native entry's `last_error` does.
    pub fn call_by_id_words(&self, id: usize, args: &[u64]) -> Result<u64, String> {
        self.finish_deferred();
        let f = self
            .funcs
            .get(id)
            .ok_or_else(|| format!("unknown typed function id {id}"))?;
        if !f.is_defined() {
            return Err(f.undefined_message());
        }
        {
            let params = f.params.borrow();
            let raw = |t: &Ty| matches!(t, Ty::Int64 | Ty::Float64 | Ty::Float32 | Ty::Bool);
            if args.len() != params.len() {
                return Err(crate::arity_message(
                    &f.name,
                    params.len(),
                    false,
                    args.len(),
                ));
            }
            if args.len() > Self::FAST_ARGS
                || !params.iter().all(|(_, t)| raw(t))
                || !raw(&f.ret.borrow())
            {
                return Err(format!(
                    "{}: not an all-scalar signature; use the boxed call",
                    f.name
                ));
            }
        }
        let ctx = self.ctx();
        let w = f.invoke(args, &ctx);
        publish_arena_peak(ctx.arena_peak.get());
        if ctx.div_by_zero.get() {
            return Err("division by zero".to_string());
        }
        if let Some(msg) = ctx.pending_error.borrow_mut().take() {
            return Err(msg);
        }
        if ctx.overflow.get() {
            return Err("integer overflow".to_string());
        }
        Ok(w)
    }

    /// Scalar fast-path argument cap for [`Jit::call_by_id`]'s stack buffer.
    pub const FAST_ARGS: usize = 8;

    /// Like [`Jit::call`], but also reads back the post-call contents of any
    /// flat-scalar-array argument (issue #216: `LispVal::Array` has interior
    /// mutability and `STORE`'s docs promise in-place mutation for all
    /// references, but the typed runtime's arena buffer is a *copy* of the
    /// caller's array by construction — `Value::to_word`'s `Array` arm
    /// always allocates a fresh arena buffer — so without this, a
    /// `store`/`aset` inside a `defun-typed` body silently never reached the
    /// caller). `updated[i]` is `Some(new_value)` whenever argument `i`'s
    /// *type* is a flat scalar array (see `is_flat_scalar_array`); it is
    /// populated whether or not the callee actually mutated that argument (a
    /// redundant copy-out for a pure-reader function — simpler and still
    /// correct, at a small extra-copy cost). Callers holding the original
    /// backing store (e.g. a `LispVal`) decide whether *their* specific
    /// argument is actually alias-eligible — e.g. a `LispVal::String` passed
    /// to an `(array char)` parameter type-checks the same as a genuine
    /// `LispVal::Array` here, but has no interior mutability to write back
    /// into, so the caller must skip it.
    pub fn call_with_array_writeback(&self, name: &str, args: &[Value]) -> WritebackResult {
        self.call_inner(name, args)
    }

    /// Like [`Jit::call_with_array_writeback`], but with argument identity
    /// (issue #400). `alias[i] == Some(j)` (with `j < i`) says argument `i`
    /// is the *same* caller array object as argument `j`: instead of copying
    /// it into a second arena buffer, argument `i` reuses argument `j`'s
    /// buffer word, so inside the call the two parameters truly alias (a
    /// `store` through one is visible through the other, exactly as in the
    /// interpreter). Only the canonical (first) occurrence reports an
    /// `updated` entry, so each distinct array is written back exactly once.
    /// The caller must only alias arguments of identical flat-array type;
    /// an `alias` shorter than `args` treats the missing slots as `None`.
    pub fn call_with_array_writeback_aliased(
        &self,
        name: &str,
        args: &[Value],
        alias: &[Option<usize>],
    ) -> WritebackResult {
        self.call_inner_aliased(name, args, alias)
    }

    fn call_inner(&self, name: &str, args: &[Value]) -> WritebackResult {
        self.call_inner_aliased(name, args, &[])
    }

    fn call_inner_aliased(
        &self,
        name: &str,
        args: &[Value],
        alias: &[Option<usize>],
    ) -> WritebackResult {
        match self.call_entry_aliased(name, args, alias) {
            JitEntry::Declined(e) => Err(e),
            JitEntry::Entered(r) => r.map_err(|f| f.message),
        }
    }

    /// [`Jit::call_with_array_writeback_aliased`], but reporting whether the
    /// native body was entered (issue #500): every rejection before
    /// `invoke` is [`JitEntry::Declined`], and everything after it —
    /// including a pending error raised mid-body — is [`JitEntry::Entered`].
    pub fn call_entry_aliased(
        &self,
        name: &str,
        args: &[Value],
        alias: &[Option<usize>],
    ) -> JitEntry {
        let Some(id) = self.id(name) else {
            return JitEntry::Declined(format!("unknown function `{name}`"));
        };
        self.call_entry_aliased_by_id(id, args, alias)
    }

    /// [`Self::call_entry_aliased`] for the function with registry id `id`,
    /// which need not be bound to a name any more (see [`Self::detach`]).
    pub fn call_entry_aliased_by_id(
        &self,
        id: usize,
        args: &[Value],
        alias: &[Option<usize>],
    ) -> JitEntry {
        self.finish_deferred();
        let alias_of =
            |i: usize| -> Option<usize> { alias.get(i).copied().flatten().filter(|&j| j < i) };
        let Some(f) = self.funcs.get(id) else {
            return JitEntry::Declined(format!("unknown function id {id}"));
        };
        let name = f.name.as_str();
        if !f.is_defined() {
            return JitEntry::Declined(f.undefined_message());
        }
        let params = f.params.borrow();
        if args.len() != params.len() {
            return JitEntry::Declined(crate::arity_message(name, params.len(), false, args.len()));
        }
        // The arena (in `ctx`) must outlive both arg lowering (which allocates
        // compound buffers into it) and result/write-back reading (which
        // copies them out), so it is created up front and dropped only at
        // return.
        let ctx = self.ctx();
        // Issue #816: record struct origins only when this call can hand a
        // struct back — its return type mentions one, or one of its array
        // parameters' elements does (those are read back on write-back).
        // Decided once per function, so a call that takes a struct but
        // cannot give one back pays nothing for origin tracking.
        ctx.struct_origins.set(
            super::types::mentions_struct(&f.ret.borrow())
                || params
                    .iter()
                    .any(|(_, t)| matches!(t, Ty::Array(e) if super::types::mentions_struct(e))),
        );
        let mut words = Vec::with_capacity(args.len());
        let mut tys = Vec::with_capacity(args.len());
        for (i, (a, (_, ty))) in args.iter().zip(params.iter()).enumerate() {
            // Issue #400: the same caller array passed twice shares ONE
            // arena buffer, so the parameters alias as in the interpreter.
            match alias_of(i) {
                Some(j) if tys.get(j) == Some(ty) => words.push(words[j]),
                _ => match a.to_word(ty, &ctx) {
                    Ok(w) => words.push(w),
                    Err(e) => return JitEntry::Declined(e),
                },
            }
            tys.push(ty.clone());
        }
        let ret = f.ret.borrow().clone();
        drop(params);
        let w = f.invoke(&words, &ctx);
        publish_arena_peak(ctx.arena_peak.get());
        // A pending error (division by zero, index out of range, and the
        // conditions of issue #271) means the computed word `w` is a
        // meaningless placeholder. What the body did before the error still
        // stands, so the write-back and the flags are reported either way.
        let failed = ctx.pending_error.borrow_mut().take();
        // #686: an array result that is one of the arguments' own buffers
        // (an in-place kernel returning its output array) is that argument.
        // Words are buffer addresses, so equality is identity; the type check
        // guards against a scalar result that happens to equal an address.
        let result_arg = (failed.is_none() && matches!(ret, Ty::Array(_)))
            .then(|| (0..words.len()).find(|&i| words[i] == w && tys[i] == ret))
            .flatten();
        let flags = JitFlags {
            overflow: ctx.overflow.get(),
            div_by_zero: ctx.div_by_zero.get(),
            result_arg,
        };
        // Skip the write-back copy-out for a parameter the static may-mutate
        // analysis (`core_may_mutate_slot`, computed at define-time into
        // `f.may_mutate`) proves this function's body never writes through —
        // e.g. a pure reader like `array-sum`. A missing entry (should not
        // happen outside a bodyless placeholder) falls back to the old
        // always-copy behavior, never a missed write-back.
        let may_mutate = f.may_mutate.borrow();
        let updated = words
            .iter()
            .zip(tys.iter())
            .enumerate()
            .map(|(i, (w, ty))| {
                // A `Value::TypedArray` argument crossed the membrane as a
                // raw pointer into its own buffer (`Value::to_word`'s
                // `TypedArray` arm), so any in-place mutation already landed
                // there directly — skip the copy-out `call_lisp`'s
                // `LispVal::Array` write-back loop would otherwise perform
                // for nothing (it only matches `LispVal::Array`/`Value::Array`
                // pairs, never `TypedArray`, so the entry is dead weight).
                if matches!(args[i], Value::TypedArray(_)) {
                    return None;
                }
                // An aliased occurrence shares its canonical argument's
                // buffer; the canonical entry carries the (single) copy-out.
                if alias_of(i).is_some_and(|j| words[j] == *w) {
                    return None;
                }
                // The canonical copy-out is needed if ANY occurrence of the
                // shared buffer may be written through.
                let mutates = (0..words.len())
                    .filter(|&k| k == i || (alias_of(k) == Some(i) && words[k] == *w))
                    .any(|k| may_mutate.get(k).copied().unwrap_or(true));
                (is_writeback_array(ty) && mutates).then(|| Value::from_word(*w, ty, &ctx))
            })
            .collect();
        if let Some(message) = failed {
            return JitEntry::Entered(Err(Box::new(JitFailure {
                message,
                updated,
                flags,
            })));
        }
        let result = match result_arg.map(|i| &args[i]) {
            // A zero-copy typed array argument IS the result: no decode.
            Some(Value::TypedArray(ta)) => Value::TypedArray(ta.clone()),
            _ => Value::from_word(w, &ret, &ctx),
        };
        JitEntry::Entered(Ok((result, updated, flags)))
    }

    /// Convenience for callers holding `LispVal`s: maps `Number`/`Float` to
    /// [`Value`], calls, and re-boxes to `Number`/`Float`/(`Number 0/1` for bool).
    ///
    /// Issue #216: like the interpreter's own typed membrane
    /// (`make_typed_native` in `src/evaluator/functions.rs`), this writes a
    /// mutated flat-scalar-array argument back into the caller's original
    /// `LispVal::Array` in place — see `Jit::call_with_array_writeback` and
    /// `is_flat_scalar_array` for the exact scope and the `LispVal::String`
    /// (no interior mutability) exclusion.
    pub fn call_lisp(&self, name: &str, args: &[LispVal]) -> Result<LispVal, String> {
        let (ptys, ret) = self
            .signature(name)
            .ok_or_else(|| format!("unknown function `{name}`"))?;
        if args.len() != ptys.len() {
            return Err(format!(
                "{name}: expected {} args, got {}",
                ptys.len(),
                args.len()
            ));
        }
        let mut vals = Vec::with_capacity(args.len());
        for (a, ty) in args.iter().zip(ptys.iter()) {
            vals.push(lispval_to_value(a, ty)?);
        }
        let alias = crate::jit::array_alias_map(args, &ptys);
        let (outcome, updated) = match self.call_entry_aliased(name, &vals, &alias) {
            JitEntry::Declined(e) => return Err(e),
            JitEntry::Entered(Ok((result, updated, flags))) => (Ok((result, flags)), updated),
            // What the body stored before it failed stands.
            JitEntry::Entered(Err(f)) => (Err(f.message), f.updated),
        };
        for (i, (orig, upd)) in args.iter().zip(updated).enumerate() {
            if let (LispVal::Array(rc), Some(Value::Array(items))) = (orig, upd) {
                // Scalar elements map directly (a char array written back
                // into a genuine `LispVal::Array` keeps its chars, unlike
                // `value_to_lispval`'s string case); struct elements go
                // through `value_to_lispval` so a copied-in record maps
                // back to the caller's own object (issue #816).
                let elem = match &ptys[i] {
                    Ty::Array(e) => &**e,
                    _ => &Ty::Any,
                };
                let new_items: Vec<LispVal> = items
                    .iter()
                    .map(|it| match it {
                        Value::Int(n) => LispVal::Number(*n),
                        Value::Float(f) => LispVal::Float(*f),
                        Value::Float32(f) => LispVal::Float32(*f),
                        Value::Bool(b) => LispVal::Number(*b as i64),
                        Value::Char(b) => LispVal::Char(*b),
                        Value::Sized(t, n) => LispVal::sized(*t, *n),
                        Value::Struct { .. } => value_to_lispval(it, elem),
                        Value::Array(_)
                        | Value::TypedArray(_)
                        | Value::Boxed(_)
                        | Value::List { .. }
                        | Value::Pair(_, _) => {
                            unreachable!("write-back produced an unsupported compound element")
                        }
                    })
                    .collect();
                *rc.borrow_mut() = new_items;
            }
            // A `LispVal::TypedArray` argument crossed as a raw pointer into
            // its own buffer (`Value::to_word`'s `TypedArray` arm) — the
            // callee's `store`/`aset` already mutated it in place, so
            // (unlike `LispVal::Array` above) there is nothing to copy back.
        }
        let (result, flags) = outcome?;
        // #686: a returned argument is returned as itself (now written back).
        if let Some(i) = flags.result_arg
            && matches!(args[i], LispVal::Array(_) | LispVal::TypedArray(_))
        {
            return Ok(args[i].clone());
        }
        Ok(value_to_lispval(&result, &ret))
    }

    /// Trace a call through the **reference (typed-core) interpreter**, returning
    /// the boxed result alongside a step-by-step [`TraceStep`] log of the callee's
    /// own body (nested calls run normally and are summarised by a single `call`
    /// step). This is the debug stepper/examiner: it lets a correctness suite
    /// inspect *how* a typed function computed its result, and assert invariants
    /// (determinism, result agreement, slot-bound safety) over the trace.
    ///
    /// Independent of whether a compiled edition exists — it always interprets so
    /// the trace reflects the reference semantics that compiled editions must match.
    pub fn trace_call(
        &self,
        name: &str,
        args: &[Value],
    ) -> Result<(Value, Vec<TraceStep>), String> {
        let id = self
            .id(name)
            .ok_or_else(|| format!("unknown function `{name}`"))?;
        let f = &self.funcs[id];
        let core = f
            .core_clone()
            .ok_or_else(|| format!("{name}: declared but not defined"))?;
        let params = f.params.borrow().clone();
        if args.len() != params.len() {
            return Err(crate::arity_message(name, params.len(), false, args.len()));
        }
        let ctx = self.ctx();
        // Issue #816: same per-function origin decision as the membrane.
        ctx.struct_origins.set(
            super::types::mentions_struct(&f.ret.borrow())
                || params
                    .iter()
                    .any(|(_, t)| matches!(t, Ty::Array(e) if super::types::mentions_struct(e))),
        );
        let mut frame = vec![0u64; f.slots.get()];
        for (i, (a, (_, ty))) in args.iter().zip(params.iter()).enumerate() {
            frame[i] = a.to_word(ty, &ctx)?;
        }
        let mut log = Vec::new();
        let w = eval_core_traced(&core, &mut frame, &ctx, 0, &mut log);
        // See the identical check in `call_inner` (issue #271): a nested call
        // reached via `Ctx::call` may have recorded a reachable-panic
        // condition instead of a real result.
        if let Some(msg) = ctx.pending_error.borrow_mut().take() {
            return Err(msg);
        }
        let ret = f.ret.borrow().clone();
        Ok((Value::from_word(w, &ret, &ctx), log))
    }

    /// Drop every compiled edition (force the interpreter path). Test/diagnostic.
    pub fn deoptimize_all(&self) {
        for f in &self.funcs {
            f.deoptimize();
        }
    }
    /// Compile `f`, or put it off while a fuel budget is armed. Metered calls
    /// do not run compiled code, and a program could otherwise make the host
    /// compile much more than it pays for, by redefining a function that many
    /// others were compiled against (`docs/fuel.md` F10).
    fn compile(&self, f: &TypedFn, funcs: &[Rc<TypedFn>]) {
        if !crate::evaluator::core::kernel_fuel_armed() {
            f.compile_now(funcs);
            return;
        }
        if f.deferred.replace(true) {
            // It has no compiled edition since it was first put off.
            return;
        }
        self.deferred.set(true);
        f.deoptimize();
        // Callers that relied on `f` being a leaf must not run as they are.
        #[cfg(feature = "jit")]
        for caller in funcs {
            if caller.leaf_assumed.borrow().contains(&f.id) {
                caller.deferred.set(true);
                caller.deoptimize();
            }
        }
    }

    /// Compile what was put off under a fuel budget, unless one is armed now.
    #[inline]
    pub(crate) fn finish_deferred(&self) {
        if self.deferred.get() && !crate::evaluator::core::kernel_fuel_armed() {
            self.compile_deferred();
        }
    }

    #[cold]
    fn compile_deferred(&self) {
        self.deferred.set(false);
        for f in &self.funcs {
            if f.deferred.replace(false) {
                f.compile_now(&self.funcs);
            }
        }
    }

    /// (Re)compile every defined function.
    pub fn compile_all(&self) {
        for f in &self.funcs {
            f.compile_now(&self.funcs);
        }
    }

    /// Render the typed-core IR of `name` as a flat pseudo-assembly listing.
    ///
    /// This is the "what is actually being run" view for a jotted (typed)
    /// function: the typed core is the reference program every compiled edition
    /// must match, lowered here to a linear, register-and-label instruction
    /// stream. Returns `None` if no typed function by that name is registered.
    pub fn disassemble(&self, name: &str) -> Option<String> {
        let f = self.get(name)?;
        let params = f.params();
        let ret = f.ret();
        let mut s = String::new();
        let sig = params
            .iter()
            .map(|(_, t)| ty_name(t))
            .collect::<Vec<_>>()
            .join(" ");
        s.push_str(&format!(
            "; typed function {} ({sig}) -> {}\n",
            f.name,
            ty_name(&ret)
        ));
        if params.is_empty() {
            s.push_str("; slots: (none)\n");
        } else {
            s.push_str("; slots:\n");
            for (i, (pname, ty)) in params.iter().enumerate() {
                s.push_str(&format!(";   slot{i} = {pname} : {}\n", ty_name(ty)));
            }
        }
        s.push_str(&format!(
            "; compiled edition: {}\n",
            if f.is_compiled() {
                "yes"
            } else {
                "no (interpreted)"
            }
        ));
        match f.core_clone() {
            None => s.push_str("    ; declared but not yet defined\n"),
            Some(core) => {
                let mut out = Vec::new();
                let mut reg = 0usize;
                let mut lab = 0usize;
                self.dis_emit(&core, "rv", &mut out, &mut reg, &mut lab);
                for line in out {
                    s.push_str(&line);
                    s.push('\n');
                }
                s.push_str("    ret rv\n");
            }
        }
        Some(s)
    }

    /// Linearize `core` into instructions writing their result into register
    /// `dst`, appending textual lines to `out`. `reg`/`lab` are monotonic
    /// counters for fresh temporaries and branch labels.
    fn dis_emit(
        &self,
        core: &Core,
        dst: &str,
        out: &mut Vec<String>,
        reg: &mut usize,
        lab: &mut usize,
    ) {
        let fresh = |reg: &mut usize| {
            let r = format!("r{}", *reg);
            *reg += 1;
            r
        };
        let fresh_lab = |lab: &mut usize, base: &str| {
            let l = format!(".{base}{}", *lab);
            *lab += 1;
            l
        };
        match core {
            Core::LitI(n) => out.push(format!("    {dst} = li   {n}")),
            Core::LitF(x) => out.push(format!("    {dst} = lf   {x}")),
            Core::Var(i) => out.push(format!("    {dst} = ld   slot{i}")),
            Core::ToChar(a) => {
                self.dis_emit(a, dst, out, reg, lab);
                out.push(format!("    {dst} = and  {dst}, 0xff        ; code-char"));
            }
            Core::FUnary(op, a) => {
                self.dis_emit(a, dst, out, reg, lab);
                out.push(format!("    {dst} = fun  {op:?} {dst}"));
            }
            Core::IntToFloat(a) => {
                self.dis_emit(a, dst, out, reg, lab);
                out.push(format!("    {dst} = i2f  {dst}"));
            }
            Core::Conv(op, a) => {
                self.dis_emit(a, dst, out, reg, lab);
                let m = match op {
                    ConvOp::F32ToF64 => "f2d ",
                    ConvOp::F64ToF32 => "d2f ",
                    ConvOp::IntToF32 => "i2s ",
                    ConvOp::U64ToF64 => "u2d ",
                    ConvOp::U64ToF32 => "u2s ",
                };
                out.push(format!("    {dst} = {m} {dst}"));
            }
            Core::Narrow(t, a) => {
                self.dis_emit(a, dst, out, reg, lab);
                out.push(format!(
                    "    {dst} = narrow {} {dst}  ; issue #821",
                    t.name()
                ));
            }
            Core::IntConv(spec, a) => {
                self.dis_emit(a, dst, out, reg, lab);
                out.push(format!(
                    "    {dst} = iconv {} {dst}  ; issue #821",
                    spec.opcode()
                ));
            }
            Core::Not(a) => {
                self.dis_emit(a, dst, out, reg, lab);
                out.push(format!("    {dst} = not  {dst}"));
            }
            Core::FBinary(op, a, b) => {
                let t1 = fresh(reg);
                let t2 = fresh(reg);
                self.dis_emit(a, &t1, out, reg, lab);
                self.dis_emit(b, &t2, out, reg, lab);
                out.push(format!("    {dst} = fbin {op:?} {t1}, {t2}"));
            }
            Core::Bin(k, op, a, b) => {
                let t1 = fresh(reg);
                let t2 = fresh(reg);
                self.dis_emit(a, &t1, out, reg, lab);
                self.dis_emit(b, &t2, out, reg, lab);
                out.push(format!("    {dst} = {} {t1}, {t2}", bin_mnemonic(*k, *op)));
            }
            Core::Cmp(k, op, a, b) => {
                let t1 = fresh(reg);
                let t2 = fresh(reg);
                self.dis_emit(a, &t1, out, reg, lab);
                self.dis_emit(b, &t2, out, reg, lab);
                out.push(format!("    {dst} = {} {t1}, {t2}", cmp_mnemonic(*k, *op)));
            }
            Core::And(a, b) => {
                self.dis_emit(a, dst, out, reg, lab);
                let end = fresh_lab(lab, "and_end");
                out.push(format!("    brz  {dst}, {end}          ; short-circuit"));
                self.dis_emit(b, dst, out, reg, lab);
                out.push(format!("{end}:"));
            }
            Core::Or(a, b) => {
                self.dis_emit(a, dst, out, reg, lab);
                let end = fresh_lab(lab, "or_end");
                out.push(format!("    brnz {dst}, {end}          ; short-circuit"));
                self.dis_emit(b, dst, out, reg, lab);
                out.push(format!("{end}:"));
            }
            Core::If(c, t, e) => {
                let tc = fresh(reg);
                self.dis_emit(c, &tc, out, reg, lab);
                let l_else = fresh_lab(lab, "else");
                let l_end = fresh_lab(lab, "endif");
                out.push(format!("    brz  {tc}, {l_else}"));
                self.dis_emit(t, dst, out, reg, lab);
                out.push(format!("    br   {l_end}"));
                out.push(format!("{l_else}:"));
                self.dis_emit(e, dst, out, reg, lab);
                out.push(format!("{l_end}:"));
            }
            Core::Let(slot, val, body) => {
                let tv = fresh(reg);
                self.dis_emit(val, &tv, out, reg, lab);
                out.push(format!("    st   slot{slot}, {tv}"));
                self.dis_emit(body, dst, out, reg, lab);
            }
            Core::Call(id, args) => {
                let mut argregs = Vec::with_capacity(args.len());
                for a in args {
                    let t = fresh(reg);
                    self.dis_emit(a, &t, out, reg, lab);
                    argregs.push(t);
                }
                let callee = self.name_of(*id).unwrap_or_else(|| format!("fn#{id}"));
                out.push(format!("    {dst} = call {callee}({})", argregs.join(", ")));
            }
            Core::ArrayNew(n) => {
                let t = fresh(reg);
                self.dis_emit(n, &t, out, reg, lab);
                out.push(format!("    {dst} = alloc {t}        ; array"));
            }
            Core::ArrayGet(a, i) => {
                let (ta, ti) = (fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                out.push(format!(
                    "    {dst} = ldelem {ta}[{ti}]   ; fetch (bounds-checked)"
                ));
            }
            Core::ArraySet(a, i, v) => {
                let (ta, ti, tv) = (fresh(reg), fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                self.dis_emit(v, &tv, out, reg, lab);
                out.push(format!(
                    "    stelem {ta}[{ti}], {tv}   ; store (bounds-checked)"
                ));
                out.push(format!("    {dst} = mov {tv}"));
            }
            Core::ArrayGetF32(a, i) => {
                let (ta, ti) = (fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                out.push(format!(
                    "    {dst} = ldelem.f32 {ta}[{ti}]   ; fetch (bounds-checked)"
                ));
            }
            Core::ArraySetF32(a, i, v) => {
                let (ta, ti, tv) = (fresh(reg), fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                self.dis_emit(v, &tv, out, reg, lab);
                out.push(format!(
                    "    stelem.f32 {ta}[{ti}], {tv}   ; store (bounds-checked)"
                ));
                out.push(format!("    {dst} = mov {tv}"));
            }
            Core::ArrayLen(a) => {
                let t = fresh(reg);
                self.dis_emit(a, &t, out, reg, lab);
                out.push(format!("    {dst} = ldlen {t}"));
            }
            Core::ArrayMap2(op, k, o, a, b) => {
                let (to, ta, tb) = (fresh(reg), fresh(reg), fresh(reg));
                self.dis_emit(o, &to, out, reg, lab);
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(b, &tb, out, reg, lab);
                out.push(format!(
                    "    v{} {to}[i], {ta}[i], {tb}[i]   ; simd elementwise, i in 0..min(len)",
                    bin_mnemonic(*k, *op)
                ));
                out.push(format!("    {dst} = mov {to}"));
            }
            Core::ArraySum(k, a) => {
                let t = fresh(reg);
                self.dis_emit(a, &t, out, reg, lab);
                out.push(format!(
                    "    {dst} = vsum {t}[i]   ; simd reduce ({}), i in 0..len",
                    reduce_note(*k)
                ));
            }
            Core::ArrayDot(k, a, b) => {
                let (ta, tb) = (fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(b, &tb, out, reg, lab);
                out.push(format!(
                    "    {dst} = vdot {ta}[i], {tb}[i]   ; simd reduce ({}), i in 0..min(len)",
                    reduce_note(*k)
                ));
            }
            Core::ArrayNewStride(n, stride) => {
                let t = fresh(reg);
                self.dis_emit(n, &t, out, reg, lab);
                out.push(format!(
                    "    {dst} = alloc {t} * {stride}        ; inline array-of-structs"
                ));
            }
            Core::InlineFieldGet(a, i, field, stride) => {
                let (ta, ti) = (fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                out.push(format!(
                    "    {dst} = ldelemfld {ta}[{ti}].{field}   ; inline (stride={stride}, bounds-checked)"
                ));
            }
            Core::InlineFieldSet(a, i, field, stride, v) => {
                let (ta, ti, tv) = (fresh(reg), fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                self.dis_emit(v, &tv, out, reg, lab);
                out.push(format!(
                    "    stelemfld {ta}[{ti}].{field}, {tv}   ; inline (stride={stride}, bounds-checked)"
                ));
                out.push(format!("    {dst} = mov {tv}"));
            }
            Core::ArraySetStride(a, i, stride, fields) => {
                let (ta, ti) = (fresh(reg), fresh(reg));
                self.dis_emit(a, &ta, out, reg, lab);
                self.dis_emit(i, &ti, out, reg, lab);
                let mut regs = Vec::with_capacity(fields.len());
                for f in fields {
                    let t = fresh(reg);
                    self.dis_emit(f, &t, out, reg, lab);
                    regs.push(t);
                }
                out.push(format!(
                    "    stelem {ta}[{ti}] = {{{}}}   ; inline (stride={stride}, bounds-checked)",
                    regs.join(", ")
                ));
                out.push(format!(
                    "    {dst} = li   0        ; inline store yields nil"
                ));
            }
            Core::StructNew(inits) => {
                let mut regs = Vec::with_capacity(inits.len());
                for c in inits {
                    let t = fresh(reg);
                    self.dis_emit(c, &t, out, reg, lab);
                    regs.push(t);
                }
                out.push(format!(
                    "    {dst} = struct {{{}}}      ; make struct",
                    regs.join(", ")
                ));
            }
            Core::FieldGet(s, idx) => {
                let t = fresh(reg);
                self.dis_emit(s, &t, out, reg, lab);
                out.push(format!("    {dst} = ldfld {t}.{idx}"));
            }
            Core::FieldSet(s, idx, v) => {
                let (ts, tv) = (fresh(reg), fresh(reg));
                self.dis_emit(s, &ts, out, reg, lab);
                self.dis_emit(v, &tv, out, reg, lab);
                out.push(format!("    stfld {ts}.{idx}, {tv}"));
                out.push(format!("    {dst} = mov {tv}"));
            }
            Core::Seq(forms) => {
                for f in forms {
                    self.dis_emit(f, dst, out, reg, lab);
                }
            }
            Core::Assign(slot, val) => {
                let tv = fresh(reg);
                self.dis_emit(val, &tv, out, reg, lab);
                out.push(format!("    st   slot{slot}, {tv}        ; setq"));
                out.push(format!("    {dst} = mov {tv}"));
            }
            Core::While(test, body) => {
                let l_top = fresh_lab(lab, "while_top");
                let l_end = fresh_lab(lab, "while_end");
                out.push(format!("{l_top}:"));
                let tc = fresh(reg);
                self.dis_emit(test, &tc, out, reg, lab);
                out.push(format!("    brz  {tc}, {l_end}"));
                let tb = fresh(reg);
                self.dis_emit(body, &tb, out, reg, lab);
                out.push(format!("    br   {l_top}"));
                out.push(format!("{l_end}:"));
                out.push(format!("    {dst} = li   0        ; while yields nil"));
            }
            Core::For {
                slot,
                start,
                end,
                step,
                body,
            } => {
                let ts = fresh(reg);
                self.dis_emit(start, &ts, out, reg, lab);
                out.push(format!("    st   slot{slot}, {ts}"));
                let te = fresh(reg);
                self.dis_emit(end, &te, out, reg, lab);
                let tstep = fresh(reg);
                self.dis_emit(step, &tstep, out, reg, lab);
                let l_top = fresh_lab(lab, "for_top");
                let l_end = fresh_lab(lab, "for_end");
                out.push(format!("{l_top}:"));
                out.push(format!(
                    "    brdone slot{slot}, {te}, {tstep}, {l_end}   ; step=0 errors, inclusive bound by sign(step)"
                ));
                let tb = fresh(reg);
                self.dis_emit(body, &tb, out, reg, lab);
                out.push(format!(
                    "    inc  slot{slot}, {tstep}, {l_end}     ; overflow breaks (no OVERFLOW flag)"
                ));
                out.push(format!("    br   {l_top}"));
                out.push(format!("{l_end}:"));
                out.push(format!("    {dst} = li   0        ; for yields nil"));
            }
            Core::ArrayOp(op, k, args) => {
                let mut argregs = Vec::with_capacity(args.len());
                for a in args {
                    let t = fresh(reg);
                    self.dis_emit(a, &t, out, reg, lab);
                    argregs.push(t);
                }
                out.push(format!(
                    "    {dst} = arrayop {op:?}.{k:?}({})   ; elementwise, i in 0..min(len)",
                    argregs.join(", ")
                ));
            }
            Core::BoxedOp(op, args) => {
                let mut argregs = Vec::with_capacity(args.len());
                for a in args {
                    let t = fresh(reg);
                    self.dis_emit(a, &t, out, reg, lab);
                    argregs.push(t);
                }
                out.push(format!(
                    "    {dst} = boxed {op:?}({})   ; issue #476 handle intrinsic",
                    argregs.join(", ")
                ));
            }
            Core::HostCall(h, args) => {
                let mut argregs = Vec::with_capacity(args.len());
                for a in args {
                    let t = fresh(reg);
                    self.dis_emit(a, &t, out, reg, lab);
                    argregs.push(t);
                }
                out.push(format!(
                    "    {dst} = host {}({})   ; issue #430 typed host intrinsic",
                    h.name(),
                    argregs.join(", ")
                ));
            }
        }
    }
}

/// Does the signature `old` have the parameter and return types given?
fn same_types(old: &(Vec<(String, Ty)>, Ty), params: &[(String, Ty)], ret: &Ty) -> bool {
    old.1 == *ret && old.0.iter().map(|p| &p.1).eq(params.iter().map(|p| &p.1))
}

// ---------------------------------------------------------------------------
// Core-level inlining (jit/core-loops): static call-graph helpers backing
// `TypedFn::inline_candidates`. Kept private and self-contained in this file
// (rather than shared) so they have no cross-module coupling.
// ---------------------------------------------------------------------------

/// Collect every distinct callee id referenced anywhere in `core` (not just
/// tail position, and without following into any callee's own body) — the
/// direct-call set an inlining decision starts from.
/// A concrete signature to pin codegen to: parameter types and return type.
type MonoPins = (Vec<Ty>, Ty);

/// The checker's SCHEME as codegen pins (#512), when it is a monomorphic arrow
/// over the compileable sub-lattice; `None` otherwise (a polymorphic scheme
/// leaves codegen to its own inference, which then reports the ambiguity).
fn mono_pins(scheme: &infer::Scheme) -> Option<MonoPins> {
    match &scheme.ty {
        Ty::Fn(ps, ret)
            if scheme.vars.is_empty()
                && ps.iter().all(|p| is_compileable(p) && !mentions_list(p))
                && is_compileable(ret)
                && !mentions_list(ret) =>
        {
            Some((ps.clone(), (**ret).clone()))
        }
        _ => None,
    }
}

/// Whether a polymorphic SCHEME can be compiled once a call fixes its
/// variables ([`Analysis::Specializable`]): some parameter is `(array a)` with
/// `a` a variable, and every parameter and the result is a variable, a
/// compileable type, or an array of one of those. Purely scalar polymorphism
/// (`(-> (a) a)`) and anything over lists, functions or sums is excluded:
/// those are the generic library functions a first-call specialization would
/// only pin to one caller's types.
fn array_specializable(scheme: &infer::Scheme) -> bool {
    fn shape_ok(t: &Ty) -> bool {
        match t {
            Ty::Var(_) => true,
            Ty::Array(e) => shape_ok(e),
            other => is_compileable(other),
        }
    }
    if scheme.vars.is_empty() {
        return false;
    }
    match &scheme.ty {
        Ty::Fn(ps, ret) => {
            ps.iter()
                .any(|p| matches!(p, Ty::Array(e) if matches!(**e, Ty::Var(_))))
                && ps.iter().all(shape_ok)
                && shape_ok(ret)
        }
        _ => false,
    }
}

/// The parameter slots and return slot a codegen elaboration starts from:
/// PINS when given (and of the right arity), fresh variables otherwise.
fn seed_signature(
    infer: &mut Infer,
    params: &[String],
    pins: Option<&MonoPins>,
) -> (Vec<(String, Ty)>, Ty) {
    match pins {
        Some((ptys, ret)) if ptys.len() == params.len() => (
            params.iter().cloned().zip(ptys.iter().cloned()).collect(),
            ret.clone(),
        ),
        _ => (
            params.iter().map(|p| (p.clone(), infer.fresh())).collect(),
            infer.fresh(),
        ),
    }
}

/// Does `core` contain a self call in tail position (the only place a
/// self-loop edge, and so a reclaim, can occur)? Mirrors the tail-propagating
/// constructs of `eval_core`/`compile_tail`.
fn has_self_tail_call(core: &Core, id: usize) -> bool {
    match core {
        Core::Call(c, _) => *c == id,
        Core::If(_, t, e) => has_self_tail_call(t, id) || has_self_tail_call(e, id),
        Core::Let(_, _, b) | Core::And(_, b) | Core::Or(_, b) => has_self_tail_call(b, id),
        Core::Seq(items) => items.last().is_some_and(|l| has_self_tail_call(l, id)),
        _ => false,
    }
}

fn inline_call_ids(core: &Core, out: &mut HashSet<usize>) {
    match core {
        Core::LitI(_) | Core::LitF(_) | Core::Var(_) => {}
        Core::Not(a)
        | Core::ToChar(a)
        | Core::FUnary(_, a)
        | Core::IntToFloat(a)
        | Core::Conv(_, a)
        | Core::Narrow(_, a)
        | Core::IntConv(_, a) => inline_call_ids(a, out),
        Core::Bin(_, _, a, b)
        | Core::FBinary(_, a, b)
        | Core::Cmp(_, _, a, b)
        | Core::And(a, b)
        | Core::Or(a, b)
        | Core::Let(_, a, b) => {
            inline_call_ids(a, out);
            inline_call_ids(b, out);
        }
        Core::If(c, t, e) => {
            inline_call_ids(c, out);
            inline_call_ids(t, out);
            inline_call_ids(e, out);
        }
        Core::Call(id, args) => {
            out.insert(*id);
            for a in args {
                inline_call_ids(a, out);
            }
        }
        Core::ArrayNew(a) | Core::ArrayLen(a) | Core::FieldGet(a, _) | Core::ArraySum(_, a) => {
            inline_call_ids(a, out)
        }
        Core::ArrayGet(a, b)
        | Core::ArrayGetF32(a, b)
        | Core::FieldSet(a, _, b)
        | Core::ArrayDot(_, a, b) => {
            inline_call_ids(a, out);
            inline_call_ids(b, out);
        }
        Core::ArraySet(a, b, c) | Core::ArraySetF32(a, b, c) | Core::ArrayMap2(_, _, a, b, c) => {
            inline_call_ids(a, out);
            inline_call_ids(b, out);
            inline_call_ids(c, out);
        }
        Core::StructNew(items) | Core::Seq(items) => {
            for c in items {
                inline_call_ids(c, out);
            }
        }
        Core::Assign(_, v) => inline_call_ids(v, out),
        Core::While(t, b) => {
            inline_call_ids(t, out);
            inline_call_ids(b, out);
        }
        Core::For {
            start,
            end,
            step,
            body,
            ..
        } => {
            inline_call_ids(start, out);
            inline_call_ids(end, out);
            inline_call_ids(step, out);
            inline_call_ids(body, out);
        }
        Core::ArrayNewStride(n, _) => inline_call_ids(n, out),
        Core::InlineFieldGet(a, i, _, _) => {
            inline_call_ids(a, out);
            inline_call_ids(i, out);
        }
        Core::InlineFieldSet(a, i, _, _, v) => {
            inline_call_ids(a, out);
            inline_call_ids(i, out);
            inline_call_ids(v, out);
        }
        Core::ArraySetStride(a, i, _, fields) => {
            inline_call_ids(a, out);
            inline_call_ids(i, out);
            for f in fields {
                inline_call_ids(f, out);
            }
        }
        Core::BoxedOp(_, args) | Core::HostCall(_, args) | Core::ArrayOp(_, _, args) => {
            for a in args {
                inline_call_ids(a, out);
            }
        }
    }
}

/// Whether the static call graph reachable from `core` includes a call to
/// `target`, following through already-defined callees' own (raw, never
/// already-inlined) bodies. `visited` guards against looping forever around
/// an existing cycle in that graph (ordinary mutual recursion). Used by
/// `TypedFn::inline_candidates` to reject a callee that is itself recursive,
/// or that would re-introduce a cycle back into the function being compiled
/// — either way, unsafe or pointless for this single-level inlining pass.
fn inline_reaches(
    funcs: &[Rc<TypedFn>],
    core: &Core,
    target: usize,
    visited: &mut HashSet<usize>,
) -> bool {
    let mut ids = HashSet::default();
    inline_call_ids(core, &mut ids);
    for id in ids {
        if id == target {
            return true;
        }
        if visited.insert(id)
            && let Some(f) = funcs.get(id)
            && let Some(callee_core) = f.core.borrow().as_ref()
            && inline_reaches(funcs, callee_core, target, visited)
        {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Declared-scheme parsing (experimental rows, `declare-type!`).
// ---------------------------------------------------------------------------

/// Parse a surface scheme form: `(forall (vars...) ty)` or a bare `ty`.
fn parse_scheme_form(
    form: &LispVal,
    structs: &HashMap<String, Rc<StructDef>>,
    variants: &HashMap<String, Rc<VariantDef>>,
    generics: &HashMap<String, Rc<GenericDef>>,
) -> Result<infer::Scheme, String> {
    let parts = list_to_vec(form);
    // `(num a ...)` after the type: those variables stand for a number.
    let mut num_names = Vec::new();
    let scheme = match parts.as_slice() {
        [scheme @ .., num]
            if parts.len() == 4 && matches!(num, LispVal::Cons(c) if is_num_clause(c)) =>
        {
            num_names = list_to_vec(num).split_off(1);
            scheme
        }
        all => all,
    };
    let (var_names, body) = match scheme {
        [LispVal::Symbol(s), vars_form, body] if s.borrow().name == "FORALL" => {
            let mut names = Vec::new();
            for v in list_to_vec(vars_form) {
                match v {
                    LispVal::Symbol(ref sym) => names.push(sym.borrow().name.clone()),
                    other => {
                        return Err(format!("declare-type!: bad type variable {other:?}"));
                    }
                }
            }
            (names, body.clone())
        }
        _ => (Vec::new(), form.clone()),
    };
    let mut vars: HashMap<String, u32> = HashMap::default();
    for (i, n) in var_names.iter().enumerate() {
        if vars.insert(n.clone(), i as u32).is_some() {
            return Err(format!("declare-type!: duplicate type variable {n}"));
        }
    }
    let ty = parse_declared_ty(&body, &vars, structs, variants, generics)?;
    let numeric = num_names
        .iter()
        .map(|v| match v {
            LispVal::Symbol(s) => vars.get(&s.borrow().name).copied(),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or("declare-type!: `num` names no type variable")?;
    Ok(infer::Scheme {
        vars: (0..var_names.len() as u32).collect(),
        ty,
        numeric,
    })
}

fn is_num_clause(c: &crate::ConsCell) -> bool {
    matches!(&c.car, LispVal::Symbol(s) if s.borrow().name == "NUM")
}

/// Names that are built-in type constructors or type words: a user nominal
/// with one of these names would silently shadow (or be shadowed by) the
/// built-in meaning in type surfaces — reject at declaration.
fn reject_reserved_type_name(name: &str) -> Result<(), String> {
    match name {
        "LIST" | "ARRAY" | "PAIR" | "RECORD" | "->" | "FORALL" | "INT64" | "FLOAT64"
        | "FLOAT32" | "BOOL" | "CHAR" | "S8" | "U8" | "S16" | "U16" | "S32" | "U32" | "S64"
        | "U64" | "BYTE" | "SYMBOL" | "STRING" | "ANY" => Err(format!(
            "`{}` is a built-in type name and cannot name a record or variant",
            name.to_lowercase()
        )),
        _ => Ok(()),
    }
}

fn parse_declared_ty(
    form: &LispVal,
    vars: &HashMap<String, u32>,
    structs: &HashMap<String, Rc<StructDef>>,
    variants: &HashMap<String, Rc<VariantDef>>,
    generics: &HashMap<String, Rc<GenericDef>>,
) -> Result<Ty, String> {
    match form {
        LispVal::Symbol(s) => {
            let n = s.borrow().name.clone();
            if let Some(id) = vars.get(&n) {
                return Ok(Ty::Var(*id));
            }
            match n.as_str() {
                "INT64" => Ok(Ty::Int64),
                "FLOAT64" => Ok(Ty::Float64),
                "FLOAT32" => Ok(Ty::Float32),
                "BOOL" => Ok(Ty::Bool),
                "CHAR" => Ok(Ty::Char),
                "S8" | "U8" | "S16" | "U16" | "S32" | "U32" | "S64" | "U64" => {
                    Ty::parse(&n).ok_or_else(|| format!("declare-type!: unknown type `{n}`"))
                }
                "SYMBOL" => Ok(Ty::Symbol),
                "STRING" => Ok(Ty::Str),
                "ANY" => Ok(Ty::Any),
                other => structs
                    .get(other)
                    .map(|d| Ty::Struct(d.clone()))
                    .or_else(|| variants.get(other).map(|v| Ty::Variant(v.clone())))
                    // A BARE generic name is sugar for the all-ANY
                    // application: `option` means `(option any)` — the
                    // gradual reading, and what pre-parametric code wrote.
                    .or_else(|| {
                        generics
                            .get(other)
                            .map(|g| Ty::App(g.clone(), vec![Ty::Any; g.arity]))
                    })
                    .ok_or_else(|| format!("declare-type!: unknown type `{other}`")),
            }
        }
        LispVal::Cons(_) => {
            let parts = list_to_vec(form);
            let head = match parts.first() {
                Some(LispVal::Symbol(s)) => s.borrow().name.clone(),
                _ => return Err("declare-type!: malformed compound type".to_string()),
            };
            let sub = |f: &LispVal| parse_declared_ty(f, vars, structs, variants, generics);
            match head.as_str() {
                "LIST" if parts.len() == 2 => Ok(Ty::List(Box::new(sub(&parts[1])?))),
                // `(array u8)` is an array of the integer type u8, as in a
                // parameter annotation (issue #821).
                "ARRAY" if parts.len() == 2 => Ok(Ty::Array(Box::new(sub(&parts[1])?))),
                "PAIR" if parts.len() == 3 => Ok(Ty::Pair(
                    Box::new(sub(&parts[1])?),
                    Box::new(sub(&parts[2])?),
                )),
                "->" if parts.len() == 3 => {
                    let mut args = Vec::new();
                    for a in list_to_vec(&parts[1]) {
                        args.push(sub(&a)?);
                    }
                    Ok(Ty::Fn(args, Box::new(sub(&parts[2])?)))
                }
                "RECORD" if parts.len() == 2 || parts.len() == 3 => {
                    let mut fields = Vec::new();
                    for f in list_to_vec(&parts[1]) {
                        let fp = list_to_vec(&f);
                        match fp.as_slice() {
                            [LispVal::Symbol(l), t] => {
                                fields.push((l.borrow().name.clone(), sub(t)?));
                            }
                            _ => {
                                return Err(
                                    "declare-type!: record field must be (label type)".to_string()
                                );
                            }
                        }
                    }
                    fields.sort_by(|a, b| a.0.cmp(&b.0));
                    for w in fields.windows(2) {
                        if w[0].0 == w[1].0 {
                            return Err(format!(
                                "declare-type!: duplicate record label {}",
                                w[0].0
                            ));
                        }
                    }
                    let rest = if parts.len() == 3 {
                        let tail = sub(&parts[2])?;
                        if !matches!(tail, Ty::Var(_)) {
                            return Err("declare-type!: record row tail must be a type variable"
                                .to_string());
                        }
                        Some(Box::new(tail))
                    } else {
                        None
                    };
                    Ok(Ty::Record(fields, rest))
                }
                // A registered parametric nominal applied to arguments
                // (0.3 HM generics): (option a), (pair int64 string).
                other => match generics.get(other) {
                    Some(def) if parts.len() - 1 == def.arity => {
                        let mut args = Vec::with_capacity(def.arity);
                        for a in &parts[1..] {
                            args.push(sub(a)?);
                        }
                        Ok(Ty::App(def.clone(), args))
                    }
                    Some(def) => Err(format!(
                        "declare-type!: `{other}` takes {} type argument(s), got {}",
                        def.arity,
                        parts.len() - 1
                    )),
                    None => Err(format!("declare-type!: unknown type constructor `{other}`")),
                },
            }
        }
        other => Err(format!("declare-type!: malformed type {other:?}")),
    }
}
