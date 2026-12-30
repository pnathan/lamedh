//! Issue #818: indexing a string by character is O(1) when the string is
//! ASCII. `LispVal::String` now carries a `LispStr` (text plus a precomputed
//! all-ASCII flag), so `string-length*`, `length`, `substring`, `index`,
//! `char-at` (and the regex boundary conversions) answer character-index
//! queries in constant time for ASCII strings, with identical results and
//! errors for every other string.
//!
//! Coverage: a table comparing every character-indexed function against a
//! simple `chars().collect::<Vec<char>>()` reference on ASCII, 2-, 3- and
//! 4-byte, combining-mark and mixed strings, at every index from -1 to
//! length + 1 (results and errors); unit tests of `LispStr`'s three methods
//! against the same reference; a not-quadratic timing check; and string
//! identity (`eq`) through a binding, list, array, record and hash table.

use lamedh::environment::Environment;
use lamedh::lispstr::LispStr;
use lamedh::{LispVal, Shared, eval_str, printer};
use std::time::Instant;

/// The 12 test strings: empty, ASCII, and characters of 2, 3 and 4 bytes,
/// combining marks and mixed widths.
fn test_strings() -> Vec<String> {
    vec![
        String::new(),
        "a".to_string(),
        "abc".to_string(),
        "Hello, World! 123".to_string(),
        "héllo".to_string(),
        "λ".to_string(),
        "世界".to_string(),
        "🎉🎊".to_string(),
        "aé世🎉z".to_string(),
        "e\u{301}x".to_string(),
        "\u{7f}\u{80}\u{ff}".to_string(),
        "abcdefghij".repeat(6),
    ]
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// A Lisp expression that evaluates to exactly `s`, built from `code-char`
/// calls so no reader escaping is involved.
fn lisp_expr(s: &str) -> String {
    if s.is_empty() {
        return "(concat)".to_string();
    }
    let parts: Vec<String> = s
        .chars()
        .map(|c| format!("(code-char {})", c as u32))
        .collect();
    format!("(concat {})", parts.join(" "))
}

/// Evaluate one form; `Ok(printed)` for a value, `Err(message)` for an error.
fn run(env: &Shared<Environment>, form: &str) -> Result<String, String> {
    match eval_str(form, env) {
        Ok(v) => Ok(printer::print(&v)),
        Err(e) => Err(format!("{e}")),
    }
}

/// Print a Lisp string value the way the evaluator's output would.
fn printed(s: &str) -> String {
    printer::print(&LispVal::string(s))
}

/// The reference for `(index s i)` / `(char-at s i)`: the i-th character as
/// a one-character string, or a bounds error. A negative i wraps to a huge
/// usize in the kernel, which is simply out of bounds.
fn ref_char_at(s: &str, i: i64) -> Result<String, String> {
    let c = chars(s);
    if i >= 0 && (i as usize) < c.len() {
        Ok(c[i as usize].to_string())
    } else {
        Err(format!(
            "index {} out of bounds (length {})",
            i as usize,
            c.len()
        ))
    }
}

/// The reference for `(substring s start [end])`, mirroring the kernel's
/// clamping and error rules in character space.
fn ref_substring(s: &str, start: i64, end: Option<i64>) -> Result<String, String> {
    let c = chars(s);
    let len = c.len();
    if start < 0 {
        return Err("start must be a non-negative integer".to_string());
    }
    let start = start as usize;
    let end = match end {
        None => None,
        Some(e) if e < 0 => return Err("end must be a non-negative integer".to_string()),
        Some(e) => Some(e as usize),
    };
    match end {
        None => Ok(c[start.min(len)..].iter().collect()),
        Some(end) => {
            let (first, second) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            let first_b = (first < len).then_some(first);
            let second_b = if first == second {
                first_b
            } else if first_b.is_some() {
                (second < len).then_some(second)
            } else {
                None
            };
            let (sb, eb) = if start <= end {
                (first_b, second_b)
            } else {
                (second_b, first_b)
            };
            if eb.is_some() && (sb.is_none() || start > end) {
                return Err("substring start must not exceed end".to_string());
            }
            Ok(c[sb.unwrap_or(len)..eb.unwrap_or(len)].iter().collect())
        }
    }
}

#[test]
fn string_functions_match_reference_at_every_index() {
    let env = Environment::with_stdlib();
    for s in test_strings() {
        let lit = lisp_expr(&s);
        let len = chars(&s).len() as i64;
        // Length in characters.
        for f in ["string-length*", "length"] {
            assert_eq!(
                run(&env, &format!("({f} {lit})")),
                Ok(len.to_string()),
                "{f} {s:?}"
            );
        }
        for i in -1..=len + 1 {
            // (index s i)
            let actual = run(&env, &format!("(index {lit} {i})"));
            match ref_char_at(&s, i) {
                Ok(expected) => assert_eq!(actual, Ok(printed(&expected)), "index {s:?} {i}"),
                Err(msg) => assert!(
                    actual.as_ref().is_err_and(|e| e.contains(&msg)),
                    "index {s:?} {i}: {actual:?} (want error containing {msg:?})"
                ),
            }
            // (char-at s i) — its error message names i and the length.
            let actual = run(&env, &format!("(char-at {lit} {i})"));
            match ref_char_at(&s, i) {
                Ok(expected) => assert_eq!(actual, Ok(printed(&expected)), "char-at {s:?} {i}"),
                Err(_) => {
                    let want =
                        format!("CHAR-AT: index {i} out of bounds for string of length {len}");
                    assert!(
                        actual.as_ref().is_err_and(|e| e.contains(&want)),
                        "char-at {s:?} {i}: {actual:?} (want error containing {want:?})"
                    );
                }
            }
            // (substring s i)
            let actual = run(&env, &format!("(substring {lit} {i})"));
            match ref_substring(&s, i, None) {
                Ok(expected) => assert_eq!(actual, Ok(printed(&expected)), "substring {s:?} {i}"),
                Err(msg) => assert!(
                    actual.as_ref().is_err_and(|e| e.contains(&msg)),
                    "substring {s:?} {i}: {actual:?} (want error containing {msg:?})"
                ),
            }
            // (substring s i j) for every j.
            for j in -1..=len + 1 {
                let actual = run(&env, &format!("(substring {lit} {i} {j})"));
                match ref_substring(&s, i, Some(j)) {
                    Ok(expected) => {
                        assert_eq!(actual, Ok(printed(&expected)), "substring {s:?} {i} {j}")
                    }
                    Err(msg) => assert!(
                        actual.as_ref().is_err_and(|e| e.contains(&msg)),
                        "substring {s:?} {i} {j}: {actual:?} (want error containing {msg:?})"
                    ),
                }
            }
        }
    }
}

#[test]
fn lispstr_methods_match_char_reference() {
    for s in test_strings() {
        let ls = LispStr::from(s.as_str());
        let c = chars(&s);
        let len = c.len();
        assert_eq!(ls.char_count(), len, "char_count {s:?}");
        assert_eq!(ls.is_ascii(), s.is_ascii(), "is_ascii {s:?}");
        // byte_of_char at every index from 0 to len + 2.
        for i in 0..=len + 2 {
            let expected = s
                .char_indices()
                .nth(i)
                .map(|(b, _)| b)
                .or((i == len).then_some(s.len()));
            assert_eq!(ls.byte_of_char(i), expected, "byte_of_char({s:?}, {i})");
        }
        // char_slice over every pair of indices.
        for i in 0..=len + 1 {
            for j in 0..=len + 1 {
                let byte = |k: usize| s.char_indices().nth(k).map(|(b, _)| b).unwrap_or(s.len());
                let expected = if i > j || i > len || j > len {
                    None
                } else {
                    Some(&s[byte(i)..byte(j)])
                };
                assert_eq!(ls.char_slice(i, j), expected, "char_slice({s:?}, {i}, {j})");
            }
        }
        // The text conversions round-trip.
        assert_eq!(ls.as_str(), s);
        assert_eq!(ls.to_string(), s);
        assert_eq!(LispStr::from(s.clone()).into_string(), s);
    }
}

#[test]
fn ascii_indexing_is_not_quadratic() {
    let env = Environment::with_stdlib();
    let bench = |n: usize| {
        let form = format!(
            "(progn (setq *s* (make-string {n})) (setq *acc* 0) \
             (dotimes (i {n}) (setq *acc* (+ *acc* (string-length* (char-at *s* i))))) *acc*)"
        );
        // The best of three, so that a busy machine does not decide.
        (0..3)
            .map(|_| {
                let start = Instant::now();
                let out = run(&env, &form);
                assert_eq!(out, Ok(n.to_string()), "loop of {n} char-at calls");
                start.elapsed()
            })
            .min()
            .expect("three runs")
    };
    let t20 = bench(20_000);
    let t80 = bench(80_000);
    // Linear indexing: 4x the characters takes about 4x the time. Quadratic
    // would be 16x; allow up to 10x for scheduling noise.
    assert!(
        t80 <= t20 * 10,
        "char-at loop: 20 KB took {t20:?}, 80 KB took {t80:?} (ratio {:?}, must be <= 10)",
        t80.as_secs_f64() / t20.as_secs_f64()
    );
}

#[test]
fn string_identity_is_preserved_through_containers() {
    let env = Environment::with_stdlib();
    let form = "(progn (defrecord myrec (x)) \
        (let ((s \"identity-check\")) \
        (list (eq s s) \
              (eq (car (list s)) s) \
              (eq (aref (list->array (list s)) 0) s) \
              (let ((h (make-hash-table))) (sethash h s s) (eq (gethash h s) s)) \
              (eq (myrec-x (make-myrec s)) s))))";
    assert_eq!(run(&env, form), Ok("(T T T T T)".to_string()));

    // The same at the value level: cloning the LispVal keeps pointer identity.
    let s = LispVal::string("identity-check");
    let t = s.clone();
    let (LispVal::String(a), LispVal::String(b)) = (&s, &t) else {
        panic!("not strings")
    };
    assert!(Shared::ptr_eq(a, b));
}
