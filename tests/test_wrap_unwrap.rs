//! `wrap`, `unwrap`, `#ignore`, operatives applied to values, and tail calls
//! through `eval`, `funcall` and `apply` (#776).

use lamedh::environment::Environment;
use lamedh::{Shared, eval_str, printer};

fn world() -> Shared<Environment> {
    Environment::with_stdlib()
}

/// The printed value of `src`, or `ERR: ` and the message.
fn show(src: &str) -> String {
    let src = src.to_string();
    lamedh::with_large_stack(move || match eval_str(&src, &world()) {
        Ok(v) => printer::print(&v),
        Err(e) => format!("ERR: {e}"),
    })
}

#[test]
fn a_wrapped_operative_receives_the_values_of_its_operands() {
    assert_eq!(
        show("((wrap (vau (x #ignore) x)) (+ 1 2) (+ 2 2))"),
        "(3 4)"
    );
    assert_eq!(show("((vau (x #ignore) x) (+ 1 2))"), "((+ 1 2))");
    // A fexpr is an operative that never sees its caller's environment.
    assert_eq!(show("((wrap (fexpr (a b) (list b a))) (+ 1 1) 3)"), "(3 2)");
}

#[test]
fn operands_of_a_wrapped_operative_are_evaluated_once_left_to_right() {
    assert_eq!(
        show(
            "(let ((log ()) (w (wrap (vau (x #ignore) (car x)))))
               (list (w (progn (setq log (cons 'a log)) 1) (progn (setq log (cons 'b log)) 2))
                     log))"
        ),
        "(1 (B A))"
    );
}

#[test]
fn an_unwrapped_function_receives_its_operands_unevaluated() {
    assert_eq!(
        show("((unwrap (lambda (a b) (list b a))) (+ 1 2) c)"),
        "(C (+ 1 2))"
    );
    assert_eq!(show("((unwrap car) (1 2))"), "1");
    assert!(show("((unwrap (lambda (a) a)) 1 2)").starts_with("ERR: "));
}

#[test]
fn wrap_and_unwrap_undo_each_other() {
    assert_eq!(
        show("(let ((v (vau (x #ignore) x))) (eq (unwrap (wrap v)) v))"),
        "T"
    );
    assert_eq!(
        show("(let ((f (lambda (x) x))) (eq (wrap (unwrap f)) f))"),
        "T"
    );
    assert_eq!(show("(eq (wrap (unwrap car)) car)"), "T");
}

#[test]
fn wrap_needs_read_for_an_operative_that_receives_the_environment() {
    let refused = show("(wrap (vau (x e) x))");
    assert!(refused.contains("#ignore"), "{refused}");
    assert_eq!(refused, show("(wrap (vau (x e) x) :ignore)"));
    assert_eq!(
        show("(let ((z 10)) ((wrap (vau (o e) (eval (list '+ (car o) 'z) e)) :read) (* 2 3)))"),
        "16"
    );
    assert!(show("(wrap (vau (x e) x) :write)").contains("environment view"));
}

#[test]
fn wrap_and_unwrap_reject_other_values() {
    for src in [
        "(wrap car)",
        "(wrap 5)",
        "(wrap (wrap (vau (x #ignore) x)))",
        "(wrap when)",
        "(unwrap 5)",
        "(unwrap (unwrap car))",
        "(unwrap (vau (x e) x))",
        "(wrap)",
        "(unwrap)",
    ] {
        assert!(show(src).starts_with("ERR: "), "{src}");
    }
    assert!(show("(unwrap (some 5))").contains("unwrap-option"));
}

#[test]
fn ignore_binds_nothing() {
    assert_eq!(show("'#Ignore"), "#IGNORE");
    assert!(show("((vau (x #ignore) #ignore) 1)").contains("unbound variable"));
    assert_eq!(show("((vau (#ignore #ignore) 7) 1 2)"), "7");
    assert!(show("(quote #ignored)").starts_with("ERR: "));
}

