//! True single-precision floats (issue #425): `float32` scalars, packed
//! `(array float32)` storage, and f32 lanes through every typed tier.
//!
//! The contract under test:
//! - an explicit `float32` (literal `1.5f0`, `(float32 x)`, an
//!   `(array float32)` element) computes in f32: every arithmetic step rounds
//!   to single precision, so results equal Rust's own `f32` arithmetic and
//!   differ from "compute in f64, round once";
//! - contagion: f32 ⊕ f32 → f32, int ⊕ f32 → f32, anything ⊕ f64 → f64;
//!   `float` (ambiguous) is f64;
//! - typed code never mixes f32 and f64 implicitly;
//! - the native SIMD loops, the closure backend, the Core interpreter, the
//!   tracer and the dynamic evaluator agree bit-for-bit (reductions use the
//!   documented 16-lane shape on every tier);
//! - f64 behaviour is unchanged (covered by the existing suites; spot-checked
//!   here).

use lamedh::environment::Environment;
use lamedh::jit::{Jit, Value};
use lamedh::reader::read;
use lamedh::{ElemTy, LispVal, eval_all, eval_str};

/// Evaluate in a fresh stdlib world; the printed form of the last value
/// (`LispVal` is not `Send`, so it cannot leave the interpreter thread).
fn ev(src: &str) -> String {
    let src = src.to_string();
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();
        let vs = eval_all(&src, &env).unwrap_or_else(|e| panic!("{src}: {e}"));
        lamedh::printer::print(vs.last().expect("a value"))
    })
}

/// Evaluate; the last value must be a float32.
fn evf(src: &str) -> f32 {
    let src = src.to_string();
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();
        let vs = eval_all(&src, &env).unwrap_or_else(|e| panic!("{src}: {e}"));
        match vs.last() {
            Some(LispVal::Float32(x)) => *x,
            other => panic!("{src}: expected float32, got {other:?}"),
        }
    })
}

fn show(v: LispVal) -> String {
    lamedh::printer::print(&v)
}

// A deterministic xorshift RNG, no dev-dep.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next() >> 40) as f32 / (1u64 << 24) as f32;
        lo + u * (hi - lo)
    }
}

/// The documented f32 reduction shape (16 lanes, fixed combine tree, in-order
/// tail) — the order every tier's `array-sum`/`array-dot` uses.
fn reduce16(n: usize, get: impl Fn(usize) -> f32) -> f32 {
    let mut l = [0.0f32; 16];
    let body = n - n % 16;
    let mut i = 0;
    while i < body {
        for (j, lane) in l.iter_mut().enumerate() {
            *lane += get(i + j);
        }
        i += 16;
    }
    let t: [f32; 4] = std::array::from_fn(|m| (l[m] + l[4 + m]) + (l[8 + m] + l[12 + m]));
    let mut acc = (t[0] + t[2]) + (t[1] + t[3]);
    for k in body..n {
        acc += get(k);
    }
    acc
}

// -------------------------------------------------------------------------
// Reader, printer, predicates.
// -------------------------------------------------------------------------

#[test]
fn reader_and_printer_round_trip() {
    assert_eq!(evf("1.5f0").to_bits(), f32::to_bits(1.5));
    assert_eq!(evf("1f3").to_bits(), f32::to_bits(1000.0));
    assert_eq!(evf("-2.5F-3").to_bits(), f32::to_bits(-2.5e-3));
    // Parsed directly as f32, not via f64 (no double rounding).
    assert_eq!(evf("0.1f0").to_bits(), 0.1f32.to_bits());
    assert_eq!(ev("1.5f0"), "1.5f0");
    assert_eq!(ev("2f0"), "2.0f0");
    assert_eq!(ev("0.1f0"), "0.1f0");
    // A plain decimal stays float64.
    assert_eq!(ev("1.5"), show(LispVal::Float(1.5)));
    // Printed form reads back to the same bits.
    assert_eq!(
        evf("(string->number (number->string 0.3f0))").to_bits(),
        f32::to_bits(0.3)
    );
}

