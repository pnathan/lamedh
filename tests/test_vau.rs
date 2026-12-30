use lamedh::environment::Environment;
use lamedh::{Shared, eval_all, eval_line};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

fn eval(src: &str, env: &Shared<Environment>) -> String {
    eval_line(src, env)
}

fn evals(src: &str, env: &Shared<Environment>) -> String {
    match eval_all(src, env) {
        Ok(results) => results
            .last()
            .map(lamedh::printer::print)
            .unwrap_or_default(),
        Err(e) => format!("{e}"),
    }
}

#[test]
fn test_vau_returns_operand_unevaluated() {
    let e = env();
    evals("(def q (vau (x en) (car x)))", &e);
    assert_eq!(eval("(q foo)", &e), "FOO");
}

#[test]
fn test_vau_receives_unevaluated_expression() {
    let e = env();
    evals("(def q (vau (x en) (car x)))", &e);
    // The operand list contains the unevaluated form (+ 1 2)
    assert_eq!(eval("(q (+ 1 2))", &e), "(+ 1 2)");
}

#[test]
fn test_vau_can_eval_in_caller_env() {
    let e = env();
    evals("(def my-eval (vau (x en) (eval (car x) en)))", &e);
    evals("(def z 42)", &e);
    assert_eq!(eval("(my-eval z)", &e), "42");
}

#[test]
fn test_vau_env_param_is_environment() {
    let e = env();
    evals("(def f (vau (x en) (eval (car x) en)))", &e);
    evals("(def answer 99)", &e);
    assert_eq!(eval("(f answer)", &e), "99");
}

#[test]
fn test_vau_multi_form_body() {
    let e = env();
    evals("(def f (vau (x en) (+ 1 1) (+ 2 2) (+ 3 3)))", &e);
    // Multiple body forms: should evaluate all, return last
    assert_eq!(eval("(f)", &e), "6");
}

// --- issue #461: VAU must guard dynamic-variable parameter names ---
//
// If a VAU parameter name (operand-list param or env param) happens to be a
// symbol previously declared dynamic (DEFDYNAMIC/DEFVAR), a plain lexical
// `set_id` write is invisible to the body: `Environment::resolve` redirects
// every reference of a dynamic symbol straight to its global dynamic cell,
// never consulting the lexical frame slot that was just written. VAU must
// install a proper `DynamicBinding` guard instead, matching macros and
// fexprs.

#[test]
fn test_vau_operand_param_shadowing_dynamic_issue_461() {
    let e = env();
    // Declare OPS dynamic globally, matching the issue's own repro.
    evals("(defdynamic ops 'GLOBAL)", &e);
    evals("(def v (vau (ops env) ops))", &e);
    // The body should see the operand list just handed to this call, not the
    // global dynamic value of OPS.
    assert_eq!(eval("(v 1 2 3)", &e), "(1 2 3)");
    // And the dynamic binding must be restored after the call returns.
    assert_eq!(eval("ops", &e), "GLOBAL");
}

#[test]
fn test_vau_env_param_shadowing_dynamic_issue_461() {
    let e = env();
    // Declare ENV dynamic globally; use it as VAU's environment-parameter name.
    evals("(defdynamic env 'GLOBAL)", &e);
    evals("(def z 123)", &e);
    evals("(def f (vau (x env) (eval (car x) env)))", &e);
    // The body must see the caller's environment through the dynamically
    // shadowed ENV param, not the global dynamic value of ENV.
    assert_eq!(eval("(f z)", &e), "123");
    assert_eq!(eval("env", &e), "GLOBAL");
}

#[test]
fn test_vau_both_params_shadowing_dynamic_issue_461() {
    let e = env();
    evals("(defdynamic ops 'GLOBAL-OPS)", &e);
    evals("(defdynamic env 'GLOBAL-ENV)", &e);
    evals("(def z 7)", &e);
    evals(
        "(def f (vau (ops env) (cons (car ops) (list (eval z env)))))",
        &e,
    );
    assert_eq!(eval("(f z)", &e), "(Z 7)");
    assert_eq!(eval("ops", &e), "GLOBAL-OPS");
    assert_eq!(eval("env", &e), "GLOBAL-ENV");
}

