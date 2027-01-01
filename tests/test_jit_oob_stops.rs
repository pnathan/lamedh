//! An out-of-range array access in compiled typed code stops the call at the
//! faulting access, as the interpreter does (#709). The typed tiers used to
//! record the index error, substitute 0 (or skip the store) and keep
//! running, so a loop whose test read past the end never returned and
//! stores after the fault still landed.

mod test_helpers;

use lamedh::eval_line;
use test_helpers::env_with_stdlib;

/// Each kernel twice: typed (`defun*`, compiled) and interpreted
/// (`(declare (no-compile))`), suffix `-i`.
const KERNELS: &[(&str, &str, &str)] = &[
    // while test reads past the end
    (
        "scan",
        "((a (array int64))) int64",
        "(let ((i 0)) (while (< (aref a i) 100) (setq i (+ i 1))) i)",
    ),
    // self tail recursion reads past the end
    (
        "tscan",
        "((a (array int64)) (i int64)) int64",
        "(if (< (aref a i) 100) (tscan a (+ i 1)) i)",
    ),
    // stores after the fault must not happen
    (
        "cp",
        "((a (array int64)) (b (array int64))) int64",
        "(let ((i 0)) (while (< i 5) (aset b i 7) (aset b 0 (aref a i)) (setq i (+ i 1))) 0)",
    ),
    // out-of-range store inside a for loop
    (
        "fill",
        "((b (array int64)) (n int64)) int64",
        "(progn (for (i 0 n) (aset b i (+ i 1))) n)",
    ),
    // the fault is in a callee; the caller's loop must stop too
    (
        "get-at",
        "((a (array int64)) (i int64)) int64",
        "(let ((x (aref a i)) (y (+ i 1)) (z (- i 1))) (if (> x 1000) (+ x y z (* x y) (* y z) (* x z)) (+ x (* 0 y z))))",
    ),
    (
        "outer",
        "((a (array int64))) int64",
        "(let ((i 0)) (while (< (get-at a i) 100) (setq i (+ i 1))) i)",
    ),
];

fn env() -> lamedh::Shared<lamedh::environment::Environment> {
    let e = env_with_stdlib();
    for (name, sig, body) in KERNELS {
        let (params, ret) = sig.rsplit_once(") ").unwrap();
        let typed = format!("(defun* {name} {params}) {ret} {body})");
        assert!(!eval_line(&typed, &e).contains("rror"), "{typed}");
        // The interpreted twin calls the interpreted `get-at`.
        let plain_params: Vec<&str> = params
            .trim_start_matches('(')
            .split(") (")
            .map(|p| p.trim_start_matches('(').split(' ').next().unwrap())
            .collect();
        let ibody = body
            .replace("(get-at ", "(get-at-i ")
            .replace("(tscan ", "(tscan-i ");
        let interp = format!(
            "(defun {name}-i ({}) (declare (no-compile)) {ibody})",
            plain_params.join(" ")
        );
        eval_line(&interp, &e);
    }
    for (name, _, _) in KERNELS {
        let t = eval_line(&format!("(car (see-type '{name}))"), &e);
        assert_eq!(t, "TYPED", "{name} must compile");
    }
    e
}

/// Run `call` (with `{k}` the kernel name) against the typed and the
/// interpreted kernel on fresh arrays; the outcome and the arrays agree.
fn agree(e: &lamedh::Shared<lamedh::environment::Environment>, k: &str, setup: &str, call: &str) {
    let run = |name: &str| {
        eval_line(setup, e);
        let out = eval_line(
            &format!(
                "(handler-case {} (error (c) (list 'error (error-message c))))",
                call.replace("{k}", name)
            ),
            e,
        );
        let arrays = eval_line("(list $a $b)", e);
        (out, arrays)
    };
    let typed = run(k);
    let interp = run(&format!("{k}-i"));
    assert!(typed.0.contains("out of bounds"), "{k}: {typed:?}");
    // Same fault (the store wording differs between tiers for a typed array,
    // `store:` vs `typed array:`, independently of #709) and the same array
    // contents: nothing ran past the fault.
    let fault = |s: &str| s.rsplit_once(": ").map(|(_, f)| f.to_string());
    assert_eq!(
        fault(&typed.0),
        fault(&interp.0),
        "{k}: {typed:?} vs {interp:?}"
    );
    assert_eq!(typed.1, interp.1, "{k}");
}

const SETUP: &str = "(progn (setq $a (typed-array 3 'int64)) (setq $b (typed-array 5 'int64)))";

#[test]
fn while_test_past_the_end_stops() {
    agree(&env(), "scan", SETUP, "({k} $a)");
}

#[test]
fn tail_recursion_past_the_end_stops() {
    agree(&env(), "tscan", SETUP, "({k} $a 0)");
}

#[test]
fn stores_after_the_fault_do_not_happen() {
    agree(&env(), "cp", SETUP, "({k} $a $b)");
}

#[test]
fn out_of_range_store_stops_a_for_loop() {
    agree(&env(), "fill", SETUP, "({k} $b 9)");
}

#[test]
fn a_failing_callee_stops_its_callers_loop() {
    agree(&env(), "outer", SETUP, "({k} $a)");
}

#[test]
fn in_range_results_are_unchanged() {
    let e = env();
    eval_line(
        "(progn (setq $a (typed-array 4 'int64)) (aset $a 2 500) (setq $b (typed-array 5 'int64)))",
        &e,
    );
    assert_eq!(eval_line("(list (scan $a) (scan-i $a))", &e), "(2 2)");
    assert_eq!(eval_line("(list (outer $a) (outer-i $a))", &e), "(2 2)");
    assert_eq!(
        eval_line("(list (fill $b 4) $b)", &e),
        "(4 #<typed-array:int64 1 2 3 4 5>)"
    );
}
