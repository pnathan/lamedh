//! A macro call is expanded when the code around it is elaborated (#814).

use lamedh::environment::Environment;
use lamedh::{Shared, eval_str, printer, with_large_stack};

/// Evaluate the forms of `src` in one world with `n` macro that counts its
/// expansions: `(tick)` returns how many there have been.
fn run(src: &str) -> Vec<String> {
    let src = src.to_string();
    with_large_stack(move || {
        let env = world();
        lamedh::reader::read_all(&src, &env)
            .unwrap()
            .iter()
            .map(|f| match lamedh::evaluator::eval(f, &env) {
                Ok(v) => printer::print(&v),
                Err(e) => format!("Error: {e}"),
            })
            .collect()
    })
}

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    for f in [
        "(def ticks 0)",
        "(defmacro tick () (progn (setq ticks (+ ticks 1)) ticks))",
    ] {
        eval_str(f, &env).unwrap();
    }
    env
}

fn last(src: &str) -> String {
    run(src).pop().unwrap()
}

#[test]
fn a_function_body_is_expanded_when_the_function_is_defined() {
    assert_eq!(
        run("(progn (defun f () (tick)) ticks) (list (f) (f) (tick) (tick)) ticks"),
        ["1", "(1 1 2 3)", "3"]
    );
    // A lambda inside the body is expanded with it, once.
    assert_eq!(
        run("(defun mk () (lambda () (tick))) (list (funcall (mk)) (funcall (mk)) ticks)")[1],
        "(1 1 1)"
    );
}

#[test]
fn an_untaken_branch_is_expanded_too() {
    assert_eq!(last("(if nil (tick) 'no) ticks"), "1");
    assert_eq!(last("(defun f (x) (if x (tick) 'no)) (f nil) ticks"), "1");
}

#[test]
fn a_loop_expands_its_body_once() {
    assert_eq!(last("(dotimes (i 5) (tick)) ticks"), "1");
    assert_eq!(
        last("(let ((n 0)) (while (< n 5) (tick) (setq n (+ n 1)))) ticks"),
        "1"
    );
    assert_eq!(last("(for (i 1 5) (tick)) ticks"), "1");
}

/// Forms that the compiler leaves to the tree-walker expand once as well.
#[test]
fn every_special_form_expands_its_evaluated_parts_once() {
    for body in [
        "(catch 'a (tick))",
        "(catch 'a (throw 'a (tick)))",
        "(block b (return-from b (tick)))",
        "(handler-case (tick) (error (e) 0))",
        "(handler-case (error \"x\") (error (e) (tick)))",
        "(prog (x) (setq x (tick)) (return x))",
        "(car `(,(tick)))",
        "(car `(,@(list (tick))))",
        "(let ((*dyn* (tick))) *dyn*)",
        "(let ((a (tick)) (*dyn* 1)) a)",
        "(let ((*dyn* 1)) (tick))",
        "(let* ((*dyn* 1) (a (tick))) a)",
        "(cond ((tick)))",
        "(unwind-protect (tick) 1)",
        "(with-capabilities '() (tick))",
        "(funcall (label self (lambda () (tick))))",
        "(funcall #'(lambda () (tick)))",
        "(progn (def g (tick)) g)",
        "(progn (define ((g (tick)))) g)",
        "(let ((r 0)) (for (*dyn* 1 3) (setq r (tick))) r)",
    ] {
        let src =
            format!("(defdynamic *dyn* 0) (defun f () {body}) (list ticks (f) (f) (f) ticks)");
        assert_eq!(last(&src), "(1 1 1 1 1)", "{body}");
    }
}

#[test]
fn a_name_bound_around_the_call_is_not_the_macro() {
    assert_eq!(last("(let ((tick (lambda () 'mine))) (tick))"), "MINE");
    for f in [
        "(defun f (tick) (tick))",
        "(defun f (x) (let ((tick x)) (tick)))",
        "(defun f (x) (let* ((tick x) (y (tick))) y))",
        "(defun f (&rest tick) (let ((tick (car tick))) (tick)))",
        "(defun f (x) (let ((*dyn* 1) (tick x)) (tick)))",
        "(defun f (x) (let ((tick x)) (catch 'a (tick))))",
        "(defun f (x) (prog (tick) (setq tick x) (return (tick))))",
        "(defun f (x) (let ((tick x)) (funcall (lambda () `(,(tick)))) (tick)))",
    ] {
        let src = format!("(defdynamic *dyn* 0) {f} (list (f (lambda () 'mine)) ticks)");
        assert_eq!(last(&src), "(MINE 0)", "{f}");
    }
    // An environment frame counts, not only the text around the call.
    assert_eq!(
        last(
            "(let ((tick (lambda () 'mine))) (eval '(funcall (lambda () (tick))) (the-environment)))"
        ),
        "MINE"
    );
}

