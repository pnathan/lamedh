//! `exit` inside a guard fence is an error and never ends the host's process
//! (#783). A regression here ends the test process instead of failing a test.

use lamedh::environment::Environment;
use lamedh::{eval_line, with_large_stack};

const DENIED: &str = "exit: not allowed inside a with-fuel or with-capabilities fence";

#[test]
fn exit_in_a_fence_is_a_catchable_error_at_the_fence() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_line("(defun leave () (exit 7))", &env);
        for fenced in [
            "(with-capabilities '() (with-fuel 100 (exit 7)))",
            "(with-capabilities '() (exit 7))",
            "(with-capabilities '(SHELL) (exit))",
            "(with-fuel 100 (exit 7))",
            "(with-fuel 1000 (leave))",
            "(with-fuel 1000 (eval '(exit 7)))",
            "(with-fuel 1000 (funcall exit 7))",
            "(sandboxed (:fuel 1000 :capabilities ()) (exit 7))",
        ] {
            let out = eval_line(
                &format!("(handler-case {fenced} (error (e) (error-message e)))"),
                &env,
            );
            assert_eq!(out, format!("\"{DENIED}\""), "{fenced}");
        }
        // Cleanup that runs after the budget is spent is still inside the fence.
        let out = eval_line(
            "(handler-case (with-fuel 200 (unwind-protect (while t 1) (exit 7))) (error (e) 'survived))",
            &env,
        );
        assert_eq!(out, "SURVIVED");
    });
}

#[cfg(feature = "concurrency")]
#[test]
fn a_fenced_child_cannot_end_the_process() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        for call in [
            "(with-fuel 1000000 (spawn-thread \"(exit 7)\" () nil))",
            "(with-capabilities '() (spawn-thread \"(exit 7)\" () nil))",
            "(spawn-thread \"(exit 7)\" () 100000)",
        ] {
            let out = eval_line(&format!("(channel-recv {call})"), &env);
            assert!(out.contains(DENIED), "{call}: {out}");
        }
    });
}
