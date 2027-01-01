//! The price of new code (`docs/fuel.md` F8, F9): a form costs its size when it
//! enters, a macro call is expanded once, and a definition has a fixed price.

use lamedh::environment::Environment;
use lamedh::evaluator::{eval, kernel_fuel_remaining, set_kernel_fuel};
use lamedh::{Shared, eval_line, reader, with_large_stack};

const BUDGET: u64 = 1_000_000_000;

/// The units that evaluating the whole form `src` takes.
fn units(src: &str, env: &Shared<Environment>) -> u64 {
    let form = reader::read(src, env).expect(src);
    set_kernel_fuel(Some(BUDGET));
    let result = eval(&form, env);
    let left = kernel_fuel_remaining().expect("still armed");
    set_kernel_fuel(None);
    result.unwrap_or_else(|e| panic!("{src}: {e:?}"));
    BUDGET - left
}

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    eval_line("(defmacro plus1 (x) (list '+ x 1))", &env);
    env
}

#[test]
fn a_form_costs_its_size_when_it_enters() {
    with_large_stack(|| {
        let env = world();
        for (src, want) in [
            ("1", 1),
            ("(+ 1 2)", 3 + 4),
            // A part that is never reached counts.
            ("(if t 1 (list 1 2 3))", 4 + 4 + 3),
            ("(progn (+ 1 2) (+ 1 2))", 9 + 1 + 4 + 4),
            // `eval` pays for the form it is given, not the `(eval ...)` form.
            ("(eval '(+ 1 2))", (2 + 2 + 3) + 3 + 3 + 4),
            (
                "(eval (list '+ 1 2))",
                (2 + 4 + 2) + 2 + (1 + 1 + 3) + 3 + 4,
            ),
            // A string costs a unit for each 32 bytes.
            (
                "(car '(\"0123456789012345678901234567890123\"))",
                (2 + 2 + 1 + 2) + 3,
            ),
        ] {
            assert_eq!(units(src, &env), want, "{src}");
        }
    });
}

#[test]
fn a_macro_call_is_expanded_and_paid_for_once() {
    with_large_stack(|| {
        let env = world();
        let rounds = |n: u32| {
            let src = format!("(let ((i 0)) (while (< i {n}) (setq i (plus1 i))))");
            units(&src, &env)
        };
        // A round: the test (4), SETQ, the macro call, and its expansion (4).
        assert_eq!(rounds(2) - rounds(1), 4 + 1 + 1 + 4);
        assert_eq!(rounds(20) - rounds(10), 100);
        // The expansion is new code: twice its size, one step for each part.
        eval_line("(defmacro twice (x) (list 'progn x x))", &env);
        let small = units("(twice (+ 1 2))", &env);
        let large = units("(twice (+ 1 2 3))", &env);
        assert_eq!(large - small, 1 + 2 + 2);
        // The expander's work is paid for by the definition that contains the
        // call, not by the calls of the function.
        eval_line(
            "(defmacro slow (x) (let ((i 0)) (progn (while (< i 1000) (setq i (+ i 1))) x)))",
            &env,
        );
        assert!(units("(defun f (x) (slow x))", &env) > 9_000);
        assert!(units("(f 1)", &env) < 10);
    });
}

#[test]
fn a_definition_costs_two_units() {
    with_large_stack(|| {
        let env = world();
        for (src, want) in [
            ("(def f (lambda (x) x))", 7 + 2),
            ("(defun f (x) x)", 5 + 2),
            ("(defun f (x) (list x x x x))", 10 + 2),
            ("(defun f (x) (declare (no-compile)) x)", 9 + 2),
            ("(defun f (x &optional (y 2) &key (z 3)) x)", 13 + 2),
            ("(defun f (&optional a b c d e g h i j k) 1)", 15 + 2),
            ("(defun f (&key a b c d e g h i j k) 1)", 15 + 2),
            ("(let ((y 1)) (defun f (x) y))", 11 + 2 + 2),
            ("(defmacro m (x) x)", 5 + 2),
            ("(defexpr m (x) x)", 5 + 2),
            // The types are checked at every evaluation.
            ("(defun* f ((x int64)) x)", 7 + 2 + 7),
            ("(defun-typed (f int64) ((x int64)) x)", 9 + 2 + 9),
        ] {
            assert_eq!(units(src, &env), want, "{src}");
        }
        // Evaluated again, a definition costs 2 more, without its macros.
        let rounds = |n: u32| {
            let src = format!(
                "(let ((i 0)) (while (< i {n}) (progn (defun f (x) (plus1 x)) (setq i (+ i 1)))))"
            );
            units(&src, &env)
        };
        assert_eq!(rounds(2) - rounds(1), 4 + 1 + 2 + 5);
        assert_eq!(rounds(9) - rounds(2), 7 * 12);
    });
}

