//! The reader's first-byte dispatch (`parse_expr`) must read exactly what the
//! full `alt` reads: same forms, same errors. Differential over every Lisp
//! source in the repository plus edge tokens.

use lamedh::environment::Environment;
use lamedh::reader;

fn read_both(src: &str) -> (String, String) {
    let render = |fast: bool| {
        let prev = reader::set_fast_dispatch(fast);
        let env = Environment::new_with_builtins();
        let out = match reader::read_all_with_depth_limit(src, &env, 50_000) {
            Ok(forms) => forms
                .iter()
                .map(lamedh::printer::print)
                .collect::<Vec<_>>()
                .join("\n"),
            Err(e) => format!("ERR {e}"),
        };
        let flag = env.flag_set("OVERFLOW");
        reader::set_fast_dispatch(prev);
        format!("{out}\nOVERFLOW={flag}")
    };
    (render(true), render(false))
}

fn lisp_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if !p.ends_with("target") && !p.ends_with(".git") {
                lisp_files(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "lisp") {
            out.push(p);
        }
    }
}

#[test]
fn fast_dispatch_reads_every_repository_source_identically() {
    lamedh::with_large_stack(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for d in ["lib", "tests", "examples", "benchmarks", "conformance"] {
            lisp_files(&root.join(d), &mut files);
        }
        assert!(files.len() > 50, "found only {} files", files.len());
        for f in files {
            let Ok(src) = std::fs::read_to_string(&f) else {
                continue;
            };
            let src = reader::strip_shebang(&src);
            let (fast, slow) = read_both(src);
            assert_eq!(fast, slow, "reader dispatch differs on {}", f.display());
        }
    });
}

#[test]
fn fast_dispatch_matches_on_edge_tokens() {
    lamedh::with_large_stack(|| {
        let cases = [
            "a",
            "abc-def",
            "&rest",
            "&key-x",
            "$foo$bar",
            "a$b",
            "?x",
            "??xs",
            "?_",
            "nil",
            "NIL",
            "t",
            "T",
            "Nil'x",
            "foo:bar",
            "foo:",
            "a1b2",
            "a.b",
            "a'b",
            "a\"b\"",
            "x)",
            "(a . b)",
            "( . b)",
            "(a . )",
            "(a b",
            "()",
            "( )",
            "(a #+nope b)",
            "(a #-nope b)",
            "'a'",
            "'a",
            "'\\''",
            "''a",
            "'",
            "'(a b)",
            "`(a ,b ,@c)",
            ",",
            ",@",
            ",@x",
            "`",
            "\"abc",
            "\"a\\\"b\"",
            "\"\"",
            "\"x\\",
            "#'f",
            "#(1 2)",
            "#S(P 1 2)",
            "1+",
            "1-",
            "1-2",
            "-1",
            "-",
            "--x",
            "99999999999999999999",
            "(a 99999999999999999999)",
            "#+nope 99999999999999999999 x",
            "*foo*",
            "*foo",
            "+bar+",
            ":kw",
            ":&k",
            "é",
            "aé",
            "(a;c\n b)",
            "#|x|# a",
            "a#|x|#b",
            "(#\\a b)",
            "'#\\a",
            "'1",
            "'(",
            "`(",
            ",(",
            "(quote)",
            "a(b)",
            "a`b",
            "a,b",
            "(1 . 2 . 3)",
            "'.",
            "(.)",
        ];
        for c in cases {
            let (fast, slow) = read_both(c);
            assert_eq!(fast, slow, "reader dispatch differs on {c:?}");
        }
    });
}
