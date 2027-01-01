//! The condition protocols (#815): `condition-message`, `condition-data` and
//! `condition-report`, for the kernel's conditions, for records without an
//! instance and for records with one.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_all, eval_line};

fn world() -> Shared<Environment> {
    let env = Environment::with_prelude();
    eval_all(
        "(require 'condensation)
         (defrecord not-found (path string))
         (defrecord plain (x int64))
         (definstance condition-message ((c not-found)) string
           (concat \"no such file: \" (not-found-path c)))
         (definstance condition-data ((c not-found)) any (not-found-path c))
         (defun probe (thunk)
           (handler-case (funcall thunk)
             (error (c) (list (condition-message c) (condition-data c) (condition-report c)))))",
        &env,
    )
    .unwrap();
    env
}

#[test]
fn kernel_conditions_have_their_message_and_data() {
    let env = world();
    assert_eq!(
        eval_line("(probe (lambda () (error \"m\" 42)))", &env),
        "(\"m\" 42 \"m\")"
    );
    assert_eq!(
        eval_line("(probe (lambda () (/ 1 0)))", &env),
        "(\"Division by zero\" () \"Division by zero\")"
    );
}

#[test]
fn a_record_without_instances_is_its_own_data() {
    let env = world();
    assert_eq!(
        eval_line("(probe (lambda () (error (make-plain 3))))", &env),
        "(\"#S(PLAIN 3)\" #S(PLAIN 3) \"#S(PLAIN 3)\")"
    );
}

#[test]
fn instances_decide_and_the_report_follows_the_message() {
    let env = world();
    let program = "(probe (lambda () (error (make-not-found \"/x\"))))";
    assert_eq!(
        eval_line(program, &env),
        "(\"no such file: /x\" \"/x\" \"no such file: /x\")"
    );
    assert_eq!(
        eval_line(&format!("(with-fuel 1000000 {program})"), &env),
        eval_line(program, &env)
    );
    eval_line(
        "(definstance condition-report ((c not-found)) string
           (concat \"Check the path \" (not-found-path c)))",
        &env,
    );
    assert_eq!(
        eval_line(program, &env),
        "(\"no such file: /x\" \"/x\" \"Check the path /x\")"
    );
}

#[test]
fn a_protocol_groups_conditions() {
    let env = world();
    eval_line("(defprotocol io-problem \"group\")", &env);
    eval_line("(definstance io-problem ((c not-found)) bool t)", &env);
    eval_line(
        "(defun classify (r)
           (handler-case (error r) (io-problem (c) 'io) (error (c) 'other)))",
        &env,
    );
    assert_eq!(
        eval_line(
            "(list (classify (make-not-found \"/x\")) (classify (make-plain 1)) (classify \"s\"))",
            &env
        ),
        "(IO OTHER OTHER)"
    );
}

/// An instance for one record type must not make the checker reject a record
/// that relies on the fallback, in either checker.
#[test]
fn an_instance_does_not_change_the_verdict_on_other_types() {
    let env = world();
    eval_all(
        "(defun f () (string-length (condition-message (make-plain 1))))
         (defun g () (string-length (condition-message (make-not-found \"ab\"))))
         (defun h () (+ 1 (condition-message (make-plain 1))))",
        &env,
    )
    .unwrap();
    assert_eq!(eval_line("(list (f) (g))", &env), "(11 16)");
    for checker in ["see-type", "hm-see-type"] {
        assert_eq!(
            eval_line(
                &format!("(mapcar (lambda (n) (car ({checker} n))) '(f g h))"),
                &env
            ),
            "(CHECKED CHECKED TYPE-ERROR)",
            "{checker}"
        );
    }
}

/// `defprotocol` and `definstance` on a name that a protocol already has.
#[test]
fn a_program_may_take_the_names_for_itself() {
    let env = world();
    eval_all(
        "(setq *variable-lock* ())
         (defun condition-message (c) (concat \"mine \" (princ-to-string c)))
         (definstance condition-message ((c plain)) string (concat \"plain\" \"\"))",
        &env,
    )
    .unwrap();
    assert_eq!(
        eval_line(
            "(list (condition-message 5) (condition-message (make-plain 1)))",
            &env
        ),
        "(\"mine 5\" \"plain\")"
    );

    let env = world();
    assert_eq!(
        eval_line(
            "(without-variable-lock (defprotocol condition-message \"again\"))",
            &env
        ),
        "CONDITION-MESSAGE"
    );
    // The instances went with the old protocol.
    assert!(
        !eval_line("(condition-message (make-not-found \"/x\"))", &env).contains("no such file")
    );
    assert_eq!(
        eval_line("(condition-message (make-error \"m\"))", &env),
        "\"m\""
    );
    assert!(
        eval_line("(condition-message \"s\")", &env).contains("ERROR-MESSAGE: expected an error")
    );

    eval_line("(defprotocol zork \"z\")", &env);
    eval_line("(defprotocol zork \"z\")", &env);
    assert_eq!(
        eval_line("(zork 1)", &env).lines().next().unwrap(),
        "Error: no ZORK instance for INT64"
    );
}
