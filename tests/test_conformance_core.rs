// R4 (#910): `core-eval` agrees with `eval` on the Core subset of the
// conformance corpus.
//
// The subset is the one `core-corpus-select` picks (X1, #920; D5). For each
// member, the case source runs twice in fresh worlds: through the host (the
// same procedure as `test_conformance.rs`) and as `(core-eval (elaborate F))`.
// The printed results must be equal, and equal to the case's EXPECT.
//
// An `ERROR` result agrees only when both sides signal. A core-eval refusal
// (`core-eval: unsupported term`, `elaborate:`) is inconclusive and never counts
// as agreement on an error.
//
// `conformance/ports/core-known-divergences.txt` lists `ID reason` lines for the
// members that disagree. Protocol of `run-asm.py`: PASS, KNOWN-FAIL, FAIL
// (unlisted disagreement), STALE (listed but agrees). FAIL and STALE fail the
// test.
//
// Non-vacuity: `perturbed_core_eval_disagrees` swaps the branches of every
// `if` in the elaborated term and requires the run to report disagreements.

mod test_helpers;

use lamedh::{LispVal, eval_all, printer, reader, with_large_stack};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use test_helpers::env_with_stdlib;

/// A floor under the subset size (36 when written), so a selector regression
/// cannot empty the test.
const MIN_SUBSET: usize = 30;

struct Case {
    id: String,
    source: String,
    expect: String,
}

fn string_arg(v: &LispVal) -> String {
    match v {
        LispVal::String(s) => (**s).clone(),
        other => panic!("case operand is not a string: {}", printer::print(other)),
    }
}

fn cases() -> Vec<Case> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("conformance/cases");
    let env = env_with_stdlib();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("conformance/cases is readable")
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "lisp"))
        .filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with("99-"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).expect("case file is readable");
        for form in reader::read_all(&text, &env).expect("case file reads") {
            let items = form.as_list_vec().expect("case is a list");
            out.push(Case {
                id: string_arg(&items[1]),
                source: string_arg(&items[3]),
                expect: string_arg(&items[4]),
            });
        }
    }
    out
}

fn lisp_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The host result: the printed last value, or "ERROR".
fn host(source: &str) -> String {
    let env = env_with_stdlib();
    match eval_all(source, &env) {
        Ok(v) => v.last().map_or_else(|| "NIL".into(), printer::print),
        Err(_) => "ERROR".into(),
    }
}

/// Branch swap for the non-vacuity check.
const MUTATE: &str = "(defun $mut (x) (cond ((atom x) x) \
    ((and (eq (car x) 'if) (= (length x) 4)) \
     (list 'if ($mut (cadr x)) ($mut (cadddr x)) ($mut (caddr x)))) \
    (t (cons ($mut (car x)) ($mut (cdr x))))))";

enum Core {
    NotInSubset,
    /// printed value, "ERROR", or "REFUSED: message"
    Ran(String),
}

fn core(source: &str, mutate: bool) -> Core {
    let env = env_with_stdlib();
    eval_all("(require 'elaborate)", &env).expect("elaborate loads");
    eval_all(MUTATE, &env).expect("mutator defines");
    let form = format!("(core-case-form {})", lisp_string(source));
    let reason = eval_all(
        &format!(
            "(core-subset-reason (core-case-form {}))",
            lisp_string(source)
        ),
        &env,
    );
    match reason {
        Ok(v) if v.last().is_some_and(|r| matches!(r, LispVal::Nil)) => {}
        _ => return Core::NotInSubset,
    }
    let term = if mutate {
        format!("($mut (elaborate {form}))")
    } else {
        format!("(elaborate {form})")
    };
    // A refusal is a condition; capture its message so it is not read as ERROR.
    let program = format!(
        "(handler-case (core-eval {term}) (error (e) (list '$core-error (error-message e))))"
    );
    match eval_all(&program, &env) {
        Ok(v) => {
            let last = v.last().cloned().unwrap_or(LispVal::Nil);
            let text = printer::print(&last);
            if let Some(rest) = text.strip_prefix("($CORE-ERROR ") {
                if rest.contains("core-eval: unsupported term") || rest.contains("elaborate:") {
                    Core::Ran(format!("REFUSED: {rest}"))
                } else {
                    Core::Ran("ERROR".into())
                }
            } else {
                Core::Ran(text)
            }
        }
        // an unmatched throw and the like escape the handler as host errors
        Err(_) => Core::Ran("ERROR".into()),
    }
}

fn known() -> BTreeMap<String, String> {
    let p =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("conformance/ports/core-known-divergences.txt");
    let text = std::fs::read_to_string(&p).expect("core-known-divergences.txt is readable");
    let mut m = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (id, why) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        assert!(!why.trim().is_empty(), "{id}: a divergence needs a reason");
        assert!(
            m.insert(id.to_string(), why.trim().to_string()).is_none(),
            "{id} listed twice"
        );
    }
    m
}

struct Report {
    subset: usize,
    pass: usize,
    known_fail: usize,
    fail: Vec<String>,
    stale: Vec<String>,
}

fn run(mutate: bool) -> Report {
    let known = known();
    let mut r = Report {
        subset: 0,
        pass: 0,
        known_fail: 0,
        fail: vec![],
        stale: vec![],
    };
    for c in cases() {
        let got = match core(&c.source, mutate) {
            Core::NotInSubset => continue,
            Core::Ran(s) => s,
        };
        r.subset += 1;
        let want = host(&c.source);
        assert_eq!(want, c.expect, "{}: the host disagrees with EXPECT", c.id);
        let agrees = got == want;
        match (agrees, known.contains_key(&c.id)) {
            (true, false) => r.pass += 1,
            (false, true) => r.known_fail += 1,
            (false, false) => r
                .fail
                .push(format!("{}\n  host: {want}\n  core: {got}", c.id)),
            (true, true) => r.stale.push(c.id.clone()),
        }
    }
    r
}

#[test]
fn core_eval_agrees_with_eval_on_the_corpus() {
    with_large_stack(|| {
        let r = run(false);
        println!(
            "core conformance: subset {}, PASS {}, KNOWN-FAIL {}, FAIL {}, STALE {}",
            r.subset,
            r.pass,
            r.known_fail,
            r.fail.len(),
            r.stale.len()
        );
        assert!(r.subset >= MIN_SUBSET, "subset shrank to {}", r.subset);
        assert!(r.fail.is_empty(), "disagreements:\n{}", r.fail.join("\n"));
        assert!(
            r.stale.is_empty(),
            "stale divergence entries: {:?}",
            r.stale
        );
    });
}

#[test]
fn perturbed_core_eval_disagrees() {
    with_large_stack(|| {
        let r = run(true);
        println!(
            "perturbed: {} of {} disagree",
            r.fail.len() + r.known_fail,
            r.subset
        );
        assert!(
            r.fail.len() + r.known_fail >= 3,
            "swapping `if` branches changed {} results; the agreement check is vacuous",
            r.fail.len() + r.known_fail
        );
    });
}

#[test]
fn unmatched_throw_counts_as_error_not_abort() {
    with_large_stack(|| {
        let src = "(throw 'nobody 1)";
        assert_eq!(host(src), "ERROR");
        match core(src, false) {
            Core::Ran(s) => assert_eq!(s, "ERROR"),
            Core::NotInSubset => panic!("the probe left the Core subset"),
        }
    });
}
