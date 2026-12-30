//! Issue #816, PR 1: `equal`'s atom case goes through the `$atom-equal`
//! builtin instead of `eq`, so that making `eq` pointer identity (PR 2)
//! cannot change `equal`. The native twin of `equal`
//! (src/evaluator/intrinsics.rs) already compares atoms with
//! `PartialEq for LispVal` directly; this pins the Lisp body to the same
//! relation via `$atom-equal`.

use lamedh::{self, Shared, environment::Environment, eval_line};

fn env_with_stdlib() -> Shared<Environment> {
    Environment::with_stdlib()
}

/// Issue #816, PR 2: `eq` is identity. One table of (expression, expected)
/// rows, each run on every tier — interpreted top level, inside a `defun`
/// (definition-time compiled), inside a `defun*`, and after
/// `optimize-form`/`optimize` — in both a forked `with_stdlib()` world and a
/// `with_stdlib_fresh()` one.
///
/// What the rows catch:
/// - heap rows (string, cons, record, error, closure, array, hash table):
///   a tier that compares heap values structurally returns T on the
///   "separate but equal" rows; one that compares immediates by pointer
///   returns NIL on the "same value" rows;
/// - `(eq null $hyg-null)` and `(eq equal $hyg-equal)`: the fork_world
///   copier must memoize closures by pointer, or two names for one object
///   stop being `eq` in every `with_stdlib()` environment;
/// - the `equal`/`eql`/hash-key/`catch`-tag rows: `PartialEq for LispVal`
///   paths must be untouched by the new `eq`.
fn eq_identity_rows() -> Vec<(&'static str, &'static str)> {
    vec![
        // Heap values, the same object: T.
        ("(let ((s \"ab\")) (eq s s))", "T"),
        ("(let ((x (list 1 2))) (eq x x))", "T"),
        ("(let ((r (make-eq-pt 1 2))) (eq r r))", "T"),
        ("(let ((e (make-error \"m\" nil))) (eq e e))", "T"),
        ("(let ((f (lambda (x) x))) (eq f f))", "T"),
        ("(let ((a (array 2))) (eq a a))", "T"),
        ("(let ((h (make-hash-table))) (eq h h))", "T"),
        // Heap values, equal but separate objects: NIL.
        ("(eq \"ab\" (concat \"a\" \"b\"))", "()"),
        ("(eq (list 1 2) (list 1 2))", "()"),
        ("(eq (make-eq-pt 1 2) (make-eq-pt 1 2))", "()"),
        ("(eq (make-error \"m\" nil) (make-error \"m\" nil))", "()"),
        ("(eq (lambda (x) x) (lambda (x) x))", "()"),
        ("(eq (array 2) (array 2))", "()"),
        ("(eq (make-hash-table) (make-hash-table))", "()"),
        // One quoted string literal evaluated twice by the same code is one
        // object: T.
        ("(let ((q '\"ab\")) (eq (eval q) (eval q)))", "T"),
        // Immediates, same value: T.
        ("(eq 100000 100000)", "T"),
        ("(eq 1.5 1.5)", "T"),
        ("(eq (/ 0.0 0.0) (/ 0.0 0.0))", "T"),
        ("(eq 0.0 -0.0)", "T"),
        ("(eq #\\a #\\a)", "T"),
        ("(eq 'foo 'foo)", "T"),
        ("(eq nil nil)", "T"),
        // Two names for one object, including across the fork_world copy:
        // T in both environments.
        ("(eq null $hyg-null)", "T"),
        ("(eq equal $hyg-equal)", "T"),
        // `equal` and hash-table keys still use `PartialEq` (structural):
        ("(equal \"ab\" (concat \"a\" \"b\"))", "T"),
        ("(equal (list 1) (list 1))", "T"),
        (
            "(let ((h (make-hash-table))) (sethash h \"key\" 42) (gethash h (concat \"k\" \"ey\")))",
            "42",
        ),
        // `catch` tags still match by `PartialEq`:
        (
            "(catch (concat \"ta\" \"g\") (throw (concat \"ta\" \"g\") 7))",
            "7",
        ),
        // `eql` is `(eq a b)`: same relation.
        ("(eql 5 5)", "T"),
        ("(eql \"ab\" (concat \"a\" \"b\"))", "()"),
    ]
}

