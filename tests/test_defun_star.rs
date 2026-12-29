//! `defun*` — unified smart function definition — and `check-type` on
//! arbitrary expressions.
//!
//! `defun*` tries HM type inference (compiling natively when the body is a
//! typed island) and falls back to an ordinary lambda otherwise. The fallback
//! is transparent, so every case below must still *run* correctly regardless of
//! whether it compiled. Inference notes are emitted on stderr, so they do not
//! appear in `eval_line`'s returned (stdout/value) string.

mod test_helpers;
use lamedh::eval_line;
use test_helpers::env_with_stdlib;

#[test]
fn defun_star_infers_fully_untyped() {
    let env = env_with_stdlib();
    eval_line("(defun* sq (x) (* x x))", &env);
    assert_eq!(eval_line("(sq 9)", &env), "81");
}

#[test]
fn defun_star_bare_symbol_params() {
    let env = env_with_stdlib();
    eval_line("(defun* add3 a b c (+ a b c))", &env);
    assert_eq!(eval_line("(add3 1 2 3)", &env), "6");
}

#[test]
fn defun_star_with_typed_params() {
    let env = env_with_stdlib();
    eval_line("(defun* scale (x int64) (y int64) (* x y))", &env);
    assert_eq!(eval_line("(scale 6 7)", &env), "42");
}

#[test]
fn defun_star_mixed_typed_and_inferred() {
    let env = env_with_stdlib();
    // x pinned to int64, y inferred.
    eval_line("(defun* mix (x int64) (y) (+ x y))", &env);
    assert_eq!(eval_line("(mix 10 32)", &env), "42");
}

#[test]
fn defun_star_with_return_type() {
    let env = env_with_stdlib();
    eval_line("(defun* dot (x int64) (y int64) int64 (* x y))", &env);
    assert_eq!(eval_line("(dot 3 4)", &env), "12");
}

#[test]
fn defun_star_recursive_inference() {
    let env = env_with_stdlib();
    eval_line(
        "(defun* fib (n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))",
        &env,
    );
    assert_eq!(eval_line("(fib 10)", &env), "55");
}

#[test]
fn defun_star_falls_back_to_lambda_when_untyped() {
    let env = env_with_stdlib();
    // A body that touches untyped Lisp (string ops, cons) cannot compile, but
    // must still run as a plain lambda.
    eval_line("(defun* mk (a b) (cons a b))", &env);
    assert_eq!(eval_line("(mk 1 2)", &env), "(1 . 2)");
}

#[test]
fn defun_star_float_inference() {
    let env = env_with_stdlib();
    eval_line("(defun* addf (x) (+ x 1.0))", &env);
    assert_eq!(eval_line("(addf 2.5)", &env), "3.5");
}

// --- check-type on arbitrary expressions -----------------------------------

#[test]
fn check_type_of_integer_literal() {
    let env = env_with_stdlib();
    assert_eq!(eval_line("(check-type 10)", &env), "\"int64\"");
}

#[test]
fn check_type_of_float_literal() {
    let env = env_with_stdlib();
    assert_eq!(eval_line("(check-type 10.0)", &env), "\"float64\"");
}

#[test]
fn check_type_of_integer_arithmetic() {
    let env = env_with_stdlib();
    assert_eq!(eval_line("(check-type (+ 10 1))", &env), "\"int64\"");
}

#[test]
fn check_type_reports_a_mismatch() {
    let env = env_with_stdlib();
    // An int LITERAL beside a float coerces (#530); an int expression does not.
    let out = eval_line("(check-type (+ (+ 10 1) 1.0))", &env);
    assert!(out.contains("type error"), "got: {out}");
}

#[test]
fn check_type_still_looks_up_functions() {
    let env = env_with_stdlib();
    eval_line("(defun* inc (n) (+ n 1))", &env);
    let out = eval_line("(check-type inc)", &env);
    assert!(out.contains("int64"), "got: {out}");
}

#[test]
fn check_type_is_not_stale_after_redefinition() {
    // Regression: redefining a compiled typed function as an untyped one must
    // not leave check-type reporting the stale typed signature. The live value
    // cell (what a call runs) is authoritative.
    let env = env_with_stdlib();
    eval_line("(defun* f (x) (+ x 1))", &env);
    assert_eq!(eval_line("(f 5)", &env), "6");
    // Redefine as an untyped function returning a pair.
    eval_line("(defun* f (x) (cons x x))", &env);
    assert_eq!(eval_line("(f 5)", &env), "(5 . 5)");
    let out = eval_line("(check-type f)", &env);
    // Must NOT claim the old "(X int64) -> int64" signature.
    assert!(
        !out.contains("int64"),
        "stale typed signature leaked after redefinition: {out}"
    );
}

