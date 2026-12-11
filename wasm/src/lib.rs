//! A raw C-ABI harness that runs Lamedh in `wasm32-unknown-unknown` with no
//! imports, so plain `node` (or any WebAssembly host) can load it without
//! wasm-bindgen (#652, #653).
//!
//! It is the WASM port runner for the conformance corpus
//! (`conformance/ports/run-wasm.mjs`) and the harness behind the WASM
//! measurements in `docs/wasm.md`. It is not an embedding API: a real embedder
//! writes its own bindings (see `docs/embedding.md`).
//!
//! # Protocol
//!
//! Strings cross as UTF-8 bytes in linear memory. The host allocates a buffer
//! with [`lamedh_alloc`], writes the bytes, calls an entry point with
//! `(ptr, len)`, and frees the buffer with [`lamedh_free`]. Entry points that
//! produce text leave it in an output buffer the host reads with
//! [`lamedh_out_ptr`] and [`lamedh_out_len`]; it stays valid until the next
//! call. They return `0` on success and `1` when Lamedh signalled an error, in
//! which case the output is the error message.
//!
//! # Traps
//!
//! A WebAssembly trap (stack overflow, a Rust panic) cannot unwind: `RefCell`
//! borrows taken before it are never released, so the instance is unusable
//! afterwards. The host must drop it and instantiate the module again. See
//! `docs/wasm.md`.

use lamedh::environment::Environment;
use lamedh::{LispVal, Shared, eval_all, printer, reader};
use std::cell::RefCell;

const PROLOGUE: &str = include_str!("../../prologue.lisp");

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static WORLD: RefCell<Option<Shared<Environment>>> = const { RefCell::new(None) };
}

fn set_out(text: &str) {
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        o.clear();
        o.extend_from_slice(text.as_bytes());
    });
}

/// # Safety
/// `ptr..ptr+len` must be a live buffer from [`lamedh_alloc`].
unsafe fn input(ptr: *const u8, len: usize) -> String {
    // SAFETY: the caller passes a buffer it allocated with `lamedh_alloc` and
    // filled with `len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf8_lossy(bytes).into_owned()
}

/// A fresh standard-library world with `prologue.lisp`, as the Rust
/// conformance runner builds one. `with_stdlib` forks a per-thread prototype,
/// so only the first call pays for loading the standard library.
fn fresh_world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    eval_all(PROLOGUE, &env).expect("prologue.lisp evaluates");
    env
}

fn report(result: Result<Vec<LispVal>, lamedh::LispError>) -> i32 {
    match result {
        Ok(values) => {
            set_out(
                &values
                    .last()
                    .map_or_else(|| "NIL".to_string(), printer::print),
            );
            0
        }
        Err(e) => {
            set_out(&e.to_string());
            1
        }
    }
}

/// Allocate `len` bytes for the host to write input into.
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Free a buffer from [`lamedh_alloc`].
///
/// # Safety
/// `ptr` and `len` must be exactly what [`lamedh_alloc`] was called with and
/// returned, and the buffer must not be used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lamedh_free(ptr: *mut u8, len: usize) {
    // SAFETY: per the contract above, this rebuilds the Vec `lamedh_alloc` leaked.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len.max(1)) });
}

/// Address of the output text of the last call.
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

/// Length in bytes of the output text of the last call.
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// Load the standard library once, so later calls cost a fork, not a load.
/// Also creates the persistent world used by [`lamedh_eval`].
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_init() {
    let env = fresh_world();
    WORLD.with(|w| *w.borrow_mut() = Some(env));
}

/// Evaluate source in the persistent world (created on first use). The output
/// is the printed value of the last form, or the error message.
///
/// # Safety
/// `ptr..ptr+len` must be a live buffer from [`lamedh_alloc`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lamedh_eval(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: forwarded caller contract.
    let src = unsafe { input(ptr, len) };
    let env = WORLD.with(|w| w.borrow_mut().get_or_insert_with(fresh_world).clone());
    report(eval_all(&src, &env))
}

