mod test_helpers;
use lamedh::{eval_line, load_file};
use test_helpers::env_with_stdlib;

#[test]
fn test_defdynamic_basic() {
    let env = env_with_stdlib();

    // Test basic defdynamic
    let result = eval_line("(defdynamic *test* 42)", &env);
    assert_eq!(result, "*TEST*");

    let result = eval_line("*test*", &env);
    assert_eq!(result, "42");
}

#[test]
fn test_defvar_alias() {
    let env = env_with_stdlib();

    let result = eval_line("(defvar *var* 100)", &env);
    assert_eq!(result, "*VAR*");

    let result = eval_line("*var*", &env);
    assert_eq!(result, "100");
}

#[test]
fn test_dynamic_binding_with_let() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *x* 'global)", &env);
    eval_line("(defun get-x () *x*)", &env);

    let result = eval_line("(get-x)", &env);
    assert_eq!(result, "GLOBAL");

    let result = eval_line("(let ((*x* 'local)) (get-x))", &env);
    assert_eq!(result, "LOCAL");

    let result = eval_line("(get-x)", &env);
    assert_eq!(result, "GLOBAL");
}

#[test]
fn test_nested_dynamic_bindings() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *level* 0)", &env);
    eval_line("(defun get-level () *level*)", &env);

    let result = eval_line("(get-level)", &env);
    assert_eq!(result, "0");

    let result = eval_line("(let ((*level* 1)) (get-level))", &env);
    assert_eq!(result, "1");

    let result = eval_line("(let ((*level* 1)) (let ((*level* 2)) (get-level)))", &env);
    assert_eq!(result, "2");

    // After exiting LETs, should be back to global
    let result = eval_line("(get-level)", &env);
    assert_eq!(result, "0");
}

#[test]
fn test_setq_on_dynamic_variable() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *counter* 0)", &env);
    eval_line("(defun inc () (setq *counter* (+ *counter* 1)))", &env);

    eval_line("(inc)", &env);
    let result = eval_line("*counter*", &env);
    assert_eq!(result, "1");

    // SETQ in LET should modify the local binding, not global
    // Note: LET only supports single body expression, use progn for multiple
    let result = eval_line("(let ((*counter* 10)) (progn (inc) (inc) *counter*))", &env);
    assert_eq!(result, "12");

    // Global should be unchanged
    let result = eval_line("*counter*", &env);
    assert_eq!(result, "1");
}

#[test]
fn test_lexical_vs_dynamic() {
    let env = env_with_stdlib();

    // Lexical variable
    eval_line("(def lex 'global)", &env);
    eval_line("(def get-lex (lambda () lex))", &env);

    // Dynamic variable
    eval_line("(defdynamic *dyn* 'global)", &env);
    eval_line("(def get-dyn (lambda () *dyn*))", &env);

    // Test from different binding context
    // Lexical should see original binding
    let result = eval_line("(get-lex)", &env);
    assert_eq!(result, "GLOBAL");

    // Dynamic should see current binding
    let result = eval_line("(let ((*dyn* 'local)) (get-dyn))", &env);
    assert_eq!(result, "LOCAL");

    // Lexical is unchanged by LET on same name (creates new binding)
    let result = eval_line("(let ((lex 'local)) (get-lex))", &env);
    assert_eq!(result, "GLOBAL");
}

#[test]
fn test_dynamic_across_multiple_functions() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *context* 'global)", &env);
    eval_line("(defun inner () *context*)", &env);
    eval_line("(defun middle () (inner))", &env);
    eval_line(
        "(defun outer () (let ((*context* 'outer-bound)) (middle)))",
        &env,
    );

    let result = eval_line("(outer)", &env);
    assert_eq!(result, "OUTER-BOUND");

    let result = eval_line("(inner)", &env);
    assert_eq!(result, "GLOBAL");
}

#[test]
fn test_dynamic_with_recursive_function() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *depth* 0)", &env);
    eval_line(
        "(defun max-depth (n) (if (zerop n) *depth* (let ((*depth* (+ *depth* 1))) (max-depth (- n 1)))))",
        &env,
    );

    let result = eval_line("(max-depth 5)", &env);
    assert_eq!(result, "5");

    // Global should be unchanged
    let result = eval_line("*depth*", &env);
    assert_eq!(result, "0");
}

