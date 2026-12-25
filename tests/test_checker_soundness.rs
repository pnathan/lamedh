//! Programs both checkers used to accept with a specific type although they
//! fail with a type error when run (#792). Every case is asked of the native
//! checker and of the portable one.

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};
use test_helpers::env_with_stdlib;

/// The verdict of `(lambda PARAMS BODY)`, the same from both checkers: the
/// rendered scheme, or `TYPE-ERROR`.
fn verdict(env: &Shared<Environment>, params: &str, body: &str) -> String {
    let portable = eval_line(&format!("(hm-check-lambda '{params} '({body}))"), env);
    eval_line(
        &format!("(defun cs-probe {params} (declare (no-compile)) {body})"),
        env,
    );
    let native = eval_line("(see-type 'cs-probe)", env);
    let kind = |v: &str| {
        if v.starts_with("(TYPE-ERROR") {
            "TYPE-ERROR".to_string()
        } else {
            v.to_string()
        }
    };
    assert_eq!(kind(&native), kind(&portable), "checkers differ on {body}");
    kind(&portable)
}

fn check(env: &Shared<Environment>, cases: &[(&str, &str, &str)]) {
    for (params, body, want) in cases {
        assert_eq!(&verdict(env, params, body), want, "{body}");
    }
}

/// `(defun NAME ...)` kept out of the compiler, so both checkers read its body.
fn define(env: &Shared<Environment>, name: &str, params: &str, body: &str) {
    eval_line(
        &format!("(defun {name} {params} (declare (no-compile)) {body})"),
        env,
    );
}

fn env_with_shape() -> Shared<Environment> {
    let env = env_with_stdlib();
    eval_line(
        "(defvariant shape (Circle (r int64)) (Square (q int64)))",
        &env,
    );
    env
}

#[test]
fn a_variant_is_not_one_of_its_constructors() {
    let env = env_with_shape();
    define(
        &env,
        "cs-mk",
        "(n)",
        "(if (= n 0) (Circle 0) (if (= n 1) (Square 1) (cs-mk (- n 1))))",
    );
    let err = "TYPE-ERROR";
    check(
        &env,
        &[
            (
                "(s)",
                "(progn (variant-case s (Circle (r) r) (Square (q) q)) (Circle-r s))",
                err,
            ),
            ("(c)", "(Some-value (if c (Some 1) (None)))", err),
            ("(n)", "(Circle-r (cs-mk n))", err),
            ("()", "(Circle-r (Square 1))", err),
            // The accepted direction.
            ("()", "(Circle-r (Circle 1))", "(CHECKED (-> () INT64))"),
            ("(n)", "(cs-mk n)", "(CHECKED (-> (INT64) SHAPE))"),
            (
                "()",
                "(variant-case (Circle 1) (Circle (r) r) (Square (q) q))",
                "(CHECKED (-> () INT64))",
            ),
        ],
    );
}

#[test]
fn sibling_constructors_meet_at_their_variant() {
    let env = env_with_shape();
    let shape = "(CHECKED (FORALL (A) (-> (A) SHAPE)))";
    let shapes = "(CHECKED (FORALL (A) (-> (A) (LIST SHAPE))))";
    check(
        &env,
        &[
            ("(c)", "(if c (Square 3) (Circle 1))", shape),
            ("(c)", "(cond (c (Circle 1)) (t (Square 2)))", shape),
            ("(c)", "(case c (1 (Circle 1)) (2 (Square 2)))", shape),
            ("(c)", "(list (Square 3) (Circle 1))", shapes),
            ("(c)", "(cons (Circle 1) (list (Square 2)))", shapes),
            (
                "(c)",
                "(append (list (Circle 1)) (list (Square 2)))",
                shapes,
            ),
            (
                "(c)",
                "(if c (Some 1) (None))",
                "(CHECKED (FORALL (A) (-> (A) (OPTION INT64))))",
            ),
            (
                "(c)",
                "(if c (Some 1) (if c (None) (Some \"s\")))",
                "TYPE-ERROR",
            ),
        ],
    );
}

