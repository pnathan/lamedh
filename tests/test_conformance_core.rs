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

/// The host outcome: the printed last value, or `ERROR: message`.
fn host(source: &str) -> String {
    let env = env_with_stdlib();
    match eval_all(source, &env) {
        Ok(v) => v.last().map_or_else(|| "NIL".into(), printer::print),
        Err(e) => format!("ERROR: {}", message_of(&e.to_string())),
    }
}

/// The condition message without the `Error: ` the host adds when it renders an error.
fn message_of(rendered: &str) -> &str {
    rendered.strip_prefix("Error: ").unwrap_or(rendered)
}

/// Whether an outcome matches an EXPECT (`ERROR` matches any error outcome).
fn meets(outcome: &str, expect: &str) -> bool {
    if expect == "ERROR" {
        outcome.starts_with("ERROR: ")
    } else {
        outcome == expect
    }
}

/// Branch swap for the non-vacuity check.
const MUTATE: &str = "(defun $mut (x) (cond ((atom x) x) \
    ((and (eq (car x) 'if) (= (length x) 4)) \
     (list 'if ($mut (cadr x)) ($mut (cadddr x)) ($mut (caddr x)))) \
    (t (cons ($mut (car x)) ($mut (cdr x))))))";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    /// swap the branches of every `if` in the elaborated term
    SwapIf,
    /// replace the elaborated term by a constant
    Constant,
}

/// The outcomes of the core run: value text, `ERROR: message`, or
/// `REFUSED: message` for any message from core-eval or the elaborator itself.
fn core(source: &str, mode: Mode) -> String {
    let env = env_with_stdlib();
    eval_all("(require 'elaborate)", &env).expect("elaborate loads");
    eval_all(MUTATE, &env).expect("mutator defines");
    let form = format!("(core-case-form {})", lisp_string(source));
    let term = match mode {
        Mode::Plain => format!("(elaborate {form})"),
        Mode::SwapIf => format!("($mut (elaborate {form}))"),
        Mode::Constant => format!("(progn (elaborate {form}) '(quote $mutant))"),
    };
    // A condition is captured with its message, so a refusal is not read as ERROR.
    let mut program = format!(
        "(handler-case (core-eval {term}) (error (e) (list '$core-error (error-message e))))"
    );
    // A mutated loop need not terminate (a swapped `if` can undo its exit test),
    // so a mutant runs under a step budget and exhausting it is a disagreement.
    if mode == Mode::SwapIf {
        program = format!("(with-fuel 2000000 {program})");
    }
    match eval_all(&program, &env) {
        Ok(v) => {
            let last = v.last().cloned().unwrap_or(LispVal::Nil);
            match &last {
                LispVal::Cons(_) => {
                    let items = last.as_list_vec().unwrap_or_default();
                    match (items.first(), items.get(1)) {
                        (Some(LispVal::Symbol(h)), Some(LispVal::String(m)))
                            if h.borrow().name == "$CORE-ERROR" && items.len() == 2 =>
                        {
                            if m.starts_with("core-eval:") || m.starts_with("elaborate:") {
                                format!("REFUSED: {m}")
                            } else {
                                format!("ERROR: {m}")
                            }
                        }
                        _ => printer::print(&last),
                    }
                }
                _ => printer::print(&last),
            }
        }
        // an unmatched throw and the like escape the handler as host errors
        Err(e) => format!("ERROR: {}", message_of(&e.to_string())),
    }
}

/// The ids of the Core-subset cases, from the X1 selector itself.
fn subset_ids() -> Vec<String> {
    let env = env_with_stdlib();
    eval_all("(require 'elaborate)", &env).expect("elaborate loads");
    env.enable_feature("READ-FS");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("conformance/cases");
    let v = eval_all(
        &format!(
            "(mapcar #'car (car (core-corpus-select {})))",
            lisp_string(&dir.to_string_lossy())
        ),
        &env,
    )
    .expect("core-corpus-select runs");
    v.last()
        .expect("a value")
        .as_list_vec()
        .expect("a list of ids")
        .iter()
        .map(string_arg)
        .collect()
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

fn run(mode: Mode) -> Report {
    let known = known();
    let ids = subset_ids();
    let mut r = Report {
        subset: 0,
        pass: 0,
        known_fail: 0,
        fail: vec![],
        stale: vec![],
    };
    for c in cases().into_iter().filter(|c| ids.contains(&c.id)) {
        r.subset += 1;
        let want = host(&c.source);
        assert!(
            meets(&want, &c.expect),
            "{}: the host outcome {want} does not meet EXPECT {}",
            c.id,
            c.expect
        );
        let got = core(&c.source, mode);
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
    assert_eq!(
        r.subset,
        ids.len(),
        "a selected case is missing from cases()"
    );
    r
}

#[test]
fn core_eval_agrees_with_eval_on_the_corpus() {
    with_large_stack(|| {
        let r = run(Mode::Plain);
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
        let swapped = run(Mode::SwapIf);
        let n = swapped.fail.len() + swapped.known_fail;
        println!("if-swap: {n} of {} disagree", swapped.subset);
        assert!(
            n >= 3,
            "swapping `if` branches changed {n} results; vacuous"
        );
        // a constant term must disagree everywhere, ERROR cases included
        let constant = run(Mode::Constant);
        assert_eq!(
            constant.fail.len() + constant.known_fail,
            constant.subset,
            "a constant term still agrees with eval on some case: {:?}",
            constant.pass
        );
    });
}

#[test]
fn unmatched_throw_is_a_host_error_not_an_abort() {
    with_large_stack(|| {
        let src = "(throw 'nobody 1)";
        let h = host(src);
        assert!(h.starts_with("ERROR: ") && h.contains("THROW"), "{h}");
        assert_eq!(core(src, Mode::Plain), h);
    });
}
