//! Redefining a typed function must take effect for every typed caller
//! (docs/typed-jit-design.md §3.4–3.5), whichever form defines it.
//!
//! `defun-typed` always redefined in place. `defun*` and HM firing under
//! `defun` used to register every (re)definition under a fresh registry id,
//! so callers compiled against the old id kept running the old body, and a
//! `declare-typed` forward reference was shadowed instead of filled in (the
//! callee then failed as "called before it was defined"). A redefinition that
//! no longer types left the old typed edition answering for typed callers.

mod test_helpers;

use lamedh::eval_line;
use test_helpers::env_with_stdlib;

fn run(src: &str) -> lamedh::Shared<lamedh::environment::Environment> {
    let e = env_with_stdlib();
    for form in src.split("\n\n") {
        if !form.trim().is_empty() {
            eval_line(form, &e);
        }
    }
    e
}

/// A callee large enough that the Core inliner (< 30 nodes) leaves a real
/// call, parameterised by the multiplier `k`.
fn big(head: &str, k: i64) -> String {
    format!(
        "({head} (let ((a (* n {k})) (b (+ n 7)) (c (- n 3))) \
         (if (> a b) (+ a (* b c) (* a c) (* b b) (* c c c)) \
         (- b (* a c) (* a a) (* c b) 11))))"
    )
}

