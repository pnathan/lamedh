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