#[test]
fn predicates_and_equality() {
    assert_eq!(ev("(float32p 1.5f0)"), "T");
    assert_eq!(ev("(float32p 1.5)"), "()");
    assert_eq!(ev("(floatp 1.5f0)"), "T");
    assert_eq!(ev("(numberp 1.5f0)"), "T");
    // `=` is numeric; `equal` keeps the precisions apart.
    assert_eq!(ev("(= 1.5f0 1.5)"), "T");
    assert_eq!(ev("(equal 1.5f0 1.5)"), "()");
    assert_eq!(ev("(equal 1.5f0 1.5f0)"), "T");
    // Comparison is exact: 0.1f0 is not 0.1.
    assert_eq!(ev("(= 0.1f0 0.1)"), "()");
    assert_eq!(ev("(< 0.1 0.1f0)"), "T");
    assert_eq!(ev("(type-of 1.5f0)"), "FLOAT32");
}

// -------------------------------------------------------------------------
// Dynamic arithmetic: f32 rounding and contagion.
// -------------------------------------------------------------------------

#[test]
fn contagion_rules() {
    // f32 ⊕ f32 → f32
    assert_eq!(
        evf("(+ 0.1f0 0.2f0)").to_bits(),
        f32::to_bits(0.1f32 + 0.2f32)
    );
    // int ⊕ f32 → f32 (the int rounds to f32)
    assert_eq!(
        evf("(+ 16777217 0f0)").to_bits(),
        f32::to_bits(16_777_216.0)
    );
    assert_eq!(evf("(* 3 0.1f0)").to_bits(), f32::to_bits(3.0 * 0.1f32));
    // anything ⊕ f64 → f64, with the f32 widened exactly
    assert_eq!(ev("(+ 0.1f0 0.0)"), show(LispVal::Float(f64::from(0.1f32))));
    assert_eq!(
        ev("(+ 0.1f0 0.2)"),
        show(LispVal::Float(f64::from(0.1f32) + 0.2))
    );
    // `float` is float64; `float32` narrows.
    assert_eq!(ev("(float 0.1f0)"), show(LispVal::Float(f64::from(0.1f32))));
    assert_eq!(evf("(float32 0.1)").to_bits(), f32::to_bits(0.1));
    assert_eq!(
        evf("(float32 16777217)").to_bits(),
        f32::to_bits(16_777_216.0)
    );
}

#[test]
fn every_step_rounds_to_f32() {
    // Ten additions of 0.1 in f32 vs the f64 chain rounded once: they differ,
    // and Lamedh must give the f32 chain.
    let mut acc = 0.0f32;
    for _ in 0..10 {
        acc += 0.1f32;
    }
    let once = {
        let mut a = 0.0f64;
        for _ in 0..10 {
            a += f64::from(0.1f32);
        }
        a as f32
    };
    assert_ne!(acc.to_bits(), once.to_bits(), "test premise: chains differ");
    let got = evf("(let ((s 0f0)) (dotimes (i 10) (setq s (+ s 0.1f0))) s)");
    assert_eq!(got.to_bits(), acc.to_bits());

    // a*b+c: two roundings in f32, never fused.
    let (a, b, c) = (1.1f32, 1.1f32, 0.1f32);
    let got = evf("(+ (* 1.1f0 1.1f0) 0.1f0)");
    assert_eq!(got.to_bits(), (a * b + c).to_bits());

    // Division and subtraction.
    assert_eq!(evf("(/ 1f0 3f0)").to_bits(), (1.0f32 / 3.0).to_bits());
    assert_eq!(
        evf("(- 1f0 0.1f0 0.2f0)").to_bits(),
        (1.0f32 - (0.1f32 + 0.2f32)).to_bits()
    );
}

