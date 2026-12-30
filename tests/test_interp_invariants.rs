//! Interpreter invariants (epic #427): the observable behaviour that every
//! interpreter speed change must preserve, checked before and after each one.
//!
//! Three kinds of check:
//!
//! 1. **Differential.** Each expression runs three ways in fresh worlds: at
//!    toplevel (the tree-walker, `eval_step`), inside a lambda body (the
//!    closure IR, `exec_step`), and inside a five-parameter lambda whose
//!    arguments are spilled through a slot frame. Value or error message,
//!    plus a side-effect log, must agree exactly.
//! 2. **Pinned counts.** Kernel step counts (one fuel step per trampoline
//!    iteration and per leaf read), the exact fuel budget at which a
//!    computation first completes, recursion-limit depth and backtrace
//!    frames, taken from 0.5.0 at b7c5294. A speed change that alters one
//!    of these changes observable behaviour and needs an explicit decision.
//! 3. **Value layout.** Every scalar variant whose payload is narrower than
//!    a word (`Char`, `Float32`, `Builtin`), plus `-0.0` and NaN, survives
//!    every container and binding path unchanged (#739 moved where those
//!    payloads live).

use lamedh::environment::Environment;
use lamedh::{Shared, eval_all, eval_str, printer, with_large_stack};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

