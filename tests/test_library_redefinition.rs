// A program that defines its own FILTER does not break the library (#1163).

use lamedh::{Shared, environment::Environment, eval_all, printer};

/// The issue's FILTER: the list first, where the library's takes it second.
const OWN_FILTER: &str = "(defun filter (lst pred)
  (cond ((null lst) nil)
        ((funcall pred (car lst)) (cons (car lst) (filter (cdr lst) pred)))
        (t (filter (cdr lst) pred))))";

fn eval(env: &Shared<Environment>, src: &str) -> String {
    let values = eval_all(src, env).unwrap_or_else(|e| panic!("{src}: {e}"));
    printer::print(values.last().expect("a value"))
}

fn env_with_own_filter() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    eval(&env, OWN_FILTER);
    env
}

#[test]
fn library_functions_keep_working() {
    lamedh::with_large_stack(|| {
        let env = env_with_own_filter();
        for (src, want) in [
            ("(filter '(1 2 3 4) #'evenp)", "(2 4)"),
            ("(remove-if #'evenp '(1 2 3))", "(1 3)"),
            ("(remove-if-not #'evenp '(1 2 3))", "(2)"),
            ("(remove 2 '(1 2 3))", "(1 3)"),
            ("(count-if #'evenp '(1 2 4))", "2"),
            (
                r#"(mime:headers-set '(("A" . "1") ("b" . "2")) "a" "3")"#,
                r#"(("b" . "2") ("A" . "3"))"#,
            ),
            (
                r#"(mime:headers-remove '(("A" . "1") ("b" . "2")) "a")"#,
                r#"(("b" . "2"))"#,
            ),
            (
                "(defrecord Pt (x int64) (y int64)) (Pt-y (make-Pt 1 2))",
                "2",
            ),
        ] {
            assert_eq!(eval(&env, src).to_lowercase(), want.to_lowercase(), "{src}");
        }
    });
}

/// The library functions still accept every kind the generic FILTER does.
#[test]
fn library_functions_stay_generic() {
    lamedh::with_large_stack(|| {
        for env in [Environment::with_stdlib(), env_with_own_filter()] {
            assert_eq!(
                eval(&env, "(remove-if #'evenp (list->array '(1 2 3)))"),
                "#(1 3)"
            );
        }
    });
}
