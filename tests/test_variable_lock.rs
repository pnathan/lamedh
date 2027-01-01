//! `*variable-lock*`: a program cannot redefine a Core function while it is on
//! (#1163).

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{LispVal, Shared, eval_line, with_large_stack};
use test_helpers::env_with_stdlib;

fn locked(out: &str, name: &str) -> bool {
    out.contains(&format!(
        "{name} is a Core function and *variable-lock* is on"
    ))
}

/// Every form that can bind a global name, aimed at FILTER.
const REBINDS: &[&str] = &[
    "(def filter 1)",
    "(defun filter (lst pred) 1)",
    "(defun* filter (lst pred) 1)",
    "(defun* filter ((n int64)) n)",
    "(defun-typed (filter int64) ((n int64)) n)",
    "(declare-typed (filter int64) ((n int64)))",
    "(define ((filter 1)))",
    "(defmacro filter (x) x)",
    "(defexpr filter (x) x)",
    "(defvau filter (x e) x)",
    "(defdynamic filter 1)",
    "(defprotocol filter)",
    "(set 'filter 1)",
    "(setq filter 1)",
    "(cset 'filter 1)",
    "(csetq filter 1)",
    "(funcall (lambda (f) (setq filter f)) 1)",
    "(eval '(setq filter 1))",
];

#[test]
fn every_global_definition_form_is_refused_and_changes_nothing() {
    with_large_stack(|| {
        let observe = |env: &Shared<Environment>| {
            [
                "(filter #'evenp '(1 2 3 4))",
                "(filter #'evenp (list->array '(1 2 3 4)))",
                "(remove-if #'evenp '(1 2 3))",
                "(getp 'filter \"docstring\")",
                "(getp 'filter \"$keep-typed-edition\")",
                "(see-type 'filter)",
            ]
            .map(|src| eval_line(src, env))
        };
        let want = observe(&env_with_stdlib());
        for form in REBINDS {
            let env = env_with_stdlib();
            let out = eval_line(form, &env);
            assert!(locked(&out, "FILTER"), "{form}: {out}");
            assert_eq!(observe(&env), want, "after {form}");
        }
    });
}

#[test]
fn builtins_special_forms_and_generated_names_are_locked() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        for (form, name) in [
            ("(defun car (x) x)", "CAR"),
            ("(setq + *)", "+"),
            ("(defmacro if (x) x)", "IF"),
            ("(defrecord error (code int64))", "MAKE-ERROR"),
            ("(defun defrecord (x) x)", "DEFRECORD"),
        ] {
            let out = eval_line(form, &env);
            assert!(locked(&out, name), "{form}: {out}");
        }
    });
}

#[test]
fn local_names_instances_and_other_globals_are_free() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        for (form, want) in [
            ("(let ((filter 3)) (setq filter 4) filter)", "4"),
            ("((lambda (car) (+ car 1)) 1)", "2"),
            ("(let ((x 1)) (def filter 5) filter)", "5"),
            (
                "(progn (defun mine (x) 1) (defun mine (x) 2) (mine 0))",
                "2",
            ),
            (
                "(progn (setq *print-base-of-mine* 1) *print-base-of-mine*)",
                "1",
            ),
            (
                "(progn (defrecord bag (items any))
                   (definstance filter ((f any) (b bag)) any 'bagged)
                   (filter #'evenp (make-bag ())))",
                "BAGGED",
            ),
            // A library outside the Core keeps its names open.
            ("(progn (defun sgrep (x) 'mine) (sgrep 1))", "MINE"),
        ] {
            assert_eq!(eval_line(form, &env), want, "{form}");
        }
    });
}

