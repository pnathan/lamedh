//! Duplicate parameter names are definition-time errors (#803).
//!
//! `(lambda (x x) x)` was accepted, and the slot path and the tree-walker
//! bound the two `x` slots in different orders, so `(f 1 2)` returned
//! different values depending on the call path.
mod test_helpers;
use lamedh::eval_line;
use test_helpers::env_with_stdlib;

fn assert_dup_error(src: &str, env: &lamedh::Shared<lamedh::environment::Environment>) {
    let out = eval_line(src, env);
    assert!(
        out.contains("duplicate parameter"),
        "expected duplicate-parameter error for {src}, got {out}"
    );
}

#[test]
fn duplicate_lambda_params_rejected() {
    let env = env_with_stdlib();
    assert_dup_error("(lambda (x x) x)", &env);
    assert_dup_error("(defun dup803-f (x y x) x)", &env);
    // Rest parameter colliding with a fixed parameter, both spellings.
    assert_dup_error("(lambda (x &rest x) x)", &env);
    assert_dup_error("(lambda (x . x) x)", &env);
    // Distinct parameters still work on every call path.
    eval_line("(defun dup803-g (x y) (list x y))", &env);
    assert_eq!(eval_line("(dup803-g 1 2)", &env), "(1 2)");
    eval_line("(defun dup803-h (x &rest y) (list x y))", &env);
    assert_eq!(eval_line("(dup803-h 1 2 3)", &env), "(1 (2 3))");
}

#[test]
fn duplicate_macro_fexpr_vau_params_rejected() {
    let env = env_with_stdlib();
    assert_dup_error("(macro (x x) x)", &env);
    assert_dup_error("(macro (x &rest x) x)", &env);
    assert_dup_error("(fexpr (x x) x)", &env);
    // vau: operand and environment parameter equal.
    assert_dup_error("(vau (x x) x)", &env);
    // Distinct operative parameters still work.
    assert_eq!(eval_line("((vau (ops env) (car ops)) 42)", &env), "42");
}

#[test]
fn gensym_and_interned_twin_are_distinct_binders() {
    // A gensym and an interned symbol with the same printed name bind
    // separately (#285), so pairing them is not a duplicate.
    let env = env_with_stdlib();
    let out = eval_line(
        "(progn (setq dup803-g (gensym)) \
           (setq dup803-twin (intern (princ-to-string dup803-g))) \
           ((eval (list 'lambda (list dup803-g dup803-twin) dup803-g)) 1 2))",
        &env,
    );
    assert_eq!(out, "1");
    let out = eval_line(
        "((eval (list 'vau (list dup803-g dup803-twin) (list 'car dup803-g))) 42)",
        &env,
    );
    assert_eq!(out, "42");
    // The same gensym twice is still a duplicate.
    let out = eval_line(
        "(eval (list 'lambda (list dup803-g dup803-g) dup803-g))",
        &env,
    );
    assert!(out.contains("duplicate parameter"), "got {out}");
}

#[test]
fn rejected_defmacro_defexpr_keep_old_docstring_and_callable() {
    // A duplicate-parameter replacement is refused; it must not leave its
    // docstring attached to the symbol while the old callable stays live.
    let env = env_with_stdlib();
    eval_line("(defmacro dup803-m (x) \"old macro\" x)", &env);
    assert_dup_error("(defmacro dup803-m (x x) \"new macro\" x)", &env);
    assert_eq!(
        eval_line("(getp 'dup803-m \"docstring\")", &env),
        "\"old macro\""
    );
    assert_eq!(eval_line("(dup803-m 7)", &env), "7");

    eval_line("(defexpr dup803-e (x) \"old fexpr\" x)", &env);
    assert_dup_error("(defexpr dup803-e (x x) \"new fexpr\" x)", &env);
    assert_eq!(
        eval_line("(getp 'dup803-e \"docstring\")", &env),
        "\"old fexpr\""
    );
    assert_eq!(eval_line("(dup803-e 7)", &env), "(7)");
}
