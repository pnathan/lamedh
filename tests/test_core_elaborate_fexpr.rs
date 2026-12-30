//! #811: `fexpr` and `defexpr` elaborate to Core (a `vau` whose environment
//! parameter is `#ignore`), and `core-eval` of the term agrees with `eval` of
//! the form — values and error text alike.

use lamedh::environment::Environment;
use lamedh::{LispVal, printer};

fn world() -> lamedh::Shared<Environment> {
    let env = Environment::with_stdlib();
    for src in [
        "(require 'elaborate)",
        "(def $top (the-environment))",
        "(defun $run (f forms)
           (let ((r nil))
             (handler-case
               (progn (dolist (x forms) (setq r (funcall f x)))
                      (list 'ok (prin1-to-string r)))
               (error (c) (list 'err (error-message c))))))",
    ] {
        eval(src, &env);
    }
    env
}

fn eval(src: &str, env: &lamedh::Shared<Environment>) -> String {
    let forms = lamedh::reader::read_all(src, env).expect("reads");
    let mut last = LispVal::Nil;
    for form in &forms {
        last = lamedh::evaluator::eval(form, env).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    }
    printer::print(&last)
}

/// Both sides start from a world of their own, so a definition made by one is
/// not seen by the other.  The result is `(OK printed)` or `(ERR message)`,
/// so error TEXT is compared, not only that there is an error.
fn agree(src: &'static str) {
    lamedh::with_large_stack(move || {
        let quoted = format!("(quote ({src}))");
        let host = eval(
            &format!("($run (lambda (x) (eval x $top)) {quoted})"),
            &world(),
        );
        let core = eval(
            &format!("($run (lambda (x) (core-eval (elaborate x))) {quoted})"),
            &world(),
        );
        assert_eq!(host, core, "{src}");
    });
}

/// `(elaborate 'SRC)` signals; return the error message (unquoted).
fn elab_err(src: &str) -> String {
    let src = src.to_string();
    lamedh::with_large_stack(move || {
        let printed = eval(
            &format!("(handler-case (elaborate (quote {src})) (error (c) (error-message c)))"),
            &world(),
        );
        printed
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&printed)
            .to_string()
    })
}

#[test]
fn fexpr_zero_params() {
    agree("((fexpr () 'ok))");
    // exactly no operands: any operand is the reference's own arity error
    agree("((fexpr () 'ok) 1)");
    agree("((fexpr () 'ok) 1 2)");
}

#[test]
fn fexpr_one_param_binds_the_whole_operand_list() {
    agree("((fexpr (x) x) 1 2 3)");
    agree("((fexpr (x) x))");
    agree("((fexpr (x) (car x)) (+ 1 2))");
    agree("((fexpr (x) (list x x)) 2 3)");
}

#[test]
fn fexpr_two_params() {
    agree("((fexpr (a b) (list a b)) 1 2)");
    agree("((fexpr (a b) a) 1)");
    agree("((fexpr (a b) a) 1 2 3)");
}

#[test]
fn fexpr_three_params() {
    agree("((fexpr (a b c) (list c b a)) 1 2 3)");
    agree("((fexpr (a b c) a) 1 2)");
    agree("((fexpr (a b c) a) 1 2 3 4)");
}

#[test]
fn fexpr_several_body_forms() {
    agree("((fexpr (x) 1 2 3) 9)");
    agree("((fexpr (a b) (list a) (list b)) 1 2)");
    // no body form: NIL, after the arity check
    agree("((fexpr (x)) 1 2)");
    agree("((fexpr (a b)) 1)");
}

#[test]
fn defexpr_root_with_and_without_docstring() {
    agree("(progn (defexpr f (a) (list a)) (f 1))");
    agree("(progn (defexpr f (a) \"doc\" (list a)) (f 1))");
    agree("(progn (defexpr f (a b) (list a b)) (f 1 2))");
    // the definition returns the symbol
    agree("(defexpr f (a) a)");
    // arity errors through apply/funcall carry the anonymous wording on both sides
    agree(
        "(progn (defexpr f (a b) a) (handler-case (apply f '(1 2 3)) (error (e) (error-message e))))",
    );
    agree("(progn (defexpr f (a b) a) (handler-case (funcall f 1) (error (e) (error-message e))))");
}

#[test]
fn fexpr_shadowed_and_captured_names() {
    // the parameter shadows an outer binding
    agree("(let ((x 1)) ((fexpr (x) x) 2))");
    // a parameter may name a global the body would otherwise call
    agree("(let ((car 5)) ((fexpr (car) car) 9))");
    // operands are taken apart by the primitives, whatever `car`, `cdr` and the
    // functions of the arity check are bound to around the fexpr
    agree("(let ((car cdr) (cdr car)) ((fexpr (a b) (list a b)) 1 2))");
    agree("(let ((length car) (error car) (concat car)) ((fexpr (a b) a) 1))");
    agree("((fexpr (car cdr) (list car cdr)) 1 2)");
    // the body's car still works when no parameter captures it
    agree("((fexpr (x) (car x)) '(1 2))");
    // the fresh operand symbol is uninterned: a body using any print name is safe
    agree("(let ((g0001 5)) ((fexpr (x) (list x g0001)) 1))");
}

#[test]
fn fexpr_that_evaluates_an_operand_with_eval() {
    agree("(progn (defexpr ev (x) (eval (car x))) (ev (+ 1 2)))");
    agree("(progn (defexpr ev (x) (eval (car x))) (let ((y 10)) (ev (+ y 5))))");
}

#[test]
fn fexpr_recursive() {
    agree(
        "(progn (def cnt 3)
                (defexpr r (n) (progn (setq cnt (- cnt 1)) (if (= cnt 0) 'done (r 'x))))
                (r 1))",
    );
}

#[test]
fn fexpr_through_apply_funcall_mapcar_wrap() {
    agree("(apply (fexpr (a b) (list a b)) '(1 2))");
    agree("(apply (fexpr (x) x) '(1 2))");
    agree("(funcall (fexpr (x) x) '(+ 1 2))");
    agree("(mapcar (fexpr (x) (list 'got x)) '(1 2 3))");
    agree("((wrap (fexpr (x) x)) 'a 'b)");
    agree("(funcall (wrap (fexpr (a b) (list a b))) 1 2)");
}

#[test]
fn fexpr_body_runs_in_the_definition_environment() {
    // a body that uses its caller's variables: the fexpr is defined in the
    // same frame, so it sees them through the definition environment
    agree("(let ((v 42)) ((fexpr (x) v) 1))");
    // ... but a caller's rebinding of a global is not visible
    agree(
        "(progn (def w 7) (defexpr k (x) (list x (eval 'w (the-environment)))) (let ((w 99)) (k 1)))",
    );
}

#[test]
fn fexpr_definition_time_errors() {
    for (src, msg) in [
        ("(fexpr)", "elaborate: fexpr requires a parameter list"),
        ("(fexpr x x)", "elaborate: fexpr takes no rest parameter"),
        (
            "(fexpr (a . b) a)",
            "elaborate: fexpr takes no rest parameter",
        ),
        (
            "(fexpr 5 x)",
            "elaborate: fexpr parameter list must be a proper list",
        ),
        (
            "(fexpr (1) 1)",
            "elaborate: fexpr parameters must be symbols",
        ),
        (
            "(fexpr (a a) a)",
            "elaborate: duplicate parameter in fexpr parameter list",
        ),
        (
            "(fexpr (t) t)",
            "elaborate: fexpr cannot rebind the constant T",
        ),
        ("(fexpr (:k) 1)", "elaborate: fexpr cannot bind a keyword"),
        (
            "(fexpr (&rest a) a)",
            "elaborate: fexpr takes no rest parameter",
        ),
    ] {
        let got = elab_err(src);
        assert!(
            got.starts_with(msg),
            "`{src}` signalled `{got}`, expected a message starting `{msg}`"
        );
    }
}

#[test]
fn defexpr_not_at_the_root_is_unsupported() {
    let got = elab_err("(let ((x 1)) (defexpr h (a) a))");
    assert!(got.contains("unsupported form"), "{got}");
    let got = elab_err("(lambda () (defexpr h (a) a))");
    assert!(got.contains("unsupported form"), "{got}");
}

#[test]
fn macro_stays_unsupported() {
    // Core has no macro value
    let got = elab_err("(macro (a) a)");
    assert!(got.contains("unsupported form"), "{got}");
}

#[test]
fn fexpr_parameter_that_is_a_dynamic_variable() {
    for call in [
        "((fexpr (*fx*) (rd)) 7)",
        "((fexpr (*fx* b) (list (rd) b)) 7 8)",
    ] {
        lamedh::with_large_stack(move || {
            let run = |how: &str| {
                let env = world();
                eval("(defdynamic *fx* 1) (def rd (lambda () *fx*))", &env);
                eval(&format!("(list {how} (rd))"), &env)
            };
            let host = run(call);
            let core = run(&format!("(core-eval (elaborate '{call}))"));
            assert_eq!(host, core, "{call}");
        });
    }
}
