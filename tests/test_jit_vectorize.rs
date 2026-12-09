//! Layer 1 vectorization (#427): index-local elementwise `while` loops over
//! `float64`/`float32` typed arrays run in SIMD lanes in the native tier.
//!
//! The contract under test is bit-identity: the vectorized loop stores the
//! same words as the scalar native loop and as the interpreter, for every
//! length (vector body plus scalar tail), with aliased arguments, with NaN,
//! infinities, signed zeros and subnormals in the data, and when the bounds
//! guard fails and the checked copy runs instead.

mod test_helpers;

use lamedh::{LispVal, eval_line, eval_str};
use test_helpers::env_with_stdlib;

/// The kernels, each in three editions: `-v` (vectorizable), `-s` (scalar
/// native: a leading `(setq z 0)` statement keeps the loop bounds-hoisted
/// but makes it ineligible for lanes) and `-i` (interpreter only).
const KERNELS: &str = r#"
(defun* axpy-v ((y (array float64)) (x (array float64)) (s float64) (n int64)) int64
  (let ((i 0)) (while (< i n) (aset y i (+ (* s (aref x i)) (aref y i))) (setq i (+ i 1))) i))

(defun* axpy-s ((y (array float64)) (x (array float64)) (s float64) (n int64)) int64
  (let ((i 0) (z 0)) (while (< i n) (setq z 0) (aset y i (+ (* s (aref x i)) (aref y i))) (setq i (+ i 1))) i))

(defun axpy-i (y x s n) (declare (no-compile))
  (let ((i 0)) (while (< i n) (aset y i (+ (* s (aref x i)) (aref y i))) (setq i (+ i 1))) i))

(defun* mix-v ((o (array float64)) (a (array float64)) (b (array float64)) (n int64)) int64
  (let ((i 0))
    (while (< i n)
      (aset o i (/ (- (aref a i) 0.5) (aref b i)))
      (aset a i (* (aref o i) (aref b i)))
      (setq i (+ i 1)))
    i))

(defun* mix-s ((o (array float64)) (a (array float64)) (b (array float64)) (n int64)) int64
  (let ((i 0) (z 0))
    (while (< i n)
      (setq z 0)
      (aset o i (/ (- (aref a i) 0.5) (aref b i)))
      (aset a i (* (aref o i) (aref b i)))
      (setq i (+ i 1)))
    i))

(defun mix-i (o a b n) (declare (no-compile))
  (let ((i 0))
    (while (< i n)
      (aset o i (/ (- (aref a i) 0.5) (aref b i)))
      (aset a i (* (aref o i) (aref b i)))
      (setq i (+ i 1)))
    i))

(defun* f32-v ((o (array float32)) (a (array float32)) (s float32) (n int64)) int64
  (let ((i 0)) (while (< i n) (aset o i (/ (- (aref a i) s) (aref o i))) (setq i (+ i 1))) i))

(defun* f32-s ((o (array float32)) (a (array float32)) (s float32) (n int64)) int64
  (let ((i 0) (z 0)) (while (< i n) (setq z 0) (aset o i (/ (- (aref a i) s) (aref o i))) (setq i (+ i 1))) i))

(defun f32-i (o a s n) (declare (no-compile))
  (let ((i 0)) (while (< i n) (aset o i (/ (- (aref a i) s) (aref o i))) (setq i (+ i 1))) i))

(defun special-f64 (k)
  (let ((r (mod k 11)))
    (cond ((= r 0) (/ 0.0 0.0))
          ((= r 1) (- (/ 0.0 0.0)))
          ((= r 2) (/ 1.0 0.0))
          ((= r 3) (/ -1.0 0.0))
          ((= r 4) -0.0)
          ((= r 5) 0.0)
          ((= r 6) 1.0e-320)
          ((= r 7) 1.0e308)
          (t (/ (float (- (mod (* k 7) 23) 11)) 3.0)))))