#[test]
fn transcendentals_round_once_to_f32() {
    for (src, x) in [
        ("(sqrt 2f0)", f64::from(2.0f32).sqrt() as f32),
        ("(sin 1f0)", f64::from(1.0f32).sin() as f32),
        ("(exp 0.5f0)", f64::from(0.5f32).exp() as f32),
        ("(log 3f0)", f64::from(3.0f32).ln() as f32),
    ] {
        assert_eq!(evf(src).to_bits(), x.to_bits(), "{src}");
    }
    // An f64 argument keeps the f64 result.
    assert_eq!(ev("(sqrt 2.0)"), show(LispVal::Float(2.0f64.sqrt())));
}

#[test]
fn float64_results_are_unchanged() {
    assert_eq!(ev("(+ 0.1 0.2)"), show(LispVal::Float(0.1 + 0.2)));
    assert_eq!(ev("(* 3 0.1)"), show(LispVal::Float(3.0 * 0.1)));
    assert_eq!(ev("(sqrt 2.0)"), show(LispVal::Float(2.0f64.sqrt())));
    assert_eq!(ev("(type-of 1.5)"), "FLOAT");
    assert_eq!(ev("(/ 1.0 3.0)"), show(LispVal::Float(1.0 / 3.0)));
}

// -------------------------------------------------------------------------
// Packed storage.
// -------------------------------------------------------------------------

#[test]
fn float32_typed_array_is_packed_and_zero_copy() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        let v = eval_all(
            "(setq v (typed-array 5 'float32)) \
             (dotimes (i 5) (aset v i (/ 1.0 (+ i 1)))) v",
            &env,
        )
        .unwrap()
        .pop()
        .unwrap();
        let LispVal::TypedArray(arr) = &v else {
            panic!("expected a typed array")
        };
        assert_eq!(arr.elem, ElemTy::Float32);
        assert_eq!(arr.len(), 5);
        // A float64 stored into a float32 array rounds to f32.
        let expect: Vec<f32> = (0..5).map(|i| (1.0 / (i as f64 + 1.0)) as f32).collect();
        arr.with_f32_slice(|s| assert_eq!(s, &expect[..])).unwrap();
        // Writes through the zero-copy slice are visible to Lisp.
        arr.with_f32_slice_mut(|s| s[2] = 7.25).unwrap();
        assert!(matches!(eval_str("(aref v 2)", &env).unwrap(), LispVal::Float32(x) if x == 7.25));
        assert!(matches!(eval_str("(aref v 0)", &env).unwrap(), LispVal::Float32(x) if x == 1.0));
        // A float64 array is not an f32 slice.
        let w = eval_str("(typed-array 3 'float64)", &env).unwrap();
        let LispVal::TypedArray(w) = &w else { panic!() };
        assert!(w.with_f32_slice(|_| ()).is_none());
    });
}

#[test]
fn dynamic_array_ops_on_float32_arrays() {
    // array-sum over a packed f32 array uses the 16-lane shape.
    for n in [0usize, 1, 15, 16, 17, 33, 40] {
        let xs: Vec<f32> = (0..n).map(|i| 1.0 / (i as f32 + 1.0)).collect();
        let src = format!(
            "(let ((v (typed-array {n} 'float32))) \
               (dotimes (i {n}) (aset v i (/ 1f0 (+ i 1)))) (array-sum v))"
        );
        let got = evf(&src);
        assert_eq!(
            got.to_bits(),
            reduce16(n, |i| xs[i]).to_bits(),
            "array-sum n={n}"
        );
    }
    let got = evf(
        "(let ((o (typed-array 3 'float32)) (a (typed-array 3 'float32))) \
           (dotimes (i 3) (aset a i (* 0.1f0 (+ i 1)))) \
           (array-mul! o a a) (aref o 2))",
    );
    let a2 = 0.1f32 * 3.0;
    assert_eq!(got.to_bits(), (a2 * a2).to_bits());
}

// -------------------------------------------------------------------------
// Typed tiers.
// -------------------------------------------------------------------------