/// Run every row of the table on every tier in `env`, asserting `expected`.
fn run_rows_on_all_tiers(env: &Shared<Environment>, env_name: &str) {
    eval_line("(defrecord eq-pt (x int64) (y int64))", env);
    for (i, (expr, expected)) in eq_identity_rows().iter().enumerate() {
        // Tier 1: interpreted top level.
        assert_eq!(
            eval_line(expr, env),
            *expected,
            "{env_name} top-level row {i}: {expr}"
        );
        // Tier 2: inside a `defun` (definition-time compiled body).
        let defun = format!("(defun eq-row-{i} () {expr})");
        eval_line(&defun, env);
        assert_eq!(
            eval_line(&format!("(eq-row-{i})"), env),
            *expected,
            "{env_name} defun row {i}: {expr}"
        );
        // Tier 3: inside a `defun*`.
        let defun_star = format!("(defun* eq-row-s-{i} () {expr})");
        eval_line(&defun_star, env);
        assert_eq!(
            eval_line(&format!("(eq-row-s-{i})"), env),
            *expected,
            "{env_name} defun* row {i}: {expr}"
        );
        // Tier 4: after `optimize-form` and after the `optimize` builtin.
        assert_eq!(
            eval_line(&format!("(eval (optimize-form '{expr}))"), env),
            *expected,
            "{env_name} optimize-form row {i}: {expr}"
        );
        assert_eq!(
            eval_line(&format!("(eval (optimize '{expr}))"), env),
            *expected,
            "{env_name} optimize row {i}: {expr}"
        );
    }
}

#[test]
fn eq_is_identity_on_every_tier_in_a_forked_world() {
    let env = env_with_stdlib();
    run_rows_on_all_tiers(&env, "with_stdlib");
}

#[test]
fn eq_is_identity_on_every_tier_in_a_fresh_world() {
    let env = Environment::with_stdlib_fresh();
    run_rows_on_all_tiers(&env, "with_stdlib_fresh");
}

/// `$atom-equal` agrees with `equal` on atoms: strings, records, floats
/// (NaN with NaN, 0.0 with -0.0), chars, 1 against 1.0, symbols, and arrays
/// (identity).
#[test]
fn atom_equal_agrees_with_equal_on_atoms() {
    let env = env_with_stdlib();

    // Strings compare by content.
    assert_eq!(eval_line("(equal \"ab\" (concat \"a\" \"b\"))", &env), "T");
    assert_eq!(
        eval_line("($atom-equal \"ab\" (concat \"a\" \"b\"))", &env),
        "T"
    );
    assert_eq!(eval_line("(equal \"ab\" \"ac\")", &env), "()");
    assert_eq!(eval_line("($atom-equal \"ab\" \"ac\")", &env), "()");

    // Records compare by content.
    eval_line("(defrecord eq-point (x int64) (y int64))", &env);
    assert_eq!(
        eval_line("(equal (make-eq-point 1 2) (make-eq-point 1 2))", &env),
        "T"
    );
    assert_eq!(
        eval_line(
            "($atom-equal (make-eq-point 1 2) (make-eq-point 1 2))",
            &env
        ),
        "T"
    );
    assert_eq!(
        eval_line("(equal (make-eq-point 1 2) (make-eq-point 1 3))", &env),
        "()"
    );
    assert_eq!(
        eval_line(
            "($atom-equal (make-eq-point 1 2) (make-eq-point 1 3))",
            &env
        ),
        "()"
    );

    // Floats: NaN equals NaN, and 0.0 equals -0.0.
    assert_eq!(
        eval_line(
            "(let ((n (/ 0.0 0.0))) (list (equal n n) ($atom-equal n n)))",
            &env
        ),
        "(T T)"
    );
    assert_eq!(eval_line("(equal 0.0 -0.0)", &env), "T");
    assert_eq!(eval_line("($atom-equal 0.0 -0.0)", &env), "T");
    assert_eq!(eval_line("(equal 1.5 1.6)", &env), "()");
    assert_eq!(eval_line("($atom-equal 1.5 1.6)", &env), "()");

    // Chars.
    assert_eq!(eval_line("(equal #\\a #\\a)", &env), "T");
    assert_eq!(eval_line("($atom-equal #\\a #\\a)", &env), "T");
    assert_eq!(eval_line("(equal #\\a #\\b)", &env), "()");
    assert_eq!(eval_line("($atom-equal #\\a #\\b)", &env), "()");

    // 1 against 1.0: a number and a float are different values.
    assert_eq!(eval_line("(equal 1 1.0)", &env), "()");
    assert_eq!(eval_line("($atom-equal 1 1.0)", &env), "()");
    assert_eq!(eval_line("(equal 1 1)", &env), "T");
    assert_eq!(eval_line("($atom-equal 1 1)", &env), "T");

    // Symbols.
    assert_eq!(eval_line("(equal 'a 'a)", &env), "T");
    assert_eq!(eval_line("($atom-equal 'a 'a)", &env), "T");
    assert_eq!(eval_line("(equal 'a 'b)", &env), "()");
    assert_eq!(eval_line("($atom-equal 'a 'b)", &env), "()");

    // Arrays compare by identity.
    assert_eq!(eval_line("(let ((a (array 3))) (equal a a))", &env), "T");
    assert_eq!(
        eval_line("(let ((a (array 3))) ($atom-equal a a))", &env),
        "T"
    );
    assert_eq!(eval_line("(equal (array 3) (array 3))", &env), "()");
    assert_eq!(eval_line("($atom-equal (array 3) (array 3))", &env), "()");

    // Two conses are pointer identity, exactly as `eq`'s cons arm.
    assert_eq!(
        eval_line("(let ((x (cons 1 2))) ($atom-equal x x))", &env),
        "T"
    );
    assert_eq!(eval_line("($atom-equal (cons 1 2) (cons 1 2))", &env), "()");
}

