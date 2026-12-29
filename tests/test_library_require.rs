//! Embedded libraries load on their own (each declares what it needs), load
//! only when required, and an unbound name from an unloaded library names
//! that library in its error.

use lamedh::boot;
use lamedh::environment::Environment;

#[test]
fn every_embedded_library_requires_alone_from_the_prelude() {
    lamedh::with_large_stack(|| {
        let mut failures = Vec::new();
        for name in boot::embedded_module_names() {
            let env = Environment::with_prelude();
            if let Err(e) = lamedh::require_module(name, &env) {
                failures.push(format!("{name}: {e}"));
            } else if !lamedh::loaded_modules(&env).iter().any(|m| m == name) {
                failures.push(format!("{name}: not marked loaded"));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

#[test]
fn library_index_names_the_library_that_binds_each_name() {
    lamedh::with_large_stack(|| {
        let mut by_library: std::collections::BTreeMap<&str, Vec<&String>> = Default::default();
        for (name, library) in boot::library_index() {
            by_library.entry(library).or_default().push(name);
        }
        assert!(by_library.contains_key("MATCH") && by_library.contains_key("HASHTABLE"));
        let mut wrong = Vec::new();
        for (library, names) in by_library {
            let env = Environment::with_prelude();
            lamedh::require_module(library, &env).unwrap();
            for name in names {
                if env.get(name).is_none() {
                    wrong.push(format!("{name} (indexed under {library})"));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "index entries the library does not bind: {wrong:#?}"
        );
    });
}

#[test]
fn unbound_name_from_an_unloaded_library_names_it() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_prelude();
        let e = lamedh::eval_str("(json:parse \"1\")", &env)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("defined by library JSON, which is not loaded"),
            "{e}"
        );
        assert!(e.contains("(require 'json)"), "{e}");
        // Inside a compiled function body too.
        lamedh::eval_str("(defun uses-match (x) (lht-get x 1))", &env).unwrap();
        let e = lamedh::eval_str("(uses-match 1)", &env)
            .unwrap_err()
            .to_string();
        assert!(e.contains("defined by library HASHTABLE"), "{e}");
        // Nothing was loaded behind the program's back.
        assert!(!lamedh::loaded_modules(&env).iter().any(|m| m == "JSON"));
        // Once loaded, a name the library lacks gets the ordinary error.
        lamedh::require_module("json", &env).unwrap();
        let e = lamedh::eval_str("(json:no-such-thing 1)", &env)
            .unwrap_err()
            .to_string();
        assert!(!e.contains("not loaded"), "{e}");
        // Common Lisp guidance still wins.
        let e = lamedh::eval_str("(loop)", &env).unwrap_err().to_string();
        assert!(e.contains("Common Lisp"), "{e}");
    });
}

#[test]
fn embedder_api_mirrors_the_cli() {
    lamedh::with_large_stack(|| {
        let naked = Environment::naked();
        assert!(lamedh::eval_str("(defun f (x) x)", &naked).is_err());
        let env = Environment::with_libraries(&["json"]).unwrap();
        let v = lamedh::eval_str("(json:stringify (json:parse \"[3]\"))", &env).unwrap();
        assert_eq!(lamedh::printer::print(&v), "\"[3]\"");
        assert!(!lamedh::loaded_modules(&env).iter().any(|m| m == "HTTP"));
        assert!(Environment::with_libraries(&["no-such-lib"]).is_err());
    });
}

/// The help entries live in help-data, which requires help-system; help-system
/// loads help-data on its first lookup, so `(require 'help-system)` followed
/// by `(help 'car)` finds CAR's entry instead of "No documentation found".
#[test]
fn help_system_alone_finds_the_help_entries() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_prelude();
        lamedh::require_module("help-system", &env).unwrap();
        assert!(
            !lamedh::loaded_modules(&env)
                .iter()
                .any(|m| m == "HELP-DATA")
        );
        let v = lamedh::eval_str("(doc-get (get-doc 'car) 'type)", &env).unwrap();
        assert_eq!(lamedh::printer::print(&v), "FUNCTION");
        assert!(
            lamedh::loaded_modules(&env)
                .iter()
                .any(|m| m == "HELP-DATA")
        );
        // help-data on its own (it requires help-system) is unchanged.
        let env = Environment::with_prelude();
        lamedh::require_module("help-data", &env).unwrap();
        let v = lamedh::eval_str("(doc-get (get-doc 'mapcar) 'type)", &env).unwrap();
        assert_eq!(lamedh::printer::print(&v), "FUNCTION");
    });
}

