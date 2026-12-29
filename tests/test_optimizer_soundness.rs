//! `OPTIMIZE-FORM` and `OPTIMIZE` must not change what a program does
//! (#786, #787, #788): a differential table and a generated-form property.

mod test_helpers;
use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};
use test_helpers::env_with_stdlib;

fn setup() -> Shared<Environment> {
    let env = env_with_stdlib();
    for form in [
        "(defexpr fx (args) (car args))",
        "(def vv ($vau (x e) (car x)))",
        "(defmacro mq (x) (list 'quote x))",
        "(def q 3)",
        "(def y 1)",
        "(def n 0)",
        "(defdynamic *d* 0)",
        "(defun rd () *d*)",
        "(def *log* nil)",
        "(defun note (x) (setq *log* (cons x *log*)) x)",
    ] {
        eval_line(form, &env);
    }
    env
}

/// The value (or error) of `form`, with the effects it had on the globals.
fn observe(env: &Shared<Environment>, form: &str) -> String {
    eval_line("(progn (setq y 1) (setq n 0) (setq *log* nil))", env);
    let value = eval_line(form, env);
    let effects = eval_line("(list y n *log*)", env);
    format!("{value} {effects}")
}

fn assert_agree(env: &Shared<Environment>, form: &str) {
    let plain = observe(env, form);
    for optimizer in ["optimize-form", "optimize"] {
        let optimized = observe(env, &format!("(eval ({optimizer} '{form}))"));
        assert_eq!(plain, optimized, "{optimizer} changed {form}");
    }
}

#[test]
fn non_code_positions_are_left_alone() {
    let env = setup();
    for form in [
        "(fx (+ 1 2))",
        "(vv (* q 0))",
        "(mq (+ 1 2))",
        "(case 'progn (progn 'matched) (t 'nope))",
        "(case 'if (if 1 2 3) (t 'other))",
        "(case 'quote (quote 'q) (t 'other))",
        "`(progn 1 2 (+ 1 2) ,(+ 1 2))",
        "(let ((x 5)) (list x 'x))",
        "(funcall (let ((x 5)) (lambda (x) x)) 9)",
        "(let ((car (cons 1 2))) car)",
    ] {
        assert_agree(&env, form);
    }
}

#[test]
fn let_keeps_evaluation_count_order_and_scope() {
    let env = setup();
    for form in [
        "(let ((x y)) (progn (setq y 5) x))",
        "(let ((x y)) (let ((y 2)) (list x y)))",
        "(let ((x (note 'first))) (list (note 'second) x))",
        "(let ((x (setq n (+ n 1)))) (dotimes (i 3) x) n)",
        "(let ((*d* 7)) (rd))",
        "(let ((x 1)) (eval 'x))",
        "(let ((x 1)) (setq x 2) x)",
        "(let ((x 1) (z (setq y 5))) (list x z))",
        "(let ((x y) (z (setq y 5))) (list x z))",
        "(let ((x zz)) 1)",
        "(let ((x (car 5))) 1)",
        "(let ((t 1)) 2)",
        "(let ((x (+ y 1))) (* x 2))",
        "(let ((a 1)) (let ((b 2)) (setq y b) (+ a b)))",
        "(let ((a 1)) (let ((b (rd))) (list a b) b))",
        "(let ((x (car (cons 1 2)))) (if nil x 0))",
    ] {
        assert_agree(&env, form);
    }
}

#[test]
fn rules_and_identities_respect_errors_shadowing_and_types() {
    let env = setup();
    for form in [
        "(let ((a (list 1 2 3))) (eq (append a nil) a))",
        "(append 5 nil)",
        "(let ((car (lambda (x) 'mycar))) (car (cons 1 2)))",
        "(let* ((car (lambda (x) 'mycar))) (car (cons 1 2)))",
        "(labels ((car (x) 'mycar)) (car (cons 1 2)))",
        "(let ((+ -)) (+ 5 1))",
        "(* (note 7) 0)",
        "(* 1.5 0)",
        "(* \"a\" 0)",
        "(+ -0.0 0)",
        "(+ \"a\" 0)",
        "(progn (car 5) 'ok)",
        "(progn zz 'ok)",
    ] {
        assert_agree(&env, form);
    }
}

