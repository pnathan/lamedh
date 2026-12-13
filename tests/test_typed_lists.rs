//! Typed cons lists in `defun-typed` code: `(list T)` over the scalar
//! element types and `(pair A B)` compile natively, with cells built in the
//! call arena and converted at the membrane.
//!
//! Pinned here:
//!   * results match the dynamic evaluator, on every typed tier;
//!   * `eq` identity survives the membrane: a suffix of an argument list
//!     comes back as the caller's own cells, never a copy;
//!   * `car` compiles only on a list proven non-empty (`(car nil)` is `NIL`
//!     in the interpreter, which an element type cannot hold);
//!   * the membrane converts elements exactly (no `1` -> `1.0`) and refuses
//!     improper lists;
//!   * plain `defun`/`defun*` code never compiles list code, so no existing
//!     definition changes tier.

use lamedh::environment::Environment;
use lamedh::eval_all;
use lamedh::jit::{Jit, Value};
use lamedh::reader::read;

/// Evaluate in a fresh stdlib world and print the last value.
fn ev(src: &str) -> String {
    let src = src.to_string();
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();
        let vs = eval_all(&src, &env).unwrap_or_else(|e| panic!("{src}: {e}"));
        lamedh::printer::print(vs.last().expect("a value"))
    })
}

/// Evaluate; return the error message the source must raise.
fn ev_err(src: &str) -> String {
    let src = src.to_string();
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();
        match eval_all(&src, &env) {
            Ok(vs) => panic!("{src}: expected an error, got {:?}", vs.last()),
            Err(e) => e.to_string(),
        }
    })
}

const REV: &str = "(defun-typed (rev (list int64)) ((l (list int64)) (acc (list int64)))
  (if (null l) acc (rev (cdr l) (cons (car l) acc))))";

const MSORT: &str = "
(defun-typed (gen (list int64)) ((n int64) (x int64) (acc (list int64)))
  (if (= n 0) acc
      (gen (- n 1) (mod (+ (* x 1664525) 1013904223) 4294967296) (cons x acc))))
(defun-typed (rev (list int64)) ((l (list int64)) (acc (list int64)))
  (if (null l) acc (rev (cdr l) (cons (car l) acc))))
(defun-typed (split (pair (list int64) (list int64)))
    ((l (list int64)) (a (list int64)) (b (list int64)))
  (if (null l) (cons a b) (split (cdr l) (cons (car l) b) a)))
(defun-typed (merge (list int64)) ((a (list int64)) (b (list int64)) (acc (list int64)))
  (if (null a) (rev acc b)
      (if (null b) (rev acc a)
          (if (< (car b) (car a))
              (merge a (cdr b) (cons (car b) acc))
              (merge (cdr a) b (cons (car a) acc))))))