#[test]
fn test_docstring_on_dynamic_variable() {
    let env = env_with_stdlib();

    eval_line(
        "(defdynamic *documented* 42 \"This is a test variable\")",
        &env,
    );

    let result = eval_line("(getp '*documented* \"docstring\")", &env);
    assert_eq!(result, "\"This is a test variable\"");
}

#[test]
fn test_multiple_dynamic_variables() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *a* 1)", &env);
    eval_line("(defdynamic *b* 2)", &env);
    eval_line("(defun sum-ab () (+ *a* *b*))", &env);

    let result = eval_line("(sum-ab)", &env);
    assert_eq!(result, "3");

    let result = eval_line("(let ((*a* 10) (*b* 20)) (sum-ab))", &env);
    assert_eq!(result, "30");

    let result = eval_line("(sum-ab)", &env);
    assert_eq!(result, "3");
}

#[test]
fn test_dynamic_with_funcall() {
    let env = env_with_stdlib();

    eval_line("(defdynamic *multiplier* 2)", &env);
    eval_line("(defun double (x) (* x *multiplier*))", &env);

    let result = eval_line("(funcall #'double 5)", &env);
    assert_eq!(result, "10");

    let result = eval_line("(let ((*multiplier* 10)) (funcall #'double 5))", &env);
    assert_eq!(result, "50");
}

#[test]
fn test_run_comprehensive_lisp_tests() {
    let env = env_with_stdlib();

    // This will run all the tests in the Lisp file
    // The file should complete without errors
    let result = load_file("tests/dynamic_variables_test.lisp", &env);
    assert!(
        result.is_ok(),
        "Dynamic variables test file should run without errors: {:?}",
        result
    );
}

#[test]
fn test_duplicate_dynamic_params_restore_global_lifo() {
    let env = env_with_stdlib();
    eval_line("(defdynamic *dupx* 0)", &env);

    eval_line("((lambda (*dupx* *dupx*) *dupx*) 1 2)", &env);
    assert_eq!(eval_line("*dupx*", &env), "0");

    // &rest variant of the same shape
    eval_line("((lambda (*dupx* &rest *dupx*) *dupx*) 1 2)", &env);
    assert_eq!(eval_line("*dupx*", &env), "0");

    // apply path
    eval_line("(apply (lambda (*dupx* *dupx*) *dupx*) '(3 4))", &env);
    assert_eq!(eval_line("*dupx*", &env), "0");
}

#[test]
fn test_late_defdynamic_keeps_earlier_compiled_let_lexical() {
    // #800/#819: specialness is consulted when a form is elaborated. A
    // function defined before a proclamation keeps its lexical binding AND
    // its lexical references; the late proclamation changes nothing already
    // elaborated.
    let env = env_with_stdlib();
    eval_line("(def f (lambda () (let ((x 5)) x)))", &env);
    eval_line("(defdynamic x 1)", &env);
    // The compiled function reads its lexical binding...
    assert_eq!(eval_line("(f)", &env), "5");
    // ...while a reference elaborated after the proclamation reads the
    // dynamic cell.
    assert_eq!(eval_line("(list (f) x)", &env), "(5 1)");
    // A LET elaborated after the proclamation binds dynamically, as before.
    assert_eq!(eval_line("(let ((x 5)) x)", &env), "5");
    assert_eq!(eval_line("(list (f) (let ((x 5)) x))", &env), "(5 5)");
}

#[test]
fn test_late_defvar_does_not_break_stdlib_compiled_earlier() {
    // #800: (defvar n 0) must not break char-at — its let-bound n was
    // compiled lexically when the library loaded, so the user declaration
    // cannot redirect the library's references to the dynamic cell.
    let env = env_with_stdlib();
    eval_line("(defvar n 0)", &env);
    assert_eq!(eval_line("(char-at \"hello\" 2)", &env), "\"l\"");
}