#[test]
fn the_lock_can_be_turned_off_and_on() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        assert_eq!(
            eval_line(
                "(without-variable-lock (defun second (x) 'a) (defun third (x) 'b))",
                &env
            ),
            "THIRD"
        );
        assert_eq!(eval_line("(list (second 1) (third 1))", &env), "(A B)");
        // On again afterwards, also after an error inside.
        assert!(locked(&eval_line("(defun second (x) 'c)", &env), "SECOND"));
        eval_line("(without-variable-lock (error \"stop\"))", &env);
        assert!(locked(&eval_line("(defun second (x) 'c)", &env), "SECOND"));

        eval_line("(setq *variable-lock* ())", &env);
        assert_eq!(
            eval_line("(progn (defun second (x) 'c) (second 1))", &env),
            "C"
        );
        eval_line("(setq *variable-lock* t)", &env);
        assert!(locked(&eval_line("(defun second (x) 'd)", &env), "SECOND"));
    });
}

#[test]
fn library_tools_that_rebind_names_still_work_on_core_functions() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        assert_eq!(
            eval_line(
                "(progn (trace 'second) (untrace 'second) (second '(1 2)))",
                &env
            ),
            "2"
        );
    });
}

#[test]
fn which_worlds_have_the_lock() {
    with_large_stack(|| {
        for (world, env) in [
            ("stdlib", Environment::with_stdlib()),
            ("stdlib fresh", Environment::with_stdlib_fresh()),
            ("core", Environment::with_core()),
            ("prelude", Environment::with_prelude()),
        ] {
            let out = eval_line("(defun filter (x) x)", &env);
            assert!(locked(&out, "FILTER"), "{world}: {out}");
        }
        // No library to protect, and no variable.
        let naked = Environment::naked();
        assert_eq!(eval_line("(def car 1)", &naked), "CAR");

        // A Core file loaded later is locked too; the program's own names
        // are not.
        let env = Environment::with_prelude();
        eval_line("(defun my-own (x) 1)", &env);
        eval_line("(require 'condensation)", &env);
        let out = eval_line("(defun defrecord (x) x)", &env);
        assert!(locked(&out, "DEFRECORD"), "{out}");
        assert_eq!(eval_line("(defun my-own (x) 2)", &env), "MY-OWN");
    });
}

/// The embedding API is the host's own authority.
#[test]
fn a_host_may_replace_a_core_function() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        env.register_fn("second", |_, _| Ok(LispVal::Number(7)));
        assert_eq!(eval_line("(second '(1 2))", &env), "7");
    });
}

#[test]
fn import_of_a_module_that_exports_a_core_name_needs_the_lock_off() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        let out = eval_line("(import regex)", &env);
        assert!(locked(&out, "FIND"), "{out}");
        assert_eq!(eval_line("(find 2 '(1 2 3))", &env), "2");
        assert_eq!(
            eval_line("(regex:find \"b+\" \"abbc\")", &env),
            "(\"bb\" 1 3)"
        );
        eval_line("(without-variable-lock (import regex))", &env);
        assert_eq!(eval_line("(find \"b+\" \"abbc\")", &env), "(\"bb\" 1 3)");
    });
}

#[test]
fn a_special_form_name_cannot_be_assigned() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        // IF has no value, so the first assignment would create one.
        assert!(locked(&eval_line("(setq if 1)", &env), "IF"));
        assert_eq!(eval_line("(boundp 'if)", &env), "()");
        assert_eq!(eval_line("(let ((if 1)) (setq if 2) if)", &env), "2");
    });
}

/// `defun*` writes the typed registry, which compiled callers everywhere read,
/// so it is refused inside a `let` too.
#[test]
fn a_local_typed_definition_is_refused() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        for form in [
            "(let () (defun* second (x) x) (second 7))",
            "(let () (defun-typed (second int64) ((x int64)) x))",
        ] {
            assert!(locked(&eval_line(form, &env), "SECOND"), "{form}");
        }
        assert_eq!(eval_line("(second '(1 2))", &env), "2");
    });
}

#[test]
fn an_instance_of_the_library_is_not_replaced() {
    with_large_stack(|| {
        let env = env_with_stdlib();
        let form = "(definstance length ((s string)) int64 42)";
        assert!(locked(&eval_line(form, &env), "$LENGTH@STRING"));
        assert_eq!(eval_line("(length \"ab\")", &env), "2");
        eval_line(&format!("(without-variable-lock {form})"), &env);
        assert_eq!(eval_line("(length \"ab\")", &env), "42");
    });
}
