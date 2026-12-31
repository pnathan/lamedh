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
//! goes to 5,000,000 levels, far past where the interpreter stack runs out
//! for every shape (the stack is profile-dependent since #820 part 3: 2 GiB
//! in release builds, 1 GiB in debug builds).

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

/// Run a whole program on a fresh interpreter thread with the limit raised
/// (the common case: the program text also lifts it from Lisp).
fn run(program: String) -> String {
    run_with(program, true)
}

/// Run a whole program on a fresh interpreter thread (large stack — 2 GiB
/// release / 1 GiB debug since #820 part 3 — its bounds recorded via
/// `note_stack`), raising the eval depth limit first when `raise` is set, and
/// return the printed value of the last form.
fn run_with(program: String, raise: bool) -> String {
    lamedh::with_large_stack(move || {
        if raise {
            set_eval_depth_limit(LIMIT);
        }
        let env = env_with_stdlib();
        match eval_all(&program, &env) {
            Ok(vals) => printer::print(vals.last().expect("program has forms")),
            Err(e) => format!("Error: {e}"),
        }
    })
}

/// Wrap a call so the program reports the three things this issue demands:
/// the recursion returned the stack error, `(+ 1 2)` still works in the same
/// world, and the same recursion fails the same way again. With `raise`, the
/// program also lifts the limit from Lisp (to the ceiling `run` set).
fn check(call: &str, raise: bool) -> String {
    let set = if raise {
        format!("(set-eval-depth-limit! {LIMIT})\n")
    } else {
        String::new()
    };
    format!(
        "{set}(list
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
            "(defun up (n) {nc} (if (= n 0) 0 (unwind-protect (+ 1 (up (- n 1))) (setq *cleanup* t))))",
            "(up {d})",
        ),
        (
            "handler-case-around",
            // Frames with no matching clause: the error must unwind through
            // every one of them to the outer handler.
            "(defun hc (n) {nc} (if (= n 0) 0 (handler-case (+ 1 (hc (- n 1))) (arithmetic-error (e) 'wrong))))",
            "(hc {d})",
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
        for (name, defs, call) in shapes() {
            // "/interpreted" shapes run with the limit raised, so the stack
            // guard firing is what errors — the point of this file.
            // "/default" shapes auto-compile: with ONE shared limit (#820
            // part 3) a raised limit lets compiled code recurse as deep as
            // the stack holds (native frames are tiny — 5,000,000 calls fit
            // in 2 GiB), so they run at the DEFAULT limit instead, where the
            // one limit itself refuses the recursion catchably. That is the
            // same observable behavior the old separate typed cap gave them.
            let raise = !name.ends_with("/default");
            // One thread for all shapes, so set the limit explicitly per
            // shape: raised for the interpreted ones, the default for the
            // auto-compiled ones (a previous shape must not leak its limit).
            set_eval_depth_limit(if raise {
                LIMIT
            } else {
                lamedh::DEFAULT_EVAL_DEPTH_LIMIT
            });
            let program = format!("{defs}\n{}", check(&call, raise));
            let env = env_with_stdlib();
            let out = match eval_all(&program, &env) {
                Ok(vals) => printer::print(vals.last().expect("program has forms")),
                Err(e) => format!("Error: {e}"),
            };
            assert_eq!(out, EXPECTED, "shape {name} (program: {program})");
        }
    });
}

