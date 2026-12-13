//! Native-stack headroom checks for `wasm32` (#619, #652).
//!
//! Under `wasm32-unknown-unknown` the Rust stack is a "shadow stack" in linear
//! memory, 1 MiB by default, placed below the static data (`--stack-first`).
//! Overflowing it is an out-of-bounds trap, and a trap is fatal to the
//! instance: WebAssembly cannot unwind, so `RefCell` borrows held at the trap
//! are never released. Depth counters (`set_eval_depth_limit`,
//! `set_typed_call_depth_limit`, the reader's nesting limit) bound recursion in
//! frames, but the stack used per frame varies by a factor of several between
//! recursion shapes, so no single count is both safe and generous.
//!
//! [`exhausted`] reads the stack pointer instead. The recursive entry points
//! (each `eval` frame, each typed call, each reader nesting level) call it and
//! signal an ordinary, catchable Lisp error once less than
//! [`STACK_RESERVE`] bytes remain. On every other target it is a constant
//! `false` and compiles away.
//!
//! This bounds the shadow stack only. The engine's own native stack (V8's is
//! about 1 MiB) holds the WebAssembly call frames themselves and cannot be read
//! from inside the module; the typed-call cap is sized for it. See
//! `docs/wasm.md`.

/// Bytes kept free below the deepest frame allowed to start: room for the
/// frames between two checks plus building and returning the error.
#[cfg(target_arch = "wasm32")]
pub const STACK_RESERVE: usize = 128 * 1024;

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

/// Bytes of shadow stack left below the current frame.
#[cfg(target_arch = "wasm32")]
pub fn remaining() -> usize {
    // Taking the address of an extern static needs no `unsafe`; it is never read.
    let low = &raw const __stack_low as usize;
    stack_pointer().saturating_sub(low)
}

/// True when fewer than [`STACK_RESERVE`] bytes of stack remain, so a
/// recursive entry point must refuse to go deeper.
#[cfg(target_arch = "wasm32")]
#[inline]
pub fn exhausted() -> bool {
    remaining() < STACK_RESERVE
}

/// Native targets: the host sizes the thread stack and the depth limits
/// guard it, so this is always `false`.
#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
pub const fn exhausted() -> bool {
    false
}

/// The error message for a refused recursion, shared by every entry point.
pub(crate) const EXHAUSTED_MESSAGE: &str =
    "stack exhausted: recursion too deep for the host stack; rewrite iteratively";
