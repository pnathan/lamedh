//! The size prices of `docs/fuel.md` (#809): what a primitive costs beyond the
//! steps of its call, that the charge comes before the work, and that no
//! cheap program does a large amount of it.

use lamedh::environment::Environment;
use lamedh::evaluator::{eval, kernel_fuel_remaining, set_kernel_fuel};
use lamedh::{LispVal, Shared, eval_line, reader, with_large_stack};
use std::time::{Duration, Instant};

const BUDGET: u64 = 1_000_000_000;

fn world() -> Shared<Environment> {
    let env = Environment::with_stdlib();
    for cap in ["READ-FS", "CREATE-FS", "TEMP-FS"] {
        env.enable_feature(cap);
    }
    for setup in [
        "(def s31 \"0123456789012345678901234567890\")",
        "(def s33 \"012345678901234567890123456789012\")",
        "(def l4 '(a b c d))",
        "(def nested '((a . 1) (\"bc\" . 2) (c d)))",
        "(def al '((a . 1) (\"xx\" . 2) (\"yy\" . 3)))",
        "(def arr (list->array '(1 (2 3) \"x\")))",
        "(def f64s (typed-array 100 'float64))",
        "(def f32s (typed-array 100 'float32))",
        "(def tab (let ((h (make-hash-table))) (sethash h 'a 1) (sethash h '(1 2) 2) h))",
        "(def bytes (string->utf8* s33))",
        "(def caught (make-error s33 '(1 2)))",
        "(def re (regex-compile* \"ab\"))",
        "(defrecord pt (x any) (y any))",
        "(def p1 (make-pt 1 '(2)))",
        "(def p2 (make-pt 1 '(2)))",
        "(def long-name (intern s33))",
        "(def p3 (make-pt 2 '(2)))",
        "(def f1 (lambda (x) (car x)))",
        "(def f2 (lambda (x) (car x)))",
    ] {
        let out = eval_line(setup, &env);
        assert!(!out.starts_with("Error"), "{setup}: {out}");
    }
    env
}

/// `T(form)`, the entry price of a form read from text (`docs/fuel.md` F9).
fn entry_price(form: &LispVal) -> u64 {
    match form {
        LispVal::Cons(cell) => 1 + entry_price(&cell.car) + entry_price(&cell.cdr),
        LispVal::String(s) => s.len().div_ceil(32) as u64,
        _ => 0,
    }
}

/// The units for one call beyond its steps and its entry price. The operands must be constants,
/// variables or quoted, so that each one is a single step.
fn added(src: &str, env: &Shared<Environment>) -> u64 {
    let form = reader::read(src, env).expect(src);
    let mut steps = 1;
    let mut cur = &form;
    while let LispVal::Cons(cell) = cur {
        steps += 1;
        cur = &cell.cdr;
    }
    set_kernel_fuel(Some(BUDGET));
    let result = eval(&form, env);
    let left = kernel_fuel_remaining().expect("still armed");
    set_kernel_fuel(None);
    result.unwrap_or_else(|e| panic!("{src}: {e:?}"));
    BUDGET - left - steps - entry_price(&form)
}

