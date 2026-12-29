//! Three stdlib defects from issue #797 (`--library all` world).
mod test_helpers;
use lamedh::eval_line;
use test_helpers::env_with_stdlib;

#[test]
fn cset_sets_the_global_not_the_lexical_binding() {
    let env = env_with_stdlib();
    eval_line("(def cset797-x 1)", &env);
    eval_line(
        "(defun cset797-f () (let ((cset797-x 2)) (cset cset797-x 5) cset797-x))",
        &env,
    );
    // Lexical binding untouched, global assigned.
    assert_eq!(eval_line("(list (cset797-f) cset797-x)", &env), "(2 5)");
    // The Lisp 1.5 quoted spelling works too.
    assert_eq!(eval_line("(cset 'cset797-x 7)", &env), "7");
    assert_eq!(eval_line("cset797-x", &env), "7");
    // csetq is the same global assignment.
    eval_line(
        "(defun cset797-g () (let ((cset797-x 3)) (csetq cset797-x 9) cset797-x))",
        &env,
    );
    assert_eq!(eval_line("(list (cset797-g) cset797-x)", &env), "(3 9)");
}

#[test]
fn alist_get_finds_a_nil_key() {
    let env = env_with_stdlib();
    assert_eq!(eval_line("(alist-get nil '((nil . 1)))", &env), "1");
    // Historical order with a NIL key keeps working.
    assert_eq!(eval_line("(alist-get '((nil . 1) (a . 2)) nil)", &env), "1");
    assert_eq!(eval_line("(alist-get '((a . 1) (b . 2)) 'b)", &env), "2");
    assert_eq!(eval_line("(alist-get 'b '((a . 1) (b . 2)))", &env), "2");
    assert_eq!(eval_line("(alist-get '((a . 1)) 'z)", &env), "()");
    // The NIL-key exception needs a proper pair list; otherwise the
    // historical alist-first order applies and the empty alist misses.
    assert_eq!(eval_line("(alist-get nil '(a . b))", &env), "()");
    assert_eq!(eval_line("(alist-get nil '(a b))", &env), "()");
}

#[test]
fn setf_gethash_is_collection_first_like_gethash() {
    let env = env_with_stdlib();
    assert_eq!(
        eval_line(
            "(let ((h (make-hash-table))) (setf (gethash h 'k) 42) (gethash h 'k))",
            &env
        ),
        "42"
    );
    // The Common Lisp order is rejected, as GETHASH rejects it (0.3
    // regularity): SETF does not write a place GETHASH cannot read.
    let out = eval_line(
        "(let ((h (make-hash-table))) (setf (gethash 'k h) 7) (gethash h 'k))",
        &env,
    );
    assert!(out.starts_with("Error"), "got: {out}");
}

#[test]
fn set_preserves_gensym_identity() {
    let env = env_with_stdlib();
    assert_eq!(
        eval_line(
            "(progn (setq cset797-gsym (gensym)) (eval (list 'progn (list 'cset cset797-gsym 5) cset797-gsym)))",
            &env
        ),
        "5"
    );
}

#[test]
fn alist_get_nil_key_long_alist() {
    // The proper-pair-list validation must stay in tail position: a
    // 10001-pair alist beginning with (nil . 1) returns 1 instead of
    // exhausting evaluation frames in the validator.
    let env = env_with_stdlib();
    assert_eq!(
        eval_line(
            "(progn (def cset797-big nil) \
               (dotimes (i 10000) (setq cset797-big (cons (cons i i) cset797-big))) \
               (alist-get nil (cons '(nil . 1) cset797-big)))",
            &env
        ),
        "1"
    );
}

#[test]
fn set_foreign_dynamic_symbol_remaps_without_dynamics() {
    // A dynamic symbol from this namespace carried into a fresh
    // environment (which has no dynamics registered) must write the
    // fresh namespace's binding -- the one reads there resolve to --
    // not the foreign cell.
    let env = env_with_stdlib();
    eval_line("(defdynamic *set797* 1)", &env);
    assert_eq!(
        eval_line(
            "(let ((e (make-environment))) \
               (eval '(def *set797* 2) e) \
               (eval '(set '*set797* 5) e) \
               (list *set797* (eval '*set797* e)))",
            &env
        ),
        "(1 5)"
    );
}
