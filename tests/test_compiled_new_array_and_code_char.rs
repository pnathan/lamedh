//! A plain `defun` must behave the same compiled or not. Two values the
//! compiled word layout cannot hold: the `()` in the slots of a new array, and
//! the one-character string `code-char` returns.

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};
use test_helpers::env_with_stdlib;

/// `call` with `defs` compiled where possible, and with nothing compiled.
fn agree(params: &str, body: &str, call: &str) -> String {
    let run = |declare: &str| {
        let env = env_with_stdlib();
        eval_line(&format!("(defun f {params} {declare} {body})"), &env);
        eval_line(call, &env)
    };
    let interpreted = run("(declare (no-compile))");
    assert_eq!(run(""), interpreted, "{body}");
    interpreted
}

fn compiles(env: &Shared<Environment>, params: &str, body: &str) -> bool {
    eval_line(&format!("(defun f {params} {body})"), env);
    let native = eval_line("(car (see-type 'f))", env) == "TYPED";
    // The portable gate decides the same.
    let gate = format!("(car (hm-compile-lambda 'f '{params} '({body})))");
    assert_eq!(eval_line(&gate, env) == "COMPILEABLE", native, "{body}");
    native
}

#[test]
fn an_unset_slot_is_nil() {
    let unset = "(let ((a (make-array 3))) (aset a 1 5) (aref a 0))";
    assert_eq!(agree("()", unset, "(f)"), "()");
    assert_eq!(
        agree("()", "(let ((a (array 2))) (store a 0 1) a)", "(f)"),
        "#(1 ())"
    );
    assert!(
        agree(
            "(n)",
            "(let ((a (make-array n))) (+ 1 (aref a 0)))",
            "(f 2)"
        )
        .contains("expected a number")
    );
}

#[test]
fn code_char_is_a_string() {
    assert_eq!(agree("()", "(code-char 0)", "(f)"), "\"\\0\"");
    assert_eq!(agree("(n)", "(code-char n)", "(f 300)"), "\"Ĭ\"");
    let env = env_with_stdlib();
    let form = "(concat (code-char 65) \"b\")";
    assert_eq!(
        eval_line(&format!("(check-type {form})"), &env),
        "\"string\""
    );
    assert_eq!(
        eval_line(&format!("(hm-check-expr '{form})"), &env),
        "(CHECKED STRING)"
    );
}

/// `defun-typed` is a dialect of its own: a byte `char`, and words of 0.
#[test]
fn defun_typed_keeps_its_own_rules() {
    let env = env_with_stdlib();
    eval_line("(defun-typed (c char) ((n int64)) (code-char n))", &env);
    assert_eq!(eval_line("(char-code (c 65))", &env), "65");
    eval_line(
        "(defun-typed (z int64) () (let ((a (make-array 2))) (store a 1 5) (fetch a 0)))",
        &env,
    );
    assert_eq!(eval_line("(z)", &env), "0");
}

/// An array that is filled before anything else happens to it still compiles.
#[test]
fn a_filled_array_compiles() {
    let env = env_with_stdlib();
    for (params, body) in [
        (
            "(n)",
            "(let ((a (make-array n)) (s 0)) (dotimes (i n) (store a i (* i i))) \
               (dotimes (i n) (setq s (+ s (fetch a i)))) s)",
        ),
        (
            "(n)",
            "(let ((a (array (1+ n)))) (for (i 0 n) (store a i 1)) (fetch a n))",
        ),
        (
            "(n)",
            "(let ((a (array n))) (dotimes (i (array-length* a)) (aset a i 1)) (fetch a 0))",
        ),
        (
            "()",
            "(let ((a (array 2))) (store a 0 1) (store a 1 2) (+ (fetch a 0) (fetch a 1)))",
        ),
    ] {
        assert!(compiles(&env, params, body), "{body}");
    }
}

/// Everything that is not plainly a complete fill stays interpreted.
#[test]
fn an_incomplete_fill_does_not_compile() {
    let env = env_with_stdlib();
    for (params, body) in [
        // The same index twice; one index short; an early read.
        (
            "()",
            "(let ((a (array 2))) (store a 0 1) (store a 0 2) (fetch a 0))",
        ),
        (
            "(n)",
            "(let ((a (array n))) (for (i 1 (- n 1)) (store a i 1)) (fetch a 0))",
        ),
        (
            "(n)",
            "(let ((a (array n))) (dotimes (i n) (store a i (fetch a 0))) (fetch a 0))",
        ),
        // The loop's bound is not the array's size.
        (
            "(n)",
            "(let ((n 3) (a (array n))) (dotimes (i n) (store a i 1)) (fetch a 4))",
        ),
        (
            "(n)",
            "(let* ((a (array n)) (n 3)) (dotimes (i n) (store a i 1)) (fetch a 4))",
        ),
        (
            "(n)",
            "(let ((a (array n))) (setq n 1) (dotimes (i n) (store a i 1)) (fetch a 1))",
        ),
        // Not every pass stores, or not at the loop's index.
        (
            "(n)",
            "(let ((a (array n))) (dotimes (i n) (if (= i 1) (store a i 1) 0)) (fetch a 0))",
        ),
        (
            "(n)",
            "(let ((a (array n))) (dotimes (i n) (setq i 0) (store a i 1)) (fetch a 1))",
        ),
        // Another name for the array.
        (
            "(n)",
            "(let* ((a (array n)) (b a)) (dotimes (i n) (store a i (fetch b 0))) (fetch a 0))",
        ),
        ("(n)", "(array n)"),
    ] {
        assert!(!compiles(&env, params, body), "{body}");
    }
}