const SETUP: &str = r#"
(setq lg nil)
(defun note (x) (setq lg (cons x lg)) x)
(defun tc (n acc) (if (= n 0) acc (tc (- n 1) (+ acc 1))))
(defun ev? (n) (if (= n 0) t (od? (- n 1))))
(defun od? (n) (if (= n 0) nil (ev? (- n 1))))
(defun sumsq (n) (let ((s 0) (i 0)) (while (< i n) (setq s (+ s (* i i))) (setq i (+ i 1))) s))
(defun sd (x y z) (- (sqrt (+ (* x x) (* y y) (* z z))) 1.0))
(defun kern (n) (let ((acc 0.0) (i 0)) (while (< i n) (setq acc (+ acc (sd (* 0.001 i) 0.5 0.25))) (setq i (+ i 1))) acc))
(defun fact (n) (if (< n 2) 1 (* n (fact (- n 1)))))
(defun rev5 (a b c d e) (list e d c b a))
(defun mk-counter () (let ((n 0)) (lambda () (setq n (+ n 1)))))
(defvar *dyn* 'top)
(defun see-dyn () *dyn*)
"#;

/// Run `expr` in a fresh world after SETUP; the printed value or error,
/// then the printed side-effect log.
fn run(expr: &str) -> String {
    let e = env();
    eval_all(SETUP, &e).unwrap_or_else(|err| panic!("setup failed: {err}"));
    let r = match eval_str(expr, &e) {
        Ok(v) => printer::print(&v),
        Err(err) => format!("ERROR: {err}"),
    };
    let log = printer::print(&eval_str("lg", &e).unwrap());
    format!("{r} / log {log}")
}

/// The tree-walked, compiled, and compiled-with-spilled-frame evaluations
/// of `expr` agree; returns the common result.
fn same(expr: &str) -> String {
    let walked = run(expr);
    let compiled = run(&format!("(funcall (lambda () {expr}))"));
    let spilled = run(&format!(
        "(funcall (lambda (p1 p2 p3 p4 p5) {expr}) 1 'a' 1.5f0 car -0.0)"
    ));
    assert_eq!(
        walked, compiled,
        "tree-walker vs compiled differ for {expr}"
    );
    assert_eq!(
        walked, spilled,
        "tree-walker vs spilled frame differ for {expr}"
    );
    walked
}

#[test]
fn arithmetic_edges_agree_across_paths() {
    with_large_stack(|| {
        let cases: &[(&str, &str)] = &[
            ("(+ 1 2)", "3"),
            ("(+)", "0"),
            ("(*)", "1"),
            ("(- 5)", "-5"),
            ("(- 1 2 3)", "-4"),
            ("(* 2 3 4)", "24"),
            ("(+ 1.5 2)", "3.5"),
            ("(+ 2 1.5)", "3.5"),
            ("(+ 1.0f0 2)", "3.0f0"),
            ("(+ 1.0f0 2.0)", "3.0"),
            ("(* 1.5f0 1.5f0)", "2.25f0"),
            ("(- 0.0)", "-0.0"),
            ("(+ -0.0 0.0)", "0.0"),
            ("(+ -0.0 -0.0)", "-0.0"),
            ("(- -0.0 0.0)", "-0.0"),
            ("(* -1 0.0)", "-0.0"),
            ("(* 0.1 3)", "0.30000000000000004"),
            ("(+ 0.1 0.2)", "0.30000000000000004"),
            ("(/ 1.0 0.0)", "inf"),
            ("(/ -1.0 0.0)", "-inf"),
            ("(/ 0.0 0.0)", "NaN"),
            ("(/ 7 2)", "3"),
            ("(/ -7 2)", "-3"),
            ("(< 1 2)", "T"),
            ("(< 2 1)", "()"),
            ("(< 1 2 3)", "T"),
            ("(< 1 3 2)", "()"),
            ("(> 3 2 1)", "T"),
            ("(< 1.0 2)", "T"),
            ("(< 1 1.5)", "T"),
            ("(< 2.0 2)", "()"),
            ("(< (/ 0.0 0.0) 1.0)", "()"),
            ("(> (/ 0.0 0.0) 1.0)", "()"),
            ("(< 9007199254740992 9007199254740993.0)", "()"),
            ("(< 9007199254740993 9007199254740992.0)", "()"),
            ("(> 9007199254740993 9007199254740992.0)", "T"),
            ("(= 1 1.0)", "T"),
            ("(+ 'a' 1)", "98"),
            ("(< 'a' 'b')", "T"),
            ("(sqrt 2)", "1.4142135623730951"),
            ("(remainder -7 2)", "-1"),
            ("(float 3)", "3.0"),
            ("(* 4611686018427387903 2)", "9223372036854775806"),
            ("(- 9223372036854775807 -0)", "9223372036854775807"),
        ];
        for (expr, want) in cases {
            assert_eq!(same(expr), format!("{want} / log ()"), "{expr}");
        }
    });
}

#[test]
fn fixnum_overflow_wraps_and_sets_the_flag_on_every_path() {
    with_large_stack(|| {
        for op in [
            "(+ 9223372036854775807 1)",
            "(- -9223372036854775808 1)",
            "(* 4611686018427387904 2)",
            "(- -9223372036854775808)",
            "(+ 1 9223372036854775807)",
            "(- 0 -9223372036854775808)",
            "(add1 9223372036854775807)",
            "(1+ 9223372036854775807)",
            "(sub1 -9223372036854775808)",
            "(1- -9223372036854775808)",
            "(leftshift 3 63)",
        ] {
            let got = same(&format!(
                "(progn (clear-flag 'overflow) (list {op} (flag-set-p 'overflow)))"
            ));
            assert!(got.ends_with(" T) / log ()"), "{op} -> {got}");
        }
        assert_eq!(
            same(
                "(progn (clear-flag 'overflow) (list (+ 9223372036854775807 1) (flag-set-p 'overflow)))"
            ),
            "(-9223372036854775808 T) / log ()"
        );
        assert_eq!(
            same(
                "(progn (clear-flag 'overflow) (list (+ 9223372036854775806 1) (flag-set-p 'overflow)))"
            ),
            "(9223372036854775807 ()) / log ()"
        );
        assert_eq!(
            same(
                "(progn (clear-flag 'overflow) (list (sub1 -9223372036854775808) (flag-set-p 'overflow)))"
            ),
            "(9223372036854775807 T) / log ()"
        );
        assert_eq!(
            same("(progn (clear-flag 'overflow) (list (leftshift 3 63) (flag-set-p 'overflow)))"),
            "(-9223372036854775808 T) / log ()"
        );
        for op in [
            "(add1 9223372036854775806)",
            "(sub1 -9223372036854775807)",
            "(leftshift 1 62)",
        ] {
            let got = same(&format!(
                "(progn (clear-flag 'overflow) (list {op} (flag-set-p 'overflow)))"
            ));
            assert!(got.ends_with(" ()) / log ()"), "{op} -> {got}");
        }
    });
}

#[test]
fn error_messages_agree_across_paths() {
    with_large_stack(|| {
        for expr in [
            "(+ 1 \"x\")",
            "(+ 1.0 \"x\")",
            "(< 1 'a)",
            "(< 1.0 'a)",
            "(* nil 2)",
            "(/ 7 0)",
            "(car 5)",
            "((lambda (a) a))",
            "((lambda (a) a) 1 2)",
            "(rev5 1 2 3 4)",
            "(funcall 5 1)",
            "(progn (note 1) (car 5) (note 2))",
            "(+ (note 1) (car 5) (note 2))",
        ] {
            let got = same(expr);
            assert!(got.starts_with("ERROR: "), "{expr} should fail: {got}");
        }
    });
}

/// Known pre-existing difference, pinned so it cannot drift further: an
/// Pre-existing difference, now fixed: the tree-walker said "Unbound
/// variable" and compiled code "unbound variable". Both say the same text.
#[test]
fn unbound_name_errors_match_exactly() {
    with_large_stack(|| {
        for expr in ["(undefined-fn-xyz 1)", "unbound-var-xyz"] {
            let walked = run(expr);
            let compiled = run(&format!("(funcall (lambda () {expr}))"));
            assert!(walked.starts_with("ERROR: "), "{walked}");
            assert_eq!(walked, compiled);
        }
    });
}

#[test]
fn evaluation_order_and_side_effects_agree() {
    with_large_stack(|| {
        assert_eq!(same("(+ (note 1) (note 2) (note 3))"), "6 / log (3 2 1)");
        assert_eq!(same("(list (note 'a) (note 'b))"), "(A B) / log (B A)");
        assert_eq!(same("(< (note 1) (note 0) (note 5))"), "() / log (5 0 1)");
        assert_eq!(same("(if (note nil) (note 1) (note 2))"), "2 / log (2 ())");
    });
}

#[test]
fn shadowing_builtins_and_globals_agree() {
    with_large_stack(|| {
        assert_eq!(same("(let ((car cdr)) (car '(1 2 3)))"), "(2 3) / log ()");
        assert_eq!(same("((lambda (+) (+ 2 3)) *)"), "6 / log ()");
        assert_eq!(
            same("(let ((lt <)) (list (lt 1 2) (lt 2 1)))"),
            "(T ()) / log ()"
        );
        assert_eq!(same("(let ((x 1)) (let ((x 2)) x))"), "2 / log ()");
        assert_eq!(
            same("(let ((x 1)) (let ((y x) (x 3)) (list x y)))"),
            "(3 1) / log ()"
        );
        assert_eq!(same("(let ((*dyn* 'inner)) (see-dyn))"), "INNER / log ()");
        assert_eq!(
            same("(progn (let ((*dyn* 'inner)) nil) (see-dyn))"),
            "TOP / log ()"
        );
        // A global function redefined at runtime is seen by an already
        // compiled call site.
        assert_eq!(
            same(
                "(progn (defun g1 (x) (+ x 1)) (defun call-g1 () (g1 1)) (call-g1) (defun g1 (x) (* x 10)) (call-g1))"
            ),
            "10 / log ()"
        );
        // A global value rebound to a builtin and back.
        assert_eq!(
            same(
                "(progn (setq myop +) (defun use-op () (myop 2 3)) (list (use-op) (progn (setq myop *) (use-op))))"
            ),
            "(5 6) / log ()"
        );
    });
}

#[test]
fn late_defdynamic_agrees_across_paths() {
    // #800/#819: specialness is consulted when a form is elaborated. A
    // function defined before a proclamation keeps its lexical binding AND
    // its lexical references, so a late defdynamic/defvar changes nothing
    // already elaborated — identically at toplevel, in a compiled lambda
    // body, and in a spilled slot frame.
    with_large_stack(|| {
        // The #800 reproduction: the compiled LET keeps its lexical binding
        // and reads it back lexically.
        assert_eq!(
            same("(progn (defun ld-f () (let ((ld-x 5)) ld-x)) (defdynamic ld-x 1) (ld-f))"),
            "5 / log ()"
        );
        // A setq inside the early-defined function writes the lexical
        // binding, not the global dynamic cell.
        assert_eq!(
            same(
                "(progn (defun ld-g () (let ((ld-y 5)) (setq ld-y 6) ld-y)) (defdynamic ld-y 1) (list (ld-g) ld-y))"
            ),
            "(6 1) / log ()"
        );
        // LET* and FOR binders behave the same.
        assert_eq!(
            same(
                "(progn (defun ld-h () (let* ((ld-z 5) (ld-w (+ ld-z 1))) ld-w)) (defdynamic ld-z 1) (ld-h))"
            ),
            "6 / log ()"
        );
        assert_eq!(
            same(
                "(progn (defun ld-k () (let ((acc 0)) (for (i 0 3) (setq acc (+ acc i))) acc)) (defdynamic i 100) (ld-k))"
            ),
            "6 / log ()"
        );
        // The stdlib scenario: a user defvar must not break a library
        // function compiled before it.
        assert_eq!(
            same("(progn (defvar n 0) (char-at \"hello\" 2))"),
            "\"l\" / log ()"
        );
        // A closure whose reference was elaborated before the proclamation
        // keeps its captured lexical binding on every path — the behaviour
        // the asm port already documents in
        // conformance/ports/asm-known-divergences.txt.
        assert_eq!(
            same(
                "(progn (defun ld-m (ld-v) (lambda () ld-v)) (setq ld-g2 (ld-m 10)) (defdynamic ld-v 99) (funcall ld-g2))"
            ),
            "10 / log ()"
        );
    });
}

#[test]
fn closures_tail_calls_and_recursion_agree() {
    with_large_stack(|| {
        assert_eq!(
            same("(let ((c (mk-counter))) (funcall c) (funcall c) (funcall c))"),
            "3 / log ()"
        );
        assert_eq!(same("(tc 100000 0)"), "100000 / log ()");
        assert_eq!(same("(list (ev? 10001) (od? 10001))"), "(() T) / log ()");
        assert_eq!(same("(fact 20)"), "2432902008176640000 / log ()");
        assert_eq!(same("(sumsq 100)"), "328350 / log ()");
        assert_eq!(same("(kern 100)"), same("(kern 100)"));
        assert_eq!(
            same("(rev5 1 'a' 1.5f0 car -0.0)"),
            "(-0.0 <builtin> 1.5f0 'a' 1) / log ()"
        );
        assert_eq!(same("(apply + '(1 2 3))"), "6 / log ()");
        assert_eq!(
            same("(mapcar (lambda (f) (funcall f 6 3)) (list + - * < /))"),
            "(9 3 18 () 2) / log ()"
        );
        assert_eq!(same("(catch 'k (+ 1 (throw 'k 1.5f0)))"), "1.5f0 / log ()");
    });
}

#[test]
fn cons_sharing_and_identity_agree() {
    with_large_stack(|| {
        assert_eq!(
            same(
                "(let* ((a (list 1 2)) (b (cons 0 a))) (list (eq (cdr b) a) (cons 9 (cdr a)) a b))"
            ),
            "(T (9 2) (1 2) (0 1 2)) / log ()"
        );
        assert_eq!(
            same("(let ((x (list 1 2))) (eq x (car (list x))))"),
            "T / log ()"
        );
        assert_eq!(
            same("(let ((x (list 1.5f0 'a'))) (equal x (list 1.5f0 'a')))"),
            "T / log ()"
        );
    });
}

/// Narrow-payload scalars survive every container and binding path.
#[test]
fn narrow_payload_values_round_trip_everywhere() {
    with_large_stack(|| {
        for v in [
            "'a'",
            "1.5f0",
            "-2.25f0",
            "car",
            "-0.0",
            "(/ 0.0 0.0)",
            "nil",
            "t",
            "0",
            "-1",
        ] {
            let direct = same(v);
            let paths = [
                format!("(car (list {v}))"),
                format!("(cdr (cons 1 {v}))"),
                format!("(let ((x {v})) x)"),
                format!("(let* ((x {v}) (y x)) y)"),
                format!("(funcall (lambda (x) x) {v})"),
                format!("(nth 4 (rev5 {v} 2 3 4 5))"),
                format!("(car (rev5 1 2 3 4 {v}))"),
                format!("(let ((h (make-hash-table))) (sethash h 'k {v}) (gethash h 'k))"),
                format!("(let ((a (make-array 3))) (aset a 1 {v}) (aref a 1))"),
                format!("(progn (setq gv {v}) gv)"),
                format!("(let ((*dyn* {v})) (see-dyn))"),
                format!("(catch 'k (throw 'k {v}))"),
                format!("(funcall (let ((x {v})) (lambda () x)))"),
                format!("(apply (lambda (x) x) (list {v}))"),
            ];
            for p in &paths {
                assert_eq!(same(p), direct, "{p}");
            }
        }
    });
}

fn pin(expr: &str) -> String {
    let e = env();
    eval_all(SETUP, &e).unwrap();
    printer::print(&eval_str(expr, &e).unwrap())
}

/// The smallest fuel budget under which `call` completes.
fn min_fuel(call: &str) -> u64 {
    let e = env();
    eval_all(SETUP, &e).unwrap();
    let ok = |k: u64| eval_str(&format!("(with-fuel {k} {call})"), &e).is_ok();
    let (mut lo, mut hi) = (0u64, 1u64);
    while !ok(hi) {
        lo = hi;
        hi *= 2;
    }
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if ok(mid) { hi = mid } else { lo = mid }
    }
    hi
}

