use std::process::Command;

fn run(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(args)
        .output()
        .expect("run lamedh");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn help_shows_real_long_names_for_i_and_s() {
    let (ok, stdout) = run(&["--help"]);
    assert!(ok);
    assert!(stdout.contains("--load <PATH>"), "{stdout}");
    assert!(stdout.contains("--eval <EXPR>"), "{stdout}");
    assert!(!stdout.contains("--i <"), "{stdout}");
    assert!(!stdout.contains("--s <"), "{stdout}");
}

#[test]
fn hidden_aliases_and_new_long_names_both_work() {
    for args in [
        vec!["--s", "(+ 1 2)"],
        vec!["--eval", "(+ 1 2)"],
        vec!["-s", "(+ 1 2)"],
    ] {
        let (ok, stdout) = run(&args);
        assert!(ok, "{args:?}");
        assert_eq!(stdout.trim(), "3", "{args:?}");
    }
}
