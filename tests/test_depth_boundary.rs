//! Exact recursion-limit boundary tests (#820 part 3): ONE counter and ONE
//! limit, shared by the tree-walker and compiled code on native targets.
//!
//! The default limit is profile-dependent (50,000 pending calls in release
//! builds, 4,000 in debug builds — debug frames cost ~10x more, see
//! `DEFAULT_EVAL_DEPTH_LIMIT`), so every boundary below is derived from
//! `lamedh::DEFAULT_EVAL_DEPTH_LIMIT` and tests the true boundary in
//! whichever profile it runs.
//!
//! Counting (verified against the CLI): `(f N)` below makes N+1 pending
//! calls at its deepest point (frames for n = N down to 0), and a top-level
//! call adds nothing beyond the callee's own unit. So `(f DEFAULT-1)` peaks
//! at exactly DEFAULT pending calls — allowed — and `(f DEFAULT)` needs
//! DEFAULT+1 — refused with a catchable `resource-exhausted` error. This is
//! the same contract the Lean host implements (50,000 calls allowed, one
//! more RESOURCE-EXHAUSTED); the measured Rust boundary is reported in the
//! PR body.
//!
//! One world per test function.

mod test_helpers;
#[cfg(not(target_arch = "wasm32"))]
use lamedh::DEFAULT_EVAL_DEPTH_LIMIT as DEFAULT;
use lamedh::{eval_line, with_large_stack};
use test_helpers::env_with_stdlib;

/// What `compiled-p` says of a compiled function.
const COMPILED: &str = if cfg!(feature = "jit") {
    "NATIVE"
} else {
    "CLOSURE"
};

/// Every cost-one interpreted shape: one pending call per level, so
/// `(SHAPE N)` makes N+1 pending calls like the direct shape.
const SHAPE_DEFS: &str = "\
(defun b-direct (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (b-direct (- n 1)))))
(defun b-funcall (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (funcall (function b-funcall) (- n 1)))))
(defun b-apply (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (apply (function b-apply) (list (- n 1))))))
(defun b-mapcar (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (car (mapcar (function b-mapcar) (list (- n 1)))))))
(defun b-let (n) (declare (no-compile)) (if (= n 0) 0 (let ((m (- n 1))) (+ 1 (b-let m)))))
(defun b-hcase (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (handler-case (b-hcase (- n 1)) (error (e) (error e))))))
(defun b-eval (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (eval (list 'b-eval (- n 1))))))
(defmacro b-mac-m (x) (list 'b-mac x))
(defun b-mac (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (b-mac-m (- n 1)))))
";

#[cfg(not(target_arch = "wasm32"))]
const SHAPES: &[&str] = &[
    "b-direct",
    "b-funcall",
    "b-apply",
    "b-mapcar",
    "b-let",
    "b-hcase",
    "b-eval",
    "b-mac",
];

/// Probe one failing call: returns the printed `(LIMITED "<message>")` when
/// the error is the catchable `resource-exhausted` recursion-limit error, or
/// `(OTHER "<message>")` for anything else — class and message in one run.
fn probe_failure(call: &str, env: &lamedh::Shared<lamedh::environment::Environment>) -> String {
    eval_line(
        &format!(
            "(handler-case {call} \
               (resource-exhausted (e) (list 'limited (princ-to-string e))) \
               (error (e) (list 'other (princ-to-string e))))"
        ),
        env,
    )
}

/// The failure must be the catchable `resource-exhausted` recursion-limit
/// error naming the one limit — not a stack fault, not another condition.
#[cfg(not(target_arch = "wasm32"))]
fn expect_limit_error(out: &str, what: &str) {
    assert!(
        out.starts_with("(LIMITED")
            && out.contains(&format!(
                "recursion limit exceeded ({DEFAULT} pending calls)"
            )),
        "{what}: expected the recursion-limit error at {DEFAULT}, got: {out}"
    );
}

/// Native targets: every cost-one interpreted shape hits the exact boundary
/// at the default limit. (On wasm32 the default 500 is calibrated for the
/// small host stack, and the expensive shapes reach the stack guard first —
/// see the wasm32 test below, which checks the boundary at a lowered limit.)
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn interpreted_shapes_hit_the_exact_boundary() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        lamedh::eval_all(SHAPE_DEFS, &env).unwrap();
        for shape in SHAPES {
            // DEFAULT-1 pending calls (N = DEFAULT-2): works.
            assert_eq!(
                eval_line(&format!("({shape} {})", DEFAULT - 2), &env),
                (DEFAULT - 2).to_string(),
                "{shape} at DEFAULT-1 pending calls"
            );
            // Exactly DEFAULT pending calls (N = DEFAULT-1): works.
            assert_eq!(
                eval_line(&format!("({shape} {})", DEFAULT - 1), &env),
                (DEFAULT - 1).to_string(),
                "{shape} at exactly DEFAULT pending calls"
            );
            // DEFAULT+1 pending calls (N = DEFAULT): catchable error, class
            // and message checked in one run.
            let out = probe_failure(&format!("({shape} {DEFAULT})"), &env);
            expect_limit_error(&out, shape);
        }
    });
}

/// wasm32: the boundary mechanics at a lowered limit (100), which the small
/// host stack holds for every shape — the default 500 is calibrated for
/// plain `eval` recursion, and the expensive shapes reach the stack guard
/// first at the default.
#[cfg(target_arch = "wasm32")]
#[test]
fn interpreted_shapes_hit_the_exact_boundary_at_a_lowered_limit_on_wasm32() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line("(set-eval-depth-limit! 100)", &env);
        lamedh::eval_all(SHAPE_DEFS, &env).unwrap();
        for shape in ["b-direct", "b-funcall", "b-mapcar"] {
            // (shape 99) = 100 pending calls: exactly at the limit, works.
            assert_eq!(
                eval_line(&format!("({shape} 99)"), &env),
                "99",
                "{shape} at 100"
            );
            let out = probe_failure(&format!("({shape} 100)"), &env);
            assert!(
                out.starts_with("(LIMITED")
                    && out.contains("recursion limit exceeded (100 pending calls)"),
                "{shape} at 101: {out}"
            );
        }
    });
}

