//! Regression tests for the typed-JIT bug sweep: each case compares the
//! compiled (`defun-typed`) result with what the evaluator produces for the
//! same operation, or with the documented contract.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

/// Unary `-` on a `float64` is IEEE negation: `(- 0.0)` is `-0.0`, exactly as
/// the evaluator's `(- 0.0)`. The compiled form used to be `0 - x`, which
/// loses the sign of zero (`0.0 - 0.0` is `+0.0`).
#[test]
fn float_unary_minus_keeps_the_sign_of_zero() {
    let e = env();
    eval_line("(defun-typed (neg float64) ((x float64)) (- x))", &e);
    for x in ["0.0", "-0.0", "1.5", "-1.5"] {
        let compiled = eval_line(&format!("(neg {x})"), &e);
        let evaluator = eval_line(&format!("(- {x})"), &e);
        assert_eq!(compiled, evaluator, "(- {x}): compiled vs evaluator");
    }
    assert_eq!(eval_line("(neg 0.0)", &e), "-0.0");
    assert_eq!(eval_line("(neg -0.0)", &e), "0.0");
}

fn is_error(out: &str) -> bool {
    out.starts_with("Error")
}

/// A redefinition the membrane rejects binds nothing (docs/typed-jit-design.md
/// §4a: "an ill-typed definition is rejected before it binds anything"). It
/// used to overwrite the registered signature while keeping the old body, so
/// `(inl 3)` reinterpreted the old integer result as a float
/// (`0.000…0004`) and `see-type` reported the rejected signature.
#[test]
fn rejected_redefinition_keeps_the_previous_signature() {
    let e = env();
    eval_line("(defun-typed (inl int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun-typed (use int64) ((x int64)) (* (inl x) 2))", &e);
    assert_eq!(eval_line("(inl 3)", &e), "4");

    let rejected = eval_line("(defun-typed (inl float64) ((x int64)) (+ x \"a\"))", &e);
    assert!(is_error(&rejected), "ill-typed body must be rejected");
    assert_eq!(eval_line("(inl 3)", &e), "4");
    assert_eq!(eval_line("(use 3)", &e), "8");
    assert_eq!(
        eval_line("(see-type 'inl)", &e),
        "(TYPED (-> (INT64) INT64) COMPILED)"
    );

    let rejected = eval_line("(defun-typed (inl int64) ((x float64)) (+ x \"a\"))", &e);
    assert!(is_error(&rejected), "ill-typed body must be rejected");
    assert_eq!(eval_line("(inl 3)", &e), "4");
    assert_eq!(
        eval_line("(see-type 'inl)", &e),
        "(TYPED (-> (INT64) INT64) COMPILED)"
    );
}

/// The same, when the rejected redefinition also changes the arity: the
/// previous definition must still be callable and still compiled.
#[test]
fn rejected_arity_changing_redefinition_keeps_the_previous_definition() {
    let e = env();
    eval_line("(defun-typed (base int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun-typed (caller int64) ((x int64)) (base x))", &e);
    let rejected = eval_line(
        "(defun-typed (base int64) ((x int64) (y int64)) (+ x \"a\"))",
        &e,
    );
    assert!(is_error(&rejected), "ill-typed body must be rejected");
    assert_eq!(eval_line("(base 3)", &e), "4");
    assert_eq!(eval_line("(caller 3)", &e), "4");
    assert_eq!(
        eval_line("(see-type 'base)", &e),
        "(TYPED (-> (INT64) INT64) COMPILED)"
    );
}
/// Redefining a typed function with the same arity but different parameter or
/// return *types* leaves compiled callers holding the old ABI: a caller built
/// against `inl : int64 -> int64` read the new `float64` result word as an
/// integer (`(use 3)` printed 9218868437227405312). Callers of a function
/// whose signature changed must stop running instead (docs/typed-jit-design.md
/// §3.5); redefining the caller against the new signature revives it.
#[test]
fn return_type_change_invalidates_compiled_callers() {
    let e = env();
    eval_line("(defun-typed (inl int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun-typed (use int64) ((x int64)) (* (inl x) 2))", &e);
    eval_line("(defun-typed (top int64) ((x int64)) (+ (use x) 1))", &e);
    assert_eq!(eval_line("(use 3)", &e), "8");
    assert_eq!(eval_line("(top 3)", &e), "9");

    eval_line("(defun-typed (inl float64) ((x int64)) 1.5)", &e);
    let stale = eval_line("(use 3)", &e);
    assert!(is_error(&stale), "stale caller must error, got: {stale}");
    assert!(
        stale.contains("INL") && stale.contains("signature"),
        "error should name the redefined callee: {stale}"
    );
    let stale_top = eval_line("(top 3)", &e);
    assert!(is_error(&stale_top), "transitive caller: {stale_top}");
    assert_eq!(eval_line("(inl 3)", &e), "1.5");

    eval_line(
        "(defun-typed (use float64) ((x int64)) (* (inl x) 2.0))",
        &e,
    );
    assert_eq!(eval_line("(use 3)", &e), "3.0");
}

