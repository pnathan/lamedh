//! Differential tests for compiled `AND`, `OR` and `LET*` (closure IR) and
//! for the macro `VARIANT-CASE` (#687).
//!
//! The reference ("old path") for the IR forms is the tree-walker: a form
//! evaluated at toplevel is stepped by `eval_step`, while the same form
//! inside a lambda body is compiled to `Code` and run by `exec_step`. Every
//! case runs both ways, in fresh worlds, and the value (or error message)
//! plus a side-effect log must agree exactly. The reference for
//! `variant-case` is the original operative, kept as `$variant-case-dynamic`.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_str, printer, with_large_stack};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

/// Run `setup` then `expr` in a fresh world; the result is the printed value
/// or the error message, followed by the printed side-effect log `LG`.
fn run(setup: &str, expr: &str) -> String {
    let e = env();
    eval_str("(setq lg nil)", &e).unwrap();
    if !setup.is_empty() {
        eval_str(setup, &e).unwrap_or_else(|err| panic!("setup failed: {err}"));
    }
    let r = match eval_str(expr, &e) {
        Ok(v) => printer::print(&v),
        Err(err) => format!("ERROR: {err}"),
    };
    let log = printer::print(&eval_str("lg", &e).unwrap());
    format!("{r} / log {log}")
}

/// Assert the tree-walked and compiled evaluations of `expr` agree, and
/// that the compiled one really is compiled (the wrapper is a lambda body).
fn same(setup: &str, expr: &str) -> String {
    let walked = run(setup, expr);
    let compiled = run(setup, &format!("(funcall (lambda () {expr}))"));
    assert_eq!(
        walked, compiled,
        "tree-walker vs compiled differ for {expr}"
    );
    compiled
}

const NOTE: &str = "(defun note (x) (setq lg (cons x lg)) x)";

#[test]
fn and_or_values_and_short_circuit_match_the_tree_walker() {
    with_large_stack(|| {
        for expr in [
            "(and)",
            "(or)",
            "(and (note 1))",
            "(or (note 1))",
            "(and (note 1) (note 2) (note 3))",
            "(and (note 1) (note nil) (note 3))",
            "(and (note nil) (error \"unreached\"))",
            "(or (note nil) (note 2) (note 3))",
            "(or (note nil) (note nil))",
            "(or (note 1) (error \"unreached\"))",
            "(and (note 1) (error \"boom\") (note 3))",
            "(or (note nil) (error \"boom\") (note 3))",
            "(and 1 . 2)",
            "(or nil . 2)",
            "(and (or nil (note 'a)) (and (note 'b) (or (note nil) 7)))",
            "(list (and 1 2) (or nil 3) (and nil) (or 4))",
            "(and 'x \"s\" #\\c 1.5)",
        ] {
            same(NOTE, expr);
        }
        assert_eq!(same(NOTE, "(and)"), "T / log ()");
        assert_eq!(
            same(NOTE, "(and (note 1) (note nil) (note 3))"),
            "() / log (() 1)"
        );
    });
}

#[test]
fn let_star_matches_the_tree_walker() {
    with_large_stack(|| {
        let setup = "(progn (defun note (x) (setq lg (cons x lg)) x) (setq y 100) (setq zz 0))";
        for expr in [
            "(let* () 1)",
            "(let* ((a 1)) a)",
            "(let* ((a (note 1)) (b (note (+ a 1))) (c (note (* b 10)))) (list a b c))",
            // Shadowing an outer variable: the init before the binder sees
            // the OUTER value, inits after it see the new one.
            "(let* ((a y) (y 2) (b y)) (list a y b))",
            // Duplicate binders: map path, later wins, sees earlier.
            "(let* ((x 1) (x (+ x 1)) (x (* x 10))) x)",
            // A closure made by an earlier init captures the frame, so it
            // sees a later binder once that binder is bound.
            "(let* ((f (lambda () y)) (y 2)) (funcall f))",
            "(let* ((a 1) (g (lambda () (+ a b))) (b 10)) (funcall g))",
            // SETQ of a not-yet-bound binder from an init updates the outer
            // variable; the binder then shadows it.
            "(let* ((a (progn (setq zz 7) 1)) (zz 3)) (list a zz))",
            "(list (let* ((a (progn (setq y 5) 1)) (y 3)) (list a y)) y)",
            // DEF inside an init on a later binder's name.
            "(let* ((a (progn (eval '(def q 9)) 1)) (q (+ a 1))) q)",
            // Body sequencing and setq of a binder.
            "(let* ((a 1) (b 2)) (setq a (+ a b)) (note a) (list a b))",
            // Errors: in an init (later inits do not run), malformed forms,
            // unbindable binders, missing body.
            "(let* ((a (note 1)) (b (error \"boom\")) (c (note 3))) c)",
            "(let* ((a (note 1)) (t 2)) a)",
            "(let* ((a (note 1)) (:k 2)) a)",
            "(let* ((a 1 2)) a)",
            "(let* ((a (note 1)) (5 2)) a)",
            "(let* ((a 1)))",
            "(let* ((a 1)) . 2)",
            "(let* a 1)",
            // Nesting with LET and lambdas, depth addressing across frames.
            "(let ((p 1)) (let* ((q (+ p 1)) (r (let* ((s (+ p q))) (* s 2)))) (list p q r)))",
            "(let* ((a 1)) (let* ((b (+ a 1))) (let* ((c (+ a b))) (list a b c))))",
            "(funcall (lambda (n) (let* ((m (+ n 1)) (k (funcall (lambda () (* m n))))) (list n m k))) 4)",
            "(let* ((xs (list 1 2 3)) (n (length xs)) (s (apply #'+ xs))) (/ s n))",
        ] {
            same(setup, expr);
        }
        assert_eq!(
            same(setup, "(let* ((a y) (y 2) (b y)) (list a y b))"),
            "(100 2 2) / log ()"
        );
        assert_eq!(
            same(setup, "(let* ((f (lambda () y)) (y 2)) (funcall f))"),
            "2 / log ()"
        );
    });
}

