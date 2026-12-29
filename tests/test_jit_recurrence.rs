//! Offset accesses `a[i ± c]` in versioned loops and register-carried
//! first-order recurrences (#427).
//!
//! The fast copy of a counted `while` loop hoists the bounds checks of
//! `a[i + c]` for literal `c` and, when the body stores `a[i]` once and reads
//! `a[i - 1]`, takes `a[i - 1]` from the value the previous iteration
//! stored. Every case here runs on all three tiers (native, Core
//! interpreter, traced interpreter) and must agree, including the exact
//! index error when the guard fails and the slow copy runs.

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

fn key(r: &Result<Value, String>) -> String {
    match r {
        Ok(Value::Float(f)) => format!("float-bits {:#x}", f.to_bits()),
        Ok(v) => format!("{v:?}"),
        Err(e) => format!("error {e}"),
    }
}

/// Run `name` on every tier; return the common result key (panics on any
/// disagreement).
fn agree(j: &Jit, name: &str, args: &[Value]) -> String {
    j.compile_all();
    let native = key(&j.call(name, args));
    j.deoptimize_all();
    let interp = key(&j.call(name, args));
    let traced = key(&j.trace_call(name, args).map(|(v, _)| v));
    assert_eq!(native, interp, "native vs interpreter: {name} {args:?}");
    assert_eq!(native, traced, "native vs traced: {name} {args:?}");
    native
}

fn ints(xs: &[i64]) -> Value {
    Value::Array(xs.iter().map(|&x| Value::Int(x)).collect())
}

fn floats(xs: &[f64]) -> Value {
    Value::Array(xs.iter().map(|&x| Value::Float(x)).collect())
}

fn i(x: i64) -> Value {
    Value::Int(x)
}

/// Prefix sum from `start` below `n`, then a position-weighted checksum
/// (so every element, not just the last, is observed).
const PREFIX: &str = "(defun-typed (prefix int64) ((a (array int64)) (start int64) (n int64))
  (let ((i start) (k 0) (s 0))
    (while (< i n)
      (store a i (+ (fetch a i) (fetch a (- i 1))))
      (setq i (+ i 1)))
    (while (< k (array-length* a))
      (setq s (+ s (* (+ k 1) (fetch a k))))
      (setq k (+ k 1)))
    s))";

#[test]
fn prefix_sum_agrees_in_and_out_of_the_fast_copy() {
    let j = jit_with(&[PREFIX]);
    let data: Vec<i64> = (0..37).map(|k| (k * 7) % 13 - 6).collect();
    for (start, n) in [
        (1, 37),
        (1, 1),
        (1, 2),
        (5, 20),
        (36, 37),
        (37, 37),
        (30, 10),
    ] {
        agree(&j, "prefix", &[ints(&data), i(start), i(n)]);
    }
    // Guard fails, slow copy reports the evaluator's errors.
    let e = agree(&j, "prefix", &[ints(&data), i(0), i(5)]);
    assert!(e.starts_with("error"), "{e}");
    let e = agree(&j, "prefix", &[ints(&data), i(1), i(38)]);
    assert!(e.starts_with("error"), "{e}");
    // Zero iterations with i0 - 1 past the end: nothing may be loaded.
    let e = agree(&j, "prefix", &[ints(&data), i(100), i(5)]);
    assert!(!e.starts_with("error"), "{e}");
}

#[test]
fn prefix_overflow_flag_and_wrap_agree() {
    let j = jit_with(&[PREFIX]);
    let big = ints(&[i64::MAX - 3, 2, 2, 2]);
    agree(&j, "prefix", &[big, i(1), i(4)]);
}

#[test]
fn float_recurrence_agrees_bitwise() {
    let src = "(defun-typed (smooth float64) ((a (array float64)) (n int64))
      (let ((i 1))
        (while (< i n)
          (store a i (+ (* 0.5 (fetch a i)) (* 0.25 (fetch a (- i 1)))))
          (setq i (+ i 1)))
        (fetch a (- n 1))))";
    let j = jit_with(&[src]);
    let xs: Vec<f64> = (0..19).map(|k| (k as f64).sin() * 3.0 - 0.0).collect();
    agree(&j, "smooth", &[floats(&xs), i(19)]);
    agree(&j, "smooth", &[floats(&[-0.0, -0.0, f64::NAN]), i(3)]);
}

#[test]
fn read_after_the_store_still_sees_the_previous_element() {
    // In one iteration: store a[i], then read a[i - 1] and a[i] again.
    let src = "(defun-typed (mix int64) ((a (array int64)) (n int64))
      (let ((i 1) (s 0))
        (while (< i n)
          (store a i (- (fetch a (- i 1)) (fetch a i)))
          (setq s (+ (* s 3) (+ (fetch a (- i 1)) (fetch a i))))
          (setq i (+ i 1)))
        s))";
    let j = jit_with(&[src]);
    agree(&j, "mix", &[ints(&[3, 1, 4, 1, 5, 9, 2, 6, 5, 3]), i(10)]);
}

#[test]
fn aliased_arrays_agree() {
    // a and b may be the same array: b[i - 1] is then a[i - 1].
    let src = "(defun-typed (twin int64) ((a (array int64)) (b (array int64)) (n int64))
      (let ((i 1))
        (while (< i n)
          (store a i (+ (fetch a (- i 1)) (* 2 (fetch b (- i 1)))))
          (setq i (+ i 1)))
        (+ (fetch a (- n 1)) (* 7 (fetch b (- n 1))))))";
    let j = jit_with(&[src]);
    let shared = ints(&[1, 2, 3, 4, 5, 6]);
    agree(&j, "twin", &[shared.clone(), shared, i(6)]);
    agree(
        &j,
        "twin",
        &[ints(&[1, 2, 3, 4, 5, 6]), ints(&[6, 5, 4, 3, 2, 1]), i(6)],
    );
}

#[test]
fn conditional_store_and_forward_offsets_agree() {
    // A store under `if` is not carried; `a[i + 2]` is hoisted with the
    // guard `n + 2 <= len`.
    let cond = "(defun-typed (cs int64) ((a (array int64)) (n int64))
      (let ((i 1))
        (while (< i n)
          (if (> (fetch a i) 0) (store a i (+ (fetch a i) (fetch a (- i 1)))) 0)
          (setq i (+ i 1)))
        (fetch a (- n 1))))";
    let fwd = "(defun-typed (fw int64) ((a (array int64)) (n int64))
      (let ((i 0) (s 0))
        (while (< i n)
          (setq s (+ s (* (fetch a (+ i 2)) (fetch a (+ 1 i)))))
          (setq i (+ i 1)))
        s))";
    let j = jit_with(&[cond, fwd]);
    let xs = ints(&[2, -1, 3, -4, 5, 6, -7, 8]);
    agree(&j, "cs", &[xs.clone(), i(8)]);
    agree(&j, "fw", &[xs.clone(), i(6)]);
    let e = agree(&j, "fw", &[xs, i(7)]);
    assert!(e.starts_with("error"), "{e}");
}
