//! What the checkers may read from the operands of a call.
//!
//! #775: the operands of an operative are not code evaluated once in the
//! caller's scope, so they constrain nothing. #793: the same for macro calls,
//! and `lambda`, loop and handler variables are bound where they are visible.
//! Every case is asked of the native checker and of the portable one.

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};
use test_helpers::env_with_stdlib;

/// The verdict of `(lambda PARAMS BODY)`, the same from both checkers: the
/// rendered scheme, or `TYPE-ERROR`.
fn verdict(env: &Shared<Environment>, params: &str, body: &str) -> String {
    let portable = eval_line(&format!("(hm-check-lambda '{params} '({body}))"), env);
    // `declare (no-compile)` keeps SEE-TYPE's answer a checker verdict.
    eval_line(
        &format!("(defun co-probe {params} (declare (no-compile)) {body})"),
        env,
    );
    let native = eval_line("(see-type 'co-probe)", env);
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

const GRADUAL: &str = "(CHECKED (-> () ANY))";

#[test]
fn operative_operands_constrain_nothing() {
    let env = env_with_stdlib();
    eval_line("(def co-quote (vau (x e) x))", &env);
    eval_line("(def co-fexpr (fexpr (x) x))", &env);
    for op in ["co-quote", "co-fexpr", "$if"] {
        assert_eq!(
            verdict(&env, "(n)", &format!("({op} (+ n 1))")),
            "(CHECKED (FORALL (A) (-> (A) ANY)))",
            "{op}"
        );
    }
    // The issue's caller: it runs on a string, and is no type error.
    eval_line("(defun* co-f (n) (co-quote (+ n 1)))", &env);
    eval_line("(defun* co-g (s) (co-f (string-upcase s)))", &env);
    assert_eq!(
        eval_line("(hm-verdict 'co-g)", &env),
        "(CHECKED (-> (STRING) ANY))"
    );
    assert_eq!(eval_line("(co-g \"s\")", &env), "((+ N 1))");
}

/// A derived scheme kept across checker runs must not outlive the operative.
#[test]
fn cached_schemes_follow_a_name_that_becomes_operative() {
    let env = env_with_stdlib();
    eval_line("(def co-op (lambda (x) (+ x 1)))", &env);
    eval_line("(defun co-mid (n) (co-op n))", &env);
    eval_line("(defun co-top (n) (co-mid n) 1)", &env);
    let before = eval_line("(see-type 'co-mid)", &env);
    assert!(before.contains("INT64"), "{before}");
    eval_line("(def co-op (vau (x e) x))", &env);
    eval_line("(defun co-top (s) (co-mid (string-upcase s)))", &env);
    let after = eval_line("(see-type 'co-top)", &env);
    assert!(after.contains("CHECKED"), "{after}");
    eval_line("(def co-op (lambda (x) (+ x 1)))", &env);
    eval_line("(defun co-top (s) (co-mid (string-upcase s)))", &env);
    let back = eval_line("(see-type 'co-top)", &env);
    assert!(back.contains("TYPE-ERROR"), "{back}");
}

#[test]
fn macro_operands_are_not_code() {
    let env = env_with_stdlib();
    eval_line("(defmacro co-data (x) (list 'quote x))", &env);
    assert_eq!(verdict(&env, "()", "(co-data (+ \"s\" 1))"), GRADUAL);
    // A macro that binds: `n` is a string in the body, so claiming INT64 for
    // it was unsound.
    eval_line(
        "(defmacro co-with-str (v &rest body) (cons 'let (cons (list (list v \"s\")) body)))",
        &env,
    );
    assert_eq!(
        verdict(&env, "()", "(let ((n 1)) (co-with-str n (+ n 1)))"),
        GRADUAL
    );
}

#[test]
fn binders_shadow_an_outer_variable_of_another_type() {
    let env = env_with_stdlib();
    for body in [
        "(lambda (x) (+ x 1))",
        "(lambda (y &optional (x 2)) (+ x 1))",
        "(dolist (x '(1 2)) (+ x 1))",
        "(dolist (y '(1 2) (concat x \"!\")) (+ y 1))",
        "(dotimes (x 3) (+ x 1))",
        "(for (x 0 3) (+ x 1))",
        "(lambda x (car x))",
        "(lambda (y . x) (car x))",
        "(prog (x) (setq x 1) (return (+ x 1)))",
        "(handler-case y (error (x) (car x)))",
        "(x 1)",
    ] {
        assert_eq!(
            verdict(&env, "(y)", &format!("(let ((x \"s\")) {body} 1)")),
            "(CHECKED (FORALL (A) (-> (A) INT64)))",
            "{body}"
        );
    }
}

/// The scoping rules do not hide real errors in the parts that are code.
#[test]
fn errors_in_evaluated_operands_still_surface() {
    let env = env_with_stdlib();
    for body in [
        "(lambda (y) (+ x 1))",
        "(for (x (+ x 1) 3) x)",
        "(dolist (x (+ x 1)) x)",
        "(dolist (y '(1)) (+ x 1))",
        "(handler-case (+ x 1) (error (x) x))",
        "`(a ,(+ x 1))",
        "((lambda (y) y) (+ x 1))",
    ] {
        assert_eq!(
            verdict(&env, "()", &format!("(let ((x \"s\")) {body})")),
            "TYPE-ERROR",
            "{body}"
        );
    }
}

#[test]
fn data_and_computed_operators_are_gradual() {
    let env = env_with_stdlib();
    assert_eq!(verdict(&env, "()", "((lambda (x) x) 1)"), GRADUAL);
    assert_eq!(verdict(&env, "()", "`(+ \"s\" 1)"), GRADUAL);
    assert_eq!(
        verdict(&env, "()", "(list 1 2.0 \"s\")"),
        "(CHECKED (-> () (LIST ANY)))"
    );
}

/// A mixed list says nothing about the variables among its elements, and
/// `any` in one element is not forgotten because another is concrete.
#[test]
fn a_mixed_list_leaves_no_partial_constraints() {
    let env = env_with_stdlib();
    for body in [
        "(list x 1 \"s\")",
        "(list x \"s\" 1)",
        "(list (cons x 1) (cons \"s\" \"t\") 1)",
    ] {
        assert_eq!(
            verdict(&env, "(x)", body),
            "(CHECKED (FORALL (A) (-> (A) (LIST ANY))))",
            "{body}"
        );
    }
    for body in [
        "(list (list 1) (list \"a\" 2))",
        "(list (list \"a\" 2) (list 1))",
    ] {
        assert_eq!(
            verdict(&env, "()", body),
            "(CHECKED (-> () (LIST (LIST ANY))))",
            "{body}"
        );
    }
    assert_eq!(
        verdict(&env, "(x)", "(list x 1)"),
        "(CHECKED (-> (INT64) (LIST INT64)))"
    );
}

/// The portable checker reads a callee's value with `eval`, which must not
/// see the checker's own parameters.
#[test]
fn an_operative_may_have_any_name() {
    let env = env_with_stdlib();
    for op in ["name", "state", "value", "e"] {
        eval_line(&format!("(defmacro {op} (x) (list 'quote x))"), &env);
        assert_eq!(verdict(&env, "()", &format!("({op} (+ \"s\" 1))")), GRADUAL);
    }
}

#[test]
fn min_max_promote_an_integer_literal() {
    let env = env_with_stdlib();
    for body in ["(min 1 2.0)", "(max 2.0 1)", "(min 1 2 0.5)"] {
        assert_eq!(verdict(&env, "()", body), "(CHECKED (-> () FLOAT64))");
    }
    assert_eq!(verdict(&env, "()", "(min 1 \"s\")"), "TYPE-ERROR");
}

#[test]
fn a_compiled_function_is_not_called_variadic() {
    let env = env_with_stdlib();
    eval_line("(defun co-native (n) (+ n 1))", &env);
    let out = eval_line("(hm-verdict 'co-native)", &env);
    assert!(out.contains("compiled by the host"), "{out}");
}
