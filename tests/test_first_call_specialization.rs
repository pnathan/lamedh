//! First-call specialization (0.5.1, #427): a plain `defun` whose inferred
//! scheme is polymorphic only in array element types (`(array a)`) is
//! compiled for the typed-array arguments of its first call, then behaves as
//! any auto-typed function (guarded: a later call with other element types
//! runs the closure). The contract under test: every call returns the same
//! value and leaves the same array words as the interpreter, whatever the
//! order of element types, redefinitions and fences.

mod test_helpers;

use lamedh::{LispVal, eval_line, eval_str};
use test_helpers::env_with_stdlib;

type Env = lamedh::Shared<lamedh::environment::Environment>;

/// `saxpy` (specializable) and `saxpy-i` (the same body, pinned to the
/// interpreter) plus helpers that build typed arrays.
const DEFS: &[&str] = &[
    "(defun saxpy (y x k n) \
       (let ((i 0)) (while (< i n) (aset y i (+ (* k (aref x i)) (aref y i))) (setq i (+ i 1))) i))",
    "(defun saxpy-i (y x k n) (declare (no-compile)) \
       (let ((i 0)) (while (< i n) (aset y i (+ (* k (aref x i)) (aref y i))) (setq i (+ i 1))) i))",
    "(defun mk (ty n seed) \
       (let ((a (typed-array n ty)) (i 0)) \
         (while (< i n) \
           (aset a i (if (eq ty 'float32) (float32 (* 0.37 (+ i seed))) \
                         (if (eq ty 'float64) (* 0.37 (+ i seed)) (* 3 (+ i seed))))) \
           (setq i (+ i 1))) \
         a))",
];

fn env() -> Env {
    let e = env_with_stdlib();
    for d in DEFS {
        eval_line(d, &e);
    }
    e
}

fn words(name: &str, e: &Env) -> Vec<u64> {
    match eval_str(name, e).expect("bound") {
        LispVal::TypedArray(ref ta) => ta.data.borrow().clone(),
        other => panic!("{name} is not a typed array: {other:?}"),
    }
}

/// Run `saxpy` and `saxpy-i` on fresh `ty` arrays of length `n` and require
/// equal results and equal words in `$y`.
fn agree(e: &Env, ty: &str, n: usize, k: &str) {
    let mut seen = None;
    for f in ["saxpy", "saxpy-i"] {
        eval_line(&format!("(setq $y (mk '{ty} {n} 1))"), e);
        eval_line(&format!("(setq $x (mk '{ty} {n} 5))"), e);
        let r = eval_line(&format!("({f} $y $x {k} {n})"), e);
        let w = words("$y", e);
        match &seen {
            None => seen = Some((r, w)),
            Some((r0, w0)) => {
                assert_eq!(&r, r0, "{ty} n={n}: result");
                assert_eq!(&w, w0, "{ty} n={n}: array words");
            }
        }
    }
}

fn tier(e: &Env, f: &str) -> String {
    eval_line(&format!("(compiled-p '{f})"), e)
}

#[test]
fn first_call_compiles_for_its_element_type() {
    let e = env();
    // Before the first call: still checked (polymorphic), not compiled, and
    // introspection reports the scheme, not the entry.
    assert_eq!(tier(&e, "saxpy"), "()");
    let st = eval_line("(see-type 'saxpy)", &e);
    assert!(st.starts_with("(CHECKED (FORALL"), "{st}");
    agree(&e, "float64", 37, "1.5");
    #[cfg(feature = "jit")]
    assert_eq!(tier(&e, "saxpy"), "NATIVE");
    let st = eval_line("(see-type 'saxpy)", &e);
    assert!(st.contains("FLOAT64"), "{st}");
    // Same type again, other lengths: native path, same answers.
    for n in [0, 1, 7, 8, 9, 64, 65] {
        agree(&e, "float64", n, "-2.25");
    }
}

#[test]
fn later_calls_with_other_element_types_fall_back() {
    let e = env();
    agree(&e, "float32", 33, "(float32 0.5)");
    // Specialized for float32; float64 and int64 arrays run the closure.
    agree(&e, "float64", 33, "0.5");
    agree(&e, "int64", 33, "3");
    agree(&e, "float32", 17, "(float32 4.0)");
}

