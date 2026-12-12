//! The guarded (auto-typed `defun`) membrane converts arguments exactly or
//! declines to the dynamic closure, so a compiled call never answers
//! differently from the interpreted one. Before this fix it shared the
//! strict `defun-typed` membrane's coercions: a generalized boolean became
//! `T`, an integer became a float64 before the body's integer arithmetic ran
//! (skipping the wrap and the exact sum), and an integer was accepted as a
//! char. Every case below runs the compiled function beside a
//! `(declare (no-compile))` twin and asserts they agree.

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};
use test_helpers::env_with_stdlib;

/// Define NAME (compiled, asserting it is) and NAME-I (interpreted) from
/// the same PARAMS and BODY.
fn twin(e: &Shared<Environment>, name: &str, params: &str, body: &str) {
    eval_line(&format!("(defun {name} {params} {body})"), e);
    eval_line(
        &format!("(defun {name}-i {params} (declare (no-compile)) {body})"),
        e,
    );
    let verdict = eval_line(&format!("(see-type '{name})"), e);
    assert!(
        verdict.contains("COMPILED"),
        "{name} not compiled: {verdict}"
    );
}

/// Call NAME and NAME-I on ARGS with the OVERFLOW flag cleared before each,
/// returning (result, overflow-flag) pairs for both.
fn both(e: &Shared<Environment>, name: &str, args: &str) -> (String, String) {
    let run = |f: &str| {
        eval_line("(clear-flag 'overflow)", e);
        let r = eval_line(&format!("(ignore-errors ({f} {args}))"), e);
        let fl = eval_line("(flag-set-p 'overflow)", e);
        format!("{r} overflow={fl}")
    };
    (run(name), run(&format!("{name}-i")))
}

fn agree(e: &Shared<Environment>, name: &str, args: &str) -> String {
    let (c, i) = both(e, name, args);
    assert_eq!(c, i, "({name} {args}): compiled vs interpreted");
    c
}

#[test]
fn bool_param_accepts_only_t_and_nil() {
    let e = env_with_stdlib();
    twin(&e, "g5", "(b x)", "(or b (> x 1))");
    assert!(agree(&e, "g5", "\"s\" 0").starts_with("\"s\""));
    agree(&e, "g5", "5 0");
    agree(&e, "g5", "'foo 0");
    assert!(agree(&e, "g5", "nil 2").starts_with('T'));
    assert!(agree(&e, "g5", "t 0").starts_with('T'));
    assert!(agree(&e, "g5", "nil 0").starts_with("()"));
}

#[test]
fn float_param_does_not_coerce_an_integer_before_the_body() {
    let e = env_with_stdlib();
    // Integer doubling wraps (and sets OVERFLOW) before the float add.
    twin(&e, "h2", "(x)", "(+ (+ x x) 0.5)");
    let r = agree(&e, "h2", "4611686018427387904");
    assert!(r.starts_with('-') && r.ends_with("overflow=T"), "{r}");
    agree(&e, "h2", "1.5");
    agree(&e, "h2", "3");
    // An exact integer difference past 2^53, then converted.
    twin(&e, "h3", "(x y)", "(* (- x y) 1.0)");
    assert!(agree(&e, "h3", "9007199254740993 9007199254740992").starts_with("1.0"));
    agree(&e, "h3", "2.5 1.0");
    // A float argument still takes the compiled path and answers the same.
    twin(&e, "fl", "(x)", "(* x 1.5)");
    assert!(agree(&e, "fl", "2.0").starts_with("3.0"));
    assert!(agree(&e, "fl", "2").starts_with("3.0"));
}

#[test]
fn char_param_does_not_accept_an_integer() {
    let e = env_with_stdlib();
    twin(&e, "g4", "(c)", "(char-code c)");
    assert!(agree(&e, "g4", "#\\A").starts_with("65"));
    assert!(
        agree(&e, "g4", "65").starts_with("()"),
        "an integer is no char"
    );
}

#[test]
fn array_elements_convert_exactly_and_write_back_unchanged() {
    let e = env_with_stdlib();
    // A float64 array given integers must not come back as floats in the
    // slots the body never stored.
    twin(&e, "sc", "(a)", "(aset a 0 (* (aref a 0) 1.5)) a");
    for f in ["sc", "sc-i"] {
        eval_line(&format!("(setq v-{f} (make-array 2))"), &e);
        eval_line(&format!("(aset v-{f} 0 2)"), &e);
        eval_line(&format!("(aset v-{f} 1 3)"), &e);
    }
    assert_eq!(eval_line("(sc v-sc)", &e), eval_line("(sc-i v-sc-i)", &e));
    assert_eq!(eval_line("v-sc", &e), "#(3.0 3)");
}

#[test]
fn strict_defun_typed_keeps_its_documented_coercions() {
    // `defun-typed` is author-annotated: the membrane converts type-directed
    // (docs/typed-jit-design.md, "Membrane interop").
    let e = env_with_stdlib();
    eval_line("(defun-typed (sb bool) ((p bool)) p)", &e);
    assert_eq!(eval_line("(sb 5)", &e), "T");
    eval_line("(defun-typed (sf float64) ((x float64)) (* x 1.5))", &e);
    assert_eq!(eval_line("(sf 2)", &e), "3.0");
    eval_line("(defun-typed (sc int64) ((c char)) (char-code c))", &e);
    assert_eq!(eval_line("(sc 65)", &e), "65");
}
