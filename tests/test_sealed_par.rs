//! Issue #437: sealed kernels (`sealed-p`, `why-not-sealed`) and the sealed
//! bulk ops `par-map!` / `par-fill!`.
//!
//! The contract under test: a bulk op's result is exactly the sequential
//! loop's — same words, same conditions, same flags — whether it ran the
//! kernel's native code across the worker pool, on the calling thread, or
//! fell back to ordinary application; and an error leaves the array as it
//! was.

mod test_helpers;

use lamedh::eval_line;
use test_helpers::env_with_stdlib;

fn run(src: &str) -> lamedh::Shared<lamedh::environment::Environment> {
    let e = env_with_stdlib();
    for form in src.split("\n\n") {
        if !form.trim().is_empty() {
            eval_line(form, &e);
        }
    }
    e
}

const KERNELS: &str = r#"
(defun* sq ((x float64)) float64 (* x x))

(defun* sdf ((x float64)) float64 (- (sqrt (+ (* x x) 0.25 0.0625)) 1.0))

(defun* fib ((n int64)) int64 (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))

(defun* fibf ((n int64)) int64 (fib (mod n 18)))

(defun* half ((i int64)) float64 (* 0.5 (float i)))

(defun* collatz ((n int64)) int64
  (let ((steps 0) (k (+ n 1)))
    (while (> k 1)
      (if (= (mod k 2) 0) (setq k (/ k 2)) (setq k (+ (* 3 k) 1)))
      (setq steps (+ steps 1)))
    steps))

(defun* scratch ((n int64)) int64
  (let ((a (array 8)) (acc 0))
    (dotimes (i 8) (aset a i (* i n)))
    (dotimes (i 8) (setq acc (+ acc (aref a i))))
    acc))

(defun* dz ((x int64)) int64 (/ 100 x))

(defun* big ((x int64)) int64 (* x 4611686018427387904))
"#;

/// The sequential reference: fill/map with a plain `dotimes` loop.
fn reference_fill(
    e: &lamedh::Shared<lamedh::environment::Environment>,
    k: &str,
    elem: &str,
    n: usize,
) -> String {
    eval_line(
        &format!("(let ((r (typed-array {n} '{elem}))) (dotimes (i {n}) (aset r i ({k} i))) r)"),
        e,
    )
}

#[test]
fn sealed_p_classifies_kernels() {
    let e = run(KERNELS);
    let jit = cfg!(feature = "jit");
    let t = if jit { "T" } else { "()" };
    for k in [
        "sq", "sdf", "fib", "fibf", "half", "collatz", "scratch", "dz",
    ] {
        assert_eq!(eval_line(&format!("(sealed-p '{k})"), &e), t, "{k}");
    }
    if jit {
        assert_eq!(eval_line("(why-not-sealed 'fibf)", &e), "()");
    }
    // Not typed functions at all.
    assert_eq!(eval_line("(sealed-p 'car)", &e), "()");
    assert_eq!(eval_line("(sealed-p 'no-such-fn)", &e), "()");
    assert!(eval_line("(why-not-sealed 'car)", &e).contains("not bound to a typed function"));
    // An untyped redefinition shadows the typed registry entry.
    eval_line("(defun sq (x) (* x x x))", &e);
    assert_eq!(eval_line("(sealed-p 'sq)", &e), "()");
    assert!(eval_line("(why-not-sealed 'sq)", &e).contains("untyped"));
    // Argument errors.
    assert!(eval_line("(sealed-p \"sq\")", &e).contains("requires a symbol"));
}

#[test]
fn par_fill_and_par_map_match_the_sequential_loop() {
    let e = run(KERNELS);
    let n = 20_000;
    for (k, elem) in [
        ("half", "float64"),
        ("fibf", "int64"),
        ("collatz", "int64"),
        ("scratch", "int64"),
    ] {
        let want = reference_fill(&e, k, elem, n);
        for chunk in ["", " 1", " 7", " 4096", " 100000"] {
            let got = eval_line(
                &format!("(let ((r (typed-array {n} '{elem}))) (par-fill! '{k} r{chunk}))"),
                &e,
            );
            assert_eq!(got, want, "par-fill! {k} chunk{chunk}");
        }
    }
    // map: sq over half's fill, vs a dotimes map.
    eval_line(
        &format!("(setq *a* (par-fill! 'half (typed-array {n} 'float64)))"),
        &e,
    );
    let want = eval_line(
        &format!(
            "(let ((r (typed-array {n} 'float64))) (dotimes (i {n}) (aset r i (sdf (aref *a* i)))) r)"
        ),
        &e,
    );
    let got = eval_line("(par-map! 'sdf *a*)", &e);
    assert_eq!(got, want);
    // par-map! mutates in place and returns the array itself.
    assert_eq!(eval_line("*a*", &e), want);
}

