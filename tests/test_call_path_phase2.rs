//! Call path phase 2 (issue #703): the cheaper interpreted call path must be
//! observably identical to the one it replaced. The pinned numbers below were
//! produced by the pre-#703 interpreter (0.5.0 at 610c3c7): kernel step
//! counts (one fuel step per trampoline iteration and per leaf read), the
//! recursion depth at which `recursion limit exceeded` fires, and the named
//! frames an error leaves in the backtrace.

mod test_helpers;
use lamedh::{LispVal, eval_str, fn_handle, printer};
use test_helpers::env_with_stdlib;

fn run(src: &str, env: &lamedh::Shared<lamedh::environment::Environment>) -> String {
    let mut last = LispVal::Nil;
    for form in lamedh::reader::read_all(src, env).expect("parse") {
        last = lamedh::evaluator::eval(&form, env).expect("eval");
    }
    printer::print(&last)
}

const DEFS: &str = r#"
(defun f3 (n) (if (= n 0) 'z (list (f3 (- n 1)))))
(defun count3 (x) (if (atom x) 0 (+ 1 (count3 (car x)))))
(defun probe (n) (if (errorset (list 'f3 n)) (probe (+ n 1)) n))
(defun lt (a b c d e) (let ((p a) (q b) (r c) (s d) (u e)) (list u s r q p)))
(defun deep (n) (if (= n 0) (car 5) (deep2 (- n 1))))
(defun deep2 (n) (list (deep n)))
"#;

#[test]
fn kernel_step_counts_unchanged() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        run(DEFS, &env);
        assert_eq!(
            run("(step-count (f3 20))", &env),
            "(276 (((((((((((((((((((Z))))))))))))))))))))"
        );
        assert_eq!(run("(step-count (count3 (f3 20)))", &env), "(523 . 20)");
        assert_eq!(run("(step-count (lt 1 2 3 4 5))", &env), "(27 5 4 3 2 1)");
    });
}

#[test]
fn recursion_limit_fires_at_the_same_depth() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        run(DEFS, &env);
        assert_eq!(
            run("(progn (set-eval-depth-limit! 300) (probe 1))", &env),
            "296"
        );
        assert_eq!(
            run("(progn (set-eval-depth-limit! 1000) (probe 1))", &env),
            "996"
        );
    });
}

#[test]
fn error_backtrace_frames_unchanged() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        run(DEFS, &env);
        assert_eq!(run("(errorset '(deep 3))", &env), "()");
        assert_eq!(run("(last-backtrace)", &env), "(DEEP DEEP2 DEEP2 DEEP2)");
    });
}

/// Slot frames keep up to four values inline and spill past that; both
/// sides of the boundary, through the compiled call, `apply`, a LET and the
/// host fast-call path, plus `&rest` after four fixed parameters.
#[test]
fn slot_frames_across_the_inline_boundary() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        run(
            r#"
            (defun four (a b c d) (list d c b a))
            (defun five (a b c d e) (setq e (+ e 10)) (list e d c b a))
            (defun rest4 (a b c d &rest r) (list a b c d r))
            (defun call-both () (list (four 1 2 3 4) (five 1 2 3 4 5)))
            "#,
            &env,
        );
        assert_eq!(run("(call-both)", &env), "((4 3 2 1) (15 4 3 2 1))");
        assert_eq!(run("(rest4 1 2 3 4 5 6)", &env), "(1 2 3 4 (5 6))");
        assert_eq!(run("(rest4 1 2 3 4)", &env), "(1 2 3 4 ())");
        assert_eq!(
            run(
                "(let ((a 1) (b 2) (c 3) (d 4) (e 5)) (list e d c b a))",
                &env
            ),
            "(5 4 3 2 1)"
        );
        assert_eq!(run("(funcall five 1 2 3 4 5)", &env), "(15 4 3 2 1)");
        let h = fn_handle("FIVE", &env).unwrap();
        let args: Vec<LispVal> = (1..=5).map(LispVal::Number).collect();
        assert_eq!(
            printer::print(&h.call(&args, &env).unwrap()),
            "(15 4 3 2 1)"
        );
        let h4 = fn_handle("FOUR", &env).unwrap();
        assert_eq!(
            printer::print(&h4.call(&args[..4], &env).unwrap()),
            "(4 3 2 1)"
        );
    });
}

/// Predicates answer with the cached `T`; it must be the interned `T` of
/// the world asking, including a world forked from the per-thread prototype.
#[test]
fn cached_t_is_the_worlds_own_t() {
    lamedh::with_large_stack(|| {
        let a = env_with_stdlib();
        let b = lamedh::environment::Environment::with_stdlib();
        for env in [&a, &b] {
            assert!(eval_str("(eq (atom 1) 't)", env).unwrap().is_truthy());
            assert!(eval_str("(eq (numberp 1) t)", env).unwrap().is_truthy());
        }
    });
}
