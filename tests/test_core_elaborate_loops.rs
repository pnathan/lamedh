//! #811: `while`, `for`, `function`, quasiquote and `defmacro` elaborate to Core,
//! and `core-eval` of the term agrees with `eval` of the form.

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
               (progn (dolist (x forms) (setq r (funcall f x))) (list 'ok r))
               (error (c) (list 'err)))))",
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
/// not seen by the other.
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

#[test]
fn while_loops() {
    agree("(let ((i 0) (a 0)) (while (< i 5) (setq a (+ a i)) (setq i (+ i 1))) (list i a))");
    agree("(while nil (error \"never\"))");
    agree("(let ((i 0)) (while (< (setq i (+ i 1)) 3)) i)");
    agree("(block b (while t (return-from b 7)))");
}

#[test]
fn while_runs_in_constant_stack() {
    agree("(let ((i 0)) (while (< i 30000) (setq i (+ i 1))) i)");
}

#[test]
fn for_loops() {
    agree("(let ((a nil)) (for (i 1 4) (setq a (cons i a))) a)");
    agree("(let ((a nil)) (for (i 10 1 -3) (setq a (cons i a))) a)");
    agree("(for (i 3 1) (error \"never\"))");
    agree("(let ((a nil)) (for (i 1 3) (setq a (cons i a)) (setq i 100)) a)");
    // one frame, shared by every closure made in the body
    agree("(let ((a nil)) (for (i 1 3) (setq a (cons (lambda () i) a))) (mapcar #'funcall a))");
    // no overflow at either end of the fixnum range
    agree(
        "(let ((n 0)) (for (i 9223372036854775805 9223372036854775807) (setq n (+ n 1)))
           (list n (flag-set-p 'overflow)))",
    );
    agree(
        "(let ((n 0)) (for (i -9223372036854775806 -9223372036854775808 -1) (setq n (+ n 1)))
           (list n (flag-set-p 'overflow)))",
    );
    agree("(for (i 1 3 0) i)");
    agree("(for (i 1 \"a\") i)");
    agree("(for (i 1 (quote x)) i)");
    // one form: `core-eval` of a `defdynamic` does not mark the symbol for a
    // later `elaborate` call
    agree(
        "(progn (defdynamic *k* 9) (def rd (lambda () *k*)) (def acc nil)
           (for (*k* 1 3) (setq acc (cons (rd) acc))) (list acc *k*))",
    );
}

#[test]
fn function_forms() {
    agree("(funcall (function (lambda (x) (+ x 1))) 2)");
    agree("(funcall #'car '(1 2))");
    agree("(let ((f (lambda () 7))) (funcall #'f))");
    agree("(let ((v 5)) (function v))");
    agree("(function no-such-function)");
}

#[test]
fn quasiquote_forms() {
    agree("(let ((x 1) (y '(2 3))) `(a ,x ,@y . ,x))");
    agree("`(1 ,@nil ,@'(2) 3)");
    agree("`(,@'(1 2))");
    agree("`(a `(b ,(+ 1 2)))");
    agree("`(a . ,@x)");
    agree("`(a ,@5)");
    // a fresh structure on every evaluation
    agree("(defun q () `(a b)) (eq (q) (q))");
}

#[test]
fn defmacro_forms() {
    agree("(defmacro twice (a) (list '+ a a)) (twice 4)");
    agree("(defmacro ls (&rest a) \"doc\" `(list ,@a)) (ls 1 2 3)");
    // a macro made by one run-time `eval` is usable by the next
    agree("(progn (eval '(defmacro m1 () 1)) (eval '(m1)))");
}

/// A use in the same form as the definition would be elaborated before the
/// macro exists, so it is refused rather than compiled as a function call.
#[test]
fn defmacro_and_use_in_one_form_is_refused() {
    lamedh::with_large_stack(|| {
        let env = world();
        let msg = eval(
            "(handler-case (elaborate '(progn (defmacro m () 1) (m)))
               (error (c) (error-message c)))",
            &env,
        );
        assert!(msg.contains("unsupported form"), "{msg}");
    });
}