fn jit_with(defs: &[&str]) -> Jit {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    for src in defs {
        let form = read(src, &env).unwrap_or_else(|e| panic!("read `{src}`: {e}"));
        j.define(&form)
            .unwrap_or_else(|e| panic!("define `{src}`: {e}"));
    }
    j
}

/// compiled (native or closure), Core interpreter, tracer.
fn all_tiers(j: &Jit, name: &str, args: &[Value]) -> [Value; 3] {
    j.compile_all();
    let c = j.call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"));
    j.deoptimize_all();
    let i = j.call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"));
    let (t, _) = j
        .trace_call(name, args)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    j.compile_all();
    [c, i, t]
}

fn f(v: &Value) -> f32 {
    match v {
        Value::Float32(x) => *x,
        other => panic!("expected Value::Float32, got {other:?}"),
    }
}

fn arr(xs: &[f32]) -> Value {
    Value::Array(xs.iter().map(|x| Value::Float32(*x)).collect())
}

#[test]
fn typed_scalar_kernels_match_rust_f32_on_every_tier() {
    let j = jit_with(&[
        "(defun-typed (axpy float32) ((a float32) (x float32) (y float32)) (+ (* a x) y))",
        "(defun-typed (q float32) ((a float32) (b float32)) (/ (- a b) (+ a 1)))",
        "(defun-typed (s32 float32) ((x float32)) (sqrt x))",
        "(defun-typed (sn float32) ((x float32)) (sin x))",
        "(defun-typed (wid float64) ((x float32)) (float x))",
        "(defun-typed (nar float32) ((x float64)) (float32 x))",
        "(defun-typed (i2s float32) ((n int64)) (float32 n))",
        "(defun-typed (fl int64) ((x float32)) (floor x))",
        "(defun-typed (lt bool) ((x float32)) (< x 1))",
        "(defun-typed (mx float32) ((x float32) (y float32)) (max x y))",
        "(defun-typed (ab float32) ((x float32)) (abs x))",
        "(defun-typed (neg float32) ((x float32)) (- x))",
    ]);
    // Tier-outer: switching tiers recompiles every function, so do it once
    // per tier, not once per call.
    for tier in 0..3 {
        if tier == 0 {
            j.compile_all();
        } else {
            j.deoptimize_all();
        }
        let call = |name: &str, args: &[Value]| -> Value {
            if tier == 2 {
                j.trace_call(name, args)
                    .unwrap_or_else(|e| panic!("{name}: {e}"))
                    .0
            } else {
                j.call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
            }
        };
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..200 {
            let (a, x, y) = (r.f(-4.0, 4.0), r.f(-4.0, 4.0), r.f(-4.0, 4.0));
            let px = x.abs();
            let checks: [(&str, Vec<Value>, f32); 6] = [
                (
                    "axpy",
                    vec![Value::Float32(a), Value::Float32(x), Value::Float32(y)],
                    a * x + y,
                ),
                (
                    "q",
                    vec![Value::Float32(a), Value::Float32(x)],
                    (a - x) / (a + 1.0),
                ),
                ("s32", vec![Value::Float32(px)], px.sqrt()),
                ("sn", vec![Value::Float32(x)], f64::from(x).sin() as f32),
                ("mx", vec![Value::Float32(a), Value::Float32(x)], a.max(x)),
                ("ab", vec![Value::Float32(x)], x.abs()),
            ];
            for (name, args, want) in checks {
                assert_eq!(
                    f(&call(name, &args)).to_bits(),
                    want.to_bits(),
                    "{name}({args:?}) tier {tier}"
                );
            }
            assert_eq!(
                call("wid", &[Value::Float32(x)]),
                Value::Float(f64::from(x))
            );
            let d = f64::from(a) * 1.000_000_1;
            assert_eq!(
                f(&call("nar", &[Value::Float(d)])).to_bits(),
                (d as f32).to_bits()
            );
            assert_eq!(
                call("fl", &[Value::Float32(x)]),
                Value::Int(x.floor() as i64)
            );
            assert_eq!(call("lt", &[Value::Float32(x)]), Value::Bool(x < 1.0));
        }
        assert_eq!(f(&call("i2s", &[Value::Int(16_777_217)])), 16_777_216.0);
        assert_eq!(
            f(&call("neg", &[Value::Float32(0.0)])).to_bits(),
            (-0.0f32).to_bits()
        );
    }
    j.compile_all();
}

