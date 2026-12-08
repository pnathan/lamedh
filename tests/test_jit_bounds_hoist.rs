//! Bounds-check hoisting (issue #436) and float-typed native locals.
//!
//! The native backend versions counted `while`/`for` loops over typed arrays:
//! a one-time entry guard selects a copy with the per-access bounds checks
//! removed, or the original fully-checked copy. These tests pin that the
//! transformation is invisible: every tier (native, Core interpreter, traced
//! interpreter) returns the same value when the guard holds, and raises the
//! evaluator's exact index error when it does not (bound past the array's
//! length, negative start, access after the increment, ...).

use lamedh::environment::Environment;
use lamedh::jit::{Jit, Value};
use lamedh::reader::read;

fn jit_with(defs: &[&str]) -> Jit {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    for src in defs {
        let form = read(src, &env).unwrap_or_else(|e| panic!("read failed for `{src}`: {e}"));
        j.define(&form)
            .unwrap_or_else(|e| panic!("define failed for `{src}`: {e}"));
    }
    j
}

/// (native/compiled, Core interpreter, traced interpreter).
fn call_all_tiers(j: &Jit, name: &str, args: &[Value]) -> [Result<Value, String>; 3] {
    j.compile_all();
    let compiled = j.call(name, args);
    j.deoptimize_all();
    let interpreted = j.call(name, args);
    let traced = j.trace_call(name, args).map(|(v, _log)| v);
    [compiled, interpreted, traced]
}

fn key(r: &Result<Value, String>) -> String {
    match r {
        // Floats compare by bit pattern: -0.0 and NaN payloads must survive
        // the F64 Variables and the bitcast folding exactly.
        Ok(Value::Float(f)) => format!("float-bits {:#x}", f.to_bits()),
        Ok(v) => format!("{v:?}"),
        Err(e) => format!("error {e}"),
    }
}

fn assert_tiers(j: &Jit, name: &str, args: &[Value], expected: &str) {
    let labels = ["compiled", "deopt-interpreter", "traced"];
    for (tier, r) in labels.iter().zip(call_all_tiers(j, name, args)) {
        assert_eq!(key(&r), expected, "{tier} tier of {name}");
    }
}

fn ints(xs: &[i64]) -> Value {
    Value::Array(xs.iter().map(|&x| Value::Int(x)).collect())
}

fn floats(xs: &[f64]) -> Value {
    Value::Array(xs.iter().map(|&x| Value::Float(x)).collect())
}

const SUM_WHILE: &str = "(defun-typed (sumw int64) ((a (array int64)) (start int64) (n int64))
  (let ((acc 0) (i start))
    (while (< i n)
      (setq acc (+ acc (fetch a i)))
      (setq i (+ i 1)))
    acc))";

#[test]
fn while_in_bounds_agrees() {
    let j = jit_with(&[SUM_WHILE]);
    let a = ints(&[1, 2, 3, 4, 5]);
    assert_tiers(
        &j,
        "sumw",
        &[a.clone(), Value::Int(0), Value::Int(5)],
        "Int(15)",
    );
    assert_tiers(
        &j,
        "sumw",
        &[a.clone(), Value::Int(2), Value::Int(4)],
        "Int(7)",
    );
    // Empty range, and a bound below the start: zero iterations.
    assert_tiers(
        &j,
        "sumw",
        &[a.clone(), Value::Int(3), Value::Int(3)],
        "Int(0)",
    );
    assert_tiers(&j, "sumw", &[a, Value::Int(4), Value::Int(-7)], "Int(0)");
}

#[test]
fn while_bound_past_length_still_reports() {
    let j = jit_with(&[SUM_WHILE]);
    assert_tiers(
        &j,
        "sumw",
        &[ints(&[1, 2, 3]), Value::Int(0), Value::Int(4)],
        "error fetch: index 3 out of bounds (length 3)",
    );
}

#[test]
fn while_negative_start_still_reports() {
    let j = jit_with(&[SUM_WHILE]);
    assert_tiers(
        &j,
        "sumw",
        &[ints(&[1, 2, 3]), Value::Int(-1), Value::Int(2)],
        "error FETCH: index must be a non-negative integer, got -1",
    );
}

