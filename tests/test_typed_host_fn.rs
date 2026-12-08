//! Typed host intrinsics (issue #430): host `extern "C"` functions registered
//! with a native signature are callable from typed code without aborting
//! compilation, and from untyped Lisp through the generated shim.

use lamedh::environment::Environment;
use lamedh::jit::Tier;
use lamedh::{LispVal, eval_all, eval_str};
use std::sync::atomic::{AtomicI64, Ordering};

extern "C" fn actor_x(id: i64) -> f64 {
    id as f64 * 0.5
}
extern "C" fn actor_alive(id: i64) -> bool {
    id % 3 != 0
}
static CALLS: AtomicI64 = AtomicI64::new(0);
extern "C" fn counted(n: i64) -> i64 {
    CALLS.fetch_add(1, Ordering::SeqCst);
    n + 1
}

fn env() -> lamedh::Shared<Environment> {
    let env = Environment::with_stdlib();
    env.register_typed_host_fn("actor-x", actor_x as extern "C" fn(i64) -> f64);
    env.register_typed_host_fn("actor-alive?", actor_alive as extern "C" fn(i64) -> bool);
    env
}

#[test]
fn defun_star_with_host_call_compiles_native() {
    lamedh::with_large_stack(|| {
        let env = env();
        eval_all(
            "(defun-typed (tick float64) ((n int64)) \
               (let-typed ((acc float64 0.0)) \
                 (progn (for (i 0 n) (setq acc (+ acc (actor-x i)))) acc)))",
            &env,
        )
        .unwrap();
        #[cfg(feature = "jit")]
        assert_eq!(env.jit_tier("tick"), Some(Tier::Native));
        #[cfg(not(feature = "jit"))]
        assert_eq!(env.jit_tier("tick"), Some(Tier::Closure));
        // sum_{i=0..10} i/2 = 27.5
        assert_eq!(eval_str("(tick 10)", &env).unwrap(), LispVal::Float(27.5));
    });
}

#[test]
fn defun_star_inference_with_host_call() {
    lamedh::with_large_stack(|| {
        let env = env();
        eval_all("(defun* scaled (n) (* 2.0 (actor-x n)))", &env).unwrap();
        assert_eq!(eval_str("(scaled 5)", &env).unwrap(), LispVal::Float(5.0));
    });
}

#[test]
fn bool_host_fn_in_typed_branch() {
    lamedh::with_large_stack(|| {
        let env = env();
        eval_all(
            "(defun-typed (pick int64) ((n int64)) (if (actor-alive? n) 1 0))",
            &env,
        )
        .unwrap();
        assert_eq!(eval_str("(pick 3)", &env).unwrap(), LispVal::Number(0));
        assert_eq!(eval_str("(pick 4)", &env).unwrap(), LispVal::Number(1));
    });
}

#[test]
fn untyped_lisp_can_call_it_too() {
    lamedh::with_large_stack(|| {
        let env = env();
        assert_eq!(eval_str("(actor-x 3)", &env).unwrap(), LispVal::Float(1.5));
        assert_eq!(
            eval_str("(actor-alive? 3)", &env).unwrap(),
            LispVal::Number(0)
        );
        let e = eval_str("(actor-x 1.5)", &env).unwrap_err().to_string();
        assert!(
            e.contains("ACTOR-X") && e.contains("argument 1") && e.contains("int64"),
            "{e}"
        );
        let e = eval_str("(actor-x 1 2)", &env).unwrap_err().to_string();
        assert!(e.contains("expected 1 argument"), "{e}");
    });
}

#[test]
fn each_call_runs_exactly_once() {
    lamedh::with_large_stack(|| {
        let env = env();
        env.register_typed_host_fn("counted", counted as extern "C" fn(i64) -> i64);
        eval_all(
            "(defun-typed (twice int64) ((n int64)) \
               (let-typed ((a int64 (counted n))) (+ a a)))",
            &env,
        )
        .unwrap();
        CALLS.store(0, Ordering::SeqCst);
        assert_eq!(eval_str("(twice 4)", &env).unwrap(), LispVal::Number(10));
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn registered_metadata_is_queryable() {
    let env = env();
    let h = env.typed_host_fn("ACTOR-X").unwrap();
    assert_eq!(h.params(), &[lamedh::jit::Ty::Int64]);
    assert_eq!(h.ret(), &lamedh::jit::Ty::Float64);
    assert!(!h.is_send());
    assert!(env.typed_host_fn("nope").is_none());
}

#[test]
fn independent_worlds_share_a_registration_not_a_registry() {
    lamedh::with_large_stack(|| {
        // Each world has its own registry; a typed
        // function defined after registration works in that world.
        let a = env();
        let b = env();
        eval_all("(defun-typed (f float64) ((n int64)) (actor-x n))", &a).unwrap();
        eval_all(
            "(defun-typed (f float64) ((n int64)) (+ 1.0 (actor-x n)))",
            &b,
        )
        .unwrap();
        assert_eq!(eval_str("(f 2)", &a).unwrap(), LispVal::Float(1.0));
        assert_eq!(eval_str("(f 2)", &b).unwrap(), LispVal::Float(2.0));
    });
}
