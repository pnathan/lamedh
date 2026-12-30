//! Running out of the native stack is a catchable Lisp error, never an abort
//! of the process (#820).
//!
//! On native targets `stack::exhausted()` compares the stack pointer with a
//! per-thread low limit recorded by `stack::note_stack` (called in
//! `with_large_stack`, the `spawn` thread and the sealed worker pool), so
//! every `eval` frame refuses to go deeper once less than `STACK_RESERVE`
//! bytes remain. The error is the existing `resource-exhausted` condition, so
//! `handler-case` catches it, the same world keeps working afterwards, and a
//! second deep recursion fails the same way.
//!
//! An abort would kill the test process, so the shapes are also run through
//! the built CLI binary (see the `cli_*` tests below), where a crash would
//! show up as a non-zero exit.
//!
//! Every shape is run twice: with `(declare (no-compile))` (tree-walker
//! only) and without (the definition may take the typed/compiled path, whose
//! own non-tail call cap then refuses first — also a `resource-exhausted`
//! condition). The depth limit is raised to 100,000,000 and each recursion
//! goes to 5,000,000 levels, far past where the 512 MiB interpreter stack
//! runs out for every shape.

mod test_helpers;

use lamedh::{eval_all, printer, set_eval_depth_limit};
use test_helpers::env_with_stdlib;

/// Depth limit raised for every program, as `lamedh --max-depth 100000000`
/// plus `(set-eval-depth-limit! ...)` would.
const LIMIT: usize = 100_000_000;
/// Recursion depth every shape attempts.
const DEPTH: &str = "5000000";
/// Expected final value: the recursion failed with the stack error twice,
/// and the world still works in between.
const EXPECTED: &str = "(EXHAUSTED 3 EXHAUSTED-AGAIN)";

/// Run a whole program on a fresh interpreter thread (512 MiB stack, its
/// bounds recorded via `note_stack`) with the eval depth limit raised, and
/// return the printed value of the last form.
fn run(program: String) -> String {
    lamedh::with_large_stack(move || {
        set_eval_depth_limit(LIMIT);
        let env = env_with_stdlib();
        match eval_all(&program, &env) {
            Ok(vals) => printer::print(vals.last().expect("program has forms")),
            Err(e) => format!("Error: {e}"),
        }
    })
}

