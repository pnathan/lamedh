//! Error classes (#815): kernel-raised errors carry a `ConditionClass`,
//! `handler-case` clause heads naming a class match it, and `(error-class c)`
//! returns it. The failing programs run in several ways — top level,
//! a `(declare (no-compile))` defun, an auto-compiled defun, a `defun-typed`,
//! and under `(with-fuel 1000000 ...)` — and must report the same class and
//! the same message as before the change (baseline captured from a pre-change
//! release build).

mod test_helpers;
use lamedh::{LispError, eval_all, eval_line};
use test_helpers::env_with_stdlib;

/// Run `(handler-case PROG (error (e) (list (error-class e) (error-message e))))`
/// and return the printed result.
fn catch(prog: &str, env: &lamedh::Shared<lamedh::environment::Environment>) -> String {
    eval_line(
        &format!("(handler-case {prog} (error (e) (list (error-class e) (error-message e))))"),
        env,
    )
}

/// The ways to run a failing program without types; each must print the same
/// `(CLASS "message")` pair.
fn untyped_ways(setup: &str, prog: &str) -> Vec<String> {
    let mut out = Vec::new();
    // 1. Top level, interpreted.
    let env = env_with_stdlib();
    eval_all(setup, &env).expect("setup failed");
    out.push(catch(prog, &env));
    // 2. A defun pinned to the tree-walker.
    let env = env_with_stdlib();
    eval_all(setup, &env).expect("setup failed");
    eval_line(
        &format!("(defun $p () (declare (no-compile)) {prog})"),
        &env,
    );
    out.push(catch("($p)", &env));
    // 3. An auto-compiled defun (typed fast path when it fits).
    let env = env_with_stdlib();
    eval_all(setup, &env).expect("setup failed");
    eval_line(&format!("(defun $p () {prog})"), &env);
    out.push(catch("($p)", &env));
    // 4. Under a fuel budget.
    let env = env_with_stdlib();
    eval_all(setup, &env).expect("setup failed");
    let inner =
        format!("(handler-case {prog} (error (e) (list (error-class e) (error-message e))))");
    out.push(eval_line(&format!("(with-fuel 1000000 {inner})"), &env));
    out
}

/// defun-typed leg: TYPED-DEF defines a typed function, CALL calls it
/// failing at runtime; returns the printed (class message) pair.
fn typed_way(typed_def: &str, call: &str) -> String {
    let env = env_with_stdlib();
    eval_all(typed_def, &env).expect("typed def failed");
    catch(call, &env)
}

/// One failing program: expected class, expected (pre-change) message, and
/// the program text.
struct Case {
    class: &'static str,
    message: &'static str,
    prog: &'static str,
}

const CASES: &[Case] = &[
    // type-error
    Case {
        class: "TYPE-ERROR",
        message: "CAR: expected a list, got 5",
        prog: "(car 5)",
    },
    Case {
        class: "TYPE-ERROR",
        message: "Not a function: 5",
        prog: "(5 1 2)",
    },
    // arity-error
    Case {
        class: "ARITY-ERROR",
        message: "G: expected 2 arguments, got 1",
        prog: "(progn (defun g (x y) x) (g 1))",
    },
    Case {
        class: "ARITY-ERROR",
        message: "$P: expected 1 argument, got 2",
        prog: "(progn (defun $p (x) x) ($p 1 2))",
    },
    // unbound-variable
    Case {
        class: "UNBOUND-VARIABLE",
        message: "unbound variable: NO-SUCH-VAR",
        prog: "no-such-var",
    },
    Case {
        class: "UNBOUND-VARIABLE",
        message: "unbound variable: UNDEFINED-FN",
        prog: "(undefined-fn 1)",
    },
    // arithmetic-error
    Case {
        class: "ARITHMETIC-ERROR",
        message: "Division by zero",
        prog: "(/ 1 0)",
    },
    Case {
        class: "ARITHMETIC-ERROR",
        message: "exponentiation overflow",
        prog: "(expt 2 100)",
    },
    // range-error
    Case {
        class: "RANGE-ERROR",
        message: "aref/fetch: index 10 out of bounds (length 3)",
        prog: "(fetch (array 3) 10)",
    },
    Case {
        class: "RANGE-ERROR",
        message: "AREF/FETCH: index must be a non-negative integer, got -1",
        prog: "(fetch (array 3) -1)",
    },
    Case {
        class: "RANGE-ERROR",
        message: "CODE-CHAR: expected a non-negative integer, got -3",
        prog: "(code-char -3)",
    },
    // capability-denied (library envs have no capabilities granted)
    Case {
        class: "CAPABILITY-DENIED",
        message: "capability denied: READ-FS (effective: ())",
        prog: "(require-capability 'read-fs)",
    },
    Case {
        class: "CAPABILITY-DENIED",
        message: "capability denied: SHELL (effective: ())",
        prog: "(require-capability 'shell)",
    },
    // resource-exhausted
    Case {
        class: "RESOURCE-EXHAUSTED",
        message: "fuel exhausted (kernel step budget)",
        prog: "(with-fuel 100 (for (i 1 100000) i))",
    },
    // user-error
    Case {
        class: "USER-ERROR",
        message: "boom",
        prog: "(error \"boom\")",
    },
    Case {
        class: "USER-ERROR",
        message: "m",
        prog: "(error \"m\" '(1 2))",
    },
];

