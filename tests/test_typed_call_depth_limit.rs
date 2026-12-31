//! The non-tail call depth cap for typed (compiled) code (#820 part 3).
//!
//! On native targets there is ONE counter and ONE limit shared by the
//! tree-walker and compiled code: `set_typed_call_depth_limit` is an alias of
//! `set_eval_depth_limit`, and `typed_call_depth_limit` reads the same cell —
//! so the eval setter moves the typed limit and vice versa. On `wasm32` the
//! tiers keep separate limits (500 interpreted / 200 compiled by default)
//! because the host owns the stack there.

use lamedh::environment::Environment;
use lamedh::printer::print;
use lamedh::{
    DEFAULT_TYPED_CALL_DEPTH_LIMIT, Shared, eval_str, set_eval_depth_limit,
    set_typed_call_depth_limit, typed_call_depth_limit, with_large_stack,
};

fn ok(src: &str, e: &Shared<Environment>) -> String {
    print(&eval_str(src, e).unwrap_or_else(|err| panic!("{src}: {err}")))
}

fn err_of(src: &str, e: &Shared<Environment>) -> String {
    match eval_str(src, e) {
        Ok(v) => panic!("{src}: expected an error, got {}", print(&v)),
        Err(err) => format!("{err}"),
    }
}

/// Define `consume`, a non-tail recursion that descends once per unit of the
/// budget held in slot 0 of `g`, and check it compiled.
fn define_consume(e: &Shared<Environment>) {
    eval_str(
        "(defun consume (a) \
           (if (= (fetch a 0) 0) 0 \
               (progn (store a 0 (- (fetch a 0) 1)) (+ 1 (consume a)))))",
        e,
    )
    .unwrap();
    assert!(ok("(see-type 'consume)", e).ends_with("COMPILED)"));
    eval_str("(setq g (typed-array 1 'int64))", e).unwrap();
}

fn budget(n: i64, e: &Shared<Environment>) {
    eval_str(&format!("(store g 0 {n})"), e).unwrap();
}

#[test]
fn the_default_is_the_documented_constant() {
    with_large_stack(|| {
        assert_eq!(typed_call_depth_limit(), DEFAULT_TYPED_CALL_DEPTH_LIMIT);
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(
            typed_call_depth_limit(),
            lamedh::DEFAULT_EVAL_DEPTH_LIMIT,
            "native targets share one default (#820 part 3)"
        );
    });
}

#[test]
fn a_lowered_limit_fires_at_that_depth_and_a_restored_one_does_not() {
    with_large_stack(|| {
        let e = Environment::with_stdlib();
        define_consume(&e);

        set_typed_call_depth_limit(30);
        assert_eq!(typed_call_depth_limit(), 30);
        budget(20, &e);
        assert_eq!(ok("(consume g)", &e), "20");
        budget(100, &e);
        let msg = err_of("(consume g)", &e);
        // One counter, one limit, one message (#820 part 3): the typed tier
        // reports the same pending-calls error the tree-walker raises.
        assert!(
            msg.contains("recursion limit exceeded (30 pending calls)"),
            "{msg}"
        );

        set_typed_call_depth_limit(DEFAULT_TYPED_CALL_DEPTH_LIMIT);
        budget(100, &e);
        assert_eq!(ok("(consume g)", &e), "100");
    });
}

/// Native targets: the eval setter moves the typed limit too — one limit for
/// both tiers (#820 part 3).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_eval_depth_limit_moves_the_typed_limit() {
    with_large_stack(|| {
        let e = Environment::with_stdlib();
        define_consume(&e);

        set_eval_depth_limit(50);
        assert_eq!(typed_call_depth_limit(), 50);
        budget(40, &e);
        assert_eq!(ok("(consume g)", &e), "40");
        budget(200, &e);
        let msg = err_of("(consume g)", &e);
        assert!(
            msg.contains("recursion limit exceeded (50 pending calls)"),
            "{msg}"
        );

        set_eval_depth_limit(lamedh::DEFAULT_EVAL_DEPTH_LIMIT);
        budget(200, &e);
        assert_eq!(ok("(consume g)", &e), "200");
    });
}

/// wasm32 keeps the tiers' separate limits: the eval setter does not move the
/// typed one there.
#[cfg(target_arch = "wasm32")]
#[test]
fn the_eval_depth_limit_does_not_move_the_typed_limit() {
    with_large_stack(|| {
        let e = Environment::with_stdlib();
        define_consume(&e);

        set_eval_depth_limit(50);
        assert_eq!(typed_call_depth_limit(), DEFAULT_TYPED_CALL_DEPTH_LIMIT);
        budget(200, &e);
        assert_eq!(ok("(consume g)", &e), "200");
    });
}

/// Native targets: `set_typed_call_depth_limit` is an alias of
/// `set_eval_depth_limit` — it moves the interpreter's limit (and the Lisp
/// ceiling) exactly as the eval setter does (#820 part 3).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_typed_setter_aliases_the_eval_setter() {
    with_large_stack(|| {
        let e = Environment::with_stdlib();
        let default = lamedh::DEFAULT_EVAL_DEPTH_LIMIT;
        assert_eq!(typed_call_depth_limit(), default);
        assert_eq!(lamedh::eval_depth_limit(), default);

        set_typed_call_depth_limit(70);
        assert_eq!(lamedh::eval_depth_limit(), 70);
        assert_eq!(typed_call_depth_limit(), 70);
        // The Lisp view follows the same one limit, ceiling included.
        assert_eq!(ok("(eval-depth-limit)", &e), "70");
        assert_eq!(ok("(set-eval-depth-limit! 70)", &e), "70");
        let msg = err_of("(set-eval-depth-limit! 71)", &e);
        assert!(msg.contains("limit must be between 1 and 70"), "{msg}");

        set_typed_call_depth_limit(default);
        assert_eq!(lamedh::eval_depth_limit(), default);
    });
}