#[test]
fn test_late_defdynamic_setq_writes_the_lexical_binding() {
    // #800/#819: setq inside a function defined before the proclamation
    // writes the lexical binding, so writes and reads agree and the global
    // dynamic cell is left alone.
    let env = env_with_stdlib();
    eval_line("(def f (lambda () (let ((x 5)) (setq x 6) x)))", &env);
    eval_line("(defdynamic x 1)", &env);
    assert_eq!(eval_line("(list (f) x)", &env), "(6 1)");
}

#[test]
fn test_late_defdynamic_letstar_and_for_stay_lexical() {
    let env = env_with_stdlib();
    eval_line("(def f (lambda () (let* ((x 5) (y (+ x 1))) y)))", &env);
    eval_line("(defdynamic x 1)", &env);
    assert_eq!(eval_line("(f)", &env), "6");

    let env = env_with_stdlib();
    eval_line(
        "(def g (lambda () (let ((acc 0)) (for (i 0 3) (setq acc (+ acc i))) acc)))",
        &env,
    );
    eval_line("(defdynamic i 100)", &env);
    assert_eq!(eval_line("(g)", &env), "6");
}

#[test]
fn test_late_defdynamic_closure_keeps_captured_lexical_binding() {
    // #800/#819: a closure whose reference was elaborated before the
    // proclamation keeps reading its captured lexical binding, on every
    // call path; only references elaborated after the proclamation see the
    // dynamic cell.
    let env = env_with_stdlib();
    eval_line("(defun outer (x) (lambda () x))", &env);
    eval_line("(def c (outer 5))", &env);
    eval_line("(defdynamic x 100)", &env);
    assert_eq!(eval_line("(list (funcall c) x)", &env), "(5 100)");
    // The same from a compiled caller (slot-frame call path).
    eval_line("(defun call-c () (funcall c))", &env);
    assert_eq!(eval_line("(call-c)", &env), "5");
}

#[test]
fn test_dynamic_semantics_unchanged_when_proclaimed_before_definition() {
    // #819: code elaborated while the name is special stays dynamic —
    // proclamation-before-definition behaviour is untouched by #800.
    let env = env_with_stdlib();
    eval_line("(defvar *y* 1)", &env);
    eval_line("(defun rd () *y*)", &env);
    assert_eq!(eval_line("(let ((*y* 2)) (rd))", &env), "2");
    assert_eq!(eval_line("((lambda (*y*) (rd)) 3)", &env), "3");
    assert_eq!(eval_line("((lambda (*y*) *y*) 7)", &env), "7");
    assert_eq!(eval_line("((lambda (*y*) (setq *y* 8) *y*) 7)", &env), "8");
    assert_eq!(eval_line("*y*", &env), "1");
}

#[test]
fn test_dynamic_param_call_keeps_elaborated_body_lexical() {
    // #800/#819, tree-walker tier: a call binding dynamic parameters used
    // to hand the RAW body to the tree-walker, which re-tested every name's
    // dynamic flag at call time. The body now runs compiled (carrying its
    // guards on the trampoline), so bindings and references elaborated
    // before a proclamation stay lexical.
    let env = env_with_stdlib();
    eval_line("(defun g () z)", &env);
    eval_line("(defun f (*y*) (let ((z *y*)) (setq z 10) (g)))", &env);
    eval_line("(defdynamic z 99)", &env);
    eval_line("(defdynamic *y* 1)", &env);
    // f's let-bound z was elaborated before z's proclamation, so it stays
    // lexical and g's free reference reads the global cell, not a
    // call-time dynamic binding.
    assert_eq!(eval_line("(f 5)", &env), "99");
}

#[test]
fn test_dynamic_param_tail_recursion_restores_guards() {
    // ExecTailWithGuards: guards accumulate across compiled tail calls and
    // restore LIFO when the trampoline returns.
    let env = env_with_stdlib();
    eval_line("(defvar *acc* 0)", &env);
    eval_line(
        "(defun loop (*acc* n) (if (= n 0) *acc* (loop (+ *acc* 1) (- n 1))))",
        &env,
    );
    assert_eq!(eval_line("(list (loop 0 500) *acc*)", &env), "(500 0)");
}