#[test]
fn while_access_after_increment_is_not_hoisted() {
    // `(fetch a i)` after `(setq i ...)` sees i == n on the last pass.
    let j = jit_with(&["(defun-typed (late int64) ((a (array int64)) (n int64))
          (let ((acc 0) (i 0))
            (while (< i n)
              (setq i (+ i 1))
              (setq acc (+ acc (fetch a i))))
            acc))"]);
    assert_tiers(
        &j,
        "late",
        &[ints(&[1, 2, 3]), Value::Int(3)],
        "error fetch: index 3 out of bounds (length 3)",
    );
    assert_tiers(&j, "late", &[ints(&[1, 2, 3]), Value::Int(2)], "Int(5)");
}

#[test]
fn while_store_and_length_bound() {
    let j = jit_with(&[
        "(defun-typed (fill int64) ((a (array int64)) (b (array int64)))
          (let ((i 0))
            (while (< i (array-length* a))
              (store a i (* i 10))
              (store b i i)
              (setq i (+ i 1)))
            (+ (fetch a 2) (fetch b 2))))",
    ]);
    assert_tiers(&j, "fill", &[ints(&[0; 4]), ints(&[0; 4])], "Int(22)");
    // `b` shorter than the bound: the guard fails, the checked copy reports.
    assert_tiers(
        &j,
        "fill",
        &[ints(&[0; 4]), ints(&[0; 2])],
        "error store: index 2 out of bounds (length 2)",
    );
}

#[test]
fn while_step_two_and_reversed_test() {
    let j = jit_with(&["(defun-typed (evens int64) ((a (array int64)) (n int64))
          (let ((acc 0) (i 0))
            (while (> n i)
              (setq acc (+ acc (fetch a i)))
              (setq i (+ i 2)))
            acc))"]);
    assert_tiers(
        &j,
        "evens",
        &[ints(&[1, 2, 3, 4, 5]), Value::Int(5)],
        "Int(9)",
    );
    assert_tiers(
        &j,
        "evens",
        &[ints(&[1, 2, 3, 4, 5]), Value::Int(7)],
        "error fetch: index 6 out of bounds (length 5)",
    );
}

const SUM_FOR: &str = "(defun-typed (sumf int64) ((a (array int64)) (s int64) (e int64))
  (let ((acc 0))
    (for (i s e)
      (setq acc (+ acc (fetch a i))))
    acc))";

#[test]
fn for_in_bounds_and_out() {
    let j = jit_with(&[SUM_FOR]);
    let a = ints(&[1, 2, 3, 4]);
    assert_tiers(
        &j,
        "sumf",
        &[a.clone(), Value::Int(0), Value::Int(3)],
        "Int(10)",
    );
    assert_tiers(
        &j,
        "sumf",
        &[a.clone(), Value::Int(1), Value::Int(2)],
        "Int(5)",
    );
    assert_tiers(
        &j,
        "sumf",
        &[a.clone(), Value::Int(0), Value::Int(4)],
        "error fetch: index 4 out of bounds (length 4)",
    );
    assert_tiers(
        &j,
        "sumf",
        &[a, Value::Int(-2), Value::Int(1)],
        "error FETCH: index must be a non-negative integer, got -2",
    );
}

#[test]
fn nested_loops_beyond_version_depth() {
    // Three nested counted loops over the same array: versioning stops at
    // the nesting cap, the innermost copies stay checked, all agree.
    let j = jit_with(&["(defun-typed (cube int64) ((a (array int64)) (n int64))
          (let ((acc 0) (i 0))
            (while (< i n)
              (let ((k 0))
                (while (< k n)
                  (let ((m 0))
                    (while (< m n)
                      (setq acc (+ acc (* (fetch a i) (* (fetch a k) (fetch a m)))))
                      (setq m (+ m 1))))
                  (setq k (+ k 1))))
              (setq i (+ i 1)))
            acc))"]);
    // (1+2+3)^3
    assert_tiers(&j, "cube", &[ints(&[1, 2, 3]), Value::Int(3)], "Int(216)");
    assert_tiers(
        &j,
        "cube",
        &[ints(&[1, 2, 3]), Value::Int(4)],
        "error fetch: index 3 out of bounds (length 3)",
    );
}

#[test]
fn float_accumulator_bits_survive() {
    let j = jit_with(
        &["(defun-typed (fsum float64) ((a (array float64)) (n int64))
          (let ((acc -0.0) (i 0))
            (while (< i n)
              (setq acc (+ acc (* (fetch a i) 1.0)))
              (setq i (+ i 1)))
            acc))"],
    );
    // -0.0 + -0.0 stays -0.0 (sign bit set).
    assert_tiers(
        &j,
        "fsum",
        &[floats(&[-0.0, -0.0]), Value::Int(2)],
        &format!("float-bits {:#x}", (-0.0f64).to_bits()),
    );
    let xs = [0.1, 0.2, 0.3, 1e16, -1e16];
    let expected = xs.iter().fold(-0.0f64, |acc, x| acc + x * 1.0);
    assert_tiers(
        &j,
        "fsum",
        &[floats(&xs), Value::Int(5)],
        &format!("float-bits {:#x}", expected.to_bits()),
    );
}
