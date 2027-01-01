//! Issue #438: boundary-guard elision for leaf callees.
//!
//! A native call to a *leaf* — a callee whose compiled body has no
//! `Core::Call` — drops `jit_enter_call`/`jit_exit_call` and
//! `jit_resolve_pending_tail`, and a tail call to a leaf becomes a plain
//! direct call. These tests pin the semantics that must survive: results,
//! the recursion limit, metered (fuel) calls, and — the dangerous case — a
//! leaf redefined into a callee that parks a cross-function tail call, which
//! must make its native callers rebuild their guards.
//!
//! `BIG` is deliberately over the Core inliner's size threshold, so calls to
//! it stay real calls (the inliner already erases calls to small leaves).
#![cfg(feature = "jit")]

use lamedh::environment::Environment;
use lamedh::{Shared, eval_all, eval_str, native_entry};

fn print_of(src: &str, env: &Shared<Environment>) -> String {
    lamedh::printer::print(&eval_str(src, env).expect(src))
}

const BIG_LEAF: &str = "(defun-typed (big int64) ((x int64))
   (let ((a (* x 3)) (b (+ x 7)) (c (- x 2)))
     (+ (* a b) (* b c) (* a c) (* a a) (* b b) (* c c) x 1)))";

/// Rust twin of `BIG_LEAF`.
fn big(x: i64) -> i64 {
    let (a, b, c) = (x * 3, x + 7, x - 2);
    a * b + b * c + a * c + a * a + b * b + c * c + x + 1
}

/// `name`'s native code still performs a real cross-function call (so the
/// call site under test exists and was not inlined away).
fn has_real_call(name: &str, env: &Shared<Environment>) -> bool {
    match native_entry(name, env) {
        Ok(_) => false,
        Err(e) => e.contains("not a leaf"),
    }
}

#[test]
fn leaf_calls_compute_the_same_results() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(BIG_LEAF, &env).unwrap();
        eval_all(
            "(defun-typed (nontail int64) ((x int64)) (+ 1 (big x)))
             (defun-typed (tail int64) ((x int64)) (if (> x 0) (big x) (big (- 0 x))))
             (defun-typed (loop-sum int64) ((n int64))
               (let ((acc 0) (i 0))
                 (while (< i n)
                   (setq acc (+ acc (big i)))
                   (setq i (+ i 1)))
                 acc))",
            &env,
        )
        .unwrap();
        for f in ["nontail", "tail", "loop-sum"] {
            assert_eq!(print_of(&format!("(compiled-p '{f})"), &env), "NATIVE");
            assert!(has_real_call(f, &env), "{f} must keep a real call to BIG");
        }
        assert_eq!(print_of("(nontail 5)", &env), (1 + big(5)).to_string());
        assert_eq!(print_of("(tail 9)", &env), big(9).to_string());
        assert_eq!(print_of("(tail -4)", &env), big(4).to_string());
        let want: i64 = (0..1000).map(big).sum();
        assert_eq!(print_of("(loop-sum 1000)", &env), want.to_string());
    });
}

/// The case the elision could break: `big` starts as a leaf, so `outer`'s
/// native call to it is compiled without the pending-tail resolve. `big` is
/// then redefined (same signature) to end in a cross-function tail call to
/// a function too recursive to inline, which parks the call in the ctx
/// pending cell. If `outer` were not rebuilt, the parked call would leak to
/// the top-level dispatch loop and its result would REPLACE `outer`'s own
/// (the #429 bug class): `(outer 5)` would print `h(5)`, not `1 + h(5)`.
#[test]
fn leaf_redefined_into_a_tail_caller_rebuilds_its_callers() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(BIG_LEAF, &env).unwrap();
        eval_all(
            "(defun-typed (outer int64) ((x int64)) (+ 1 (big x)))
             (defun-typed (h int64) ((x int64)) (if (> x 0) (+ 10 (h (- x 1))) 1000))",
            &env,
        )
        .unwrap();
        assert_eq!(print_of("(outer 5)", &env), (1 + big(5)).to_string());

        eval_all("(defun-typed (big int64) ((x int64)) (h x))", &env).unwrap();
        assert!(has_real_call("big", &env), "BIG must now call H for real");
        // h(5) = 5 * 10 + 1000.
        assert_eq!(print_of("(big 5)", &env), "1050");
        assert_eq!(print_of("(outer 5)", &env), "1051");

        // And back to a leaf: still correct.
        eval_all(BIG_LEAF, &env).unwrap();
        assert_eq!(print_of("(outer 5)", &env), (1 + big(5)).to_string());
    });
}

/// Eliding the depth guard on the leaf call does not lose the recursion
/// limit: the recursive call itself is still guarded.
#[test]
fn recursion_through_a_leaf_call_still_hits_the_limit() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(BIG_LEAF, &env).unwrap();
        eval_all(
            "(defun-typed (deep int64) ((n int64))
               (if (= n 0) 0 (+ (big 1) (deep (- n 1)))))",
            &env,
        )
        .unwrap();
        assert_eq!(print_of("(deep 10)", &env), (10 * big(1)).to_string());
        let err = eval_str("(deep 100000000)", &env).expect_err("must hit the depth cap");
        assert!(
            format!("{err:?}").contains("recursion limit"),
            "unexpected error: {err:?}"
        );
    });
}

/// A leaf by its *inlined* body can still tail-call in its un-inlined body,
/// which is what a metered call interprets: the host-side drain skip must
/// not apply there.
#[test]
fn metered_call_of_an_inlined_leaf_still_drains_tail_calls() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(
            "(defun-typed (small int64) ((x int64)) (+ x 1))
             (defun-typed (outer int64) ((x int64)) (small x))",
            &env,
        )
        .unwrap();
        assert!(
            !has_real_call("outer", &env),
            "SMALL must inline into OUTER"
        );
        assert_eq!(print_of("(outer 41)", &env), "42");
        assert_eq!(print_of("(with-fuel 1000 (outer 41))", &env), "42");
    });
}
