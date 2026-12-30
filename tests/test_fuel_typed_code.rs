//! Typed functions under a fuel budget (`docs/fuel.md` F1, F10): they cost what
//! their source costs, and they give the results they give without a budget.

use lamedh::environment::Environment;
use lamedh::evaluator::{eval, kernel_fuel_remaining, set_kernel_fuel};
use lamedh::{Shared, eval_line, eval_str, reader, with_large_stack};

const BUDGET: u64 = 1_000_000_000;

fn world(setup: &[&str]) -> Shared<Environment> {
    let env = Environment::with_stdlib();
    for form in setup {
        run(form, &env);
    }
    env
}

fn run(src: &str, env: &Shared<Environment>) -> String {
    let out = eval_line(src, env);
    assert!(!out.starts_with("Error"), "{src}: {out}");
    out
}

/// The printed result of `src` under a budget, and the units it cost.
fn metered(src: &str, env: &Shared<Environment>) -> (String, u64) {
    let form = reader::read(src, env).expect(src);
    set_kernel_fuel(Some(BUDGET));
    let result = eval(&form, env);
    let left = kernel_fuel_remaining().expect("still armed");
    set_kernel_fuel(None);
    let value = result.unwrap_or_else(|e| panic!("{src}: {e:?}"));
    (lamedh::printer::print(&value), BUDGET - left)
}

#[test]
fn a_typed_function_costs_what_its_source_costs() {
    with_large_stack(|| {
        // (typed definition, the same without types, call)
        let cases = [
            (
                "(defun-typed (f int64) ((n int64)) (* n (+ n 1)))",
                "(defun g (n) (declare (no-compile)) (* n (+ n 1)))",
                "(F 5)",
            ),
            (
                "(defun-typed (f int64) ((n int64) (acc int64))
                   (if (= n 0) acc (f (- n 1) (+ acc n))))",
                "(defun g (n acc) (declare (no-compile))
                   (if (= n 0) acc (g (- n 1) (+ acc n))))",
                "(F 200 0)",
            ),
            (
                "(defun-typed (f int64) ((n int64))
                   (let ((s 0) (i 0))
                     (while (< i n) (progn (setq s (+ s i)) (setq i (+ i 1))))
                     s))",
                "(defun g (n) (declare (no-compile))
                   (let ((s 0) (i 0))
                     (while (< i n) (progn (setq s (+ s i)) (setq i (+ i 1))))
                     s))",
                "(F 50)",
            ),
            (
                "(defun-typed (f int64) ((n int64))
                   (let-typed ((a int64 (+ n 1)) (b (* a 2))) (+ a b)))",
                "(defun g (n) (declare (no-compile))
                   (let* ((a (+ n 1)) (b (* a 2))) (+ a b)))",
                "(F 5)",
            ),
            (
                "(defun-typed (f int64) ((n int64))
                   (let ((a (make-array n)) (s 0))
                     (dotimes (i n) (store a i (* i i)))
                     (dotimes (i n) (setq s (+ s (fetch a i))))
                     s))",
                "(defun g (n) (declare (no-compile))
                   (let ((a (make-array n)) (s 0))
                     (dotimes (i n) (store a i (* i i)))
                     (dotimes (i n) (setq s (+ s (fetch a i))))
                     s))",
                "(F 20)",
            ),
            (
                "(defun-typed (f int64) ((k int64))
                   (cond ((< k 0) (- 0 k)) ((and (> k 5) (< k 9)) (case k (7 70) (t 1))) (t k)))",
                "(defun g (k) (declare (no-compile))
                   (cond ((< k 0) (- 0 k)) ((and (> k 5) (< k 9)) (case k (7 70) (t 1))) (t k)))",
                "(F 7)",
            ),
        ];
        for (typed, plain, call) in cases {
            let env = world(&[typed, plain]);
            let (value, units) = metered(call, &env);
            assert_eq!(value, run(call, &env), "{typed}");
            let expected = metered(&call.replace("(F ", "(g "), &env);
            assert_eq!((value, units), expected, "{typed}");
        }
    });
}

#[test]
fn array_operations_in_typed_code_are_priced_by_size() {
    with_large_stack(|| {
        let env = world(&[
            "(defun-typed (total float64) ((a (array float64))) (array-sum a))",
            "(def small (typed-array 32 'float64))",
            "(def large (typed-array 32000 'float64))",
        ]);
        let (_, small) = metered("(total small)", &env);
        let (_, large) = metered("(total large)", &env);
        assert_eq!(large - small, (32_000 - 32) * 8 / 32);
    });
}