#[test]
fn kernel_step_counts_are_pinned() {
    with_large_stack(|| {
        assert_eq!(pin("(step-count (sumsq 10))"), "(192 . 285)");
        assert_eq!(pin("(step-count (kern 3))"), "(142 . -1.3229445447513668)");
        assert_eq!(pin("(step-count (tc 20 0))"), "(320 . 20)");
        assert_eq!(pin("(step-count (fact 10))"), "(144 . 3628800)");
        assert_eq!(
            pin("(step-count (rev5 1 'a' 1.5f0 car -0.0))"),
            "(27 -0.0 <builtin> 1.5f0 'a' 1)"
        );
        assert_eq!(
            pin("(step-count (let ((c (mk-counter))) (funcall c) (funcall c)))"),
            "(42 . 2)"
        );
        assert_eq!(pin("(step-count (+ 1 (* 2 3) (- 4 5)))"), "(28 . 6)");
    });
}

#[test]
fn fuel_budgets_are_pinned() {
    with_large_stack(|| {
        assert_eq!(min_fuel("(sumsq 10)"), 183);
        assert_eq!(min_fuel("(kern 3)"), 133);
        assert_eq!(min_fuel("(fact 10)"), 135);
    });
}

#[test]
fn depth_limit_and_backtrace_through_builtins_are_pinned() {
    with_large_stack(|| {
        let e = env();
        eval_all(SETUP, &e).unwrap();
        eval_all(
            "(defun dn (n) (+ 1 (dn (+ n 1)))) (defun f4 (n) (if (= n 0) 'z (list (+ 0 1) (f4 (- n 1))))) (defun probe (n) (if (errorset (list 'f4 n)) (probe (+ n 1)) n))",
            &e,
        )
        .unwrap();
        let p = |s: &str| printer::print(&eval_str(s, &e).unwrap());
        // (probe n) is one pending call and (f4 n) is n + 1 (#820): the first
        // n that needs more than 300 is 299.
        assert_eq!(p("(progn (set-eval-depth-limit! 300) (probe 1))"), "299");
        assert_eq!(p("(errorset '(dn 0))"), "()");
        assert_eq!(p("(errorset '(+ 1 (sd 1.0 2.0 'x)))"), "()");
        assert_eq!(p("(last-backtrace)"), "(SD)");
        assert_eq!(p("(errorset '(f4 400000))"), "()");
        assert_eq!(p("(length (last-backtrace))"), "64");
    });
}

