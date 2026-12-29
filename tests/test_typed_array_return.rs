//! A typed function that returns one of its array arguments must hand the
//! caller that very object, as the interpreter does (#686). Before, the
//! membrane decoded the returned buffer into a fresh boxed `ARRAY`, so `eq`
//! and later stores diverged from the interpreter, at ~16 ns per element.

mod test_helpers;

use lamedh::eval_line;
use test_helpers::env_with_stdlib;

fn env() -> lamedh::Shared<lamedh::environment::Environment> {
    let e = env_with_stdlib();
    for src in [
        // strict, auto-typed (one-door defun with pinned types) and
        // interpreted editions of the same in-place kernel
        "(defun-typed (addv (array float64)) ((o (array float64)) (a (array float64)) (b (array float64))) \
         (let ((i 0)) (while (< i (array-length* o)) (aset o i (+ (aref a i) (aref b i))) (setq i (+ i 1)))) o)",
        "(defun* addv* ((o (array float64)) (a (array float64)) (b (array float64))) (array float64) \
         (let ((i 0)) (while (< i (array-length* o)) (aset o i (+ (aref a i) (aref b i))) (setq i (+ i 1)))) o)",
        "(defun addv-i (o a b) (declare (no-compile)) \
         (let ((i 0)) (while (< i (array-length* o)) (aset o i (+ (aref a i) (aref b i))) (setq i (+ i 1)))) o)",
        "(defun-typed (second-arg (array int64)) ((a (array int64)) (b (array int64))) b)",
        "(defun-typed (fresh (array int64)) ((n int64)) (let ((r (make-array n))) (aset r 0 7) r))",
    ] {
        eval_line(src, &e);
    }
    assert_eq!(eval_line("(car (see-type 'addv*))", &e), "TYPED");
    e
}

#[test]
fn typed_array_argument_comes_back_as_itself() {
    let e = env();
    for f in ["addv", "addv*", "addv-i"] {
        let out = eval_line(
            &format!(
                "(let* ((o (typed-array 4 'float64)) (a (typed-array 4 'float64)) (b (typed-array 4 'float64)))
                   (aset a 1 2.5) (aset b 1 1.0)
                   (let ((r ({f} o a b)))
                     (aset r 3 9.0)
                     (list (type-of r) (eq r o) (aref o 1) (aref o 3))))"
            ),
            &e,
        );
        assert_eq!(out, "(TYPED-ARRAY T 3.5 9.0)", "{f}");
    }
}

#[test]
fn boxed_array_argument_comes_back_as_itself() {
    let e = env();
    for f in ["addv", "addv*", "addv-i"] {
        let out = eval_line(
            &format!(
                "(let* ((o (list->array '(0.0 0.0 0.0))) (a (list->array '(1.5 1.5 1.5))) (b (list->array '(2.0 2.0 2.0))))
                   (let ((r ({f} o a b)))
                     (aset r 2 9.0)
                     (list (type-of r) (eq r o) (aref o 0) (aref o 2))))"
            ),
            &e,
        );
        assert_eq!(out, "(ARRAY T 3.5 9.0)", "{f}");
    }
}

#[test]
fn which_argument_is_returned_is_preserved() {
    let e = env();
    assert_eq!(
        eval_line(
            "(let ((a (typed-array 2 'int64)) (b (typed-array 2 'int64))) \
             (list (eq (second-arg a b) b) (eq (second-arg a b) a) (eq (second-arg a a) a)))",
            &e
        ),
        "(T () T)"
    );
}

#[test]
fn fresh_array_result_is_unchanged() {
    // A buffer the function allocated is not an argument: still a boxed copy.
    let e = env();
    assert_eq!(
        eval_line("(let ((r (fresh 3))) (list (type-of r) (aref r 0)))", &e),
        "(ARRAY 7)"
    );
}