#[test]
fn parameter_type_change_invalidates_compiled_callers() {
    let e = env();
    eval_line("(defun-typed (inl int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun-typed (use int64) ((x int64)) (inl x))", &e);
    assert_eq!(eval_line("(use 41)", &e), "42");

    eval_line("(defun-typed (inl int64) ((x float64)) 7)", &e);
    let stale = eval_line("(use 41)", &e);
    assert!(is_error(&stale), "stale caller must error, got: {stale}");
    assert_eq!(eval_line("(inl 1.5)", &e), "7");
}

/// #1070: a caller of a function that was redefined with another number of
/// parameters passed the arguments it had, and 0 for the others.
#[test]
fn arity_change_invalidates_compiled_callers() {
    for callee in [
        "(defun-typed (a1 int64) ((x int64) (y int64)) (+ x y))",
        "(defun* a1 () 7)",
    ] {
        for caller in [
            "(defun-typed (a2 int64) ((x int64)) (a1 x))",
            "(defun* a2 ((x int64)) (a1 x))",
        ] {
            let e = env();
            eval_line("(defun-typed (a1 int64) ((x int64)) (+ x 1))", &e);
            eval_line(caller, &e);
            eval_line("(defun-typed (top int64) ((x int64)) (+ (a2 x) 1))", &e);
            assert_eq!(eval_line("(top 3)", &e), "5");
            eval_line(callee, &e);
            for call in ["(a2 1)", "(top 1)"] {
                let stale = eval_line(call, &e);
                assert!(
                    is_error(&stale) && stale.contains("stale"),
                    "{call}: {stale}"
                );
            }
            eval_line("(defun-typed (a2 int64) ((x int64)) (* x 10))", &e);
            assert_eq!(eval_line("(top 3)", &e), "31");
        }
        // The interpreted definition of a plain `defun` reports the arity.
        let e = env();
        eval_line("(defun-typed (a1 int64) ((x int64)) (+ x 1))", &e);
        eval_line("(defun a2 (x) (+ 0 (a1 x)))", &e);
        assert_eq!(eval_line("(a2 1)", &e), "2");
        eval_line(callee, &e);
        let out = eval_line("(a2 1)", &e);
        assert!(is_error(&out) && out.contains("got 1"), "{out}");
    }
}

/// A declaration with another signature takes the body away; the process used
/// to panic on a call with the declared number of arguments.
#[test]
fn a_declaration_with_another_signature_takes_the_body_away() {
    for declared in [
        "((x int64) (y int64))",
        "((x (array int64)))",
        "((x float64))",
    ] {
        let e = env();
        eval_line("(defun-typed (a1 int64) ((x int64)) (+ x 1))", &e);
        eval_line("(defun-typed (a2 int64) ((x int64)) (a1 x))", &e);
        eval_line(&format!("(declare-typed (a1 int64) {declared})"), &e);
        for call in [
            "(a1 1)",
            "(a1 1 2)",
            "(a1 1.5)",
            "(a1 (typed-array 2 'int64))",
            "(a2 1)",
        ] {
            let out = eval_line(call, &e);
            assert!(is_error(&out), "{declared} {call}: {out}");
        }
        eval_line("(defun-typed (a1 int64) ((x int64)) (+ x 5))", &e);
        assert_eq!(eval_line("(a1 1)", &e), "6");
    }
    // The same signature again changes nothing.
    let e = env();
    eval_line("(defun-typed (a1 int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun-typed (a2 int64) ((x int64)) (a1 x))", &e);
    eval_line("(declare-typed (a1 int64) ((y int64)))", &e);
    assert_eq!(eval_line("(a2 1)", &e), "2");
}

