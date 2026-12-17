//! `docs/core.md`, "Elaboration table" (#892, task C2 of #889).
//!
//! The section has two tables and a set of ```` ```elab ```` blocks. This test
//! keeps them true:
//!
//! * the tag column of the special-form table covers exactly the `SpecialForm`
//!   variants, and so exactly the tag set of `docs/core-inventory.md` (the C0
//!   set-equality test, extended to this table);
//! * every Surface/Core pair is run through `elaborate`, and the printed result
//!   must equal the documented Core term (or, for an `error:` cell, the
//!   documented start of the error message).

use std::collections::BTreeSet;
use std::fs;

use lamedh::{Shared, environment::Environment, eval_line, with_large_stack};

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("cannot read {path}: {e}"))
}

/// Variant names of `pub enum SpecialForm { ... }`.
fn enum_variants(lib_rs: &str) -> BTreeSet<String> {
    let mut in_enum = false;
    let mut out = BTreeSet::new();
    for line in lib_rs.lines() {
        let t = line.trim();
        if !in_enum {
            in_enum = t.starts_with("pub enum SpecialForm");
            continue;
        }
        if t == "}" {
            return out;
        }
        if t.starts_with("//") || t.starts_with("#[") || t.is_empty() {
            continue;
        }
        out.insert(t.trim_end_matches(',').to_string());
    }
    panic!("`pub enum SpecialForm` not terminated");
}

/// Cells of the data rows of the table whose header line starts `header`.
fn table(doc: &str, header: &str) -> Vec<Vec<String>> {
    let mut lines = doc.lines();
    assert!(
        lines.by_ref().any(|l| l.starts_with(header)),
        "no `{header}` table in docs"
    );
    let mut rows = Vec::new();
    for line in lines {
        if !line.starts_with('|') {
            if rows.is_empty() {
                continue;
            }
            break;
        }
        let cells: Vec<String> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().to_string())
            .collect();
        if cells
            .iter()
            .all(|c| c.chars().all(|ch| ch == '-' || ch == ':'))
        {
            continue;
        }
        rows.push(cells);
    }
    rows
}

/// The text of a cell that is exactly one code span, else `None`.
fn code_span(cell: &str) -> Option<&str> {
    let t = cell.trim();
    t.strip_prefix('`')?
        .strip_suffix('`')
        .filter(|s| !s.contains('`'))
}

/// Tokens of Lisp text: parentheses, strings (kept whole) and atoms. Atoms
/// are upcased, `nil` is `()`, and uninterned temporaries (`G` plus four or
/// more digits, or `g1` style in the docs) are renumbered by first occurrence.
fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut gensyms: Vec<String> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' || c == ')' {
            out.push(c.to_string());
            i += 1;
        } else if c == '"' {
            let mut s = String::from("\"");
            i += 1;
            while chars[i] != '"' {
                if chars[i] == '\\' {
                    s.push(chars[i]);
                    i += 1;
                }
                s.push(chars[i]);
                i += 1;
            }
            s.push('"');
            i += 1;
            out.push(s);
        } else {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '(' && chars[i] != ')'
            {
                i += 1;
            }
            let atom: String = chars[start..i].iter().collect::<String>().to_uppercase();
            let digits = atom.strip_prefix('G').unwrap_or("");
            let is_temp = !digits.is_empty()
                && digits.chars().all(|d| d.is_ascii_digit())
                && (digits.len() >= 4 || atom.len() < 4);
            if is_temp {
                let n = gensyms.iter().position(|g| *g == atom).unwrap_or_else(|| {
                    gensyms.push(atom.clone());
                    gensyms.len() - 1
                });
                out.push(format!("G{}", n + 1));
            } else if atom == "NIL" {
                out.push("(".into());
                out.push(")".into());
            } else {
                out.push(atom);
            }
        }
    }
    // `()` written as `nil` and as `( )` must agree
    out
}

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    eval_line("(require 'elaborate)", &env);
    let r = eval_line("(defdynamic *d* 0)", &env);
    assert_eq!(r, "*D*", "setup failed: {r}");
    env
}

/// Run `(elaborate 'surface)`; `Ok(printed term)` or `Err(message)`.
fn elaborate(env: &Shared<Environment>, surface: &str) -> Result<String, String> {
    let src = format!(
        "(handler-case (cons 'ok (prin1-to-string (elaborate (quote {surface})))) \
         (error (e) (cons 'err (error-message e))))"
    );
    let printed = eval_line(&src, env);
    // printed: (OK . "…") or (ERR . "…"); the payload is a printed string
    let (kind, rest) = if let Some(r) = printed.strip_prefix("(OK . ") {
        (true, r)
    } else if let Some(r) = printed.strip_prefix("(ERR . ") {
        (false, r)
    } else {
        panic!("unexpected result for `{surface}`: {printed}");
    };
    let body = rest.strip_suffix(')').unwrap().to_string();
    let inner = body
        .strip_prefix('"')
        .and_then(|b| b.strip_suffix('"'))
        .unwrap_or_else(|| panic!("not a string payload for `{surface}`: {printed}"));
    let mut s = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            s.push(it.next().unwrap());
        } else {
            s.push(c);
        }
    }
    if kind { Ok(s) } else { Err(s) }
}