#[test]
fn atom_equal_wrong_argument_count_is_an_error() {
    let env = env_with_stdlib();
    for src in ["($atom-equal 1)", "($atom-equal 1 2 3)", "($atom-equal)"] {
        let form = lamedh::reader::read(src, &env).expect("parse");
        match lamedh::evaluator::eval(&form, &env) {
            Err(e) => assert!(
                e.to_string()
                    .contains("$atom-equal requires exactly two arguments"),
                "wrong error for {src}: {e}"
            ),
            Ok(v) => panic!("{src} should error, got {}", lamedh::printer::print(&v)),
        }
    }
}

/// After user code rebinds `eq` globally to a function that always returns
/// nil, `equal` still answers T on content-equal strings and one-element
/// lists of them — called directly and through `funcall`, `apply` and
/// `mapcar`.
#[test]
fn equal_does_not_go_through_eq() {
    let env = env_with_stdlib();
    eval_line("(defun eq (a b) nil)", &env);
    // Sanity: the rebound `eq` really always returns nil.
    assert_eq!(eval_line("(eq \"ab\" \"ab\")", &env), "()");

    assert_eq!(eval_line("(equal \"ab\" (concat \"a\" \"b\"))", &env), "T");
    assert_eq!(
        eval_line("(equal '(\"ab\") (list (concat \"a\" \"b\")))", &env),
        "T"
    );
    assert_eq!(
        eval_line("(funcall equal \"ab\" (concat \"a\" \"b\"))", &env),
        "T"
    );
    assert_eq!(
        eval_line(
            "(funcall equal '(\"ab\") (list (concat \"a\" \"b\")))",
            &env
        ),
        "T"
    );
    assert_eq!(
        eval_line("(apply equal (list \"ab\" (concat \"a\" \"b\")))", &env),
        "T"
    );
    assert_eq!(
        eval_line(
            "(apply equal (list '(\"ab\") (list (concat \"a\" \"b\"))))",
            &env
        ),
        "T"
    );
    assert_eq!(
        eval_line(
            "(mapcar equal (list \"ab\") (list (concat \"a\" \"b\")))",
            &env
        ),
        "(T)"
    );
    assert_eq!(
        eval_line(
            "(mapcar equal (list '(\"ab\")) (list (list (concat \"a\" \"b\"))))",
            &env
        ),
        "(T)"
    );
    // And a real difference is still detected.
    assert_eq!(eval_line("(equal \"ab\" \"ac\")", &env), "()");
}

/// The library compares user-supplied names with `equal`, so that a string
/// name keeps working when `eq` becomes identity (#816). Each name is built
/// afresh: two equal strings that are different objects.
#[test]
fn string_names_of_tests_and_rules_are_compared_by_content() {
    let env = Environment::with_stdlib_fresh();
    eval_line(
        "(def the-test (list 'deftest (concat \"a\" \"b\") t))",
        &env,
    );
    eval_line(
        "(def the-test-again (list 'deftest (concat \"a\" \"b\") t))",
        &env,
    );
    eval_line("(eval the-test)", &env);
    eval_line("(eval the-test-again)", &env);
    assert_eq!(eval_line("(length *tests*)", &env), "1");

    let before = eval_line("(length (list-rules))", &env);
    eval_line(
        "(eval (list 'defrule (concat \"r\" \"1\") '($no-such-op ?x) '?x))",
        &env,
    );
    assert_ne!(eval_line("(length (list-rules))", &env), before);
    eval_line("(undefrule (concat \"r\" \"1\"))", &env);
    assert_eq!(eval_line("(length (list-rules))", &env), before);
}