#[test]
fn let_star_inside_a_function_shadowing_a_parameter() {
    with_large_stack(|| {
        // The outer Y is a slot-addressed parameter: a closure made before
        // the inner binder must still resolve Y through the let* frame.
        let e = env();
        eval_str(
            "(defun ls-shadow (y) (let* ((f (lambda () y)) (y 2)) (list (funcall f) y)))",
            &e,
        )
        .unwrap();
        assert_eq!(
            printer::print(&eval_str("(ls-shadow 10)", &e).unwrap()),
            "(2 2)"
        );
        eval_str(
            "(defun ls-before (y) (let* ((a y) (y (+ y 1)) (b y)) (list a y b)))",
            &e,
        )
        .unwrap();
        assert_eq!(
            printer::print(&eval_str("(ls-before 10)", &e).unwrap()),
            "(10 11 11)"
        );
    });
}

#[test]
fn dynamic_binders_keep_the_tree_walker_path() {
    with_large_stack(|| {
        let setup = "(progn (defvar *dv* 1) (defun read-dv () *dv*))";
        for expr in [
            "(let* ((*dv* 2) (a (read-dv))) (list a (read-dv)))",
            "(list (let* ((a 5) (*dv* (+ a 1))) (read-dv)) *dv*)",
            "(and (let* ((*dv* 9)) (read-dv)) *dv*)",
        ] {
            same(setup, expr);
        }
        assert_eq!(
            same(setup, "(let* ((*dv* 2) (a (read-dv))) (list a (read-dv)))"),
            "(2 2) / log ()"
        );
    });
}

#[test]
fn tail_calls_through_let_star_stay_constant_space() {
    with_large_stack(|| {
        let e = env();
        eval_str(
            "(defun ls-loop (n acc) (if (= n 0) acc (let* ((m (- n 1)) (a2 (+ acc 1))) (ls-loop m a2))))",
            &e,
        )
        .unwrap();
        assert_eq!(
            printer::print(&eval_str("(ls-loop 200000 0)", &e).unwrap()),
            "200000"
        );
    });
}

#[test]
fn fuel_still_bounds_compiled_and_or_let_star() {
    with_large_stack(|| {
        let e = env();
        eval_str(
            "(defun spin (n) (let* ((k n)) (and t (or nil (spin (+ k 1))))))",
            &e,
        )
        .unwrap();
        let r = eval_str("(with-fuel 5000 (spin 0))", &e);
        let msg = match r {
            Ok(v) => printer::print(&v),
            Err(err) => format!("{err}"),
        };
        assert!(msg.to_lowercase().contains("fuel"), "got {msg}");
    });
}

// ─── variant-case (#687) ────────────────────────────────────────────────────

const SHAPES: &str = "(progn
  (defun note (x) (setq lg (cons x lg)) x)
  (defvariant shape (circle (r int64)) (rect (w int64) (h int64)) (dot)))";

/// Run `(variant-case …)` and `($variant-case-dynamic …)` on the same
/// operands and require identical value/error and side-effect logs, both at
/// toplevel and inside a compiled body.
fn same_vc(setup: &str, operands: &str) -> String {
    let new = format!("(variant-case {operands})");
    let old = format!("($variant-case-dynamic {operands})");
    let n = run(setup, &new);
    let o = run(setup, &old);
    assert_eq!(
        n, o,
        "variant-case macro vs operative differ for {operands}"
    );
    let nc = run(setup, &format!("(funcall (lambda () {new}))"));
    assert_eq!(nc, o, "compiled variant-case differs for {operands}");
    n
}