/// Arguments and results are converted as they are without a budget.
#[test]
fn a_budget_does_not_change_results() {
    with_large_stack(|| {
        let setup = [
            "(defun-typed (half float64) ((x float64)) (/ x 2))",
            "(defun-typed (second-of int64) ((n int64)) (fetch (make-array n) 1))",
            "(defun-typed (second-float float64) ((n int64)) (fetch (make-array n) 1))",
            "(defun-typed (char-at char) ((s (array char)) (i int64)) (fetch s i))",
            "(defun-typed (same-text (array char)) ((s (array char))) s)",
            "(defun-typed (copy-text (array char)) ((s (array char)))
               (let ((out (make-array (array-length* s))))
                 (dotimes (i (array-length* s)) (store out i (fetch s i)))
                 out))",
            "(defun-typed (fill! (array float64)) ((a (array float64)) (x float64))
               (progn (dotimes (i (array-length* a)) (store a i x)) a))",
            "(defun-typed (first-half float64) ((a (array float64))) (/ (fetch a 0) 2))",
            "(defun-typed (two int64) ((a (array int64)) (b (array int64)))
               (progn (store a 0 9) (fetch b 0)))",
            "(defun-typed (truth bool) ((b bool)) (not b))",
            "(defun-typed (sum-list int64) ((xs (list int64)))
               (if (null xs) 0 (+ (car xs) (sum-list (cdr xs)))))",
            "(defrecord pt (x float64) (n int64))",
            "(defun-typed (stretch pt) ((p pt)) (make-pt (* (pt-x p) 2) (pt-n p)))",
            "(defrecord line (text (array char)))",
            "(defun-typed (initial char) ((l line)) (fetch (line-text l) 0))",
            "(defun-typed (relabel line) ((s (array char))) (make-line s))",
            "(def ints (list->array '(1 2 3)))",
        ];
        let calls = [
            "(half 5)",
            "(second-of 3)",
            "(second-float 3)",
            "(char-at \"abc\" 1)",
            "(same-text \"abc\")",
            "(copy-text \"abc\")",
            // The caller's array is written through, and is the result.
            "(let ((a (list->array '(1 2 3)))) (list (eq (fill! a 7) a) (array->list a)))",
            "(let ((a (typed-array 2 'float64))) (list (eq (fill! a 7) a) (fetch a 1)))",
            // An array that is only read keeps its integers.
            "(list (first-half ints) (array->list ints))",
            // One array passed twice is one array.
            "(let ((a (list->array '(1 2 3)))) (list (two a a) (array->list a)))",
            "(truth \"any\")",
            "(sum-list '(1 2 3))",
            "(make-pt 1 2)",
            "(stretch (make-pt 1 2))",
            "(pt-x (make-pt 1 2))",
            "(initial (make-line \"xyz\"))",
            "(line-text (relabel \"xyz\"))",
        ];
        let env = world(&setup);
        for call in calls {
            let plain = run(call, &env);
            assert_eq!(metered(call, &env).0, plain, "{call}");
        }
        for wrong in [
            "(half \"x\")",
            "(half 1 2)",
            "(sum-list '(1 a))",
            "(pt-x '(1))",
            "(stretch 3)",
        ] {
            let plain = eval_str(wrong, &env).expect_err(wrong).to_string();
            set_kernel_fuel(Some(BUDGET));
            let under = eval_str(wrong, &env).expect_err(wrong).to_string();
            set_kernel_fuel(None);
            assert_eq!(under, plain, "{wrong}");
        }
    });
}

#[test]
fn tail_calls_of_compiled_functions_stay_tail_calls() {
    with_large_stack(|| {
        let env = world(&[
            "(defun down (n) (if (= n 0) 'done (down (- n 1))))",
            "(defun-typed (count int64) ((n int64)) (if (= n 0) 7 (count (- n 1))))",
            "(declare-typed (odd-p2 bool) ((n int64)))",
            "(defun-typed (even-p2 bool) ((n int64)) (if (= n 0) true (odd-p2 (- n 1))))",
            "(defun-typed (odd-p2 bool) ((n int64)) (if (= n 0) false (even-p2 (- n 1))))",
        ]);
        assert_eq!(metered("(down 50000)", &env).0, "DONE");
        assert_eq!(metered("(count 50000)", &env).0, "7");
        assert_eq!(metered("(even-p2 50001)", &env).0, "()");
    });
}