#[test]
fn typed_f32_never_mixes_with_f64_implicitly() {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    let bad = read(
        "(defun-typed (mix float64) ((x float32) (y float64)) (+ x y))",
        &env,
    )
    .unwrap();
    assert!(j.define(&bad).is_err(), "f32 + f64 must not type-check");
    // An int literal coerces to an f32 constant; a float64 literal does not.
    let ok = read("(defun-typed (k float32) ((x float32)) (+ x 2))", &env).unwrap();
    j.define(&ok).unwrap();
    let bad = read("(defun-typed (k2 float32) ((x float32)) (+ x 2.5))", &env).unwrap();
    assert!(
        j.define(&bad).is_err(),
        "f32 + f64 literal must not type-check"
    );
}

const SUM: &str = "(defun-typed (vsum float32) ((v (array float32))) (array-sum v))";
const DOT: &str =
    "(defun-typed (vdot float32) ((v (array float32)) (w (array float32))) (array-dot v w))";
const LOOP_SUM: &str = "(defun-typed (lsum float32) ((v (array float32))) \
     (let ((s 0f0)) (dotimes (i (array-length* v)) (setq s (+ s (aref v i)))) s))";

#[test]
fn reductions_match_the_documented_shape_on_every_tier() {
    let j = jit_with(&[SUM, DOT, LOOP_SUM]);
    let mut r = Rng(42);
    for n in 0..=40usize {
        let xs: Vec<f32> = (0..n).map(|_| r.f(-1.0, 1.0)).collect();
        let ys: Vec<f32> = (0..n).map(|_| r.f(-1.0, 1.0)).collect();
        let want_sum = reduce16(n, |i| xs[i]);
        let want_dot = reduce16(n, |i| xs[i] * ys[i]);
        let want_loop = xs.iter().fold(0.0f32, |s, x| s + x);
        for (tier, got) in all_tiers(&j, "vsum", &[arr(&xs)]).iter().enumerate() {
            assert_eq!(
                f(got).to_bits(),
                want_sum.to_bits(),
                "sum n={n} tier {tier}"
            );
        }
        for (tier, got) in all_tiers(&j, "vdot", &[arr(&xs), arr(&ys)])
            .iter()
            .enumerate()
        {
            assert_eq!(
                f(got).to_bits(),
                want_dot.to_bits(),
                "dot n={n} tier {tier}"
            );
        }
        for (tier, got) in all_tiers(&j, "lsum", &[arr(&xs)]).iter().enumerate() {
            assert_eq!(
                f(got).to_bits(),
                want_loop.to_bits(),
                "loop sum n={n} tier {tier}"
            );
        }
    }
}

