//! #908 (R2): `core-eval` of `fence` against a host that GRANTS a capability.
//!
//! The Lisp suite (tests/lisp/88-elaborate.lisp) runs with no capability
//! granted, where a denial inside and outside a fence cannot be told apart.
//! Here READ-FS is granted, so a fence that fails to narrow is visible.

use lamedh::{Shared, environment::Environment, eval_line, with_large_stack};

fn run(env: &Shared<Environment>, src: &str) -> String {
    eval_line(src, env)
}

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    env.enable_feature("READ-FS");
    run(&env, "(require 'elaborate)");
    env
}

const DENIED: &str = "\"capability denied: READ-FS (attenuated by an enclosing fence)\"";

fn probe(tm: &str) -> String {
    format!("(handler-case (core-eval '{tm}) (error (e) (error-message e)))")
}

#[test]
fn fence_narrows_and_restores() {
    with_large_stack(|| {
        let env = world();
        // granted by the host, and so transparent without a fence
        assert_eq!(run(&env, &probe("(prim file-exists-p (quote \"/\"))")), "T");
        // the reference agrees with the Core terms below
        assert_eq!(
            run(
                &env,
                "(handler-case (with-capabilities '() (file-exists-p \"/\")) (error (e) (error-message e)))"
            ),
            DENIED
        );
        assert_eq!(
            run(
                &env,
                &probe("(fence () (prim file-exists-p (quote \"/\")))")
            ),
            DENIED
        );
        assert_eq!(
            run(
                &env,
                &probe("(fence (read-fs) (prim file-exists-p (quote \"/\")))")
            ),
            "T"
        );
        // a fence only narrows
        assert_eq!(
            run(
                &env,
                &probe("(fence () (fence (read-fs) (prim file-exists-p (quote \"/\"))))")
            ),
            DENIED
        );
        // the mask is back after a value, an error and a throw
        assert_eq!(
            run(
                &env,
                &probe("(seq (fence () (quote 1)) (prim file-exists-p (quote \"/\")))")
            ),
            "T"
        );
        assert_eq!(
            run(
                &env,
                &probe(
                    "(seq (handle (fence () (prim file-exists-p (quote \"/\"))) ((error e (quote 1)))) (prim file-exists-p (quote \"/\")))"
                )
            ),
            "T"
        );
        assert_eq!(
            run(
                &env,
                &probe(
                    "(seq (catch (quote a) (fence () (throw (quote a) (quote 1)))) (prim file-exists-p (quote \"/\")))"
                )
            ),
            "T"
        );
        // the denial is an ordinary error: handle takes it
        assert_eq!(
            run(
                &env,
                &probe(
                    "(handle (fence () (prim file-exists-p (quote \"/\"))) ((error e (quote denied))))"
                )
            ),
            "DENIED"
        );
        // surface form: core-eval agrees with eval
        assert_eq!(
            run(
                &env,
                "(equal (handler-case (core-eval (elaborate '(with-capabilities '() (file-exists-p \"/\")))) (error (e) (error-message e))) (handler-case (eval '(with-capabilities '() (file-exists-p \"/\"))) (error (e) (error-message e))))"
            ),
            "T"
        );
    });
}