/// Wrap a call so the program reports the three things this issue demands:
/// the recursion returned the stack error, `(+ 1 2)` still works in the same
/// world, and the same recursion fails the same way again.
fn check(call: &str) -> String {
    format!(
        "(set-eval-depth-limit! {LIMIT})
(list
  (handler-case {call} (resource-exhausted (e) 'exhausted))
  (+ 1 2)
  (handler-case {call} (resource-exhausted (e) 'exhausted-again)))"
    )
}

/// Each shape: name, definitions (with `{nc}` where `(declare (no-compile))`
/// goes in the interpreted-only variant, `{d}` the recursion depth), and
/// the call to run.
fn shape_templates() -> Vec<(&'static str, String, String)> {
    vec![
        (
            "direct-self-call",
            "(defun s (n) {nc} (if (= n 0) 0 (+ 1 (s (- n 1)))))",
            "(s {d})",
        ),
        (
            "mutual-call",
            "(defun a (n) {nc} (if (= n 0) 0 (+ 1 (b (- n 1)))))\n\
             (defun b (n) {nc} (if (= n 0) 0 (+ 1 (a (- n 1)))))",
            "(a {d})",
        ),
        (
            "funcall-of-lambda",
            "(defun f (n) {nc} (if (= n 0) 0 (+ 1 (funcall (lambda (m) (f (- m 1))) n))))",
            "(f {d})",
        ),
        (
            "apply",
            "(defun ap (n) {nc} (if (= n 0) 0 (+ 1 (apply (function ap) (list (- n 1))))))",
            "(ap {d})",
        ),
        (
            "mapcar",
            "(defun mc (n) {nc} (if (= n 0) 0 (+ 1 (car (mapcar (lambda (m) (mc (- m 1))) (list n))))))",
            "(mc {d})",
        ),
        (
            "let-cond-progn",
            "(defun lc (n) {nc} (if (= n 0) 0 (let ((m (- n 1))) (+ 1 (progn (cond ((= m -1) 0) (t (lc m))))))))",
            "(lc {d})",
        ),
        (
            "macro-expansion",
            "(defmacro nest (x) (list 'rmac (list '- x 1)))\n\
             (defun rmac (n) {nc} (if (= n 0) 0 (+ 1 (nest n))))",
            "(rmac {d})",
        ),
        (
            "fexpr",
            "(defvar *n* 0)\n\
             (def fe (fexpr (a) (progn (setq *n* (- *n* 1)) (if (= *n* 0) 0 (+ 1 (fe a))))))",
            "(progn (setq *n* {d}) (fe 0))",
        ),
        (
            "unwind-protect",
            "(defun up (n) {nc} (if (= n 0) 0 (+ 1 (up (- n 1)))))",
            "(unwind-protect (up {d}) (setq *cleanup* t))",
        ),
        (
            "handler-case-around",
            "(defun hc (n) {nc} (if (= n 0) 0 (+ 1 (hc (- n 1)))))",
            // A handler-case frame with no matching clause: the error must
            // unwind through it to the outer handler.
            "(handler-case (hc {d}) (arithmetic-error (e) 'wrong))",
        ),
        (
            "eval",
            "(defun ev (n) {nc} (if (= n 0) 0 (+ 1 (eval (list 'ev (- n 1))))))",
            "(ev {d})",
        ),
        (
            "sort-predicate",
            "(defun rsp (n) {nc} (if (= n 0) 0 (+ 1 (rsp (- n 1)))))\n\
             (defun cmp (a b) {nc} (rsp {d}))",
            "(sort (iota 5) (function cmp))",
        ),
        (
            // cmix takes the compiled path when not pinned (plain defun,
            // self-recursive); at the bottom it calls back into irec, which
            // is pinned to the tree-walker, and whose 5,000,000-level
            // recursion must fail with the error.
            "compiled-calls-interpreted",
            "(defun irec (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (irec (- n 1)))))\n\
             (defun cmix (n) {nc} (if (= n 0) (irec {d}) (+ 1 (cmix (- n 1)))))",
            "(cmix 100)",
        ),
    ]
    .into_iter()
    .map(|(name, defs, call)| (name, defs.to_string(), call.replace("{d}", DEPTH)))
    .collect()
}

/// Every shape, twice: with `(declare (no-compile))` (tree-walker only) and
/// without (the definition may take the typed/compiled path, whose own
/// non-tail call cap then refuses first — also a `resource-exhausted`
/// condition).
fn shapes() -> Vec<(String, String, String)> {
    shape_templates()
        .into_iter()
        .flat_map(|(name, defs, call)| {
            let defs = defs.replace("{d}", DEPTH);
            let interp = defs.replace("{nc}", "(declare (no-compile))");
            let plain = defs.replace("{nc}", "");
            vec![
                (format!("{name}/interpreted"), interp, call.clone()),
                (format!("{name}/default"), plain, call),
            ]
        })
        .collect()
}

#[test]
fn all_shapes_return_a_catchable_error_and_the_world_survives() {
    lamedh::with_large_stack(|| {
        set_eval_depth_limit(LIMIT);
        for (name, defs, call) in shapes() {
            let program = format!("{defs}\n{}", check(&call));
            let env = env_with_stdlib();
            let out = match eval_all(&program, &env) {
                Ok(vals) => printer::print(vals.last().expect("program has forms")),
                Err(e) => format!("Error: {e}"),
            };
            assert_eq!(out, EXPECTED, "shape {name} (program: {program})");
        }
    });
}

/// The same deep recursion inside `(spawn ...)`: the child thread records its
/// own stack bounds (`note_stack` in the spawn closure), so it fails with
/// the same catchable error, re-signalled to the parent by `await`.
#[cfg(feature = "concurrency")]
#[test]
fn spawn_thread_stack_exhaustion_is_an_error() {
    let program = format!(
        "(set-eval-depth-limit! {LIMIT})
(list
  (handler-case (await (spawn () (defun s (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s (- n 1))))) (s {DEPTH}))) (resource-exhausted (e) 'exhausted))
  (+ 1 2)
  (handler-case (await (spawn () (defun s (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (s (- n 1))))) (s {DEPTH}))) (resource-exhausted (e) 'exhausted-again)))"
    );
    let out = run(program.clone());
    assert_eq!(out, EXPECTED, "spawn (program: {program})");
}

// ---- through the built CLI binary: an abort would be a non-zero exit ----
// These live in `cli/tests/stack_exhaustion_cli.rs`, where Cargo defines
// `CARGO_BIN_EXE_lamedh`.
