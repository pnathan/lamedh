//! Native-stack headroom checks (#619, #652, #820).
//!
//! Depth counters (`set_eval_depth_limit`, `set_typed_call_depth_limit`, the
//! reader's nesting limit) bound recursion in frames, but the stack used per
//! frame varies by a factor of several between recursion shapes, so no single
//! count is both safe and generous: with `--max-depth 10000000`, recursion
//! through `funcall` used to abort the process at about 100,000 levels on a
//! native target. Overflowing the native stack is fatal — Rust cannot unwind
//! past a guard page — so the recursive entry points instead read the stack
//! pointer and signal an ordinary, catchable Lisp error once less than
//! [`STACK_RESERVE`] bytes remain.
//!
//! On `wasm32-unknown-unknown` the Rust stack is a "shadow stack" in linear
//! memory, 1 MiB by default, placed below the static data (`--stack-first`);
//! overflowing it is an out-of-bounds trap, which is equally fatal because
//! WebAssembly cannot unwind. There the low bound is the linker-defined
//! `__stack_low` static. On native targets the low bound is a thread-local
//! recorded by [`note_stack`], which every thread the library starts with a
//! known stack size calls first thing (see [`note_stack`]); on a thread whose
//! bounds are not known (an embedder's own thread) the limit stays 0 —
//! "unknown" — and only the depth counters guard it.
//!
//! The recursive entry points (each `eval` frame, each typed call, each
//! reader nesting level) call [`exhausted`] and refuse to go deeper.
//!
//! This bounds the shadow stack only. The engine's own native stack (V8's is
//! about 1 MiB) holds the WebAssembly call frames themselves and cannot be read
//! from inside the module; the typed-call cap is sized for it. See
//! `docs/wasm.md`.

/// Bytes kept free below the deepest frame allowed to start: room for the
/// frames between two checks plus building and returning the error. Debug
/// builds have much larger frames, so they keep a larger reserve. Measured
/// (#820): the largest stack drop between two consecutive `exhausted()`
/// checks was 5,488 bytes in a release build and 103,392 bytes in a debug
/// build over the deepest recursion shapes (funcall, mapcar, let/cond/
/// progn nests), so these reserves are ~190x and ~80x that, leaving ample
/// room for building and signalling the error below the last check.
#[cfg(target_arch = "wasm32")]
pub const STACK_RESERVE: usize = 128 * 1024;
/// See the `wasm32` constant of the same name.
#[cfg(all(not(target_arch = "wasm32"), not(debug_assertions)))]
pub const STACK_RESERVE: usize = 1024 * 1024;
/// See the `wasm32` constant of the same name.
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
pub const STACK_RESERVE: usize = 8 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
unsafe extern "C" {
    /// Lowest address of the shadow stack, defined by `wasm-ld`.
    static __stack_low: u8;
}

/// The current shadow-stack pointer: the address of a local the compiler
/// must place in linear memory.
#[cfg(target_arch = "wasm32")]
#[inline(always)]
fn stack_pointer() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// The current native-stack pointer: the address of a local. Stacks grow
/// downward on every supported native target, so a smaller address means
/// less stack left.
#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
fn stack_pointer() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// Bytes of shadow stack left below the current frame.
#[cfg(target_arch = "wasm32")]
pub fn remaining() -> usize {
    // Taking the address of an extern static needs no `unsafe`; it is never read.
    let low = &raw const __stack_low as usize;
    stack_pointer().saturating_sub(low)
}

/// Bytes of native stack left below the current frame, relative to the low
/// limit recorded by [`note_stack`]. `usize::MAX` when the bounds of this
/// thread are not known (an embedder's own thread).
#[cfg(not(target_arch = "wasm32"))]
pub fn remaining() -> usize {
    STACK_LIMIT.with(|l| {
        let limit = l.get();
        if limit == 0 {
            usize::MAX
        } else {
            (stack_pointer() + STACK_RESERVE).saturating_sub(limit)
        }
    })
}

/// True when fewer than [`STACK_RESERVE`] bytes of stack remain, so a
/// recursive entry point must refuse to go deeper.
#[cfg(target_arch = "wasm32")]
#[inline]
pub fn exhausted() -> bool {
    remaining() < STACK_RESERVE
}

#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// The address below which this thread refuses to recurse: the end of its
    /// stack, recorded by [`note_stack`], plus [`STACK_RESERVE`]; 0 means "unknown" (an embedder's own thread, where
    /// only the depth counters guard recursion).
    static STACK_LIMIT: Cell<usize> = const { Cell::new(0) };
}

/// Record the stack bounds of the current thread, for a thread the library
/// starts with a known stack size: call it FIRST THING in the spawned
/// closure, before any Lisp runs, e.g.
///
/// ```ignore
/// std::thread::Builder::new()
///     .stack_size(512 * 1024 * 1024)
///     .spawn(|| {
///         lamedh::stack::note_stack(512 * 1024 * 1024);
///         // ... run the interpreter ...
///     })
///     .unwrap();
/// ```
///
/// `size` is the stack size the thread was started with. The low limit is
/// the address of a local here, minus `size`, plus [`PRE_USE_MARGIN`] for
/// the stack the thread already used before this call (thread bootstrap and
/// whatever ran before the closure). The library calls this itself in
/// `with_large_stack`, in the `spawn` builtin's thread, and in the sealed
/// bulk-op worker pool; embedders who run the interpreter on a thread they
/// spawned with `Builder::stack_size(...)` should call it the same way.
/// Where the bounds are not known (an embedder's thread that was not
/// started with a known size) nothing changes: [`exhausted`] stays `false`
/// and the depth counters alone guard recursion.
///
/// Of a stack smaller than about 4 MiB (18 MiB in a debug build), half is kept
/// free instead of the usual margin and reserve.
///
/// A nested `with_large_stack` starts a new thread, so each thread has its
/// own limit.
#[cfg(not(target_arch = "wasm32"))]
pub fn note_stack(size: usize) {
    // A small stack keeps half of itself; the full reserve would leave nothing.
    let kept = (PRE_USE_MARGIN + STACK_RESERVE).min(size / 2);
    let low = stack_pointer().saturating_sub(size).saturating_add(kept);
    // A later call on the same thread starts lower on the stack, so its
    // estimate is too low: the highest one stands.
    STACK_LIMIT.with(|l| l.set(l.get().max(low)));
}

/// On wasm32 the linker gives the bounds, so there is nothing to record.
#[cfg(target_arch = "wasm32")]
pub fn note_stack(_size: usize) {}

/// Margin added by [`note_stack`] for the stack the thread used before the
/// call (thread bootstrap, closure prologue): 1 MiB, comfortably more than a
/// fresh thread's startup path uses, and negligible against the multi-hundred
/// MiB stacks the interpreter runs on.
#[cfg(not(target_arch = "wasm32"))]
pub const PRE_USE_MARGIN: usize = 1024 * 1024;

/// Native targets: true when this thread's stack bounds are known (see
/// [`note_stack`]) and fewer than [`STACK_RESERVE`] bytes remain above the
/// recorded low limit. One thread-local read and one comparison; on a thread
/// whose bounds were never recorded it is a constant `false`.
#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
pub fn exhausted() -> bool {
    // An unknown limit is 0, and no address is below that.
    stack_pointer() < STACK_LIMIT.get()
}

/// The error message for a refused recursion, shared by every entry point.
pub(crate) const EXHAUSTED_MESSAGE: &str =
    "stack exhausted: recursion too deep for the host stack; rewrite iteratively";
