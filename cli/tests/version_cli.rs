//! `lamedh --version` should print the binary name (`lamedh`), not the
//! crate name (`lamedh-cli`).

use std::process::Command;

#[test]
fn version_prints_binary_name() {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        format!("lamedh {}", env!("CARGO_PKG_VERSION"))
    );
}
