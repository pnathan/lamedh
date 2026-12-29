//! Differential tests for the compiled MATCH / EMATCH / DESTRUCTURING-BIND
//! macros (#688). The reference is the original operative, kept as
//! `$match-dynamic` / `$ematch-dynamic` / `$destructuring-bind-dynamic`;
//! each case runs through both, at toplevel and inside a compiled lambda
//! body, in fresh worlds, and the value or error message plus a
//! side-effect log must agree exactly.

use lamedh::environment::Environment;
use lamedh::{Shared, eval_str, printer, with_large_stack};

fn env() -> Shared<Environment> {
    Environment::with_stdlib()
}

const SETUP: &str = "(progn
  (defun note (x) (setq lg (cons x lg)) x)
  (defun noisy-num-p (x) (note (list 'pred x)) (numberp x))
  (defvariant shp (circ (r int64)) (rct (w int64) (h int64)) (pt)))";

thread_local! {
    static WORLD: Shared<Environment> = {
        let e = env();
        eval_str(SETUP, &e).unwrap_or_else(|err| panic!("setup: {err}"));
        e
    };
}

/// Evaluate `expr` in the shared world (the setup defines only functions
/// and a variant; nothing under test mutates them), with a fresh log.
fn run(expr: &str) -> String {
    WORLD.with(|e| {
        eval_str("(setq lg nil)", e).unwrap();
        let r = match eval_str(expr, e) {
            Ok(v) => printer::print(&v),
            Err(err) => {
                eval_str("(setq lg2 lg)", e).unwrap();
                let data = eval_str(
                    &format!("(handler-case (progn {expr} nil) (error (c) (error-data c)))"),
                    e,
                )
                .map(|v| printer::print(&v))
                .unwrap_or_default();
                eval_str("(setq lg lg2)", e).unwrap();
                format!("ERROR: {err} DATA {data}")
            }
        };
        let log = printer::print(&eval_str("lg", e).unwrap());
        format!("{r} / log {log}")
    })
}

/// `operands` follow HEAD in `(HEAD …)` for match/ematch/destructuring-bind.
fn same(head: &str, operands: &str) -> String {
    let dynamic = format!("(${head}-dynamic {operands})");
    let new = format!("({head} {operands})");
    let o = run(&dynamic);
    let n = run(&new);
    assert_eq!(n, o, "{head} macro vs operative differ for {operands}");
    let c = run(&format!("(funcall (lambda () {new}))"));
    assert_eq!(c, o, "compiled {head} differs for {operands}");
    n
}

const DATA: &[&str] = &[
    "'(add 1 2)",
    "'(add 1 1)",
    "'(mul 3 4)",
    "'(add 1 2 3)",
    "'(add 1 . 2)",
    "'(add)",
    "42",
    "'sym",
    "\"str\"",
    "nil",
    "'(1 (2 3) 4)",
    "'((a . b) c)",
    "(circ 5)",
    "(rct 2 3)",
    "(pt)",
    "'(?x lit)",
    "'(quote z)",
];

const CLAUSES: &[&str] = &[
    "((add ?x ?y) (note (+ ?x ?y))) (?_ 0)",
    "((add ?x ?x) (list 'twice ?x)) ((add ?x ?y) (list ?x ?y)) (?_ 'other)",
    "((add ?x ?y) :when (> ?y 1) (list 'big ?x ?y)) ((add ?x ?y) (list 'small ?x ?y))",
    "((?op ?a ?b) :when (note (eq ?op 'mul)) (* ?a ?b)) ((?op . ?rest) (list ?op ?rest))",
    "((?is ?n noisy-num-p) (list 'num ?n)) ((?is ?_ symbolp) 'symbol) (\"str\" 'string)",
    "((?and (?is ?_ consp) (?h . ?t)) (list ?h ?t)) (?x (list 'atom ?x))",
    "((?not (add . ?_)) 'not-add) ((add ?a . ?r) (list ?a ?r))",
    "((?not (?x ?x ?x)) 'no) (?_ 'yes)",
    "(#S(CIRC ?r) (* ?r ?r)) (#S(RCT ?w ?h) (* ?w ?h)) (#S(PT) 'point)",
    "(#S(RCT ?w ?w) 'square) (#S(RCT ?w ?h) 'rect)",
    "(#S(CIRC (?is ?r noisy-num-p)) ?r)",
    "((1 (?a ?b) 4) (list ?a ?b))",
    "(((?k . ?v) ?rest) (list ?k ?v ?rest))",
    "('(?x lit) 'quoted-literal) ((?x lit) (list 'bound ?x))",
    "((quote z) 'quote-head) ('z 'z)",
    "(() 'empty) (42 'answer)",
    "((add ?x ?y) :when (error \"guard boom\") 1)",
    "((add ?x ?y) (error \"body boom\"))",
    "((add ?x ?y)) (?_ 'fallthrough)",
    "((add ?x ?y) :when) (?_ 'no-guard)",
    "((add 1 2)) (?_ 'x)",
    "(?_)",
    "((?is ?n (lambda (v) (note (list 'lam v)) (integerp v))) ?n)",
    "((?is ?n nosuchfn) ?n) (?_ 'pred-errored)",
    // Not compilable: fall back to the operative.
    "((?or (add ?x ?y) (mul ?x ?y)) (list ?x ?y)) (?_ 0)",
    "((add ??xs) ??xs) (?_ 0)",
    "(??all ??all)",
    "bad-clause (?_ 0)",
];

#[test]
fn match_and_ematch_agree_with_the_operative() {
    with_large_stack(|| {
        for clauses in CLAUSES {
            for d in DATA {
                same("match", &format!("(note {d}) {clauses}"));
                same("ematch", &format!("(note {d}) {clauses}"));
            }
        }
        assert_eq!(
            same(
                "match",
                "(note '(add 1 2)) ((add ?x ?y) (note (+ ?x ?y))) (?_ 0)"
            ),
            "3 / log (3 (ADD 1 2))"
        );
    });
}

#[test]
fn destructuring_bind_agrees_with_the_operative() {
    with_large_stack(|| {
        for (pat, body) in [
            ("(?a ?b)", "(list ?a ?b)"),
            ("(?a (?b . ?c))", "(list ?a ?b ?c)"),
            ("(?a ?a)", "?a"),
            ("?whole", "?whole"),
            ("(add . ?_)", "'ok"),
            ("#S(RCT ?w ?h)", "(* ?w ?h)"),
            ("((?is ?n noisy-num-p) . ?r)", "(list ?n ?r)"),
            ("(?a ?b)", ""),
            ("(add ?x ?y)", "(note ?x) (note ?y) (+ ?x ?y)"),
            ("(?a ??rest)", "(list ?a ??rest)"),
        ] {
            for d in DATA {
                same("destructuring-bind", &format!("{pat} (note {d}) {body}"));
            }
        }
    });
}

#[test]
fn match_failure_condition_data_is_unchanged() {
    with_large_stack(|| {
        let e = env();
        let r = eval_str(
            "(handler-case (ematch '(z 1) ((add ?x) ?x)) (error (c) (list (match-failure-p c) (error-data c))))",
            &e,
        )
        .unwrap();
        assert_eq!(printer::print(&r), "(T (MATCH-FAILURE (Z 1)))");
    });
}

#[test]
fn match_bodies_are_tail_positions() {
    with_large_stack(|| {
        let e = env();
        eval_str(
            "(defun walk (xs n) (match xs (() n) ((?h . ?t) (walk ?t (+ n 1)))))",
            &e,
        )
        .unwrap();
        eval_str(
            "(defun mk (n acc) (if (= n 0) acc (mk (- n 1) (cons n acc))))",
            &e,
        )
        .unwrap();
        assert_eq!(
            printer::print(&eval_str("(walk (mk 200000 nil) 0)", &e).unwrap()),
            "200000"
        );
    });
}

// ─── Hygiene: a local binding of a helper name never reaches the expansion ──
//
// Lamedh is a Lisp-1: an expansion that called CAR, CONSP, EQUAL, LIST,
// ERROR ... by name was hijacked by a parameter, LET or FLET of that name at
// the call site.

/// `(defun probe (NAME) FORM)` called with a non-function, so any use of the
/// shadowed binding in the expansion fails loudly.
fn shadowed(name: &str, form: &str) -> String {
    WORLD.with(|e| {
        eval_str(&format!("(defun hyg-probe ({name}) {form})"), e).unwrap();
        match eval_str("(hyg-probe 'shadow)", e) {
            Ok(v) => printer::print(&v),
            Err(err) => format!("ERROR: {err}"),
        }
    })
}

#[test]
fn match_expansion_ignores_local_bindings_of_helper_names() {
    for name in [
        "car",
        "cdr",
        "consp",
        "null",
        "equal",
        "eq",
        "not",
        "list",
        "error",
        "concat",
        "prin1-to-string",
        "record-brand",
        "record-fields",
    ] {
        assert_eq!(
            shadowed(name, "(match '(1 2) ((?a ?b) (+ ?a ?b)) (?_ 'none))"),
            "3",
            "match under a local {name}"
        );
        assert_eq!(
            shadowed(name, "(match '(1 1) ((?a ?a) 'same) (?_ 'diff))"),
            "SAME",
            "repeated variable under a local {name}"
        );
        assert_eq!(
            shadowed(name, "(match '(1 2 3) ((?a ?b) 'two) (?_ 'other))"),
            "OTHER",
            "fall-through under a local {name}"
        );
        assert_eq!(
            shadowed(name, "(match (circ 4) (#S(circ ?r) ?r) (?_ 'no))"),
            "4",
            "record pattern under a local {name}"
        );
        assert_eq!(
            shadowed(name, "(match 5 ((?not (?a)) 'atom) (?_ 'list))"),
            "ATOM",
            "?not under a local {name}"
        );
        assert_eq!(
            shadowed(
                name,
                "(handler-case (ematch '(1 2 3) ((?a ?b) 'two)) (error (c) (error-data c)))"
            ),
            "(MATCH-FAILURE (1 2 3))",
            "ematch failure under a local {name}"
        );
        assert_eq!(
            shadowed(
                name,
                "(handler-case (destructuring-bind (?a ?b) '(1) ?a) (error (c) (error-message c)))"
            ),
            "\"destructuring-bind: (1) does not match pattern (?A ?B)\"",
            "destructuring-bind failure under a local {name}"
        );
    }
}

#[test]
fn match_body_still_sees_the_local_binding() {
    assert_eq!(
        shadowed("car", "(match '(1 2) ((?a ?b) (list car ?a ?b)))"),
        "(SHADOW 1 2)"
    );
    assert_eq!(
        shadowed("list", "(ematch list ((?a) ?a) (?_ 'other))"),
        "OTHER"
    );
    WORLD.with(|e| {
        assert_eq!(
            printer::print(
                &eval_str(
                    "(let ((consp (lambda (x) nil))) (match '(1 2) ((?a ?b) 'matched) (?_ 'fell-through)))",
                    e
                )
                .unwrap()
            ),
            "MATCHED"
        );
        assert_eq!(
            printer::print(
                &eval_str(
                    "(flet ((car (x) 'flet-car)) (match '(1 2) ((?a ?b) ?a)))",
                    e
                )
                .unwrap()
            ),
            "1"
        );
    });
}
