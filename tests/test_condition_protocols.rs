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