#[test]
fn test_vau_non_dynamic_params_unaffected_issue_461() {
    let e = env();
    // Sanity: ordinary (non-dynamic) VAU parameter names behave exactly as
    // before the fix.
    evals("(def q (vau (x en) (car x)))", &e);
    assert_eq!(eval("(q foo)", &e), "FOO");
    evals("(def my-eval (vau (x en) (eval (car x) en)))", &e);
    evals("(def z 42)", &e);
    assert_eq!(eval("(my-eval z)", &e), "42");
}

#[test]
fn test_vau_apply_operand_param_shadowing_dynamic_issue_461() {
    let e = env();
    evals("(defdynamic ops 'GLOBAL)", &e);
    evals("(def v (vau (ops env) ops))", &e);
    // APPLY on a VAU: args are already evaluated and treated as the operand
    // list (see builtins_core.rs apply_apply). Same dynamic-guard bug applies.
    assert_eq!(eval("(apply v '(1 2 3))", &e), "(1 2 3)");
    assert_eq!(eval("ops", &e), "GLOBAL");
}

#[test]
fn test_vau_apply_env_param_shadowing_dynamic_issue_461() {
    let e = env();
    evals("(defdynamic env 'GLOBAL)", &e);
    evals("(def z 55)", &e);
    evals("(def f (vau (x env) (eval (car x) env)))", &e);
    assert_eq!(eval("(apply f '(z))", &e), "55");
    assert_eq!(eval("env", &e), "GLOBAL");
}

#[test]
fn test_vau_stored_in_variable() {
    let e = env();
    evals("(def op (vau (x en) (car x)))", &e);
    assert_eq!(eval("(op hello)", &e), "HELLO");
}

#[test]
fn test_vau_printer() {
    let e = env();
    evals("(def op (vau (x en) x))", &e);
    assert_eq!(eval("op", &e), "<vau>");
}

#[test]
fn test_vau_functionp() {
    let e = env();
    evals("(def op (vau (x en) x))", &e);
    assert_eq!(eval("(functionp op)", &e), "T");
}

#[test]
fn test_dollar_vau_alias() {
    let e = env();
    evals("(def op ($vau (x en) (car x)))", &e);
    assert_eq!(eval("(op hello)", &e), "HELLO");
}

#[test]
fn test_stdlib_dollar_if_true_branch() {
    let e = env();
    assert_eq!(eval("($if t 1 2)", &e), "1");
}

#[test]
fn test_stdlib_dollar_if_false_branch() {
    let e = env();
    assert_eq!(eval("($if nil 1 2)", &e), "2");
}

#[test]
fn test_stdlib_dollar_if_lazy_eval() {
    let e = env();
    // The true branch evaluates variable x
    evals("(def x 10)", &e);
    assert_eq!(eval("($if t x 0)", &e), "10");
}

#[test]
fn test_stdlib_dollar_sequence() {
    let e = env();
    // $sequence evaluates all forms in order and returns the last
    assert_eq!(eval("($sequence (+ 1 1) (* 3 4) (- 10 1))", &e), "9");
}

#[test]
fn test_vau_wrong_param_list_count() {
    let e = env();
    let result = eval("(vau (x) x)", &e);
    assert!(result.contains("exactly two symbols"), "got: {result}");
}

#[test]
fn test_vau_non_symbol_param() {
    let e = env();
    let result = eval("(vau (42 e) e)", &e);
    assert!(result.contains("symbol"), "got: {result}");
}

#[test]
fn test_vau_derived_my_if() {
    let e = env();
    evals(
        "(def my-if (vau (x en) (if (eval (car x) en) (eval (cadr x) en) (eval (caddr x) en))))",
        &e,
    );
    assert_eq!(eval("(my-if t (+ 1 2) (* 5 5))", &e), "3");
    assert_eq!(eval("(my-if nil (+ 1 2) (* 5 5))", &e), "25");
}

#[test]
fn test_vau_captures_closure_env() {
    let e = env();
    // Vau closes over the environment at definition time
    evals("(def x 1)", &e);
    evals("(def get-x (vau (unused en) x))", &e);
    assert_eq!(eval("(get-x)", &e), "1");
    // Rebind x
    evals("(def x 2)", &e);
    // Should see updated global x (global env is shared)
    assert_eq!(eval("(get-x)", &e), "2");
}

