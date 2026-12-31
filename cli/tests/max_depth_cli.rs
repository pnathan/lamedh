//! Integration tests for `--max-depth N` (issue #520): the CLI knob the
//! recursion-limit error names, and the ceiling for `set-eval-depth-limit!`.

use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lamedh")
}

/// The default recursion limit of the binary under test (#820 part 3: one
/// limit of 50,000 pending calls in release builds, 4,000 in debug builds —
/// the constant is profile-dependent because debug frames are ~10x larger).
const DEFAULT: usize = lamedh::DEFAULT_EVAL_DEPTH_LIMIT;

/// Non-tail recursion one call past the default limit: `(deep-past N)` makes
/// N+1 pending calls, so N = DEFAULT already exceeds the default by one.
/// (A long DOLIST no longer recurses since #504.)
fn deep() -> String {
    format!(
        "(progn (defun deep-past (n) (declare (no-compile)) \
           (if (= n 0) 0 (+ 1 (deep-past (- n 1))))) (deep-past {DEFAULT}))"
    )
}

#[test]
fn default_limit_error_names_the_flag() {
    let out = Command::new(bin()).args(["-s", &deep()]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "recursion limit exceeded ({DEFAULT} pending calls)"
        )) && stderr.contains("`lamedh --max-depth N`"),
        "got: {stderr}"
    );
}

#[test]
fn max_depth_raises_the_limit_and_the_lisp_ceiling() {
    // Raise the ceiling to twice the default: the deep recursion then fits,
    // and Lisp may lower the limit and restore it up to the new ceiling.
    let raised = DEFAULT * 2;
    let out = Command::new(bin())
        .args([
            "--max-depth",
            &raised.to_string(),
            "-s",
            &deep(),
            "-s",
            &format!("(list (set-eval-depth-limit! 100) (set-eval-depth-limit! {raised}))"),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(stdout.trim(), format!("{DEFAULT}\n({raised} 100)"));
}

#[test]
fn max_depth_zero_is_rejected() {
    let out = Command::new(bin())
        .args(["--max-depth", "0", "-s", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}
