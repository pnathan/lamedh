//! #789: `let` binds in parallel (KERNEL.md Part VI), in compiled code as in
//! the interpreter. The typed elaborator used to bind it like `let*`, so an
//! init that read a name rebound earlier in the same `let` saw the new value.
//!
//! Differential: each body runs as a compiled `defun-typed` and as the same body in
//! a plain `lambda`, which is never compiled, and both must equal the expected
//! value.

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};
use test_helpers::env_with_stdlib;

fn assert_compiled(env: &Shared<Environment>, name: &str) {
    let see = eval_line(&format!("(see-type '{name})"), env);
    assert!(see.contains("COMPILED"), "{name} did not compile: {see}");
}

/// (name, params, body, args, expected)
const CASES: &[(&str, &str, &str, &str, &str)] = &[
    // The swap: each init reads the name the other one rebinds.
    (
        "lp-swap",
        "(a b)",
        "(let ((a b) (b a)) (- a b))",
        "3 5",
        "2",
    ),
    (
        "lp-rotate",
        "(a b c)",
        "(let ((a b) (b c) (c a)) (+ (* 100 a) (+ (* 10 b) c)))",
        "1 2 3",
        "231",
    ),
    // The rebound name is read inside a larger init, and through a nested let.
    (
        "lp-nested-init",
        "(a b)",
        "(let ((a (+ b 1)) (b (let ((b (* a 10)) (a b)) (+ a b)))) (- (* 1000 a) b))",
        "3 5",
        "5965",
    ),
    // `let*` stays sequential, alone and inside a parallel init.
    (
        "lp-star",
        "(a b)",
        "(let* ((a b) (b a)) (- a b))",
        "3 5",
        "0",
    ),
    (
        "lp-star-in-init",
        "(a b)",
        "(let ((a b) (b (let* ((a (+ a 1)) (b (* a 2))) b))) (+ (* 100 a) b))",
        "3 5",
        "508",
    ),
    // A `setq` in an init writes the outer variable, not the hidden sibling.
    (
        "lp-setq-in-init",
        "(a b)",
        "(let ((r (let ((a b) (b (progn (setq a 7) a))) (+ (* 10 a) b)))) (+ (* 100 a) r))",
        "3 5",
        "757",
    ),
    // Inits that need temporaries must not overwrite an earlier binding.
    (
        "lp-temps",
        "(a b)",
        "(let ((a (abs b)) (b (max (abs a) (abs (- a b)) 1))) (+ (* 100 a) b))",
        "-3 -5",
        "503",
    ),
    // Simultaneous update inside loops.
    (
        "lp-dotimes",
        "(a b)",
        "(let ((s 0)) (dotimes (i 4) (let ((a b) (b a) (i (+ a i))) \
         (setq s (+ (* 3 s) (+ (- a b) i))))) s)",
        "3 5",
        "218",
    ),
    // Loop bounds are read in the scope outside the loop variable.
    (
        "lp-for-bounds",
        "(i n)",
        "(let ((s 0)) (for (i (abs i) (+ i n) (max i 1)) (setq s (+ (* 10 s) i))) s)",
        "2 4",
        "246",
    ),
    // A `let` whose value is discarded goes through statement mode.
    (
        "lp-stmt",
        "(a b)",
        "(let ((s 0)) (progn (let ((a b) (b a)) (when (> a b) (setq s (- a b)))) s))",
        "3 5",
        "2",
    ),
];

#[test]
fn compiled_let_agrees_with_the_interpreter() {
    let env = env_with_stdlib();
    for (name, params, body, args, want) in CASES {
        // Annotated, so that no case is left polymorphic (and uncompiled).
        let typed = params
            .trim_matches(['(', ')'])
            .split(' ')
            .map(|p| format!("({p} int64)"))
            .collect::<Vec<_>>()
            .join(" ");
        eval_line(
            &format!("(defun-typed ({name} int64) ({typed}) {body})"),
            &env,
        );
        assert_compiled(&env, name);
        let interpreted = eval_line(&format!("((lambda {params} {body}) {args})"), &env);
        let compiled = eval_line(&format!("({name} {args})"), &env);
        assert_eq!(&interpreted, want, "{name}: interpreted");
        assert_eq!(&compiled, want, "{name}: compiled");
    }
}