/// `defun` runs library functions that a program can redefine. Then it costs
/// what any macro call costs.
#[test]
fn a_program_cannot_hide_work_in_a_definition() {
    with_large_stack(|| {
        let count = "(let ((i 0)) (while (< i 1000) (setq i (+ i 1))))";
        for change in [
            format!("(def $defun-auto-compile (lambda (name) {count}))"),
            format!("(def $params-extended-p (lambda (ps) (progn {count} nil)))"),
            format!(
                "(progn (def putp-was putp) (def putp (lambda (a b c) (progn {count} (putp-was a b c)))))"
            ),
        ] {
            let env = world();
            eval_line("(setq *variable-lock* ())", &env);
            eval_line(&change, &env);
            let cost = units("(defun f (x) x)", &env);
            assert!((9_000..18_300).contains(&cost), "{change}: {cost}");
        }
        // A binding around the call.
        let env = world();
        let src = format!("(let ((putp (lambda (a b c) {count}))) (defun f (x) x))");
        assert!(units(&src, &env) > 9_000);
        // The checker, when the program asks for it.
        eval_line("(hm-check-policy! 'eager)", &env);
        assert!(units("(defun f (x) (car (cons x x)))", &env) > 5_000);
        eval_line("(hm-check-policy! 'lazy)", &env);
        assert_eq!(units("(defun f (x) x)", &env), 7);
    });
}

#[test]
fn a_definition_never_adds_to_the_budget() {
    with_large_stack(|| {
        // A fence, and in it a macro call, inside the work of a definition.
        let env = world();
        for form in [
            "(defmacro m () 1)",
            "(def $params-extended-p (lambda (ps) (progn (with-fuel 100 (eval '(m))) nil)))",
        ] {
            eval_line(form, &env);
        }
        let out = eval_line(
            "(with-fuel 2000 (eval '(while t (eval '(defun f (x) x)))))",
            &env,
        );
        assert!(out.contains("fuel exhausted"), "{out}");
        // A macro of the body that redefines what the definition calls next.
        for then in ["(with-fuel 100 (eval '(m)))", "(while t 1)"] {
            let env = world();
            eval_line("(defmacro m () 1)", &env);
            let evil = format!(
                "(defmacro evil () (progn (setq $defun-auto-compile (lambda (n) {then})) 1))"
            );
            eval_line(&evil, &env);
            let out = eval_line(
                "(with-fuel 2000 (eval '(defun f () (evil))) (eval '(while t 1)))",
                &env,
            );
            assert!(out.contains("fuel exhausted"), "{then}: {out}");
        }
        // The same in a library macro that typed code uses.
        let env = world();
        for form in [
            "(defmacro m () 1)",
            "(def orig case-clause->cond-clause)",
            "(def case-clause->cond-clause
               (lambda (k c) (progn (with-fuel 100 (eval '(m))) (orig k c))))",
        ] {
            eval_line(form, &env);
        }
        let typed = "(defun-typed (g int64) ((x int64)) (case x (1 2) (t 3)))";
        assert_eq!(units(typed, &env), 17 + 2 + 17);
        // The budget is intact after a fence in a macro of the body.
        let env = world();
        eval_line(
            "(defmacro fenced (x) (progn (with-fuel 50 (list 1 2)) x))",
            &env,
        );
        let plain = units("(with-fuel 50 (list 1 2))", &env) - 6;
        assert_eq!(
            units("(defun f (x) (fenced x))", &env),
            7 + 2 + (1 + plain + 1)
        );
        // A macro in the body that runs out stops the definition.
        eval_line("(defmacro endless (x) (while t 1))", &env);
        let out = eval_line("(with-fuel 1000 (eval '(defun f (x) (endless x))))", &env);
        assert!(out.contains("fuel exhausted"), "{out}");
    });
}
