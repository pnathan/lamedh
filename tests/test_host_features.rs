//! #1049: one feature list for `#+`/`#-`, `(host-features)` and `host-case`.

use lamedh::{Shared, environment::Environment, eval_line, with_large_stack};

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    eval_line("(require 'host)", &env);
    env
}

#[test]
fn features_name_the_implementation_system_and_architecture() {
    with_large_stack(|| {
        let env = world();
        for name in [
            "lamedh".to_string(),
            "rust".to_string(),
            std::env::consts::OS.to_string(),
            std::env::consts::ARCH.replace('_', "-"),
        ] {
            assert_eq!(
                eval_line(
                    &format!("(if (member '{name} (host-features)) 'yes 'no)"),
                    &env
                ),
                "YES",
                "{name}"
            );
        }
    });
}

#[test]
fn host_case_takes_the_first_matching_clause_and_drops_the_rest() {
    with_large_stack(|| {
        let env = world();
        let cases = [
            ("(host-case (sbcl (no-such 1)) (rust 1 2) (else 3))", "2"),
            ("(host-case (:rust 1) (else 2))", "1"),
            ("(host-case (sbcl 1) (else 2))", "2"),
            ("(host-case (sbcl 1) (t 2))", "2"),
            ("(host-case (sbcl 1) (:else 2))", "2"),
            ("(host-case (sbcl 1))", "()"),
            ("(host-case ((and rust (not sbcl)) 1))", "1"),
            ("(host-case ((or sbcl lean) 1) (else 2))", "2"),
        ];
        for (src, want) in cases {
            assert_eq!(eval_line(src, &env), want, "{src}");
        }
    });
}

/// The same expression means the same to `#+` and to `host-feature-p`,
/// including a name the embedding host adds.
#[test]
fn reader_conditionals_and_host_feature_p_agree() {
    with_large_stack(|| {
        let env = world();
        env.enable_reader_feature("my-board");
        for expr in [
            "rust",
            ":rust",
            "sbcl",
            "my-board",
            "(and)",
            "(or)",
            "(and rust sbcl)",
            "(or rust sbcl)",
            "(not sbcl)",
        ] {
            let read = eval_line(&format!("(car (list #+{expr} 't #-{expr} 'no))"), &env);
            let run = eval_line(&format!("(if (host-feature-p '{expr}) 't 'no)"), &env);
            assert_eq!(read, if run == "T" { "T" } else { "NO" }, "{expr}");
        }
    });
}

/// Malformed expressions are errors in both, not silently true or false.
#[test]
fn improper_operand_lists_are_errors() {
    with_large_stack(|| {
        let env = world();
        for expr in ["(or rust . 5)", "(and sbcl . 5)", "(and . rust)"] {
            let got = eval_line(&format!("(host-feature-p '{expr})"), &env);
            assert!(got.contains("proper list"), "{expr}: {got}");
        }
    });
}