/// Compiled code entered at every part of the interpreter stack, up to its
/// end, and going 49,000 calls deeper: an error, not an abort. Its inlined
/// check compares a count only, so the count must shrink with the stack left.
#[test]
fn compiled_code_entered_deep_in_the_stack_does_not_abort() {
    let out = run(format!(
        "(set-eval-depth-limit! {LIMIT})
(defun c (n a b) (if (= n 0) 0 (let ((p (+ a n)) (q (* b n))) (+ p (c (- n 1) p q) p q))))
(defun i (n) (declare (no-compile))
  (+ (if (= 0 (mod n 1000)) (c 49000 1 2) 0) (i (+ n 1))))
(list (handler-case (i 0) (resource-exhausted (e) 'exhausted)) (+ 1 2)
      (handler-case (i 0) (resource-exhausted (e) 'exhausted-again)))"
    ));
    assert_eq!(out, EXPECTED);
}

/// Functions that walk a value 300,000 levels deep, called at every part of
/// the stack: a result or the error, never an abort.
#[test]
fn deep_data_at_the_end_of_the_stack_does_not_abort() {
    for call in [
        "(subst 1 2 x)",
        "(sublis '((a . b)) x)",
        "(sexpr-rename x (make-hash-table))",
        "(eval (list 'quasiquote x))",
        "(princ-to-string x)",
        "(princ-to-string s)",
        "(equal x y)",
        "(equalp x y)",
        "(hash-code s)",
        "(subst 1 2 (iota 300000))",
    ] {
        let out = run(format!(
            "(set-eval-depth-limit! {LIMIT})
(defun mk (n) (let ((x nil)) (dotimes (i n) (setq x (list x))) x))
(setq x (mk 300000)) (setq y (mk 300000)) (setq s nil)
(dotimes (i 300000) (setq s (some s)))
(defun d (n) (declare (no-compile))
  (progn (if (= 0 (mod n 25000)) (handler-case {call} (resource-exhausted (e) 1)) nil)
         (+ 1 (d (+ n 1)))))
(list (handler-case (d 0) (resource-exhausted (e) 'exhausted)) (+ 1 2) 'exhausted-again)"
        ));
        assert_eq!(out, EXPECTED, "{call}");
    }
}

/// The stack can run out between the check of an `eval` frame and the
/// compilation of the form it evaluates; that was an endless loop. The end is
/// met at 40 different places of a frame.
#[test]
fn eval_ends_wherever_the_stack_runs_out() {
    let out = run(format!(
        "(set-eval-depth-limit! {LIMIT})
(defun ev (n) (declare (no-compile)) (if (= n 0) 0 (+ 1 (eval (list 'ev (- n 1))))))
(defun pad (k) (declare (no-compile))
  (if (= k 0) (ev {DEPTH}) (let ((x (pad (- k 1)))) (+ x 1))))
(setq caught 0)
(dotimes (k 40) (handler-case (pad k) (resource-exhausted (e) (setq caught (+ caught 1)))))
caught"
    ));
    assert_eq!(out, "40");
}

/// A macro expander inside 10,000 nested forms may evaluate: the forms around
/// its call do not count as the nesting of what it evaluates.
#[test]
fn a_macro_deep_in_a_form_can_evaluate() {
    for depth in [9_997, 9_998, 9_999, 10_000, 12_000] {
        let nested = format!("{}(m){}", "(+ 0 ".repeat(depth), ")".repeat(depth));
        let out = run(format!(
            "(defmacro m () (handler-case (eval '(+ 1 2)) (error (e) ''wrong))) {nested}"
        ));
        assert_eq!(out, "3", "depth {depth}");
    }
}

/// Comparing two separate deep values where the stack has just run out: the
/// probe runs in the handlers 1, 20, 400 and 3,000 levels above the failure.
#[test]
fn comparing_deep_data_at_the_end_of_the_stack_does_not_abort() {
    for (call, answer) in [
        ("(assoc x (list (cons y 1)))", "T"),
        ("(subst 1 x (list y))", "T"),
        // MEMBER compares with a recursive Lisp function, which gets the error.
        ("(member x (list y))", "()"),
        ("(assoc x (list (cons z 1)))", "()"),
        ("(assoc r (list (cons q 1)))", "T"),
    ] {
        let out = run(format!(
            "(set-eval-depth-limit! {LIMIT})
(defun mk (n e) (let ((x e)) (dotimes (i n) (setq x (list x))) x))
(setq x (mk 200000 1)) (setq y (mk 200000 1)) (setq z (mk 200000 2))
(setq r nil) (setq q nil)
(dotimes (i 200000) (setq r (some r)) (setq q (some q)))
(setq count 0) (setq answers nil)
(defun d () (declare (no-compile))
  (handler-case (d)
    (resource-exhausted (e)
      (progn (setq count (+ count 1))
             (if (member count '(1 20 400 3000))
                 (handler-case (setq answers (cons (if {call} t nil) answers))
                   (resource-exhausted (f) nil))
                 nil)
             (error e)))))
(list (handler-case (d) (resource-exhausted (e) 'exhausted)) (car answers) (> count 3000))"
        ));
        assert_eq!(out, format!("(EXHAUSTED {answer} T)"), "{call}");
    }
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