/// A call of a declared function that has no body is an error, whatever number
/// of parameters it had before; it used to panic.
#[test]
fn a_call_of_a_redeclared_function_reports_the_missing_body() {
    for first in [
        "(defun-typed (g int64) ((x int64)) x)",
        "(declare-typed (g int64) ((x int64)))",
    ] {
        let e = env();
        eval_line(first, &e);
        eval_line("(declare-typed (g int64) ((x int64) (y int64)))", &e);
        eval_line("(defun-typed (f int64) ((x int64)) (g x x))", &e);
        let out = eval_line("(f 4)", &e);
        assert!(is_error(&out) && out.contains("`G`"), "{first}: {out}");
        eval_line("(defun-typed (g int64) ((x int64) (y int64)) (* x y))", &e);
        assert_eq!(eval_line("(f 4)", &e), "16");
    }
}

/// A new definition that calls a function which its own change of signature
/// makes stale is not stale itself.
#[test]
fn a_redefined_function_may_call_its_stale_caller() {
    for new in [
        "(defun-typed (f int64) ((x int64) (y int64)) (if (< x 0) (g x) y))",
        "(defun* f ((x int64) (y int64)) (if (< x 0) (g x) y))",
        "(defun f (x y) (if (< x 0) (g x) y))",
    ] {
        for caller in ["(defun g (x) (+ 0 (f x)))", "(defun* g ((x int64)) (f x))"] {
            let e = env();
            eval_line("(defun-typed (f int64) ((x int64)) (+ x 1))", &e);
            eval_line(caller, &e);
            assert_eq!(eval_line("(g 1)", &e), "2");
            eval_line(new, &e);
            assert_eq!(eval_line("(f 1 2)", &e), "2", "{new} {caller}");
            assert!(is_error(&eval_line("(f -1 2)", &e)), "{new} {caller}");
        }
    }
}

/// A rejected redefinition of a plain `defun` leaves it its closure to fall
/// back on.
#[test]
fn a_rejected_redefinition_keeps_the_fallback() {
    let e = env();
    eval_line("(defun-typed (f int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun g (x) (+ 0 (f x)))", &e);
    assert!(is_error(&eval_line(
        "(defun-typed (g int64) ((x int64)) (car x))",
        &e
    )));
    eval_line("(defun-typed (f float64) ((x int64)) 1.5)", &e);
    assert_eq!(eval_line("(g 1)", &e), "1.5");
}

/// A redefinition that keeps the signature leaves callers valid and live.
#[test]
fn same_signature_redefinition_keeps_callers() {
    let e = env();
    eval_line("(defun-typed (inl int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun-typed (use int64) ((x int64)) (* (inl x) 2))", &e);
    eval_line("(defun-typed (inl int64) ((x int64)) (+ x 100))", &e);
    assert_eq!(eval_line("(use 3)", &e), "206");
}

/// An unannotated `defun` that was compiled against the old callee signature
/// keeps working: its auto-typed membrane declines and the dynamic closure
/// runs against the callee's new behavior.
#[test]
fn auto_typed_caller_falls_back_to_its_dynamic_closure() {
    let e = env();
    eval_line("(defun-typed (inl int64) ((x int64)) (+ x 1))", &e);
    eval_line("(defun auto (x) (* (inl x) 2))", &e);
    assert_eq!(eval_line("(auto 3)", &e), "8");
    eval_line("(defun-typed (inl float64) ((x int64)) 1.5)", &e);
    assert_eq!(eval_line("(auto 3)", &e), "3.0");
}
