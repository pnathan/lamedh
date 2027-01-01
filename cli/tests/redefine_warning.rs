//! Redefining a standard form warns on stderr (#1116), once `*variable-lock*`
//! lets a program do it (#1163).

use std::process::Command;

const WARNING: &str =
    "Warning: Redefining standard forms will cause surprising and probably buggy behavior: ";

fn stderr_of(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(args)
        .output()
        .expect("run lamedh");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stderr).expect("utf-8 stderr")
}

#[test]
fn redefining_a_standard_form_warns() {
    for (program, name) in [
        ("(setq + *)", "+"),
        ("(defdynamic car 5)", "CAR"),
        ("(set (quote car) cdr)", "CAR"),
        ("(def not (lambda (x) x))", "NOT"),
        ("(defun cons (a b) a)", "CONS"),
        ("(defmacro if (a) a)", "IF"),
        ("((lambda () (setq atom car)))", "ATOM"),
    ] {
        let program = format!("(without-variable-lock {program})");
        let stderr = stderr_of(&["-s", &program]);
        assert!(
            stderr.contains(&format!("{WARNING}{name}\n")),
            "{program}: {stderr}"
        );
    }
}

#[test]
fn ordinary_definitions_and_libraries_do_not_warn() {
    for args in [
        vec![
            "-s",
            "(def mine 1) (setq mine 2) (without-variable-lock (def car car)) (let ((list 1)) list)",
        ],
        vec!["--library", "all", "-s", "1"],
        vec!["-s", "(require 'optimizer-vau)"],
    ] {
        let stderr = stderr_of(&args);
        assert!(!stderr.contains(WARNING), "{args:?}: {stderr}");
    }
}