#[test]
fn declare_typed_then_defun_star_mutual_recursion() {
    let e = run(r#"
(declare-typed (od int64) ((n int64)))

(defun* ev ((n int64)) int64 (if (= n 0) 0 (od (- n 1))))

(defun* od ((n int64)) int64 (if (= n 0) 1 (ev (- n 1))))
"#);
    assert_eq!(eval_line("(ev 10)", &e), "0");
    assert_eq!(eval_line("(ev 7)", &e), "1");
    assert_eq!(eval_line("(od 7)", &e), "0");
}

#[test]
fn declare_typed_then_inferred_defun_mutual_recursion() {
    let e = run(r#"
(declare-typed (od int64) ((n int64)))

(defun* ev (n) (if (= n 0) 0 (od (- n 1))))

(defun od (n) (if (= n 0) 1 (ev (- n 1))))
"#);
    assert_eq!(eval_line("(ev 10)", &e), "0");
    assert_eq!(eval_line("(od 9)", &e), "0");
}

#[test]
fn defun_star_redefinition_reaches_compiled_callers() {
    let e = run(&format!(
        "{}\n\n(defun* g ((n int64)) int64 (+ 1 (f n)))",
        big("defun* f ((n int64)) int64", 2)
    ));
    assert_eq!(eval_line("(g 10)", &e), "912");
    eval_line(&big("defun* f ((n int64)) int64", 3), &e);
    assert_eq!(eval_line("(f 10)", &e), "991");
    assert_eq!(eval_line("(g 10)", &e), "992");
}

#[test]
fn inferred_defun_redefinition_reaches_compiled_callers() {
    // Small callee (inlined into the caller) and big callee (a real call).
    let e = run("(defun f (n) (+ n 100))\n\n(defun g (n) (+ 1 (f n)))");
    assert_eq!(eval_line("(g 10)", &e), "111");
    eval_line("(defun f (n) (* n 1000))", &e);
    assert_eq!(eval_line("(g 10)", &e), "10001");

    let e = run(&format!(
        "{}\n\n(defun g (n) (+ 1 (f n)))",
        big("defun f (n)", 2)
    ));
    assert_eq!(eval_line("(g 10)", &e), "912");
    eval_line(&big("defun f (n)", 3), &e);
    assert_eq!(eval_line("(g 10)", &e), "992");
}

#[test]
fn signature_change_reaches_auto_typed_callers() {
    let e = run("(defun f (n) (+ n 100))\n\n(defun g (n) (+ 1 (f n)))");
    assert_eq!(eval_line("(g 10)", &e), "111");
    eval_line("(defun f (x) (+ x 0.5))", &e);
    assert_eq!(eval_line("(g 10.0)", &e), "11.5");
}

#[test]
fn untyped_redefinition_retires_the_typed_edition() {
    // Auto-typed caller: declines to its dynamic closure, which sees the
    // new (untyped) definition.
    let e = run("(defun f (n) (+ n 100))\n\n(defun g (n) (list (f n)))");
    assert_eq!(eval_line("(g 10)", &e), "(110)");
    eval_line("(defun f (n) (if (> n 0) 'pos 'neg))", &e);
    assert_eq!(eval_line("(f 10)", &e), "POS");
    assert_eq!(eval_line("(g 10)", &e), "(POS)");

    // Strict caller: errors naming the redefined callee rather than running
    // the old body; redefining the caller revives it.
    let e = run(&format!(
        "{}\n\n(defun* g ((n int64)) int64 (+ 1 (f n)))",
        big("defun* f ((n int64)) int64", 2)
    ));
    assert_eq!(eval_line("(g 10)", &e), "912");
    eval_line("(defun f (n) (if (> n 0) 'pos 'neg))", &e);
    let out = eval_line("(g 10)", &e);
    assert!(out.contains("stale") && out.contains('F'), "{out}");
    eval_line("(defun* g (n) (list (f n)))", &e);
    assert_eq!(eval_line("(g 10)", &e), "(POS)");
}

#[test]
fn rejected_typed_redefinition_falls_back_without_stale_callers() {
    // A `defun*` whose new body does not type becomes a plain lambda; the
    // auto-typed caller must see it.
    let e = run("(defun f (n) (+ n 100))\n\n(defun g (n) (list (f n)))");
    assert_eq!(eval_line("(g 1)", &e), "(101)");
    eval_line("(defun* f (n) (cons n n))", &e);
    assert_eq!(eval_line("(g 1)", &e), "((1 . 1))");
}

// ---------------------------------------------------------------------------
// Transitive callers of a changed callee (release review). An auto-typed
// caller dropped because its callee changed must not stay registered with its
// old signature: typed callers of *it*, and later definitions, would compile
// native calls to a body-less edition and fail after entry, where an
// auto-typed membrane can no longer fall back.
// ---------------------------------------------------------------------------

const CHAIN: &str = "(defun k1 () 5)\n\n(defun f (x) (+ x (k1)))\n\n(defun g (y) (* 2 (f y)))";

#[test]
fn signature_change_reaches_transitive_auto_typed_callers() {
    let e = run(CHAIN);
    assert_eq!(eval_line("(g 1)", &e), "12");
    eval_line("(defun k1 () 2.5)", &e);
    assert_eq!(eval_line("(f 1)", &e), "3.5");
    assert_eq!(eval_line("(g 1)", &e), "7.0");
    // The callers were re-analyzed against the new signature.
    assert_eq!(
        eval_line("(see-type 'g)", &e),
        "(TYPED (-> (FLOAT64) FLOAT64) COMPILED)"
    );
    // A definition made after the change calls the live `f`.
    eval_line("(defun h (y) (f y))", &e);
    assert_eq!(eval_line("(h 1)", &e), "3.5");
}

#[test]
fn untyped_redefinition_reaches_transitive_auto_typed_callers() {
    let e = run(CHAIN);
    assert_eq!(eval_line("(g 1)", &e), "12");
    eval_line("(defun k1 () (car (list 1 2)))", &e);
    assert_eq!(eval_line("(f 1)", &e), "2");
    assert_eq!(eval_line("(g 1)", &e), "4");
    eval_line("(defun h (y) (f y))", &e);
    assert_eq!(eval_line("(h 1)", &e), "2");
}

#[test]
fn rebinding_reaches_transitive_auto_typed_callers() {
    let e = run(CHAIN);
    assert_eq!(eval_line("(g 1)", &e), "12");
    eval_line("(setq k1 (lambda () 7))", &e);
    assert_eq!(eval_line("(f 1)", &e), "8");
    assert_eq!(eval_line("(g 1)", &e), "16");
    eval_line("(defun h (y) (g y))", &e);
    assert_eq!(eval_line("(h 1)", &e), "16");
}

#[test]
fn strict_caller_of_changed_callee_still_reports_stale() {
    // Strict callers keep the documented behaviour: they error naming the
    // changed callee until redefined.
    let e = run(&format!(
        "{}\n\n(defun* g ((n int64)) int64 (+ 1 (f n)))\n\n(defun* h ((n int64)) int64 (* 2 (g n)))",
        big("defun* f ((n int64)) int64", 2)
    ));
    assert_eq!(eval_line("(h 10)", &e), "1824");
    eval_line("(defun f (n) (if (> n 0) 'pos 'neg))", &e);
    let out = eval_line("(h 10)", &e);
    assert!(out.contains("stale") && out.contains('F'), "{out}");
    eval_line("(defun* g (n) (list (f n)))", &e);
    assert_eq!(eval_line("(g 10)", &e), "(POS)");
}
