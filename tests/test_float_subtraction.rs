//! N-ary float `-` folds left: `(- a b c)` is `((a - b) - c)` (#804).
//!
//! The float paths used to subtract the sum of the remaining operands,
//! `a - (b + c)`, which differs when float addition rounding bites.
mod test_helpers;
use lamedh::eval_line;
use test_helpers::env_with_stdlib;

#[test]
fn n_ary_float_subtraction_folds_left() {
    let env = env_with_stdlib();
    // Left fold: ((1e16 - 1) - 1) rounds back to 1e16 at each step.
    // Sum-first would give 9999999999999998.0.
    assert_eq!(eval_line("(= (- 1e16 1.0 1.0) 1e16)", &env), "T");
    assert_eq!(eval_line("(- 10.0 1.0 2.0 3.0)", &env), "4.0");
    assert_eq!(eval_line("(- 5.0)", &env), "-5.0");
    // Integer path unchanged.
    assert_eq!(eval_line("(- 10 1 2 3)", &env), "4");
}

#[test]
fn n_ary_float_subtraction_folds_left_in_typed_native() {
    let env = env_with_stdlib();
    // Parameters (not literals) so the typed/native lowering itself is
    // exercised: elaboration left-folds into nested binary BinOp::Sub,
    // lowered to Cranelift fsub ((a - b) - c).
    eval_line(
        "(defun-typed (sub3 float64) ((a float64) (b float64) (c float64)) (- a b c))",
        &env,
    );
    assert_eq!(eval_line("(= (sub3 1e16 1.0 1.0) 1e16)", &env), "T");
    assert_eq!(eval_line("(sub3 10.0 1.0 2.0)", &env), "7.0");
    eval_line(
        "(defun-typed (sub3f float32) ((a float32) (b float32) (c float32)) (- a b c))",
        &env,
    );
    // f32: ((16777216 - 0.5) - 0.5) rounds back at each step;
    // sum-first would give 16777215.
    assert_eq!(
        eval_line("(= (sub3f 16777216.0f0 0.5f0 0.5f0) 16777216.0f0)", &env),
        "T"
    );
}