fn check(cases: &'static [(&str, u64)]) {
    with_large_stack(|| {
        let env = world();
        let wrong: Vec<String> = cases
            .iter()
            .map(|(src, want)| (src, want, added(src, &env)))
            .filter(|(_, want, got)| *want != got)
            .map(|(src, want, got)| format!("{src}: {got}, not {want}"))
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

#[test]
fn lists_and_arrays() {
    check(&[
        ("(cons 1 l4)", 0),
        ("($length l4)", 4),
        ("($length s33)", 2),
        ("($length arr)", 0),
        ("(last l4)", 4),
        ("(nth 2 l4)", 2),
        ("(nth 9 l4)", 4),
        ("(nthcdr 2 l4)", 2),
        ("(append l4 l4 '(1))", 8),
        ("(append l4)", 0),
        // `a` against `a`; then "yy" against a symbol and two strings.
        ("(assoc 'a al)", 1),
        ("(assoc \"yy\" al)", 1 + 2 + 2),
        ("(assoc \"y\" al)", 3),
        // Two examined, one of them dropped: three conses built.
        ("(efface 'b l4)", 2 + 3),
        ("(efface 'z l4)", 4 + 4),
        // Nine parts of (a b c d): four conses, four symbols and nil.
        ("(subst 'x 'q l4)", 9 + 4),
        ("(subst 'x l4 l4)", 1),
        // The same parts, and three pairs examined for four atoms, one for A.
        ("(sublis al l4)", 9 + 4 + 1 + 4 * 3),
        ("(hash-code nested)", 7 + 1),
        ("(hash-code arr)", 0),
        ("(princ-to-string long-name)", 1 + 1 + 2),
        ("(boundp long-name)", 1),
        ("(gethash tab 'a)", 0),
        ("(gethash tab '(1 2))", 2 + 2),
        ("(gethash tab '(1 3))", 2),
        ("(keys tab)", 2),
        ("(array 100)", 100),
        ("(typed-array 100 'float64)", 25),
        ("(typed-array 100 'float32)", 13),
        ("($list->array l4)", 4),
        ("($array->list arr)", 3),
        ("(array-scale! f64s f64s 2.0)", 50),
        ("(array-neg! f32s f32s)", 26),
        ("(record-new 'pt 1 2)", 2),
        ("(record-with p1 'x 2)", 2),
        ("(record-fields p1)", 2),
        ("(record-ref p1 'x)", 0),
        ("(putp 'sym 'key 1)", 1),
        ("(plist 'no-such-plist)", 0),
    ]);
}

#[test]
fn comparing() {
    check(&[
        ("(eq 1 1)", 0),
        ("(eq l4 l4)", 0),
        ("(eq s33 s33)", 2),
        ("(eq s33 s31)", 0),
        ("(eq p1 p1)", 0),
        // The pair, two fields, and the cons in the second one.
        ("(eq p1 p2)", 1 + 2 + 1),
        ("(eq p1 p3)", 1 + 1),
        ("(eq f1 f1)", 1 + 1),
        // The bodies are `(car x)`, two conses each.
        ("(eq f1 f2)", 1 + 1 + 2),
        ("(eq caught caught)", 0),
    ]);
}

#[test]
fn text() {
    check(&[
        ("(concat s31 s33)", 2),
        ("(substring s33 0 1)", 2),
        ("(index s33 1)", 2),
        ("(string-length* s33)", 2),
        ("(number->string 12)", 1),
        ("(intern s33)", 2),
        ("(make-error s33)", 0),
        // One cons and `(12)`.
        ("(make-error '(12))", 1 + 1),
        ("(error-message caught)", 2),
        ("(string->utf8* s33)", 33),
        ("(utf8->string* bytes)", 33),
        ("(string-upcase* s33)", 4),
        // Two blocks read, 33 conses and 33 one-character strings.
        ("(string->list* s33)", 2 + 66),
        ("(string-split* \"a,b\" \",\")", 1 + 4),
        ("(string-join* '(\"ab\" \"cd\") s31)", 4),
        ("(prin1-to-string nested)", 7 + 1 + 1),
        ("(princ-to-string s33)", 4),
        ("(read-from-string \"(a b)\")", 1 + 2),
        ("(regex-compile* \"a+b\")", 3),
        ("(regex-is-match* re s33)", 2 * 2),
        ("(regex-is-match* \"ab\" s33)", 2 + 2 * 2),
        // One match, `("ab" 1 3)`, in a list.
        ("(regex-find-all* re \"xabx\")", 2 + 4 + 1),
        ("(regex-replace-all* re \"ab\" s33)", 2 + 2 + 2),
        // Three replacements by one block each.
        ("(regex-replace-all* \"b\" \"abbb\" \"\")", 1 + 1 + 1),
        ("(regex-replace-all* \"b\" \"abbb\" \"x\")", 1 + 1 + 3 + 1),
    ]);
}

#[test]
fn calls_and_the_system() {
    check(&[
        ("(apply list l4)", 4),
        ("(mapcar car '((1) (2)))", 2),
        // A closure body of `x` for each of the two conses.
        ("(sort '(1) <)", 1),
        // Halves of 2: one comparison each; then `1 3` with `2 4` takes three.
        ("(sort '(1 3 2 4) <)", 4 + 5),
        ("(optimize '(f x y))", 3 + 3),
        ("(file-exists-p \"/no/such/file\")", 100 + 1),
        ("(make-environment)", 100_000),
    ]);
    with_large_stack(|| {
        let env = world();
        let path = std::env::temp_dir().join(format!("lamedh-prices-{}", std::process::id()));
        std::fs::write(&path, "x".repeat(320)).unwrap();
        let name = path.to_str().unwrap();
        let named = name.len().div_ceil(32) as u64;
        assert_eq!(
            added(&format!("(read-file \"{name}\")"), &env),
            100 + named + 10
        );
        // The part of the request that did not arrive is given back.
        let read = |form: &str| added(&form.replace("FILE", &format!("\"{name}\"")), &env);
        assert_eq!(read("(read-file-section FILE 256 640)"), 100 + named + 2);
        assert_eq!(
            read("(read-file-section-bytes FILE 256 640)"),
            100 + named + 64
        );
        let out = eval_line(
            &format!("(with-fuel 700 (read-file-section-bytes \"{name}\" 256 640))"),
            &env,
        );
        assert!(out.contains("fuel exhausted"), "{out}");
        std::fs::remove_file(&path).unwrap();
    });
}

#[test]
fn forms() {
    with_large_stack(|| {
        let env = world();
        let units = |src: &str| {
            let form = reader::read(src, &env).expect(src);
            set_kernel_fuel(Some(BUDGET));
            let result = eval(&form, &env);
            let left = kernel_fuel_remaining().expect("still armed");
            set_kernel_fuel(None);
            result.expect(src);
            BUDGET - left - entry_price(&form)
        };
        for (src, want) in [
            // Two operands collected into the rest list.
            ("((lambda (a &rest r) a) 1 2 3)", 1 + 1 + 3 + 1 + 2),
            ("`(a b)", 1 + 2),
            ("`(a ,l4 ,@l4)", 1 + 2 + 2 + 4),
            ("(catch \"ab\" (throw \"ab\" 1))", 5 + 1),
            (
                "(catch \"ab\" (catch \"cd\" (throw \"ab\" 1)))",
                2 + 5 + 1 + 1,
            ),
        ] {
            assert_eq!(units(src), want, "{src}");
        }
    });
}

/// F2: an effect that cannot be paid for does not happen.
#[test]
fn output_is_paid_for_before_it_is_written() {
    with_large_stack(|| {
        let env = world();
        let path = std::env::temp_dir().join(format!("lamedh-unpaid-{}", std::process::id()));
        let form = format!("(write-file {:?} \"x\")", path.to_str().unwrap());
        let out = eval_line(&format!("(with-fuel 100 {form})"), &env);
        assert!(out.contains("fuel exhausted"), "{out}");
        assert!(!path.exists());
        assert!(!eval_line(&format!("(with-fuel 200 {form})"), &env).contains("Error"));
        std::fs::remove_file(&path).unwrap();
    });
}

/// Each of these once did far more work, or built far more data, than its few
/// steps suggest.
#[test]
fn small_budgets_stop_large_work() {
    with_large_stack(|| {
        let env = world();
        for setup in [
            // As a tree, 2^40 conses, or records.
            "(def deep (let ((x 1)) (dotimes (i 40) (setq x (cons x x))) x))",
            "(def deep2 (let ((x 1)) (dotimes (i 40) (setq x (cons x x))) x))",
            "(def deep-pt (let ((x 1)) (dotimes (i 40) (setq x (make-pt x x))) x))",
            "(def deep-pt2 (let ((x 1)) (dotimes (i 40) (setq x (make-pt x x))) x))",
            "(def deep-arr (let ((x 1)) (dotimes (i 40) (setq x (list->array (list x x)))) x))",
            "(def long (let ((s \"0123456789\")) (dotimes (i 14) (setq s (concat s s))) s))",
            "(def many (let ((l nil)) (dotimes (i 5000) (setq l (cons (intern long) l))) l))",
            "(def unclosed (let ((s \"${\")) (dotimes (i 18) (setq s (concat s s))) s))",
            "(def dead (let ((s \"$9\")) (dotimes (i 15) (setq s (concat s s))) s))",
            // 2^20: making the closure visits the whole form (F9).
            "(defun twice (n) (let ((x 1)) (dotimes (i n) (setq x (cons x x))) x))",
            "(def deep-f (eval (list 'lambda () (list 'quote (twice 20)))))",
            "(def deep-g (eval (list 'lambda () (list 'quote (twice 20)))))",
            "(def nest (let ((l nil)) (dotimes (i 5000) (setq l (list 'a l))) l))",
            "(def show-many (eval (list 'lambda () (list 'quote many))))",
            "(def show-nest (eval (list 'lambda () (list 'quote nest))))",
            "(def refs (let ((s \"$0\")) (dotimes (i 14) (setq s (concat s s))) s))",
        ] {
            let out = eval_line(setup, &env);
            assert!(!out.starts_with("Error"), "{setup}: {out}");
        }
        for form in [
            "(spaces 50000000)",
            "(array 10000000)",
            "(typed-array 10000000 'int64)",
            "(hash-code deep)",
            "(hash-code deep-pt)",
            "(eq deep-pt deep-pt2)",
            "(equal deep deep2)",
            "(gethash tab deep)",
            "(assoc deep (list (cons deep2 1)))",
            "(princ-to-string deep)",
            "(princ-to-string deep-pt)",
            "(princ-to-string deep-arr)",
            "(print deep)",
            "(subst 1 2 deep)",
            "(sublis '((1 . 2)) deep)",
            "(make-error deep)",
            "(princ-to-string many)",
            "(maknam many)",
            "(apply concat (mapcar (lambda (x) long) many))",
            "(string-join* (list \"a\" \"b\" \"c\" \"d\" \"e\" \"f\") (concat long long long))",
            "(regex-replace-all* \".*\" long refs)",
            "(regex-replace-all* \".\" long long)",
            "(catch deep (throw deep2 1))",
            "(regex-replace-all* \"\" long dead)",
            "(eq deep-f deep-g)",
            "(assoc deep-f (list (cons deep-g 1)))",
            "(while t (signature (car many)))",
            "(regex-replace* \"a\" \"a\" unclosed)",
            "(describe many)",
            "(describe 'many)",
            "(see-source 'show-many t)",
            "(see-source 'show-nest t)",
            #[cfg(feature = "concurrency")]
            "(channel-send (make-channel) many)",
            "(os-random-bytes* 1000000000)",
        ] {
            let start = Instant::now();
            let out = eval_line(&format!("(with-fuel 20000 {form})"), &env);
            let took = start.elapsed();
            assert!(took < Duration::from_secs(1), "{form} took {took:?}");
            let stopped = out.contains("fuel exhausted") || out.starts_with("Error");
            assert!(stopped, "{form}: {}", &out[..out.len().min(80)]);
        }
    });
}

/// Under a budget the template is expanded piece by piece.
#[test]
fn metered_replacement_gives_the_same_text() {
    with_large_stack(|| {
        let env = world();
        for template in [
            "$0",
            "<$2$1>",
            "${1}x$$${2}",
            "$1a ${1}a",
            "${1",
            "$",
            "$$1",
            "${a$1}b",
            "é$1é",
            "${x} $y${",
        ] {
            for op in ["regex-replace*", "regex-replace-all*"] {
                let form = format!("({op} \"(a)(?P<x>b)\" \"xabyabé\" \"{template}\")");
                assert_eq!(
                    eval_line(&format!("(with-fuel 1000 {form})"), &env),
                    eval_line(&form, &env),
                    "{form}"
                );
            }
        }
    });
}

/// `sort` is a stable merge sort whose comparisons are part of the language.
#[test]
fn sort_compares_in_the_specified_order() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        let sorted = eval_line(
            "(let ((seen nil)) \
               (list (sort '(3 1 2 1) (lambda (a b) (setq seen (cons (list a b) seen)) (< a b))) \
                     (reverse seen)))",
            &env,
        );
        // (3 1), then (2 1), then the merge of (1 3) with (1 2).
        assert_eq!(sorted, "((1 1 2 3) ((1 3) (1 2) (1 1) (1 3) (2 3)))");
        assert_eq!(
            eval_line(
                "(sort '((1 . a) (0 . b) (1 . c) (0 . d)) (lambda (x y) (< (car x) (car y))))",
                &env
            ),
            "((0 . B) (0 . D) (1 . A) (1 . C))"
        );
    });
}

