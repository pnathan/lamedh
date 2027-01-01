//! `handler-case` with several clauses (#815): clauses are tried in order
//! and the first matching head runs; heads are `error`/`condition`/`t`
//! (match all), a record type name (brand match), or a protocol name (clean
//! instance, via the global `$condition-implements-p`); any other head
//! never matches and the original error propagates unchanged.
//!
//! Every program runs twice — at top level and inside a `defun` — and the
//! printed results (or propagated error text) must agree.

mod test_helpers;
use lamedh::{check, eval_all, eval_line};
use test_helpers::env_with_stdlib;

/// Evaluate SETUP, then PROGRAM at top level and again inside `(defun
/// $hc-probe () PROGRAM)`; return both printable strings.
fn both(setup: &str, program: &str) -> (String, String) {
    let env = env_with_stdlib();
    eval_all(setup, &env).expect("setup failed");
    let top = eval_line(program, &env);
    let defun_src = format!("(defun $hc-probe () {program})");
    let env2 = env_with_stdlib();
    eval_all(setup, &env2).expect("setup failed");
    eval_line(&defun_src, &env2);
    let in_defun = eval_line("($hc-probe)", &env2);
    (top, in_defun)
}

/// Assert the program gives the same error/result text at top level and in
/// a defun (the first line — the message — must match; backtrace frame names
/// legitimately name the defun), and return the top-level text.
fn same_both(setup: &str, program: &str) -> String {
    let (top, in_defun) = both(setup, program);
    fn first(s: &str) -> &str {
        s.split('\n').next().unwrap_or("")
    }
    assert_eq!(
        first(&top),
        first(&in_defun),
        "top-level and defun results differ: {top:?} vs {in_defun:?}"
    );
    top
}

const RECORDS: &str = "(require 'condensation)
(defrecord point (x int64) (y int64))
(defrecord condish (message string) (data string))";