#[test]
fn test_macro_body_keeps_elaborated_bindings_lexical() {
    // #800/#819: macro bodies are elaborated at definition time; they used
    // to be tree-walked raw at expansion time, re-deciding every name from
    // the live dynamic flags.
    let env = env_with_stdlib();
    eval_line("(defun g () x)", &env);
    eval_line("(defmacro m () (let ((x 5)) (setq x 6) (g)))", &env);
    eval_line("(defdynamic x 99)", &env);
    assert_eq!(eval_line("(m)", &env), "99");
}

#[test]
fn test_compiled_macro_body_expands_correctly() {
    // Compiling macro bodies must not change expansion semantics,
    // including &rest parameter lists.
    let env = env_with_stdlib();
    eval_line(
        "(defmacro unless (c &rest body) (list 'if c nil (cons 'progn body)))",
        &env,
    );
    assert_eq!(eval_line("(unless nil (list 1 2 3))", &env), "(1 2 3)");
    assert_eq!(eval_line("(unless t (list 1 2 3))", &env), "()");
    eval_line("(defmacro m2 (a b) (list '+ a b))", &env);
    assert_eq!(eval_line("(m2 3 4)", &env), "7");
}

#[test]
fn test_fexpr_body_keeps_elaborated_bindings_lexical() {
    let env = env_with_stdlib();
    eval_line("(defun g () x)", &env);
    eval_line("(defexpr f (args) (let ((x 5)) (setq x 6) (g)))", &env);
    eval_line("(defdynamic x 99)", &env);
    assert_eq!(eval_line("(f)", &env), "99");
}

#[test]
fn test_compiled_fexpr_receives_unevaluated_operands() {
    let env = env_with_stdlib();
    eval_line("(defexpr f (args) (car args))", &env);
    assert_eq!(eval_line("(f (+ 1 2))", &env), "(+ 1 2)");
}

#[test]
fn test_vau_body_keeps_elaborated_bindings_lexical() {
    let env = env_with_stdlib();
    eval_line("(defun g () x)", &env);
    eval_line(
        "(def v ($vau (ops env) () (let ((x 5)) (setq x 6) (g))))",
        &env,
    );
    eval_line("(defdynamic x 99)", &env);
    assert_eq!(eval_line("(v)", &env), "99");
}

#[test]
fn test_compiled_vau_receives_unevaluated_operands() {
    let env = env_with_stdlib();
    eval_line("(def v ($vau (ops env) () (car ops)))", &env);
    assert_eq!(eval_line("(v (+ 1 2))", &env), "(+ 1 2)");
}

#[test]
fn test_late_proclamation_keeps_parameters_lexical() {
    let env = env_with_stdlib();
    eval_line("(defun g () x)", &env);
    eval_line("(defun f (x) (list x (lambda () x) (g)))", &env);
    eval_line("(defun r (&rest x) (list x (g)))", &env);
    eval_line("(defun mk () (lambda (x) (list x (g))))", &env);
    eval_line("(defmacro m (x) (list 'list x '(g)))", &env);
    eval_line("(defdynamic x 99)", &env);

    assert_eq!(
        eval_line(
            "(let ((v (f 5))) (list (car v) (funcall (cadr v)) (caddr v)))",
            &env
        ),
        "(5 5 99)"
    );
    assert_eq!(eval_line("(apply #'r (list 5))", &env), "((5) 99)");
    assert_eq!(eval_line("(mapcar #'r (list 5))", &env), "(((5) 99))");
    // The nested lambda was elaborated with `mk`, before the proclamation.
    assert_eq!(eval_line("(funcall (mk) 5)", &env), "(5 99)");
    assert_eq!(eval_line("(m 5)", &env), "(5 99)");
    // Elaborated after the proclamation: dynamic.
    eval_line("(defun h (x) (list x (g)))", &env);
    assert_eq!(eval_line("(h 5)", &env), "(5 5)");
}