/// `keys` and `plist` follow the order of insertion, whatever the hashes are.
#[test]
fn keys_and_plist_list_entries_in_the_order_they_were_added() {
    with_large_stack(|| {
        let env = world();
        let numbers: Vec<String> = (0..60).map(|n| (n * 37 % 101).to_string()).collect();
        eval_line("(def h (make-hash-table))", &env);
        for n in &numbers {
            eval_line(&format!("(sethash h {n} 0)"), &env);
            eval_line(&format!("(putp 'fresh-symbol \"{n}\" 0)"), &env);
        }
        let keys = || eval_line("(keys h)", &env);
        assert_eq!(keys(), format!("({})", numbers.join(" ")));
        eval_line(&format!("(sethash h {} 1)", numbers[7]), &env);
        assert_eq!(keys(), format!("({})", numbers.join(" ")));
        eval_line(&format!("(remhash h {})", numbers[7]), &env);
        eval_line(&format!("(sethash h {} 1)", numbers[7]), &env);
        let mut moved = numbers.clone();
        let again = moved.remove(7);
        moved.push(again);
        assert_eq!(keys(), format!("({})", moved.join(" ")));

        let pairs: Vec<String> = numbers.iter().map(|n| format!("\"{n}\" 0")).collect();
        assert_eq!(
            eval_line("(plist 'fresh-symbol)", &env),
            format!("({})", pairs.join(" "))
        );
        assert_eq!(
            eval_line(
                "(let ((names (mapcar #'princ-to-string (keys (current-environment)))))
                   (equal names (sort names #'string<)))",
                &env
            ),
            "T"
        );
    });
}

/// A lookup pays for each made environment it passes, in the tree-walker, in
/// compiled code and for `setq`; the one that holds the binding is not passed.
#[test]
fn a_lookup_pays_for_the_made_environments_it_passes() {
    with_large_stack(|| {
        let env = world();
        for setup in [
            "(def g 1)",
            "(def e0 (the-environment))",
            "(def e1 (make-environment (the-environment)))",
            "(eval '(def in-e1 5) e1)",
            "(def e2 (make-environment e1))",
            "(def e3 (make-environment e2))",
            "(def compiled (eval '(lambda (own) (setq g own) g) e3))",
            "(def plain (lambda (own) (setq g own) g))",
            "(def bare (make-environment))",
            "(eval '(def z 1) bare)",
        ] {
            let out = eval_line(setup, &env);
            assert!(!out.starts_with("Error"), "{setup}: {out}");
        }
        let spent = |src: &str| {
            let form = reader::read(src, &env).expect(src);
            set_kernel_fuel(Some(BUDGET));
            let result = eval(&form, &env);
            let left = kernel_fuel_remaining().expect("still armed");
            set_kernel_fuel(None);
            result.unwrap_or_else(|e| panic!("{src}: {e:?}"));
            BUDGET - left
        };
        let here = spent("(eval 'g e0)");
        assert_eq!(spent("(eval 'g e1)"), here + 1);
        assert_eq!(spent("(eval 'g e3)"), here + 3);
        assert_eq!(spent("(eval 'in-e1 e3)"), here + 2);
        assert_eq!(spent("(eval 'in-e1 e1)"), here);
        assert_eq!(spent("(eval 'z bare)"), here);
        // SETQ and the read of G pass three each; OWN passes none.
        assert_eq!(spent("(compiled 2)"), spent("(plain 2)") + 6);
        // A LET* init that reads or sets a name the same LET* binds later
        // searches outward, and pays like any other search.
        for init in ["in-e1", "(setq in-e1 5)"] {
            let cost = |later: &str| {
                spent(&format!(
                    "(eval '((lambda () (let* ((a {init}) ({later} 1)) a))) e3)"
                ))
            };
            assert_eq!(cost("in-e1"), cost("other"), "{init}");
        }
        assert_eq!(
            spent("(eval '(setq g 1) e3)"),
            spent("(eval '(setq g 1) e2)") + 1
        );
    });
}

/// `n` parts that a form never reaches.
fn unreached(n: usize) -> String {
    (0..n).map(|i| format!("(+ {i} x) ")).collect()
}

/// Running a form again takes no time for the parts it does not reach
/// (docs/fuel.md F10): it neither splits the form nor compiles it again.
#[test]
fn unreached_parts_take_no_time_when_a_form_runs_again() {
    with_large_stack(|| {
        const PARTS: usize = 20_000;
        const ROUNDS: usize = 5_000;
        let u = unreached(PARTS);
        let bindings: String = (0..PARTS).map(|i| format!("(v{i} {i}) ")).collect();
        for form in [
            format!("(or t {u})"),
            format!("(and nil {u})"),
            format!("(catch 'a (throw 'a 1) {u})"),
            format!("(block b (return-from b 1) {u})"),
            format!("(prog (y) (return 1) {u})"),
            format!("(catch 'a (progn (throw 'a 1) {u}))"),
            format!("(catch 'a (let ((y 1)) (throw 'a 1) {u}))"),
            format!("(catch 'a (let ((*dd* (throw 'a 1)) {bindings}) 1))"),
            format!("(catch 'a (let* ((*dd* (throw 'a 1)) {bindings}) 1))"),
            format!("(while nil {u})"),
            format!("(for (j 0 -1) {u})"),
            format!("(case 1 (1 2) (2 {u}))"),
            format!("(handler-case 1 (error (e) {u}))"),
            format!("(lambda () {u})"),
            format!("(label f (lambda () {u}))"),
            format!("(macro (a) {u})"),
            format!("(fexpr (a) {u})"),
            format!("(vau (a e) {u})"),
            format!("(defmacro mm (a) (list {u}))"),
            format!("(defun ff (a) {u})"),
            // One malformed binding of many elements.
            format!("(handler-case (let (({u})) 1) (error (e) 1))"),
            format!("(handler-case (let* (({u})) 1) (error (e) 1))"),
            format!("(handler-case (define (({u}))) (error (e) 1))"),
        ] {
            let env = Environment::with_stdlib();
            eval_line("(defdynamic *dd* 1)", &env);
            // A top-level form is new code, but it runs all the same.
            set_kernel_fuel(Some(BUDGET));
            let once = eval_line(&format!("(let ((x 0)) {form})"), &env);
            set_kernel_fuel(None);
            let lp = format!(
                "(defun lp () (let ((i 0) (x 0))
                   (while (< i {ROUNDS}) (progn {form} (setq i (+ i 1))))))"
            );
            eval_line(&lp, &env);
            let start = Instant::now();
            set_kernel_fuel(Some(BUDGET));
            let out = eval_line("(lp)", &env);
            set_kernel_fuel(None);
            let took = start.elapsed();
            let name: String = form.chars().take(30).collect();
            assert!(
                !once.contains("Error") && out == "()",
                "{name}: {once} {out}"
            );
            // Copying the parts takes 0.5 s or more, and compiling them longer.
            assert!(took < Duration::from_millis(200), "{name}: {took:?}");
        }
    });
}