// ---------------------------------------------------------------------------
// Issue #816, PR 2: a record crossing the typed (JIT) membrane keeps its
// identity — compiled code returns the caller's own object, so `eq` is T
// exactly when the interpreter says T. Each test pairs a compiled function
// with an interpreted twin (a plain lambda, never compiled) and asserts both
// the tier (`compiled-p`) and the same answer on both tiers.
// ---------------------------------------------------------------------------

/// `(compiled-p 'name)` must say the function really runs a typed edition.
fn assert_compiled(env: &Shared<Environment>, name: &str) {
    let tier = eval_line(&format!("(compiled-p '{name})"), env);
    let expected = if cfg!(feature = "jit") {
        "NATIVE"
    } else {
        "CLOSURE"
    };
    assert_eq!(tier, expected, "{name} is not compiled (tier {tier})");
}

const MEM_PT: &str = "(defrecord mem-pt (x int64) (y int64))";

/// The issue's example, on all three definition forms: a plain `defun`
/// (auto-compiled), a `defun*`, and a `defun-typed`.
#[test]
fn record_returned_by_compiled_function_is_the_same_object() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    // Interpreted twin: a plain lambda is never compiled.
    eval_line(
        "(def mem-fi (lambda (p) (if (> (mem-pt-x p) 0) p p)))",
        &env,
    );
    assert_eq!(eval_line("(eq mem-p (mem-fi mem-p))", &env), "T");

    eval_line("(defun mem-f (p) (if (> (mem-pt-x p) 0) p p))", &env);
    assert_compiled(&env, "mem-f");
    assert_eq!(eval_line("(eq mem-p (mem-f mem-p))", &env), "T");

    eval_line("(defun* mem-fs (p) (if (> (mem-pt-x p) 0) p p))", &env);
    assert_compiled(&env, "mem-fs");
    assert_eq!(eval_line("(eq mem-p (mem-fs mem-p))", &env), "T");

    eval_line(
        "(defun-typed (mem-ft mem-pt) ((p mem-pt)) (if (> (mem-pt-x p) 0) p p))",
        &env,
    );
    assert_compiled(&env, "mem-ft");
    assert_eq!(eval_line("(eq mem-p (mem-ft mem-p))", &env), "T");
}

/// A struct result chosen between two struct arguments: each branch is the
/// caller's own object.
#[test]
fn record_chosen_between_two_arguments_keeps_identity() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line("(def mem-q (make-mem-pt 7 8))", &env);
    eval_line(
        "(defun-typed (mem-choose mem-pt) ((a mem-pt) (b mem-pt) (c bool)) (if c a b))",
        &env,
    );
    assert_compiled(&env, "mem-choose");
    eval_line("(def mem-choose-i (lambda (a b c) (if c a b)))", &env);
    assert_eq!(
        eval_line("(eq (mem-choose mem-p mem-q t) mem-p)", &env),
        "T"
    );
    assert_eq!(
        eval_line("(eq (mem-choose mem-p mem-q nil) mem-q)", &env),
        "T"
    );
    assert_eq!(
        eval_line("(eq (mem-choose-i mem-p mem-q t) mem-p)", &env),
        "T"
    );
    assert_eq!(
        eval_line("(eq (mem-choose-i mem-p mem-q nil) mem-q)", &env),
        "T"
    );
}

/// A record returned through a second compiled function: the word flows
/// native-to-native and the top-level membrane still maps it back.
#[test]
fn record_returned_through_a_second_compiled_function_keeps_identity() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line("(defun-typed (mem-id mem-pt) ((v mem-pt)) v)", &env);
    eval_line(
        "(defun-typed (mem-id2 mem-pt) ((v mem-pt)) (mem-id v))",
        &env,
    );
    assert_compiled(&env, "mem-id");
    assert_compiled(&env, "mem-id2");
    assert_eq!(eval_line("(eq (mem-id2 mem-p) mem-p)", &env), "T");
    // Interpreted twin.
    eval_line("(def mem-id-i (lambda (v) v))", &env);
    eval_line("(def mem-id2-i (lambda (v) (mem-id-i v)))", &env);
    assert_eq!(eval_line("(eq (mem-id2-i mem-p) mem-p)", &env), "T");
}

