//! `--naked`, `--prelude` and `--library` select the startup world. Libraries
//! load only when asked for; nothing autoloads.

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
fn default_world_is_the_prelude_and_libraries_load_only_when_asked() {
    // The dispatch protocols are in the Prelude; records are not.
    let (code, out, err) = run(&["-s", "(map (lambda (v) (* v v)) (list 1 2))"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("(1 4)"), "{out}");
    let (code, _, err) = run(&["-s", "(defrecord pt (x int64))"]);
    assert_ne!(code, Some(0));
    assert!(err.contains("(require 'condensation)"), "{err}");
    let (code, out, err) = run(&["--naked", "--library", "prelude", "-s", "(map car '((7)))"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("(7)"), "{out}");
    // A library is loaded by REQUIRE.
    let (code, out, err) = run(&[
        "-s",
        "(require 'condensation)",
        "-s",
        "(defrecord pt (x int64) (y int64))",
        "-s",
        "(pt-x (make-pt 3 4))",
        "-s",
        "(map (lambda (v) v) \"ab\")",
        "-s",
        "(ref (make-pt 3 4) 'y)",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains('3') && out.contains("\"ab\""), "{out}");
    // Other libraries are not loaded.
    let (code, _, err) = run(&["-s", "(json:parse \"[1]\")"]);
    assert_ne!(code, Some(0));
    assert!(
        err.contains("defined by library JSON, which is not loaded"),
        "{err}"
    );
    let (code, out, err) = run(&["--library", "json", "-s", "(json:parse \"[1,2]\")"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains('1') && out.contains('2'), "{out}");
    // --library all is the whole standard library.
    let (code, out, err) = run(&[
        "--library",
        "all",
        "-s",
        "(list (module-loaded-p 'http) (module-loaded-p 'help-data) (module-loaded-p 'typed-island))",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("(T T T)"), "{out}");
}

#[test]
fn prelude_has_defun_and_libraries_load_only_when_asked() {
    let (code, out, err) = run(&["--prelude", "-s", "(defun sq (x) (* x x))", "-s", "(sq 7)"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("49"), "{out}");

    let (code, _, err) = run(&["--prelude", "-s", "(json:parse \"[1]\")"]);
    assert_ne!(code, Some(0), "json must not load by itself");
    assert!(
        err.contains("defined by library JSON, which is not loaded")
            && err.contains("--library json"),
        "{err}"
    );

    for args in [
        &[
            "--prelude",
            "-s",
            "(require 'json)",
            "-s",
            "(json:parse \"[5]\")",
        ][..],
        &[
            "--prelude",
            "--library",
            "json",
            "-s",
            "(json:parse \"[5]\")",
        ][..],
        &["--prelude", "-l", "json", "-s", "(json:parse \"[5]\")"][..],
    ] {
        let (code, out, err) = run(args);
        assert_eq!(code, Some(0), "{args:?}: {err}");
        assert!(out.contains('5'), "{args:?}: {out}");
    }
    // Dependencies come along: http requires json, url, tcp ...
    let (code, out, err) = run(&[
        "--prelude",
        "--library",
        "http",
        "-s",
        "(module-loaded-p 'json)",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.trim_end().ends_with('T'), "{out}");
}

#[test]
fn naked_has_only_builtins() {
    let (code, out, err) = run(&["--naked", "-s", "(car (cons 3 4))"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains('3'), "{out}");
    let (code, _, _) = run(&["--naked", "-s", "(defun f (x) x)"]);
    assert_ne!(code, Some(0), "defun is a library form, not a builtin");
    let (code, _, err) = run(&["--naked", "--library", "json", "-s", "1"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("--naked"), "{err}");
}

#[test]
fn bad_library_or_flags_are_usage_errors() {
    let (code, _, err) = run(&["--prelude", "--library", "no-such-lib", "-s", "1"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("no-such-lib"), "{err}");
    let (code, _, _) = run(&["--naked", "--prelude", "-s", "1"]);
    assert_eq!(code, Some(2), "--naked and --prelude conflict");
}

/// #833: the REPL banner names the version and `(help)`; a first `(help)`
/// loads the help library (the one autoload), while batch mode and every
/// other library still never autoload.
#[test]
fn repl_help_autoloads_help_system_and_banner_names_version() {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_lamedh"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"(help)\n(json:parse \"[1]\")\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.contains(&format!(
            "Lamedh (ל) {} — Lisp 1.5",
            env!("CARGO_PKG_VERSION")
        )),
        "{out}"
    );
    assert!(out.contains("; loaded library HELP-SYSTEM"), "{out}");
    assert!(out.contains("LAMEDH HELP SYSTEM"), "{out}");
    assert!(
        out.contains("defined by library JSON, which is not loaded"),
        "{out}"
    );
    // Batch mode never autoloads, `help` included.
    let (code, _, err) = run(&["-s", "(help)"]);
    assert_ne!(code, Some(0));
    assert!(err.contains("defined by library HELP-SYSTEM"), "{err}");
}

/// `tests/test_examples.rs` evaluates the examples with the whole library
/// loaded, so only this run notices a missing `require`.
#[test]
fn every_example_runs_from_the_standard_startup() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let mut failed = Vec::new();
    for entry in std::fs::read_dir(format!("{root}/examples")).unwrap() {
        let main = entry.unwrap().path().join("main.lisp");
        if !main.is_file() {
            continue;
        }
        let out = Command::new(env!("CARGO_BIN_EXE_lamedh"))
            .current_dir(root)
            .arg(&main)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            failed.push(format!("{}: {err}", main.display()));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