#[test]
fn test_late_proclamation_keeps_dotted_and_duplicate_binders_lexical() {
    let env = env_with_stdlib();
    eval_line("(defun g () x)", &env);
    eval_line("(defun d (a . x) (list x (g)))", &env);
    eval_line("(defun dup () (let ((x 1) (x 2)) (list x (g))))", &env);
    eval_line("(defun r (&rest x) (setq x 6) (list x (g)))", &env);
    eval_line("(defdynamic x 99)", &env);
    assert_eq!(eval_line("(d 1 5)", &env), "((5) 99)");
    assert_eq!(eval_line("(dup)", &env), "(2 99)");
    assert_eq!(eval_line("(list (r 1) x)", &env), "((6 99) 99)");
    // Elaborated after the proclamation: dynamic.
    eval_line("(defun d2 (a . x) (list x (g)))", &env);
    assert_eq!(eval_line("(d2 1 5)", &env), "((5) (5))");
}

#[test]
fn test_late_proclamation_keeps_let_star_inits_lexical() {
    // A LET* init runs before its frame binds the variable, so a rebinding
    // init refers to the outer binding (#800).
    let env = env_with_stdlib();
    eval_line("(defun g () x)", &env);
    eval_line(
        "(defun f (x) (let* ((x (+ x 1)) (y x)) (list x y (g))))",
        &env,
    );
    eval_line(
        "(defun dup (x) (let* ((x (+ x 1)) (x (* x 2))) (list x (g))))",
        &env,
    );
    eval_line(
        "(defun s (x) (list (let* ((x (progn (setq x 7) x))) x) x (g)))",
        &env,
    );
    // A closure made by an earlier init sees the variable once it is bound.
    eval_line(
        "(defun c (x) (let* ((k (lambda () x)) (x (+ x 1))) (list (funcall k) x)))",
        &env,
    );
    let expect = |x: &str| {
        assert_eq!(eval_line("(f 5)", &env), format!("(6 6 {x})"));
        assert_eq!(eval_line("(dup 5)", &env), format!("(12 {x})"));
        assert_eq!(eval_line("(s 5)", &env), format!("(7 7 {x})"));
        assert_eq!(eval_line("(c 5)", &env), "(6 6)");
        assert_eq!(eval_line("x", &env), x);
    };
    eval_line("(def x 98)", &env);
    expect("98");
    eval_line("(defdynamic x 99)", &env);
    expect("99");
}

// The iteration count exceeds the 10000-frame depth limit.
#[test]
fn test_dynamic_param_tail_calls_are_eliminated() {
    let env = env_with_stdlib();
    eval_line("(defdynamic *x* 0)", &env);
    eval_line(
        "(def lp (lambda (*x* n) (if (= n 0) *x* (lp (+ *x* 1) (- n 1)))))",
        &env,
    );
    assert_eq!(eval_line("(lp 0 100000)", &env), "100000");
    eval_line("(defun call-lp () (lp 0 100000))", &env);
    assert_eq!(eval_line("(call-lp)", &env), "100000");
    assert_eq!(eval_line("*x*", &env), "0");
}

#[test]
fn test_apply_runs_compiled_operative_bodies() {
    let env = env_with_stdlib();
    eval_line("(defexpr f (x) x)", &env);
    eval_line("(def v ($vau (ops env) () ops))", &env);
    eval_line("(defdynamic x 99)", &env);
    eval_line("(defdynamic ops 98)", &env);
    assert_eq!(eval_line("(apply #'f '(5))", &env), "(5)");
    assert_eq!(eval_line("(apply v '(5))", &env), "(5)");
}

#[test]
fn test_runtime_def_in_a_nearer_frame_shadows_compiled_targets() {
    let env = env_with_stdlib();
    eval_line(
        "(def f (lambda (x) (let ((y 0)) (def x 3) (setq x 4) (eval 'x))))",
        &env,
    );
    eval_line("(def r (lambda (&rest x) (let ((y 0)) (def x 3) x)))", &env);
    eval_line("(defun call-f () (f 1))", &env);
    eval_line("(defun call-r () (r 1))", &env);
    assert_eq!(eval_line("(f 1)", &env), "4");
    assert_eq!(eval_line("(call-f)", &env), "4");
    assert_eq!(eval_line("(r 1)", &env), "3");
    assert_eq!(eval_line("(call-r)", &env), "3");
}

