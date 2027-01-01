//! Native twins of stdlib list leaves and the stock LENGTH protocol
//! (issues #724, #725): a twin must be observably identical to the Lisp
//! definition it stands for, and must step aside the moment that definition,
//! or anything it reaches, is redefined.

mod test_helpers;
use lamedh::{LispVal, printer};
use test_helpers::env_with_stdlib as locked_env;

type Env = lamedh::Shared<lamedh::environment::Environment>;

/// A world whose Core functions may be redefined.
fn env_with_stdlib() -> Env {
    let env = locked_env();
    run("(setq *variable-lock* ())", &env);
    env
}

fn run(src: &str, env: &Env) -> String {
    let mut last = LispVal::Nil;
    for form in lamedh::reader::read_all(src, env).expect("parse") {
        last = lamedh::evaluator::eval(&form, env).expect("eval");
    }
    printer::print(&last)
}

fn run_err(src: &str, env: &Env) -> String {
    let mut forms = lamedh::reader::read_all(src, env).expect("parse");
    let last = forms.pop().expect("one form");
    for form in forms {
        lamedh::evaluator::eval(&form, env).expect("eval");
    }
    match lamedh::evaluator::eval(&last, env) {
        Ok(v) => panic!("expected an error, got {}", printer::print(&v)),
        Err(e) => e.to_string(),
    }
}

fn active(env: &Env, name: &str) -> bool {
    env.active_intrinsics().iter().any(|n| n == name)
}

#[test]
fn twins_are_registered_after_boot() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        for name in [
            "NULL", "CONSP", "LISTP", "CADR", "CDDDDR", "EQUAL", "MEMBER", "REVERSE", "LENGTH",
        ] {
            assert!(
                active(&env, name),
                "{name} twin missing: {:?}",
                env.active_intrinsics()
            );
        }
        // FILTER is a protocol dispatcher (&rest): no list twin for it.
        assert!(!active(&env, "FILTER"));
    });
}

#[test]
fn twins_agree_with_the_lisp_definitions() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        let src = r#"
          (list (null nil) (null 1) (consp '(1)) (consp nil) (listp nil) (listp 3)
                (cadr '(1 2 3)) (cddr '(1 2 3)) (caddr '(1 2 3)) (cadddr '(1 2 3 4))
                (cadr nil) (first '(9)) (rest '(9 8)) (second '(9 8))
                (equal '(1 (2 "x") 3.5) '(1 (2 "x") 3.5)) (equal '(1 2) '(1 3))
                (equal "ab" "ab") (equal 'a 'a) (equal '(1 . 2) '(1 . 2))
                (member 2 '(1 2 3)) (member '(2) '((1) (2))) (member 9 '(1 2))
                (reverse '(1 2 3)) (reverse "abc") (reverse nil)
                (remove-if-not (lambda (x) (> x 1)) '(1 2 3))
                (foldl-aux #'+ 0 '(1 2 3))
                (length nil) (length '(1 2 3)) (length "héllo")
                (length (list->array '(1 2))) (length (make-hash-table)))
        "#;
        assert_eq!(
            run(src, &env),
            "(T () T () T () 2 (3) 3 4 () 9 (8) 8 T () T T T (2 3) ((2)) () (3 2 1) \"cba\" () (2 3) 6 0 3 5 2 0)"
        );
    });
}

#[test]
fn twin_errors_match_the_lisp_definitions() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        assert!(run_err("(cadr 5)", &env).contains("CDR: expected a list, got 5"));
        assert!(run_err("(member 1 '(2 . 3))", &env).contains("expected a list, got 3"));
        assert!(run_err("(length 5)", &env).contains("argument must be a proper list, got tail 5"));
        assert!(run_err("(length '(1 . 2))", &env).contains("got tail 2"));
        assert!(run_err("(length 1 2)", &env).contains("expected 1 argument, got 2"));
    });
}

#[test]
fn redefining_a_leaf_or_anything_it_reaches_disables_its_twin() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        assert_eq!(run("(cadr '(1 2 3))", &env), "2");
        // CADR's Lisp body calls CAR and CDR: the twin must follow them.
        assert_eq!(run("(defun car (x) 42) (cadr '(1 2 3))", &env), "42");
        assert!(!active(&env, "CADR"));
        let env = env_with_stdlib();
        // EQUAL reaches ATOM through its body.
        assert_eq!(run("(defun atom (x) t) (equal '(1) '(1))", &env), "()");
        let env = env_with_stdlib();
        assert_eq!(run("(defun null (x) 'mine) (null nil)", &env), "MINE");
        // A local binding of the name is not the stdlib closure.
        assert_eq!(run("(let ((null (lambda (x) 7))) (null nil))", &env), "7");
    });
}