#[test]
fn a_row_typed_function_keeps_the_brand() {
    let env = env_with_stdlib();
    eval_line("(defrecord P2 (x int64) (y int64))", &env);
    eval_line("(defrecord Q2 (x int64) (y int64))", &env);
    eval_line("(defrecord (Duo a b) (x a) (y b))", &env);
    define(&env, "cs-rid", "(r)", "(progn (record-ref r 'x) r)");
    check(
        &env,
        &[
            ("()", "(Q2-y (cs-rid (make-P2 1 2)))", "TYPE-ERROR"),
            (
                "()",
                "(P2-y (cs-rid (make-P2 1 2)))",
                "(CHECKED (-> () INT64))",
            ),
            (
                "()",
                "(cs-rid (make-Duo 1 \"s\"))",
                "(CHECKED (-> () (DUO INT64 STRING)))",
            ),
            (
                "(r)",
                "(cs-rid r)",
                "(CHECKED (FORALL (A B) (-> ((RECORD ((X A)) B)) (RECORD ((X A)) B))))",
            ),
        ],
    );
}

#[test]
fn an_assigned_variable_has_one_type_or_none() {
    let env = env_with_shape();
    eval_line("(defmacro cs-inc (x) (list 'setq x (list '+ x 1)))", &env);
    let any = "(CHECKED (-> () ANY))";
    check(
        &env,
        &[
            ("()", "(let ((x 1)) (setq x \"s\") (+ x 1))", any),
            (
                "()",
                "(let ((x 1)) (funcall (lambda () (setq x \"s\"))) (+ x 1))",
                any,
            ),
            ("()", "(let ((x 1)) (eval '(setq x \"s\")) (+ x 1))", any),
            (
                "(c)",
                "(let ((x 1)) (eval c) x)",
                "(CHECKED (FORALL (A) (-> (A) ANY)))",
            ),
            ("()", "(let ((x 1)) (cs-inc x) x)", any),
            ("()", "(let* ((x 1) (y (setq x \"s\"))) (+ x 1))", any),
            ("()", "(let ((x 1)) (setq x (eval \"s\")) x)", any),
            (
                "(s)",
                "(variant-case s (Circle (r) (progn (setq r \"s\") (+ r 1))) (Square (q) q))",
                "(CHECKED (-> (SHAPE) ANY))",
            ),
            ("()", "(let ((x (Circle 1))) (setq x (Square 2)) x)", any),
            // A parameter may be passed anything and assigned something else.
            (
                "(x)",
                "(progn (concat x \"a\") (setq x 1) (+ x 1))",
                "(CHECKED (-> (ANY) ANY))",
            ),
            // Assignments of the variable's own type keep it.
            (
                "(n)",
                "(let ((i 0) (acc nil)) \
                   (while (< i n) (setq acc (cons i acc)) (setq i (+ i 1))) acc)",
                "(CHECKED (-> (INT64) (LIST INT64)))",
            ),
            // An untouched variable keeps its type.
            (
                "()",
                "(let ((x 1) (y 2)) (eval '(setq x \"s\")) (+ y 1))",
                "(CHECKED (-> () INT64))",
            ),
        ],
    );
}

#[test]
fn an_unknown_type_is_not_the_callers_choice() {
    let env = env_with_stdlib();
    define(&env, "cs-bot", "()", "(car '(\"s\" 2))");
    let any = "(CHECKED (-> () ANY))";
    check(
        &env,
        &[
            ("()", "(car '(\"s\" 2))", any),
            ("()", "(+ (cs-bot) 1)", any),
            ("()", "(+ 1 (car (list (eval \"s\") 2)))", any),
            ("()", "(cond ((eval \"s\") (eval \"s\")))", any),
            ("()", "(cdr (eval \"s\"))", "(CHECKED (-> () (LIST ANY)))"),
            (
                "()",
                "(cons 1 (eval \"s\"))",
                "(CHECKED (-> () (LIST ANY)))",
            ),
            (
                "(a)",
                "(car (list a (eval 1)))",
                "(CHECKED (FORALL (A) (-> (A) ANY)))",
            ),
            ("()", "(max 1 (eval 2.5))", any),
        ],
    );
}

