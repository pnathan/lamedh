//! Documentation examples are tests (#840).
//!
//! Every ```` ```lisp ```` block in `README.md`, `lamedh-manual.md` and
//! `docs/*.md` is evaluated in a fresh core environment. A `; => VALUE`
//! annotation, trailing a form or on a line of its own right after it, is
//! compared with the printed value of that form: equal, or equal followed by
//! whitespace and prose (`; => (A . B)  a dotted pair`). `; => error ...`
//! expects the form to signal. Any other error fails the block.
//!
//! Block directives, as `;` comment lines anywhere in the block:
//!
//! - `; doc-test: skip` — do not run the block (illustrative code, or a block
//!   that needs state from elsewhere).
//! - `; doc-test: require NAME` — `(require 'NAME)` before the block runs
//!   (repeatable). Libraries never autoload, so a block that uses one says so.
//! - `; doc-test: no-fuel` — run the block without the kernel-fuel backstop
//!   the harness otherwise arms. An armed budget changes what a block can
//!   observe: it pins every definition to the interpreter (#284) and it is
//!   what `step-count` and `fuel-remaining` read. Such a block must
//!   terminate on its own.
//! - `; doc-test: native` — the block shows the native tier (`COMPILED`,
//!   `NATIVE`): it runs with `no-fuel`, and only in builds with the `jit`
//!   feature (a `--no-default-features` build reports `INTERPRETED`).
//!
//! `docs/generated-reference.md` is rewritten by `scripts/generate-docs.sh`
//! from `lib/99-help-data.lisp`, so directives cannot live in it; it is
//! checked only for balanced, readable forms (see [`GENERATED`]), as is
//! `docs/llms-txt-template.md`, which is spliced into `llms.txt`.

use lamedh::environment::Environment;
use lamedh::{LispError, LispVal, eval_all, printer, reader, with_large_stack};
use std::fs;

/// Files whose blocks are regenerated and carry no directives.
const GENERATED: &[&str] = &["docs/generated-reference.md", "docs/llms-txt-template.md"];

struct Block {
    file: String,
    line: usize,
    text: String,
}

fn doc_files() -> Vec<String> {
    let mut files = vec!["README.md".to_string(), "lamedh-manual.md".to_string()];
    for dir in ["docs", "docs/manual"] {
        let mut docs: Vec<String> = fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{dir}/: {e}"))
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect();
        docs.sort();
        files.extend(docs);
    }
    files
}

fn extract_blocks(file: &str) -> Vec<Block> {
    let src = fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut blocks = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (i, line) in src.lines().enumerate() {
        match &mut open {
            None => {
                if line.trim_end() == "```lisp" {
                    open = Some((i + 2, String::new()));
                }
            }
            Some((start, text)) => {
                if line.trim_end() == "```" {
                    blocks.push(Block {
                        file: file.to_string(),
                        line: *start,
                        text: std::mem::take(text),
                    });
                    open = None;
                } else {
                    text.push_str(line);
                    text.push('\n');
                }
            }
        }
    }
    blocks
}

/// Split `line` into code and a trailing `; => expected` annotation.
fn split_annotation(line: &str) -> (&str, Option<&str>) {
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if in_string {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
        } else if c == ';' {
            let comment = line[i + 1..].trim_start_matches(';').trim_start();
            let expected = comment.strip_prefix("=>").map(str::trim);
            return (&line[..i], expected);
        }
    }
    (line, None)
}

