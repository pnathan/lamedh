//! Rebinding a typed name through `def`, `setq`, `set` or a non-compiling
//! `defun` must retire its typed edition (#673), exactly as an untyped
//! `defun`/`defun*` redefinition already does (#669). Before the fix the
//! symbol held the new function while typed callers, `jit-call` and
//! `FnHandle` resolution kept running the old typed body by registry id.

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
/// call: f(10) = 991.
const BIG_F: &str = "(defun f (n) (let ((a (* n 3)) (b (+ n 7)) (c (- n 3))) \
     (if (> a b) (+ a (* b c) (* a c) (* b b) (* c c c)) \
     (- b (* a c) (* a a) (* c b) 11))))";

/// Typed `f`, auto-typed caller `g` (one-door `defun`) and strict caller `h`
/// (`defun-typed`); both callers compiled against `f`'s typed edition.
fn typed_world(f: &str) -> lamedh::Shared<lamedh::environment::Environment> {
    let e = run(&format!(
        "{f}\n\n(defun g (n) (+ 1 (f n)))\n\n\
         (defun-typed (h int64) ((n int64)) (+ 2 (f n)))"
    ));
    assert_eq!(
        eval_line("(see-type 'f)", &e),
        "(TYPED (-> (INT64) INT64) COMPILED)"
    );
    e
}

/// After `rebind`, `f` answers 10 -> 13 and no tier may still run the old
/// body: the auto-typed caller follows the new binding, the strict caller
/// errors naming the rebound callee, and the registry no longer has `f`.
fn assert_retired(f: &str, rebind: &str) {
    let e = typed_world(f);
    let before_f = eval_line("(f 10)", &e);
    assert_eq!(
        eval_line("(g 10)", &e),
        format!("{}", before_f.parse::<i64>().unwrap() + 1)
    );
    let handle = e.jit_fn_handle("F").expect("typed edition of F");
    eval_line(rebind, &e);
    assert_eq!(eval_line("(f 10)", &e), "13", "{rebind}");
    assert_eq!(
        eval_line("(g 10)", &e),
        "14",
        "auto-typed caller after {rebind}"
    );
    let out = eval_line("(h 10)", &e);
    assert!(
        out.contains("stale") && out.contains("`F`"),
        "{rebind}: {out}"
    );
    assert!(
        e.jit_call("F", &[lamedh::jit::Value::Int(10)]).is_none(),
        "{rebind}"
    );
    assert!(
        e.jit_call_handle(&handle, &[lamedh::jit::Value::Int(10)])
            .is_err(),
        "{rebind}"
    );
}

#[test]
fn def_retires_typed_edition() {
    assert_retired("(defun f (n) (+ n 100))", "(def f (lambda (n) (+ n 3)))");
    assert_retired(BIG_F, "(def f (lambda (n) (+ n 3)))");
}

#[test]
fn setq_retires_typed_edition() {
    assert_retired("(defun f (n) (+ n 100))", "(setq f (lambda (n) (+ n 3)))");
    assert_retired(BIG_F, "(setq f (lambda (n) (+ n 3)))");
}

#[test]
fn set_retires_typed_edition() {
    assert_retired(BIG_F, "(set 'f (lambda (n) (+ n 3)))");
}

#[test]
fn no_compile_defun_retires_typed_edition() {
    assert_retired(
        "(defun f (n) (+ n 100))",
        "(defun f (n) (declare (no-compile)) (+ n 3))",
    );
    assert_retired(BIG_F, "(defun f (n) (declare (no-compile)) (+ n 3))");
}

#[test]
fn declaim_no_compile_defun_retires_typed_edition() {
    assert_retired(
        BIG_F,
        "(progn (declaim (no-compile f)) (defun f (n) (+ n 3)))",
    );
}

#[test]
fn def_over_defun_typed_retires_typed_edition() {
    assert_retired(
        "(defun-typed (f int64) ((n int64)) (+ n 100))",
        "(def f (lambda (n) (+ n 3)))",
    );
}

#[test]
fn rebinding_to_a_non_function_retires_typed_edition() {
    let e = typed_world(BIG_F);
    eval_line("(setq f 42)", &e);
    assert_eq!(eval_line("f", &e), "42");
    assert!(eval_line("(h 10)", &e).contains("stale"));
    assert!(e.jit_call("F", &[lamedh::jit::Value::Int(10)]).is_none());
}

#[test]
fn typed_defun_redefinition_keeps_callers_linked() {
    // One-door `defun`'s own `def` must not retire: the edition swaps in
    // place and the strict caller keeps working (#669 behaviour).
    let e = typed_world(BIG_F);
    eval_line("(defun f (n) (* n 1000))", &e);
    assert_eq!(eval_line("(h 10)", &e), "10002");
    assert_eq!(eval_line("(g 10)", &e), "10001");
}

#[test]
fn local_and_identical_rebinding_do_not_retire() {
    let e = typed_world(BIG_F);
    // A lexical `f` shadows the global; writing it is not a redefinition.
    eval_line("(let ((f 5)) (setq f 6))", &e);
    // Rebinding the global to the very same function object is not either.
    eval_line("(setq f f)", &e);
    eval_line("(def f f)", &e);
    assert_eq!(eval_line("(h 10)", &e), "993");
    assert!(e.jit_call("F", &[lamedh::jit::Value::Int(10)]).is_some());
}

#[test]
fn captured_old_value_keeps_its_body_after_rebinding() {
    // The wrapper pattern `trace` and `defrecord`'s invariant constructor use:
    // capture the old function value, rebind the name to a wrapper calling it.
    for f in [BIG_F, "(defun-typed (f int64) ((n int64)) (+ n 100))"] {
        let e = typed_world(f);
        let old = eval_line("(f 10)", &e);
        eval_line(
            "(let ((raw f)) (setq f (lambda (n) (list 'wrapped (funcall raw n)))))",
            &e,
        );
        assert_eq!(eval_line("(f 10)", &e), format!("(WRAPPED {old})"), "{f}");
        // The auto-typed caller sees the wrapper, not the old typed body.
        let g = eval_line("(g 10)", &e);
        assert!(g.contains("WRAPPED") || g.contains("rror"), "{f}: {g}");
    }
}

#[test]
fn traced_typed_function_still_runs() {
    let e = typed_world("(defun-typed (f int64) ((n int64)) (+ n 100))");
    eval_line("(trace f)", &e);
    assert_eq!(eval_line("(f 10)", &e), "110");
    eval_line("(untrace f)", &e);
    assert_eq!(eval_line("(f 10)", &e), "110");
}

#[test]
fn trace_keeps_typed_callers_linked() {
    // A trace wrapper answers exactly as the function it wraps, so it keeps
    // the typed edition: the strict caller keeps working through trace and
    // untrace.
    let e = typed_world(BIG_F);
    eval_line("(trace f)", &e);
    assert_eq!(eval_line("(h 10)", &e), "993");
    eval_line("(untrace f)", &e);
    assert_eq!(eval_line("(h 10)", &e), "993");
    assert_eq!(eval_line("(f 10)", &e), "991");
}