/// One representative call per embedded library, run in a Prelude-only world
/// with only that library required: a library whose functions reach into
/// another library it never requires loads fine but fails here at run time
/// (no autoloading). `Some(expected)` pins the printed value; `None` accepts
/// any value or an error that is not a missing name (a capability error,
/// for instance, since the embedding API starts with every capability off).
const LIBRARY_PROBES: &[(&str, &str, Option<&str>)] = &[
    ("shell", "(shell:shell-exit-code '((exit-code . 0)))", None),
    ("lisp15", "(pair '(a b) '(1 2))", Some("((A . 1) (B . 2))")),
    ("testing", "(assert-true t)", None),
    ("optimizer-vau", "(opt-pure-p '(+ 1 2))", Some("T")),
    (
        "call-graph",
        "(progn (defun cg-a () (cg-b 1)) (call-graph-callees 'cg-a))",
        Some("(CG-B)"),
    ),
    (
        "condensation",
        "(progn (defrecord pt (x int64)) (pt-x (make-pt 1)))",
        Some("1"),
    ),
    // CAPABILITIES-NEEDED walks the call graph (call-graph library).
    (
        "guard",
        "(progn (defun gfn () (read-file \"x\")) (capabilities-needed 'gfn))",
        Some("(READ-FS)"),
    ),
    // Segment patterns take the dynamic matcher.
    (
        "match",
        "(match '(1 2 3) ((?x ??rest) ??rest))",
        Some("(2 3)"),
    ),
    // The starter rules need the matcher and OPT-PURE-P (optimizer-vau).
    ("rules", "(optimize-form '(car (cons 1 2)))", Some("1")),
    (
        "variants",
        "(variant-case (some 1) (some (v) v) (none () 0))",
        Some("1"),
    ),
    ("instrument", "(cdr (step-count (+ 1 2)))", Some("3")),
    // A DEFMODULE that provides a capability, without the guard library.
    (
        "modules",
        "(progn (defmodule probe-m (:export f) (:provides PROBECAP)) 'ok)",
        Some("OK"),
    ),
    (
        "types",
        "(progn (declare-type! 'probe-t '(-> int64 int64)) 'ok)",
        Some("OK"),
    ),
    (
        "protocols",
        "(progn (defprotocol mag \"m\") (definstance mag ((x float64)) float64 (* x 2.0)) (mag 1.5))",
        Some("3.0"),
    ),
    (
        "text",
        "(text:utf8->string (text:string->utf8 \"hi\"))",
        Some("\"hi\""),
    ),
    (
        "ports",
        "(ports:with-open-port (p (ports:open-output-bytes)) (ports:write-string! p \"x\"))",
        None,
    ),
    (
        "base64",
        "(text:utf8->string (base64:decode (base64:encode (text:string->utf8 \"hi\"))))",
        Some("\"hi\""),
    ),
    (
        "hex",
        "(hex:encode (text:string->utf8 \"hi\"))",
        Some("\"6869\""),
    ),
    (
        "url",
        "(url:encode-query-component \"a b\")",
        Some("\"a%20b\""),
    ),
    (
        "json",
        "(json:stringify (json:parse \"[1,2]\"))",
        Some("\"[1,2]\""),
    ),
    (
        "mime",
        "(mime:headers-get '((\"A\" . \"b\")) \"a\")",
        Some("\"b\""),
    ),
    ("net", "(net:address-p 1)", Some("()")),
    ("tcp", "(tcp:listener-p 1)", Some("()")),
    ("udp", "(udp:socket-p 1)", Some("()")),
    ("http", "(http:request \"http://127.0.0.1:1/\")", None),
    ("os", "(os:args)", None),
    ("os-linux", "(os-linux:stat \"/\")", None),
    ("tls", "(tls:available-p)", None),
    ("regex", "(regex:regex-p (regex:compile \"a+\"))", Some("T")),
    (
        "hashtable",
        "(let ((h (make-lht))) (lht-put! h 'k 2) (lht-get h 'k))",
        Some("2"),
    ),
    // The renderers load help-system, whose lookups load help-data.
    (
        "doc-renderer",
        "(progn (render-category-md 'no-such-category) (> (length (list-categories)) 10))",
        Some("T"),
    ),
    // help-system's lookups load help-data on first use.
    (
        "help-system",
        "(doc-get (get-doc 'car) 'type)",
        Some("FUNCTION"),
    ),
    (
        "help-data",
        "(doc-get (get-doc 'car) 'type)",
        Some("FUNCTION"),
    ),
    (
        "typed-island",
        "(progn (defun ti-sq (x) (* x x)) (consp (typed-island '(ti-sq))))",
        Some("T"),
    ),
    ("elaborate", "(core-term-p '(quote 1))", Some("T")),
    ("host", "(host-case (rust 1) (else 2))", Some("1")),
];