(defun-typed (msort (list int64)) ((l (list int64)))
  (if (null l) l
      (if (null (cdr l)) l
          (let ((halves (split l '() '())))
            (merge (msort (car halves)) (msort (cdr halves)) '())))))";

#[test]
fn reverse_compiles_native_and_matches() {
    assert_eq!(
        ev(&format!(
            "{REV} (list (compiled-p 'rev) (rev (list 1 2 3) nil))"
        )),
        if cfg!(feature = "jit") {
            "(NATIVE (3 2 1))"
        } else {
            "(CLOSURE (3 2 1))"
        }
    );
}

#[test]
fn msort_matches_the_interpreter() {
    let typed = ev(&format!("{MSORT} (msort (gen 500 7 nil))"));
    // The interpreter's own sort over the same generated list.
    let plain = "
(defun gen (n x acc)
  (if (= n 0) acc (gen (- n 1) (mod (+ (* x 1664525) 1013904223) 4294967296) (cons x acc))))
(defun msort (l) (sort l (function <)))
(msort (gen 500 7 nil))";
    assert_eq!(typed, ev(plain));
    assert_eq!(
        ev(&format!(
            "{MSORT} (list (compiled-p 'split) (compiled-p 'merge) (compiled-p 'msort))"
        )),
        if cfg!(feature = "jit") {
            "(NATIVE NATIVE NATIVE)"
        } else {
            "(CLOSURE CLOSURE CLOSURE)"
        }
    );
}

#[test]
fn argument_suffixes_keep_their_identity() {
    let src = format!(
        "{REV}
(defun-typed (same (list int64)) ((l (list int64))) l)
(defun-typed (drop1 (list int64)) ((l (list int64))) (cdr l))
(defvar *x* (list 1 2 3))
(list (eq (same *x*) *x*)
      (eq (drop1 *x*) (cdr *x*))
      (eq (cdddr (rev (list 9 8 7) *x*)) *x*)
      (eq (cdr (rev (list 9) *x*)) *x*)
      (eq (rev nil *x*) *x*)
      (equal (rev *x* nil) (list 3 2 1))
      (eq (rev *x* nil) (rev *x* nil)))"
    );
    assert_eq!(ev(&src), "(T T T T T T ())");
}

#[test]
fn the_same_list_passed_twice_maps_back_to_itself() {
    let src = "
(defun-typed (second-arg (list int64)) ((a (list int64)) (b (list int64))) (cdr b))
(defvar *x* (list 1 2 3))
(eq (second-arg *x* *x*) (cdr *x*))";
    assert_eq!(ev(src), "T");
}

#[test]
fn cdr_of_nil_is_nil_and_nil_round_trips() {
    let src = "
(defun-typed (drop1 (list int64)) ((l (list int64))) (cdr l))
(defun-typed (empty (list int64)) () nil)
(list (drop1 nil) (drop1 (list 5)) (empty))";
    assert_eq!(ev(src), "(() () ())");
}

#[test]
fn car_needs_a_non_empty_proof() {
    let msg = ev_err("(defun-typed (hd int64) ((l (list int64))) (car l))");
    assert!(msg.contains("not proven non-empty"), "{msg}");
    let msg = ev_err(
        "(defun-typed (hd int64) ((l (list int64)))
           (if (null l) 0 (progn (setq l (cdr l)) (car l))))",
    );
    assert!(msg.contains("also assigns the list"), "{msg}");
    // The proven forms compile.
    let src = "
(defun-typed (a int64) ((l (list int64))) (if (null l) 0 (car l)))
(defun-typed (b int64) ((l (list int64))) (if (consp l) (car l) 0))
(defun-typed (c int64) ((l (list int64))) (if (not (null l)) (car l) 0))
(list (a nil) (a (list 4)) (b (list 5)) (c (list 6)) (c nil))";
    assert_eq!(ev(src), "(0 4 5 6 0)");
}

#[test]
fn the_membrane_converts_elements_exactly() {
    let fsum = "(defun-typed (fsum float64) ((l (list float64)) (acc float64))
      (if (null l) acc (fsum (cdr l) (+ acc (car l)))))";
    assert_eq!(ev(&format!("{fsum} (fsum (list 1.5 2.5) 0.0)")), "4.0");
    let msg = ev_err(&format!("{fsum} (fsum (list 1 2.5) 0.0)"));
    assert!(msg.contains("(list float64)"), "{msg}");
    let msg = ev_err(&format!("{REV} (rev '(1 . 2) nil)"));
    assert!(msg.contains("proper (list int64)"), "{msg}");
}

#[test]
fn pairs_are_results_not_parameters() {
    let src = "
(defun-typed (sp (pair (list int64) int64)) ((l (list int64))) (cons l 7))
(defvar *x* (list 1 2))
(list (sp *x*) (eq (car (sp *x*)) *x*))";
    assert_eq!(ev(src), "(((1 2) . 7) T)");
    let msg = ev_err("(defun-typed (f int64) ((p (pair int64 int64))) 1)");
    assert!(msg.contains("cannot be a parameter"), "{msg}");
}

#[test]
fn plain_defun_list_code_does_not_change_tier() {
    let src = "
(defun rev (l acc) (if (null l) acc (rev (cdr l) (cons (car l) acc))))
(defun-typed (len int64) ((l (list int64)) (n int64)) (if (null l) n (len (cdr l) (+ n 1))))
(defun g (l) (len l 0))
(defun* h (l) (len l 0))
(list (compiled-p 'rev) (compiled-p 'g) (compiled-p 'h) (g (list 1 2 3)) (h (list 1 2)))";
    assert_eq!(ev(src), "(() () () 3 2)");
}

/// Every typed tier (compiled, deoptimized Core interpreter, tracer) agrees,
/// including the 2-field cell bump allocator's chunk refills (> 64 cells).
#[test]
fn every_tier_agrees() {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    for src in [
        "(defun-typed (build (list int64)) ((n int64) (acc (list int64)))
           (if (= n 0) acc (build (- n 1) (cons n acc))))",
        "(defun-typed (sum int64) ((l (list int64)) (s int64))
           (if (null l) s (sum (cdr l) (+ s (car l)))))",
        "(defun-typed (go int64) ((n int64)) (sum (build n nil) 0))",
    ] {
        let form = read(src, &env).unwrap();
        j.define(&form).unwrap_or_else(|e| panic!("{src}: {e}"));
    }
    let n = 1000;
    let want = Value::Int(n * (n + 1) / 2);
    j.compile_all();
    assert_eq!(j.call("GO", &[Value::Int(n)]).unwrap(), want);
    j.deoptimize_all();
    assert_eq!(j.call("GO", &[Value::Int(n)]).unwrap(), want);
    let (traced, _) = j.trace_call("GO", &[Value::Int(50)]).unwrap();
    assert_eq!(traced, Value::Int(50 * 51 / 2));
}

fn jit_of(defs: &[&str]) -> Jit {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    for src in defs {
        let form = read(src, &env).unwrap();
        j.define(&form).unwrap_or_else(|e| panic!("{src}: {e}"));
    }
    j
}

const BUILD_SUM: [&str; 2] = [
    "(defun-typed (build (list int64)) ((n int64) (acc (list int64)))
       (if (= n 0) acc (build (- n 1) (cons n acc))))",
    "(defun-typed (sum int64) ((l (list int64)) (s int64))
       (if (null l) s (sum (cdr l) (+ s (car l)))))",
];

/// A `while` loop whose loop-assigned outer variables are scalar frees each
/// iteration's cells at the back edge: the arena peak is one iteration's
/// worth, not `reps` of them, and the answer is unchanged.
#[cfg(feature = "jit")]
#[test]
fn a_scalar_while_loop_reclaims_every_iteration() {
    let run = "(defun-typed (run int64) ((reps int64))
       (let ((r 0) (tot 0))
         (while (< r reps)
           (setq tot (+ tot (sum (build 10000 nil) 0)))
           (setq r (+ r 1)))
         tot))";
    let j = jit_of(&[BUILD_SUM[0], BUILD_SUM[1], run]);
    j.compile_all();
    assert_eq!(
        j.call("RUN", &[Value::Int(1)]).unwrap(),
        Value::Int(50_005_000)
    );
    let one = lamedh::jit::last_call_arena_peak_words();
    assert_eq!(
        j.call("RUN", &[Value::Int(20)]).unwrap(),
        Value::Int(20 * 50_005_000)
    );
    let twenty = lamedh::jit::last_call_arena_peak_words();
    assert!(
        twenty <= 2 * one,
        "20 iterations peaked at {twenty} words, one at {one}"
    );
}

/// A loop that keeps a list in an outer variable must not reclaim: the
/// cells it accumulates stay live across iterations.
#[test]
fn a_loop_accumulating_a_list_keeps_its_cells() {
    let acc = "(defun-typed (acc int64) ((n int64))
       (let ((l nil) (i 0))
         (while (< i n)
           (setq l (cons i l))
           (setq l (build 3 l))
           (setq i (+ i 1)))
         (sum l 0)))";
    let j = jit_of(&[BUILD_SUM[0], BUILD_SUM[1], acc]);
    let want = Value::Int((0..500).sum::<i64>() + 500 * 6);
    j.compile_all();
    assert_eq!(j.call("ACC", &[Value::Int(500)]).unwrap(), want);
    j.deoptimize_all();
    assert_eq!(j.call("ACC", &[Value::Int(500)]).unwrap(), want);
}
