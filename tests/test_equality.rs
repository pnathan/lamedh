//! Issue #816, PR 1: `equal`'s atom case goes through the `$atom-equal`
//! builtin instead of `eq`, so that making `eq` pointer identity (PR 2)
//! cannot change `equal`. The native twin of `equal`
//! (src/evaluator/intrinsics.rs) already compares atoms with
//! `PartialEq for LispVal` directly; this pins the Lisp body to the same
//! relation via `$atom-equal`.

use lamedh::{self, Shared, environment::Environment, eval_line};

fn env_with_stdlib() -> Shared<Environment> {
    Environment::with_stdlib()
}

/// `$atom-equal` agrees with `equal` on atoms: strings, records, floats
/// (NaN with NaN, 0.0 with -0.0), chars, 1 against 1.0, symbols, and arrays
/// (identity).
#[test]
fn atom_equal_agrees_with_equal_on_atoms() {
    let env = env_with_stdlib();

    // Strings compare by content.
    assert_eq!(eval_line("(equal \"ab\" (concat \"a\" \"b\"))", &env), "T");
    assert_eq!(
        eval_line("($atom-equal \"ab\" (concat \"a\" \"b\"))", &env),
        "T"
    );
    assert_eq!(eval_line("(equal \"ab\" \"ac\")", &env), "()");
    assert_eq!(eval_line("($atom-equal \"ab\" \"ac\")", &env), "()");

    // Records compare by content.
    eval_line("(defrecord eq-point (x int64) (y int64))", &env);
    assert_eq!(
        eval_line("(equal (make-eq-point 1 2) (make-eq-point 1 2))", &env),
        "T"
    );
    assert_eq!(
        eval_line(
            "($atom-equal (make-eq-point 1 2) (make-eq-point 1 2))",
            &env
        ),
        "T"
    );
    assert_eq!(
        eval_line("(equal (make-eq-point 1 2) (make-eq-point 1 3))", &env),
        "()"
    );
    assert_eq!(
        eval_line(
            "($atom-equal (make-eq-point 1 2) (make-eq-point 1 3))",
            &env
        ),
        "()"
    );

    // Floats: NaN equals NaN, and 0.0 equals -0.0.
    assert_eq!(
        eval_line(
            "(let ((n (/ 0.0 0.0))) (list (equal n n) ($atom-equal n n)))",
            &env
        ),
        "(T T)"
    );
    assert_eq!(eval_line("(equal 0.0 -0.0)", &env), "T");
    assert_eq!(eval_line("($atom-equal 0.0 -0.0)", &env), "T");
    assert_eq!(eval_line("(equal 1.5 1.6)", &env), "()");
    assert_eq!(eval_line("($atom-equal 1.5 1.6)", &env), "()");

    // Chars.
    assert_eq!(eval_line("(equal #\\a #\\a)", &env), "T");
    assert_eq!(eval_line("($atom-equal #\\a #\\a)", &env), "T");
    assert_eq!(eval_line("(equal #\\a #\\b)", &env), "()");
    assert_eq!(eval_line("($atom-equal #\\a #\\b)", &env), "()");

    // 1 against 1.0: a number and a float are different values.
    assert_eq!(eval_line("(equal 1 1.0)", &env), "()");
    assert_eq!(eval_line("($atom-equal 1 1.0)", &env), "()");
    assert_eq!(eval_line("(equal 1 1)", &env), "T");
    assert_eq!(eval_line("($atom-equal 1 1)", &env), "T");

    // Symbols.
    assert_eq!(eval_line("(equal 'a 'a)", &env), "T");
    assert_eq!(eval_line("($atom-equal 'a 'a)", &env), "T");
    assert_eq!(eval_line("(equal 'a 'b)", &env), "()");
    assert_eq!(eval_line("($atom-equal 'a 'b)", &env), "()");

    // Arrays compare by identity.
    assert_eq!(eval_line("(let ((a (array 3))) (equal a a))", &env), "T");
    assert_eq!(
        eval_line("(let ((a (array 3))) ($atom-equal a a))", &env),
        "T"
    );
    assert_eq!(eval_line("(equal (array 3) (array 3))", &env), "()");
    assert_eq!(eval_line("($atom-equal (array 3) (array 3))", &env), "()");

    // Two conses are pointer identity, exactly as `eq`'s cons arm.
    assert_eq!(
        eval_line("(let ((x (cons 1 2))) ($atom-equal x x))", &env),
        "T"
    );
    assert_eq!(eval_line("($atom-equal (cons 1 2) (cons 1 2))", &env), "()");
}

