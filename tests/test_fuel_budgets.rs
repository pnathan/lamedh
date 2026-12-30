//! Whose fuel pays for what: docs/fuel.md F2, F4, F5, F6 and F7.
//!
//! The counts below are exact. Each `(kernel-fuel-remaining)` call costs 2
//! units, its form and its operator, and `(with-fuel B ...)` costs 1 for its
//! form and 1 for a constant `B`.

use lamedh::environment::Environment;
use lamedh::evaluator::set_kernel_fuel;
use lamedh::{Shared, eval_line, with_large_stack};

const LOOP: &str = "(while t 1)";

fn world() -> Shared<Environment> {
    Environment::with_stdlib()
}

#[test]
fn a_nested_fence_leaves_its_caller_one_64th() {
    with_large_stack(|| {
        let env = world();
        // R = 6400 - 2 (form and budget of the inner fence) = 6398; the inner
        // fence gets 6398 - 99, and 2 of that pay for the question.
        let out = eval_line(
            "(with-fuel 6400 (with-fuel 1000000 (kernel-fuel-remaining)))",
            &env,
        );
        assert_eq!(out, (6398 - 99 - 2).to_string());
        // Below 64 nothing is kept.
        let out = eval_line(
            "(with-fuel 60 (with-fuel 1000 (kernel-fuel-remaining)))",
            &env,
        );
        assert_eq!(out, (58 - 2).to_string());
        // A request within the limit is granted in full.
        let out = eval_line(
            "(with-fuel 6400 (with-fuel 50 (kernel-fuel-remaining)))",
            &env,
        );
        assert_eq!(out, "48");
    });
}

#[test]
fn an_exhausted_fence_costs_its_whole_grant() {
    with_large_stack(|| {
        let env = world();
        // errorset evaluates its quoted form: count from inside instead, where
        // every step is known. progn 1; the handler-case form 1; the inner
        // fence 2; its grant 100; then the question 2.
        let out = eval_line(
            &format!(
                "(with-fuel 1000 (progn (handler-case (with-fuel 100 {LOOP}) (error (e) nil)) \
                 (kernel-fuel-remaining)))"
            ),
            &env,
        );
        // The handler body NIL is one more step.
        assert_eq!(out, (1000 - 1 - 1 - 2 - 100 - 1 - 2).to_string());
    });
}

#[test]
fn cleanup_after_exhaustion_is_paid_by_the_enclosing_fence() {
    with_large_stack(|| {
        let env = world();
        let run = |cleanup: &str| -> i64 {
            eval_line(
                &format!(
                    "(with-fuel 1000 (progn (handler-case \
                     (with-fuel 100 (unwind-protect {LOOP} {cleanup})) (error (e) nil)) \
                     (kernel-fuel-remaining)))"
                ),
                &env,
            )
            .parse()
            .expect("a count")
        };
        let base = run("1");
        assert_eq!(run("(+ 1 2)"), base - 3, "cleanup steps are charged");
        // A cleanup that never ends uses the whole allowance, once: 256 of the
        // 896 the enclosing fence has left.
        assert_eq!(run(LOOP), base + 1 - 256);
        let two = format!("(unwind-protect {LOOP} {LOOP})");
        assert_eq!(run(&two), base + 1 - 256, "the allowance is not renewed");
        let nested = format!("(with-fuel 5000 {LOOP})");
        assert!(run(&nested) >= base + 1 - 256, "nor by a nested fence");
    });
}

