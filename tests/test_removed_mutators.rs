//! #817: cons cells are immutable, so the list operations whose names promise
//! to change one in place are not part of the language. Calling one is an
//! unbound-variable error that names the non-destructive replacement.

use lamedh::check::{self, FindingKind};
use lamedh::environment::Environment;
use lamedh::{eval_line, with_large_stack};

/// `(call, name, replacement named by the error)`.
const REMOVED: &[(&str, &str, &str)] = &[
    ("(rplaca (list 1 2) 9)", "RPLACA", "(cons NEW (cdr X))"),
    ("(rplacd (list 1 2) 9)", "RPLACD", "(cons (car X) NEW)"),
    ("(nconc (list 1) (list 2))", "NCONC", "APPEND"),
    ("(nreverse (list 1 2))", "NREVERSE", "REVERSE"),
    ("(attrib (list 1) (list 2))", "ATTRIB", "APPEND"),
];

#[test]
fn removed_names_are_unbound_and_name_the_replacement() {
    with_large_stack(|| {
        for env in [
            Environment::new_with_builtins(),
            Environment::with_prelude(),
            Environment::with_stdlib(),
        ] {
            for (call, name, replacement) in REMOVED {
                let expected = format!(
                    "Error: unbound variable: {name} was removed, because cons cells \
                     are immutable \u{2014} use the value of {replacement}"
                );
                assert_eq!(eval_line(name, &env), expected);
                let got = eval_line(call, &env);
                assert!(
                    got.contains(name) && got.contains(replacement),
                    "{call}: {got}"
                );
            }
        }
    });
}

#[test]
fn a_quoted_name_gets_the_replacement_too() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        for (_, name, replacement) in REMOVED {
            for call in [
                format!("(funcall '{name} (list 1) (list 2))"),
                format!("(apply '{name} (list (list 1) (list 2)))"),
                format!("(mapcar '{name} (list (list 1)))"),
            ] {
                let got = eval_line(&call, &env);
                assert!(got.contains(replacement), "{call}: {got}");
            }
        }
        assert_eq!(
            eval_line("(funcall 'no-such-fn-817 1)", &env),
            "Error: Function not found: NO-SUCH-FN-817"
        );
    });
}

#[test]
fn check_reports_the_removed_names() {
    with_large_stack(|| {
        for (call, name, replacement) in REMOVED {
            let source = format!("(defun f () {call})\n");
            let findings = check::check_sources(&[("m.lisp".to_string(), source)]);
            let finding = findings
                .iter()
                .find(|f| f.symbol.as_deref() == Some(*name))
                .unwrap_or_else(|| panic!("{name} not reported: {findings:?}"));
            assert_eq!(finding.kind, FindingKind::UnboundFunction);
            assert!(finding.message.contains(replacement), "{finding:?}");
        }
    });
}

#[test]
fn a_program_may_define_the_names() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_line("(defun rplaca (x new) (cons new (cdr x)))", &env);
        assert_eq!(eval_line("(rplaca '(1 2) 9)", &env), "(9 2)");
    });
}

#[test]
fn mapcon_still_concatenates_its_results() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        assert_eq!(
            eval_line(
                "(mapcon (lambda (tail) (list (length tail) 'x)) '(a b))",
                &env
            ),
            "(2 X 1 X)"
        );
    });
}