#[test]
fn elementwise_ops_match_rust_f32_for_lengths_0_to_40() {
    let j = jit_with(&[
        "(defun-typed (add! (array float32)) ((o (array float32)) (a (array float32)) (b (array float32))) (array-add! o a b))",
        "(defun-typed (mul! (array float32)) ((o (array float32)) (a (array float32)) (b (array float32))) (array-mul! o a b))",
        "(defun-typed (div! (array float32)) ((o (array float32)) (a (array float32)) (b (array float32))) (array-div! o a b))",
        "(defun-typed (scl! (array float32)) ((o (array float32)) (a (array float32)) (s float32)) (array-scale! o a s))",
    ]);
    let mut r = Rng(7);
    for n in 0..=40usize {
        let a: Vec<f32> = (0..n).map(|_| r.f(-3.0, 3.0)).collect();
        let b: Vec<f32> = (0..n).map(|_| r.f(0.5, 3.0)).collect();
        let s = r.f(-2.0, 2.0);
        let o = arr(&vec![0.0; n]);
        let cases: [(&str, Vec<Value>, Vec<f32>); 4] = [
            (
                "add!",
                vec![o.clone(), arr(&a), arr(&b)],
                a.iter().zip(&b).map(|(x, y)| x + y).collect(),
            ),
            (
                "mul!",
                vec![o.clone(), arr(&a), arr(&b)],
                a.iter().zip(&b).map(|(x, y)| x * y).collect(),
            ),
            (
                "div!",
                vec![o.clone(), arr(&a), arr(&b)],
                a.iter().zip(&b).map(|(x, y)| x / y).collect(),
            ),
            (
                "scl!",
                vec![o.clone(), arr(&a), Value::Float32(s)],
                a.iter().map(|x| x * s).collect(),
            ),
        ];
        for (name, args, want) in cases {
            for tier in 0..2 {
                if tier == 0 {
                    j.compile_all();
                } else {
                    j.deoptimize_all();
                }
                let (_rv, upd, _) = j
                    .call_with_array_writeback(name, &args)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
                let Some(Value::Array(out)) = upd[0].clone() else {
                    panic!("{name}: out param must write back")
                };
                let got: Vec<u32> = out.iter().map(|v| f(v).to_bits()).collect();
                let want: Vec<u32> = want.iter().map(|x| x.to_bits()).collect();
                assert_eq!(got, want, "{name} n={n} tier {tier}");
            }
        }
    }
    j.compile_all();
}

#[test]
fn typed_and_dynamic_agree() {
    // The same source, once through defun-typed (compiled) and once through
    // the dynamic evaluator under a fresh name.
    let src = "(defun-typed (g32 float32) ((x float32) (y float32)) \
                 (let ((acc 0f0)) \
                   (dotimes (i 9) (setq acc (+ (* acc x) (/ y (float32 (+ i 1)))))) \
                   (sqrt (abs acc))))\n\
               (defun d32 (x y) \
                 (let ((acc 0f0)) \
                   (dotimes (i 9) (setq acc (+ (* acc x) (/ y (float32 (+ i 1)))))) \
                   (sqrt (abs acc))))\n\
               ";
    let text = ev(&format!(
        "{src}\n(list (equal (g32 1.1f0 0.3f0) (d32 1.1f0 0.3f0)) (float32p (g32 1.1f0 0.3f0)) (not (null (compiled-p 'g32))))"
    ));
    assert_eq!(
        text, "(T T T)",
        "typed vs dynamic agreement, f32 result, compiled"
    );
}

// -------------------------------------------------------------------------
// The word-layout blocker, kernel and portable checker.
// -------------------------------------------------------------------------

#[test]
fn late_float32_element_type_is_rejected_by_kernel_and_portable_checker() {
    let text = ev(
        "(defun k (n) (let ((a (array n))) (aref a 0) (aset a 0 1.5f0) a)) \
         (list (explain-compile 'k) (hm-compile-verdict 'k))",
    );
    let needle = "accessed before its element type is known to be float32";
    assert_eq!(
        text.matches(needle).count(),
        2,
        "kernel and portable checker must both report the blocker: {text}"
    );
}

#[test]
fn plain_defun_with_float32_auto_compiles() {
    let text = ev("(defun af (x) (+ (* x 2f0) 1)) (list (see-type 'af) (af 1.5f0))");
    assert!(text.contains("FLOAT32"), "{text}");
    assert!(text.ends_with("4.0f0)"), "{text}");
}

// -------------------------------------------------------------------------
// Raw native entry.
// -------------------------------------------------------------------------

