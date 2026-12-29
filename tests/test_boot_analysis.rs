//! The embedded stdlib skips defun-time analysis for every name outside
//! `lamedh::boot::STDLIB_NATIVE_DEFUNS` (see `src/boot.rs`). This verifies the
//! list against a full eager analysis over every embedded load order, and
//! that the deferred load makes exactly the same names native.

use lamedh::boot;
use lamedh::environment::Environment;
use std::collections::BTreeSet;

fn natives_of(load: impl FnOnce()) -> BTreeSet<String> {
    boot::record_embedded_natives(true);
    load();
    boot::record_embedded_natives(false).into_iter().collect()
}

/// Every name that goes native under eager analysis, across `with_stdlib`
/// and the Prelude plus each optional module required alone.
fn eager_natives() -> BTreeSet<String> {
    let prev = boot::set_defer_embedded_analysis(false);
    let mut all = natives_of(|| {
        Environment::with_stdlib_fresh();
    });
    all.extend(natives_of(|| {
        Environment::with_prelude_fresh();
    }));
    for module in boot::embedded_module_names() {
        let env = Environment::with_prelude();
        all.extend(natives_of(|| {
            // Some optional modules are not requirable in isolation (their
            // load-time dependencies are undeclared; see OPTIONAL_MODULES).
            // Whatever loaded before the failure still counts.
            let _ = lamedh::require_module(module, &env);
        }));
    }
    boot::set_defer_embedded_analysis(prev);
    all
}

#[test]
fn stdlib_native_list_matches_eager_analysis() {
    lamedh::with_large_stack(|| {
        let list: BTreeSet<String> = boot::STDLIB_NATIVE_DEFUNS
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut sorted = boot::STDLIB_NATIVE_DEFUNS.to_vec();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            boot::STDLIB_NATIVE_DEFUNS,
            "STDLIB_NATIVE_DEFUNS must stay sorted (binary search)"
        );
        let eager = eager_natives();
        let missing: Vec<_> = eager.difference(&list).collect();
        let stale: Vec<_> = list.difference(&eager).collect();
        assert!(
            missing.is_empty() && stale.is_empty(),
            "update lamedh::boot::STDLIB_NATIVE_DEFUNS: add {missing:?}, remove {stale:?}"
        );
    });
}

#[test]
fn deferred_stdlib_load_makes_the_same_names_native() {
    lamedh::with_large_stack(|| {
        let prev = boot::set_defer_embedded_analysis(false);
        let eager = natives_of(|| {
            Environment::with_stdlib_fresh();
        });
        boot::set_defer_embedded_analysis(true);
        let deferred = natives_of(|| {
            Environment::with_stdlib_fresh();
        });
        boot::set_defer_embedded_analysis(prev);
        assert_eq!(eager, deferred);
        assert!(!deferred.is_empty());
    });
}

#[test]
fn listed_stdlib_function_is_still_native_and_user_defuns_still_analyzed() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib_fresh();
        // ABS is listed: still a native membrane after the deferred load.
        let abs = lamedh::eval_str("(abs -3)", &env).unwrap();
        assert_eq!(lamedh::printer::print(&abs), "3");
        let r = lamedh::eval_str("(jit-optimize abs)", &env).unwrap();
        assert!(lamedh::printer::print(&r).contains("native"), "{r:?}");
        // A user defun outside any embedded load is analyzed as before.
        lamedh::eval_str("(defun user-inc (x) (+ x 1))", &env).unwrap();
        let r = lamedh::eval_str("(user-inc 41)", &env).unwrap();
        assert_eq!(lamedh::printer::print(&r), "42");
        let r = lamedh::eval_str("(jit-optimize user-inc)", &env).unwrap();
        assert!(
            lamedh::printer::print(&r).contains("already compiled"),
            "user defun was not analyzed at definition time: {r:?}"
        );
    });
}
