//! A malformed LET binding must say what the shape should be (#830).

mod test_helpers;
use test_helpers::env_with_stdlib;

#[test]
fn a_missing_inner_paren_says_the_binding_shape() {
    let env = env_with_stdlib();
    let out = lamedh::eval_line("(let (x 1) x)", &env);
    assert!(
        out.contains("LET: each binding must be (NAME VALUE), got X"),
        "{out}"
    );
    assert!(!out.contains("not a proper list"), "{out}");
}

#[test]
fn a_good_let_still_runs() {
    let env = env_with_stdlib();
    assert_eq!(lamedh::eval_line("(let ((x 1)) x)", &env), "1");
    assert_eq!(lamedh::eval_line("(let ((x 1) (y 2)) (+ x y))", &env), "3");
}

#[test]
fn a_dotted_binding_elsewhere_keeps_the_old_message() {
    let env = env_with_stdlib();
    // APPLY has its own message and must keep it.
    let out = lamedh::eval_line("(apply '+ (cons 1 2))", &env);
    assert!(
        out.contains("APPLY: last argument must be a proper list"),
        "{out}"
    );
    // A dotted binding list is still a dotted list, not a LET binding.
    let out = lamedh::eval_line("(let ((x 1) . 2) x)", &env);
    assert!(!out.contains("each binding must be"), "{out}");
}
