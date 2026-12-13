//! `--version` must name the binary the user typed, not the crate behind it.

use std::process::Command;

#[test]
fn version_prints_the_binary_name() {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .arg("--version")
        .output()
        .expect("run lamedh --version");
    assert!(out.status.success(), "exit status {:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("lamedh "),
        "expected `lamedh <version>`, got {stdout:?}"
    );
    assert!(
        stdout.contains(env!("CARGO_PKG_VERSION")),
        "expected the crate version in {stdout:?}"
    );
}