/// A record inside a returned array, and one read out of an array of
/// structs. (Typed `(list T)` can only hold scalars, so the compiled sequence
/// here is an array.)
#[test]
fn record_inside_a_returned_array_and_read_out_of_an_array_of_records() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line("(def mem-q (make-mem-pt 7 8))", &env);
    eval_line(
        "(defun-typed (mem-wrap (array mem-pt)) ((v mem-pt)) (let ((a (make-array 1))) (store a 0 v) a))",
        &env,
    );
    assert_compiled(&env, "mem-wrap");
    assert_eq!(
        eval_line("(eq (fetch (mem-wrap mem-p) 0) mem-p)", &env),
        "T"
    );

    eval_line("(def mem-arr (list->array (list mem-p mem-q)))", &env);
    eval_line(
        "(defun-typed (mem-pick mem-pt) ((a (array mem-pt)) (i int64)) (fetch a i))",
        &env,
    );
    assert_compiled(&env, "mem-pick");
    assert_eq!(eval_line("(eq (mem-pick mem-arr 0) mem-p)", &env), "T");
    assert_eq!(eval_line("(eq (mem-pick mem-arr 1) mem-q)", &env), "T");
    // Interpreted twins.
    eval_line("(def mem-wrap-i (lambda (v) (list->array (list v))))", &env);
    eval_line("(def mem-pick-i (lambda (a i) (aref a i)))", &env);
    assert_eq!(
        eval_line("(eq (fetch (mem-wrap-i mem-p) 0) mem-p)", &env),
        "T"
    );
    assert_eq!(eval_line("(eq (mem-pick-i mem-arr 0) mem-p)", &env), "T");
}

/// A nested record field: the outer record crosses the membrane whole.
#[test]
fn nested_record_field_keeps_identity() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(defrecord mem-box (item mem-pt) (tag int64))", &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line("(def mem-b (make-mem-box mem-p 5))", &env);
    eval_line("(defun-typed (mem-idb mem-box) ((bx mem-box)) bx)", &env);
    assert_compiled(&env, "mem-idb");
    assert_eq!(eval_line("(eq (mem-idb mem-b) mem-b)", &env), "T");
    assert_eq!(
        eval_line("(eq (mem-box-item (mem-idb mem-b)) mem-p)", &env),
        "T"
    );
    // Interpreted twin.
    eval_line("(def mem-idb-i (lambda (bx) bx))", &env);
    assert_eq!(eval_line("(eq (mem-idb-i mem-b) mem-b)", &env), "T");
}

/// An array of structs written back after the call: the stored record is
/// the caller's own object, and the array keeps its identity.
#[test]
fn array_of_structs_written_back_keeps_element_identity() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line("(def mem-q (make-mem-pt 7 8))", &env);
    eval_line("(def mem-arr (list->array (list mem-p mem-q)))", &env);
    eval_line(
        "(defun-typed (mem-set int64) ((a (array mem-pt)) (i int64) (v mem-pt)) (progn (store a i v) (mem-pt-x (fetch a i))))",
        &env,
    );
    assert_compiled(&env, "mem-set");
    assert_eq!(eval_line("(mem-set mem-arr 0 mem-q)", &env), "7");
    // The store reached the caller's array, and the other element is untouched.
    assert_eq!(eval_line("(eq (aref mem-arr 0) mem-q)", &env), "T");
    assert_eq!(eval_line("(eq (aref mem-arr 1) mem-q)", &env), "T");
    // Interpreted twin writes through `store` too.
    eval_line(
        "(def mem-set-i (lambda (a i v) (progn (store a i v) (mem-pt-x (aref a i)))))",
        &env,
    );
    eval_line("(def mem-arr2 (list->array (list mem-p mem-q)))", &env);
    assert_eq!(eval_line("(mem-set-i mem-arr2 0 mem-q)", &env), "7");
    assert_eq!(eval_line("(eq (aref mem-arr2 0) mem-q)", &env), "T");
    assert_eq!(eval_line("(eq (aref mem-arr2 1) mem-q)", &env), "T");
}