/// Paul (2026-12-11): compiled and interpreted code must reckon fuel the
/// same way. The same form, run at toplevel (tree-walker) and as a lambda
/// body (closure IR), costs the same kernel steps, apart from the fixed
/// cost of the `funcall`/`lambda` wrapper (measured on `nil`).
fn steps(e: &Shared<Environment>, expr: &str) -> String {
    match eval_str(&format!("(car (step-count {expr}))"), e) {
        Ok(v) => printer::print(&v),
        Err(err) => format!("ERROR: {err}"),
    }
}

#[test]
fn fuel_parity_between_tree_walker_and_compiled_code() {
    with_large_stack(|| {
        let e = env();
        eval_all(SETUP, &e).unwrap();
        eval_all("(defun sq (x) (* x x)) (defvar *pd* 1) (defun use-case (n) (case n (1 'a) (2 'b) (t 'c)))", &e).unwrap();
        let delta = |expr: &str| -> i64 {
            let w = steps(&e, expr);
            let c = steps(&e, &format!("(funcall (lambda () {expr}))"));
            match (w.parse::<i64>(), c.parse::<i64>()) {
                (Ok(w), Ok(c)) => c - w,
                _ => panic!("{expr}: walker {w}, compiled {c}"),
            }
        };
        let base = delta("nil");
        let mut bad = Vec::new();
        for expr in [
            "1",
            "'(a b)",
            "(sq 3)",
            "(+ 1 (sq 2) 3)",
            "(if (< 1 2) 'a 'b)",
            "(if nil 1 2)",
            "(progn 1 2 3)",
            "(progn)",
            "(and 1 (sq 2) nil)",
            "(and)",
            "(or nil (sq 2))",
            "(or)",
            "(let ((x 1)) (+ x 2))",
            "(let ((x 1) (y 2)) (sq x) (sq y))",
            "(let* ((a 1) (b (+ a 1))) (list a b))",
            "(cond ((< 2 1) 1) (t (sq 4)))",
            "(cond (t 2))",
            "(cond (nil 1) (nil 2))",
            "(cond (nil 1) (nil 2) (t 3))",
            "(cond ((sq 2)))",
            "(cond (nil 1) ((sq 2)))",
            "(cond (nil 1) (t (sq 1) (sq 2)))",
            "(cond)",
            "(catch 'k 1)",
            "(catch 'k (throw 'k 1))",
            "(unwind-protect 1 2)",
            "(block b (return-from b 1))",
            "(prog (i) (setq i 0) loop (if (< i 3) (progn (setq i (+ i 1)) (go loop)) nil) (return i))",
            "(let ((*pd* 2)) (+ *pd* 1))",
            "(setq zz 5)",
            "(let ((n 0)) (while (< n 3) (setq n (+ n 1))) n)",
            "(let ((n 0)) (dotimes (i 5) (setq n (+ n i))) n)",
            "(let ((s 0)) (dolist (x '(1 2 3)) (setq s (+ s x))) s)",
            "(mapcar (lambda (x) (+ x 1)) '(1 2 3))",
            "(funcall (lambda (a b) (+ a b)) 1 2)",
            "(apply + '(1 2))",
            "(let ((f (lambda (x) x))) (funcall f 3))",
            "(when (< 1 2) (sq 3))",
            "(unless (< 1 2) (sq 3))",
            "(case 2 (1 'a) (2 'b))",
            "`(a ,(sq 2) ,@(list 1 2))",
            "(tc 10 0)",
            "(ev? 7)",
            "(rev5 1 2 3 4 5)",
            "(errorset '(car 5))",
            "(sumsq 5)",
            "(fact 6)",
            "(let ((c (mk-counter))) (funcall c) (funcall c))",
            // Warm macro call sites: the loop re-runs the CASE/DOLIST site,
            // which the compiled tier expands once and caches (#460).
            "(let ((n 0) (s 0)) (while (< n 4) (setq s (+ s (case n (0 1) (1 2) (t 3)))) (setq n (+ n 1))) s)",
            "(let ((n 0) (s 0)) (while (< n 3) (dolist (x '(1 2)) (setq s (+ s x))) (setq n (+ n 1))) s)",
            "(progn (use-case 1) (use-case 2) (use-case 3))",
            // Stdlib list leaves with native twins (#724).
            "(equal '(1 (2)) '(1 (2)))",
            "(null nil)",
            "(cadr '(1 2))",
            "(member 2 '(1 2 3))",
            "(reverse '(1 2 3))",
            "(length '(1 2 3))",
        ] {
            let d = delta(expr);
            if d != base {
                bad.push(format!(
                    "{expr}: compiled {:+} steps vs tree-walker",
                    d - base
                ));
            }
        }
        assert!(bad.is_empty(), "fuel parity broken:\n{}", bad.join("\n"));
    });
}
