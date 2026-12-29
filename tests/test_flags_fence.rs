//! A `WITH-CAPABILITIES` fence saves the condition flags on entry and
//! restores them on every exit: normal return, error, and throw (#1001).
//! Code inside the fence sees the outer flags.

use lamedh::environment::Environment;
use lamedh::eval_line;

fn run(src: &str) -> String {
    lamedh::with_large_stack({
        let src = src.to_string();
        move || {
            let env = Environment::with_core_fresh();
            let mut last = String::new();
            for form in src.split(" ;; ") {
                last = eval_line(form, &env);
            }
            last
        }
    })
}

#[test]
fn fence_restores_flags_on_normal_return() {
    assert_eq!(
        run("(with-capabilities () (+ 9223372036854775807 1)) ;; (flag-set-p 'OVERFLOW)"),
        "()"
    );
}

#[test]
fn fence_restores_flags_on_error() {
    assert_eq!(
        run(
            "(handler-case (with-capabilities () (+ 9223372036854775807 1) (error \"x\")) \
             (error (e) (flag-set-p 'OVERFLOW)))"
        ),
        "()"
    );
}

#[test]
fn fence_restores_flags_on_throw() {
    assert_eq!(
        run(
            "(catch 'k (with-capabilities () (+ 9223372036854775807 1) (throw 'k 1))) \
             ;; (flag-set-p 'OVERFLOW)"
        ),
        "()"
    );
}

#[test]
fn fence_restores_a_flag_cleared_inside() {
    assert_eq!(
        run("(set-flag 'mark) ;; (with-capabilities () (clear-flag 'mark)) ;; (flag-set-p 'mark)"),
        "T"
    );
}

#[test]
fn code_inside_a_fence_sees_outer_and_inner_flags() {
    assert_eq!(
        run("(set-flag 'mark) ;; (with-capabilities () (flag-set-p 'mark))"),
        "T"
    );
    assert_eq!(
        run("(with-capabilities () (+ 9223372036854775807 1) (flag-set-p 'OVERFLOW))"),
        "T"
    );
}