#[test]
fn every_case_reports_its_class_and_unchanged_message_in_all_ways() {
    for case in CASES {
        let results = untyped_ways("", case.prog);
        let expected = format!("({} {:?})", case.class, case.message);
        for (i, r) in results.iter().enumerate() {
            assert_eq!(
                r,
                &expected,
                "case {:?} way {} gave {:?}",
                case.prog,
                i + 1,
                r
            );
        }
    }
}

/// The recursion limit is the other RESOURCE-EXHAUSTED producer.
#[test]
fn recursion_limit_is_resource_exhausted() {
    lamedh::with_large_stack(|| {
        let results = untyped_ways("", "(progn (defun f (x) (1+ (f x))) (f 0))");
        // The default limit is profile-dependent (#820 part 3): 50,000 in
        // release builds, 4,000 in debug builds.
        let expected_prefix = format!(
            "(RESOURCE-EXHAUSTED \"recursion limit exceeded ({} pending calls)",
            lamedh::DEFAULT_EVAL_DEPTH_LIMIT
        );
        for (i, r) in results.iter().enumerate() {
            assert!(
                r.starts_with(&expected_prefix),
                "way {} gave {:?}",
                i + 1,
                r
            );
        }
    });
}

/// The defun-typed leg for the classes that fit the typed lattice.
#[test]
fn defun_typed_reports_the_same_class_and_message() {
    let cases: &[(&str, &str, &str)] = &[
        // (typed def, call, expected printed pair)
        (
            "(defun-typed ($p int64) ((x int64)) (/ x 0))",
            "($p 1)",
            "(ARITHMETIC-ERROR \"Division by zero\")",
        ),
        (
            "(defun-typed ($p int64) ((x int64)) (mod x 0))",
            "($p 5)",
            "(ARITHMETIC-ERROR \"Division by zero\")",
        ),
        (
            "(defun-typed ($p int64) ((x int64)) (fetch (array 3) x))",
            "($p 10)",
            "(RANGE-ERROR \"aref/fetch: index 10 out of bounds (length 3)\")",
        ),
        (
            "(defun-typed ($p int64) ((x int64)) x)",
            "($p 1 2)",
            "(ARITY-ERROR \"$P: expected 1 argument, got 2\")",
        ),
    ];
    for (def, call, expected) in cases {
        assert_eq!(&typed_way(def, call), expected);
    }
}

#[test]
fn lisp_error_size_did_not_grow() {
    // Before #815 the largest payload was Generic(String) = 24 bytes plus the
    // tag: 32. Native(Box<NativeError>) is 8 bytes, so the size must stay 32.
    assert_eq!(std::mem::size_of::<LispError>(), 32);
}

#[test]
fn errorset_and_ignore_errors_trap_native_errors() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        // errorset is a builtin: the form must be quoted to reach it unevaluated.
        assert_eq!(eval_line("(errorset '(car 5))", &env), "()");
        assert_eq!(eval_line("(errorset '(error \"x\"))", &env), "()");
        assert_eq!(eval_line("(ignore-errors (car 5))", &env), "()");
        // A successful errorset still returns (value).
        assert_eq!(eval_line("(errorset '(+ 1 2))", &env), "(3)");
    });
}

#[test]
fn unwind_protect_cleanup_runs_and_class_survives() {
    let env = env_with_stdlib();
    let out = eval_line(
        "(progn (defvar *clean* 0)
                (handler-case
                    (unwind-protect (car 5) (setq *clean* 99))
                  (type-error (e) (list *clean* (error-class e)))))",
        &env,
    );
    assert_eq!(out, "(99 TYPE-ERROR)");
}

#[test]
fn restart_case_and_handler_bind_see_the_classed_condition() {
    let env = env_with_stdlib();
    // restart-case passes the unmatched error through with its class intact.
    let out = eval_line(
        "(handler-case (restart-case (car 5) (error (e) :handled))
           (type-error (e) (list (error-class e) (error-message e))))",
        &env,
    );
    assert_eq!(out, "(TYPE-ERROR \"CAR: expected a list, got 5\")");
    // handler-bind's handlers receive the condition value; error-class works
    // on it (the handler declines, so the error still propagates outward).
    let out = eval_line(
        "(progn (defvar *seen* nil)
                (handler-case
                    (handler-bind ((error (lambda (c) (setq *seen* (error-class c)))))
                      (car 5))
                  (type-error (e) *seen*)))",
        &env,
    );
    assert_eq!(out, "TYPE-ERROR");
}