fn check(env: &Shared<Environment>, who: &str, surface: &str, core: &str) {
    let got = elaborate(env, surface);
    if let Some(msg) = core.strip_prefix("error: ") {
        match got {
            Err(m) => assert!(
                m.starts_with(msg),
                "{who}: `{surface}` error is `{m}`, doc says it starts `{msg}`"
            ),
            Ok(t) => panic!("{who}: `{surface}` elaborated to {t}, doc says error `{msg}`"),
        }
    } else {
        match got {
            Ok(t) => assert_eq!(
                tokens(&t),
                tokens(core),
                "{who}: `{surface}` elaborated to {t}, doc says {core}"
            ),
            Err(m) => panic!("{who}: `{surface}` signalled `{m}`, doc says {core}"),
        }
    }
}

const SPECIAL_HEADER: &str = "| Tag | Surface | Core term | Notes |";
const OTHER_HEADER: &str = "| Form | Surface | Core term | Notes |";

#[test]
fn elaboration_table_tags_equal_enum_and_inventory() {
    let doc = read("docs/core.md");
    let table_tags: BTreeSet<String> = table(&doc, SPECIAL_HEADER)
        .iter()
        .map(|r| r[0].trim_matches('`').to_string())
        .collect();
    let enum_set = enum_variants(&read("src/lib.rs"));
    assert_eq!(enum_set.len(), 40, "SpecialForm should have 40 tags");
    let missing: Vec<_> = enum_set.difference(&table_tags).collect();
    let extra: Vec<_> = table_tags.difference(&enum_set).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "elaboration table and SpecialForm enum differ: missing {missing:?}, extra {extra:?}"
    );

    let inventory = read("docs/core-inventory.md");
    let inv_tags: BTreeSet<String> = table(&inventory, "| Tag |")
        .iter()
        .map(|r| r[0].trim_matches('`').to_string())
        .collect();
    assert_eq!(
        table_tags, inv_tags,
        "elaboration table and core-inventory.md tag sets differ"
    );
}

#[test]
fn elaboration_table_rows_are_complete() {
    let doc = read("docs/core.md");
    for (header, name) in [
        (SPECIAL_HEADER, "special forms"),
        (OTHER_HEADER, "other forms"),
    ] {
        for r in table(&doc, header) {
            assert_eq!(r.len(), 4, "{name}: row `{}` has {} cells", r[0], r.len());
            assert!(
                r.iter().all(|c| !c.is_empty()),
                "{name}: empty cell in `{}`",
                r[0]
            );
        }
    }
}

#[test]
fn elaboration_table_examples_match_the_elaborator() {
    with_large_stack(|| {
        let doc = read("docs/core.md");
        let env = world();
        let block_surfaces: Vec<String> = elab_blocks(&doc)
            .into_iter()
            .map(|(s, _)| tokens(&s).join(" "))
            .collect();
        let mut checked = 0;
        for (header, name) in [
            (SPECIAL_HEADER, "special forms"),
            (OTHER_HEADER, "other forms"),
        ] {
            for r in table(&doc, header) {
                let who = format!("{name}/{}", r[0]);
                let surface = code_span(&r[1]).unwrap_or_else(|| {
                    panic!("{who}: Surface cell is not one code span: {}", r[1])
                });
                // a cell that is not a code span is a pointer to an `elab` block
                if let Some(core) = code_span(&r[2]) {
                    check(&env, &who, surface, core);
                    checked += 1;
                } else {
                    assert!(
                        r[2].starts_with("see ["),
                        "{who}: Core cell is neither a code span nor a pointer: {}",
                        r[2]
                    );
                    assert!(
                        block_surfaces.contains(&tokens(surface).join(" ")),
                        "{who}: pointer row `{surface}` has no elab block with that surface"
                    );
                }
            }
        }
        assert!(checked >= 80, "only {checked} table examples were checked");
    });
}

/// (surface, core) pairs of the ```` ```elab ```` blocks.
fn elab_blocks(doc: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_block = false;
    let mut text = String::new();
    for line in doc.lines() {
        if !in_block {
            in_block = line.trim_end() == "```elab";
            text.clear();
        } else if line.trim_end() == "```" {
            in_block = false;
            let (surface, core) = text
                .split_once("\n=>\n")
                .unwrap_or_else(|| panic!("elab block without `=>` line: {text}"));
            out.push((surface.trim().to_string(), core.trim().to_string()));
        } else {
            text.push_str(line);
            text.push('\n');
        }
    }
    assert!(!in_block, "unterminated elab block");
    out
}

#[test]
fn elaboration_blocks_match_the_elaborator() {
    with_large_stack(|| {
        let doc = read("docs/core.md");
        let env = world();
        let blocks = elab_blocks(&doc);
        for (surface, core) in &blocks {
            check(&env, "elab block", surface, core);
        }
        assert!(blocks.len() >= 5, "only {} elab blocks", blocks.len());
    });
}
