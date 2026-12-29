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
        "error aref/fetch: index 3 out of bounds (length 3)",
    );
}

#[test]
fn while_negative_start_still_reports() {
    let j = jit_with(&[SUM_WHILE]);
    assert_tiers(
        &j,
        "sumw",
        &[ints(&[1, 2, 3]), Value::Int(-1), Value::Int(2)],
        "error AREF/FETCH: index must be a non-negative integer, got -1",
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
        "error aref/fetch: index 3 out of bounds (length 3)",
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
        "error aref/fetch: index 6 out of bounds (length 5)",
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
        "error aref/fetch: index 4 out of bounds (length 4)",
    );
    assert_tiers(
        &j,
        "sumf",
        &[a, Value::Int(-2), Value::Int(1)],
        "error AREF/FETCH: index must be a non-negative integer, got -2",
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
        "error aref/fetch: index 3 out of bounds (length 3)",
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

// --- packed float32 arrays (#678) ------------------------------------------
//
// `(array float32)` accesses (`ArrayGetF32`/`ArraySetF32`) are hoisted by the
// same versioning; the fast copy must be bit-identical and the slow copy must
// still report the evaluator's index error.

fn f32s(xs: &[f32]) -> Value {
    Value::Array(xs.iter().map(|&x| Value::Float32(x)).collect())
}

fn key32(r: &Result<Value, String>) -> String {
    match r {
        Ok(Value::Float32(f)) => format!("f32-bits {:#x}", f.to_bits()),
        other => key(other),
    }
}

fn assert_tiers32(j: &Jit, name: &str, args: &[Value], expected: &str) {
    let labels = ["compiled", "deopt-interpreter", "traced"];
    for (tier, r) in labels.iter().zip(call_all_tiers(j, name, args)) {
        assert_eq!(key32(&r), expected, "{tier} tier of {name}");
    }
}

const DOT32_WHILE: &str = "(defun-typed (dot32w float32)
    ((a (array float32)) (b (array float32)) (start int64) (n int64))
  (let ((acc 0f0) (i start))
    (while (< i n)
      (setq acc (+ acc (* (fetch a i) (fetch b i))))
      (setq i (+ i 1)))
    acc))";

const SCALE32_FOR: &str =
    "(defun-typed (scale32 float32) ((a (array float32)) (k float32) (n int64))
  (for (i 0 n) (store a i (* k (fetch a i))))
  (let ((s 0f0)) (dotimes (j (array-length* a)) (setq s (+ s (fetch a j)))) s))";

#[test]
fn f32_while_in_bounds_is_bit_identical() {
    let j = jit_with(&[DOT32_WHILE]);
    let xs: Vec<f32> = (0..37).map(|i| 0.1f32 * i as f32 - 1.3).collect();
    let ys: Vec<f32> = (0..37).map(|i| 1.0f32 / (i as f32 + 0.7)).collect();
    let mut want = 0f32;
    for i in 0..37 {
        want += xs[i] * ys[i];
    }
    assert_tiers32(
        &j,
        "dot32w",
        &[f32s(&xs), f32s(&ys), Value::Int(0), Value::Int(37)],
        &format!("f32-bits {:#x}", want.to_bits()),
    );
}

#[test]
fn f32_while_out_of_bounds_still_reports() {
    let j = jit_with(&[DOT32_WHILE]);
    let a = f32s(&[1.0, 2.0, 3.0]);
    assert_tiers32(
        &j,
        "dot32w",
        &[a.clone(), a.clone(), Value::Int(0), Value::Int(4)],
        "error aref/fetch: index 3 out of bounds (length 3)",
    );
    assert_tiers32(
        &j,
        "dot32w",
        &[a.clone(), a, Value::Int(-1), Value::Int(2)],
        "error AREF/FETCH: index must be a non-negative integer, got -1",
    );
    // Second array shorter than the bound: the guard fails on it alone.
    assert_tiers32(
        &j,
        "dot32w",
        &[
            f32s(&[1.0, 2.0, 3.0]),
            f32s(&[1.0, 2.0]),
            Value::Int(0),
            Value::Int(3),
        ],
        "error aref/fetch: index 2 out of bounds (length 2)",
    );
}

#[test]
fn f32_for_store_in_and_out_of_bounds() {
    let j = jit_with(&[SCALE32_FOR]);
    let xs = [0.5f32, -1.25, 3.0, 7.5];
    let want: f32 = xs.iter().map(|x| 1.5f32 * x).fold(0f32, |s, x| s + x);
    assert_tiers32(
        &j,
        "scale32",
        &[f32s(&xs), Value::Float32(1.5), Value::Int(3)],
        &format!("f32-bits {:#x}", want.to_bits()),
    );
    assert_tiers32(
        &j,
        "scale32",
        &[f32s(&xs), Value::Float32(1.5), Value::Int(4)],
        // `(fetch a i)` in the stored value runs before the store.
        "error aref/fetch: index 4 out of bounds (length 4)",
    );
}

// Slots are reused across sibling `let`s: a slot that holds a float32 in one
// `let` and an int64 wider than 32 bits in the next must not be narrowed to an
// `F32` Variable, which keeps only the low 32 bits of the word.
const REUSE32: &str = "(defun-typed (reuse32 int64) ((x float32) (k int64))
  (let ((y (* x x))) y)
  (let ((z (* k 4294967296))) z))";

#[test]
fn f32_slot_reused_for_wide_int_keeps_all_bits() {
    let j = jit_with(&[REUSE32]);
    assert_tiers32(
        &j,
        "reuse32",
        &[Value::Float32(2.0), Value::Int(3)],
        &key(&Ok(Value::Int(3 << 32))),
    );
}
