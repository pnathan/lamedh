//! Modules (0.3): DEFMODULE / WITH-MODULE / IMPORT — MODULE:SYMBOL naming
//! over the flat global namespace, function-to-module association, and
//! module-provided custom capabilities in the attenuable lattice.

mod test_helpers;

use lamedh::eval_line;
use test_helpers::env_with_stdlib;

fn env() -> lamedh::Shared<lamedh::environment::Environment> {
    let e = env_with_stdlib();
    eval_line(
        "(defmodule geometry (:export area) (:provides FAST-MATH))",
        &e,
    );
    eval_line(
        "(with-module geometry
           (defun helper (x) (* x 3))
           (defun area (r) (helper (* r r))))",
        &e,
    );
    e
}

#[test]
fn definitions_are_stored_qualified_and_cross_reference() {
    let e = env();
    // area calls helper through its qualified name.
    assert_eq!(eval_line("(geometry:area 2)", &e), "12");
    assert_eq!(eval_line("(geometry:helper 5)", &e), "15");
    // The unqualified names are NOT bound by definition alone.
    let out = eval_line("(area 2)", &e);
    assert!(out.contains("unbound variable"), "got: {out}");
}

#[test]
fn import_binds_exports_only() {
    let e = env();
    eval_line("(import geometry)", &e);
    assert_eq!(eval_line("(area 3)", &e), "27");
    // helper was not exported.
    let out = eval_line("(helper 3)", &e);
    assert!(out.contains("unbound variable"), "got: {out}");
    let out = eval_line("(import nosuchmodule)", &e);
    assert!(out.contains("unknown module"), "got: {out}");
}

#[test]
fn functions_are_associated_with_their_module() {
    let e = env();
    assert_eq!(eval_line("(module-of 'geometry:area)", &e), "GEOMETRY");
    assert_eq!(
        eval_line("(module-functions 'geometry)", &e),
        "(GEOMETRY:HELPER GEOMETRY:AREA)"
    );
    assert_eq!(eval_line("(module-exports 'geometry)", &e), "(AREA)");
}

#[test]
fn later_with_module_bodies_see_earlier_locals() {
    let e = env();
    eval_line(
        "(with-module geometry (defun twice-area (r) (* 2 (area r))))",
        &e,
    );
    assert_eq!(eval_line("(geometry:twice-area 2)", &e), "24");
}

#[test]
fn provided_capabilities_join_the_attenuable_lattice() {
    let e = env();
    // Held by registration at the outermost level...
    assert_eq!(
        eval_line("(member 'FAST-MATH (capabilities-effective))", &e),
        "(FAST-MATH)"
    );
    // ...gates via require-capability inside fences...
    assert_eq!(
        eval_line(
            "(with-capabilities '(FAST-MATH) (require-capability 'FAST-MATH))",
            &e
        ),
        "T"
    );
    // ...and attenuates away like any built-in capability.
    let out = eval_line(
        "(handler-case (with-capabilities '() (require-capability 'FAST-MATH))
           (error (er) (error-message er)))",
        &e,
    );
    assert!(out.contains("capability denied: FAST-MATH"), "got: {out}");
    // Custom capabilities never grant kernel abilities: READ-FS still denied.
    let out = eval_line(
        "(handler-case (read-file \"/etc/hostname\") (error (er) 'denied))",
        &e,
    );
    assert_eq!(out, "DENIED");
}

#[test]
fn quoted_data_is_not_rewritten() {
    let e = env();
    eval_line("(with-module geometry (defun tags () '(area helper)))", &e);
    // The quoted list keeps unqualified symbols.
    assert_eq!(eval_line("(geometry:tags)", &e), "(AREA HELPER)");
}

#[test]
fn records_and_variants_define_inside_modules() {
    let e = env();
    eval_line(
        "(with-module geometry
           (defvariant shape (circle (r int64)) (rect (w int64) (h int64)))
           (defrecord scene (items (list shape)))
           (defun scene-area (sc)
             (reduce #'+
               (mapcar (lambda (s) (variant-case s (circle (r) (* 3 (* r r)))
                                                   (rect (w h) (* w h))))
                       (scene-items sc))
               0)))",
        &e,
    );
    // Constructors, predicates, accessors all qualify; the uniform
    // MODULE:LOCAL spelling works even for prefix-generated names.
    assert_eq!(
        eval_line("(geometry:circle-r (geometry:circle 3))", &e),
        "3"
    );
    assert_eq!(eval_line("(geometry:shape-p (geometry:rect 1 2))", &e), "T");
    assert_eq!(
        eval_line(
            "(geometry:scene-area (geometry:make-scene (list (geometry:circle 2) (geometry:rect 3 4))))",
            &e
        ),
        "24"
    );
}

/// #795: what is unquoted in a quasiquote is code; a macro's template
/// becomes code, so both reach the module's own functions.
#[test]
fn quasiquote_reaches_module_functions() {
    let e = env();
    eval_line(
        "(with-module geometry
           (defun unquoted (r) `(a ,(helper r)))
           (defun spliced () `(b ,@(list (helper 1)) helper ',(helper 2) 'helper))
           (defmacro tripled (y) `(helper ,y))
           (defvau tripled-v (x env) (eval `(helper ,(car x)) env))
           (defmacro quoting () `(list 'helper ',(helper 3))))",
        &e,
    );
    assert_eq!(eval_line("(geometry:unquoted 1)", &e), "(A 3)");
    assert_eq!(
        eval_line("(geometry:spliced)", &e),
        "(B 3 HELPER (QUOTE 6) (QUOTE HELPER))"
    );
    assert_eq!(eval_line("(geometry:tripled 4)", &e), "12");
    assert_eq!(eval_line("(geometry:tripled-v 5)", &e), "15");
    assert_eq!(eval_line("(geometry:quoting)", &e), "(HELPER 9)");
}

/// An unquoted call takes the module's function, not a global of that name.
#[test]
fn unquoted_call_prefers_the_module_function() {
    let e = env();
    eval_line("(defun helper (x) 'global)", &e);
    eval_line("(with-module geometry (defun which () `(,(helper 1))))", &e);
    assert_eq!(eval_line("(geometry:which)", &e), "(3)");
}

/// #795: the walk does not recurse along a list, and only a form's head
/// makes a template.
#[test]
fn long_forms_and_stray_head_names() {
    let e = env();
    let numbers = vec!["1"; 20000].join(" ");
    eval_line(
        &format!("(with-module m (def big (length (list {numbers}))) (def q `({numbers})))"),
        &e,
    );
    assert_eq!(eval_line("m:big", &e), "20000");
    assert_eq!(eval_line("(length m:q)", &e), "20000");
    eval_line(
        "(with-module n (def area 1) (defun k (macro) (list 'macro macro `(area))))",
        &e,
    );
    assert_eq!(eval_line("(n:k 2)", &e), "(MACRO 2 (AREA))");
}

/// An empty list of template heads is the two-argument form, as on the
/// other hosts.
#[test]
fn sexpr_rename_without_heads_leaves_quasiquote() {
    let e = env();
    eval_line("(def tb (make-hash-table))", &e);
    eval_line("(sethash tb 'x 'm:x)", &e);
    assert_eq!(
        eval_line("(sexpr-rename '`(,x) tb ())", &e),
        eval_line("(sexpr-rename '`(,x) tb)", &e)
    );
}
