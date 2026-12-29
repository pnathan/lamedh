//! A world (an `Environment` and everything reachable from it: symbols,
//! function cells, the JIT registry, every `LispVal`) is confined to the
//! thread that made it, in the default build and under `arc-val`.
//!
//! Cross-world `SET` (#797/#882) writes a foreign dynamic symbol's own cell,
//! and the typed registry of the world that owns that symbol is not retired.
//! That is sound only because both worlds then run on one thread: no other
//! thread can read the cell mid-write or hold the owner's typed handle while
//! it goes stale. `spawn` and channels carry values as printed text, and
//! `with_large_stack` requires a `Send` closure, so no public path moves a
//! world across threads while these types stay `!Send` and `!Sync`.
//!
//! If one of these assertions stops compiling, worlds have become shareable
//! across threads: revisit cross-world `SET` and registry retirement before
//! relaxing it.

/// Compile-time proof that `$t` implements none of the listed auto traits.
/// The method path is ambiguous (and fails to compile) exactly when `$t`
/// implements the trait, the same technique as `static_assertions`'
/// `assert_not_impl_any!`, with no dependency.
macro_rules! assert_not_impl {
    ($t:ty: $($tr:path),+) => {
        $({
            trait AmbiguousIfImpl<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
            #[allow(dead_code)]
            struct Invalid;
            impl<T: ?Sized + $tr> AmbiguousIfImpl<Invalid> for T {}
            let _ = <$t as AmbiguousIfImpl<_>>::some_item;
        })+
    };
}

#[test]
fn a_world_cannot_leave_its_thread() {
    assert_not_impl!(lamedh::environment::Environment: Send, Sync);
    assert_not_impl!(lamedh::Shared<lamedh::environment::Environment>: Send, Sync);
}

#[test]
fn symbols_and_values_cannot_leave_their_thread() {
    assert_not_impl!(lamedh::Symbol: Sync);
    assert_not_impl!(lamedh::Shared<lamedh::SharedCell<lamedh::Symbol>>: Send, Sync);
    assert_not_impl!(lamedh::LispVal: Send, Sync);
}

#[test]
fn a_typed_handle_cannot_be_shared_across_threads() {
    // The handle is a name plus cached id/generation `Cell`s: it can be
    // moved, but it is useless without an `Environment`, which cannot follow.
    assert_not_impl!(lamedh::environment::JitFnHandle: Sync);
}