#[test]
fn integer_arrays_specialize_too() {
    let e = env();
    agree(&e, "int64", 50, "7");
    #[cfg(feature = "jit")]
    assert_eq!(tier(&e, "saxpy"), "NATIVE");
    // An integer scale beside float arrays is not this edition's type: the
    // closure computes it, with the interpreter's contagion.
    agree(&e, "float64", 9, "2");
}

#[test]
fn an_integer_scale_on_a_first_float_call_matches_the_interpreter() {
    let e = env();
    // k = 2 (an integer) with float64 arrays on the very first call.
    agree(&e, "float64", 21, "2");
    agree(&e, "float64", 21, "2.0");
}

#[test]
fn aliased_arguments_match() {
    let e = env();
    for n in [1, 2, 5, 16, 33] {
        eval_line(&format!("(setq $a (mk 'float64 {n} 2))"), &e);
        let r1 = eval_line(&format!("(saxpy $a $a 3.0 {n})"), &e);
        let w1 = words("$a", &e);
        eval_line(&format!("(setq $a (mk 'float64 {n} 2))"), &e);
        let r2 = eval_line(&format!("(saxpy-i $a $a 3.0 {n})"), &e);
        assert_eq!((r1, w1), (r2, words("$a", &e)), "n={n}");
    }
}

#[test]
fn non_typed_first_call_leaves_a_plain_function() {
    let e = env();
    // A generic (boxed) array cannot pin the element type: the entry gives
    // up once and the name is the plain lambda again.
    eval_line("(setq $g (make-array 3))", &e);
    eval_line("(progn (aset $g 0 1) (aset $g 1 2) (aset $g 2 3))", &e);
    eval_line("(setq $h (make-array 3))", &e);
    eval_line("(progn (aset $h 0 10) (aset $h 1 20) (aset $h 2 30))", &e);
    assert_eq!(eval_line("(saxpy $h $g 2 3)", &e), "3");
    assert_eq!(eval_line("(aref $h 2)", &e), "36");
    assert_eq!(tier(&e, "saxpy"), "()");
    assert_eq!(eval_line("saxpy", &e), "<lambda>");
    // It stays correct for typed arrays afterwards (interpreted).
    agree(&e, "float64", 5, "1.5");
}

#[test]
fn redefinition_before_the_first_call_wins() {
    let e = env();
    // Keep a reference to the pending entry, then redefine the name.
    assert_eq!(eval_line("saxpy", &e), "<native>");
    eval_line("(setq $old saxpy)", &e);
    eval_line("(defun saxpy (y x k n) -1)", &e);
    eval_line("(setq $y (mk 'float64 4 1))", &e);
    eval_line("(setq $x (mk 'float64 4 5))", &e);
    // Calling the stale entry computes with the old body but must not
    // rebind the name over the new definition.
    assert_eq!(eval_line("(funcall $old $y $x 1.0 4)", &e), "4");
    assert_eq!(eval_line("(saxpy $y $x 1.0 4)", &e), "-1");
}

#[test]
fn a_fuel_fence_defers_the_decision() {
    let e = env();
    eval_line("(setq $y (mk 'float64 8 1))", &e);
    eval_line("(setq $x (mk 'float64 8 5))", &e);
    let r = eval_str("(with-fuel 100000 (saxpy $y $x 1.0 8))", &e);
    assert!(r.is_ok(), "{r:?}");
    // Still undecided: the first unfenced call specializes.
    assert_eq!(tier(&e, "saxpy"), "()");
    agree(&e, "float64", 8, "1.0");
    #[cfg(feature = "jit")]
    assert_eq!(tier(&e, "saxpy"), "NATIVE");
}

#[test]
fn scalar_polymorphism_is_not_specialized() {
    let e = env();
    // (-> (a) a) and list functions keep their plain lambda binding.
    eval_line("(defun my-id (x) x)", &e);
    assert_eq!(eval_line("my-id", &e), "<lambda>");
    assert_eq!(eval_line("(my-id 3)", &e), "3");
    assert_eq!(tier(&e, "my-id"), "()");
}
