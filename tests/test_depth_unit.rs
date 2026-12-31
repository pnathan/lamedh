//! Issue #820: the unit of the recursion-depth limit is one PENDING
//! NON-TAIL LISP CALL — a lambda/fexpr/vau/macro-expander/compiled-function
//! call that has not returned and was not replaced by a tail call. Builtins,
//! special forms and argument evaluation cost nothing, so every shape below
//! costs exactly one unit per level and reaches the same largest depth.
//!
//! One world per test function. The limit is lowered to 100 with
//! `(set-eval-depth-limit! 100)`; the probe helper `MAXD` itself holds one
//! unit (its own body run) and the `FUNCALL` of the probed function takes
//! one more, so every cost-1 shape tops out at exactly 100 - 2 = 98.

mod test_helpers;
use lamedh::{eval_all, eval_line, eval_str, with_large_stack};
use test_helpers::env_with_stdlib;

/// What `compiled-p` says of a compiled function.
const COMPILED: &str = if cfg!(feature = "jit") {
    "NATIVE"
} else {
    "CLOSURE"
};

/// The shared probe: the largest `i` in 0..200 for which `(funcall fn i)`
/// returns instead of raising.
const MAXD_PROBE: &str = "(defun maxd (fn) (declare (no-compile)) \
    (let ((d -1)) \
      (dotimes (i 200) \
        (unless (eq (handler-case (funcall fn i) (error (e) 'fail)) 'fail) \
          (setq d i))) \
      d))";

/// Every interpreted shape that costs one unit per level, as a defun name.
const COST_ONE_SHAPES: &[&str] = &[
    "s-direct",
    "s-funcall",
    "s-apply",
    "s-mapcar",
    "s-let",
    "s-lambda",
    "s-mut-a",
    "s-eval",
    "s-fexpr",
    "s-vau",
    "s-mac",
    "s-hcase",
    "s-unwind",
    "s-dynamic",
    "s-dolist",
    "s-reduce",
];

const SHAPE_DEFS: &str = "\
(set-eval-depth-limit! 100)
(defun s-direct (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-direct (- n 1)))))
(defun s-funcall (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (funcall (function s-funcall) (- n 1)))))
(defun s-apply (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (apply (function s-apply) (list (- n 1))))))
(defun s-mapcar (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (car (mapcar (function s-mapcar) (list (- n 1)))))))
(defun s-let (n) (declare (no-compile)) (if (= n 0) 0 (let ((m (- n 1))) (+ 1 (s-let m)))))
(defun s-lambda (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (funcall (lambda (m) (s-lambda m)) (- n 1)))))
(defun s-mut-a (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-mut-b (- n 1)))))
(defun s-mut-b (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-mut-a (- n 1)))))
(defun s-eval (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (eval (list 's-eval (- n 1))))))
(defun s-fexpr (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 ((fexpr (x) (s-fexpr (eval (car x)))) (- n 1)))))
(defun s-vau (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 ((vau (x e) (s-vau (eval (car x) e))) (- n 1)))))
(defmacro s-mac-m (x) (list 's-mac x))
(defun s-mac (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-mac-m (- n 1)))))
(defun s-hcase (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (handler-case (s-hcase (- n 1)) (error (e) (error 'rethrown))))))
(defun s-unwind (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (unwind-protect (s-unwind (- n 1)) nil))))
(defdynamic *s-dyn* 0)
(defun s-dynamic (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (let ((*s-dyn* n)) (s-dynamic (- n 1))))))
(defun s-dolist (n) (declare (no-compile)) (if (= n 0) 0 (let ((acc 0)) (dolist (i (list (- n 1))) (setq acc (+ 1 (s-dolist i)))) acc)))
(defun s-reduce (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (reduce (function +) (list (s-reduce (- n 1)))))))
";

fn maxd(env: &lamedh::Shared<lamedh::environment::Environment>, name: &str) -> i64 {
    eval_line(&format!("(maxd '{name})"), env)
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("maxd of {name} did not return a number"))
}

#[test]
fn every_cost_one_shape_reaches_the_same_largest_depth() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_all(SHAPE_DEFS, &env).unwrap();
        eval_all(MAXD_PROBE, &env).unwrap();
        let mut first = None;
        for shape in COST_ONE_SHAPES {
            let d = maxd(&env, shape);
            // The exact largest d is the same number for every shape that
            // costs 1 (limit 100 minus the probe's own unit and the funcall's).
            assert_eq!(d, 98, "shape {shape} reached {d}, expected 98");
            assert_eq!(first.get_or_insert(d), &d);
            // d = 90 succeeds, d = 110 fails.
            assert_eq!(eval_line(&format!("({shape} 90)"), &env), "90");
            let out = eval_line(
                &format!("(handler-case ({shape} 110) (error (e) 'failed))"),
                &env,
            );
            assert_eq!(out, "FAILED", "shape {shape} at depth 110: {out}");
        }
    });
}