#[test]
fn arithmetic_makes_a_type_variable_numeric() {
    let env = env_with_stdlib();
    define(&env, "cs-add", "(x y)", "(+ x y)");
    define(&env, "cs-add3", "(x)", "(cs-add x (cs-add x x))");
    check(
        &env,
        &[
            (
                "(x y)",
                "(+ x y)",
                "(CHECKED (FORALL (A) (-> (A A) A) (NUM A)))",
            ),
            (
                "(x y z)",
                "(if (< x y) z z)",
                "(CHECKED (FORALL (A B) (-> (A A B) B) (NUM A)))",
            ),
            ("(x)", "(- x)", "(CHECKED (FORALL (A) (-> (A) A) (NUM A)))"),
            ("()", "(concat (cs-add \"a\" \"b\") \"c\")", "TYPE-ERROR"),
            ("()", "(cs-add3 \"a\")", "TYPE-ERROR"),
            ("()", "(cs-add '() '())", "TYPE-ERROR"),
            ("()", "(- \"s\")", "TYPE-ERROR"),
            ("(x)", "(progn (max x x) (car x))", "TYPE-ERROR"),
            ("()", "(cs-add3 1.5)", "(CHECKED (-> () FLOAT64))"),
            ("()", "(cs-add3 2)", "(CHECKED (-> () INT64))"),
        ],
    );
}

/// `declare-type!` reads back what the checkers print.
#[test]
fn a_numeric_scheme_can_be_declared() {
    let env = env_with_stdlib();
    let scheme = "(FORALL (A B) (-> (A B) A) (NUM A))";
    eval_line(&format!("(declare-type! 'cs-ax '{scheme})"), &env);
    let want = format!("(DECLARED {scheme})");
    assert_eq!(eval_line("(see-type 'cs-ax)", &env), want);
    assert_eq!(eval_line("(hm-see-type 'cs-ax)", &env), want);
    check(
        &env,
        &[
            ("()", "(cs-ax \"s\" 1)", "TYPE-ERROR"),
            ("()", "(cs-ax 1 \"s\")", "(CHECKED (-> () INT64))"),
        ],
    );
    let bad = eval_line(
        "(declare-type! 'cs-ay '(forall (a) (-> (a) a) (num b)))",
        &env,
    );
    assert!(bad.contains("names no type variable"), "{bad}");
}

/// A lone constructor stays itself unless a sibling turns up; a parameter
/// takes the whole variant where the body allows it.
#[test]
fn a_lone_constructor_keeps_its_type() {
    let env = env_with_shape();
    define(&env, "cs-one", "(n)", "(if (= n 0) (cs-one 1) (Circle n))");
    define(
        &env,
        "cs-two",
        "(n)",
        "(if (= n 0) (if (= n 2) (cs-two 1) (Circle n)) (Square n))",
    );
    define(&env, "cs-or", "(c x)", "(if c x (Circle 2))");
    let int = "(CHECKED (-> () INT64))";
    check(
        &env,
        &[
            ("()", "(Circle-r (car (cons (Circle 1) nil)))", int),
            ("()", "(Some-value (car (cons (some 1) nil)))", int),
            (
                "()",
                "(Circle-r (car (append (list (Circle 1)) (list (Circle 2)))))",
                int,
            ),
            ("()", "(Circle-r (cs-one 0))", int),
            ("()", "(cs-two 0)", "(CHECKED (-> () SHAPE))"),
            ("()", "(Circle-r (cs-two 0))", "TYPE-ERROR"),
            (
                "(c x)",
                "(Circle-r (if c x (Circle 2)))",
                "(CHECKED (FORALL (A) (-> (A CIRCLE) INT64)))",
            ),
            ("()", "(cs-or () (Square 1))", "(CHECKED (-> () SHAPE))"),
        ],
    );
}

/// `any` wins whichever side of a join, or whichever argument, it is on.
#[test]
fn an_unknown_type_wins_in_either_order() {
    let env = env_with_stdlib();
    let unknown = r#"(eval "\"s\"")"#;
    define(
        &env,
        "cs-anys",
        "()",
        &format!("(let ((a (make-array 1))) (store a 0 {unknown}) a)"),
    );
    define(
        &env,
        "cs-ints",
        "()",
        "(let ((a (make-array 1))) (store a 0 1) a)",
    );
    define(&env, "cs-pick", "(c a b)", "(if c a b)");
    let bodies = [
        "(+ 1 (fetch (if t (cs-anys) (cs-ints)) 0))".to_string(),
        "(+ 1 (fetch (if t (cs-ints) (cs-anys)) 0))".to_string(),
        "(+ 1 (fetch (car (list (cs-anys) (cs-ints))) 0))".to_string(),
        format!("(+ 1 (cs-pick () 1 {unknown}))"),
        format!("(+ 1 (cs-pick () {unknown} 1))"),
        format!("(+ 1 (car (cs-pick () (list 1) (list {unknown}))))"),
    ];
    for body in &bodies {
        check(&env, &[("()", body, "(CHECKED (-> () ANY))")]);
    }
}

