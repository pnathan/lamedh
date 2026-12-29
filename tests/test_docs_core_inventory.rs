//! `docs/core-inventory.md` covers every `SpecialForm` tag (#890, task C0 of #889).
//!
//! The inventory has one table row per tag. This test parses the
//! `SpecialForm` enum in `src/lib.rs` and the table's first column and
//! asserts the two name sets are equal. It also checks that every row is
//! complete and that its `Surface` column names exactly the symbols that
//! `src/environment.rs` maps to that tag.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

const HEADER_COLUMNS: usize = 7;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("cannot read {path}: {e}"))
}

/// Variant names of `pub enum SpecialForm { ... }`, in declaration order.
fn enum_variants(lib_rs: &str) -> Vec<String> {
    let mut in_enum = false;
    let mut out = Vec::new();
    for line in lib_rs.lines() {
        let t = line.trim();
        if !in_enum {
            if t.starts_with("pub enum SpecialForm") {
                in_enum = true;
            }
            continue;
        }
        if t == "}" {
            return out;
        }
        if t.starts_with("//") || t.starts_with("#[") || t.is_empty() {
            continue;
        }
        let name = t.trim_end_matches(',');
        assert!(
            name.chars().all(|c| c.is_ascii_alphanumeric()),
            "unexpected enum line: {line:?}"
        );
        out.push(name.to_string());
    }
    panic!("`pub enum SpecialForm` not terminated");
}

/// `"NAME" => Some(SpecialForm::Variant)` arms (and `"A" | "B" => ...`)
/// from the intern-time tag table in `src/environment.rs`.
fn intern_table(env_rs: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in env_rs.lines() {
        let t = line.trim();
        let Some((lhs, rhs)) = t.split_once("=> Some(SpecialForm::") else {
            continue;
        };
        let Some(variant) = rhs.strip_suffix("),") else {
            continue;
        };
        for name in lhs.split('|') {
            let name = name.trim();
            if let Some(n) = name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) {
                map.entry(variant.to_string())
                    .or_default()
                    .insert(n.to_string());
            }
        }
    }
    map
}

struct Row {
    tag: String,
    surface: BTreeSet<String>,
    cells: Vec<String>,
}

/// Data rows of the table whose header starts `| Tag |`.
fn table_rows(doc: &str) -> Vec<Row> {
    let mut lines = doc.lines();
    let header_found = lines.by_ref().any(|l| l.starts_with("| Tag |"));
    assert!(header_found, "no `| Tag |` table header in the inventory");
    let mut rows = Vec::new();
    for line in lines {
        if !line.starts_with('|') {
            if rows.is_empty() {
                continue; // separator not yet consumed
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
            continue; // `|---|---|` separator
        }
        let strip = |c: &str| c.trim_matches('`').to_string();
        let tag = strip(&cells[0]);
        let surface = cells
            .get(1)
            .map(|c| c.split(',').map(|n| strip(n.trim())).collect())
            .unwrap_or_default();
        rows.push(Row {
            tag,
            surface,
            cells,
        });
    }
    rows
}

#[test]
fn inventory_tags_equal_special_form_enum() {
    let variants = enum_variants(&read("src/lib.rs"));
    let doc = read("docs/core-inventory.md");
    let rows = table_rows(&doc);

    assert_eq!(variants.len(), 40, "SpecialForm should have 40 tags");

    let enum_set: BTreeSet<&str> = variants.iter().map(String::as_str).collect();
    let table_list: Vec<&str> = rows.iter().map(|r| r.tag.as_str()).collect();
    let table_set: BTreeSet<&str> = table_list.iter().copied().collect();

    assert_eq!(
        table_list.len(),
        table_set.len(),
        "duplicate tag rows in docs/core-inventory.md"
    );
    let missing: Vec<_> = enum_set.difference(&table_set).collect();
    let extra: Vec<_> = table_set.difference(&enum_set).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "inventory table and SpecialForm enum differ: missing from table {missing:?}, \
         not in enum {extra:?}"
    );
}

#[test]
fn inventory_rows_are_complete() {
    let doc = read("docs/core-inventory.md");
    for row in table_rows(&doc) {
        assert_eq!(
            row.cells.len(),
            HEADER_COLUMNS,
            "row `{}` has {} cells, expected {HEADER_COLUMNS}",
            row.tag,
            row.cells.len()
        );
        for (i, cell) in row.cells.iter().enumerate() {
            assert!(!cell.is_empty(), "row `{}`: empty cell {}", row.tag, i + 1);
        }
    }
}

#[test]
fn inventory_surface_names_match_intern_table() {
    let intern = intern_table(&read("src/environment.rs"));
    let doc = read("docs/core-inventory.md");
    for row in table_rows(&doc) {
        let expected = intern
            .get(&row.tag)
            .unwrap_or_else(|| panic!("no intern entry for tag `{}`", row.tag));
        assert_eq!(
            &row.surface, expected,
            "row `{}`: Surface column differs from src/environment.rs",
            row.tag
        );
    }
}