#[test]
fn exhaustion_in_a_cleanup_form_ends_the_fence() {
    with_large_stack(|| {
        let env = world();
        let run = |form: &str| {
            eval_line(
                &format!(
                    "(progn (def ran nil) (list (handler-case (progn (with-fuel 100 {form}) \
                     (quote done)) (error (e) (quote out))) ran))"
                ),
                &env,
            )
        };
        // Whatever the body did, and the forms after it run on the allowance.
        for body in ["1", "(car 5)", "(throw (quote k) 1)"] {
            let form = format!("(unwind-protect {body} {LOOP} (setq ran 2))");
            assert_eq!(run(&form), "(OUT 2)", "{form}");
            assert_eq!(run(&format!("(eval (quote {form}))")), "(OUT 2)", "{form}");
            assert_eq!(run(&format!("((lambda () {form}))")), "(OUT 2)", "{form}");
            let form = format!("(handler-case {form} (error (e) (setq ran (quote seen))))");
            assert_eq!(run(&form), "(OUT 2)", "{form}");
        }
        // An ordinary error in a cleanup form is still discarded.
        assert_eq!(run("(unwind-protect 1 (car 5) (setq ran 2))"), "(DONE 2)");
    });
}

#[test]
fn cleanup_leaves_the_caller_half_of_what_it_had() {
    with_large_stack(|| {
        let env = world();
        // The outer fence keeps K = 2: 198 - 3 for its share, and the
        // allowance is half of that.
        let out = eval_line(
            &format!(
                "(progn (def ran 0) (with-fuel 200 (handler-case \
                 (with-fuel 1000 (unwind-protect {LOOP} (while t (setq ran (+ ran 1))))) \
                 (error (e) 'caught))))"
            ),
            &env,
        );
        assert_eq!(out, "CAUGHT");
        assert_eq!(eval_line("ran", &env), "0");
    });
}

#[test]
fn exhaustion_is_not_seen_inside_the_fence() {
    with_large_stack(|| {
        let env = world();
        let out = eval_line(
            &format!(
                "(handler-case (with-fuel 100 (handler-case {LOOP} (error (e) 'inside))) \
                 (error (e) 'outside))"
            ),
            &env,
        );
        assert_eq!(out, "OUTSIDE");
    });
}

#[test]
fn fuel_given_up_counts_as_spent() {
    with_large_stack(|| {
        let env = world();
        let left = eval_line(
            "(with-fuel 1000 (progn (with-fuel 500 (kernel-fuel-set! 0)) (kernel-fuel-remaining)))",
            &env,
        );
        // progn 1, inner fence 2, its whole grant 500, the question 2.
        assert_eq!(left, (1000 - 1 - 2 - 500 - 2).to_string());
    });
}

#[test]
fn a_host_budget_is_a_fence_and_a_self_imposed_one_is_not() {
    with_large_stack(|| {
        let env = world();
        set_kernel_fuel(Some(1000));
        let disarm = eval_line("(kernel-fuel-set! nil)", &env);
        let raise = eval_line("(kernel-fuel-set! 5000)", &env);
        let lower = eval_line(
            "(progn (kernel-fuel-set! 100) (kernel-fuel-remaining))",
            &env,
        );
        set_kernel_fuel(None);
        assert!(disarm.contains("cannot widen or disarm"), "{disarm}");
        assert!(raise.contains("cannot widen or disarm"), "{raise}");
        assert_eq!(lower, "98");
        // A program that armed the counter itself may disarm it.
        eval_line("(kernel-fuel-set! 1000)", &env);
        eval_line("(kernel-fuel-set! nil)", &env);
        assert_eq!(eval_line("(kernel-fuel-remaining)", &env), "()");
    });
}

#[cfg(feature = "concurrency")]
mod children {
    use super::*;

    fn left(env: &Shared<Environment>, body: &str) -> i64 {
        let src = format!("(with-fuel 1000000 (progn {body} (kernel-fuel-remaining)))");
        eval_line(&src, env).parse().unwrap_or_else(|e| {
            panic!("{src} gave {} ({e})", eval_line(&src, env));
        })
    }

