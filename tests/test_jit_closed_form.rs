//! 0.5.1: closed-form evaluation of self-tail-recursive accumulator loops
//! (`src/jit/closed.rs`). Host-visible semantics that must not move: the
//! result, the sticky `OVERFLOW` flag (a wrapping loop still runs and still
//! sets it), fuel exhaustion under `with-fuel`, and calls from compiled
//! callers (the native prologue, not only the membrane).

use lamedh::environment::Environment;
use lamedh::jit::set_closed_form_enabled;
use lamedh::{Shared, eval_all, eval_str, with_large_stack};

fn p(src: &str, env: &Shared<Environment>) -> String {
    match eval_str(src, env) {
        Ok(v) => lamedh::printer::print(&v),
        Err(e) => format!("ERR {e}"),
    }
}

const DEFS: &str = "
(defun-typed (tsum int64) ((n int64) (acc int64))
  (if (= n 0) acc (tsum (- n 1) (+ acc n))))
(defun-typed (sq-up int64) ((k int64) (b int64) (acc int64))
  (if (> k b) acc (sq-up (+ k 1) b (+ acc (* k k)))))
(defun-typed (outer int64) ((r int64) (acc int64))
  (if (= r 0) acc (outer (- r 1) (+ acc (tsum 1000000 r)))))";

/// Evaluate `expr` in a fresh world with the fast path on or off; report
/// the printed result and whether `OVERFLOW` ended up set.
fn observe(expr: &str, on: bool) -> (String, String) {
    set_closed_form_enabled(on);
    let env = Environment::with_stdlib();
    eval_all(DEFS, &env).unwrap();
    let v = p(expr, &env);
    let flag = p("(flag-set-p 'overflow)", &env);
    set_closed_form_enabled(true);
    (v, flag)
}

#[test]
fn results_and_overflow_flag_match_the_loop() {
    with_large_stack(|| {
        for expr in [
            "(tsum 0 0)",
            "(tsum 10 0)",
            "(tsum 100000 -7)",
            "(sq-up -50 2000 0)",
            "(sq-up 5 4 99)",
            "(outer 30 0)",
        ] {
            let on = observe(expr, true);
            let off = observe(expr, false);
            assert_eq!(on, off, "{expr}");
            assert_eq!(on.1, "()", "{expr} must not set OVERFLOW");
        }
        // n(n+1)/2 = MAX - 2147483647: the last input that fits (too long
        // to also run as a loop here; `closed.rs` pins it against i128)...
        let (v, flag) = observe("(tsum 4294967295 2147483647)", true);
        assert_eq!(
            (v.as_str(), flag.as_str()),
            (i64::MAX.to_string().as_str(), "()")
        );
        // ...and one past a wrap: the loop runs (fast path declines) and
        // sets the flag exactly as before. Small enough count to run here.
        let expr = "(sq-up 3037000000 3037000600 0)";
        let on = observe(expr, true);
        assert_eq!(on, observe(expr, false), "{expr}");
        assert_eq!(on.1, "T", "{expr} wraps and must set OVERFLOW");
        assert_eq!(
            observe("(tsum 4294967295 2147483647)", true).0,
            i64::MAX.to_string()
        );
    });
}

#[cfg(feature = "jit")]
#[test]
fn compiled_callers_get_the_fast_path() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(DEFS, &env).unwrap();
        assert_eq!(p("(compiled-p 'outer)", &env), "NATIVE");
        // 10^5 calls of a 10^6-iteration loop: ~10^11 loop steps if the
        // prologue did not fire, a few milliseconds if it does.
        let want: i128 = (1..=100_000i128).map(|r| 500_000_500_000 + r).sum();
        assert_eq!(p("(outer 100000 0)", &env), want.to_string());
    });
}

#[test]
fn fuel_still_meters_every_iteration() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_all(DEFS, &env).unwrap();
        let out = p(
            "(handler-case (with-fuel 1000 (tsum 10000000 0))
               (error (er) (error-message er)))",
            &env,
        );
        assert!(out.contains("fuel exhausted"), "got {out}");
        assert_eq!(p("(with-fuel 100000 (tsum 100 0))", &env), "5050");
    });
}