#[test]
fn clauses_tried_in_order_first_match_runs() {
    let out = same_both(
        RECORDS,
        "(handler-case (error \"boom\")
           (point (p) 'point-clause)
           (error (e) 'error-clause)
           (t (e) 't-clause))",
    );
    assert_eq!(out, "ERROR-CLAUSE");
    let out = same_both(
        RECORDS,
        "(handler-case (error \"boom\")
           (t (e) 't-clause)
           (error (e) 'error-clause))",
    );
    assert_eq!(out, "T-CLAUSE");
}

#[test]
fn match_all_heads_error_condition_t() {
    for head in ["error", "condition", "t"] {
        let out = same_both(
            RECORDS,
            &format!("(handler-case (error \"x\") ({head} (e) (error-message e)))"),
        );
        assert_eq!(out, "\"x\"", "head {head}");
    }
}

#[test]
fn record_brand_head_matches_only_that_brand() {
    let out = same_both(
        RECORDS,
        "(handler-case (error (make-point 1 2)) (point (p) (record-ref p 'x)))",
    );
    assert_eq!(out, "1");
    // a record with the same field names as a condition is still matched by
    // brand, and an ordinary error is not a `point`
    let out = same_both(
        RECORDS,
        "(handler-case (error (make-condish \"m\" \"d\"))
           (condish (c) 'condish-brand) (error (e) 'not-a-condish))",
    );
    assert_eq!(out, "CONDISH-BRAND");
    let out = same_both(
        RECORDS,
        "(handler-case (error \"plain\") (point (p) 'point) (error (e) 'fell-through))",
    );
    assert_eq!(out, "FELL-THROUGH");
}

#[test]
fn protocol_head_matches_clean_instance() {
    let setup = format!(
        "{RECORDS}
(defprotocol show \"doc\")
(definstance show ((p point)) string \"pt\")"
    );
    let out = same_both(
        &setup,
        "(handler-case (error (make-point 7 8)) (show (c) 'show) (error (e) 'error-clause))",
    );
    assert_eq!(out, "SHOW");
    // an ordinary error condition has no `show` instance: falls through
    let out = same_both(
        &setup,
        "(handler-case (error \"plain\") (show (c) 'show) (error (e) 'error-clause))",
    );
    assert_eq!(out, "ERROR-CLAUSE");
}

#[test]
fn protocol_instance_added_after_definition_still_matches() {
    let setup = format!(
        "{RECORDS}
(defprotocol show \"doc\")
(defun $hc-late (c)
  (handler-case (error c) (show (x) 'late-show) (error (e) 'late-error)))
(defrecord late (v int64))
(definstance show ((l late)) string \"late\")"
    );
    let out = same_both(&setup, "($hc-late (make-late 1))");
    assert_eq!(out, "LATE-SHOW");
}

#[test]
fn record_named_error_does_not_change_match_all_rule() {
    let setup = format!(
        "{RECORDS}
(without-variable-lock (defrecord error (msg string)))"
    );
    let out = same_both(
        &setup,
        "(handler-case (error \"plain\") (error (e) 'error-head))",
    );
    assert_eq!(out, "ERROR-HEAD");
}

#[test]
fn unknown_head_never_matches_error_propagates_unchanged() {
    // native error (unbound variable) with only record heads: same text as
    // without the handler-case
    let env = env_with_stdlib();
    eval_line(RECORDS, &env);
    let plain = eval_line("no-such-variable-xyz", &env);
    let wrapped = eval_line(
        "(handler-case no-such-variable-xyz (point (p) 'caught))",
        &env,
    );
    assert_eq!(plain, wrapped);
    assert!(plain.contains("unbound variable"), "got: {plain}");

    // signalled error with only record heads: value and message unchanged
    let out = same_both(
        RECORDS,
        "(handler-case (error \"gone\" 42) (point (p) 'caught))",
    );
    assert_eq!(out, "Error: gone");
    // ...and a native error stays native (Generic), not a Signaled value:
    // errorset still sees it as a failure returning ()
    let out = same_both(
        RECORDS,
        "(errorset '(handler-case no-such-variable-xyz (point (p) 'caught)))",
    );
    assert_eq!(out, "()");
}

#[test]
fn inner_handler_case_fall_through_to_outer() {
    let out = same_both(
        RECORDS,
        "(handler-case
           (handler-case (error (make-point 1 2)) (error (e) 'inner))
           (point (p) 'outer-point)
           (error (e) 'outer-error))",
    );
    // inner catches everything with `error`, so the outer never sees it
    assert_eq!(out, "INNER");
    let out = same_both(
        RECORDS,
        "(handler-case
           (handler-case (error (make-point 1 2)) (condish (c) 'inner-condish))
           (point (p) (list 'outer (record-ref p 'y)))
           (error (e) 'outer-error))",
    );
    assert_eq!(out, "(OUTER 2)");
}

#[test]
fn unwind_protect_cleanup_runs_once_through_clauses() {
    let out = same_both(
        RECORDS,
        "(let ((log nil))
           (handler-case
             (unwind-protect (error (make-point 3 4))
               (setq log (cons 'cleaned log)))
             (point (p) (cons (record-ref p 'x) log))
             (error (e) 'error-clause)))",
    );
    assert_eq!(out, "(3 CLEANED)");
}

#[test]
fn throw_and_return_from_pass_through_several_clauses() {
    let out = same_both(
        RECORDS,
        "(catch 'tag
           (handler-case (throw 'tag 'thrown)
             (point (p) 'point) (error (e) 'error) (t (x) 't)))",
    );
    assert_eq!(out, "THROWN");
    let out = same_both(
        RECORDS,
        "(block outer
           (handler-case (return-from outer 'returned)
             (point (p) 'point) (error (e) 'error) (t (x) 't)))",
    );
    assert_eq!(out, "RETURNED");
}

#[test]
fn error_inside_chosen_handler_not_caught_by_other_clauses() {
    let out = same_both(
        RECORDS,
        "(handler-case
           (handler-case (error \"first\")
             (error (e) (error \"second\")))
           (point (p) 'point)
           (error (e) (list 'outer (error-message e))))",
    );
    assert_eq!(out, "(OUTER \"second\")");
}

#[test]
fn errorset_around_handler_case() {
    let out = same_both(
        RECORDS,
        "(errorset '(handler-case (error \"x\") (point (p) 'p) (error (e) 'caught)))",
    );
    assert_eq!(out, "(CAUGHT)");
    let out = same_both(
        RECORDS,
        "(errorset '(handler-case (error \"x\") (point (p) 'p)))",
    );
    assert_eq!(out, "()");
}

#[test]
fn last_backtrace_after_caught_and_passed_on_error() {
    // caught: the handler can read the backtrace of the signalled error
    let setup = format!("{RECORDS}\n(defun $hc-boom () (car 5))");
    let out = same_both(
        &setup,
        "(progn
           (handler-case ($hc-boom) (error (e) 'caught))
           (if (consp (last-backtrace)) 'has-trace 'no-trace))",
    );
    assert_eq!(out, "HAS-TRACE");
    // passed on: no capture happened inside the handler-case, and the
    // passed-on error's text equals the unwrapped one
    let env = env_with_stdlib();
    eval_all(RECORDS, &env).unwrap();
    eval_line("(defun $hc-boom2 () (car 5))", &env);
    let plain = eval_line("($hc-boom2)", &env);
    let wrapped = eval_line("(handler-case ($hc-boom2) (point (p) 'p))", &env);
    assert_eq!(plain, wrapped);
}

#[test]
fn restart_case_and_handler_bind_around_it_unchanged() {
    let out = same_both(
        RECORDS,
        "(restart-case
           (handler-case (error \"boom\")
             (point (p) 'point)
             (error (e) (invoke-restart 'use-value 'recovered)))
           (use-value (v) v))",
    );
    assert_eq!(out, "RECOVERED");
    let out = same_both(
        RECORDS,
        "(handler-case
           (handler-bind ((error (lambda (e) nil)))   ; declines
             (error \"still propagates\"))
           (error (e) (list 'outer-saw (error-message e))))",
    );
    assert_eq!(out, "(OUTER-SAW \"still propagates\")");
}

#[test]
fn error_of_record_signals_the_record_itself() {
    let out = same_both(
        RECORDS,
        "(handler-case (error (make-point 9 8))
           (point (p) (list (error-p p) (error-message p) (error-data p))))",
    );
    assert_eq!(out, "(() \"#S(POINT 9 8)\" #S(POINT 9 8))");
    // uncaught: readable message at top level
    let env = env_with_stdlib();
    eval_all(RECORDS, &env).unwrap();
    let out = eval_line("(error (make-point 9 8))", &env);
    assert_eq!(out, "Error: #S(POINT 9 8)");
}

#[test]
fn malformed_clause_timing_matches_one_clause_rule() {
    // The form's own arity is checked before EXPR runs; a clause's inner
    // shape only when an error was signalled and the scan reaches it.
    let out = same_both(RECORDS, "(handler-case 1 (bad))");
    assert_eq!(out, "1");
    let env = env_with_stdlib();
    let out = eval_line("(handler-case (progn 'ran (error \"x\")) (bad))", &env);
    assert!(
        out.contains("handler-case clause must be (head (var) body...)"),
        "got: {out}"
    );
    let out = eval_line("(handler-case 1)", &env);
    assert!(
        out.contains("handler-case takes an expression and one or more"),
        "got: {out}"
    );
}

#[test]
fn check_rs_loops_over_clauses() {
    let env = env_with_stdlib();
    let src = "(handler-case 1 (error (e) (unbound-one-xyz)) (error (f) (unbound-two-xyz)))";
    let findings = check::check_sources_in(&env, &[("test.lisp".to_string(), src.to_string())]);
    let text: Vec<String> = findings.iter().map(|f| f.to_human()).collect();
    assert!(
        text.iter().any(|t| t.contains("UNBOUND-ONE-XYZ")),
        "findings: {text:?}"
    );
    assert!(
        text.iter().any(|t| t.contains("UNBOUND-TWO-XYZ")),
        "findings: {text:?}"
    );
}

#[test]
fn hm_check_loops_over_clauses() {
    let env = env_with_stdlib();
    // 46-hm-check elaborates every clause of a multi-clause handler-case
    // without a shape error.
    let out = eval_line(
        "(if (consp (hm-check-expr '(handler-case 1 (error (e) e) (error (f) f)))) 'ok 'err)",
        &env,
    );
    assert_eq!(out, "OK");
}

/// An instance for a variant counts for its constructors, as in dispatch.
#[test]
fn protocol_head_matches_a_variant_instance() {
    let out = same_both(
        "(require 'variants)
         (defvariant shape (circle (r int64)) (rect (w int64)))
         (defprotocol show \"d\")
         (definstance show ((s shape)) string (concat \"s\" \"h\"))",
        "(list (handler-case (error (circle 1)) (show (p) (show p)) (error (e) 'fell))
               (handler-case (error \"x\") (show (p) (show p)) (error (e) 'fell)))",
    );
    assert_eq!(out, "(\"sh\" FELL)");
}

/// A module that defines `error` or `condition` keeps the heads that match
/// everything, and qualifies the names of its own record types.
#[test]
fn match_all_heads_in_a_module_that_defines_the_name() {
    let env = env_with_stdlib();
    eval_all(
        "(require 'modules)
         (require 'condensation)
         (with-module m
           (defun condition () 1)
           (defrecord pt (x int64))
           (defmacro guard (form) `(handler-case ,form (condition (e) (condition))))
           (defun f () (handler-case (car 5) (condition (e) (condition))))
           (defun g () (handler-case (error (make-pt 7)) (pt (p) (pt-x p)) (condition (e) 'c)))
           (defun h () (guard (car 5))))",
        &env,
    )
    .unwrap();
    assert_eq!(eval_line("(list (m:f) (m:g) (m:h))", &env), "(1 7 1)");
}

/// A protocol test that signals an error is no match and leaves no trace.
#[test]
fn a_failing_protocol_test_does_not_disturb_the_error() {
    let env = env_with_stdlib();
    eval_all(RECORDS, &env).unwrap();
    eval_all(
        "(defprotocol show \"doc\")
         (defun $hc-inner-frame () (error \"the original\"))
         (defun $hc-bad (c h) (car 5))
         (without-variable-lock (def $condition-implements-p $hc-bad))",
        &env,
    )
    .unwrap();
    let plain = eval_line("($hc-inner-frame)", &env);
    let wrapped = eval_line("(handler-case ($hc-inner-frame) (show (c) 'show))", &env);
    assert_eq!(plain, wrapped);
    assert_eq!(
        eval_line(
            "(let (($condition-implements-p (lambda (c h) t)))
               (handler-case ($hc-inner-frame) (show (c) 'local) (error (e) 'error-clause)))",
            &env
        ),
        "ERROR-CLAUSE"
    );
}

/// Running out of fuel in the protocol test is still running out of fuel.
#[test]
fn fuel_exhaustion_in_a_protocol_test_leaves_the_handler_case() {
    let env = env_with_stdlib();
    eval_all(
        "(defprotocol show \"doc\")
         (defun $hc-spin (c h) (while t nil))
         (without-variable-lock (def $condition-implements-p $hc-spin))",
        &env,
    )
    .unwrap();
    let out = eval_line(
        "(with-fuel 100000 (handler-case (error \"x\") (show (c) 'show) (error (e) 'caught)))",
        &env,
    );
    assert!(out.contains("fuel"), "{out}");
}