    #[test]
    fn a_child_is_paid_by_its_parent_and_returns_the_rest() {
        with_large_stack(|| {
            let env = world();
            let lost = left(&env, "(spawn-thread \"(+ 1 2)\" nil 5000)");
            let back = left(&env, "(channel-recv (spawn-thread \"(+ 1 2)\" nil 5000))");
            // Received: all but the child's 4 steps and the 3 conses of its
            // body, less the receive's 2 and the 2 conses of `(:OK 3)`.
            assert_eq!(back, lost + 5000 - 4 - 3 - 2 - 2);
            let spent = left(
                &env,
                &format!("(channel-recv (spawn-thread \"{LOOP}\" nil 5000))"),
            );
            // The 3 conses and 2 blocks of `(:ERROR "fuel exhausted ..." RESOURCE-EXHAUSTED)`.
            assert_eq!(
                spent,
                lost - 3 - 2 - 2,
                "an exhausted child returns nothing"
            );
        });
    }

    #[test]
    fn children_together_cannot_exceed_the_parents_budget() {
        with_large_stack(|| {
            let env = world();
            let out = eval_line(
                "(with-fuel 110000 (list (channel-recv (spawn-thread \"(kernel-fuel-remaining)\" nil nil)) \
                 (kernel-fuel-remaining)))",
                &env,
            );
            // The child asked for everything and got all but 1/64.
            let nums: Vec<i64> = out
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            assert!(nums[0] < 10_000 - 10_000 / 64, "{out}");
            assert!(nums[1] > 9_900 && nums[1] < 10_000, "{out}");
        });
    }

    /// Each child once brought a cleanup allowance that nobody paid for, and a
    /// cleanup form can spawn, so the work multiplied.
    #[test]
    fn a_childs_cleanup_is_paid_from_its_own_budget() {
        with_large_stack(|| {
            let env = world();
            // Held back from the start, and returned when unused.
            let shown = eval_line(
                "(with-fuel 1000000 (channel-recv (spawn-thread \"(kernel-fuel-remaining)\" nil 6400)))",
                &env,
            );
            assert_eq!(shown, format!("(:OK {})", 6400 - 100 - 3));
            // Outside every budget the child's fuel is all its own.
            let shown = eval_line(
                "(channel-recv (spawn-thread \"(kernel-fuel-remaining)\" nil 6400))",
                &env,
            );
            assert_eq!(shown, format!("(:OK {})", 6400 - 3));
            // The cleanup form runs only if the part held back covers it.
            env.enable_feature("CREATE-FS");
            let path = std::env::temp_dir().join(format!("lamedh-fuel-{}", std::process::id()));
            let quote = |s: &str| lamedh::printer::print(&lamedh::LispVal::string(s));
            let cleaned_up = |units: u64| {
                let body = format!(
                    "(unwind-protect {LOOP} (write-file {} \"x\"))",
                    quote(path.to_str().unwrap())
                );
                let out = eval_line(
                    &format!(
                        "(with-fuel 1000000 (channel-recv (spawn-thread {} '(CREATE-FS) {units})))",
                        quote(&body)
                    ),
                    &env,
                );
                assert!(out.contains("fuel exhausted"), "{out}");
                std::fs::remove_file(&path).is_ok()
            };
            assert!(cleaned_up(12800));
            assert!(!cleaned_up(63));
        });
    }

    #[test]
    fn a_result_received_in_a_nested_fence_repays_the_one_that_paid() {
        with_large_stack(|| {
            let env = world();
            let outside = left(
                &env,
                "(let ((h (spawn-thread \"1\" nil 5000))) (progn (channel-recv h) 1))",
            );
            let nested = left(
                &env,
                "(let ((h (spawn-thread \"1\" nil 5000))) (with-fuel 100 (channel-recv h) 1))",
            );
            // WITH-FUEL has a budget operand; otherwise the forms cost the same.
            assert_eq!(nested, outside - 1);
        });
    }

    #[test]
    fn a_result_received_after_its_fence_ended_repays_nobody() {
        with_large_stack(|| {
            let env = world();
            let out = eval_line(
                "(progn (def h (with-fuel 109000 (spawn-thread \"1\" nil 5000))) \
                 (with-fuel 100 (channel-recv h) (kernel-fuel-remaining)))",
                &env,
            );
            assert_eq!(out, (100 - 3 - 2 - 2).to_string());
        });
    }
}
