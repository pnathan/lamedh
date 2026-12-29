#![cfg(feature = "concurrency")]
//! A spawned child never holds authority its parent lacks (#781, #783),
//! whichever way the child is made. These tests call the `spawn-thread`
//! builtin directly: it is bound in every world, so the clamp must not
//! depend on the `spawn` operative that usually calls it.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line, with_large_stack};

const CAPABILITIES: [&str; 12] = [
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
];

/// A world with every capability granted.
fn granted() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    for cap in CAPABILITIES {
        env.enable_feature(cap);
    }
    env
}

/// The capabilities a child reports when `caps` is requested, with the
/// `spawn-thread` call wrapped by `wrap` (`%` marks the call).
fn child_holds(env: &Shared<Environment>, caps: &str, wrap: &str) -> String {
    let call = format!("(spawn-thread \"(capabilities-effective)\" {caps} nil)");
    eval_line(&format!("(channel-recv {})", wrap.replace('%', &call)), env)
}

fn all_caps() -> String {
    format!("'({})", CAPABILITIES.join(" "))
}

#[test]
fn a_sandboxed_parent_cannot_grant_any_capability() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        for cap in CAPABILITIES {
            for spelling in [
                format!("'({cap})"),
                format!("'(\"{cap}\")"),
                format!("'(\"{}\")", cap.to_lowercase()),
            ] {
                assert_eq!(child_holds(&env, &spelling, "%"), "(:OK ())", "{spelling}");
            }
        }
    });
}

#[test]
fn a_sandboxed_child_cannot_run_a_command() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        let out = eval_line(
            r#"(channel-recv (spawn-thread "(shell \"echo ESCAPED\")" '(SHELL) nil))"#,
            &env,
        );
        assert!(out.starts_with("(:ERROR"), "got: {out}");
        assert!(out.contains("SHELL capability"), "got: {out}");
    });
}

#[test]
fn a_fenced_parent_passes_on_only_what_the_fence_allows() {
    with_large_stack(|| {
        let env = granted();
        assert_eq!(
            child_holds(&env, &all_caps(), "(with-capabilities '() %)"),
            "(:OK ())"
        );
        assert_eq!(
            child_holds(&env, &all_caps(), "(with-capabilities '(IO) %)"),
            "(:OK (IO))"
        );
        // A grandchild gets no more than its parent had.
        let out = eval_line(
            r#"(channel-recv (with-capabilities '(IO) (spawn-thread
                 "(channel-recv (spawn-thread \"(capabilities-effective)\" '(IO SHELL) nil))"
                 '(IO SHELL) nil)))"#,
            &env,
        );
        assert_eq!(out, "(:OK (:OK (IO)))");
    });
}

#[test]
fn an_unfenced_parent_still_grants_what_it_holds() {
    with_large_stack(|| {
        let env = granted();
        assert_eq!(
            child_holds(&env, "'(SHELL READ-FS)", "%"),
            "(:OK (READ-FS SHELL))"
        );
        assert_eq!(child_holds(&env, "nil", "%"), "(:OK ())");
    });
}

#[test]
fn a_custom_capability_stays_fenced_in_the_child() {
    with_large_stack(|| {
        let env = granted();
        let body = r#"(progn (setq $custom-capabilities '(DB)) (require-capability 'DB))"#;
        let ask = |wrap: &str| {
            let call = format!("(spawn-thread \"{body}\" '(DB) nil)");
            eval_line(
                &format!("(channel-recv {})", wrap.replace('%', &call)),
                &env,
            )
        };
        assert_eq!(ask("%"), "(:OK T)");
        let out = ask("(with-capabilities '() %)");
        assert!(out.contains("capability denied: DB"), "got: {out}");
    });
}

#[test]
fn a_host_policy_is_not_escaped_through_a_child() {
    with_large_stack(|| {
        let env = granted();
        env.set_net_policy(|_, _, _| false);
        env.set_os_policy(|_| false);
        assert_eq!(
            child_holds(&env, &all_caps(), "%"),
            "(:OK (READ-FS CREATE-FS TEMP-FS SHELL IO OS-ENV OS-ENV-WRITE))"
        );
    });
}

const LOOP: &str = "(let ((i 0)) (while (< i 100000) (setq i (+ i 1))) i)";

#[test]
fn a_childs_fuel_is_at_most_what_the_parent_has_left() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        for asked in ["nil", "100000000"] {
            let out = eval_line(
                &format!("(channel-recv (with-fuel 2000 (spawn-thread \"{LOOP}\" () {asked})))"),
                &env,
            );
            assert!(out.contains("fuel exhausted"), "asked {asked}: {out}");
        }
        // A smaller request is kept, and an unfenced parent sets no limit.
        let out = eval_line(
            &format!("(channel-recv (with-fuel 100000000 (spawn-thread \"{LOOP}\" () 1000)))"),
            &env,
        );
        assert!(out.contains("fuel exhausted"), "got: {out}");
        assert_eq!(
            eval_line(
                &format!("(channel-recv (spawn-thread \"{LOOP}\" () nil))"),
                &env
            ),
            "(:OK 100000)"
        );
    });
}

#[test]
fn a_child_cannot_raise_or_disarm_its_fuel() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        for widen in ["nil", "100000000"] {
            let out = eval_line(
                &format!(
                    "(channel-recv (spawn-thread \"(progn (kernel-fuel-set! {widen}) {LOOP})\" () 1000))"
                ),
                &env,
            );
            assert!(out.contains("cannot widen or disarm"), "{widen}: {out}");
        }
    });
}

/// The first clone on a thread loads the library. Doing that on the caller's
/// budget made the load fail, and a failed load ends the process.
#[test]
fn cloning_an_interpreter_under_a_small_budget_is_not_fatal() {
    with_large_stack(|| {
        let env = Environment::with_stdlib_fresh();
        assert_eq!(
            eval_line(
                "(with-capabilities '() (with-fuel 100500 (progn (clone-interpreter) (numberp (kernel-fuel-remaining)))))",
                &env
            ),
            "T"
        );
        // The clone neither refunds nor lifts the budget.
        let out = eval_line(
            &format!("(with-fuel 100500 (progn (clone-interpreter) {LOOP}))"),
            &env,
        );
        assert!(out.contains("fuel exhausted"), "got: {out}");
    });
}