/// `apply`, `funcall` and `mapcar` treat an operative alike: it receives the
/// values as operands, and the environment of the caller.
#[test]
fn an_operative_applied_to_values_receives_them() {
    let op = "(vau (o e) (eval (list '+ (car o) 'z) e))";
    for (src, want) in [
        (format!("(let ((z 10)) (funcall {op} 6))"), "16"),
        (format!("(let ((z 10)) (apply {op} '(6)))"), "16"),
        (format!("(let ((z 10)) (mapcar {op} '(1 2)))"), "(11 12)"),
        (
            format!("(let ((z 10)) (mapcar (wrap {op} :read) '(1 2)))"),
            "(11 12)",
        ),
        ("(mapcar (unwrap 1+) '(1 2))".to_string(), "(2 3)"),
        (
            "(mapcar (fexpr (a b) (list b a)) '(1 2) '(3 4))".to_string(),
            "((3 1) (4 2))",
        ),
        (
            "(sort '(3 1 2) (wrap (vau (x #ignore) (< (car x) (cadr x)))))".to_string(),
            "(1 2 3)",
        ),
    ] {
        assert_eq!(show(&src), want, "{src}");
    }
    assert!(show("(funcall when t 1)").contains("a macro"));
}

/// More iterations than the recursion limit.
#[test]
fn eval_funcall_and_apply_are_tail_calls() {
    let loop_with =
        |step: &str| format!("(progn (defun lp (n) (if (= n 0) 'done {step})) (lp 50000))");
    for step in [
        "(funcall lp (- n 1))",
        "(funcall 'lp (- n 1))",
        "(apply lp (list (- n 1)))",
        "(apply 'lp (- n 1) ())",
        "((wrap (vau (o e) (lp (car o))) :read) (- n 1))",
    ] {
        assert_eq!(show(&loop_with(step)), "DONE", "{step}");
    }
    // An operative that selects one operand and evaluates it.
    assert_eq!(
        show(
            "(progn (defvau $if2 (o e) (if (eval (car o) e) (eval (cadr o) e) (eval (caddr o) e)))
                    (defun lp (n) ($if2 (= n 0) 'done (lp (- n 1))))
                    (lp 50000))"
        ),
        "DONE"
    );
}

#[test]
fn a_tail_call_may_select_another_calling_function() {
    for call in [
        "(funcall funcall #'lp (- n 1))",
        "(apply #'funcall (list #'lp (- n 1)))",
        "(funcall #'apply #'lp (list (- n 1)))",
        "(funcall #'eval (list 'lp (- n 1)) (the-environment))",
        "(funcall (unwrap #'lp) (- n 1))",
        "(apply apply (list apply (list funcall (list #'lp (- n 1)))))",
    ] {
        let src = format!("(progn (defun lp (n) (if (= n 0) 'done {call})) (lp 100000))");
        assert_eq!(show(&src), "DONE", "{call}");
    }
}

#[test]
fn the_marker_is_a_whole_token() {
    let env = world();
    assert!(eval_str("'#ignored", &env).is_err());
    assert!(eval_str("'#ignore.x", &env).is_err());
    assert_eq!(show("(list '#ignore '#IGNORE)"), "(#IGNORE #IGNORE)");
}

#[test]
fn a_dynamic_parameter_is_restored_after_a_tail_funcall_loop() {
    assert_eq!(
        show(
            "(progn (defdynamic *d* 0)
                    (defun lp (n *d*) (if (= n 0) *d* (funcall 'lp (- n 1) n)))
                    (list (lp 50000 5) *d*))"
        ),
        "(1 0)"
    );
}

#[test]
fn a_non_tail_funcall_still_counts_against_the_recursion_limit() {
    for call in [
        "(funcall 'g n)",
        "(apply 'g (list n))",
        "((wrap (vau (o e) (g 1)) :read))",
    ] {
        let src = format!(
            "(progn (defun g (n) (+ 1 {call}))
                    (handler-case (g 1) (error (c) (error-message c))))"
        );
        assert!(show(&src).contains("recursion limit"), "{call}");
    }
}

#[test]
fn a_fork_keeps_wrapped_values() {
    let env = world();
    eval_str("(def w (wrap (vau (x #ignore) x)))", &env).unwrap();
    let fork = Environment::fork_world(&env).unwrap();
    let v = eval_str("(w (+ 1 1))", &fork).unwrap();
    assert_eq!(printer::print(&v), "(2)");
}