#[test]
fn length_protocol_extensions_and_internals_disable_the_twin() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        assert_eq!(
            run(
                "(defrecord sc (n int64)) (definstance length ((s sc)) int64 (sc-n s)) \
                 (list (length (make-sc 7)) (length '(1 2)))",
                &env
            ),
            "(7 2)"
        );
        assert!(!active(&env, "LENGTH"));
        let env = env_with_stdlib();
        assert_eq!(
            run(
                "(length \"ab\") (defun string-length* (x) 7) (length \"ab\")",
                &env
            ),
            "7"
        );
        let env = env_with_stdlib();
        assert_eq!(
            run(
                "(length nil) (sethash $protocol-fallbacks 'length (lambda (x) 'fb)) (length 3)",
                &env
            ),
            "FB"
        );
    });
}

#[test]
fn forks_carry_twins_only_while_they_hold() {
    lamedh::with_large_stack(|| {
        let a = env_with_stdlib();
        let b = lamedh::environment::Environment::fork_world(&a).expect("fork");
        assert!(active(&b, "CADR") && active(&b, "LENGTH"));
        // A redefinition in one world leaves the other's twin alone.
        run("(defun car (x) 42)", &a);
        assert_eq!(run("(cadr '(1 2 3))", &a), "42");
        assert_eq!(run("(cadr '(1 2 3))", &b), "2");
        assert!(active(&b, "CADR"));
        // A world forked after the redefinition has no CADR twin.
        let c = lamedh::environment::Environment::fork_world(&a).expect("fork");
        assert!(!active(&c, "CADR"));
        assert_eq!(run("(cadr '(1 2 3))", &c), "42");
    });
}

#[test]
fn numeric_sort_fast_path_matches_the_general_sort() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        assert_eq!(
            run(
                "(list (sort '(3 1 2 1) #'<) (sort '(3 1 2 1) #'>) (sort '(3 1 2) '<) \
                       (sort '(3 1.5 2) #'<) (sort nil #'<) (sort '(2 1) (lambda (a b) (< a b))))",
                &env
            ),
            "((1 1 2 3) (3 2 1 1) (1 2 3) (1.5 2 3) () (1 2))"
        );
    });
}

/// Self tail calls reuse the frame only when nothing else holds it (#727):
/// closures and first-class environments captured on earlier iterations
/// must keep their own bindings.
#[test]
fn tail_call_frame_reuse_keeps_captured_frames_intact() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        let src = r#"
          (defun grab (n acc) (if (= n 0) acc (grab (- n 1) (cons (lambda () n) acc))))
          (defun envs (n acc) (if (= n 0) acc (envs (- n 1) (cons (the-environment) acc))))
          (defun ping (n acc) (if (= n 0) acc (pong (- n 1) (cons n acc))))
          (defun pong (n acc) (if (= n 0) acc (ping (- n 1) (cons (- n) acc))))
          (defun sum-to (n acc) (if (= n 0) acc (sum-to (- n 1) (+ acc n))))
          (defun outer (x) (+ x (sum-to x 0)))
          (list (mapcar #'funcall (grab 3 nil))
                (mapcar (lambda (e) (eval 'n e)) (envs 3 nil))
                (ping 4 nil)
                (outer 10)
                (sum-to 100000 0))
        "#;
        assert_eq!(
            run(src, &env),
            "((1 2 3) (1 2 3) (-1 2 -3 4) 65 5000050000)"
        );
    });
}

/// `equal`'s twin hands deep car nesting back to the Lisp body, so a deep
/// structure gets the same answer or the same depth-limit error as before,
/// never a native stack overflow (the wasm depth check's `equal nested list`).
#[test]
fn equal_twin_defers_deep_car_nesting_to_the_lisp_body() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        run(
            "(defun nest2 (n) (let ((x nil)) (dotimes (i n) (setq x (list x))) x))",
            &env,
        );
        assert_eq!(run("(equal (nest2 300) (nest2 300))", &env), "T");
        assert_eq!(run("(equal (nest2 300) (nest2 299))", &env), "()");
        assert_eq!(
            run(
                "(not (null (member (nest2 300) (list 1 (nest2 300)))))",
                &env
            ),
            "T"
        );
        assert!(
            run_err("(equal (nest2 200000) (nest2 200000))", &env)
                .contains("recursion limit exceeded")
        );
    });
}