#[test]
fn defun_star_variadic_falls_back_to_lambda() {
    // A &rest parameter is outside the monomorphic typed core, so defun* must
    // fall back to an ordinary variadic lambda rather than mis-compiling.
    let env = env_with_stdlib();
    eval_line("(defun* f (a &rest b) (cons a b))", &env);
    assert_eq!(eval_line("(f 1 2 3)", &env), "(1 2 3)");
}

#[test]
fn defun_star_typed_array_param() {
    let env = env_with_stdlib();
    eval_line(
        "(defun* sum2 (a (array int64)) (+ (fetch a 0) (fetch a 1)))",
        &env,
    );
    assert_eq!(eval_line("(sum2 (list->array (list 10 20)))", &env), "30");
}

#[test]
fn defun_star_return_type_mismatch_falls_back_but_still_runs() {
    // Declared float64 return but the body is int64: cannot compile, but the
    // fallback lambda must still produce the right value.
    let env = env_with_stdlib();
    eval_line("(defun* f (x int64) float64 (+ x 1))", &env);
    assert_eq!(eval_line("(f 5)", &env), "6");
}

#[test]
fn defun_star_contradicted_pin_falls_back() {
    // x pinned int64 but used with a float literal: inference fails, lambda runs.
    let env = env_with_stdlib();
    eval_line("(defun* f (x int64) (+ x 1.0))", &env);
    assert_eq!(eval_line("(f 5)", &env), "6.0");
}

#[test]
fn check_type_does_not_evaluate_opaque_forms() {
    // #791: when elaboration yields the gradual `any`, check-type must
    // report "any" without running the form's effects.
    let env = env_with_stdlib();
    eval_line("(defparameter *check-type-ran* nil)", &env);
    let out = eval_line(
        "(check-type (while (progn (setq *check-type-ran* t) nil) 1))",
        &env,
    );
    assert_eq!(out, "\"any\"");
    assert_eq!(eval_line("*check-type-ran*", &env), "()");
}

#[test]
fn check_type_inline_defun_reports_scheme_without_defining() {
    // #791: an inline defun still reports its inferred scheme, but
    // check-type must not evaluate the definition to get it.
    let env = env_with_stdlib();
    let out = eval_line("(check-type (defun check-type-inline-id (x) x))", &env);
    assert!(
        out.contains("forall") && out.contains("(-> (a) a)"),
        "got: {out}"
    );
    assert_eq!(eval_line("(boundp 'check-type-inline-id)", &env), "()");
}

#[test]
fn check_type_inline_defun_extended_params_not_checkable() {
    // &OPTIONAL/&KEY lower to a variadic lambda; reporting a fixed-arity
    // scheme (counting the markers as parameters) would misstate the
    // calls the definition accepts.
    let env = env_with_stdlib();
    for src in [
        "(check-type (defun check-type-opt (x &optional y) x))",
        "(check-type (defun check-type-key (x &key y) x))",
        "(check-type (defun check-type-rest (x &rest y) x))",
    ] {
        let out = eval_line(src, &env);
        assert!(out.contains("not a checkable function"), "{src} got: {out}");
    }
}

#[test]
fn check_type_inline_defun_sole_docstring_is_not_a_body() {
    // The defun macro strips a leading docstring even when it is the
    // only form, leaving no body; check-type must not report a
    // string-returning scheme for it.
    let env = env_with_stdlib();
    let out = eval_line(
        "(check-type (defun check-type-doc-only (x) \"just docs\"))",
        &env,
    );
    assert!(out.contains("malformed defun form"), "got: {out}");
    // A docstring before a real body still reports the body's scheme.
    let out = eval_line(
        "(check-type (defun check-type-doc-id (x) \"identity\" x))",
        &env,
    );
    assert!(out.contains("forall"), "got: {out}");
}

#[test]
fn check_type_inline_defun_validates_param_names() {
    // Names build_lambda rejects (T, unsupported &-names) must not
    // report an inferred scheme.
    let env = env_with_stdlib();
    let out = eval_line("(check-type (defun check-type-t (t) t))", &env);
    assert!(out.contains("cannot rebind the constant T"), "got: {out}");
    let out = eval_line("(check-type (defun check-type-bogus (&bogus) 1))", &env);
    assert!(out.contains("not supported"), "got: {out}");
}

#[test]
fn check_type_inline_defun_validates_function_name() {
    let env = env_with_stdlib();
    let out = eval_line("(check-type (defun t (x) x))", &env);
    assert!(out.contains("cannot rebind the constant T"), "got: {out}");
    let out = eval_line("(check-type (defun :foo (x) x))", &env);
    assert!(out.contains("cannot bind the keyword"), "got: {out}");
}
