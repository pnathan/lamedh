mod test_helpers;
use lamedh::eval_line;
use test_helpers::env_with_stdlib;

// SUBST tests
#[test]
fn test_subst_simple() {
    let env = env_with_stdlib();
    let output = eval_line("(subst 'x 'a '(a b c))", &env);
    assert_eq!(output, "(X B C)");
}

#[test]
fn test_subst_multiple_occurrences() {
    let env = env_with_stdlib();
    let output = eval_line("(subst 'x 'a '(a b a c a))", &env);
    assert_eq!(output, "(X B X C X)");
}

#[test]
fn test_subst_nested() {
    let env = env_with_stdlib();
    let output = eval_line("(subst 'x 'a '(a (b a) (c (a d))))", &env);
    assert_eq!(output, "(X (B X) (C (X D)))");
}

#[test]
fn test_subst_no_match() {
    let env = env_with_stdlib();
    let output = eval_line("(subst 'x 'z '(a b c))", &env);
    assert_eq!(output, "(A B C)");
}

#[test]
fn test_subst_with_numbers() {
    let env = env_with_stdlib();
    let output = eval_line("(subst 99 1 '(1 2 1 3))", &env);
    assert_eq!(output, "(99 2 99 3)");
}

#[test]
fn test_subst_entire_tree() {
    let env = env_with_stdlib();
    let output = eval_line("(subst 'new '(a b) '(a b))", &env);
    assert_eq!(output, "NEW");
}

// ASSOC tests
#[test]
fn test_assoc_found() {
    let env = env_with_stdlib();
    let output = eval_line("(assoc 'b '((a 1) (b 2) (c 3)))", &env);
    assert_eq!(output, "(B 2)");
}

#[test]
fn test_assoc_not_found() {
    let env = env_with_stdlib();
    let output = eval_line("(assoc 'd '((a 1) (b 2) (c 3)))", &env);
    assert_eq!(output, "()");
}

#[test]
fn test_assoc_first_match() {
    let env = env_with_stdlib();
    let output = eval_line("(assoc 'a '((a 1) (b 2) (a 3)))", &env);
    assert_eq!(output, "(A 1)");
}

#[test]
fn test_assoc_with_numbers() {
    let env = env_with_stdlib();
    let output = eval_line("(assoc 2 '((1 'one) (2 'two) (3 'three)))", &env);
    assert_eq!(output, "(2 (QUOTE TWO))");
}

#[test]
fn test_assoc_empty_list() {
    let env = env_with_stdlib();
    let output = eval_line("(assoc 'a '())", &env);
    assert_eq!(output, "()");
}

#[test]
fn test_assoc_complex_values() {
    let env = env_with_stdlib();
    let output = eval_line("(assoc 'x '((x (1 2 3)) (y (4 5 6))))", &env);
    assert_eq!(output, "(X (1 2 3))");
}

// MAPCAR tests
#[test]
fn test_mapcar_simple() {
    let env = env_with_stdlib();
    let output = eval_line("(mapcar (lambda (x) (* x 2)) '(1 2 3))", &env);
    assert_eq!(output, "(2 4 6)");
}

#[test]
fn test_mapcar_with_car() {
    let env = env_with_stdlib();
    let output = eval_line("(mapcar car '((a 1) (b 2) (c 3)))", &env);
    assert_eq!(output, "(A B C)");
}

#[test]
fn test_mapcar_empty_list() {
    let env = env_with_stdlib();
    let output = eval_line("(mapcar (lambda (x) x) '())", &env);
    assert_eq!(output, "()");
}

#[test]
fn test_mapcar_identity() {
    let env = env_with_stdlib();
    let output = eval_line("(mapcar (lambda (x) x) '(1 2 3))", &env);
    assert_eq!(output, "(1 2 3)");
}

#[test]
fn test_mapcar_add_one() {
    let env = env_with_stdlib();
    let output = eval_line("(mapcar (lambda (n) (+ n 1)) '(5 10 15))", &env);
    assert_eq!(output, "(6 11 16)");
}

#[test]
fn test_mapcar_with_atom_check() {
    let env = env_with_stdlib();
    let output = eval_line("(mapcar atom '(1 (2) 3 (4)))", &env);
    assert_eq!(output, "(T () T ())");
}

// MAPLIST tests
#[test]
fn test_maplist_simple() {
    let env = env_with_stdlib();
    let output = eval_line("(maplist (lambda (x) (car x)) '(1 2 3))", &env);
    assert_eq!(output, "(1 2 3)");
}

#[test]
fn test_maplist_count_elements() {
    let env = env_with_stdlib();
    let output = eval_line("(maplist length '(a b c d))", &env);
    assert_eq!(output, "(4 3 2 1)");
}

#[test]
fn test_maplist_empty() {
    let env = env_with_stdlib();
    let output = eval_line("(maplist car '())", &env);
    assert_eq!(output, "()");
}

#[test]
fn test_maplist_identity() {
    let env = env_with_stdlib();
    let output = eval_line("(maplist (lambda (x) x) '(a b))", &env);
    assert_eq!(output, "((A B) (B))");
}

// Combined tests
#[test]
fn test_mapcar_with_subst() {
    let env = env_with_stdlib();
    let output = eval_line(
        "(mapcar (lambda (lst) (subst 'x 'a lst)) '((a b) (c a) (a a)))",
        &env,
    );
    assert_eq!(output, "((X B) (C X) (X X))");
}

#[test]
fn test_assoc_with_mapcar() {
    let env = env_with_stdlib();
    eval_line("(def alist '((a 1) (b 2) (c 3)))", &env);
    let output = eval_line("(mapcar (lambda (key) (assoc key alist)) '(a c b))", &env);
    assert_eq!(output, "((A 1) (C 3) (B 2))");
}
