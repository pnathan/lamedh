//! Unknown `--library` / `(require ...)` names: one error prefix, the
//! available library names, and a did-you-mean suggestion.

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
fn unknown_library_lists_names_with_one_prefix() {
    let (code, _, err) = run(&["--library", "nosuch", "-s", "1"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.starts_with("error: --library nosuch: "), "{err}");
    assert!(!err.contains("Error: require"), "{err}");
    assert!(err.contains("available libraries:"), "{err}");
    assert!(err.contains("json"), "{err}");
    assert!(err.contains("match"), "{err}");
}

#[test]
fn unknown_library_suggests_close_name() {
    let (code, _, err) = run(&["--library", "jsn", "-s", "1"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("did you mean 'json'?"), "{err}");
}

#[test]
fn require_unknown_lists_same_names() {
    let (code, _, err) = run(&["-s", "(require 'nosuch)"]);
    assert_ne!(code, Some(0), "{err}");
    assert!(err.contains("available libraries:"), "{err}");
    assert!(err.contains("json"), "{err}");
}