/// A fence may define typed functions. They are compiled once it is over, and
/// a redefinition in a fence reaches the callers compiled before it.
#[test]
fn typed_definitions_work_inside_a_fence() {
    with_large_stack(|| {
        let env = world(&[
            "(defun-typed (inner int64) ((x int64)) (+ x 1))",
            "(defun-typed (outer int64) ((x int64)) (* 2 (inner x)))",
        ]);
        assert_eq!(run("(outer 1)", &env), "4");
        let (value, _) = metered(
            "(progn (defun-typed (inner int64) ((x int64)) (+ x 10))
                    (defun-typed (fresh int64) ((x int64)) (outer (* x x)))
                    (list (outer 1) (fresh 3)))",
            &env,
        );
        assert_eq!(value, "(22 38)");
        assert_eq!(run("(list (outer 1) (fresh 3))", &env), "(22 38)");
        #[cfg(feature = "jit")]
        assert_eq!(
            run("(mapcar #'compiled-p '(inner outer fresh))", &env),
            "(NATIVE NATIVE NATIVE)"
        );
        // The types are checked, and the check is paid for.
        let out = eval_line(
            "(with-fuel 1000 (defun-typed (bad int64) ((x float64)) x))",
            &env,
        );
        assert!(out.contains("declared return"), "{out}");
        let small = metered("(defun-typed (p int64) ((x int64)) x)", &env).1;
        let large = metered("(defun-typed (p int64) ((x int64)) (+ x (+ x x)))", &env).1;
        // The form pays its size twice: when it is read and for its types.
        assert_eq!(large - small, 2 * 6);
    });
}

/// A copy of an interpreter runs its own functions, not the original's.
#[test]
fn a_copied_world_uses_its_own_globals() {
    with_large_stack(|| {
        let env = world(&[
            "(def scale 2)",
            "(defun-typed (twice int64) ((x int64)) (* 2 x))",
        ]);
        let copy = Environment::fork_world(&env).expect("a world without live handles");
        run("(defun-typed (twice int64) ((x int64)) (* 3 x))", &copy);
        assert_eq!(metered("(twice 5)", &copy).0, "15");
        assert_eq!(metered("(twice 5)", &env).0, "10");
    });
}

#[test]
fn a_typed_field_setter_has_no_price() {
    with_large_stack(|| {
        let env = world(&[
            "(defstruct-typed cell (n int64))",
            "(defun-typed (bump int64) ((c cell)) (progn (set-cell-n c 9) (cell-n c)))",
        ]);
        assert_eq!(run("(bump (make-cell 1))", &env), "9");
        let out = eval_line("(with-fuel 1000 (bump (make-cell 1)))", &env);
        assert!(out.contains("no fuel price"), "{out}");
    });
}

#[test]
fn a_host_test_is_a_truth_value_in_metered_typed_code() {
    with_large_stack(|| {
        let env = world(&[]);
        extern "C" fn big(n: i64) -> bool {
            n > 10
        }
        env.register_typed_host_fn("big-p", big as extern "C" fn(i64) -> bool);
        run(
            "(defun-typed (pick int64) ((n int64)) (if (big-p n) 1 0))",
            &env,
        );
        for call in ["(pick 3)", "(pick 30)"] {
            assert_eq!(metered(call, &env).0, run(call, &env), "{call}");
        }
    });
}