#[test]
fn respawning_a_condition_keeps_its_class() {
    let env = env_with_stdlib();
    let out = eval_line(
        "(handler-case (error (handler-case (car 5) (error (c) (error c))))
           (type-error (e) (list (error-class e) (error-message e))))",
        &env,
    );
    assert_eq!(out, "(TYPE-ERROR \"CAR: expected a list, got 5\")");
}

#[test]
#[cfg(feature = "concurrency")]
fn spawn_and_await_keep_the_class() {
    let env = env_with_stdlib();
    eval_all("(require 'guard)", &env).expect("guard");
    let out = eval_line(
        "(handler-case (await (spawn () (car 5)))
           (type-error (e) (list (error-class e) (error-message e))))",
        &env,
    );
    assert_eq!(
        out,
        "(TYPE-ERROR \"spawned child failed: CAR: expected a list, got 5\")"
    );
}

#[test]
fn a_record_named_type_error_still_matches_its_records() {
    let env = env_with_stdlib();
    eval_all(
        "(require 'condensation)
         (defrecord type-error (message string))",
        &env,
    )
    .expect("record");
    // The brand rule still wins for a signalled record of that brand.
    let out = eval_line(
        "(handler-case (error (make-type-error \"rec\"))
           (type-error (c) 'record-clause)
           (error (e) 'error-clause))",
        &env,
    );
    assert_eq!(out, "RECORD-CLAUSE");
    // A kernel type error still matches the class head.
    let out = eval_line(
        "(handler-case (car 5)
           (type-error (e) (error-class e))
           (error (e) 'error-clause))",
        &env,
    );
    assert_eq!(out, "TYPE-ERROR");
    // error-class of a signalled record is ().
    let out = eval_line(
        "(handler-case (error (make-type-error \"rec\")) (error (c) (error-class c)))",
        &env,
    );
    assert_eq!(out, "()");
}

#[test]
fn a_class_in_a_protocol_group_matches() {
    let env = env_with_stdlib();
    eval_all(
        "(defprotocol io-problem)
         (definstance io-problem ((c capability-denied)) bool t)",
        &env,
    )
    .expect("protocol");
    // The class is a protocol group key: handler-case with the protocol head
    // catches a capability-denied condition.
    let out = eval_line(
        "(handler-case (require-capability 'read-fs)
           (io-problem (c) 'io-caught)
           (error (e) 'other))",
        &env,
    );
    assert_eq!(out, "IO-CAUGHT");
}

#[test]
fn unmatched_class_clause_propagates_to_the_outer_handler_with_class() {
    let env = env_with_stdlib();
    let out = eval_line(
        "(handler-case
           (handler-case (car 5) (range-error (e) 'inner))
           (type-error (e) (list (error-class e) (error-message e))))",
        &env,
    );
    assert_eq!(out, "(TYPE-ERROR \"CAR: expected a list, got 5\")");
}

#[test]
fn uncaught_native_error_prints_the_same_text() {
    let env = env_with_stdlib();
    // Top-level eval of a native error displays exactly like the old Generic.
    match lamedh::eval_str("(car 5)", &env) {
        Err(e) => {
            assert_eq!(e.to_string(), "Error: CAR: expected a list, got 5");
            assert_eq!(e.class(), Some(lamedh::ConditionClass::TypeError));
        }
        other => panic!("expected error, got {other:?}"),
    }
    match lamedh::eval_str("(/ 1 0)", &env) {
        Err(e) => {
            assert_eq!(e.to_string(), "Error: Division by zero");
            assert_eq!(e.class(), Some(lamedh::ConditionClass::ArithmeticError));
        }
        other => panic!("expected error, got {other:?}"),
    }
}

#[test]
fn error_class_of_non_error_is_a_type_error() {
    let env = env_with_stdlib();
    let out = eval_line(
        "(handler-case (error-class 5) (type-error (e) (error-message e)))",
        &env,
    );
    assert_eq!(out, "\"ERROR-CLASS: expected an error value, got 5\"");
}

/// One function body with a parameter, run interpreted, compiled and typed, and
/// each of these also under a fuel budget; `call` is the failing argument.
#[test]
fn a_function_reports_the_same_class_in_every_tier() {
    let cases = [
        ("(fetch (array 3) x)", "9", "RANGE-ERROR"),
        ("(fetch (array 3) x)", "-1", "RANGE-ERROR"),
        ("(array-length* (array x))", "-1", "RANGE-ERROR"),
        ("(char-code (code-char x))", "-1", "RANGE-ERROR"),
        ("(isqrt x)", "-4", "RANGE-ERROR"),
        ("(/ 1 x)", "0", "ARITHMETIC-ERROR"),
        ("(expt 2 x)", "100", "ARITHMETIC-ERROR"),
        ("(array-length* x)", "5", "TYPE-ERROR"),
        ("(fetch (array 3) x)", "\"a\"", "TYPE-ERROR"),
        ("(substring \"abc\" x)", "\"a\"", "TYPE-ERROR"),
        ("(substring \"abc\" x)", "-1", "RANGE-ERROR"),
        ("(store (typed-array 3 'int64) x \"v\")", "0", "TYPE-ERROR"),
        ("(store (typed-array 3 'int64) x 1)", "9", "RANGE-ERROR"),
        (
            "(let ((acc 0)) (for (i 0 9 x) (setq acc (+ acc i))) acc)",
            "0",
            "RANGE-ERROR",
        ),
        ("(car x)", "5", "TYPE-ERROR"),
        ("(= x \"a\")", "5", "TYPE-ERROR"),
        ("(substring x 0 1)", "5", "TYPE-ERROR"),
        ("(+ x 1)", "'zz", "TYPE-ERROR"),
        ("(car x x)", "5", "ARITY-ERROR"),
        ("(cons x)", "5", "ARITY-ERROR"),
        ("(+ x novar)", "5", "UNBOUND-VARIABLE"),
        ("(funcall 'nofn x)", "5", "UNBOUND-VARIABLE"),
        ("(shell x)", "\"ls\"", "CAPABILITY-DENIED"),
        ("(+ 1 ($p x))", "1", "RESOURCE-EXHAUSTED"),
    ];
    lamedh::with_large_stack(move || {
        for (body, arg, class) in cases {
            for def in [
                format!("(defun $p (x) (declare (no-compile)) {body})"),
                format!("(defun $p (x) {body})"),
                format!("(defun* $p ((x int64)) {body})"),
            ] {
                let env = env_with_stdlib();
                eval_all(&def, &env).expect("definition failed");
                let call = format!("(handler-case ($p {arg}) (error (e) (error-class e)))");
                assert_eq!(eval_line(&call, &env), class, "{def} {arg}");
                let fuel = format!("(with-fuel 100000000 {call})");
                assert_eq!(eval_line(&fuel, &env), class, "fuel: {def} {arg}");
            }
        }
    });
}

/// An error from a file or module names its position and keeps its class.
#[test]
fn an_error_in_a_file_keeps_its_position_and_class() {
    let path = std::env::temp_dir().join(format!("lamedh-class-{}.lisp", std::process::id()));
    std::fs::write(&path, "(def a 1)\n  (car 5)\n").unwrap();
    let env = env_with_stdlib();
    let error = lamedh::load_file(path.to_str().unwrap(), &env).unwrap_err();
    std::fs::remove_file(&path).unwrap();
    assert!(
        error
            .message()
            .ends_with(":2:3: CAR: expected a list, got 5"),
        "{error}"
    );
    assert_eq!(error.class(), Some(lamedh::ConditionClass::TypeError));

    let error = lamedh::eval_module_source("m", "\n(car 5)", &env).unwrap_err();
    assert_eq!(error.message(), "m:2:1: CAR: expected a list, got 5");
    assert_eq!(error.class(), Some(lamedh::ConditionClass::TypeError));
}

/// Dispatch on an error tries its class, then `error`, then `any`; a clause
/// with the protocol's name follows it.
#[test]
fn an_error_dispatches_on_class_then_error_then_any() {
    let env = env_with_stdlib();
    eval_all(
        "(defprotocol pr \"doc\")
         (definstance pr ((c any)) symbol 'any)
         (defun probe (thunk)
           (handler-case (funcall thunk)
             (error (e) (list (pr e) (handler-case (error e) (pr (e) 'yes) (error (e) 'no))))))
         (defun all ()
           (list (probe (lambda () (car 5))) (probe (lambda () (error \"x\")))))",
        &env,
    )
    .unwrap();
    assert_eq!(eval_line("(all)", &env), "((ANY YES) (ANY YES))");
    eval_line("(definstance pr ((c error)) symbol 'error)", &env);
    assert_eq!(eval_line("(all)", &env), "((ERROR YES) (ERROR YES))");
    eval_line("(definstance pr ((c type-error)) symbol 'type)", &env);
    assert_eq!(eval_line("(all)", &env), "((TYPE YES) (ERROR YES))");
}