#[test]
fn issue_789_reproductions() {
    let env = env_with_stdlib();
    let body = "(if (= n 0) (+ a 0) (let ((a b) (b (+ a b))) (STEP a b (- n 1))))";
    eval_line(
        &format!(
            "(defun lp-step2 (a b n) {})",
            body.replace("STEP", "lp-step2")
        ),
        &env,
    );
    assert_compiled(&env, "lp-step2");
    eval_line(
        &format!(
            "(def lp-step2-i (lambda (a b n) {}))",
            body.replace("STEP", "lp-step2-i")
        ),
        &env,
    );
    assert_eq!(eval_line("(lp-step2-i 0 1 10)", &env), "55");
    assert_eq!(eval_line("(lp-step2 0 1 10)", &env), "55");

    // `let-typed` is sequential, like `let*`.
    for (head, want) in [("let", "2"), ("let-typed", "0"), ("let*", "0")] {
        eval_line(
            &format!(
                "(defun-typed (lp-swap-t int64) ((a int64) (b int64)) ({head} ((a b) (b a)) (- a b)))"
            ),
            &env,
        );
        assert_eq!(eval_line("(lp-swap-t 3 5)", &env), want, "{head}");
    }
}

/// The types follow the scoping too: an init has the type of the *outer*
/// variable, in the native checker and in the portable one.
#[test]
fn checkers_type_let_inits_in_the_outer_scope() {
    let env = env_with_stdlib();
    let body = "(let ((x 1) (y x)) (+ y 1))";
    eval_line(&format!("(defun lp-h1 (x) {body})"), &env);
    for see in [
        "(see-type 'lp-h1)".to_string(),
        format!("(hm-check-lambda '(x) '({body}))"),
    ] {
        let out = eval_line(&see, &env);
        assert!(out.contains("(-> (INT64) INT64)"), "{see}: {out}");
    }
    let string_outer =
        |inner: &str| eval_line(&format!("(hm-check-expr '(let ((x \"s\")) {inner}))"), &env);
    assert_eq!(string_outer("(let ((x 1) (y x)) y)"), "(CHECKED STRING)");
    assert_eq!(string_outer("(let* ((x 1) (y x)) y)"), "(CHECKED INT64)");

    // Well typed only in parallel: `(+ a 1)` needs the outer int64 `a`.
    let mixed = "(let ((a (+ b 0.5)) (b (+ a 1))) (if (= b 4) a 0.0))";
    let sig = "(-> (INT64 FLOAT64) FLOAT64)";
    eval_line(&format!("(def lp-mixed-i (lambda (a b) {mixed}))"), &env);
    let gate = eval_line("(hm-compile-verdict 'lp-mixed-i)", &env);
    assert!(gate.contains(sig), "{gate}");
    eval_line(&format!("(defun lp-mixed (a b) {mixed})"), &env);
    assert_compiled(&env, "lp-mixed");
    let see = eval_line("(see-type 'lp-mixed)", &env);
    assert!(see.contains(sig), "{see}");
    assert_eq!(eval_line("(lp-mixed-i 3 1.5)", &env), "2.0");
    assert_eq!(eval_line("(lp-mixed 3 1.5)", &env), "2.0");
}

/// The typed island freezes a body and installs it in the kernel.
#[test]
fn island_keeps_let_parallel() {
    let env = env_with_stdlib();
    eval_line(
        "(def lp-isl (lambda (a b) (let ((a b) (b a)) (- (* 2 a) b))))",
        &env,
    );
    assert_eq!(eval_line("(lp-isl 3 5)", &env), "7");
    let out = eval_line("(island-install! (typed-island '(lp-isl)))", &env);
    assert!(out.contains("AGREE"), "{out}");
    assert_eq!(eval_line("(lp-isl 3 5)", &env), "7");
}