#[cfg(feature = "jit")]
#[test]
fn native_entry_float32_fast_paths() {
    use lamedh::jit::entry::NativeTy;
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(
            "(defun-typed (sdf32 float32) ((x float32) (y float32) (z float32))\n\
               (- (sqrt (+ (* x x) (+ (* y y) (* z z)))) 1f0))\n\
             (defun-typed (h32 float32) ((x float32)) (* x 0.5f0))",
            &env,
        )
        .unwrap();
        let h = lamedh::native_entry("sdf32", &env).expect("extract sdf32");
        assert_eq!(h.params(), &[NativeTy::Float32; 3]);
        assert_eq!(h.ret(), NativeTy::Float32);
        let mut r = Rng(3);
        for _ in 0..1000 {
            let (x, y, z) = (r.f(-2.0, 2.0), r.f(-2.0, 2.0), r.f(-2.0, 2.0));
            let want = (x * x + (y * y + z * z)).sqrt() - 1.0;
            assert_eq!(h.call_f32x3(x, y, z).to_bits(), want.to_bits());
        }
        let h = lamedh::native_entry("h32", &env).expect("extract h32");
        assert_eq!(h.call_f32x1(3.0), 1.5);
        assert_eq!(
            h.call_words(&[3.0f32.to_bits() as u64]),
            1.5f32.to_bits() as u64
        );
    });
}

// -------------------------------------------------------------------------
// Typed host intrinsics (#430) over f32.
// -------------------------------------------------------------------------

extern "C" fn host_fma32(a: f32, b: f32, c: f32) -> f32 {
    a * b + c
}

#[test]
fn float32_typed_host_intrinsic() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        env.register_typed_host_fn("fma32", host_fma32 as extern "C" fn(f32, f32, f32) -> f32);
        eval_all(
            "(defun-typed (acc32 float32) ((n int64)) \
               (let ((s 0f0)) (dotimes (i n) (setq s (fma32 s 1.5f0 0.1f0))) s))",
            &env,
        )
        .unwrap();
        #[cfg(feature = "jit")]
        assert_eq!(env.jit_tier("acc32"), Some(lamedh::jit::Tier::Native));
        let mut want = 0.0f32;
        for _ in 0..7 {
            want = want * 1.5 + 0.1;
        }
        match eval_str("(acc32 7)", &env).unwrap() {
            LispVal::Float32(x) => assert_eq!(x.to_bits(), want.to_bits()),
            other => panic!("expected float32, got {other:?}"),
        }
        // The untyped shim takes and returns float32.
        match eval_str("(fma32 2f0 3f0 0.5f0)", &env).unwrap() {
            LispVal::Float32(x) => assert_eq!(x, 6.5),
            other => panic!("expected float32, got {other:?}"),
        }
    });
}

#[test]
fn cons_onto_a_float32_is_a_pair_in_the_native_checker() {
    // `float32` is a ground non-list type, as `float64` is: consing onto one
    // makes a dotted pair. The native checker used to treat it as a list
    // tail and report a false type error (the portable checker agreed with
    // this already).
    let out = ev("(defun c32 (k) (cons k 2.0f0)) (jit-optimize c32)");
    assert!(out.contains("(pair a float32)"), "{out}");
    assert!(!out.contains("type error"), "{out}");
}

#[test]
fn float32_protocol_instance_is_a_ground_instance_for_the_checker() {
    // `float32` in a `definstance` signature is a type word, not a type
    // variable: the instance must be selected for a float32 argument. It
    // used to register as `(forall (float32) ...)`, which matched nothing,
    // so any checked caller got "no `MAG` instance for float32".
    let out = ev("(defprotocol mag)
                  (definstance mag ((x float64)) float64 (* x 2.0))
                  (definstance mag ((x float32)) float32 (* x 3.0f0))
                  (defun u32 (y) (+ (mag (float32 y)) 1.0f0))
                  (jit-optimize u32)");
    assert!(out.contains("(-> (a) float32))"), "{out}");
    assert!(!out.contains("type error"), "{out}");
    assert_eq!(
        ev("(defprotocol mag)
            (definstance mag ((x float32)) float32 (* x 3.0f0))
            (list (mag 2.0f0) (mag (float32 1)))"),
        "(6.0f0 3.0f0)"
    );
}