#[test]
fn names_bound_without_a_value_cost_a_unit_for_each_eight() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        let names = |n: usize| (0..n).map(|i| format!("p{i} ")).collect::<String>();
        let run = |form: &str| {
            eval_line(&format!("(defun g () {form})"), &env);
            set_kernel_fuel(Some(BUDGET));
            eval_line("(g)", &env);
            let left = kernel_fuel_remaining().expect("still armed");
            set_kernel_fuel(None);
            BUDGET - left
        };
        for form in [
            "(lambda (NAMES) 1)",
            "(macro (NAMES) 1)",
            "(fexpr (NAMES) 1)",
            "(defmacro mm (NAMES) 1)",
            "(defexpr mm (NAMES) 1)",
            "(defun mm (NAMES) 1)",
            "(prog (NAMES) 1)",
        ] {
            let cost = |n: usize| run(&form.replace("NAMES", &names(n)));
            let base = cost(0);
            assert_eq!((cost(7), cost(8)), (base, base + 1), "{form}");
            assert_eq!(cost(803), base + 100, "{form}");
        }
    });
}

/// Whether a form is elaborated as a whole does not depend on the budget.
#[test]
fn a_budget_does_not_change_when_a_form_is_elaborated() {
    with_large_stack(|| {
        for budget in [None, Some(BUDGET)] {
            let env = Environment::with_stdlib();
            eval_line("(defdynamic *k* 1)", &env);
            eval_line("(defmacro inner () *k*)", &env);
            eval_line("(defun mk () (vau (o e) (inner)))", &env);
            set_kernel_fuel(budget);
            let run = |src: &str| eval_line(src, &env);
            // The declaration governs forms elaborated after it.
            run("(defun gu () *u*)");
            assert_eq!(
                run("(catch 'a (defdynamic *u* 1) (let ((*u* 2)) (gu)))"),
                "1"
            );
            assert_eq!(run("(catch 'a (let ((*u* 2)) (gu)))"), "2");
            // Compiled forms reject what the tree-walker rejects.
            for bad in ["(quote a b)", "(define ((x 1)) y)"] {
                assert!(run(&format!("(list 1 {bad})")).contains("Error"), "{bad}");
            }
            // The body of the vau is elaborated with MK.
            assert_eq!(run("((mk))"), "1");
            run("(setq *k* 2)");
            assert_eq!(run("((mk))"), "1");
            set_kernel_fuel(None);
        }
    });
}

