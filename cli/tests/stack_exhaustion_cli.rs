//! Running out of the native stack is a catchable Lisp error, never an abort
//! of the process (#820). The library-level shapes are covered by
//! `tests/test_stack_exhaustion.rs`; these run the programs through the built
//! binary, where a native stack overflow would kill the process and show up as
//! a non-zero exit instead of the printed error.

use std::process::Command;

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// With `--max-depth 100000000`, recursion to 5,000,000 levels through a
/// non-tail self call must print the caught `resource-exhausted` error and a
/// still-working world, and the process must exit 0.
#[test]
fn deep_recursion_exits_zero_and_reports_the_error() {
    let program = "(set-eval-depth-limit! 100000000)
(defun s (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s (- n 1)))))
(princ (handler-case (s 5000000) (resource-exhausted (e) 'exhausted)))
(princ \" \")
(princ (+ 1 2))";
    let (code, out, err) = run(&["--max-depth", "100000000", "-s", program]);
    assert_eq!(
        code,
        Some(0),
        "CLI aborted instead of reporting the error; stderr: {err}"
    );
    assert!(
        out.contains("EXHAUSTED 3"),
        "expected the caught error and a working world, got stdout: {out} stderr: {err}"
    );
}

/// The `funcall` shape (tens of thousands of levels to exhaustion on the
/// interpreter stack — the exact count is profile-dependent since #820
/// part 3 — where it used to abort the process).
#[test]
fn funcall_shape_exits_zero_and_reports_the_error() {
    let program = "(set-eval-depth-limit! 100000000)
(defun f (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (funcall (function f) (- n 1)))))
(princ (handler-case (f 5000000) (resource-exhausted (e) 'exhausted)))
(princ \" \")
(princ (+ 1 2))";
    let (code, out, err) = run(&["--max-depth", "100000000", "-s", program]);
    assert_eq!(
        code,
        Some(0),
        "CLI aborted instead of reporting the error; stderr: {err}"
    );
    assert!(
        out.contains("EXHAUSTED 3"),
        "expected the caught error and a working world, got stdout: {out} stderr: {err}"
    );
}