#[test]
fn typed_code_gives_one_result_with_and_without_a_budget() {
    with_large_stack(|| {
        // (forms to load, call)
        let cases: &[(&[&str], &str)] = &[
            // The operators of typed code are fixed.
            (
                &[
                    "(defun-typed (f int64) ((x int64)) (max x 1))",
                    "(def max (lambda (a b) 99))",
                ],
                "(f 3)",
            ),
            (
                &[
                    "(def max (lambda (a b) 99))",
                    "(defun-typed (f int64) ((x int64)) (max x 1))",
                ],
                "(f 3)",
            ),
            (
                &[
                    "(defun-typed (f int64) ((x int64)) (abs (1+ x)))",
                    "(defun abs (x) 99)",
                    "(defun 1+ (x) 99)",
                ],
                "(f -5)",
            ),
            (
                &[
                    "(defun-typed (f int64) ((x int64))
                       (progn (dotimes (i 3) (when (zerop i) (setq x (+ x 10)))) x))",
                    "(defmacro dotimes (spec body) 77)",
                    "(defmacro when (test body) 77)",
                    "(defun zerop (x) t)",
                ],
                "(f 3)",
            ),
            (
                &[
                    "(defun-typed (f bool) ((x int64))
                       (case x ((1 2) (= x 1)) (3 (when (= x 3) (= 1 1))) (otherwise (= 1 2))))",
                    "(defmacro case (key a b c) 77)",
                ],
                "(list (f 1) (f 2) (f 3) (f 4))",
            ),
            // A typed function of the program that has the name of an operator is
            // called where the compiler calls it.
            (
                &[
                    "(defun-typed (equal int64) ((a int64) (b int64)) (+ a 100))",
                    "(defun-typed (f int64) ((x int64)) (equal x x))",
                ],
                "(f 1)",
            ),
            (
                &[
                    "(defun-typed (car int64) ((a int64)) (+ a 100))",
                    "(defun* f ((x int64)) (car x))",
                ],
                "(f 1)",
            ),
            (
                &[
                    "(defun-typed (car int64) ((a int64)) (+ a 100))",
                    "(defun-typed (f int64) ((x (list int64))) (if (endp x) 0 (car x)))",
                ],
                "(list (f nil) (f '(7 8)))",
            ),
            // `case` uses the library's MEMBER.
            (
                &[
                    "(defun-typed (member bool) ((a int64) (b int64)) (= a b))",
                    "(defun-typed (f int64) ((x int64)) (case x ((1 2) 10) (otherwise 20)))",
                ],
                "(f 1)",
            ),
            (
                &["(defun-typed (f (array int64)) ((a (array (array int64)))) (fetch a 0))"],
                "(let ((i (typed-array 1 'int64)) (o (make-array 1)))
                   (store o 0 i)
                   (let ((r (f o))) (store r 0 9) (list r o i)))",
            ),
            // A caller's data changes only as the typed call changes it.
            (
                &["(defun-typed (f int64) ((a (array int64))) (progn (store a 0 1) (fetch a 5)))"],
                "(let ((v (make-array 1))) (store v 0 0) (list (errorset '(f v)) v))",
            ),
            (
                &["(defun-typed (f int64) ((a (array int64))) (store a 0 1))"],
                "(let ((v (make-array 1))) (store v 0 0) (list (f v) v))",
            ),
            (
                &["(defun-typed (f int64) ((a (array (array int64)))) (store (fetch a 0) 0 5))"],
                "(let ((in (make-array 1)) (out (make-array 1)))
                   (store in 0 0) (store out 0 in) (list (f out) out in))",
            ),
            (
                &[
                    "(defstruct-typed p (a (array int64)))",
                    "(defun-typed (f int64) ((s p)) (store (p-a s) 0 9))",
                ],
                "(let ((s (make-p (typed-array 1 'int64)))) (list (f s) (p-a s)))",
            ),
            // Characters are Unicode scalars, and an empty sum has the element type.
            (
                &["(defun-typed (f char) ((x int64)) (code-char x))"],
                "(list (f 65) (f 255) (f 8594) (errorset '(f 55296)) (errorset '(f -1)))",
            ),
            (
                &["(defun-typed (f bool) ((x int64) (c char)) (= (code-char x) c))"],
                "(list (f 65 65) (f 65 66))",
            ),
            (
                &["(defun-typed (f float64) ((n int64))
                     (let ((a (make-array n)))
                       (progn (dotimes (i n) (store a i 1.5))
                              (+ (array-sum a) (array-dot a a)))))"],
                "(list (f 0) (f 2))",
            ),
        ];
        for (setup, call) in cases {
            let env = world(setup);
            let plain = run(call, &env);
            assert_eq!(metered(call, &env).0, plain, "{setup:?} {call}");
        }
        let env = world(&["(defun-typed (f char) ((x int64)) (code-char x))"]);
        for (n, needle) in [
            ("-1", "CODE-CHAR: expected a non-negative integer, got -1"),
            (
                "55296",
                "code-char: 55296 is not a valid code point (0 to 1114111 without surrogates)",
            ),
        ] {
            let plain = eval_line(&format!("(f {n})"), &env);
            let fenced = eval_line(&format!("(with-fuel 1000 (f {n}))"), &env);
            assert!(plain.contains(needle), "{plain}");
            assert_eq!(fenced, plain);
        }
    });
}

#[test]
fn a_function_defined_in_a_fence_reports_its_compiled_type_after_it() {
    with_large_stack(|| {
        let env = world(&["(with-fuel 100000 (defun-typed (q int64) ((n int64)) (+ n 1)))"]);
        assert_eq!(
            run("(see-type 'q)", &env),
            "(TYPED (-> (INT64) INT64) COMPILED)"
        );
    });
}

#[test]
fn a_typed_definition_that_runs_out_changes_nothing() {
    with_large_stack(|| {
        let define = "(defun-typed (f int64) ((x int64)) (case x (4 1) (t 2)))";
        for budget in 0..60 {
            let env = world(&["(defun-typed (f int64) ((x int64)) (+ x 2000))"]);
            let out = eval_line(&format!("(with-fuel {budget} {define})"), &env);
            let expected = if out.starts_with("Error") {
                "2004"
            } else {
                "1"
            };
            assert_eq!(run("(f 4)", &env), expected, "budget {budget}");
            assert_eq!(metered("(f 4)", &env).0, expected, "budget {budget}");
        }
        // The library macros in the body are not charged apart from the form.
        let env = world(&[]);
        let loops = "(defun-typed (f int64) ((n int64))
                       (let ((s 0)) (progn (dotimes (i n) (setq s (+ s i))) s)))";
        assert!(metered(loops, &env).1 < 100);
    });
}