#[test]
fn variant_case_macro_matches_the_operative() {
    with_large_stack(|| {
        for ops in [
            "(note (circle 3)) (circle (r) (* r r)) (rect (w h) (* w h)) (dot () 0)",
            "(note (rect 2 5)) (circle (r) (* r r)) (rect (w h) (* w h)) (dot () 0)",
            "(dot) (circle (r) r) (rect (w h) w) (dot () (note 'dot) 'd)",
            "(rect 2 5) (circle (r) r) (else (note 'else) 'other)",
            "(rect 2 5) (else) (circle (r) r)",
            "(circle 1) (circle (r) (note r) (note (+ r 1)))",
            // Non-exhaustive: error after the scrutinee ran.
            "(note (circle 3)) (circle (r) r) (rect (w h) w)",
            // Wrong field count, on the matching clause only.
            "(circle 3) (circle (a b) a) (rect (w h) w) (dot () 0)",
            "(rect 1 2) (circle (a b) a) (rect (w h) w) (dot () 0)",
            // No matching clause (exhaustiveness passes vacuously: no
            // constructor clause belongs to a variant).
            "(circle 3) (nosuch (x) x)",
            // Duplicate clause: first wins.
            "(circle 3) (circle (r) 'first) (circle (r) 'second) (rect (w h) w) (dot () 0)",
            // Empty body on the matching clause (LET error), and on else.
            "(circle 3) (circle (r)) (else 1)",
            "(circle 3) (rect (w h) w) (else)",
            // Malformed clauses: the macro defers to the operative.
            "(circle 3) circle",
            "(circle 3) (circle r r) (else 0)",
            "(circle 3) (circle (r . s) r) (else 0)",
            // Scrutinee errors first.
            "(error \"scrutinee\") (circle (r) r) (else 0)",
            // Options and results.
            "(some 4) (some (v) (+ v 1)) (none () 0)",
            "(none) (some (v) (+ v 1)) (none () 0)",
            "(err \"bad\") (ok (v) v) (err (m) (concat \"e:\" m))",
        ] {
            same_vc(SHAPES, ops);
        }
        assert_eq!(
            same_vc(
                SHAPES,
                "(note (rect 2 5)) (circle (r) (* r r)) (rect (w h) (* w h)) (dot () 0)"
            ),
            "10 / log (#S(RECT 2 5))"
        );
    });
}

#[test]
fn variant_case_expansion_revalidates_after_redefinition() {
    with_large_stack(|| {
        let e = env();
        eval_str("(defvariant tri (ta) (tb))", &e).unwrap();
        eval_str(
            "(defun tri-name (x) (variant-case x (ta () 'a) (tb () 'b)))",
            &e,
        )
        .unwrap();
        // Warm the call site's expansion cache while exhaustive.
        assert_eq!(
            printer::print(&eval_str("(tri-name (ta))", &e).unwrap()),
            "A"
        );
        // Add a constructor: the cached expansion must now report the case
        // as non-exhaustive, as the operative did on every call.
        eval_str("(defvariant tri (ta) (tb) (tc))", &e).unwrap();
        let msg = match eval_str("(tri-name (ta))", &e) {
            Ok(v) => printer::print(&v),
            Err(err) => format!("{err}"),
        };
        assert!(
            msg.contains("not exhaustive") && msg.contains("TC"),
            "got {msg}"
        );
        // Back to two constructors: exhaustive again.
        eval_str("(defvariant tri (ta) (tb))", &e).unwrap();
        assert_eq!(
            printer::print(&eval_str("(tri-name (tb))", &e).unwrap()),
            "B"
        );
    });
}

#[test]
fn variant_case_expanded_before_its_variant_exists() {
    with_large_stack(|| {
        let e = env();
        // Expansion sees no variant (vacuous check); defining one later
        // must make the cached site check against it.
        eval_str("(defun late (x) (variant-case x (la (v) v)))", &e).unwrap();
        let first = eval_str("(late 5)", &e).map(|v| printer::print(&v));
        assert!(first.is_err());
        eval_str("(defvariant lv (la (v int64)) (lb))", &e).unwrap();
        let msg = match eval_str("(late (la 1))", &e) {
            Ok(v) => printer::print(&v),
            Err(err) => format!("{err}"),
        };
        assert!(
            msg.contains("not exhaustive") && msg.contains("LB"),
            "got {msg}"
        );
    });
}

#[test]
fn variant_case_bodies_are_tail_positions_now() {
    with_large_stack(|| {
        let e = env();
        eval_str(
            "(defun count-down (o n) (variant-case o (some (v) (if (= n 0) v (count-down o (- n 1)))) (none () 0)))",
            &e,
        )
        .unwrap();
        assert_eq!(
            printer::print(&eval_str("(count-down (some 7) 200000)", &e).unwrap()),
            "7"
        );
    });
}