#[test]
fn redefinitions_and_malformed_forms_keep_their_meaning() {
    for form in [
        "(progn (defun car (x) 99) (car (cons 1 2)))",
        "(progn (setq + -) (+ 5 1))",
        "(let ((x (progn (setq car cdr) '(1 2)))) (car x))",
        "(progn (quote 1 2) 3)",
        "(let ((u (quote 1 2))) 3)",
        "(progn (lambda 5 1) 2)",
        "(progn (lambda (t) 1) 2)",
        "(for (i . 1) i)",
    ] {
        let env = setup();
        let plain = observe(&env, form);
        let env = setup();
        let optimized = observe(&env, &format!("(eval (optimize-form '{form}))"));
        assert_eq!(plain, optimized, "optimize-form changed {form}");
    }
    // The return type and function name are not variables of the body.
    let env = setup();
    assert_eq!(
        eval_line(
            "(optimize-form '(defun-typed (f int64) ((x int64)) (progn int64 x)))",
            &env
        ),
        "(DEFUN-TYPED (F INT64) ((X INT64)) (PROGN INT64 X))"
    );
}

/// Whatever is written under an operative head comes back unchanged.
#[test]
fn operative_operands_are_returned_as_written() {
    let env = setup();
    let leaves = ["1", "0", "q", "y", "nil", "'z"];
    let heads = ["+", "*", "progn", "if", "car", "cons", "append", "list"];
    let mut state: u64 = 0x786;
    let mut next = move |n: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % n
    };
    fn gen_form(
        next: &mut impl FnMut(usize) -> usize,
        heads: &[&str],
        leaves: &[&str],
        depth: u32,
    ) -> String {
        if depth == 0 || next(4) == 0 {
            return leaves[next(leaves.len())].to_string();
        }
        if next(5) == 0 {
            let init = gen_form(next, heads, leaves, depth - 1);
            let body = gen_form(next, heads, leaves, depth - 1);
            return format!("(let ((x {init})) {body})");
        }
        let mut form = format!("({}", heads[next(heads.len())]);
        for _ in 0..1 + next(3) {
            form.push(' ');
            form.push_str(&gen_form(next, heads, leaves, depth - 1));
        }
        form.push(')');
        form
    }
    for i in 0..300 {
        let operator = ["fx", "vv", "mq", "unknown-operator"][i % 4];
        let operand = gen_form(&mut next, &heads, &leaves, 4);
        let form = format!("({operator} {operand})");
        for optimizer in ["optimize-form", "optimize"] {
            assert_eq!(
                eval_line(&format!("(equal ({optimizer} '{form}) '{form})"), &env),
                "T",
                "{optimizer} rewrote {form}"
            );
        }
    }
}

#[test]
fn defun_typed_identities_need_an_int64_parameter() {
    let env = setup();
    let optimized = |form: &str| eval_line(&format!("(optimize-form '{form})"), &env);
    assert_eq!(
        optimized("(defun-typed (f int64) ((x int64)) (* (+ x 0) 1))"),
        "(DEFUN-TYPED (F INT64) ((X INT64)) X)"
    );
    // A float may be -0.0, and a rebound name has whatever type it is given.
    let float = "(defun-typed (f float64) ((x float64)) (+ x 0))";
    assert_eq!(
        optimized(float),
        "(DEFUN-TYPED (F FLOAT64) ((X FLOAT64)) (+ X 0))"
    );
    assert_eq!(
        optimized("(defun-typed (f float64) ((x int64)) (let ((x 1.5)) (* x 1)))"),
        "(DEFUN-TYPED (F FLOAT64) ((X INT64)) (* 1.5 1))"
    );
}
