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
    let mut docs: Vec<String> = fs::read_dir("docs")
        .expect("docs/")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    docs.sort();
    files.extend(docs);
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

/// Count top-level forms in `src`: `(complete, trailing_incomplete)`.
/// Annotations are already stripped, so no comments remain; strings and
/// quoted forms are handled.
fn count_forms(src: &str) -> (usize, bool) {
    let mut complete = 0usize;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut in_atom = false;
    // A top-level atom made only of prefix characters (' ` , #) attaches
    // to the following form instead of counting as a form itself, so
    // `'(a b)` and `#(1 2)` are one form each.
    let mut atom_prefix_only = false;
    for c in src.chars() {
        if in_string {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => {
                    in_string = false;
                    if depth == 0 {
                        complete += 1;
                    }
                }
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                if depth == 0 && in_atom {
                    if !atom_prefix_only {
                        complete += 1;
                    }
                    in_atom = false;
                    atom_prefix_only = false;
                }
                in_string = true;
            }
            '(' => {
                if depth == 0 && in_atom {
                    if !atom_prefix_only {
                        complete += 1;
                    }
                    in_atom = false;
                    atom_prefix_only = false;
                }
                depth += 1;
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    complete += 1;
                }
            }
            c if c.is_whitespace() => {
                if depth == 0 && in_atom {
                    if !atom_prefix_only {
                        complete += 1;
                    }
                    in_atom = false;
                    atom_prefix_only = false;
                }
            }
            _ => {
                if depth == 0 {
                    if !in_atom {
                        in_atom = true;
                        atom_prefix_only = matches!(c, '\'' | '`' | ',' | '#');
                    } else if !matches!(c, '\'' | '`' | ',' | '#') {
                        atom_prefix_only = false;
                    }
                }
            }
        }
    }
    (complete, depth > 0 || in_atom || in_string)
}

/// Index of the form an annotation on this line belongs to, given the
/// chunk accumulated so far plus this line's code: the still-incomplete
/// form if there is one, otherwise the last complete form. This keeps
/// `(+ ; => 3\n 1 2) 9` comparing 3 with the first form's value, not
/// with the trailing form's.
fn annotation_form_index(chunk_so_far: &str) -> usize {
    let (complete, trailing) = count_forms(chunk_so_far);
    if trailing {
        complete
    } else {
        complete.saturating_sub(1)
    }
}

fn check_value(
    result: &Result<Vec<LispVal>, LispError>,
    expected: &str,
    form: &str,
    index: Option<usize>,
) -> Result<(), String> {
    let wants_error = expected.to_ascii_lowercase().starts_with("error");
    match result {
        Err(_) if wants_error => Ok(()),
        Err(e) => Err(format!("{}: signalled {e}", form.trim())),
        Ok(_) if wants_error => Err(format!("{}: expected an error", form.trim())),
        Ok(values) => {
            let value = match index {
                Some(i) => values.get(i),
                None => values.last(),
            };
            let printed = value.map(printer::print).unwrap_or_default();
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

fn run_block(block: &Block) -> Verdict {
    let mut requires = Vec::new();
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
            _ => return Verdict::Failed(format!("bad directive `{directive}`")),
        }
    }

    // A block that loops (template code such as `(while cond body)`) runs
    // out of fuel and fails instead of hanging the suite.
    lamedh::evaluator::set_kernel_fuel(Some(20_000_000));
    let env = Environment::with_core();
    for name in &requires {
        if let Err(e) = eval_all(&format!("(require '{name})"), &env) {
            return Verdict::Failed(format!("(require '{name}): {e}"));
        }
    }

    let mut chunk = String::new();
    // Annotations seen on any line of the chunk being accumulated, each
    // with the index of the form it annotates; all are compared once
    // the chunk completes.
    let mut chunk_expected: Vec<(usize, String)> = Vec::new();
    // The bool records whether an annotation already checked the form,
    // so an expected error is not failed again after the loop.
    let mut last: Option<(String, Result<Vec<LispVal>, LispError>, bool)> = None;
    for line in block.text.lines() {
        let (code, expected) = split_annotation(line);
        if code.trim().is_empty() && chunk.is_empty() {
            // A comment line. An annotation on it checks the previous form.
            if let (Some(expected), Some((form, result, checked))) = (expected, &mut last) {
                if let Err(msg) = check_value(result, expected, form, None) {
                    return Verdict::Failed(msg);
                }
                *checked = true;
            }
            continue;
        }
        if let Some(expected) = expected {
            let index = annotation_form_index(&format!("{chunk}{code}"));
            chunk_expected.push((index, expected.to_string()));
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
        let annotations = std::mem::take(&mut chunk_expected);
        // Checked for the trailing-error rule when an annotation covered
        // the last form, or covered the error that stopped the chunk
        // (every annotation passed to reach here).
        let last_index = count_forms(&form).0.saturating_sub(1);
        let checked = result.is_err() && !annotations.is_empty()
            || annotations.iter().any(|(i, _)| *i == last_index);
        for (index, expected) in &annotations {
            if let Err(msg) = check_value(&result, expected, &form, Some(*index)) {
                return Verdict::Failed(msg);
            }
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
         `; doc-test: skip` / `; doc-test: require NAME`):\n{}",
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
fn annotation_on_any_line_of_multiline_form_is_compared() {
    let block = |text: &str| Block {
        file: "test".to_string(),
        line: 1,
        text: text.to_string(),
    };
    // Annotation on the first line of a multi-line form.
    assert!(matches!(
        run_block(&block("(+ ; => 3\n 1 2)\n")),
        Verdict::Passed
    ));
    // A wrong first-line annotation fails: it is compared, not dropped.
    assert!(matches!(
        run_block(&block("(+ ; => 4\n 1 2)\n")),
        Verdict::Failed(_)
    ));
    // Annotation on a middle line, and on the completing line.
    assert!(matches!(
        run_block(&block("(+ 1 ; => 3\n 2)\n")),
        Verdict::Passed
    ));
    assert!(matches!(
        run_block(&block("(+ 1\n 2) ; => 3\n")),
        Verdict::Passed
    ));
    // Multi-form chunk: the annotation belongs to its own form, not to
    // the chunk's last value.
    assert!(matches!(
        run_block(&block("(+ ; => 3\n 1 2) 9\n")),
        Verdict::Passed
    ));
    assert!(matches!(
        run_block(&block("(+ ; => 9\n 1 2) 9\n")),
        Verdict::Failed(_)
    ));
    // An annotation after a trailing form on the same line checks that
    // trailing form.
    assert!(matches!(
        run_block(&block("(+ 1 2) 9 ; => 9\n")),
        Verdict::Passed
    ));
}