/// Evaluate source in a fresh standard-library world, as a conformance case
/// is evaluated. The world is dropped afterwards.
///
/// # Safety
/// `ptr..ptr+len` must be a live buffer from [`lamedh_alloc`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lamedh_eval_fresh(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: forwarded caller contract.
    let src = unsafe { input(ptr, len) };
    report(eval_all(&src, &fresh_world()))
}

fn json_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn parse_cases(text: &str) -> Result<String, String> {
    let env = Environment::with_stdlib();
    let forms = reader::read_all(text, &env).map_err(|e| format!("does not read: {e}"))?;
    let mut out = String::from("[");
    for (i, form) in forms.iter().enumerate() {
        let items = form
            .as_list_vec()
            .map_err(|e| format!("top-level form is not a list: {e}"))?;
        let is_case =
            matches!(items.first(), Some(LispVal::Symbol(s)) if s.borrow().name == "CASE");
        if !is_case || items.len() != 5 {
            return Err(format!(
                "form {} is not (case ID SPEC-REF SOURCE EXPECT): {}",
                i + 1,
                printer::print(form)
            ));
        }
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        for (j, item) in items[1..].iter().enumerate() {
            let LispVal::String(s) = item else {
                return Err(format!(
                    "case operand is not a string: {}",
                    printer::print(item)
                ));
            };
            if j > 0 {
                out.push(',');
            }
            json_string(&mut out, s);
        }
        out.push(']');
    }
    out.push(']');
    Ok(out)
}

/// Parse a conformance case file with Lamedh's own reader. The output is a
/// JSON array of `[id, spec, source, expect]` string arrays, or the error.
///
/// # Safety
/// `ptr..ptr+len` must be a live buffer from [`lamedh_alloc`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lamedh_parse_cases(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: forwarded caller contract.
    let text = unsafe { input(ptr, len) };
    match parse_cases(&text) {
        Ok(json) => {
            set_out(&json);
            0
        }
        Err(e) => {
            set_out(&e);
            1
        }
    }
}

/// Set the tree-walker's recursion limit; see `lamedh::set_eval_depth_limit`.
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_set_eval_depth_limit(limit: usize) {
    lamedh::set_eval_depth_limit(limit);
}

/// Set the typed-code call depth limit; see `lamedh::set_typed_call_depth_limit`.
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_set_typed_call_depth_limit(limit: usize) {
    lamedh::set_typed_call_depth_limit(limit);
}

/// Grant every capability the CLI grants by default (its
/// `DEFAULT_CAPABILITIES`) to the persistent world. The builtin sweep behind
/// `docs/wasm.md` uses it to reach the host-facing builtins.
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_enable_all_capabilities() {
    let env = WORLD.with(|w| w.borrow_mut().get_or_insert_with(fresh_world).clone());
    for cap in [
        "READ-FS",
        "CREATE-FS",
        "TEMP-FS",
        "SHELL",
        "IO",
        "NET-DNS",
        "NET-CONNECT",
        "NET-LISTEN",
        "OS-ENV",
        "OS-ENV-WRITE",
        "OS-PROCESS",
        "OS-SIGNAL",
    ] {
        env.enable_feature(cap);
    }
}

/// Emit the prototype wasm-tier module (#672) for typed function `name`. On
/// success the output buffer holds the module's bytes; on failure, the reason.
///
/// # Safety
/// `ptr..ptr+len` must be a live buffer from [`lamedh_alloc`].
#[cfg(feature = "wasm-tier")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lamedh_wasm_emit(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: forwarded caller contract.
    let name = unsafe { input(ptr, len) }.to_uppercase();
    let env = WORLD.with(|w| w.borrow_mut().get_or_insert_with(fresh_world).clone());
    match env.wasm_tier_emit(&name) {
        Ok(bytes) => {
            OUT.with(|o| *o.borrow_mut() = bytes);
            0
        }
        Err(e) => {
            set_out(&e);
            1
        }
    }
}