#[test]
fn errors_leave_the_array_untouched() {
    let e = run(KERNELS);
    eval_line(
        "(setq *c* (par-fill! 'collatz (typed-array 1000 'int64)))",
        &e,
    );
    let before = eval_line("*c*", &e);
    // collatz 0 = 0 steps, so element 0 is a zero divisor.
    let err = eval_line("(par-map! 'dz *c*)", &e);
    assert!(err.contains("Division by zero"), "{err}");
    assert_eq!(eval_line("*c*", &e), before);
    // Same for a non-sealed (interpreted) kernel failing midway.
    let err = eval_line("(par-map! (lambda (x) (if (> x 50) (car x) x)) *c*)", &e);
    assert!(err.to_lowercase().contains("car"), "{err}");
    assert_eq!(eval_line("*c*", &e), before);
    // A kernel result the array cannot hold.
    let err = eval_line("(par-map! (lambda (x) 'sym) *c*)", &e);
    assert!(err.contains("cannot hold"), "{err}");
    assert_eq!(eval_line("*c*", &e), before);
}

#[test]
fn overflow_sets_the_flag_like_the_loop() {
    let e = run(KERNELS);
    let want = reference_fill(&e, "big", "int64", 64);
    assert_eq!(eval_line("(flag-set-p 'overflow)", &e), "T");
    eval_line("(clear-all-flags)", &e);
    let got = eval_line("(par-fill! 'big (typed-array 64 'int64) 4)", &e);
    assert_eq!(got, want);
    assert_eq!(eval_line("(flag-set-p 'overflow)", &e), "T");
}

#[test]
fn non_sealed_kernels_and_mismatched_signatures_still_work() {
    let e = run(KERNELS);
    // A lambda value (no name to seal).
    assert_eq!(
        eval_line(
            "(par-fill! (lambda (i) (* i i)) (typed-array 5 'int64))",
            &e
        ),
        "#<typed-array:int64 0 1 4 9 16>"
    );
    // An untyped named function.
    eval_line("(defun tri (i) (/ (* i (+ i 1)) 2))", &e);
    assert_eq!(
        eval_line("(par-fill! 'tri (typed-array 5 'int64))", &e),
        "#<typed-array:int64 0 1 3 6 10>"
    );
    // int results widen into a float array, as aset does.
    assert_eq!(
        eval_line("(par-fill! 'tri (typed-array 3 'float64))", &e),
        "#<typed-array:float64 0.0 1.0 3.0>"
    );
    // A sealed kernel whose signature does not fit the array takes the
    // ordinary path: `fib` over a float array is an int64 -> int64 kernel.
    assert_eq!(
        eval_line("(par-fill! 'fib (typed-array 4 'float64))", &e),
        "#<typed-array:float64 0.0 1.0 1.0 2.0>"
    );
    // Empty arrays.
    assert_eq!(
        eval_line("(par-map! 'sq (typed-array 0 'float64))", &e),
        "#<typed-array:float64>"
    );
}

#[test]
fn redefinition_is_picked_up_by_the_next_bulk_op() {
    let e = run(KERNELS);
    eval_line("(defun* k ((i int64)) int64 (+ i 1))", &e);
    assert_eq!(
        eval_line("(par-fill! 'k (typed-array 4 'int64))", &e),
        "#<typed-array:int64 1 2 3 4>"
    );
    eval_line("(defun* k ((i int64)) int64 (* i 10))", &e);
    assert_eq!(
        eval_line("(par-fill! 'k (typed-array 4 'int64))", &e),
        "#<typed-array:int64 0 10 20 30>"
    );
}

