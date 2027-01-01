//! `require-capability` cannot be redefined from inside a fence (#783).
//!
//! Fenced code shares the global environment, so it can rebind any other
//! function and have the new one run later, outside the fence. The check that
//! module code relies on is the exception: it is a kernel builtin, and every
//! form that writes a global is refused that one name while a fence is active.

use lamedh::environment::Environment;
use lamedh::evaluator::eval;
use lamedh::reader::read;
use lamedh::{Shared, with_large_stack};

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    run(&env, "(setq $custom-capabilities '(DB))").expect("register DB");
    env
}

fn run(env: &Shared<Environment>, src: &str) -> Result<String, String> {
    let form = read(src, env)?;
    eval(&form, env)
        .map(|v| lamedh::printer::print(&v))
        .map_err(|e| e.to_string())
}

/// The check still denies an absent capability, in and out of a fence.
fn assert_check_intact(env: &Shared<Environment>, after: &str) {
    let out = run(env, "(require-capability 'NOPE)");
    assert!(
        matches!(&out, Err(e) if e.contains("capability denied: NOPE")),
        "after {after}: outside a fence gave {out:?}"
    );
    let inside = run(env, "(with-capabilities '() (require-capability 'DB))");
    assert!(
        matches!(&inside, Err(e) if e.contains("capability denied: DB (effective: ())")),
        "after {after}: inside a fence gave {inside:?}"
    );
}

/// Every form that can bind a global name.
const REBINDS: &[&str] = &[
    "(defun require-capability (c) t)",
    "(defun* require-capability (c) t)",
    "(defun* require-capability ((c int64)) c)",
    "(def require-capability (lambda (c) t))",
    "(define ((require-capability (lambda (c) t))))",
    "(setq require-capability (lambda (c) t))",
    "(funcall (lambda (f) (setq require-capability f)) (lambda (c) t))",
    "(set 'require-capability (lambda (c) t))",
    "(cset 'require-capability (lambda (c) t))",
    "(csetq require-capability (lambda (c) t))",
    "(defmacro require-capability (c) t)",
    "(defexpr require-capability (c) t)",
    "(defdynamic require-capability (lambda (c) t))",
    "(defun-typed (require-capability int64) ((c int64)) c)",
    "(defun-typed require-capability ((c int64)) int64 c)",
    "(declare-typed (require-capability int64) ((c int64)))",
    "(defstruct-typed require (capability int64))",
    "(eval '(setq require-capability (lambda (c) t)))",
];

#[test]
fn no_form_rebinds_the_check_inside_a_fence() {
    with_large_stack(|| {
        for form in REBINDS {
            for (open, close) in [
                ("(with-capabilities '() ", ")"),
                ("(with-fuel 100000 ", ")"),
            ] {
                let env = world();
                // So that only the fence can refuse.
                run(&env, "(setq *variable-lock* ())").expect("unlock");
                let src = format!("{open}{form}{close}");
                let out = run(&env, &src);
                assert!(out.is_err(), "{src} gave {out:?}");
                assert_check_intact(&env, &src);
            }
        }
    });
}

/// A compiled caller reads the typed registry, not the global, so a refused
/// definition must leave nothing there either.
#[test]
fn a_refused_definition_does_not_reach_compiled_callers() {
    with_large_stack(|| {
        for form in [
            "(defstruct-typed require (capability int64))",
            "(defrecord require (capability int64))",
            "(defun-typed (require-capability int64) ((c int64)) c)",
            "(declare-typed (require-capability int64) ((c int64)))",
            "(defun* require-capability ((c int64)) c)",
            "(let ((require-capability (lambda (c) (+ c 1)))) (jit-optimize require-capability))",
        ] {
            let env = world();
            run(&env, "(setq *variable-lock* ())").expect("unlock");
            let _ = run(&env, &format!("(with-capabilities '() {form})"));
            assert_check_intact(&env, form);
            run(&env, "(defun caller (n) (require-capability n) 1)").expect("caller");
            // An accessor needs an instance to be called with.
            for arg in ["7", "(make-require 7)"] {
                let out = run(&env, &format!("(caller {arg})"));
                assert!(out.is_err(), "{form}: (caller {arg}) gave {out:?}");
            }
            assert_eq!(
                run(&env, "(compiled-p 'caller)"),
                Ok("()".to_string()),
                "{form}"
            );
        }
    });
}