/// Install the function the host placed at `table_index` (instantiated from
/// the bytes [`lamedh_wasm_emit`] returned for `name`) as its wasm edition.
///
/// # Safety
/// `ptr..ptr+len` must be a live buffer from [`lamedh_alloc`], and
/// `table_index` must satisfy `Environment::wasm_tier_install`'s contract.
#[cfg(feature = "wasm-tier")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lamedh_wasm_install(
    ptr: *const u8,
    len: usize,
    table_index: usize,
) -> i32 {
    // SAFETY: forwarded caller contract.
    let name = unsafe { input(ptr, len) }.to_uppercase();
    let env = WORLD.with(|w| w.borrow_mut().get_or_insert_with(fresh_world).clone());
    // SAFETY: forwarded caller contract.
    match unsafe { env.wasm_tier_install(&name, table_index) } {
        Ok(()) => 0,
        Err(e) => {
            set_out(&e);
            1
        }
    }
}

// --- AOT stand-ins (#672 measurement only) -----------------------------------
//
// What a Rust module generated ahead of time from the same kernels would
// compile to, installed through the same table slot and ABI as an emitted
// edition: `(args: *const u64, ctx) -> word`, arrays as `[len, e0, e1, ...]`.
// Out-of-range `n` returns 0 here instead of reporting (measurement only).

#[cfg(feature = "wasm-tier")]
mod aot {
    unsafe fn f64s<'a>(w: u64) -> &'a mut [f64] {
        let p = w as usize as *mut u64;
        // SAFETY: a typed-array word points at `[len, e0, ...]`.
        unsafe { std::slice::from_raw_parts_mut(p.add(1) as *mut f64, *p as usize) }
    }
    unsafe fn f32s<'a>(w: u64) -> &'a mut [f32] {
        let p = w as usize as *mut u64;
        // SAFETY: as above, packed f32 elements.
        unsafe { std::slice::from_raw_parts_mut(p.add(1) as *mut f32, *p as usize) }
    }
    pub extern "C" fn dot(args: *const u64, _ctx: *const u8) -> u64 {
        // SAFETY: the membrane passes three words.
        let (a, b, n) = unsafe { (f64s(*args), f64s(*args.add(1)), *args.add(2) as usize) };
        if n > a.len() || n > b.len() {
            return 0;
        }
        let mut acc = 0.0f64;
        for i in 0..n {
            acc += a[i] * b[i];
        }
        acc.to_bits()
    }
    pub extern "C" fn fill(args: *const u64, _ctx: *const u8) -> u64 {
        // SAFETY: the membrane passes three words.
        let (a, b, n) = unsafe { (f64s(*args), f64s(*args.add(1)), *args.add(2) as usize) };
        if n > a.len() || n > b.len() {
            return 0;
        }
        for i in 0..n {
            a[i] = 0.5 * i as f64;
            b[i] = 2.0;
        }
        n as u64
    }
    pub extern "C" fn dot32(args: *const u64, _ctx: *const u8) -> u64 {
        // SAFETY: the membrane passes two words.
        let (a, b) = unsafe { (f32s(*args), f32s(*args.add(1))) };
        let mut acc = 0.0f32;
        for i in 0..a.len() {
            acc += a[i] * b[i];
        }
        u64::from(acc.to_bits())
    }
    pub extern "C" fn fill32(args: *const u64, _ctx: *const u8) -> u64 {
        // SAFETY: the membrane passes two words.
        let (a, b) = unsafe { (f32s(*args), f32s(*args.add(1))) };
        for i in 0..a.len() {
            a[i] = 0.5 * i as f32;
            b[i] = 2.0;
        }
        a.len() as u64
    }
}

/// Table index of AOT stand-in `which` (0 dot, 1 fill, 2 dot32, 3 fill32).
#[cfg(feature = "wasm-tier")]
#[unsafe(no_mangle)]
pub extern "C" fn lamedh_aot_index(which: u32) -> usize {
    type K = extern "C" fn(*const u64, *const u8) -> u64;
    let k: K = match which {
        0 => aot::dot,
        1 => aot::fill,
        2 => aot::dot32,
        _ => aot::fill32,
    };
    k as usize
}
