//! The CLI must ship the library's default features even when built alone
//! (`cargo build -p lamedh-cli`, as the release workflow does), where Cargo
//! does not unify features with the rest of the workspace.
//! Gated on those features, so `--no-default-features` builds (the NDF
//! gauntlet) skip it rather than assert what they deliberately turn off.
#![cfg(all(feature = "concurrency", feature = "parallel"))]

use std::process::Command;

#[test]
fn cli_alone_has_concurrency_and_parallel_builtins() {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args([
            "-s",
            "(list (boundp 'spawn-thread) (boundp 'make-channel) (boundp 'par-map!))",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "lamedh failed: {stderr}");
    assert_eq!(stdout.trim(), "(T T T)", "stderr: {stderr}");
}
