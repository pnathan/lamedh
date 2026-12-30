//! A typed body that signals stops at the failing operation, and what it did
//! before that stands, exactly as in the interpreter (KERNEL.md, "Erasure").
//!
//! Every program here is defined compiled and pinned to the interpreter, and
//! both, with and without a fuel budget, must report the same outcome, `OVERFLOW` flag and array contents.

use lamedh::environment::Environment;
use lamedh::{eval_all, printer};

fn eval(src: &str, env: &lamedh::Shared<Environment>) -> String {
    let vals = eval_all(src, env).unwrap_or_else(|e| panic!("{e}\n{src}"));
    printer::print(vals.last().unwrap())
}

const RUN: &str = "
(defun run (f a x)
  (progn
    (store a 0 0) (store a 1 0)
    (clear-flag 'overflow)
    (let ((v (handler-case (f a x) (error (c) 'signalled))))
      (list v (flag-set-p 'overflow) (fetch a 0) (fetch a 1)))))";

/// Run `body` over an array `a` and an integer `x`, in each definition form
/// and on both kinds of array, and check every result against `want`.
fn check(body: &str, x: i64, want: &str) {
    lamedh::with_large_stack({
        let (body, want) = (body.to_string(), want.to_string());
        move || {
            let env = Environment::with_stdlib();
            eval(RUN, &env);
            for (name, def) in [
                (
                    "P",
                    format!("(defun p (a x) (declare (no-compile)) {body})"),
                ),
                ("Q", format!("(defun q (a x) {body})")),
                (
                    "R",
                    format!("(defun-typed (r int64) ((a (array int64)) (x int64)) {body})"),
                ),
                // Fails in a callee that is too large to be inlined away.
                (
                    "S",
                    "(defun-typed (s int64) ((a (array int64)) (x int64)) \
                           (let ((v (r a x))) (progn (store a 1 99) (* v v))))"
                        .to_string(),
                ),
            ] {
                eval(&def, &env);
                assert_eq!(
                    eval(&format!("(null (compiled-p '{name}))"), &env),
                    // A plain DEFUN with a FOR stays interpreted.
                    if name == "P" || (name == "Q" && body.contains("(for ")) {
                        "T"
                    } else {
                        "()"
                    },
                    "{def}"
                );
                for array in ["(array 2)", "(typed-array 2 'int64)"] {
                    for call in [
                        format!("(run {name} {array} {x})"),
                        format!("(with-fuel 100000 (run {name} {array} {x}))"),
                    ] {
                        assert_eq!(eval(&call, &env), want, "{call}\n{def}");
                    }
                }
            }
        }
    });
}

#[test]
fn nothing_after_a_division_by_zero_runs() {
    for op in ["/", "mod", "remainder"] {
        check(
            &format!(
                "(progn (store a 0 1) (store a 0 (+ ({op} x 0) (* x (+ x 0)))) (store a 1 7) 0)"
            ),
            i64::MAX,
            "(SIGNALLED () 1 0)",
        );
    }
}

#[test]
fn an_overflow_before_the_error_keeps_its_flag() {
    check(
        "(progn (store a 0 (* x x)) (store a 1 (/ x 0)) 0)",
        i64::MAX,
        "(SIGNALLED T 1 0)",
    );
}

#[test]
fn stores_before_an_index_error_stand() {
    check(
        "(progn (store a 0 (+ x x)) (store a 5 1) (store a 1 7) 0)",
        i64::MAX,
        "(SIGNALLED T -2 0)",
    );
}

#[test]
fn stores_before_a_zero_step_stand() {
    check(
        "(progn (store a 0 1) (for (i 0 3 (+ (- x x) 0)) (store a 1 i)) (store a 1 7) 0)",
        3,
        "(SIGNALLED () 1 0)",
    );
}
