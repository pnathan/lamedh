//! Native overflow-check elision from `if`-test range facts (#427).
//!
//! An `if` arm whose test compares a local with a literal knows the local's
//! range, so `local ± literal` that provably fits in an int64 skips its
//! overflow check. Each case runs the same body through the tree-walking
//! evaluator and a native `defun-typed`, and asserts the value and the
//! OVERFLOW flag agree, at the int64 boundaries where a wrong elision would
//! lose the flag.

#![cfg(feature = "jit")]

use lamedh::environment::Environment;
use lamedh::eval_line;

const MAX: &str = "9223372036854775807";
const MIN: &str = "-9223372036854775808";

fn run(env: &lamedh::Shared<Environment>, call: &str) -> (String, bool) {
    eval_line("(clear-all-flags)", env);
    let result = eval_line(call, env);
    let flag = eval_line("(flag-set-p 'OVERFLOW)", env);
    (result, flag == "T")
}

/// Check `body` over params `params` (all int64) for every argument list in
/// `calls`: evaluator and native results and OVERFLOW flags must agree.
/// Returns the evaluator's flags, so a case can also assert which way it
/// went.
fn parity(params: &str, body: &str, calls: &[&str]) -> Vec<bool> {
    let env = Environment::with_stdlib();
    let typed_params: String = params
        .split_whitespace()
        .map(|p| format!("({p} int64)"))
        .collect::<Vec<_>>()
        .join(" ");
    let def = format!("(defun-typed (tf int64) ({typed_params}) {body})");
    let out = eval_line(&def, &env);
    assert!(!out.to_lowercase().contains("error"), "{def} -> {out}");
    assert_eq!(eval_line("(compiled-p 'tf)", &env), "NATIVE", "{def}");
    calls
        .iter()
        .map(|args| {
            let ev = run(&env, &format!("((lambda ({params}) {body}) {args})"));
            let ty = run(&env, &format!("(tf {args})"));
            assert_eq!(ev, ty, "{body} at ({args})");
            ev.1
        })
        .collect()
}

#[test]
fn fib_shape_else_arm_needs_no_check() {
    let flags = parity("n", "(if (< n 2) n (- n 1))", &[MIN, "1", "2", MAX]);
    assert_eq!(flags, vec![false; 4]);
}

#[test]
fn unbounded_side_keeps_the_check() {
    // Else arm of (> n 0) is n <= 0, unbounded below: MIN - 1 overflows.
    let flags = parity("n", "(if (> n 0) 0 (- n 1))", &[MIN, "0"]);
    assert_eq!(flags, vec![true, false]);
    // Then arm of (> n 0) is n >= 1, unbounded above: MAX + 1 overflows.
    let flags = parity("n", "(if (> n 0) (+ n 1) 0)", &[MAX, "1"]);
    assert_eq!(flags, vec![true, false]);
}

#[test]
fn bounded_side_is_exact() {
    let flags = parity("n", "(if (< n 0) (+ n 1) 0)", &[MIN, "-1", MAX]);
    assert_eq!(flags, vec![false; 3]);
    let flags = parity("n", "(if (>= n -5) (- n 3) 0)", &["-5", MAX, MIN]);
    assert_eq!(flags, vec![false; 3]);
}

#[test]
fn literal_first_operands_and_mirrored_tests() {
    // (> 2 n) is n < 2; its else arm is n >= 2.
    let flags = parity("n", "(if (> 2 n) 0 (- n 1))", &[MIN, MAX]);
    assert_eq!(flags, vec![false, false]);
    // 5 - n over n <= 0 overflows at MIN: must stay checked.
    let flags = parity("n", "(if (>= 0 n) (- 5 n) 0)", &[MIN, "0"]);
    assert_eq!(flags, vec![true, false]);
    // 5 - n over n >= 0 always fits.
    let flags = parity("n", "(if (<= 0 n) (- 5 n) 0)", &[MAX, "0", MIN]);
    assert_eq!(flags, vec![false; 3]);
}

#[test]
fn equality_facts() {
    let flags = parity("n", "(if (= n 7) (+ n 1) (- n 1))", &["7", MIN]);
    assert_eq!(flags, vec![false, true]);
    let flags = parity("n", "(if (/= n 7) (- n 1) (+ n 1))", &["7", MIN]);
    assert_eq!(flags, vec![false, true]);
}

#[test]
fn reassigned_local_loses_its_fact() {
    let body = "(if (< n 2) 0 (progn (setq n m) (- n 1)))";
    let flags = parity("n m", body, &[&format!("5 {MIN}"), "5 3"]);
    assert_eq!(flags, vec![true, false]);
    let body = "(if (< n 2) 0 (let ((k 0)) (while (< k 1) (setq n m) (setq k (+ k 1))) (- n 1)))";
    let flags = parity("n m", body, &[&format!("5 {MIN}")]);
    assert_eq!(flags, vec![true]);
}
