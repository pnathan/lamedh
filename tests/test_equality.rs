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

/// Issue #816, PR 2: `eq` is identity. One table of (expression, expected)
/// rows, each run on every tier — interpreted top level, inside a `defun`
/// (definition-time compiled), inside a `defun*`, and after
/// `optimize-form`/`optimize` — in both a forked `with_stdlib()` world and a
/// `with_stdlib_fresh()` one.
///
/// What the rows catch:
/// - heap rows (string, cons, record, error, closure, array, hash table):
///   a tier that compares heap values structurally returns T on the
///   "separate but equal" rows; one that compares immediates by pointer
///   returns NIL on the "same value" rows;
/// - `(eq null $hyg-null)` and `(eq equal $hyg-equal)`: the fork_world
///   copier must memoize closures by pointer, or two names for one object
///   stop being `eq` in every `with_stdlib()` environment;
/// - the `equal`/`eql`/hash-key/`catch`-tag rows: `PartialEq for LispVal`
///   paths must be untouched by the new `eq`.
fn eq_identity_rows() -> Vec<(&'static str, &'static str)> {
    vec![
        // Heap values, the same object: T.
        ("(let ((s \"ab\")) (eq s s))", "T"),
        ("(let ((x (list 1 2))) (eq x x))", "T"),
        ("(let ((r (make-eq-pt 1 2))) (eq r r))", "T"),
        ("(let ((e (make-error \"m\" nil))) (eq e e))", "T"),
        ("(let ((f (lambda (x) x))) (eq f f))", "T"),
        ("(let ((a (array 2))) (eq a a))", "T"),
        ("(let ((h (make-hash-table))) (eq h h))", "T"),
        // Heap values, equal but separate objects: NIL.
        ("(eq \"ab\" (concat \"a\" \"b\"))", "()"),
        ("(eq (list 1 2) (list 1 2))", "()"),
        ("(eq (make-eq-pt 1 2) (make-eq-pt 1 2))", "()"),
        ("(eq (make-error \"m\" nil) (make-error \"m\" nil))", "()"),
        ("(eq (lambda (x) x) (lambda (x) x))", "()"),
        ("(eq (array 2) (array 2))", "()"),
        ("(eq (make-hash-table) (make-hash-table))", "()"),
        // One quoted string literal evaluated twice by the same code is one
        // object: T.
        ("(let ((q '\"ab\")) (eq (eval q) (eval q)))", "T"),
        // Immediates, same value: T.
        ("(eq 100000 100000)", "T"),
        ("(eq 1.5 1.5)", "T"),
        ("(eq (/ 0.0 0.0) (/ 0.0 0.0))", "T"),
        ("(eq 0.0 -0.0)", "T"),
        ("(eq #\\a #\\a)", "T"),
        ("(eq 'foo 'foo)", "T"),
        ("(eq nil nil)", "T"),
        // Two names for one object, including across the fork_world copy:
        // T in both environments.
        ("(eq null $hyg-null)", "T"),
        ("(eq equal $hyg-equal)", "T"),
        // `equal` and hash-table keys still use `PartialEq` (structural):
        ("(equal \"ab\" (concat \"a\" \"b\"))", "T"),
        ("(equal (list 1) (list 1))", "T"),
        (
            "(let ((h (make-hash-table))) (sethash h \"key\" 42) (gethash h (concat \"k\" \"ey\")))",
            "42",
        ),
        // `catch` tags still match by `PartialEq`:
        (
            "(catch (concat \"ta\" \"g\") (throw (concat \"ta\" \"g\") 7))",
            "7",
        ),
        // `eql` is `(eq a b)`: same relation.
        ("(eql 5 5)", "T"),
        ("(eql \"ab\" (concat \"a\" \"b\"))", "()"),
    ]
}

/// Run every row of the table on every tier in `env`, asserting `expected`.
fn run_rows_on_all_tiers(env: &Shared<Environment>, env_name: &str) {
    eval_line("(defrecord eq-pt (x int64) (y int64))", env);
    for (i, (expr, expected)) in eq_identity_rows().iter().enumerate() {
        // Tier 1: interpreted top level.
        assert_eq!(
            eval_line(expr, env),
            *expected,
            "{env_name} top-level row {i}: {expr}"
        );
        // Tier 2: inside a `defun` (definition-time compiled body).
        let defun = format!("(defun eq-row-{i} () {expr})");
        eval_line(&defun, env);
        assert_eq!(
            eval_line(&format!("(eq-row-{i})"), env),
            *expected,
            "{env_name} defun row {i}: {expr}"
        );
        // Tier 3: inside a `defun*`.
        let defun_star = format!("(defun* eq-row-s-{i} () {expr})");
        eval_line(&defun_star, env);
        assert_eq!(
            eval_line(&format!("(eq-row-s-{i})"), env),
            *expected,
            "{env_name} defun* row {i}: {expr}"
        );
        // Tier 4: after `optimize-form` and after the `optimize` builtin.
        assert_eq!(
            eval_line(&format!("(eval (optimize-form '{expr}))"), env),
            *expected,
            "{env_name} optimize-form row {i}: {expr}"
        );
        assert_eq!(
            eval_line(&format!("(eval (optimize '{expr}))"), env),
            *expected,
            "{env_name} optimize row {i}: {expr}"
        );
    }
}

#[test]
fn eq_is_identity_on_every_tier_in_a_forked_world() {
    let env = env_with_stdlib();
    run_rows_on_all_tiers(&env, "with_stdlib");
}

#[test]
fn eq_is_identity_on_every_tier_in_a_fresh_world() {
    let env = Environment::with_stdlib_fresh();
    run_rows_on_all_tiers(&env, "with_stdlib_fresh");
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