(defun mk (ty n seed)
  (let ((x (typed-array n ty)))
    (dotimes (k n)
      (let ((v (special-f64 (+ k seed))))
        (aset x k (if (eq ty 'float32) (float32 v) v))))
    x))
"#;

fn env() -> lamedh::Shared<lamedh::environment::Environment> {
    let e = env_with_stdlib();
    for form in KERNELS.split("\n\n") {
        if !form.trim().is_empty() {
            eval_line(form, &e);
        }
    }
    e
}

/// The raw storage words of the typed array bound to global `name`.
fn words(name: &str, e: &lamedh::Shared<lamedh::environment::Environment>) -> Vec<u64> {
    match eval_str(name, e).expect("bound") {
        LispVal::TypedArray(ref ta) => ta.data.borrow().clone(),
        other => panic!("{name} is not a typed array: {other:?}"),
    }
}

/// Run `call` (with `{k}` replaced by the kernel edition) on fresh copies of
/// the inputs set up by `setup`, for every edition, and require identical
/// result words, identical return values and identical array words.
fn agree(
    e: &lamedh::Shared<lamedh::environment::Environment>,
    kernel: &str,
    setup: &str,
    call: &str,
    arrays: &[&str],
) {
    agree_in(e, kernel, setup, call, arrays, &["v", "s", "i"]);
}

/// [`agree`] over the given editions only.
fn agree_in(
    e: &lamedh::Shared<lamedh::environment::Environment>,
    kernel: &str,
    setup: &str,
    call: &str,
    arrays: &[&str],
    editions: &[&str],
) {
    let mut seen: Option<(String, Vec<Vec<u64>>)> = None;
    for ed in editions {
        eval_line(setup, e);
        let ret = eval_line(&call.replace("{k}", &format!("{kernel}-{ed}")), e);
        let ws: Vec<Vec<u64>> = arrays.iter().map(|a| words(a, e)).collect();
        match &seen {
            None => seen = Some((ret, ws)),
            Some((r0, w0)) => {
                assert_eq!(&ret, r0, "{kernel}-{ed}: return value, {setup} {call}");
                assert_eq!(&ws, w0, "{kernel}-{ed}: array words, {setup} {call}");
            }
        }
    }
}

#[test]
fn kernels_compile_native() {
    let e = env();
    for k in ["axpy-v", "axpy-s", "mix-v", "mix-s", "f32-v", "f32-s"] {
        let tier = eval_line(&format!("(compiled-p '{k})"), &e);
        #[cfg(feature = "jit")]
        assert_eq!(tier, "NATIVE", "{k}");
        #[cfg(not(feature = "jit"))]
        assert_ne!(tier, "()", "{k}");
    }
}

#[test]
fn every_length_matches_scalar_and_interpreter() {
    let e = env();
    for n in 0..=37 {
        let setup = format!("(progn (setq $y (mk 'float64 {n} 3)) (setq $x (mk 'float64 {n} 5)))");
        agree(
            &e,
            "axpy",
            &setup,
            &format!("({{k}} $y $x 1.5 {n})"),
            &["$y", "$x"],
        );
        let setup = format!(
            "(progn (setq $o (mk 'float64 {n} 1)) (setq $a (mk 'float64 {n} 4)) (setq $b (mk 'float64 {n} 9)))"
        );
        agree(
            &e,
            "mix",
            &setup,
            &format!("({{k}} $o $a $b {n})"),
            &["$o", "$a", "$b"],
        );
        let setup = format!("(progn (setq $o (mk 'float32 {n} 2)) (setq $a (mk 'float32 {n} 6)))");
        agree(
            &e,
            "f32",
            &setup,
            &format!("({{k}} $o $a (float32 0.25) {n})"),
            &["$o", "$a"],
        );
    }
}

#[test]
fn aliased_arguments_match() {
    let e = env();
    for n in [1, 2, 3, 4, 5, 8, 13, 32, 33] {
        let setup = format!("(setq $y (mk 'float64 {n} 3))");
        agree(
            &e,
            "axpy",
            &setup,
            &format!("({{k}} $y $y -2.0 {n})"),
            &["$y"],
        );
        let setup = format!("(setq $a (mk 'float64 {n} 4))");
        agree(&e, "mix", &setup, &format!("({{k}} $a $a $a {n})"), &["$a"]);
        let setup = format!("(progn (setq $a (mk 'float64 {n} 4)) (setq $b (mk 'float64 {n} 8)))");
        agree(
            &e,
            "mix",
            &setup,
            &format!("({{k}} $a $a $b {n})"),
            &["$a", "$b"],
        );
        agree(
            &e,
            "mix",
            &setup,
            &format!("({{k}} $b $a $b {n})"),
            &["$a", "$b"],
        );
        let setup = format!("(setq $o (mk 'float32 {n} 2))");
        agree(
            &e,
            "f32",
            &setup,
            &format!("({{k}} $o $o (float32 3.0) {n})"),
            &["$o"],
        );
    }
}

#[test]
fn partial_ranges_and_failed_guards_match() {
    let e = env();
    // n shorter than the arrays: only the prefix changes.
    let setup = "(progn (setq $y (mk 'float64 19 3)) (setq $x (mk 'float64 19 5)))";
    agree(&e, "axpy", setup, "({k} $y $x 1.5 11)", &["$y", "$x"]);
    // n longer than an array: the guard fails and the checked copy runs.
    // Both native editions report the same condition and leave the same
    // words. The interpreter is left out of the array-word comparison on
    // purpose: on an out-of-range access it stops at once, while the native
    // checked path records the error, substitutes 0 and finishes the loop
    // (pre-existing behaviour, independent of vectorization; the condition
    // and return value still agree).
    let native = ["v", "s"];
    let setup = "(progn (setq $y (mk 'float64 9 3)) (setq $x (mk 'float64 6 5)))";
    let call = "(handler-case ({k} $y $x 1.5 9) (error (c) (error-message c)))";
    agree_in(&e, "axpy", setup, call, &["$y", "$x"], &native);
    agree_in(&e, "axpy", setup, call, &[], &["v", "i"]);
    let setup = "(progn (setq $o (mk 'float32 5 2)) (setq $a (mk 'float32 3 6)))";
    let call = "(handler-case ({k} $o $a (float32 1.0) 5) (error (c) (error-message c)))";
    agree_in(&e, "f32", setup, call, &["$o", "$a"], &native);
    agree_in(&e, "f32", setup, call, &[], &["v", "i"]);
}
