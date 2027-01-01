//! A macro call is expanded when the code around it is elaborated (#814).

use lamedh::environment::Environment;
use lamedh::{Shared, eval_str, printer, with_large_stack};

/// Evaluate the forms of `src` in a world with a macro that counts its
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
    assert_eq!(
        last("(let ((n 0)) (while (< n 5) (tick) (setq n (+ n 1)))) ticks"),
        "1"
    );
    assert_eq!(last("(for (i 1 5) (tick)) ticks"), "1");
    // DOTIMES expands its body itself once more, to look for closures in it.
    assert_eq!(last("(dotimes (i 5) (tick)) ticks"), "2");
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
        out[2].starts_with("Error: Error: AFTER is a macro defined after the code"),
        "{}",
        out[2]
    );
    assert_eq!(out[4], "1");
    // One defined in a local scope is a local macro value.
    assert_eq!(last("(let ((x 1)) (defmacro within () 1) (within))"), "1");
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
    let out = run("(def ready nil)
         (defmacro picky () (if ready ''fine (error \"not yet\")))
         (defun f (go) (if go (picky) 'skipped))
         (f nil) (f t) (setq ready t) (f t)");
    assert_eq!(out[3], "SKIPPED");
    assert_eq!(out[4], "Error: Error: not yet");
    assert_eq!(out[6], "FINE");
}

#[test]
fn an_exit_out_of_a_macro_body_leaves_the_definition() {
    assert_eq!(
        last(
            "(defmacro leaves () (throw 'out 'left))
             (list (catch 'out (eval '(progn (defun f () (leaves)) 'defined))) (boundp 'f))"
        ),
        "(LEFT ())"
    );
}

/// The definition ends, and the call reports the recursion limit.
#[test]
fn an_endless_expansion_does_not_hang_the_definition() {
    let out = last("(defmacro forever () '(+ 1 (forever))) (defun f () (forever)) (f)");
    assert!(out.contains("recursion"), "{out}");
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

/// Code that is data until it runs is expanded then. The first program expands
/// `(tick)` at the definition as well, because `v` might hold a function.
#[test]
fn data_that_is_evaluated_is_expanded() {
    for (src, want) in [
        (
            "(defun f () (let ((v when)) (v t (unless nil (tick))))) (list (f) (f))",
            "(2 3)",
        ),
        (
            "(defmacro outer (x) (list 'when t x)) (apply outer (list 1))",
            "1",
        ),
        ("(evlis '((when t 1) (+ 1 1)) (the-environment))", "(1 2)"),
        (
            "(evcon '(((unless t 1) 0) (t (when t 1))) (the-environment))",
            "1",
        ),
        ("(define '((x (when t 2)))) x", "2"),
    ] {
        assert_eq!(last(src), want, "{src}");
    }
}

/// A macro body may evaluate code of its own while a function is compiled; the
/// parameters of that function are not in scope there.
#[test]
fn code_that_a_macro_body_evaluates_does_not_see_the_function_being_defined() {
    assert_eq!(
        last(
            "(def x 'global-x)
             (defun helper (p q) (list (funcall (eval '(lambda () x))) (eval '(tick))))
             (defmacro m () (list 'quote (helper 'p 'q)))
             (defun f (a x tick) (m))
             (f 1 2 3)"
        ),
        "(GLOBAL-X 1)"
    );
}

#[test]
fn quasiquoted_data_keeps_its_macro_calls() {
    assert_eq!(last("`(a . ,@(tick))"), "(A UNQUOTE-SPLICING (TICK))");
    assert_eq!(
        last("`(a (tick) ,(tick) ,@(list (tick)))"),
        "(A (TICK) 1 2)"
    );
}

/// Two calls of itself in each expansion, with the end tested at run time.
#[test]
fn a_macro_that_doubles_at_every_expansion_can_be_used() {
    assert_eq!(
        last(
            "(defmacro w (n)
               (list 'if (list '> n 0)
                     (list 'progn (list 'w (list '- n 1)) (list 'w (list '- n 2)))
                     0))
             (defun f (n) (w n))
             (f 3)"
        ),
        "0"
    );
}
