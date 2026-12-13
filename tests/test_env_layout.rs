//! Environment layout fast paths (thread "faster data layouts and
//! environments", epic #427):
//!
//! - `Environment::resolve` reads a global's value cell directly while no
//!   frame of the world has ever bound that symbol (a monotonic per-world
//!   bitset of locally-bound ids). Every way a frame can gain a binding must
//!   set the bit, or a local binding would be skipped.
//! - Compiled `FOR` binds its variable in a one-slot frame instead of a map
//!   frame.
//! - `def` inside a slot frame (compiled LET / FOR / lambda) writes the slot,
//!   so the compiled read sees it, as the tree-walker does.
//! - `record-ref` / `record-with` find the field without copying the names.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

#[test]
fn global_read_then_def_into_a_frame_is_seen_locally() {
    let e = env();
    eval_line("(def el-g 10)", &e);
    eval_line("(defun el-read () el-g)", &e);
    assert_eq!(eval_line("(el-read)", &e), "10");
    // The first local binding of EL-G anywhere comes from a runtime DEF.
    eval_line("(defun el-shadow () (let ((q 1)) (def el-g 20) el-g))", &e);
    assert_eq!(eval_line("(el-shadow)", &e), "20");
    assert_eq!(eval_line("el-g", &e), "10");
    assert_eq!(eval_line("(el-read)", &e), "10");
}

#[test]
fn def_through_eval_in_a_captured_environment() {
    let e = env();
    eval_line("(def el-env (let ((a 1)) (the-environment)))", &e);
    eval_line("(eval '(def el-new 5) el-env)", &e);
    assert_eq!(eval_line("(eval 'el-new el-env)", &e), "5");
    eval_line("(def el-new 99)", &e);
    assert_eq!(eval_line("(eval 'el-new el-env)", &e), "5");
    assert_eq!(eval_line("el-new", &e), "99");
}

#[test]
fn a_closure_parameter_shadows_a_later_global() {
    let e = env();
    eval_line("(defun el-mk () (let ((el-w 3)) (lambda () el-w)))", &e);
    eval_line("(def el-w 42)", &e);
    assert_eq!(eval_line("(funcall (el-mk))", &e), "3");
    assert_eq!(eval_line("el-w", &e), "42");
}

#[test]
fn macro_introduced_binding_of_a_global_name() {
    let e = env();
    eval_line("(def el-m 1)", &e);
    eval_line("(defun el-use () el-m)", &e);
    assert_eq!(eval_line("(el-use)", &e), "1");
    eval_line("(defmacro el-bind () '(def el-m 2))", &e);
    eval_line("(defun el-inner () (el-bind) el-m)", &e);
    assert_eq!(eval_line("(el-inner)", &e), "2");
    assert_eq!(eval_line("(el-use)", &e), "1");
}

#[test]
fn separate_namespaces_stay_isolated() {
    let e = env();
    eval_line("(def el-ns 10)", &e);
    eval_line("(def el-fresh (make-environment))", &e);
    eval_line("(eval '(def el-ns 1000) el-fresh)", &e);
    assert_eq!(eval_line("(eval 'el-ns el-fresh)", &e), "1000");
    assert_eq!(eval_line("el-ns", &e), "10");
}

#[test]
fn compiled_for_variable_semantics() {
    let e = env();
    // Closures share the one reused slot and see its final value.
    eval_line(
        "(defun el-fc () (let ((c nil)) (for (i 1 3) (setq c (cons (lambda () i) c))) \
         (mapcar (lambda (f) (funcall f)) c)))",
        &e,
    );
    assert_eq!(eval_line("(el-fc)", &e), "(3 3 3)");
    // Assigning the variable does not change the iteration sequence.
    eval_line(
        "(defun el-fs () (let ((o nil)) (for (i 1 3) (setq i (* i 10)) (setq o (cons i o))) o))",
        &e,
    );
    assert_eq!(eval_line("(el-fs)", &e), "(30 20 10)");
    // A DEF of the variable inside the body is what the body then reads.
    eval_line(
        "(defun el-fd () (let ((o nil)) (for (i 1 3) (def i 7) (setq o (cons i o))) o))",
        &e,
    );
    assert_eq!(eval_line("(el-fd)", &e), "(7 7 7)");
    // eval in the loop's environment sees the variable.
    eval_line(
        "(defun el-fe () (let ((o nil)) (for (i 1 2) (setq o (cons (eval 'i (the-environment)) o))) o))",
        &e,
    );
    assert_eq!(eval_line("(el-fe)", &e), "(2 1)");
    // Nested loops, enclosing parameters, negative step.
    eval_line(
        "(defun el-fn (n) (let ((o 0)) (for (i 1 n) (for (j i n) (setq o (+ o (* i j))))) o))",
        &e,
    );
    assert_eq!(eval_line("(el-fn 5)", &e), "140");
    eval_line(
        "(defun el-neg () (let ((o nil)) (for (i 5 1 -2) (setq o (cons i o))) o))",
        &e,
    );
    assert_eq!(eval_line("(el-neg)", &e), "(1 3 5)");
    eval_line(
        "(defun el-none () (let ((o 0)) (for (i 3 1) (setq o 1)) o))",
        &e,
    );
    assert_eq!(eval_line("(el-none)", &e), "0");
}

#[test]
fn def_of_a_let_variable_in_a_compiled_body_matches_the_tree_walker() {
    let e = env();
    // Top level runs on the tree-walker; inside a DEFUN the LET is a
    // compiled slot frame. Both must give 8.
    assert_eq!(eval_line("(let ((y 1)) (def y 8) y)", &e), "8");
    eval_line("(defun el-h () (let ((y 1)) (def y 8) y))", &e);
    assert_eq!(eval_line("(el-h)", &e), "8");
    eval_line("(defun el-p (x) (def x 7) x)", &e);
    assert_eq!(eval_line("(el-p 1)", &e), "7");
}

#[test]
fn record_field_access_and_errors() {
    let e = env();
    eval_line("(defrecord ElPq (a integer) (b string))", &e);
    eval_line("(def el-p (make-ElPq 1 \"x\"))", &e);
    assert_eq!(eval_line("(record-ref el-p 'b)", &e), "\"x\"");
    assert_eq!(eval_line("(ElPq-a (record-with el-p 'a 9))", &e), "9");
    assert_eq!(eval_line("(ElPq-a el-p)", &e), "1");
    let missing = eval_line("(record-ref el-p 'c)", &e);
    assert!(missing.contains("has no field c"), "{missing}");
    let not_rec = eval_line("(record-ref 3 'c)", &e);
    assert!(not_rec.contains("not a record value"), "{not_rec}");
    assert_eq!(
        eval_line("(record-new 'ElPq 4 \"y\")", &e),
        "#S(ELPQ 4 \"y\")"
    );
    let arity = eval_line("(record-new 'ElPq 4)", &e);
    assert!(
        arity.contains("ELPQ has 2 field(s), got 1 value(s)"),
        "{arity}"
    );
    let unknown = eval_line("(record-new 'ElNope 4)", &e);
    assert!(unknown.contains("unknown record type ELNOPE"), "{unknown}");
}

#[test]
fn forked_worlds_keep_local_shadowing() {
    // with_stdlib() forks a per-thread prototype: the bitset must travel
    // with the copied symbol ids.
    let a = env();
    eval_line("(defun el-k (x) x)", &a);
    let b = env();
    eval_line("(def x 5)", &b);
    eval_line("(defun el-k2 (x) x)", &b);
    assert_eq!(eval_line("(el-k2 1)", &b), "1");
    assert_eq!(eval_line("x", &b), "5");
}