// --- #776: operands parameter trees -------------------------------------
//
// `(vau (TREE ENV) body...)`: TREE is a symbol (the old form) or a list of
// trees, with `&rest s` or a dotted tail, at any level. `()` matches no
// operands and `#ignore` matches anything and binds nothing.

#[test]
fn test_vau_tree_duplicate_leaf_is_definition_error() {
    let e = env();
    let r = evals("(vau ((a a) e) 1)", &e);
    assert!(
        r.contains("duplicate parameter A in vau parameter list"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_leaf_duplicating_env_param_is_definition_error() {
    let e = env();
    let r = evals("(vau ((a) a) 1)", &e);
    assert!(
        r.contains("duplicate parameter A in vau parameter list"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_duplicate_across_nesting_is_definition_error() {
    let e = env();
    let r = evals("(vau (((a b) (c a)) e) 1)", &e);
    assert!(
        r.contains("duplicate parameter A in vau parameter list"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_ignore_leaves_are_never_duplicates() {
    let e = env();
    evals("(def ig (vau ((#ignore #ignore) e) 7))", &e);
    assert_eq!(eval("(ig 1 2)", &e), "7");
    evals("(def ig2 (vau ((a) #ignore) a))", &e);
    assert_eq!(eval("(ig2 9)", &e), "9");
}

#[test]
fn test_vau_tree_rest_must_end_its_list() {
    let e = env();
    let r = evals("(vau ((a &rest b c) e) 1)", &e);
    assert!(
        r.contains("&rest must be followed by exactly one symbol"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_rest_needs_a_symbol() {
    let e = env();
    let r = evals("(vau ((a &rest) e) 1)", &e);
    assert!(
        r.contains("&rest must be followed by exactly one symbol"),
        "got: {r}"
    );
    let r = evals("(vau ((&rest (a b)) e) 1)", &e);
    assert!(r.contains("&rest must be followed by a symbol"), "got: {r}");
}

#[test]
fn test_vau_tree_non_symbol_leaf_is_definition_error() {
    let e = env();
    let r = evals("(vau ((a 5) e) 1)", &e);
    assert!(
        r.contains("vau operands parameter must be a symbol or a parameter list, found 5"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_dotted_tail_must_be_symbol() {
    let e = env();
    let r = evals("(vau ((a . 5) e) 1)", &e);
    assert!(
        r.contains("a dotted tail must be a symbol, found 5"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_lambda_list_keywords_are_rejected() {
    let e = env();
    let r = evals("(vau ((&optional a) e) 1)", &e);
    assert!(
        r.contains("&OPTIONAL is not supported in vau parameter lists"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_constant_t_cannot_be_a_leaf() {
    let e = env();
    let r = evals("(vau ((t) e) 1)", &e);
    assert!(r.contains("cannot rebind the constant T"), "got: {r}");
}

#[test]
fn test_vau_tree_flat_list_binds_each_operand() {
    let e = env();
    evals("(def pair (vau ((a b) e) (list a b)))", &e);
    assert_eq!(eval("(pair 1 2)", &e), "(1 2)");
}

#[test]
fn test_vau_tree_nested_list_binds_sublists() {
    let e = env();
    evals("(def n (vau (((a b) c) e) (list a b c)))", &e);
    assert_eq!(eval("(n (1 2) 3)", &e), "(1 2 3)");
}

#[test]
fn test_vau_tree_rest_binds_remaining_operands() {
    let e = env();
    evals("(def r (vau ((a &rest s) e) s))", &e);
    assert_eq!(eval("(r 1 2 3)", &e), "(2 3)");
    assert_eq!(eval("(r 1)", &e), "()");
}

#[test]
fn test_vau_tree_dotted_tail_binds_remaining_operands() {
    let e = env();
    evals("(def d (vau ((a . s) e) s))", &e);
    assert_eq!(eval("(d 1 2 3)", &e), "(2 3)");
    assert_eq!(eval("(d 1)", &e), "()");
}

#[test]
fn test_vau_tree_empty_matches_exactly_no_operands() {
    let e = env();
    evals("(def z (vau (() e) 42))", &e);
    assert_eq!(eval("(z)", &e), "42");
    let r = evals("(z 1)", &e);
    assert!(r.contains("Z: expected 0 arguments, got 1"), "got: {r}");
}

#[test]
fn test_vau_tree_ignore_leaf_matches_and_binds_nothing() {
    let e = env();
    evals("(def f (vau ((#ignore b) e) b))", &e);
    assert_eq!(eval("(f 1 2)", &e), "2");
}

#[test]
fn test_vau_tree_too_few_operands_names_operative() {
    let e = env();
    evals("(def pr (vau ((a b) e) a))", &e);
    let r = evals("(pr 1)", &e);
    assert!(r.contains("PR: expected 2 arguments, got 1"), "got: {r}");
}

#[test]
fn test_vau_tree_too_many_operands_names_operative() {
    let e = env();
    evals("(def pr (vau ((a b) e) a))", &e);
    let r = evals("(pr 1 2 3)", &e);
    assert!(r.contains("PR: expected 2 arguments, got 3"), "got: {r}");
}

#[test]
fn test_vau_tree_rest_too_few_says_at_least() {
    let e = env();
    evals("(def r (vau ((a &rest s) e) s))", &e);
    let r = evals("(r)", &e);
    assert!(
        r.contains("R: expected at least 1 argument, got 0"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_atom_for_list_says_what_was_expected() {
    let e = env();
    evals("(def n (vau (((a b) c) e) (list a b c)))", &e);
    let r = evals("(n 1 2)", &e);
    assert!(
        r.contains("N: operand (A B) must be a list, found 1"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_nested_count_mismatch_says_what_was_expected() {
    let e = env();
    evals("(def n (vau (((a b) c) e) (list a b c)))", &e);
    let r = evals("(n (1 2 3) 4)", &e);
    assert!(
        r.contains("N: operand (A B) expected 2 arguments, got 3"),
        "got: {r}"
    );
}

#[test]
fn test_vau_tree_anonymous_mismatch_says_vau() {
    let e = env();
    evals("(def pr (vau ((a b) e) a))", &e);
    let r = evals("(apply pr '(1))", &e);
    assert!(r.contains("vau: expected 2 arguments, got 1"), "got: {r}");
}

#[test]
fn test_vau_tree_leaf_named_car_and_list_resolve_in_body() {
    let e = env();
    // Used as values, the leaves are the operands, not the builtins of the
    // same name (in call position a leaf shadows the function, as a lambda
    // parameter does).
    evals("(def f (vau ((car list) e) (cons car list)))", &e);
    assert_eq!(eval("(f (1 2) 3)", &e), "((1 2) . 3)");
    assert_eq!(eval("(f (+ 1 1) 2)", &e), "((+ 1 1) . 2)");
}

#[test]
fn test_vau_tree_leaf_shadows_outer_lambda_variable() {
    let e = env();
    evals("(def g (lambda (x) (vau ((x) e) x)))", &e);
    evals("(def h (g 1))", &e);
    assert_eq!(eval("(h 2)", &e), "2");
    assert_eq!(eval("(h 3)", &e), "3");
}

#[test]
fn test_vau_tree_env_param_is_still_bound() {
    let e = env();
    evals("(def f (vau ((x) en) (eval x en)))", &e);
    evals("(def zz 5)", &e);
    assert_eq!(eval("(f zz)", &e), "5");
}

#[test]
fn test_vau_tree_dynamic_leaf_restored_after_return() {
    let e = env();
    evals("(defdynamic dl 'GLOBAL)", &e);
    evals("(def f (vau ((dl) e) dl))", &e);
    assert_eq!(eval("(f 1)", &e), "1");
    assert_eq!(eval("dl", &e), "GLOBAL");
}

#[test]
fn test_vau_tree_dynamic_leaf_restored_after_error_in_body() {
    let e = env();
    evals("(defdynamic dl 'GLOBAL)", &e);
    evals("(def f (vau ((dl) e) (car dl)))", &e);
    let r = evals("(f 5)", &e);
    assert!(r.contains("CAR: expected a list"), "got: {r}");
    assert_eq!(eval("dl", &e), "GLOBAL");
}

#[test]
fn test_vau_tree_dynamic_leaf_untouched_after_mismatch() {
    let e = env();
    evals("(defdynamic dl 'GLOBAL)", &e);
    evals("(def f (vau ((dl (a)) e) dl))", &e);
    let r = evals("(f 1 2)", &e);
    assert!(
        r.contains("F: operand (A) must be a list, found 2"),
        "got: {r}"
    );
    assert_eq!(eval("dl", &e), "GLOBAL");
}

#[test]
fn test_vau_tree_apply_destructures() {
    let e = env();
    evals("(def pair (vau ((a b) e) (list a b)))", &e);
    assert_eq!(eval("(apply pair '(x y))", &e), "(X Y)");
}

#[test]
fn test_vau_tree_funcall_destructures() {
    let e = env();
    evals("(def pair (vau ((a b) e) (list a b)))", &e);
    assert_eq!(eval("(funcall pair 1 2)", &e), "(1 2)");
}

#[test]
fn test_vau_tree_mapcar_destructures() {
    let e = env();
    evals("(def m (vau (((a b)) e) (list a b)))", &e);
    assert_eq!(eval("(mapcar m '((1 2) (3 4)))", &e), "((1 2) (3 4))");
}

#[test]
fn test_vau_tree_wrapped_operative_destructures() {
    let e = env();
    evals("(def pair (vau ((a b) #ignore) (list a b)))", &e);
    evals("(def w (wrap pair))", &e);
    assert_eq!(eval("(w (+ 1 1) 3)", &e), "(2 3)");
    let r = evals("(w 1)", &e);
    assert!(r.contains("vau: expected 2 arguments, got 1"), "got: {r}");
}

#[test]
fn test_vau_tree_works_in_forked_world() {
    let a = env();
    evals("(def pair (vau ((a b) e) (list a b)))", &a);
    let forked = Environment::fork_world(&a).expect("fork");
    assert_eq!(eval("(pair 1 2)", &forked), "(1 2)");
    let r = evals("(pair 1)", &forked);
    assert!(r.contains("PAIR: expected 2 arguments, got 1"), "got: {r}");
}

#[test]
fn test_vau_tree_leaf_shadows_global_macro_in_call_position() {
    let e = env();
    evals("(defmacro twice (x) (list 'list x x))", &e);
    evals("(def f (vau ((twice) e) (twice 9)))", &e);
    // The leaf is bound, so `(twice 9)` calls the operand and is not expanded.
    let r = evals("(f 5)", &e);
    assert!(r.contains("Not a function"), "got: {r}");
}

#[test]
fn test_vau_tree_leaf_shadows_global_macro_inside_compiled_body() {
    let e = env();
    evals("(defmacro twice (x) (list 'list x x))", &e);
    // The vau is made by a lambda body, which compiles the operative's body
    // ahead of time: a leaf must stop the macro from being expanded there.
    evals("(def mk (lambda () (vau ((twice) e) (twice 9))))", &e);
    evals("(def op (mk))", &e);
    let r = evals("(op 5)", &e);
    assert!(r.contains("Not a function"), "got: {r}");
}

#[test]
fn test_vau_tree_leaf_is_a_binder_for_the_compiler() {
    // Compiling a vau body must see each tree leaf as a binder: if it did
    // not, the body's `(m 9)` would be expanded at definition time, and the
    // macro's side effect would run. Neither definition below expands it.
    let e = env();
    evals("(def cnt 0)", &e);
    evals("(defmacro m (x) (progn (setq cnt (+ cnt 1)) x))", &e);
    evals("(def mk (lambda () (vau ((m) e) (m 9))))", &e);
    evals("(def v (vau ((m) e) (m 9)))", &e);
    assert_eq!(eval("cnt", &e), "0");
}

#[test]
fn test_vau_tree_catch_tag_under_fuel_sees_the_tree() {
    // A catch tag is compared with the fuel-metered `equal`, which reaches
    // the operative arm of `prices`. Same env, same body, parameter trees
    // that differ only in their leaves: the tags are different, so the throw
    // is not caught there. A tag with the same tree is caught (#776).
    let e = env();
    evals("(def t1 (vau ((a) e) 1))", &e);
    evals("(def t2 (vau ((b) e) 1))", &e);
    evals("(def t3 (vau ((a) e) 1))", &e);
    let other = eval("(with-fuel 1000000 (catch t1 (throw t2 5)))", &e);
    assert_ne!(other, "5", "a tag with a different tree was caught");
    assert_eq!(eval("(with-fuel 1000000 (catch t1 (throw t3 5)))", &e), "5");
}

#[test]
fn test_vau_tree_see_source_is_a_valid_vau_form() {
    let e = env();
    evals("(def tt (vau ((a (b &rest c)) e) 1))", &e);
    assert_eq!(eval("(see-source 'tt)", &e), "(VAU ((A (B &REST C)) E) 1)");
    evals("(def ts (vau (x e) 1))", &e);
    assert_eq!(eval("(see-source 'ts)", &e), "(VAU (X E) 1)");
}

#[test]
fn test_vau_tree_see_source_round_trips_destructuring() {
    // The see-source form of a nested tree vau evaluates to an operative that
    // destructures its operands the same way.
    let e = env();
    evals("(def tt (vau ((a (b &rest c)) e) (list a b c)))", &e);
    assert_eq!(eval("(tt 1 (2 3 4))", &e), "(1 2 (3 4))");
    evals("(def tt2 (eval (see-source 'tt)))", &e);
    assert_eq!(eval("(tt2 1 (2 3 4))", &e), "(1 2 (3 4))");
    let r = eval("(tt2 1 2)", &e);
    assert!(r.contains("must be a list"), "got: {r}");
}

#[test]
fn test_defvau_accepts_a_parameter_tree() {
    let e = env();
    evals("(defvau dv ((a (b &rest c) . d) e) (list a b c d))", &e);
    assert_eq!(eval("(dv 1 (2 3 4) 5 6)", &e), "(1 2 (3 4) (5 6))");
}

#[test]
fn test_vaulet_accepts_a_parameter_tree() {
    let e = env();
    let r = eval(
        "(vaulet ((op ((a (b &rest c)) e) (list a b c))) (op 1 (2 3 4)))",
        &e,
    );
    assert_eq!(r, "(1 2 (3 4))");
}

#[test]
fn test_hm_see_type_of_tree_operative_is_dynamic_like_symbol_form() {
    // The checker reads a tree operative exactly as it reads a symbol-form
    // one: an operative, not a plain lambda (#776).
    let e = env();
    evals("(def sv (vau (x e) x))", &e);
    evals("(def tv (vau ((a (b &rest c)) e) (list a b c)))", &e);
    assert_eq!(eval("(hm-see-type 'sv)", &e), eval("(hm-see-type 'tv)", &e));
}

#[test]
fn test_vau_tree_ignore_leaf_is_unbound_in_the_body() {
    let e = env();
    evals("(def f (vau ((#ignore b) e) #ignore))", &e);
    let r = evals("(f 41 2)", &e);
    assert!(r.contains("Unbound") || r.contains("unbound"), "got: {r}");
}

#[test]
fn test_vaus_with_different_trees_are_not_equal() {
    // Same environment and body, so only the tree tells them apart.
    let e = env();
    evals("(def t1 (vau ((a) e) 1))", &e);
    evals("(def t2 (vau ((b) e) 1))", &e);
    evals("(def t3 (vau ((a) e) 1))", &e);
    assert_eq!(eval("(equal t1 t2)", &e), "()");
    assert_eq!(eval("(equal t1 t3)", &e), "T");
}

#[test]
fn test_vau_tree_nested_too_deep_is_an_error_not_a_crash() {
    lamedh::with_large_stack(|| {
        let e = env();
        let nest = |n: u32| {
            format!(
                "(progn (def tr 'a) (def i 0) (while (< i {n}) (setq tr (list tr)) (setq i (+ i 1))))"
            )
        };
        evals(&nest(1000), &e);
        assert_eq!(
            evals("(progn (eval (list 'vau (list tr 'e) 1)) 'made)", &e),
            "MADE"
        );
        for n in [1001, 1_000_000] {
            evals(&nest(n), &e);
            let r = evals("(eval (list 'vau (list tr 'e) 1))", &e);
            assert!(r.contains("nested more than 1000 deep"), "got: {r}");
            // The body of a lambda is compiled before the tree is checked.
            let r = evals("((eval (list 'lambda nil (list 'vau (list tr 'e) 1))))", &e);
            assert!(r.contains("nested more than 1000 deep"), "got: {r}");
        }
    });
}
