//! #920 (X1): the Core-subset selector and the corpus emitter.
//!
//! D5 decides membership by machine, from the elaborated term, so a change to
//! the elaborator, the corpus or the selector moves the count.  The constants
//! below record it; when they differ, read `target/core-corpus/EXCLUDED` and
//! `MANIFEST` (scripts/emit-core-corpus.sh), decide whether the move is right,
//! and update both constants in the same commit.

use lamedh::{Shared, environment::Environment, eval_line, with_large_stack};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Cases in the Core subset.
const SUBSET_COUNT: usize = 37;
/// Runnable cases (every non-`99-*` file of conformance/cases).
const TOTAL_COUNT: usize = 145;

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    env.enable_feature("READ-FS");
    env.enable_feature("CREATE-FS");
    eval_line("(require 'elaborate)", &env);
    env
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lamedh-x1-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn emit(env: &Shared<Environment>, dir: &Path) -> String {
    eval_line(
        &format!(
            "(core-corpus-emit \"conformance/cases\" \"{}\")",
            dir.display()
        ),
        env,
    )
}

fn manifest(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("MANIFEST"))
        .unwrap()
        .lines()
        .map(|l| {
            let (id, stem) = l.split_once('\t').expect("MANIFEST line is ID TAB STEM");
            (id.to_string(), stem.to_string())
        })
        .collect()
}

fn excluded(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("EXCLUDED"))
        .unwrap()
        .lines()
        .map(|l| {
            let (id, why) = l.split_once('\t').expect("EXCLUDED line is ID TAB reason");
            (id.to_string(), why.to_string())
        })
        .collect()
}

#[test]
fn subset_count_is_the_recorded_constant() {
    with_large_stack(|| {
        let env = world();
        let dir = scratch("count");
        let got = emit(&env, &dir);
        assert_eq!(
            got,
            format!("({SUBSET_COUNT} . {TOTAL_COUNT})"),
            "the Core subset moved; see the header of tests/test_core_corpus.rs"
        );
        assert_eq!(manifest(&dir).len(), SUBSET_COUNT);
        assert_eq!(excluded(&dir).len(), TOTAL_COUNT - SUBSET_COUNT);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn emitted_files_are_terms_with_their_expectations() {
    with_large_stack(|| {
        let env = world();
        let dir = scratch("files");
        emit(&env, &dir);
        let mut stems = HashSet::new();
        for (id, stem) in manifest(&dir) {
            assert!(stems.insert(stem.clone()), "duplicate stem {stem}");
            assert_eq!(stem, id.replace('/', "__"));
            let core = dir.join(format!("{stem}.core"));
            let text = std::fs::read_to_string(&core).unwrap();
            assert!(
                text.ends_with('\n') && text.matches('\n').count() == 1,
                "{id}"
            );
            // a well-formed term (the D4 syntax lamedh-core-ref reads)
            let probe = format!(
                "(core-term-p (car (read-string (read-file \"{}\"))))",
                core.display()
            );
            assert_eq!(eval_line(&probe, &env), "T", "{id}: {text}");
            // no gensym number in the text: it is the same on every run
            assert!(!text.contains("G00"), "{id}: {text}");
            let expect = std::fs::read_to_string(dir.join(format!("{stem}.expect"))).unwrap();
            assert!(expect.ends_with('\n'), "{id}");
        }
        // two worked cases, byte for byte
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        assert_eq!(read("reader__dotted-pair.core"), "(QUOTE (A . B))\n");
        assert_eq!(read("reader__dotted-pair.expect"), "(A . B)\n");
        assert_eq!(
            read("or__returns-first-truthy.core"),
            "(LET (($T1 (QUOTE ()))) (IF (LEX 0 0) (LEX 0 0) (LET (($T2 (QUOTE 0))) (IF (LEX 0 0) (LEX 0 0) (QUOTE 2)))))\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn emission_is_deterministic() {
    with_large_stack(|| {
        let env = world();
        let (a, b) = (scratch("det-a"), scratch("det-b"));
        emit(&env, &a);
        // a second world has a different gensym counter
        eval_line("(gensym)", &env);
        eval_line("(gensym)", &env);
        emit(&env, &b);
        for (_, stem) in manifest(&a) {
            for ext in ["core", "expect"] {
                let n = format!("{stem}.{ext}");
                assert_eq!(
                    std::fs::read(a.join(&n)).unwrap(),
                    std::fs::read(b.join(&n)).unwrap(),
                    "{n}"
                );
            }
        }
        assert_eq!(
            std::fs::read(a.join("MANIFEST")).unwrap(),
            std::fs::read(b.join("MANIFEST")).unwrap()
        );
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    });
}

#[test]
fn subset_membership_of_named_cases() {
    with_large_stack(|| {
        let env = world();
        let dir = scratch("named");
        emit(&env, &dir);
        let inn: HashSet<String> = manifest(&dir).into_iter().map(|(id, _)| id).collect();
        let out: std::collections::HashMap<String, String> = excluded(&dir).into_iter().collect();
        // members: D3-only programs
        for id in [
            "reader/dotted-pair",
            "num/add-overflow-wraps",
            "or/returns-first-truthy",
            "let-star/sequential-init",
            "unwind/cleanup-runs-on-throw",
        ] {
            assert!(inn.contains(id), "{id} should be in the subset");
        }
        // excluded for a global outside D3, for a source that does not elaborate,
        // and for a source the reader refuses
        let why = |id: &str| {
            out.get(id)
                .unwrap_or_else(|| panic!("{id} should be excluded"))
                .as_str()
        };
        assert_eq!(why("eq/closures-different-frames"), "(GLOBAL PUTP)");
        assert_eq!(why("catch/equal-tag-match"), "(DATUM-GLOBAL A)");
        assert_eq!(why("dynamic/binding-restored-on-throw"), "(DYN *X*)");
        assert!(why("let/empty-body-error").starts_with("(ELABORATE "));
        assert!(out.values().any(|w| w.starts_with("(READER ")));
        // members and exclusions partition the cases
        for id in &inn {
            assert!(!out.contains_key(id), "{id} is in both lists");
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
}
