//! Stack traces on runtime errors: named frames are recorded pay-on-error
//! (success truncates them away), tail calls collapse into one frame (TCO
//! semantics), catchers (ERRORSET / HANDLER-CASE / the toplevel formatter)
//! consume the frames into LAST-BACKTRACE.

mod test_helpers;

use lamedh::eval_line;
use test_helpers::env_with_stdlib;

#[test]
fn toplevel_errors_carry_the_non_tail_chain() {
    let e = env_with_stdlib();
    eval_line("(defun inner (x) (error \"boom\"))", &e);
    eval_line("(defun middle (x) (+ 1 (inner x)))", &e);
    eval_line("(defun outer () (* 2 (middle 41)))", &e);
    let out = eval_line("(outer)", &e);
    assert_eq!(
        out,
        "Error: boom\n  in: INNER \u{2190} MIDDLE \u{2190} OUTER"
    );
}

#[test]
fn tail_calls_collapse_into_one_frame() {
    let e = env_with_stdlib();
    // 100k tail-recursive frames are ONE trace entry, like Scheme.
    eval_line("(defun f (n) (if (< n 1) (car 5) (f (- n 1))))", &e);
    let out = eval_line("(f 100000)", &e);
    assert_eq!(out, "Error: CAR: expected a list, got 5\n  in: F");
}

#[test]
fn direct_toplevel_errors_format_unchanged() {
    let e = env_with_stdlib();
    // No named frames -> exactly the old single-line format.
    assert_eq!(
        eval_line("(car 5)", &e),
        "Error: CAR: expected a list, got 5"
    );
    assert_eq!(
        eval_line("nosuchvar", &e),
        "Error: unbound variable: NOSUCHVAR"
    );
}

#[test]
fn handlers_read_last_backtrace() {
    let e = env_with_stdlib();
    eval_line("(defun deep () (car 5))", &e);
    eval_line("(defun outer () (+ 1 (deep)))", &e);
    assert_eq!(
        eval_line("(handler-case (outer) (error (er) (last-backtrace)))", &e),
        "(DEEP OUTER)"
    );
    // errorset consumes the frames the same way.
    eval_line("(errorset '(outer))", &e);
    assert_eq!(eval_line("(last-backtrace)", &e), "(DEEP OUTER)");
}

#[test]
fn a_caught_error_leaves_no_stale_frames() {
    let e = env_with_stdlib();
    eval_line("(defun deep () (car 5))", &e);
    eval_line("(errorset '(deep))", &e);
    // A subsequent, DIRECT toplevel error must not inherit DEEP's frames.
    assert_eq!(
        eval_line("(car 5)", &e),
        "Error: CAR: expected a list, got 5"
    );
}

#[test]
fn control_flow_unwinds_do_not_corrupt_traces() {
    let e = env_with_stdlib();
    // THROW through named frames, caught: later errors trace correctly.
    eval_line("(defun thrower () (throw 'tag 42))", &e);
    assert_eq!(eval_line("(catch 'tag (+ 1 (thrower)))", &e), "42");
    eval_line("(defun deep () (car 5))", &e);
    let out = eval_line("(+ 1 (deep))", &e);
    assert_eq!(out, "Error: CAR: expected a list, got 5\n  in: DEEP");
}

#[test]
fn runs_of_identical_frames_collapse_with_a_count() {
    // Issue #520: non-tail recursion prints `R (×6)`, not `R ← R ← …`.
    let e = env_with_stdlib();
    eval_line(
        "(defun r (n) (if (= n 0) (error \"boom\") (+ 1 (r (- n 1)))))",
        &e,
    );
    eval_line("(defun top () (* 2 (r 5)))", &e);
    assert_eq!(
        eval_line("(top)", &e),
        "Error: boom\n  in: R (\u{d7}6) \u{2190} TOP"
    );
    // LAST-BACKTRACE stays one symbol per frame.
    assert_eq!(
        eval_line("(handler-case (top) (error (er) (last-backtrace)))", &e),
        "(R R R R R R TOP)"
    );
}

#[test]
fn collapsed_counts_span_the_whole_recursion() {
    // The count is the real depth, not capped at the 64 LAST-BACKTRACE keeps.
    let e = env_with_stdlib();
    eval_line(
        "(defun r (n) (if (= n 0) (error \"boom\") (+ 1 (r (- n 1)))))",
        &e,
    );
    assert_eq!(eval_line("(r 499)", &e), "Error: boom\n  in: R (\u{d7}500)");
    assert_eq!(
        eval_line(
            "(handler-case (r 499) (error (er) (length (last-backtrace))))",
            &e
        ),
        "64"
    );
}
