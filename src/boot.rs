//! Boot-cost controls for loading the embedded standard library.
//!
//! Every plain `defun` routes through `$defun-auto-compile`, which runs the
//! typed tier's defun-time analysis (`jit-optimize` -> `optimize_function`):
//! a full HM check of the body, then a monomorphic compile check. For a user
//! definition that is the point. For the embedded stdlib it was ~40% of the
//! whole boot (590M of 1.45G instructions at 0.5.0 `8d7b49a`) to analyze
//! ~1,465 definitions of which 14 come out native; every other verdict is
//! `Checked`/`TypeError`, whose only effect is `jit_retire(name)` -- a no-op
//! for a name with no typed edition.
//!
//! While an embedded stdlib source is being evaluated ([`EmbeddedLoad`]),
//! `optimize_function` therefore analyzes only the names in
//! [`STDLIB_NATIVE_DEFUNS`] and retires every other name without analysis.
//! The result is observably identical to the eager load:
//!
//! - a listed name gets the real analysis, at the same point in the load, so
//!   it becomes native exactly when it did before;
//! - an unlisted name would have been retired anyway (non-native verdict);
//! - the analysis itself is pure (it only reads the world), so skipping it
//!   changes no other state.
//!
//! The list is a recorded build artifact, not a judgement: `tests/
//! test_boot_analysis.rs` reruns the eager analysis over every embedded load
//! order (`with_stdlib`, and the Prelude plus each optional module by
//! `require`) and fails, naming the names, if any of them goes native while
//! missing from the list or if a listed name no longer goes native. Even a
//! stale list cannot produce a wrong answer: a native membrane falls back to
//! the same closure, so a missed name only loses the native fast path.
//!
//! This is not a verdict cache (`lib/46-hm-check.lisp` forbids those): no
//! verdict is stored or served. Analysis is simply not requested for
//! definitions whose outcome is fixed by the embedded sources themselves.

use std::cell::Cell;

/// Embedded-stdlib `defun`s whose defun-time analysis comes out `Native`
/// under some embedded load order. Kept sorted; verified by
/// `tests/test_boot_analysis.rs`.
pub const STDLIB_NATIVE_DEFUNS: &[&str] = &[
    "ABS",
    "HM-EXACT-F64-LITERAL-P",
    "HTTP:$HTTP-NO-BODY-STATUS-P",
    "JSON:$JSON-HEX-DIGIT-CODE",
    "MINUSP",
    "ONEP",
    "RECIP",
    "URL:$URL-QUERY-COMPONENT-SAFE-P",
    "URL:$URL-SCHEME-CHAR-P",
    "URL:$URL-UNRESERVED-P",
];

thread_local! {
    /// Depth of nested embedded-source evaluation on this thread.
    static EMBEDDED_DEPTH: Cell<u32> = const { Cell::new(0) };
    /// Test hook: when false, embedded loads analyze every definition, as
    /// before this optimization.
    static DEFER: Cell<bool> = const { Cell::new(true) };
    /// Test hook: when `Some`, every name whose defun-time analysis comes out
    /// native during an embedded load is appended.
    static NATIVE_LOG: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// RAII marker: an embedded stdlib source is being evaluated on this thread.
/// Restores the previous state on drop, including on error unwinding.
pub(crate) struct EmbeddedLoad(());

impl EmbeddedLoad {
    pub(crate) fn enter() -> Self {
        EMBEDDED_DEPTH.with(|d| d.set(d.get() + 1));
        EmbeddedLoad(())
    }
}

impl Drop for EmbeddedLoad {
    fn drop(&mut self) {
        EMBEDDED_DEPTH.with(|d| d.set(d.get() - 1));
    }
}

/// Should defun-time analysis of `name` be skipped (the name retired
/// without analysis)? True only inside an embedded load, for an unlisted name.
pub(crate) fn skip_defun_analysis(name: &str) -> bool {
    EMBEDDED_DEPTH.with(|d| d.get() > 0)
        && DEFER.with(|f| f.get())
        && STDLIB_NATIVE_DEFUNS.binary_search(&name).is_err()
}

/// Record a native outcome during an embedded load (test hook; a no-op
/// unless [`record_embedded_natives`] armed it).
pub(crate) fn note_native(name: &str) {
    if EMBEDDED_DEPTH.with(|d| d.get() > 0) {
        NATIVE_LOG.with(|l| {
            if let Some(v) = l.borrow_mut().as_mut() {
                v.push(name.to_string());
            }
        });
    }
}

/// Test hook: `false` makes embedded loads on this thread analyze every
/// definition (the pre-optimization behavior). Returns the previous value.
#[doc(hidden)]
pub fn set_defer_embedded_analysis(on: bool) -> bool {
    DEFER.with(|f| f.replace(on))
}

/// Test hook: start (`true`) or stop (`false`) recording the names that go
/// native during embedded loads on this thread. Stopping returns the log.
#[doc(hidden)]
pub fn record_embedded_natives(on: bool) -> Vec<String> {
    NATIVE_LOG.with(|l| {
        let mut slot = l.borrow_mut();
        let prev = slot.take().unwrap_or_default();
        if on {
            *slot = Some(Vec::new());
        }
        prev
    })
}

/// True when `src` is the text of an embedded stdlib source.
pub(crate) fn is_embedded_source(src: &str) -> bool {
    crate::embedded_sources().any(|s| s.len() == src.len() && s == src)
}

/// The names `require` resolves to embedded optional modules (test support).
#[doc(hidden)]
pub fn embedded_module_names() -> Vec<&'static str> {
    crate::OPTIONAL_MODULES.iter().map(|(n, _, _)| *n).collect()
}