// Forms the compiler leaves to the tree-walker see the proclamations that
// their definition saw.
#[test]
fn test_late_proclamation_does_not_reach_uncompiled_forms() {
    let env = env_with_stdlib();
    eval_line("(defmacro m (x) `(list ,x))", &env);
    eval_line("(defun q (x) `(a ,x))", &env);
    eval_line("(defun c (x) (catch 'c x))", &env);
    eval_line("(defun k (x) (case x (5 'five) (t x)))", &env);
    eval_line("(defun s (x) (catch 'c (setq x 6)) x)", &env);
    eval_line("(defun l (x) (catch 'c (let ((x 6)) x)))", &env);
    eval_line("(defun g () x)", &env);
    eval_line("(defun b () (catch 'c (let ((x 6)) (setq x 7) (g))))", &env);
    eval_line("(defun p (x) (prog (y) (setq y x) (return y)))", &env);
    eval_line("(defun e (x) (eval 'x))", &env);
    eval_line(
        "(defun n (x) (catch 'c (funcall (lambda () (list x (g))))))",
        &env,
    );
    eval_line("(defdynamic x 99)", &env);

    assert_eq!(eval_line("(m 5)", &env), "(5)");
    assert_eq!(eval_line("(q 5)", &env), "(A 5)");
    assert_eq!(eval_line("(c 5)", &env), "5");
    assert_eq!(eval_line("(k 5)", &env), "FIVE");
    assert_eq!(eval_line("(list (s 5) x)", &env), "(6 99)");
    assert_eq!(eval_line("(l 5)", &env), "6");
    assert_eq!(eval_line("(b)", &env), "99");
    assert_eq!(eval_line("(p 5)", &env), "5");
    // One-argument `eval` elaborates `x` now.
    assert_eq!(eval_line("(e 5)", &env), "99");
    assert_eq!(eval_line("(n 5)", &env), "(5 99)");
    // Top-level code is elaborated after the proclamation.
    assert_eq!(eval_line("(catch 'c (let ((x 1)) (g)))", &env), "1");
    eval_line("(defun c2 (x) (catch 'c (g)))", &env);
    assert_eq!(eval_line("(c2 5)", &env), "5");
}

#[test]
fn test_late_proclamation_does_not_break_library_macros() {
    let env = env_with_stdlib();
    eval_line("(defdynamic fields 99)", &env);
    eval_line("(defrecord P (a int64))", &env);
    assert_eq!(eval_line("(P-a (make-P 3))", &env), "3");
}

#[test]
fn test_eval_and_load_see_proclamations_made_before_they_run() {
    let env = env_with_stdlib();
    let path = std::env::temp_dir().join(format!("lamedh-800-{}.lisp", std::process::id()));
    std::fs::write(
        &path,
        "(defdynamic *level* 1) (defun show () *level*) \
         (defdynamic seen (list (let ((*level* 2)) (show)) ((lambda (*level*) (show)) 3)))",
    )
    .unwrap();
    env.enable_feature("READ-FS");
    eval_line("(defun main (p) (load-file p))", &env);
    eval_line("(defun ev (f) (eval f))", &env);
    eval_line("(defmacro late (b) (eval b))", &env);
    eval_line("(defun own (x) (list (eval 'x) x))", &env);
    eval_line(
        "(defun own2 (x) (list (catch 'c (eval '(throw 'c 1))) x (errorset '(eval '(car 1))) x))",
        &env,
    );
    eval_line("(defun pick (x) ($if t x 0))", &env);

    eval_line(&format!("(main \"{}\")", path.display()), &env);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(eval_line("seen", &env), "(2 3)");

    eval_line("(defdynamic *a* 1)", &env);
    eval_line("(defun ga () *a*)", &env);
    assert_eq!(eval_line("(ev '(let ((*a* 2)) (ga)))", &env), "2");
    assert_eq!(eval_line("(late (let ((*a* 2)) (ga)))", &env), "2");

    eval_line("(defdynamic x 99)", &env);
    // The caller keeps its own view after `eval` returns or unwinds.
    assert_eq!(eval_line("(own 5)", &env), "(99 5)");
    assert_eq!(eval_line("(own2 5)", &env), "(1 5 () 5)");
    assert_eq!(eval_line("(pick 5)", &env), "5");
}