/// A record the compiled body builds with the constructor is a new object:
/// `eq` NIL, `equal` T, on both tiers.
#[test]
fn record_built_by_compiled_code_is_a_new_object() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line(
        "(defun-typed (mem-rebuild mem-pt) ((v mem-pt)) (make-mem-pt (mem-pt-x v) (mem-pt-y v)))",
        &env,
    );
    assert_compiled(&env, "mem-rebuild");
    assert_eq!(eval_line("(eq (mem-rebuild mem-p) mem-p)", &env), "()");
    assert_eq!(eval_line("(equal (mem-rebuild mem-p) mem-p)", &env), "T");
    eval_line(
        "(def mem-rebuild-i (lambda (v) (make-mem-pt (mem-pt-x v) (mem-pt-y v))))",
        &env,
    );
    assert_eq!(eval_line("(eq (mem-rebuild-i mem-p) mem-p)", &env), "()");
}

/// A loop that builds many temporary records and then returns its argument
/// (T) or the last new record (NIL) — origin tracking must survive the arena
/// churn of the loop on both answers.
#[test]
fn loop_of_temporary_records_then_return_argument_or_last_new() {
    let env = env_with_stdlib();
    eval_line(MEM_PT, &env);
    eval_line("(def mem-p (make-mem-pt 1 2))", &env);
    eval_line(
        "(defun-typed (mem-spin mem-pt) ((v mem-pt) (n int64)) (progn (for (i 0 n) (make-mem-pt i i)) v))",
        &env,
    );
    assert_compiled(&env, "mem-spin");
    assert_eq!(eval_line("(eq (mem-spin mem-p 100000) mem-p)", &env), "T");

    eval_line(
        "(defun-typed (mem-last mem-pt) ((v mem-pt) (n int64)) (if (= n 0) (make-mem-pt -1 -1) (mem-last v (- n 1))))",
        &env,
    );
    assert_compiled(&env, "mem-last");
    assert_eq!(eval_line("(eq (mem-last mem-p 1000) mem-p)", &env), "()");
    // Interpreted twins.
    eval_line(
        "(def mem-spin-i (lambda (v n) (progn (for (i 0 n) (make-mem-pt i i)) v)))",
        &env,
    );
    eval_line(
        "(def mem-last-i (lambda (v n) (if (= n 0) (make-mem-pt -1 -1) (mem-last-i v (- n 1)))))",
        &env,
    );
    assert_eq!(eval_line("(eq (mem-spin-i mem-p 1000) mem-p)", &env), "T");
    assert_eq!(eval_line("(eq (mem-last-i mem-p 1000) mem-p)", &env), "()");
}

/// One quoted string literal evaluated twice by the same code is one
/// object: T interpreted and after `optimize`. (The typed core has no
/// string literal, so this `defun` stays on the tree-walker — `compiled-p`
/// is NIL — and the compiled-answer row is the char-literal twin.)
#[test]
fn string_literal_is_one_object_across_calls() {
    let env = env_with_stdlib();
    eval_line("(defun mem-lit () (progn \"ab\"))", &env);
    assert_eq!(eval_line("(eq (mem-lit) (mem-lit))", &env), "T");
    eval_line("(optimize 'mem-lit)", &env);
    assert_eq!(eval_line("(eq (mem-lit) (mem-lit))", &env), "T");
    // A compiled function returning a literal char: same-value immediates
    // are `eq` anyway, and the call is genuinely native.
    eval_line(
        "(defun-typed (mem-litc char) () (progn (code-char 97)))",
        &env,
    );
    assert_compiled(&env, "mem-litc");
    assert_eq!(eval_line("(eq (mem-litc) (mem-litc))", &env), "T");
}