/// Native targets: the compiled tier shares the one limit, so it hits the
/// same exact boundary. (wasm32 keeps the tiers' separate limits — see the
/// wasm32 test below.)
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_compiled_tier_hits_the_same_boundary() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        // Auto-compiled (no declare): the same linear recursion takes the
        // typed path — NATIVE with default features, CLOSURE without.
        eval_line(
            "(defun b-comp (n) (if (= n 0) 0 (+ 1 (b-comp (- n 1)))))",
            &env,
        );
        assert_eq!(eval_line("(compiled-p 'b-comp)", &env), COMPILED);
        // Same counting as the interpreted tier: root unit + one per level.
        assert_eq!(
            eval_line(&format!("(b-comp {})", DEFAULT - 1), &env),
            (DEFAULT - 1).to_string(),
            "compiled at exactly DEFAULT pending calls"
        );
        let out = probe_failure(&format!("(b-comp {DEFAULT})"), &env);
        expect_limit_error(&out, "compiled tier at DEFAULT+1");
        // One counter, one limit, one message: the compiled tier reports the
        // same pending-calls error the tree-walker raises.
        let msg = probe_failure("(b-comp 1000000)", &env);
        expect_limit_error(&msg, "compiled tier");
    });
}

/// Native targets: the boundary is exact across the crossing, including
/// refusal of the compiled root call itself.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_boundary_is_exact_across_the_interpreted_compiled_crossing() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        // Interpreted recursion whose base case calls the compiled one.
        eval_line(
            "(defun b-mix-i (n) (declare (no-compile)) \
               (if (= n 0) (b-mix-c 0) (+ 1 (b-mix-i (- n 1)))))",
            &env,
        );
        eval_line(
            "(defun b-mix-c (n) (if (= n 0) 0 (+ 1 (b-mix-c (- n 1)))))",
            &env,
        );
        assert_eq!(eval_line("(compiled-p 'b-mix-c)", &env), COMPILED);
        // DEFAULT-1 interpreted frames, then the compiled root: its own unit
        // is the DEFAULT-th pending call — allowed, and the body runs.
        assert_eq!(
            eval_line(&format!("(b-mix-i {})", DEFAULT - 2), &env),
            (DEFAULT - 2).to_string()
        );
        // DEFAULT interpreted frames, then the compiled root: its unit would
        // be the DEFAULT+1-th pending call — refused AT THE CROSSING (the
        // root call is checked, not just the nested ones), catchably.
        let out = probe_failure(&format!("(b-mix-i {})", DEFAULT - 1), &env);
        expect_limit_error(&out, "crossing at DEFAULT+1");
        // And a mixed recursion whose total is exactly DEFAULT works while
        // one more compiled level fails: half interpreted, half compiled.
        let half = (DEFAULT - 2) / 2;
        eval_line(
            &format!(
                "(defun b-mix-i2 (n) (declare (no-compile)) \
                   (if (= n 0) (b-mix-c {half}) (+ 1 (b-mix-i2 (- n 1)))))"
            ),
            &env,
        );
        // (b-mix-i2 half) = half+1 interpreted + half+1 compiled = DEFAULT.
        assert_eq!(
            eval_line(&format!("(b-mix-i2 {half})"), &env),
            (DEFAULT - 2).to_string(),
            "mixed total exactly DEFAULT"
        );
        eval_line(
            &format!(
                "(defun b-mix-i3 (n) (declare (no-compile)) \
                   (if (= n 0) (b-mix-c {}) (+ 1 (b-mix-i3 (- n 1)))))",
                half + 1
            ),
            &env,
        );
        let out = probe_failure(&format!("(b-mix-i3 {half})"), &env);
        expect_limit_error(&out, "mixed total DEFAULT+1");
    });
}