#[test]
fn cross_function_tail_calls_and_mutual_recursion_seal() {
    let e = run(r#"
(declare-typed (od int64) ((n int64)))

(defun-typed (ev int64) ((n int64)) (if (= n 0) 0 (od (- n 1))))

(defun-typed (od int64) ((n int64)) (if (= n 0) 1 (ev (- n 1))))

(defun* parity ((n int64)) int64 (ev (* n 1001)))
"#);
    if cfg!(feature = "jit") {
        assert_eq!(eval_line("(why-not-sealed 'parity)", &e), "()");
    }
    let want = reference_fill(&e, "parity", "int64", 300);
    assert_eq!(
        eval_line("(par-fill! 'parity (typed-array 300 'int64) 3)", &e),
        want
    );
}

#[test]
fn fuel_budget_is_honoured() {
    let e = run(KERNELS);
    // Under an armed budget the bulk op runs metered on the calling thread;
    // a budget too small for the work is exhausted, not bypassed.
    let out = eval_line(
        "(with-fuel 50 (par-fill! 'collatz (typed-array 1000 'int64)))",
        &e,
    );
    assert!(out.to_lowercase().contains("fuel"), "{out}");
    let want = reference_fill(&e, "collatz", "int64", 50);
    assert_eq!(
        eval_line(
            "(with-fuel 100000000 (par-fill! 'collatz (typed-array 50 'int64)))",
            &e
        ),
        want
    );
}

#[test]
fn argument_errors() {
    let e = run(KERNELS);
    assert!(eval_line("(par-map! 'sq '(1.0 2.0))", &e).contains("expected a typed array"));
    assert!(eval_line("(par-map! 'sq (typed-array 2 'float64) 0)", &e).contains("chunk size"));
    assert!(eval_line("(par-map! 'sq)", &e).contains("requires a kernel"));
    assert!(
        eval_line("(par-map! 'nope (typed-array 2 'float64))", &e).contains("kernel not found")
    );
}

/// The sealed native path itself (not the fallback) produced the words: run
/// the bulk op directly through the embedding API.
#[cfg(feature = "jit")]
#[test]
fn run_bulk_directly_matches_and_faults_on_conditions() {
    let e = run(KERNELS);
    let n = 50_000;
    let want: Vec<u64> = (0..n as u64)
        .map(|i| {
            let mut k = i + 1;
            let mut steps = 0u64;
            while k > 1 {
                k = if k % 2 == 0 { k / 2 } else { 3 * k + 1 };
                steps += 1;
            }
            steps
        })
        .collect();
    for chunk in [None, Some(1), Some(333), Some(n)] {
        let mut out = vec![0u64; n];
        let r = e
            .jit_with_sealed("COLLATZ", |k| {
                assert_eq!(k.name(), "COLLATZ");
                k.run_bulk(None, &mut out, chunk)
            })
            .expect("COLLATZ is sealed");
        assert_eq!(r, Ok(()), "chunk {chunk:?}");
        assert_eq!(out, want, "chunk {chunk:?}");
    }
    // A map over a source with a zero divisor records a condition.
    let src: Vec<u64> = vec![5, 4, 0, 2];
    let mut out = vec![0u64; 4];
    let r = e
        .jit_with_sealed("DZ", |k| k.run_bulk(Some(&src), &mut out, Some(1)))
        .unwrap();
    assert_eq!(r, Err(lamedh::jit::BulkFault));
    // Not sealed: the reasons come back.
    let why = e.jit_with_sealed("NOPE", |_| ()).unwrap_err();
    assert!(why[0].contains("not a typed function"), "{why:?}");
    assert!(lamedh::jit::bulk_threads() >= 1);
}

/// Native float codegen folds constant operands and unwraps word/f64
/// bit-casts between operations: the compiled kernel must still agree bit
/// for bit with the interpreter on signed zeros, infinities and NaN.
#[test]
fn folded_float_constants_agree_with_the_interpreter() {
    let e = run("");
    let bodies = [
        "(+ x (* -0.0 1.0))",
        "(- (* x 0.0) (* 1e308 10.0))",
        "(* (- 1e308 (* 1e308 10.0)) x)",
        "(+ x (- (* 1e308 10.0) (* 1e308 10.0)))",
        "(- (sqrt (+ (* x x) (* 0.5 0.5) (* 0.25 0.25))) 1.0)",
        "(/ (* x 3.0) (- 2.0 2.0))",
    ];
    for (k, body) in bodies.iter().enumerate() {
        eval_line(&format!("(defun* tf{k} ((x float64)) float64 {body})"), &e);
        eval_line(&format!("(defun uf{k} (x) {body})"), &e);
        if cfg!(feature = "jit") {
            assert_eq!(eval_line(&format!("(compiled-p 'tf{k})"), &e), "NATIVE");
        }
        for x in ["0.0", "-0.0", "1.5", "-2.25", "1e300"] {
            let t = eval_line(&format!("(tf{k} {x})"), &e);
            let u = eval_line(&format!("(uf{k} {x})"), &e);
            assert_eq!(t, u, "{body} at {x}");
        }
    }
}

/// Successive bulk ops recycle the buffer the previous one replaced: arrays
/// must never end up sharing storage or seeing each other's old contents.
#[test]
fn recycled_result_buffers_stay_private() {
    let e = run(KERNELS);
    let fib_ref = reference_fill(&e, "fibf", "int64", 3000);
    let col_ref = reference_fill(&e, "collatz", "int64", 3000);
    eval_line("(setq *p* (par-fill! 'fibf (typed-array 3000 'int64)))", &e);
    // *q*'s result likely lands in *p*'s replaced buffer, and so on.
    eval_line(
        "(setq *q* (par-fill! 'collatz (typed-array 3000 'int64)))",
        &e,
    );
    eval_line("(par-fill! 'fibf *p*)", &e);
    eval_line("(par-fill! 'collatz *q*)", &e);
    assert_eq!(eval_line("*p*", &e), fib_ref);
    assert_eq!(eval_line("*q*", &e), col_ref);
    // Writes to one array are not visible in the other.
    eval_line("(aset *q* 1 -7)", &e);
    assert_eq!(eval_line("*p*", &e), fib_ref);
    // A failed op after successful ones leaves its array as it was.
    eval_line("(aset *q* 5 0)", &e);
    let before = eval_line("*q*", &e);
    assert!(eval_line("(par-map! 'dz *q*)", &e).contains("Division by zero"));
    assert_eq!(eval_line("*q*", &e), before);
    assert_eq!(eval_line("*p*", &e), fib_ref);
}

/// Float loop accumulators live in float registers; results match the
/// interpreter bit for bit.
#[test]
fn float_loop_accumulators_agree_with_the_interpreter() {
    let e = run("");
    let body = "(let ((acc -0.0) (s 1.0) (i 0)) \
                (while (< i n) (setq acc (+ acc (/ s (float (+ i 1))))) (setq s (- 0.0 s)) (setq i (+ i 1))) \
                (if (> acc 0.5) acc (* acc 2.0)))";
    eval_line(&format!("(defun* tacc ((n int64)) float64 {body})"), &e);
    eval_line(&format!("(defun uacc (n) {body})"), &e);
    if cfg!(feature = "jit") {
        assert_eq!(eval_line("(compiled-p 'tacc)", &e), "NATIVE");
    }
    for n in [0, 1, 2, 7, 1000] {
        assert_eq!(
            eval_line(&format!("(tacc {n})"), &e),
            eval_line(&format!("(uacc {n})"), &e),
            "n={n}"
        );
    }
}

extern "C" fn host_twice(x: f64) -> f64 {
    2.0 * x
}

/// A typed host intrinsic (#430) seals only when the host marked it
/// thread-safe: a sealed kernel's code runs on worker threads.
#[test]
fn host_calls_seal_only_when_send_marked() {
    let e = env_with_stdlib();
    e.register_typed_host_fn("host-twice", host_twice as extern "C" fn(f64) -> f64);
    // SAFETY: `host_twice_send` is pure.
    unsafe {
        e.register_typed_host_fn_send("host-twice-send", host_twice as extern "C" fn(f64) -> f64)
    };
    eval_line(
        "(defun* via-host ((i int64)) float64 (host-twice (float i)))",
        &e,
    );
    eval_line(
        "(defun* via-host-send ((i int64)) float64 (host-twice-send (float i)))",
        &e,
    );
    assert_eq!(eval_line("(sealed-p 'via-host)", &e), "()");
    if cfg!(feature = "jit") {
        assert!(
            eval_line("(why-not-sealed 'via-host)", &e).contains("not registered as thread-safe"),
            "{}",
            eval_line("(why-not-sealed 'via-host)", &e)
        );
        assert_eq!(eval_line("(sealed-p 'via-host-send)", &e), "T");
    }
    // Both still fill correctly (the unsealed one sequentially).
    let n = 5_000;
    let want = reference_fill(&e, "via-host-send", "float64", n);
    for k in ["via-host", "via-host-send"] {
        let got = eval_line(
            &format!("(let ((r (typed-array {n} 'float64))) (par-fill! '{k} r 64))"),
            &e,
        );
        assert_eq!(got, want, "{k}");
    }
}

/// `par-map!`/`par-fill!` over a packed `float32` array (#425) take the
/// sequential path and store exactly what `aset` stores.
#[test]
fn float32_arrays_match_the_sequential_loop() {
    let e = env_with_stdlib();
    eval_line("(defun* halfi ((i int64)) float64 (* 0.5 (float i)))", &e);
    eval_line("(defun dbl (x) (* 2 x))", &e);
    let n = 9;
    let want = eval_line(
        &format!("(let ((r (typed-array {n} 'float32))) (dotimes (i {n}) (aset r i (halfi i))) r)"),
        &e,
    );
    let got = eval_line(
        &format!("(par-fill! 'halfi (typed-array {n} 'float32))"),
        &e,
    );
    assert_eq!(got, want);
    let want = eval_line(
        &format!(
            "(let ((r (typed-array {n} 'float32))) (dotimes (i {n}) (aset r i (dbl (halfi i)))) r)"
        ),
        &e,
    );
    let got = eval_line(
        &format!("(par-map! 'dbl (par-fill! 'halfi (typed-array {n} 'float32)))"),
        &e,
    );
    assert_eq!(got, want);
}
