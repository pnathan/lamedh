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
        let env = Environment::with_core();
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
        let env = Environment::with_core();
        lamedh::require_module("help-data", &env).unwrap();
        let v = lamedh::eval_str("(doc-get (get-doc 'mapcar) 'type)", &env).unwrap();
        assert_eq!(lamedh::printer::print(&v), "FUNCTION");
    });
}