#[test]
fn sort_with_a_recursing_predicate_is_bounded_too() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line("(set-eval-depth-limit! 100)", &env);
        // The predicate of SORT is the recursive function itself: one
        // pending call per level through SORT's FUNCALL of the predicate.
        eval_all(
            "(defun s-sort (n) (declare (no-compile)) \
               (if (= n 0) 0 (+ 1 (car (sort (list (- n 1) 0) (function s-sort-pred)))))) \
             (defun s-sort-pred (a b) (declare (no-compile)) \
               (if (> a b) (s-sort a) (s-sort b)))",
            &env,
        )
        .unwrap();
        // One pending call per level: the predicate's tail call into
        // S-SORT shares the predicate's unit.
        eval_all("(defun maxd (fn) (declare (no-compile)) (let ((d -1)) (dotimes (i 200) (unless (eq (handler-case (funcall fn i) (error (e) 'fail)) 'fail) (setq d i))) d))", &env).unwrap();
        assert_eq!(eval_line("(maxd 's-sort)", &env), "98");
        assert!(eval_line("(s-sort 90)", &env) != "FAILED");
        let out = eval_line("(handler-case (s-sort 110) (error (e) 'failed))", &env);
        assert_eq!(out, "FAILED", "s-sort at depth 110: {out}");
    });
}

#[test]
fn the_count_works_under_a_fuel_budget() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line("(set-eval-depth-limit! 100)", &env);
        eval_line(
            "(defun s-fuel (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-fuel (- n 1)))))",
            &env,
        );
        assert_eq!(eval_line("(with-fuel 1000000 (s-fuel 90))", &env), "90");
        let out = eval_line(
            "(handler-case (with-fuel 1000000 (s-fuel 110)) (error (e) 'failed))",
            &env,
        );
        assert_eq!(out, "FAILED", "under fuel at depth 110: {out}");
    });
}

#[test]
fn one_counter_across_the_interpreted_compiled_boundary() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        // One limit at 100, on the one counter (#820 part 3). On native
        // targets set-eval-depth-limit! alone bounds both tiers — the typed
        // setter is an alias — so it is not called separately there. wasm32
        // keeps the tiers' separate limits, so both are lowered.
        eval_line("(set-eval-depth-limit! 100)", &env);
        #[cfg(target_arch = "wasm32")]
        lamedh::set_typed_call_depth_limit(100);
        eval_line(
            "(defun s-mix-i (n) (declare (no-compile)) \
               (if (= n 0) (s-mix-c 5) (+ 1 (s-mix-i (- n 1)))))",
            &env,
        );
        eval_line(
            "(defun s-mix-c (n) (if (= n 0) 0 (+ 1 (s-mix-c (- n 1)))))",
            &env,
        );
        assert_eq!(eval_line("(compiled-p 's-mix-c)", &env), COMPILED);
        // 90 interpreted levels + 5 compiled: pending reaches 97 < 100.
        assert_eq!(eval_line("(s-mix-i 90)", &env), "95");
        // The same 90 interpreted levels followed by 30 compiled ones exceed
        // the one counter on native targets (90 + 1 + 30 > 100) inside the
        // compiled callee. On wasm32 the tiers keep separate budgets, so the
        // same program fits — as it did before #820 part 2 sealed the counter
        // across the boundary.
        eval_line(
            "(defun s-mix-i2 (n) (declare (no-compile)) \
               (if (= n 0) (s-mix-c 30) (+ 1 (s-mix-i2 (- n 1)))))",
            &env,
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            let out = eval_line("(handler-case (s-mix-i2 90) (error (e) 'failed))", &env);
            assert_eq!(out, "FAILED", "mixed 90+30: {out}");
        }
        #[cfg(target_arch = "wasm32")]
        assert_eq!(eval_line("(s-mix-i2 90)", &env), "120");
        // One limit binds both tiers on native targets: with the limit at
        // 100, a compiled recursion alone past 100 fails too — before #820
        // part 3 it used the separate typed limit and succeeded. wasm32 keeps
        // the typed tier on its own limit.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let out = eval_line("(handler-case (s-mix-c 110) (error (e) 'failed))", &env);
            assert_eq!(out, "FAILED", "compiled alone past the one limit: {out}");
            let msg = eval_line(
                "(handler-case (s-mix-c 110) (error (e) (princ-to-string e)))",
                &env,
            );
            assert!(
                msg.contains("recursion limit exceeded (100 pending calls)"),
                "got: {msg}"
            );
            // Restoring the one limit restores the compiled tier with it.
            eval_line(
                &format!(
                    "(set-eval-depth-limit! {})",
                    lamedh::DEFAULT_EVAL_DEPTH_LIMIT
                ),
                &env,
            );
            assert_eq!(eval_line("(s-mix-c 110)", &env), "110");
        }
        #[cfg(target_arch = "wasm32")]
        {
            lamedh::set_typed_call_depth_limit(lamedh::DEFAULT_TYPED_CALL_DEPTH_LIMIT);
            assert_eq!(eval_line("(s-mix-c 110)", &env), "110");
            lamedh::set_typed_call_depth_limit(100);
            let out = eval_line("(handler-case (s-mix-c 110) (error (e) 'failed))", &env);
            assert_eq!(out, "FAILED", "compiled at 110 with typed limit 100: {out}");
        }
    });
}

