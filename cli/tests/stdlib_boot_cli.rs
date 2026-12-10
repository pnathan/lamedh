//! `--stdlib full|prelude|none` selects how much of the embedded standard
//! library the CLI loads at startup.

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

#[test]
fn full_is_the_default_and_loads_optional_modules() {
    let (code, out, err) = run(&["-s", "(json:parse \"[1,2]\")"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains('1') && out.contains('2'), "{out}");
    let (code, _, err) = run(&["--stdlib", "full", "-s", "(json:parse \"[1]\")"]);
    assert_eq!(code, Some(0), "{err}");
}

#[test]
fn prelude_has_defun_and_requires_the_rest() {
    let (code, out, err) = run(&[
        "--stdlib",
        "prelude",
        "-s",
        "(defun sq (x) (* x x))",
        "-s",
        "(sq 7)",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("49"), "{out}");
    let (code, _, _) = run(&["--stdlib", "prelude", "-s", "(json:parse \"[1]\")"]);
    assert_ne!(code, Some(0), "json is not loaded in a prelude boot");
    let (code, out, err) = run(&[
        "--stdlib",
        "prelude",
        "-s",
        "(require 'json)",
        "-s",
        "(json:parse \"[5]\")",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains('5'), "{out}");
}

#[test]
fn none_has_only_builtins() {
    let (code, out, err) = run(&["--stdlib", "none", "-s", "(car (cons 3 4))"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains('3'), "{out}");
    let (code, _, _) = run(&["--stdlib", "none", "-s", "(defun f (x) x)"]);
    assert_ne!(code, Some(0), "defun is stdlib, not a builtin");
}

#[test]
fn unknown_mode_is_a_usage_error() {
    let (code, _, err) = run(&["--stdlib", "half", "-s", "1"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("--stdlib"), "{err}");
}
