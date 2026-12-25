//! A size a program asks for is an error when it cannot be had, never the end
//! of the process (#801).

use lamedh::environment::Environment;
use lamedh::{eval_line, with_large_stack};

const HUGE: [&str; 2] = ["100000000000", "9223372036854775807"];

#[test]
fn builtins_that_produce_n_things_have_a_ceiling() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        for n in HUGE {
            for f in ["spaces", "os-random-bytes*"] {
                let out = eval_line(
                    &format!("(handler-case ({f} {n}) (error (e) (error-message e)))"),
                    &env,
                );
                assert!(
                    out.contains(&format!("{f}: size {n} exceeds maximum of 16777216")),
                    "got: {out}"
                );
            }
        }
        assert_eq!(eval_line("(spaces -5)", &env), "()");
    });
}

#[test]
fn a_huge_read_size_is_an_error_or_a_short_read() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        env.enable_feature("READ-FS");
        let path = std::env::temp_dir().join(format!("lamedh-801-{}", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        // As a Lisp string: the temporary directory may hold a quote or backslash.
        let literal = lamedh::printer::print(&lamedh::LispVal::string(path.to_str().unwrap()));
        for n in HUGE {
            let out = eval_line(&format!("(read-file-section {literal} 0 {n})"), &env);
            assert!(
                out == "\"abc\"" || out.contains("cannot allocate"),
                "got: {out}"
            );
        }
        // The most any allocator can be asked for: always refused.
        let out = eval_line(
            &format!("(read-file-section {literal} 0 {})", HUGE[1]),
            &env,
        );
        assert!(out.contains("cannot allocate"), "got: {out}");
        assert_eq!(
            eval_line(&format!("(read-file-section {literal} 1 1000)"), &env),
            "\"bc\""
        );
        std::fs::remove_file(path).unwrap();
    });
}
