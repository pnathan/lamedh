//! Library macros and operatives do not pick up the caller's local bindings
//! (#794, #774).

mod test_helpers;

use lamedh::{eval_line, with_large_stack};
use test_helpers::env_with_stdlib;

/// Each form and its value with nothing shadowed.
const CASES: &[(&str, &str)] = &[
    ("(case 'b ((a b) 'hit) (t 'miss))", "HIT"),
    ("(case 'c (c 'hit) (t 'miss))", "HIT"),
    ("(typecase 1 (integer 'int) (t 'other))", "INT"),
    ("(typecase '(1) (list 'lst) (t 'other))", "LST"),
    (
        "(let ((s 0)) (dolist (x '(1 2 3) s) (setq s (+ s x))))",
        "6",
    ),
    ("(let ((s 0)) (dotimes (i 4 s) (setq s (+ s i))))", "6"),
    ("(let ((l nil)) (push 1 l) (push 2 l) l)", "(2 1)"),
    ("(let* ((l '(1 2)) (h (pop l))) (cons h l))", "(1 2)"),
    ("(let ((n 5)) (incf n 2) (decf n) n)", "6"),
    (
        "(let ((a (array 1))) (setf (fetch a 0) 9) (fetch a 0))",
        "9",
    ),
    ("(prog1 1 2)", "1"),
    ("(ignore-errors 1)", "1"),
];

const SHADOWED: &[&str] = &[
    "member", "equal", "car", "cdr", "cons", "not", "null", "list", "append", "atom", "consp",
    "listp", "numberp", "store", "prog1",
];

#[test]
fn control_macros_ignore_shadowed_names() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        for name in SHADOWED {
            for (form, expected) in CASES {
                // The shadowing name is not itself used by the form.
                if form.contains(&format!("({name} ")) {
                    continue;
                }
                let wrapped = format!("((lambda ({name}) {form}) 'shadow)");
                assert_eq!(eval_line(&wrapped, &env), *expected, "{wrapped}");
            }
        }
    });
}

#[test]
fn operatives_do_not_reenter_by_name() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        for (form, expected) in [
            (
                "(progn (def my-and $and) (let (($and nil)) (my-and 1 2 3)))",
                "3",
            ),
            (
                "(progn (def my-or $or) (let (($or nil)) (my-or nil nil 1)))",
                "T",
            ),
            (
                "(progn (def my-seq $sequence) (let (($sequence nil)) (my-seq 1 2 3)))",
                "3",
            ),
            ("($and 1 nil (car 5))", "()"),
            ("($or)", "()"),
        ] {
            assert_eq!(eval_line(form, &env), expected, "{form}");
        }
        // Operand count does not cost evaluation depth.
        let many = format!("($sequence {})", "1 ".repeat(12_000));
        assert_eq!(eval_line(&many, &env), "1");
    });
}