#[test]
fn the_count_returns_to_start_after_an_error_and_after_a_throw() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line("(set-eval-depth-limit! 100)", &env);
        eval_line(
            "(defun s-rec (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-rec (- n 1)))))",
            &env,
        );
        eval_line(
            "(defun s-throw (n) (declare (no-compile)) \
               (if (= n 0) (throw 'x 'out) (+ 1 (s-throw (- n 1)))))",
            &env,
        );
        // Fail once at depth 110…
        let out = eval_line("(handler-case (s-rec 110) (error (e) 'failed))", &env);
        assert_eq!(out, "FAILED");
        // …then the same recursion succeeds again, 1,000 times.
        let ok = eval_line(
            "(let ((ok 0)) (dotimes (i 1000) \
               (when (= (handler-case (s-rec 90) (error (e) -1)) 90) (setq ok (+ ok 1)))) ok)",
            &env,
        );
        assert_eq!(ok, "1000");
        // A THROW out of 50 levels unwinds the counter too…
        assert_eq!(eval_line("(catch 'x (s-throw 50))", &env), "OUT");
        // …and the same recursion succeeds again, 1,000 times.
        let ok = eval_line(
            "(let ((ok 0)) (dotimes (i 1000) \
               (when (= (handler-case (s-rec 90) (error (e) -1)) 90) (setq ok (+ ok 1)))) ok)",
            &env,
        );
        assert_eq!(ok, "1000");
    });
}

#[test]
fn tail_calls_stay_at_depth_one() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line("(set-eval-depth-limit! 100)", &env);
        eval_line(
            "(defun s-tail (n) (declare (no-compile)) (if (= n 0) 'done (s-tail (- n 1))))",
            &env,
        );
        eval_line(
            "(defun s-tail-cond (n) (declare (no-compile)) (if (= n 0) 'done (cond (t (s-tail-cond (- n 1))))))",
            &env,
        );
        assert_eq!(eval_line("(s-tail 1000000)", &env), "DONE");
        assert_eq!(eval_line("(s-tail-cond 1000000)", &env), "DONE");
    });
}

#[test]
fn the_error_text_names_pending_calls() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_line("(set-eval-depth-limit! 100)", &env);
        eval_line(
            "(defun s-txt (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s-txt (- n 1)))))",
            &env,
        );
        let out = eval_str("(s-txt 200)", &env).unwrap_err().to_string();
        assert!(
            out.contains("recursion limit exceeded (100 pending calls)"),
            "got: {out}"
        );
        assert!(!out.contains("eval frames"), "got: {out}");
    });
}

#[test]
fn a_refused_call_restores_its_dynamic_parameters() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        eval_all(
            "(set-eval-depth-limit! 100) (defdynamic *q* 7)
             (defun s-dyn (*q* n) (declare (no-compile)) (+ 1 (s-dyn (+ *q* 1) (- n 1))))",
            &env,
        )
        .unwrap();
        assert_eq!(eval_line("(errorset '(s-dyn 1 1))", &env), "()");
        assert_eq!(eval_line("*q*", &env), "7");
    });
}
