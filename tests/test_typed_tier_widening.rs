//! Plain `defun` code that reaches the typed tier (#427): the small numeric
//! predicates/successors lower to Core, and a discarded `if` need not join
//! its branch types. Every typed result is held to the interpreter's.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_line};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

fn ev(e: &Shared<Environment>, src: &str) -> String {
    eval_line(src, e)
}

const PREDS: &[&str] = &[
    "zerop", "plusp", "minusp", "onep", "evenp", "oddp", "1+", "add1", "1-", "sub1",
];

fn bool_str(b: bool) -> &'static str {
    if b { "T" } else { "()" }
}

fn expected(p: &str, n: i64) -> String {
    match p {
        "zerop" => bool_str(n == 0).into(),
        "plusp" => bool_str(n > 0).into(),
        "minusp" => bool_str(n < 0).into(),
        "onep" => bool_str(n == 1).into(),
        "evenp" => bool_str(n % 2 == 0).into(),
        "oddp" => bool_str(n % 2 != 0).into(),
        "1+" | "add1" => (n + 1).to_string(),
        _ => (n - 1).to_string(),
    }
}

#[test]
fn small_numeric_predicates_reach_the_typed_tier_and_agree_with_the_builtins() {
    let e = env();
    for (i, p) in PREDS.iter().enumerate() {
        ev(&e, &format!("(defun wd{i} (x) ({p} x))"));
        let ty = ev(&e, &format!("(car (see-type 'wd{i}))"));
        assert_eq!(ty, "TYPED", "{p} must compile under plain defun");
        for n in [-7, -2, -1, 0, 1, 2, 3, 1000, i64::MAX - 1, i64::MIN + 1] {
            assert_eq!(ev(&e, &format!("(wd{i} {n})")), expected(p, n), "{p} {n}");
        }
    }
}

#[test]
fn zerop_family_still_rejects_floats_like_the_interpreter() {
    let e = env();
    ev(&e, "(defun wz (x) (zerop x))");
    assert!(ev(&e, "(wz 1.5)").to_uppercase().contains("ERROR"));
    ev(&e, "(defun wf (x) (zerop (+ x 0.5)))");
    assert_ne!(ev(&e, "(car (see-type 'wf))"), "TYPED");
}

#[test]
fn ack_and_tsum_compile_without_source_edits() {
    let e = env();
    ev(
        &e,
        "(defun wack (m n) (cond ((zerop m) (+ n 1)) ((zerop n) (wack (- m 1) 1)) \
         (t (wack (- m 1) (wack m (- n 1))))))",
    );
    assert_eq!(ev(&e, "(car (see-type 'wack))"), "TYPED");
    assert_eq!(ev(&e, "(wack 2 3)"), "9");
    ev(
        &e,
        "(defun wtsum (n acc) (if (zerop n) acc (wtsum (1- n) (+ acc n))))",
    );
    assert_eq!(ev(&e, "(car (see-type 'wtsum))"), "TYPED");
    assert_eq!(ev(&e, "(wtsum 100 0)"), "5050");
}

#[test]
fn portable_gate_agrees_with_kernel_on_lowered_predicates() {
    let e = env();
    ev(&e, "(defun wg1 (x) (if (oddp x) (1+ x) (1- x)))");
    ev(&e, "(defun wg2 (x) (if (plusp x) (wg1 x) 0))");
    ev(&e, "(def isl (typed-island '(wg1 wg2)))");
    ev(&e, "(def rep (island-install! isl 'strict))");
    assert_eq!(ev(&e, "(island-agreement rep)"), "((WG1 WG2))");
}

#[test]
fn discarded_if_may_have_disagreeing_branches() {
    let e = env();
    ev(
        &e,
        "(defun wsieve (n) (let ((a (array (+ n 1))) (i 2) (c 0)) \
             (dotimes (k (+ n 1)) (store a k 0)) \
           (while (< i (+ n 1)) \
             (if (= (fetch a i) 0) \
                 (let ((j (* i i))) (setq c (+ c 1)) \
                      (while (< j (+ n 1)) (store a j 1) (setq j (+ j i)))) \
                 0) \
             (setq i (+ i 1))) c))",
    );
    assert_eq!(ev(&e, "(car (see-type 'wsieve))"), "TYPED");
    assert_eq!(ev(&e, "(wsieve 100)"), "25");
    assert_eq!(ev(&e, "(wsieve 1000)"), "168");
    // Effect-position `if` with a float arm against an int arm.
    ev(
        &e,
        "(defun wmix (n) (let ((c 0) (f 0.0) (i 0)) \
           (while (< i n) (if (= (remainder i 2) 0) (setq c (+ c 1)) (setq f (+ f 1.5))) \
                  (setq i (+ i 1))) c))",
    );
    assert_eq!(ev(&e, "(car (see-type 'wmix))"), "TYPED");
    assert_eq!(ev(&e, "(wmix 10)"), "5");
}

#[test]
fn tail_position_if_with_disagreeing_branches_is_still_rejected() {
    let e = env();
    ev(
        &e,
        "(defun wt (n) (let ((c 0)) (if (> n 1) (setq c 1) (setq c 2.5))))",
    );
    assert_ne!(ev(&e, "(car (see-type 'wt))"), "TYPED");
    ev(&e, "(defun wt2 (n) (if (> n 1) 1 2.5))");
    assert_ne!(ev(&e, "(car (see-type 'wt2))"), "TYPED");
    assert_eq!(ev(&e, "(wt2 5)"), "1");
    assert_eq!(ev(&e, "(wt2 0)"), "2.5");
}
