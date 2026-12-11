//! The cross-definition cache of derived callee schemes (#702).
//!
//! Every `defun` is checked, and the checker derives the scheme of each
//! untyped callee from its body (#308). Those derivations are now kept
//! between definitions and reused while nothing they read has changed. These
//! tests check that reuse is never observable: the same history of
//! definitions and redefinitions must report the same `see-type` and
//! `check-type` with the cache as without it, and every cache hit (here and
//! during a full stdlib load) must agree with a fresh derivation.

mod test_helpers;

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line, with_large_stack};
use test_helpers::env_with_stdlib;

/// Run `f` with the cache's self-check on: every reuse of a cached scheme
/// is re-derived and compared (panics on a mismatch).
fn verified<T>(f: impl FnOnce() -> T) -> T {
    lamedh::jit::set_verify_scheme_cache(true);
    let out = f();
    lamedh::jit::set_verify_scheme_cache(false);
    out
}

fn observe(env: &Shared<Environment>, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .flat_map(|n| {
            [
                eval_line(&format!("(see-type '{n})"), env),
                eval_line(&format!("(check-type {n})"), env),
            ]
        })
        .collect()
}

fn run(history: &[&str], names: &[&str]) -> Vec<String> {
    let env = env_with_stdlib();
    for form in history {
        eval_line(form, &env);
    }
    observe(&env, names)
}

/// Evaluate `history` twice, with the cache and without it, and require
/// identical `see-type` and `check-type` for every name in `names`.
fn assert_cache_invisible(history: &[&str], names: &[&str]) {
    let cached = verified(|| run(history, names));
    lamedh::jit::set_scheme_cache_off(true);
    let uncached = run(history, names);
    lamedh::jit::set_scheme_cache_off(false);
    assert_eq!(cached, uncached);
}

#[test]
fn full_stdlib_load_agrees_with_fresh_derivations() {
    with_large_stack(|| {
        verified(|| {
            let env = Environment::with_stdlib_fresh();
            eval_line("(defun the-hp (x) (record-ref x 'hp))", &env);
            eval_line("(defun weak-p (x) (< (the-hp x) 3))", &env);
            assert_eq!(
                eval_line("(see-type 'weak-p)", &env),
                "(CHECKED (FORALL (A) (-> ((RECORD ((HP INT64)) A)) BOOL)))"
            );
        })
    });
}

#[test]
fn redefining_a_callee_reaches_its_callers() {
    assert_cache_invisible(
        &[
            "(defun the-hp (x) (record-ref x 'hp))",
            "(defun weak-p (x) (< (the-hp x) 3))",
            "(defun other (x) (weak-p x))",
            "(defun the-hp (x) (record-ref x 'mp))",
            "(defun again (x) (weak-p x))",
        ],
        &["weak-p", "other", "again"],
    );
}

#[test]
fn a_callee_defined_later_reaches_earlier_callers() {
    assert_cache_invisible(
        &[
            "(defun uses (x) (later x))",
            "(defun top1 (x) (uses x))",
            "(defun later (x) (+ x 1))",
            "(defun top2 (x) (uses x))",
        ],
        &["uses", "top1", "top2"],
    );
}

#[test]
fn a_callee_turned_typed_reaches_callers() {
    assert_cache_invisible(
        &[
            "(defun leaf (x) x)",
            "(defun mid (x) (leaf x))",
            "(defun top1 (x) (mid x))",
            "(defun-typed (leaf int64) ((x int64)) (+ x 1))",
            "(defun top2 (x) (mid x))",
        ],
        &["mid", "top1", "top2"],
    );
}

#[test]
fn a_declared_scheme_reaches_callers() {
    assert_cache_invisible(
        &[
            "(defun leaf (x) x)",
            "(defun mid (x) (leaf x))",
            "(defun top1 (x) (mid x))",
            "(declare-type! 'leaf '(-> (int64) int64))",
            "(defun top2 (x) (mid x))",
        ],
        &["mid", "top1", "top2"],
    );
}

#[test]
fn mutual_recursion_and_rebinding_by_def() {
    assert_cache_invisible(
        &[
            "(defun ev-p (n) (if (= n 0) t (od-p (- n 1))))",
            "(defun od-p (n) (if (= n 0) nil (ev-p (- n 1))))",
            "(defun top1 (n) (ev-p n))",
            "(def od-p (lambda (n) (car n)))",
            "(defun top2 (n) (ev-p n))",
            "(defun top3 (n) (od-p n))",
        ],
        &["top1", "top2", "top3"],
    );
}

extern "C" fn clamp_host(x: i64) -> i64 {
    x.clamp(0, 100)
}

#[test]
fn a_typed_definition_shadowing_a_host_reaches_callers() {
    let history = [
        // `car`/`list` keep `helper` off the native tier, so callers reach
        // it through a derived (cacheable) scheme.
        "(defun helper (x) (car (list (clamp-h x))))",
        "(defun top1 (y) (helper y))",
        "(defun-typed (clamp-h float64) ((x float64)) x)",
        "(defun top2 (y) (helper y))",
    ];
    let names = ["helper", "top1", "top2"];
    let run_hosted = || {
        let env = env_with_stdlib();
        env.register_typed_host_fn("clamp-h", clamp_host as extern "C" fn(i64) -> i64);
        for form in history {
            eval_line(form, &env);
        }
        observe(&env, &names)
    };
    let cached = verified(run_hosted);
    lamedh::jit::set_scheme_cache_off(true);
    let uncached = run_hosted();
    lamedh::jit::set_scheme_cache_off(false);
    assert_eq!(cached, uncached);
}
