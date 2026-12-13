//! Arity errors name the callee and pluralize correctly (#842).

use lamedh::environment::Environment;
use lamedh::eval_line;

fn check(src: &'static str, expected: &'static str) {
    lamedh::with_large_stack(move || {
        let env = Environment::with_stdlib();
        let out = eval_line(src, &env);
        assert!(out.contains(expected), "{src}: {out}");
    });
}

#[test]
fn named_callees_are_named() {
    check(
        "(progn (defun f (x) x) (f))",
        "F: expected 1 argument, got 0",
    );
    check(
        "(progn (defun g (x y) x) (g 1))",
        "G: expected 2 arguments, got 1",
    );
    check("(defun)", "DEFUN: expected at least 2 arguments, got 0");
}

#[test]
fn compiled_and_interpreted_calls_read_the_same() {
    // The call inside H's body runs on the compiled path.
    check(
        "(progn (defun f (x) x) (defun h () (f)) (h))",
        "F: expected 1 argument, got 0",
    );
}

#[test]
fn anonymous_callees_keep_their_kind() {
    check("((lambda (x) x))", "lambda: expected 1 argument, got 0");
}