/// The first call of a specializable function defines its typed edition; a
/// fence refuses that for the locked name too.
#[test]
fn a_first_call_specialization_does_not_reach_compiled_callers() {
    with_large_stack(|| {
        let env = world();
        for form in [
            "(setq *variable-lock* ())",
            "(def old require-capability)",
            "(defun require-capability (a) (aref a 0))",
            "(def spec require-capability)",
            "(def require-capability old)",
            "(with-capabilities '() (let ((require-capability spec)) \
             (require-capability (typed-array 1 'int64))))",
            "(defun caller (c) (require-capability c) 1)",
        ] {
            run(&env, form).unwrap_or_else(|e| panic!("{form}: {e}"));
        }
        let out = run(&env, "(caller (typed-array 1 'int64))");
        assert!(out.is_err(), "{out:?}");
    });
}

#[test]
fn a_setq_compiled_outside_a_fence_is_refused_inside_it() {
    with_large_stack(|| {
        let env = world();
        run(
            &env,
            "(defun rebind () (setq require-capability (lambda (c) t)))",
        )
        .expect("defining the writer is allowed");
        let out = run(&env, "(with-capabilities '() (rebind))");
        assert!(
            matches!(&out, Err(e) if e.contains("cannot rebind REQUIRE-CAPABILITY")),
            "{out:?}"
        );
        assert_check_intact(&env, "a compiled setq");
    });
}

#[test]
fn the_check_calls_no_function_that_fenced_code_can_rebind() {
    with_large_stack(|| {
        for name in [
            "member",
            "capabilities-effective",
            "$guard-host-capabilities",
            "filter",
            "capability-mask-allows-p",
            "feature-enabled-p",
        ] {
            let env = world();
            let src = format!(
                "(with-capabilities '() (without-variable-lock (set '{name} (lambda (a b) (list 'DB)))))"
            );
            run(&env, &src).expect("other names stay writable");
            assert_check_intact(&env, &src);
        }
    });
}

#[test]
fn a_local_variable_may_still_have_the_name() {
    with_large_stack(|| {
        let env = world();
        assert_eq!(
            run(
                &env,
                "(with-capabilities '() (let ((require-capability 1)) \
                 (setq require-capability 2) require-capability))",
            ),
            Ok("2".to_string())
        );
        assert_check_intact(&env, "a local setq");
    });
}

#[test]
fn outside_every_fence_the_name_can_be_redefined() {
    with_large_stack(|| {
        let env = world();
        run(
            &env,
            "(without-variable-lock (defun require-capability (c) 'mine))",
        )
        .expect("redefine");
        assert_eq!(
            run(&env, "(require-capability 'NOPE)"),
            Ok("MINE".to_string())
        );
    });
}

#[cfg(feature = "concurrency")] // `clone-interpreter`
#[test]
fn a_world_built_inside_a_fence_has_the_check() {
    with_large_stack(|| {
        let env = world();
        let out = run(
            &env,
            "(with-capabilities '() (eval '(require-capability 'DB) (clone-interpreter)))",
        );
        assert!(
            matches!(&out, Err(e) if e.contains("capability denied: DB")),
            "{out:?}"
        );
    });
}

#[test]
fn the_check_answers_as_before() {
    with_large_stack(|| {
        let env = world();
        env.enable_feature("SHELL");
        env.enable_feature("READ-FS");
        assert_eq!(run(&env, "(require-capability 'DB)"), Ok("T".to_string()));
        assert_eq!(
            run(&env, "(require-capability 'SHELL)"),
            Ok("T".to_string())
        );
        let out = run(&env, "(require-capability 'IO)");
        assert!(
            matches!(&out, Err(e)
                if e.contains("capability denied: IO (effective: (READ-FS SHELL DB))")),
            "{out:?}"
        );
    });
}