#[cfg(target_arch = "wasm32")]
#[test]
fn the_compiled_tier_keeps_its_own_budget_on_wasm32() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        // wasm32 keeps the tiers' separate limits (500 interpreted / 200
        // compiled): the compiled tier gets its own budget of 200 calls
        // beyond the entry depth, not the interpreter's one limit.
        eval_line(
            "(defun b-comp (n) (if (= n 0) 0 (+ 1 (b-comp (- n 1)))))",
            &env,
        );
        assert_eq!(eval_line("(compiled-p 'b-comp)", &env), COMPILED);
        assert_eq!(eval_line("(b-comp 100)", &env), "100");
        let out = probe_failure("(b-comp 300)", &env);
        assert!(
            out.starts_with("(LIMITED") && out.contains("pending calls"),
            "compiled past its own budget on wasm32: {out}"
        );
    });
}

#[cfg(target_arch = "wasm32")]
#[test]
fn the_crossing_gives_compiled_code_its_own_budget_on_wasm32() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line(
            "(defun b-mix-i (n) (declare (no-compile)) \
               (if (= n 0) (b-mix-c 100) (+ 1 (b-mix-i (- n 1)))))",
            &env,
        );
        eval_line(
            "(defun b-mix-c (n) (if (= n 0) 0 (+ 1 (b-mix-c (- n 1)))))",
            &env,
        );
        // 451 interpreted frames (under the 500 interpreted limit) followed
        // by 101 compiled ones: the compiled tier gets its own 200-call
        // budget beyond the entry depth, so the mixed recursion fits — as it
        // did before #820 part 2 sealed the counter across the boundary.
        // (On native targets the one shared limit refuses this shape; see
        // the native crossing test.)
        assert_eq!(eval_line("(b-mix-i 450)", &env), "550");
    });
}

/// Native targets: the boundary also holds under a fuel fence. (wasm32 is
/// covered by test_depth_unit.rs's fuel test at a lowered limit.)
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_boundary_holds_under_a_fuel_fence() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line(
            "(defun b-fuel (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (b-fuel (- n 1)))))",
            &env,
        );
        // A budget far above what DEFAULT levels cost (measured: ~11k kernel
        // steps per level in the worst shape, so 1G covers 50,000 levels).
        const FUEL: &str = "1000000000";
        assert_eq!(
            eval_line(
                &format!("(with-fuel {FUEL} (b-fuel {}))", DEFAULT - 1),
                &env
            ),
            (DEFAULT - 1).to_string(),
            "under fuel at exactly DEFAULT"
        );
        let out = probe_failure(&format!("(with-fuel {FUEL} (b-fuel {DEFAULT}))"), &env);
        expect_limit_error(&out, "under fuel at DEFAULT+1");
    });
}