/// The higher-order twins (`foldl-aux`, `filter`/`remove-if-not`) used to
/// resolve a symbol function argument in the *caller's* environment, where
/// the Lisp body resolves it from inside its own frame (falling through to
/// the global). A symbol argument now declines the twin and the Lisp body
/// runs.
#[test]
fn higher_order_twins_resolve_symbols_as_the_lisp_body_does() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        // REDUCE's own &rest parameter is INIT: the caller-env lookup found
        // the list (0) there instead of the global function.
        assert_eq!(
            run("(defun init (a b) (+ a b)) (reduce 'init '(1 2 3) 0)", &env),
            "6"
        );
        // A caller's local named like the global function must not shadow it.
        assert_eq!(
            run(
                "(defun keep (x) t) (defun t8 (keep) (remove-if-not 'keep '(1 2 3))) (t8 (lambda (x) nil))",
                &env
            ),
            "(1 2 3)"
        );
        assert_eq!(
            run(
                "(funcall (lambda (keep) (filter 'keep '(1 2 3))) (lambda (x) nil))",
                &env
            ),
            "(1 2 3)"
        );
        assert_eq!(
            run(
                "(defun add (a x) (+ a x)) (defun t10 (add) (reduce 'add '(1 2 3) 0)) (t10 (lambda (a x) 99))",
                &env
            ),
            "6"
        );
        // Closures still take the twin and agree with the Lisp body.
        assert_eq!(
            run(
                "(list (reduce (lambda (a x) (+ a x)) '(1 2 3) 10) (filter (lambda (x) (> x 1)) '(1 2 3)))",
                &env
            ),
            "(16 (2 3))"
        );
    });
}

/// Twins charge no fuel, so under an armed budget they decline and the Lisp
/// definition runs: `with-fuel` bounds `reverse` of a long list, and
/// `step-count` of a twinned call equals the same call with the twin
/// disabled (by redefining the leaf with its own source).
#[test]
fn twins_step_aside_under_fuel() {
    lamedh::with_large_stack(|| {
        let env = env_with_stdlib();
        run(
            "(setq big (let ((a nil)) (dotimes (i 200000) (setq a (cons i a))) a))",
            &env,
        );
        for expr in [
            "(length (reverse big))",
            "(member -5 big)",
            "(equal big big)",
            "(length (filter (lambda (x) t) big))",
            "(reduce (lambda (a x) a) big 0)",
        ] {
            let e = run_err(&format!("(with-fuel 1000 {expr})"), &env);
            assert!(e.to_lowercase().contains("fuel"), "{expr}: {e}");
        }
        let forms = [
            "(member 3 '(1 2 3))",
            "(equal '(1 (2 3)) '(1 (2 3)))",
            "(reverse '(1 2 3))",
            "(cadr '(1 2 3))",
            "(null nil)",
            "(filter (lambda (x) (> x 1)) '(1 2 3))",
            "(reduce (lambda (a x) (+ a x)) '(1 2 3) 0)",
        ];
        let steps = |env: &Env| -> Vec<String> {
            forms
                .iter()
                .map(|f| run(&format!("(car (step-count {f}))"), env))
                .collect()
        };
        let with_twins = steps(&env);
        let plain = env_with_stdlib();
        run(
            "(defun equal (a b)
               (if (atom a) (eq a b)
                   (if (atom b) nil
                       (if (equal (car a) (car b)) (equal (cdr a) (cdr b)) nil))))
             (defun member (item list)
               (cond ((null list) nil)
                     ((equal item (car list)) list)
                     (t (member item (cdr list)))))
             (defun null (x) (eq x nil))
             (defun cl-reverse-aux (lst acc)
               (if (null lst) acc (cl-reverse-aux (cdr lst) (cons (car lst) acc))))
             (defun foldl-aux (fn acc lst)
               (if (null lst) acc (foldl-aux fn (funcall fn acc (car lst)) (cdr lst))))",
            &plain,
        );
        for name in ["EQUAL", "MEMBER", "NULL", "REVERSE", "FOLDL-AUX"] {
            assert!(!active(&plain, name), "{name} twin still active");
        }
        assert_eq!(with_twins, steps(&plain));
    });
}