#[test]
fn a_macro_in_a_local_variable_expands_on_every_call() {
    assert_eq!(
        last(
            "(def seen 0)
             (defun f (m) (m))
             (def mm (macro () (setq seen (+ seen 1))))
             (list (f mm) (f mm) (let ((m mm)) (m)) ((macro () (setq seen (+ seen 1)))) seen)"
        ),
        "(1 2 3 4 4)"
    );
}

#[test]
fn the_forms_of_a_top_level_progn_are_expanded_in_turn() {
    assert_eq!(last("(progn (defmacro late (x) `(+ ,x 1)) (late 2))"), "3");
    assert_eq!(
        last("(progn (defmacro two (x) `(progn (defmacro inner () ,x) (inner))) (two 7))"),
        "7"
    );
    assert_eq!(last("(eval '(progn (defmacro late2 () 5) (late2)))"), "5");
}

#[test]
fn a_call_before_the_definition_is_an_error_that_names_the_macro() {
    let out = run("(defun f () (after 1)) (defmacro after (x) x) (f) (defun f () (after 1)) (f)");
    assert!(
        out[2].starts_with("Error: AFTER is a macro defined after the code"),
        "{}",
        out[2]
    );
    assert_eq!(out[4], "1");
    assert!(last("(let ((x 1)) (defmacro within () 1) (within))").contains("WITHIN is a macro"));
}

#[test]
fn a_redefined_macro_is_expanded_again_at_the_next_call() {
    assert_eq!(
        last(
            "(defmacro m () ''old)
             (defun f () (list (m) (catch 'a (m)) `(,(m))))
             (def before (f))
             (defmacro m () ''new)
             (def after (f))
             (defun m () 'function)
             (list before after (f))"
        ),
        "((OLD OLD (OLD)) (NEW NEW (NEW)) (FUNCTION FUNCTION (FUNCTION)))"
    );
    // Once, not on every call.
    assert_eq!(
        last(
            "(defun f () (tick)) (f)
             (defmacro tick () (setq ticks (+ ticks 10)))
             (list (f) (f) ticks)"
        ),
        "(11 11 11)"
    );
}

#[test]
fn an_error_while_expanding_is_signalled_by_the_call() {
    let out = run("(def ok nil)
         (defmacro picky () (if ok ''fine (error \"not yet\")))
         (defun f (go) (if go (picky) 'skipped))
         (f nil) (f t) (setq ok t) (f t)");
    assert_eq!(out[3], "SKIPPED");
    assert_eq!(
        out[4],
        "Error: not yet\n  in: F".split('\n').next().unwrap()
    );
    assert_eq!(out[6], "FINE");
}

#[test]
fn an_exit_out_of_a_macro_body_leaves_the_definition() {
    assert_eq!(
        last(
            "(defmacro leaves () (throw 'out 'left))
             (list (catch 'out (progn (defun f () (leaves)) 'defined)) (boundp 'f))"
        ),
        "(LEFT ())"
    );
}

/// The definition ends, and the call reports the recursion limit or loops as
/// a tail call would; here the expansion is not in a tail position.
#[test]
fn an_endless_expansion_does_not_hang_the_definition() {
    assert_eq!(
        last(
            "(defmacro forever () '(+ 1 (forever)))
             (defun f () (forever))
             (handler-case (f) (error (e) (if (string-search \"recursion limit\" (error-message e)) 'limit (error-message e))))"
        ),
        "LIMIT"
    );
}

#[test]
fn source_and_expansion_are_kept_apart() {
    assert_eq!(
        last("(defun f (x) (when x (tick))) (see-source 'f)"),
        last("(defun f (x) (when x (tick))) (f 1) (see-source 'f)")
    );
    assert!(last("(defun f (x) (when x (tick))) (see-source 'f)").contains("TICK"));
}

/// The code of a macro may hold a call of the macro itself.
#[test]
fn a_fork_copies_a_macro_that_calls_itself() {
    with_large_stack(|| {
        let env = world();
        let run =
            |src: &str, env: &Shared<Environment>| printer::print(&eval_str(src, env).unwrap());
        run("(defmacro m (n) n)", &env);
        run("(defmacro m (n) (if (> n 0) (m (- n 1)) 'done))", &env);
        run("(defun f () (tick))", &env);
        let fork = Environment::fork_world(&env).unwrap();
        assert_eq!(run("(list (f) ticks)", &fork), "(1 1)");
        run("(defmacro tick () ''again)", &env);
        assert_eq!(run("(f)", &env), "AGAIN");
        assert_eq!(run("(f)", &fork), "1");
    });
}