/// Two names for one object stay `eq` in a forked `with_stdlib()` world:
/// a lambda, a vau, a fexpr, a macro, a record, an error and a wrapped
/// operative are each bound under two global names in a world, the world is
/// copied with `fork_world`, and the copy still says T for every pair.
#[test]
fn fork_world_keeps_two_names_of_one_object_eq() {
    lamedh::with_large_stack(|| {
        let src = Environment::with_stdlib_fresh();
        eval_line("(def fr-lam (lambda (x) x))", &src);
        eval_line("(def fr-lam2 fr-lam)", &src);
        eval_line("(def fr-vau (vau (ops en) (car ops)))", &src);
        eval_line("(def fr-vau2 fr-vau)", &src);
        eval_line("(defexpr fr-fe (ops) (car ops))", &src);
        eval_line("(def fr-fe2 fr-fe)", &src);
        eval_line("(defmacro fr-mac (x) x)", &src);
        eval_line("(def fr-mac2 fr-mac)", &src);
        eval_line("(defrecord fr-pt (x int64) (y int64))", &src);
        eval_line("(def fr-rec (make-fr-pt 1 2))", &src);
        eval_line("(def fr-rec2 fr-rec)", &src);
        eval_line("(def fr-err (make-error \"m\" nil))", &src);
        eval_line("(def fr-err2 fr-err)", &src);
        eval_line("(def fr-op (vau (x #ignore) x))", &src);
        eval_line("(def fr-wrapped (wrap fr-op))", &src);
        eval_line("(def fr-wrapped2 fr-wrapped)", &src);
        eval_line("(def fr-unwrapped (unwrap fr-lam))", &src);
        eval_line("(def fr-unwrapped2 fr-unwrapped)", &src);

        let fork = Environment::fork_world(&src).expect("fork");
        for pair in [
            ("FR-LAM", "FR-LAM2"),
            ("FR-VAU", "FR-VAU2"),
            ("FR-FE", "FR-FE2"),
            ("FR-MAC", "FR-MAC2"),
            ("FR-REC", "FR-REC2"),
            ("FR-ERR", "FR-ERR2"),
            ("FR-WRAPPED", "FR-WRAPPED2"),
            ("FR-UNWRAPPED", "FR-UNWRAPPED2"),
            ("(unwrap fr-wrapped)", "FR-OP"),
            ("(wrap fr-unwrapped)", "FR-LAM"),
        ] {
            assert_eq!(
                eval_line(
                    &format!("(eq {pair} {pair2})", pair = pair.0, pair2 = pair.1),
                    &fork
                ),
                "T",
                "fork: ({} {}) not eq",
                pair.0,
                pair.1
            );
            // The source world agrees.
            assert_eq!(eval_line(&format!("(eq {} {})", pair.0, pair.1), &src), "T");
        }
    });
}

/// Under a fuel budget a typed function runs its Lisp source on converted
/// arguments; a record that comes back is still the caller's own object.
#[test]
fn a_record_keeps_its_identity_through_typed_code_under_fuel() {
    let env = env_with_stdlib();
    eval_line("(defrecord fu-pt (x int64) (y int64))", &env);
    eval_line("(def fu-p (make-fu-pt 1 2))", &env);
    eval_line("(defun-typed (fu-id fu-pt) ((p fu-pt)) p)", &env);
    eval_line("(defun fu-pick (p) (if (> (fu-pt-x p) 0) p p))", &env);
    eval_line(
        "(defun-typed (fu-new fu-pt) ((p fu-pt)) (make-fu-pt (fu-pt-x p) (fu-pt-y p)))",
        &env,
    );
    eval_line("(def fu-arr (array 1))", &env);
    eval_line("(store fu-arr 0 fu-p)", &env);
    eval_line(
        "(defun-typed (fu-elt fu-pt) ((a (array fu-pt))) (fetch a 0))",
        &env,
    );
    // A record with an array field is converted, so it comes back by another way.
    eval_line("(defrecord fu-ar (v (array int64)) (k int64))", &env);
    eval_line("(def fu-r (make-fu-ar (list->array (list 1)) 5))", &env);
    eval_line("(defun-typed (fu-arid fu-ar) ((x fu-ar)) x)", &env);
    for form in [
        "(eq fu-r (fu-arid fu-r))",
        "(with-fuel 100000 (eq fu-r (fu-arid fu-r)))",
    ] {
        assert_eq!(eval_line(form, &env), "T", "{form}");
    }
    for (call, expected) in [
        ("(fu-elt fu-arr)", "T"),
        ("(fu-id fu-p)", "T"),
        ("(fu-pick fu-p)", "T"),
        ("(fu-new fu-p)", "()"),
    ] {
        for form in [
            format!("(eq fu-p {call})"),
            format!("(with-fuel 100000 (eq fu-p {call}))"),
        ] {
            assert_eq!(eval_line(&form, &env), expected, "{form}");
        }
    }
}

/// Only an array whose elements are records themselves is written back; an
/// array of arrays of records must not reach the element conversion.
#[test]
fn an_array_of_arrays_of_records_crosses_the_membrane() {
    let env = env_with_stdlib();
    eval_line("(defrecord na-pt (x int64) (y int64))", &env);
    eval_line("(def na-in (array 1))", &env);
    eval_line("(store na-in 0 (make-na-pt 1 2))", &env);
    eval_line("(def na-out (array 1))", &env);
    eval_line("(store na-out 0 na-in)", &env);
    eval_line(
        "(defun-typed (na-set int64) ((a (array (array na-pt))) (z (array na-pt)))
           (progn (store a 0 z) 7))",
        &env,
    );
    assert_eq!(eval_line("(na-set na-out na-in)", &env), "7");
    assert_eq!(eval_line("(eq na-in (fetch na-out 0))", &env), "T");
}