#[test]
fn every_embedded_library_runs_after_the_standard_startup() {
    lamedh::with_large_stack(|| {
        let probed: std::collections::BTreeSet<String> = LIBRARY_PROBES
            .iter()
            .map(|(l, _, _)| l.to_uppercase())
            .collect();
        let unprobed: Vec<&str> = boot::embedded_module_names()
            .into_iter()
            .filter(|n| !probed.contains(*n))
            .collect();
        assert!(unprobed.is_empty(), "libraries with no probe: {unprobed:?}");
        let mut failures = Vec::new();
        for (library, expr, expected) in LIBRARY_PROBES {
            let env = Environment::with_prelude();
            if let Err(e) = lamedh::require_module(library, &env) {
                failures.push(format!("{library}: require failed: {e}"));
                continue;
            }
            match (lamedh::eval_str(expr, &env), expected) {
                (Ok(v), Some(want)) => {
                    let got = lamedh::printer::print(&v);
                    if got != *want {
                        failures.push(format!("{library}: {expr} => {got}, want {want}"));
                    }
                }
                (Ok(_), None) => {}
                (Err(e), want) => {
                    let msg = e.to_string();
                    let missing = msg.contains("unbound variable")
                        || msg.contains("unbound variable")
                        || msg.contains("not loaded")
                        || msg.contains("Not a function");
                    if want.is_some() || missing {
                        failures.push(format!("{library}: {expr} errored: {msg}"));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// A `:when` guard runs under the matcher's sealing; it used to need the
/// guard library (inside IGNORE-ERRORS, so the rule silently never fired).
#[test]
fn rules_when_guards_fire_after_the_standard_startup() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_prelude();
        lamedh::require_module("rules", &env).unwrap();
        let v = lamedh::eval_str(
            "(progn (defrule probe-num (probe ?x) ?x :when (numberp ?x)) (list (apply-rules '(probe 3)) (apply-rules '(probe a))))",
            &env,
        )
        .unwrap();
        assert_eq!(lamedh::printer::print(&v), "(3 (PROBE A))");
        // DEFMODULE's :provides registers with the guard library loaded later.
        lamedh::eval_str("(defmodule probe-p (:provides PROBECAP2))", &env).unwrap();
        lamedh::require_module("guard", &env).unwrap();
        let v = lamedh::eval_str("(member 'PROBECAP2 $custom-capabilities)", &env).unwrap();
        assert_ne!(lamedh::printer::print(&v), "()");
    });
}
