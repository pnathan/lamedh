//! `JitFnHandle` / `Jit::call_by_id` — the pinned-id membrane fast path
//! (epic #427): no name hash, and all-scalar signatures cross the membrane
//! with a stack word buffer and no write-back machinery.
#![cfg(feature = "jit")]

use lamedh::environment::Environment;
use lamedh::jit::Value;
use lamedh::{eval_all, eval_str};

#[test]
fn scalar_fast_path_matches_named_call() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(
            "(defun* mixy (a int64) (x float64) float64 (+ (float a) (* x 2.0)))",
            &env,
        )
        .unwrap();
        let h = env.jit_fn_handle("mixy").expect("handle");
        for (a, x) in [(1i64, 0.5f64), (-7, 3.25), (1000, -0.125)] {
            let via_handle = env
                .jit_call_handle(&h, &[Value::Int(a), Value::Float(x)])
                .unwrap();
            let via_name = env
                .jit_call("MIXY", &[Value::Int(a), Value::Float(x)])
                .unwrap()
                .unwrap();
            assert_eq!(via_handle, via_name, "a={a} x={x}");
        }
    });
}

#[test]
fn handle_follows_redefinition() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all("(defun* g2 (x int64) int64 (+ x 1))", &env).unwrap();
        let h = env.jit_fn_handle("g2").unwrap();
        assert_eq!(
            env.jit_call_handle(&h, &[Value::Int(41)]).unwrap(),
            Value::Int(42)
        );
        // Redefine with a new body; the pinned id must reach the NEW code.
        eval_all("(defun* g2 (x int64) int64 (* x 10))", &env).unwrap();
        assert_eq!(
            env.jit_call_handle(&h, &[Value::Int(41)]).unwrap(),
            Value::Int(410)
        );
    });
}

#[test]
fn arity_and_type_errors_match_named_path() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all("(defun* h2 (x int64) int64 (+ x 1))", &env).unwrap();
        let h = env.jit_fn_handle("h2").unwrap();
        let err = env
            .jit_call_handle(&h, &[Value::Int(1), Value::Int(2)])
            .unwrap_err();
        assert!(err.contains("H2: expected 1 argument, got 2"), "{err}");
        // Unknown name never yields a handle.
        assert!(env.jit_fn_handle("no-such-fn-anywhere").is_none());
    });
}

#[test]
fn compound_signature_falls_back_to_full_membrane() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(
            "(defun* asum2 (a (array float64)) (n int64) float64\n\
               (let ((acc 0.0) (i 0))\n\
                 (while (< i n) (setq acc (+ acc (aref a i))) (setq i (+ i 1)))\n\
                 acc))",
            &env,
        )
        .unwrap();
        // Build a typed array on the Lisp side; pass it through the handle.
        eval_str("(setq *ta2* (typed-array 4 'float64))", &env).unwrap();
        eval_str(
            "(progn (defun* setup2 (a (array float64)) int64\n\
               (progn (aset a 0 1.0) (aset a 1 2.0) (aset a 2 3.0) (aset a 3 4.0) 0))\n\
             (setup2 *ta2*))",
            &env,
        )
        .unwrap();
        let ta = eval_str("*ta2*", &env).unwrap();
        let lamedh::LispVal::TypedArray(obj) = &ta else {
            panic!("expected typed array");
        };
        let h = env.jit_fn_handle("asum2").unwrap();
        let got = env
            .jit_call_handle(&h, &[Value::TypedArray(obj.clone()), Value::Int(4)])
            .unwrap();
        assert_eq!(got, Value::Float(10.0));
    });
}

#[test]
fn word_call_matches_boxed_call_and_follows_redefinition() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(
            "(defun* wmix (a int64) (x float64) float64 (+ (float a) (* x 2.0)))",
            &env,
        )
        .unwrap();
        let h = env.jit_fn_handle("wmix").expect("handle");
        for (a, x) in [(1i64, 0.5f64), (-7, 3.25)] {
            let w = env
                .jit_call_handle_words(&h, &[a as u64, x.to_bits()])
                .unwrap();
            let boxed = env
                .jit_call_handle(&h, &[Value::Int(a), Value::Float(x)])
                .unwrap();
            assert_eq!(Value::Float(f64::from_bits(w)), boxed);
        }
        eval_all(
            "(defun* wmix (a int64) (x float64) float64 (* x 10.0))",
            &env,
        )
        .unwrap();
        let w = env
            .jit_call_handle_words(&h, &[1, 2.0f64.to_bits()])
            .unwrap();
        assert_eq!(f64::from_bits(w), 20.0);
        let err = env.jit_call_handle_words(&h, &[1]).unwrap_err();
        assert!(err.contains("WMIX: expected 2 arguments, got 1"), "{err}");
    });
}

#[test]
fn word_call_reports_div_by_zero_and_rejects_compound() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all("(defun* wdiv (a int64) (b int64) int64 (/ a b))", &env).unwrap();
        let h = env.jit_fn_handle("wdiv").unwrap();
        assert_eq!(env.jit_call_handle_words(&h, &[7, 2]).unwrap(), 3);
        let err = env.jit_call_handle_words(&h, &[7, 0]).unwrap_err();
        assert!(err.contains("division by zero"), "{err}");
        eval_all("(defun* wsum (a (array float64)) float64 (aref a 0))", &env).unwrap();
        let h = env.jit_fn_handle("wsum").unwrap();
        let err = env.jit_call_handle_words(&h, &[0]).unwrap_err();
        assert!(err.contains("all-scalar"), "{err}");
    });
}

#[test]
fn float32_takes_the_scalar_fast_path_with_named_parity() {
    // float32 (#425) is a one-word scalar like float64: a handle call must
    // agree with the full membrane, bit for bit.
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(
            "(defun* m32 (a int64) (x float32) float32 (+ (float32 a) (* x 1.5f0)))",
            &env,
        )
        .unwrap();
        let h = env.jit_fn_handle("m32").expect("handle");
        for (a, x) in [(1i64, 0.1f32), (-7, 3.3), (1000, -0.125)] {
            let via_handle = env
                .jit_call_handle(&h, &[Value::Int(a), Value::Float32(x)])
                .unwrap();
            let via_name = env
                .jit_call("M32", &[Value::Int(a), Value::Float32(x)])
                .unwrap()
                .unwrap();
            assert_eq!(via_handle, via_name, "a={a} x={x}");
            assert_eq!(via_handle, Value::Float32(a as f32 + x * 1.5));
        }
        // A float64 where float32 is declared is rejected on both paths.
        assert!(
            env.jit_call_handle(&h, &[Value::Int(1), Value::Float(0.5)])
                .is_err()
        );
        assert!(
            env.jit_call("M32", &[Value::Int(1), Value::Float(0.5)])
                .unwrap()
                .is_err()
        );
    });
}