/// Records are immutable outside typed code, but typed code can change its
/// copy. The changed copy comes back as a new record, and the caller's own
/// record keeps its fields; a record that was not changed is the caller's.
#[test]
fn a_record_changed_by_typed_code_comes_back_changed() {
    let env = env_with_stdlib();
    for form in [
        "(defrecord Cp (x int64) (y int64))",
        "(defstruct-typed Bx (p Cp) (q Cp))",
        "(def p (make-Cp 1 2))",
        "(def a (array 1))",
        "(store a 0 p)",
        "(defun-typed (bump Cp) ((p Cp)) (set-Cp-x p 9) p)",
        "(defun-typed (same Cp) ((p Cp)) (set-Cp-x p 1) p)",
        "(defun-typed (bump-in Cp) ((a (array Cp))) (set-Cp-x (fetch a 0) 77) (fetch a 0))",
        "(defun-typed (swap-in Bx) ((b Bx)) (set-Bx-p b (Bx-q b)) b)",
    ] {
        eval_line(form, &env);
    }
    for (form, want) in [
        ("(Cp-x (bump p))", "9"),
        ("(eq (same p) p)", "T"),
        ("(Cp-x p)", "1"),
        ("(Cp-x (bump-in a))", "77"),
        ("(Cp-x p)", "1"),
        // The fields have equal content: only identity tells them apart.
        (
            "(let* ((b (make-Bx (make-Cp 1 1) (make-Cp 1 1))) (c (swap-in b)))
               (list (eq c b) (eq (Bx-p c) (Bx-q b))))",
            "(() T)",
        ),
    ] {
        assert_eq!(eval_line(form, &env), want, "{form}");
    }
}

/// Text and array fields have another form inside a typed body that runs
/// under a fuel budget. The caller sees what it sees without a budget.
#[test]
fn records_with_text_and_array_fields_agree_with_and_without_fuel() {
    let env = env_with_stdlib();
    for form in [
        "(defrecord Nm (s (array char)) (n int64))",
        "(defrecord Av (v (array int64)) (n int64))",
        "(def r (make-Nm \"ab\" 1))",
        "(def v (let ((a (array 1))) (store a 0 1) (make-Av a 3)))",
        "(defun-typed (poke Nm) ((r Nm)) (progn (store (Nm-s r) 0 (code-char 90)) r))",
        "(defun-typed (idn Nm) ((r Nm)) r)",
        "(defun-typed (pokev Av) ((r Av)) (progn (store (Av-v r) 0 5) r))",
        "(defun-typed (idv Av) ((r Av)) r)",
        "(defun-typed (first-of Nm) ((a (array Nm))) (fetch a 0))",
        "(defun-typed (copy-to int64) ((a (array Nm)) (i int64))
           (let ((q (fetch a 0))) (store a i q)) 0)",
        "(defun-typed (fill2 int64) ((a (array Nm)) (s (array char)))
           (let ((q (make-Nm s 7))) (store a 0 q) (store a 1 q)) 0)",
        "(defun-typed (mk Nm) ((s (array char))) (make-Nm s 3))",
        "(defun two (x y) (let ((a (array 2))) (store a 0 x) (store a 1 y) a))",
    ] {
        eval_line(form, &env);
    }
    for (form, want) in [
        ("(Nm-s (poke r))", "\"Zb\""),
        ("(eq (idn r) r)", "T"),
        ("(fetch (Av-v (pokev v)) 0)", "5"),
        ("(eq (idv v) v)", "T"),
        ("(eq (first-of (two r (make-Nm \"cd\" 2))) r)", "T"),
        (
            "(let ((a (two r (make-Nm \"cd\" 2)))) (copy-to a 1)
               (list (eq (fetch a 0) r) (eq (fetch a 1) r)))",
            "(T T)",
        ),
        (
            "(let ((a (two r r))) (fill2 a \"zz\")
               (list (Nm-s (fetch a 0)) (Nm-s (fetch a 1))))",
            "(\"zz\" \"zz\")",
        ),
        ("(Nm-s (mk \"ab\"))", "\"ab\""),
        ("(Nm-s r)", "\"ab\""),
    ] {
        assert_eq!(eval_line(form, &env), want, "{form}");
        let fueled = format!("(with-fuel 1000000 {form})");
        assert_eq!(eval_line(&fueled, &env), want, "{fueled}");
    }
}