#[test]
fn atom_equal_wrong_argument_count_is_an_error() {
    let env = env_with_stdlib();
    for src in ["($atom-equal 1)", "($atom-equal 1 2 3)", "($atom-equal)"] {
        let form = lamedh::reader::read(src, &env).expect("parse");
        match lamedh::evaluator::eval(&form, &env) {
            Err(e) => assert!(
                e.to_string()
                    .contains("$atom-equal requires exactly two arguments"),
                "wrong error for {src}: {e}"
            ),
            Ok(v) => panic!("{src} should error, got {}", lamedh::printer::print(&v)),
        }
    }
}

/// After user code rebinds `eq` globally to a function that always returns
/// nil, `equal` still answers T on content-equal strings and one-element
/// lists of them — called directly and through `funcall`, `apply` and
/// `mapcar`.
#[test]
fn equal_does_not_go_through_eq() {
    let env = env_with_stdlib();
    eval_line("(defun eq (a b) nil)", &env);
    // Sanity: the rebound `eq` really always returns nil.
    assert_eq!(eval_line("(eq \"ab\" \"ab\")", &env), "()");

    assert_eq!(eval_line("(equal \"ab\" (concat \"a\" \"b\"))", &env), "T");
    assert_eq!(
        eval_line("(equal '(\"ab\") (list (concat \"a\" \"b\")))", &env),
        "T"
    );
    assert_eq!(
        eval_line("(funcall equal \"ab\" (concat \"a\" \"b\"))", &env),
        "T"
    );
    assert_eq!(
        eval_line(
            "(funcall equal '(\"ab\") (list (concat \"a\" \"b\")))",
            &env
        ),
        "T"
    );
    assert_eq!(
        eval_line("(apply equal (list \"ab\" (concat \"a\" \"b\")))", &env),
        "T"
    );
    assert_eq!(
        eval_line(
            "(apply equal (list '(\"ab\") (list (concat \"a\" \"b\"))))",
            &env
        ),
        "T"
    );
    assert_eq!(
        eval_line(
            "(mapcar equal (list \"ab\") (list (concat \"a\" \"b\")))",
            &env
        ),
        "(T)"
    );
    assert_eq!(
        eval_line(
            "(mapcar equal (list '(\"ab\")) (list (list (concat \"a\" \"b\"))))",
            &env
        ),
        "(T)"
    );
    // And a real difference is still detected.
    assert_eq!(eval_line("(equal \"ab\" \"ac\")", &env), "()");
}

/// The library compares user-supplied names with `equal`, so that a string
/// name keeps working when `eq` becomes identity (#816). Each name is built
/// afresh: two equal strings that are different objects.
#[test]
fn string_names_of_tests_and_rules_are_compared_by_content() {
    let env = Environment::with_stdlib_fresh();
    eval_line(
        "(def the-test (list 'deftest (concat \"a\" \"b\") t))",
        &env,
    );
    eval_line(
        "(def the-test-again (list 'deftest (concat \"a\" \"b\") t))",
        &env,
    );
    eval_line("(eval the-test)", &env);
    eval_line("(eval the-test-again)", &env);
    assert_eq!(eval_line("(length *tests*)", &env), "1");

    let before = eval_line("(length (list-rules))", &env);
    eval_line(
        "(eval (list 'defrule (concat \"r\" \"1\") '($no-such-op ?x) '?x))",
        &env,
    );
    assert_ne!(eval_line("(length (list-rules))", &env), before);
    eval_line("(undefrule (concat \"r\" \"1\"))", &env);
    assert_eq!(eval_line("(length (list-rules))", &env), before);
}
