//! Unknown `--capability` names are rejected before evaluation
//! (issue #822): exit 2, naming the bad flag, listing the known
//! capabilities, and suggesting the nearest one.

use std::process::Command;

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn unknown_capability_exits_2_before_evaluation() {
    let (code, stdout, stderr) = run(&["-c", "BOGUS", "-s", "1"]);
    assert_eq!(code, 2, "stdout: {stdout}, stderr: {stderr}");
    assert!(stderr.contains("BOGUS"), "stderr: {stderr}");
    assert!(stderr.contains("READ-FS"), "stderr: {stderr}");
    assert!(!stdout.contains('1'), "stdout: {stdout}");
}

#[test]
fn near_miss_capability_suggests_nearest() {
    let (code, _, stderr) = run(&["--sandbox", "-c", "READFS", "-s", "1"]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.contains("did you mean READ-FS"), "stderr: {stderr}");
}

#[test]
fn unknown_capability_rejected_in_test_and_mcp_modes() {
    let (code, _, stderr) = run(&["--test", "-c", "BOGUS", "no-such-file.lisp"]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.contains("unknown capability"), "stderr: {stderr}");

    let (code, _, stderr) = run(&["--mcp", "-c", "BOGUS"]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.contains("unknown capability"), "stderr: {stderr}");
}

#[test]
fn known_capability_case_insensitive_still_works() {
    let (code, stdout, stderr) = run(&["--sandbox", "-c", "read-fs", "-s", "(+ 1 2)"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "3");
}
