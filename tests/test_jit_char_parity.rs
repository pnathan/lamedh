//! Differential CODE-CHAR / CHAR-CODE parity tests between the tree-walking
//! evaluator and the typed tiers (issue #281).
//!
//! Differential CODE-CHAR / CHAR-CODE parity tests between the tree-walking
//! evaluator and the typed tiers (issues #281, #818).
//!
//! * **CODE-CHAR** — a `char` is now a Unicode scalar value (#818), so both
//!   the evaluator and the typed tiers represent every code point
//!   `char::from_u32` accepts, identically. An invalid argument (negative,
//!   surrogate, above 0x10FFFF) records the evaluator's own error message in
//!   every tier; nothing is ever silently masked to a byte.
//!
//! * **CHAR-CODE** — the evaluator accepts a char *or* a one-character string.
//!   The typed checker accepted only `char`, so `check-type` could reject a
//!   program the interpreter runs (#202 direction). In checker mode it now also
//!   accepts a string / `(array char)` operand. In codegen mode a scalar
//!   `char` is still required (a boxed string is not an unboxed scalar char),
//!   which is correct.

use lamedh::environment::Environment;
use lamedh::eval_line;
use lamedh::jit::{Jit, Value};
use lamedh::reader::read;

fn jit_with(defs: &[&str]) -> Jit {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    for src in defs {
        let form = read(src, &env).unwrap_or_else(|e| panic!("read failed for `{src}`: {e}"));
        j.define(&form)
            .unwrap_or_else(|e| panic!("define failed for `{src}`: {e}"));
    }
    j
}

/// (compiled, deopt-interpreter, traced) results for `name(args)`.
fn call_all_tiers(j: &Jit, name: &str, args: &[Value]) -> [Result<Value, String>; 3] {
    j.compile_all();
    let compiled = j.call(name, args);
    j.deoptimize_all();
    let interpreted = j.call(name, args);
    let traced = j.trace_call(name, args).map(|(v, _log)| v);
    [compiled, interpreted, traced]
}

fn assert_all_tiers_error(j: &Jit, name: &str, args: &[Value], expected: &str) {
    let labels = ["compiled", "deopt-interpreter", "traced"];
    for (tier, r) in labels.iter().zip(call_all_tiers(j, name, args)) {
        match r {
            Err(msg) => assert_eq!(msg, expected, "{tier} tier: message must match"),
            Ok(v) => panic!("{tier} tier: expected error `{expected}`, got {v:?}"),
        }
    }
}

// ---- CODE-CHAR: out-of-range errors ---------------------------------------

#[test]
fn code_char_negative_matches_evaluator_all_tiers() {
    // The evaluator errors on a negative code point; the typed tiers reuse the
    // exact same message.
    let ev = eval_line("(code-char -1)", &Environment::with_stdlib());
    assert_eq!(
        ev,
        "Error: CODE-CHAR: expected a non-negative integer, got -1"
    );
    let j = jit_with(&["(defun-typed (mk char) ((n int64)) (code-char n))"]);
    assert_all_tiers_error(
        &j,
        "mk",
        &[Value::Int(-1)],
        "CODE-CHAR: expected a non-negative integer, got -1",
    );
}

#[test]
fn code_char_above_byte_range_is_a_scalar_all_tiers() {
    // 321 is a valid Unicode scalar (#818): every tier, and the evaluator,
    // yield the same character. The old silent mask to `#\A` (321 & 0xff == 65)
    // is gone.
    let j = jit_with(&["(defun-typed (mk char) ((n int64)) (code-char n))"]);
    for r in call_all_tiers(&j, "mk", &[Value::Int(321)]) {
        assert_eq!(r.unwrap(), Value::Char('\u{131}'), "code-char(321)");
    }
    let ev = eval_line("(code-char 321)", &Environment::with_stdlib());
    assert_eq!(ev, "'İ'", "evaluator code-char(321) is the same character");
}

#[test]
fn code_char_invalid_code_errors_all_tiers() {
    // Surrogates and values above 0x10FFFF are invalid: every typed tier
    // records the evaluator's own message.
    let j = jit_with(&["(defun-typed (mk char) ((n int64)) (code-char n))"]);
    for n in [0xD800i64, 0xDFFF, 0x110000] {
        assert_all_tiers_error(
            &j,
            "mk",
            &[Value::Int(n)],
            &format!("code-char: {n} is not a valid code point (0 to 1114111 without surrogates)"),
        );
    }
}

#[test]
fn code_char_in_range_still_works_all_tiers() {
    let j = jit_with(&["(defun-typed (mk char) ((n int64)) (code-char n))"]);
    for (n, c) in [(0i64, '\0'), (65, 'A'), (255, '\u{ff}'), (0x2192, '→')] {
        for r in call_all_tiers(&j, "mk", &[Value::Int(n)]) {
            assert_eq!(r.unwrap(), Value::Char(c), "in-range code-char({n})");
        }
    }
}

// ---- CHAR-CODE: checker-mode acceptance -----------------------------------

#[test]
fn char_code_checker_accepts_string_operand() {
    // `check-type` must not reject `(char-code <string>)`: the evaluator runs
    // it (first char's code point). A char operand still checks, and a genuine
    // non-char/non-string operand (int64) is still rejected.
    let mut j = Jit::new();
    let env = Environment::new_with_builtins();

    let s_form = read("(char-code \"abc\")", &env).unwrap();
    assert_eq!(
        j.check_expr(&s_form, None).unwrap(),
        "int64",
        "char-code of a string must check in checker mode (#281)"
    );

    // The evaluator indeed runs the same expression rather than erroring.
    let ev = eval_line("(char-code \"abc\")", &Environment::with_stdlib());
    assert_eq!(
        ev, "97",
        "evaluator char-code of a string is the first code point"
    );

    let n_form = read("(char-code 5)", &env).unwrap();
    assert!(
        j.check_expr(&n_form, None).is_err(),
        "char-code of a plain int64 is still a type error"
    );
}

#[test]
fn char_code_codegen_still_requires_char() {
    // In codegen mode a scalar `char` operand is required (and works); a boxed
    // string is not a scalar char, so a `defun-typed` body applying char-code
    // to a whole `(array char)` argument is correctly rejected.
    let j = jit_with(&["(defun-typed (code int64) ((c char)) (char-code c))"]);
    j.compile_all();
    assert_eq!(j.call("code", &[Value::Char('A')]).unwrap(), Value::Int(65));

    let env = Environment::new_with_builtins();
    let mut j2 = Jit::new();
    let form = read(
        "(defun-typed (bad int64) ((s (array char))) (char-code s))",
        &env,
    )
    .unwrap();
    assert!(
        j2.define(&form).is_err(),
        "codegen must reject char-code on a whole string (not a scalar char)"
    );
}
