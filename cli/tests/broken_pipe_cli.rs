//! Issue #767: a reader that closes the pipe early (`lamedh ... | head -1`)
//! ends the run quietly, with the status a SIGPIPE'd filter has, not a panic.
#![cfg(unix)]

use std::io::Read;
use std::process::{Command, Stdio};

/// Run `lamedh` with stdout closed after one byte.
fn run_and_hang_up(args: &[&str]) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lamedh");
    let mut out = child.stdout.take().expect("piped stdout");
    out.read_exact(&mut [0]).expect("first byte of output");
    drop(out);
    let done = child.wait_with_output().expect("wait for lamedh");
    (
        done.status.code(),
        String::from_utf8_lossy(&done.stderr).into_owned(),
    )
}

#[test]
fn every_printing_path_ends_quietly() {
    // Each writes far more than a pipe buffers.
    for form in [
        "(dotimes (i 100000) (print i))",
        "(dotimes (i 100000) (prin1 i))",
        "(dotimes (i 100000) (princ i))",
        "(dotimes (i 100000) (terpri))",
        "(dotimes (i 100000) (spaces 10))",
        // A port over stdout.
        "(dotimes (i 100000) (port-write-byte* (port-stdout*) 10))",
        // The CLI's own printing of a -s result.
        "(iota 50000)",
    ] {
        let (code, stderr) = run_and_hang_up(&["-s", form]);
        assert_eq!((code, stderr.as_str()), (Some(141), ""), "{form}");
    }
}

#[test]
fn lisp_can_trap_the_error() {
    let form = "(handler-case (dotimes (i 100000) (print i)) (error (e) (exit 7)))";
    let (code, stderr) = run_and_hang_up(&["-s", form]);
    assert_eq!((code, stderr.as_str()), (Some(7), ""));
}

#[test]
fn script_mode_ends_quietly() {
    let path = std::env::temp_dir().join(format!("lamedh-epipe-{}.lisp", std::process::id()));
    std::fs::write(&path, "(dotimes (i 100000) (print i))").expect("write script");
    let (code, stderr) = run_and_hang_up(&[path.to_str().expect("utf-8 path")]);
    let _ = std::fs::remove_file(&path);
    assert_eq!((code, stderr.as_str()), (Some(141), ""));
}

#[test]
fn a_closed_stderr_does_not_panic() {
    // `2>&1 | head`: the warning and the final error both have nowhere to go.
    let mut child = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .args(["-s", "(dotimes (i 100000) (assoc 1 (list 2)))"])
        .args(["-s", "(error \"after\")"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lamedh");
    drop(child.stderr.take());
    assert_eq!(child.wait().expect("wait for lamedh").code(), Some(1));
}

#[test]
fn fmt_formats_every_file_when_nobody_reads_the_list() {
    let dir = std::env::temp_dir().join(format!("lamedh-epipe-fmt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let files = [dir.join("a.lisp"), dir.join("b.lisp")];
    for f in &files {
        std::fs::write(f, "(defun f (x)\nx)\n").expect("write");
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .arg("--fmt")
        .args(&files)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn lamedh");
    drop(child.stdout.take());
    assert!(child.wait().expect("wait for lamedh").success());
    for f in &files {
        assert_eq!(
            std::fs::read_to_string(f).expect("read").trim(),
            "(defun f (x)\n  x)"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
