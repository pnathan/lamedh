use std::process::Command;

#[test]
fn missing_load_path_reports_load_failure() {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(["-i", "nonexistent-lamedh-test-path", "-s", "1"])
        .output()
        .expect("run lamedh");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("error: cannot load nonexistent-lamedh-test-path:"),
        "{stderr}"
    );
    assert!(!stderr.contains("metadata"), "{stderr}");
}