fn matches_expected(printed: &str, expected: &str) -> bool {
    printed == expected
        || expected
            .strip_prefix(printed)
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

fn check_value(
    result: &Result<Vec<LispVal>, LispError>,
    expected: &str,
    form: &str,
) -> Result<(), String> {
    let wants_error = expected.to_ascii_lowercase().starts_with("error");
    match result {
        Err(_) if wants_error => Ok(()),
        Err(e) => Err(format!("{}: signalled {e}", form.trim())),
        Ok(_) if wants_error => Err(format!("{}: expected an error", form.trim())),
        Ok(values) => {
            let printed = values.last().map(printer::print).unwrap_or_default();
            if matches_expected(&printed, expected) {
                Ok(())
            } else {
                Err(format!(
                    "{}: expected `{expected}`, got `{printed}`",
                    form.trim()
                ))
            }
        }
    }
}

enum Verdict {
    Skipped,
    Passed,
    Failed(String),
}

/// Join an annotation's continuation lines onto it: a `;` comment line
/// indented two or more spaces past the `;`, right after a line carrying a
/// `; => ...` annotation (or after another continuation), extends that
/// annotation, so a long expected value can wrap:
///
/// ```text
/// (list 1 2) ; => (1
/// ;               2)
/// ```
fn join_continuations(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut continuing = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let tail = trimmed.strip_prefix(';').unwrap_or("");
        let is_continuation = continuing
            && trimmed.starts_with(';')
            && !trimmed.starts_with(";;")
            && tail.starts_with("  ")
            && !tail.trim_start().starts_with("=>")
            && !tail.trim().is_empty();
        if is_continuation && let Some(prev) = out.last_mut() {
            prev.push(' ');
            prev.push_str(tail.trim());
            continue;
        }
        continuing = split_annotation(line).1.is_some();
        out.push(line.to_string());
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

fn run_block(block: &Block) -> Verdict {
    let mut requires = Vec::new();
    let mut fuel = true;
    for line in block.text.lines() {
        let Some(directive) = line.trim().strip_prefix(';') else {
            continue;
        };
        let directive = directive.trim_start_matches(';').trim();
        let Some(rest) = directive.strip_prefix("doc-test:") else {
            continue;
        };
        let mut words = rest.split_whitespace();
        match (words.next(), words.next()) {
            (Some("skip"), _) => return Verdict::Skipped,
            (Some("require"), Some(name)) => requires.push(name.to_string()),
            (Some("no-fuel"), None) => fuel = false,
            (Some("native"), None) if cfg!(feature = "jit") => fuel = false,
            (Some("native"), None) => return Verdict::Skipped,
            _ => return Verdict::Failed(format!("bad directive `{directive}`")),
        }
    }

    // A block that loops (template code such as `(while cond body)`) runs
    // out of fuel and fails instead of hanging the suite, unless it opted
    // out with `no-fuel` or `native`.
    lamedh::evaluator::set_kernel_fuel(if fuel { Some(20_000_000) } else { None });
    let env = Environment::with_core();
    for name in &requires {
        if let Err(e) = eval_all(&format!("(require '{name})"), &env) {
            return Verdict::Failed(format!("(require '{name}): {e}"));
        }
    }

    let mut chunk = String::new();
    // The bool records whether an annotation already checked the form,
    // so an expected error is not failed again after the loop.
    let mut last: Option<(String, Result<Vec<LispVal>, LispError>, bool)> = None;
    let text = join_continuations(&block.text);
    for line in text.lines() {
        let (code, expected) = split_annotation(line);
        if code.trim().is_empty() && chunk.is_empty() {
            // A comment line. An annotation on it checks the previous form.
            if let (Some(expected), Some((form, result, checked))) = (expected, &mut last) {
                if let Err(msg) = check_value(result, expected, form) {
                    return Verdict::Failed(msg);
                }
                *checked = true;
            }
            continue;
        }
        chunk.push_str(code);
        chunk.push('\n');
        if reader::is_incomplete(&chunk) {
            continue;
        }
        let form = std::mem::take(&mut chunk);
        let result = eval_all(&form, &env);
        // An unannotated form may be followed by an annotation line; an
        // error left unannotated fails the block after the loop.
        let checked = expected.is_some();
        if let Some(expected) = expected
            && let Err(msg) = check_value(&result, expected, &form)
        {
            return Verdict::Failed(msg);
        }
        last = Some((form, result, checked));
    }
    // An unannotated form that errored and was never given an `error`
    // annotation fails the block.
    if let Some((form, Err(e), false)) = &last {
        return Verdict::Failed(format!("{}: signalled {e}", form.trim()));
    }
    if !chunk.trim().is_empty() {
        return Verdict::Failed(format!("unterminated form: {}", chunk.trim()));
    }
    Verdict::Passed
}

/// Every block's forms must at least read (balanced, valid syntax).
fn reads_cleanly(block: &Block) -> Result<(), String> {
    let code: String = block
        .text
        .lines()
        .map(|l| split_annotation(l).0)
        .collect::<Vec<_>>()
        .join("\n");
    if reader::is_incomplete(&code) {
        return Err("unbalanced parentheses or unterminated string".to_string());
    }
    Ok(())
}

#[test]
fn documentation_examples_run_and_match_their_annotations() {
    let failures = with_large_stack(|| {
        let mut failures = Vec::new();
        let (mut ran, mut skipped) = (0usize, 0usize);
        for file in doc_files() {
            for block in extract_blocks(&file) {
                if std::env::var_os("DOC_TEST_TRACE").is_some() {
                    eprintln!("{}:{}", block.file, block.line);
                }
                let verdict = if GENERATED.contains(&file.as_str()) {
                    match reads_cleanly(&block) {
                        Ok(()) => Verdict::Passed,
                        Err(m) => Verdict::Failed(m),
                    }
                } else {
                    run_block(&block)
                };
                match verdict {
                    Verdict::Skipped => skipped += 1,
                    Verdict::Passed => ran += 1,
                    Verdict::Failed(m) => {
                        failures.push(format!("{}:{}: {m}", block.file, block.line))
                    }
                }
            }
        }
        eprintln!(
            "doc examples: {ran} passed, {skipped} skipped, {} failed",
            failures.len()
        );
        failures
    });
    assert!(
        failures.is_empty(),
        "{} documentation block(s) failed (fix the doc, or mark the block \
         `; doc-test: skip` / `; doc-test: require NAME` / `; doc-test: no-fuel` / `; doc-test: native`):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn directive_and_annotation_parsing() {
    assert_eq!(split_annotation("(+ 1 2) ; => 3"), ("(+ 1 2) ", Some("3")));
    assert_eq!(
        split_annotation("(print \"a;b\") ;; => \"a;b\""),
        ("(print \"a;b\") ", Some("\"a;b\""))
    );
    assert_eq!(split_annotation("; plain comment"), ("", None));
    assert!(matches_expected("(A . B)", "(A . B)  dotted pair"));
    assert!(!matches_expected("(A B)", "(A B C)"));
    assert!(!matches_expected("1", "10"));
}

#[test]
fn trailing_annotated_error_does_not_fail_block() {
    let block = |text: &str| Block {
        file: "test".to_string(),
        line: 1,
        text: text.to_string(),
    };
    // Annotated trailing error: expected, so the block passes.
    assert!(matches!(
        run_block(&block("(+ 1 2) ; => 3\n(car 1) ; => error\n")),
        Verdict::Passed
    ));
    // Same via an annotation line of its own after the form.
    assert!(matches!(
        run_block(&block("(car 1)\n; => error\n")),
        Verdict::Passed
    ));
    // Unannotated trailing error still fails the block.
    assert!(matches!(
        run_block(&block("(+ 1 2) ; => 3\n(car 1)\n")),
        Verdict::Failed(_)
    ));
}

#[test]
fn annotation_continuation_lines_join() {
    assert_eq!(
        join_continuations("(list 1 2) ; => (1\n;               2)\n(+ 1 2)\n"),
        "(list 1 2) ; => (1 2)\n(+ 1 2)\n"
    );
    // A prose comment right after an annotation (one space after `;`) is
    // not a continuation, nor is a `;;` comment.
    assert_eq!(
        join_continuations("(+ 1 2)\n; => 3\n; a note\n;;   aside\n"),
        "(+ 1 2)\n; => 3\n; a note\n;;   aside\n"
    );
    let block = Block {
        file: "test".to_string(),
        line: 1,
        text: "(list 1 2 3)\n; => (1 2\n;     3)\n".to_string(),
    };
    with_large_stack(move || assert!(matches!(run_block(&block), Verdict::Passed)));
}

#[test]
fn fuel_directives() {
    let block = |text: &str| Block {
        file: "test".to_string(),
        line: 1,
        text: text.to_string(),
    };
    // `native` either runs without fuel (jit builds) or is skipped.
    let native =
        block("; doc-test: native\n(defun nf-inc (x) (+ x 1))\n(compiled-p 'nf-inc) ; => NATIVE\n");
    let verdict = with_large_stack(move || run_block(&native));
    if cfg!(feature = "jit") {
        assert!(matches!(verdict, Verdict::Passed));
    } else {
        assert!(matches!(verdict, Verdict::Skipped));
    }
    let unfueled = block("; doc-test: no-fuel\n(+ 1 2) ; => 3\n");
    assert!(matches!(
        with_large_stack(move || run_block(&unfueled)),
        Verdict::Passed
    ));
}