/// Making an operative costs the same each time.
#[test]
fn an_operative_form_costs_the_same_each_time() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_line("(defmacro three () (list '+ 1 2))", &env);
        for form in [
            "(vau (o e) (three))",
            "(macro (a) (three))",
            "(fexpr (a) (three))",
        ] {
            eval_line(&format!("(defun mk () {form})"), &env);
            let cost = || {
                set_kernel_fuel(Some(BUDGET));
                eval_line("(mk)", &env);
                let left = kernel_fuel_remaining().expect("still armed");
                set_kernel_fuel(None);
                BUDGET - left
            };
            assert_eq!(cost(), cost(), "{form}");
        }
    });
}

/// The nesting of a form does not decide how much stack compiling it takes, and
/// a part beyond the compiler's limit runs when it is reached.
#[test]
fn a_deeply_nested_form_is_compiled_in_pieces() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_line(
            "(defun deep (n f) (prog () l (cond ((< 0 n) (setq f (list 'if t f nil)) (setq n (- n 1)) (go l))) (return f)))",
            &env,
        );
        eval_line("(defmacro two () 2)", &env);
        eval_line("(def dead (deep 1500000 1))", &env);
        for budget in [None, Some(BUDGET)] {
            set_kernel_fuel(budget);
            let out = [
                eval_line("(let ((x 40)) (eval (deep 50000 '(+ x (two)))))", &env),
                eval_line("(eval (list 'if nil dead 7))", &env),
            ];
            set_kernel_fuel(None);
            assert_eq!(out[1], "7");
            assert_eq!(out[0], "42");
        }
    });
}

/// The values of a quoted `DEFINE` are data that it evaluates, as `EVAL` does.
#[test]
fn a_quoted_define_pays_for_its_values() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_line(
            &format!(
                "(defun g () (define '((h (lambda (x) {})))))",
                unreached(1_000)
            ),
            &env,
        );
        set_kernel_fuel(Some(BUDGET));
        eval_line("(g)", &env);
        let left = kernel_fuel_remaining().expect("still armed");
        set_kernel_fuel(None);
        assert!(BUDGET - left > 1_000, "{}", BUDGET - left);
    });
}