#[test]
fn an_assigned_parameter_takes_any_and_eval_may_be_a_value() {
    let env = env_with_stdlib();
    let any = "(CHECKED (-> () ANY))";
    check(
        &env,
        &[
            (
                "(n)",
                "(progn (incf n) (+ n 1))",
                "(CHECKED (-> (ANY) ANY))",
            ),
            (
                "()",
                "(let ((x 1)) (funcall eval '(setq x \"s\")) (+ x 1))",
                any,
            ),
            (
                "()",
                "(let ((x 1)) (mapcar #'eval '((setq x \"s\"))) (+ x 1))",
                any,
            ),
        ],
    );
}

/// Checking a body again for one variable must not repeat the repeats inside
/// it: a chain of callees, and nested `let`s, each with an assignment. Doubling
/// at each of the 40 levels would not finish.
#[test]
fn repeated_checks_do_not_multiply() {
    let env = env_with_stdlib();
    define(&env, "cs-f0", "(n)", "n");
    for i in 1..=40 {
        let body = format!("(let ((k 0)) (cs-f{} n) (incf k) k)", i - 1);
        define(&env, &format!("cs-f{i}"), "(n)", &body);
    }
    let mut nest = "k0".to_string();
    for i in 0..40 {
        nest = format!("(let ((k{i} 0)) (incf k{i}) {nest})");
    }
    check(
        &env,
        &[
            ("(n)", "(cs-f40 n)", "(CHECKED (FORALL (A) (-> (A) ANY)))"),
            ("()", &nest, "(CHECKED (-> () ANY))"),
        ],
    );
}

/// What a parameter is assigned does not limit what callers may pass.
#[test]
fn an_assignment_to_a_parameter_leaves_callers_free() {
    let env = env_with_stdlib();
    define(&env, "cs-swap", "(a b)", "(progn (setq a b) b)");
    define(&env, "cs-acc", "(acc x)", "(progn (setq acc (+ x 1)) acc)");
    check(
        &env,
        &[
            ("()", "(cs-swap \"s\" 1)", "(CHECKED (-> () INT64))"),
            ("()", "(cs-acc () 1)", "(CHECKED (-> () ANY))"),
            (
                "(n)",
                "(progn (setq n (+ n 1)) n)",
                "(CHECKED (-> (INT64) INT64))",
            ),
        ],
    );
}

/// An unknown value stored in an array, or passed in a recursive call, after a
/// specific one.
#[test]
fn an_unknown_value_after_a_specific_one() {
    let env = env_with_stdlib();
    let any = "(CHECKED (-> () ANY))";
    check(
        &env,
        &[
            (
                "()",
                "(let ((q (make-array 2))) \
                   (store q 0 1) (store q 1 (eval \"s\")) (+ 1 (fetch q 1)))",
                any,
            ),
            // The same array under another name.
            (
                "()",
                "(let* ((q (make-array 2)) (r q)) \
                   (store q 0 1) (store r 1 (eval \"s\")) (+ 1 (fetch q 1)))",
                any,
            ),
        ],
    );
    // Through the function's own name, and through another function.
    for (name, body) in [
        (
            "cs-self",
            "(if (= n 0) a (progn (cs-self 1 0) (cs-self (eval \"s\") (- n 1))))",
        ),
        (
            "cs-self2",
            "(if (= n 0) a (car (cdr (list a (cs-self2 (eval \"s\") (cs-self2 0 0))))))",
        ),
        (
            "cs-one",
            "(if (= n 0) a (progn (cs-other 1 0) (cs-other 2 n)))",
        ),
    ] {
        define(
            &env,
            "cs-other",
            "(a n)",
            "(if (= n 0) (cs-one (eval \"s\") 0) a)",
        );
        define(&env, name, "(a n)", body);
        for checker in ["see-type", "hm-see-type"] {
            assert_eq!(
                eval_line(&format!("({checker} '{name})"), &env),
                "(CHECKED (-> (ANY INT64) ANY))",
                "{checker} {name}"
            );
        }
    }
}
