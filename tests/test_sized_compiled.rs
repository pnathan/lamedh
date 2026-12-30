//! Compiled code for integers of a declared width (issue #821): every
//! program runs in the interpreted edition (`(declare (no-compile))`), the
//! compiled `defun-typed` edition, the annotated `defun*` edition, and under
//! `with-fuel`, and all must agree on the value AND the `OVERFLOW` flag.
//!
//! One world per test function: a world for each of the thousands of
//! individual calls would take gigabytes.

use lamedh::environment::Environment;
use lamedh::sized::IntTy;
use lamedh::{Shared, eval_all, with_large_stack};

fn in_world(test: impl FnOnce(&World) + Send + 'static) {
    with_large_stack(move || test(&World(Environment::with_stdlib_fresh())));
}

struct World(Shared<Environment>);

impl World {
    fn run(&self, src: &str) -> String {
        match eval_all(src, &self.0) {
            Ok(vals) => lamedh::printer::print(vals.last().expect("a value")),
            Err(e) => format!("{e}").lines().next().unwrap_or("").to_string(),
        }
    }

    /// `body` gives the same printed result (and flag, when the body lists
    /// it) at top level, inside a `(declare (no-compile))` defun, and under
    /// `with-fuel`.
    fn agree(&self, body: &str) -> String {
        let first = self.run(body);
        for src in [
            format!("(defun $case () (declare (no-compile)) {body})\n($case)"),
            format!("(with-fuel 1000000 {body})"),
        ] {
            assert_eq!(self.run(&src), first, "{src}");
        }
        first
    }

    fn check(&self, body: &str, want: &str) {
        assert_eq!(self.agree(body), want, "{body}");
    }

    /// Runs each of `calls` with a clear `OVERFLOW` flag, asserts that all
    /// give the same outcome, and returns it: `(value flag)`, where the value
    /// of a call that signals an error is the class of the error.
    fn editions(&self, calls: &[String]) -> String {
        let runs: Vec<String> = calls
            .iter()
            .map(|call| {
                format!(
                    "(progn (clear-all-flags) \
                     (let ((r (handler-case {call} (error (e) (error-class e))))) \
                     (list r (flag-set-p 'overflow))))"
                )
            })
            .collect();
        let got: Vec<String> = runs.iter().map(|run| self.run(run)).collect();
        for (call, value) in calls.iter().zip(&got) {
            assert_eq!(value, &got[0], "{call} against {}", calls[0]);
        }
        got[0].clone()
    }

    /// The interpreted, compiled, `defun*` and metered editions of the current
    /// `$i`/`$c`/`$s` agree on the arguments `args`, which are not constants
    /// in the body, so that nothing folds.
    fn check_editions(&self, args: &str) -> String {
        self.editions(&[
            format!("($i {args})"),
            format!("($c {args})"),
            format!("($s {args})"),
            format!("(with-fuel 1000000 ($c {args}))"),
        ])
    }

    /// The four editions give `want` and leave the flag as `overflow` says.
    fn check_value(&self, x: &str, y: &str, want: &str, overflow: bool) {
        let flag = if overflow { "T" } else { "()" };
        let got = self.check_editions(&format!("{x} {y}"));
        assert_eq!(got, format!("({want} {flag})"), "{x} {y}");
    }

    /// Define the interpreted (`$i`), compiled (`$c`) and `defun*` (`$s`)
    /// editions of the binary operation `op` over `ty`, and assert the
    /// compiled one really is compiled.
    fn define_op(&self, ty: IntTy, op: &str, ret: &str) {
        let t = ty.suffix();
        self.run(&format!(
            "(defun $i (a b) (declare (no-compile)) ({op} a b))\n\
             (defun-typed ($c {ret}) ((a {t}) (b {t})) ({op} a b))\n\
             (defun* $s ((a {t}) (b {t})) {ret} ({op} a b))"
        ));
        assert_ne!(
            self.run("(compiled-p '$c)"),
            "()",
            "defun-typed edition of {op} over {t} is not compiled"
        );
        assert_ne!(
            self.run("(compiled-p '$s)"),
            "()",
            "defun* edition of {op} over {t} is not compiled"
        );
    }
}

/// The edge values of `ty` as literal strings: MIN, MAX, MIN+1, MAX-1, 0, 1
/// and -1 where in range.
fn edges(ty: IntTy) -> Vec<String> {
    let mut vs = vec![ty.min(), ty.max(), ty.min() + 1, ty.max() - 1, 0, 1];
    if ty.min() <= -1 {
        vs.push(-1);
    }
    vs.into_iter()
        .map(|v| format!("{v}{}", ty.suffix()))
        .collect()
}

/// The arithmetic table for one width: every ordered pair of edge values, zero
/// divisors included, through `+ - * / quotient remainder mod` and the six
/// comparisons, each in all four editions plus the flag.
fn table_for(ty: IntTy) {
    in_world(move |w| {
        for op in ["+", "-", "*", "/", "quotient", "remainder", "mod"] {
            w.define_op(ty, op, ty.suffix());
            for x in edges(ty) {
                for y in edges(ty) {
                    w.check_editions(&format!("{x} {y}"));
                }
            }
        }
        for op in ["=", "<", ">", "<=", ">=", "/="] {
            w.define_op(ty, op, "bool");
            for x in edges(ty) {
                for y in edges(ty) {
                    w.check_editions(&format!("{x} {y}"));
                }
            }
        }
    });
}

#[test]
fn table_s8() {
    table_for(IntTy::S8);
}

#[test]
fn table_u8() {
    table_for(IntTy::U8);
}

#[test]
fn table_s16() {
    table_for(IntTy::S16);
}

#[test]
fn table_u16() {
    table_for(IntTy::U16);
}

#[test]
fn table_s32() {
    table_for(IntTy::S32);
}

#[test]
fn table_u32() {
    table_for(IntTy::U32);
}

#[test]
fn table_u64() {
    table_for(IntTy::U64);
}

#[test]
fn spot_values_match_the_interpreter() {
    in_world(|w| {
        // 255u8 + 1u8 wraps to 0u8 and sets OVERFLOW, in every edition.
        w.define_op(IntTy::U8, "+", "u8");
        w.check_value("255u8", "1u8", "0u8", true);
        w.check_value("100u8", "100u8", "200u8", false);
        // s16 MIN / -1 wraps to MIN with the flag, as the interpreter does.
        w.define_op(IntTy::S16, "quotient", "s16");
        w.check_value("-32768s16", "-1s16", "-32768s16", true);
        // u64 MAX + 1 wraps to 0 with the flag; its unsigned comparison is by
        // value, not by sign.
        w.define_op(IntTy::U64, "+", "u64");
        w.check_value("18446744073709551615u64", "1u64", "0u64", true);
        w.define_op(IntTy::U64, "<", "bool");
        w.check_value("18446744073709551615u64", "0u64", "()", false);
        w.check_value("0u64", "18446744073709551615u64", "T", false);
        // u32 product that leaves int64 keeps the low bits and flags.
        w.define_op(IntTy::U32, "*", "u32");
        w.check_value("4294967295u32", "4294967295u32", "1u32", true);
        // Bitwise ops.
        for (op, want) in [("logand", "192u8"), ("logior", "248u8"), ("logxor", "56u8")] {
            w.define_op(IntTy::U8, op, "u8");
            w.check_value("240u8", "200u8", want, false);
        }
        // ash: left shift flags lost bits, right shift never does.
        w.run("(defun $i (a) (declare (no-compile)) (ash a 4))");
        w.run("(defun-typed ($c u8) ((a u8)) (ash a 4))");
        w.run("(defun* $s ((a u8)) u8 (ash a 4))");
        assert_eq!(w.check_editions("16u8"), "(0u8 T)"); // 256 wraps to 0, flag
        assert_eq!(w.check_editions("15u8"), "(240u8 ())");
        // Predicates and abs. (signum and lognot are refused: they are not
        // compiled even for int64 today.)
        w.check_error(
            "(defun-typed (sg s8) ((a s8)) (signum a))",
            "unknown function",
        );
        w.check_error(
            "(defun-typed (ln u8) ((a u8)) (lognot a))",
            "unknown function",
        );
        for op in ["zerop", "evenp", "oddp", "plusp", "minusp", "abs"] {
            let ret = if matches!(op, "zerop" | "evenp" | "oddp" | "plusp" | "minusp") {
                "bool"
            } else {
                "s8"
            };
            w.run(&format!(
                "(defun $i (a) (declare (no-compile)) ({op} a))\n\
                 (defun-typed ($c {ret}) ((a s8)) ({op} a))\n\
                 (defun* $s ((a s8)) {ret} ({op} a))"
            ));
            assert_ne!(w.run("(compiled-p '$c)"), "()", "{op} not compiled");
            for x in edges(IntTy::S8) {
                w.check_editions(&x);
            }
        }
    });
}

#[test]
fn wrap_loop_many_times() {
    in_world(|w| {
        // 10000 iterations of += 255u16 wrap many times (within the fuel
        // budget, which forces the interpreted edition); the flag and the
        // wrapped sum must agree in every edition.
        w.run("(defun $i () (declare (no-compile)) (let ((i 0u16) (s 0u16)) (while (< i 10000u16) (setq s (+ s 255u16)) (setq i (+ i 1u16))) s))");
        w.run("(defun-typed ($c u16) () (let ((i 0u16) (s 0u16)) (while (< i 10000u16) (setq s (+ s 255u16)) (setq i (+ i 1u16))) s))");
        w.run("(defun* $s () u16 (let ((i 0u16) (s 0u16)) (while (< i 10000u16) (setq s (+ s 255u16)) (setq i (+ i 1u16))) s))");
        assert_ne!(w.run("(compiled-p '$c)"), "()");
        // 10000 * 255 = 2550000 = 38 * 65536 + 59632.
        assert_eq!(w.check_editions(""), "(59632u16 T)");
    });
}

#[test]
fn refusals_of_the_mixing_and_boundary_rules() {
    in_world(|w| {
        // Rule 3: an int64 expression beside a sized operand does not unify —
        // `defun-typed` errors, a plain `defun` stays interpreted.
        w.check_error(
            "(defun-typed (f u8) ((a u8) (b int64)) (+ a b))",
            "operands disagree",
        );
        w.run("(defun f (x) (+ x (car (list 6))))");
        assert_eq!(w.run("(compiled-p 'f)"), "()");
        w.check("(f 100u8)", "106u8");
        // Two different widths do not unify.
        w.check_error(
            "(defun-typed (g u8) ((a u8) (b u16)) (+ a b))",
            "operands disagree",
        );
        // Sized beside float or char does not unify.
        w.check_error(
            "(defun-typed (h u8) ((a u8)) (+ a 1.5))",
            "operands disagree",
        );
        w.check_error(
            "(defun-typed (k u8) ((a u8)) (+ a #\\a))",
            "unsupported literal",
        );
        // An integer literal beside a sized operand takes its type; out of
        // range is a definition-time error.
        w.check_error(
            "(defun-typed (m u8) ((a u8)) (+ a 300))",
            "out of range for u8",
        );
        // Rule 5: a plain integer for a sized parameter does not fit — an
        // auto-compiled defun falls back to its closure, defun-typed and
        // defun* report the type error, also under with-fuel.
        w.run("(defun auto (a) (+ 1u8 a))");
        assert_ne!(w.run("(compiled-p 'auto)"), "()");
        w.check("(auto 200)", "201u8");
        w.check("(auto 200u8)", "201u8");
        w.run("(defun-typed (strict u8) ((a u8)) (+ a 1u8))");
        w.check_error_class(
            "(strict 200)",
            "TYPE-ERROR",
            "expected u8 argument, got 200",
        );
        w.check_error_class(
            "(with-fuel 1000000 (strict 200))",
            "TYPE-ERROR",
            "expected u8 argument",
        );
        w.check("(with-fuel 1000000 (strict 200u8))", "201u8");
        // A sized value for an int64, float64 or char parameter does not fit
        // either. (A bool parameter takes any value by truthiness, so there
        // is no mismatch to report there.)
        w.run("(defun-typed (p64 int64) ((a int64)) a)");
        w.check_error_class("(p64 5u8)", "TYPE-ERROR", "expected int64 argument");
        w.run("(defun-typed (pf float64) ((a float64)) a)");
        w.check_error_class("(pf 5u8)", "TYPE-ERROR", "expected float64 argument");
        w.run("(defun-typed (pc char) ((a char)) a)");
        w.check_error_class("(pc 5u8)", "TYPE-ERROR", "expected char argument");
        // `(array u8)` is an array of the integer type u8 now (breaking
        // change of #821); `(array char)` keeps the old meaning.
        w.run("(defun-typed (arru (array u8)) ((a (array u8))) a)");
        w.check(
            "(see-type 'arru)",
            "(TYPED (-> ((ARRAY U8)) (ARRAY U8)) COMPILED)",
        );
        w.run("(defun-typed (arrc (array char)) ((a (array char))) a)");
        w.check(
            "(see-type 'arrc)",
            "(TYPED (-> ((ARRAY CHAR)) (ARRAY CHAR)) COMPILED)",
        );
    });
}

#[test]
fn conversion_edges() {
    in_world(|w| {
        // to-T / wrap-T / saturate-T from int64 at the range edges.
        for (name, vals) in [
            (
                "to-u8",
                vec![
                    ("255", "255u8", false),
                    ("256", "Error", true),
                    ("-1", "Error", true),
                ],
            ),
            (
                "wrap-u8",
                vec![
                    ("255", "255u8", false),
                    ("256", "0u8", false),
                    ("-1", "255u8", false),
                    ("300", "44u8", false),
                ],
            ),
            (
                "saturate-u8",
                vec![
                    ("255", "255u8", false),
                    ("256", "255u8", false),
                    ("-1", "0u8", false),
                    ("300", "255u8", false),
                ],
            ),
        ] {
            w.run(&format!(
                "(defun $i (x) (declare (no-compile)) ({name} x))\n\
                 (defun-typed ($c u8) ((x int64)) ({name} x))\n\
                 (defun* $s ((x int64)) u8 ({name} x))"
            ));
            assert_ne!(w.run("(compiled-p '$c)"), "()", "{name} not compiled");
            for (x, want, is_err) in vals {
                let call =
                    format!("(list ($i {x}) ($c {x}) ($s {x}) (with-fuel 1000000 ($c {x})))");
                let got = w.agree(&call);
                if is_err {
                    assert!(got.contains("Error"), "{name} {x}: {got}");
                    assert!(got.contains(want), "{name} {x}: {got}");
                } else {
                    assert_eq!(got, format!("({want} {want} {want} {want})"), "{name} {x}");
                }
            }
        }
        // The out-of-range to-T error names the value, as the interpreter's.
        w.run("(defun-typed (tt u8) ((x int64)) (to-u8 x))");
        w.check_error("(tt 300)", "TO-U8: 300 is out of range for U8");
        // Conversions from every sized source, including u64 (word = bits).
        w.run("(defun-typed (f1 s8) ((x u8)) (to-s8 x))");
        w.check_error("(f1 200u8)", "TO-S8: 200 is out of range for S8");
        w.check("(f1 127u8)", "127s8");
        w.run("(defun-typed (f2 s8) ((x u8)) (wrap-s8 x))");
        w.check("(f2 200u8)", "-56s8");
        w.run("(defun-typed (f3 u8) ((x u64)) (wrap-u8 x))");
        w.check("(f3 18446744073709551615u64)", "255u8");
        w.run("(defun-typed (f4 u8) ((x u64)) (to-u8 x))");
        w.check_error("(f4 300u64)", "TO-U8: 300 is out of range");
        w.run("(defun-typed (f5 u64) ((x s8)) (saturate-u64 x))");
        w.check("(f5 -1s8)", "0u64");
        w.run("(defun-typed (f6 u64) ((x s8)) (to-u64 x))");
        w.check_error("(f6 -1s8)", "out of range for U64");
        w.run("(defun-typed (f7 int64) ((x u8)) (to-s64 x))");
        w.check("(f7 200u8)", "200");
        // float / float32 of a sized value.
        w.run("(defun-typed (g1 float64) ((x u32)) (float x))");
        w.check("(g1 4294967295u32)", "4294967295.0");
        w.run("(defun-typed (g2 float32) ((x u64)) (float32 x))");
        w.check("(g2 18446744073709551615u64)", "18446744000000000000.0f0");
        w.run("(defun-typed (g3 float64) ((x s8)) (float x))");
        w.check("(g3 -128s8)", "-128.0");
    });
}

/// A `$f` with the one typed parameter `params` compiles, and it and its
/// interpreted edition both give `want` for `call`.
fn both(w: &World, params: &str, body: &str, call: &str, want: &str) {
    let name = params[1..].split(' ').next().expect("a name");
    w.run(&format!("(defun* $f ({params}) {body})"));
    assert_ne!(w.run("(compiled-p '$f)"), "()", "{body} did not compile");
    assert_eq!(w.run(call), want, "compiled {body}");
    w.run(&format!(
        "(defun $f ({name}) (declare (no-compile)) {body})"
    ));
    assert_eq!(w.run(call), want, "interpreted {body}");
}

#[test]
fn a_plain_literal_takes_the_type_of_the_operand_beside_it() {
    in_world(|w| {
        for (body, want) in [
            ("(+ a 1)", "201u8"),
            ("(+ 1 2 a)", "203u8"),
            ("(- 255 a)", "55u8"),
            ("(remainder a 7)", "4u8"),
            ("(max a 8)", "200u8"),
            ("(max 1 2 a)", "200u8"),
            ("(min a 8)", "8u8"),
            ("(if (< a 10) a ($f (- a 10)))", "0u8"),
        ] {
            both(w, "(a u8)", body, "($f 200u8)", want);
        }
        // The same for floats, with several literals before the operand.
        both(w, "(a float64)", "(+ a 1)", "($f 1.5)", "2.5");
        both(w, "(a float64)", "(+ 1 2 a)", "($f 1.5)", "4.5");
        for body in ["(max a 256)", "(max 300 a)", "(+ a 256)", "(+ 1 300 a)"] {
            let e = w.run(&format!("(defun-typed ($g u8) ((a u8)) {body})"));
            assert!(e.contains("out of range for u8"), "{body}: {e}");
        }
    });
}

/// The first argument of a bit operation is checked like the others: its word
/// must not be read as the width that a later argument gives.
#[test]
fn a_bit_operation_checks_its_first_argument() {
    in_world(|w| {
        for (params, body) in [
            ("(a int64)", "(logand a 5u8)"),
            ("(a u64)", "(logior a 5u8)"),
            ("(a s8)", "(logxor a 5u8)"),
            ("(a float64)", "(logand a 5u8 6u8)"),
            ("(a u8)", "(logand (< a 3) a)"),
            ("(a char)", "(logior a 5u8)"),
        ] {
            let e = w.run(&format!("(defun-typed ($g u8) ({params}) {body})"));
            assert!(e.contains("argument must be"), "{body}: {e}");
        }
        let e = w.run("(defun-typed ($g u8) ((a u8)) (logand 300 a))");
        assert!(e.contains("out of range for u8"), "{e}");
        // An unannotated first argument takes the width.
        w.run("(defun $g (a b) (logand a (logior b 1u8)))");
        assert_eq!(w.run("(cadr (see-type '$g))"), "(-> (U8 U8) U8)");
    });
}

/// `case` compares with `eql`, under which `4u8` is not `4` and `4.0` is not.
#[test]
fn case_keys_match_only_a_key_of_their_own_type() {
    in_world(|w| {
        let body = "(case a ((4u8 5u8) 1) (6u8 2) (t 0))";
        both(
            w,
            "(a u8)",
            body,
            "(list ($f 4u8) ($f 5u8) ($f 6u8) ($f 7u8))",
            "(1 1 2 0)",
        );
        w.run("(defun $k (a) (case a (4 1) (t 0)))");
        assert_ne!(w.run("(compiled-p '$k)"), "()");
        assert_eq!(w.run("(list ($k 4) ($k 4u8) ($k 4.0))"), "(1 0 0)");
        for ty in ["u8", "float64"] {
            let e = w.run(&format!(
                "(defun-typed ($g int64) ((a {ty})) (case a (4 1) (t 0)))"
            ));
            assert!(e.contains("declared Int64"), "{ty}: {e}");
        }
        let e = w.run("(defun-typed ($g int64) ((a u8)) (case a (4u8 1) (4 2) (t 0)))");
        assert!(e.contains("keys of different types"), "{e}");
    });
}

/// The caller sees what compiled code stores in its array.
#[test]
fn stores_in_an_array_of_sized_integers_reach_the_caller() {
    in_world(|w| {
        for (ty, v, want) in [
            ("s8", "-128", "(-128s8 #(-128s8 1s8))"),
            ("u16", "65535", "(1u16 #(1u16 1u16))"),
            ("u32", "7", "(4294967289u32 #(4294967289u32 1u32))"),
            (
                "u64",
                "1",
                "(18446744073709551615u64 #(18446744073709551615u64 1u64))",
            ),
        ] {
            both(
                w,
                &format!("(a (array {ty}))"),
                "(progn (aset a 0 (- (aref a 0))) (aref a 0))",
                &format!(
                    "(let ((v (make-array 2))) (aset v 0 {v}{ty}) (aset v 1 1{ty}) (list ($f v) v))"
                ),
                want,
            );
        }
        // With no annotation at all.
        w.run("(defun $g (v) (progn (aset v 0 (+ 1u16 (aref v 0))) (aref v 0)))");
        assert_ne!(w.run("(compiled-p '$g)"), "()");
        assert_eq!(
            w.run("(let ((v (make-array 1))) (aset v 0 8u16) (list ($g v) v))"),
            "(9u16 #(9u16))"
        );
    });
}

/// Verdicts of functions that run on sized (and float) values.
#[test]
fn verdicts_of_numeric_functions() {
    in_world(|w| {
        for (body, want) in [
            ("(abs (* a 1s8))", "(CHECKED (-> (S8) (LIST S8)))"),
            ("(abs (* a 1.5))", "(CHECKED (-> (FLOAT64) (LIST FLOAT64)))"),
            ("(evenp (* a 1s8))", "(CHECKED (-> (S8) (LIST BOOL)))"),
            ("(zerop (* a 1u64))", "(CHECKED (-> (U64) (LIST BOOL)))"),
            ("(max (* a 1s8) 3)", "(CHECKED (-> (S8) (LIST S8)))"),
            ("(min 3 4 (* a 1u64))", "(CHECKED (-> (U64) (LIST U64)))"),
        ] {
            w.run(&format!("(defun $v (a) (list {body}))"));
            assert_eq!(w.run("(see-type '$v)"), want, "{body}");
        }
    });
}

#[test]
fn declared_signatures_take_the_new_type_words() {
    in_world(|w| {
        w.run("(declare-type! '$d '(-> (u8 (array u8) (list s16) (array u32)) u64))");
        assert_eq!(
            w.run("(see-type '$d)"),
            "(DECLARED (-> (U8 (ARRAY U8) (LIST S16) (ARRAY U32)) U64))"
        );
    });
}

#[test]
fn see_type_of_ten_functions() {
    in_world(|w| {
        for (form, want) in [
            (
                "(defun-typed (f1 u8) ((a u8) (b u8)) (+ a b))",
                "(TYPED (-> (U8 U8) U8) COMPILED)",
            ),
            (
                "(defun-typed (f2 s16) ((a s16)) (1- a))",
                "(TYPED (-> (S16) S16) COMPILED)",
            ),
            (
                "(defun-typed (f3 u64) ((a u64) (b u64)) (mod a b))",
                "(TYPED (-> (U64 U64) U64) COMPILED)",
            ),
            (
                "(defun-typed (f4 bool) ((a u32) (b u32)) (< a b))",
                "(TYPED (-> (U32 U32) BOOL) COMPILED)",
            ),
            (
                "(defun-typed (f5 u16) ((a u16) (b u16)) (logand a b))",
                "(TYPED (-> (U16 U16) U16) COMPILED)",
            ),
            (
                "(defun-typed (f6 s32) ((a s32)) (ash a 3))",
                "(TYPED (-> (S32) S32) COMPILED)",
            ),
            (
                "(defun-typed (f7 u16) ((a u8)) (to-u16 a))",
                "(TYPED (-> (U8) U16) COMPILED)",
            ),
            (
                "(defun-typed (f8 float64) ((a u8)) (float a))",
                "(TYPED (-> (U8) FLOAT64) COMPILED)",
            ),
            (
                "(defun-typed (f9 bool) ((a s8)) (oddp a))",
                "(TYPED (-> (S8) BOOL) COMPILED)",
            ),
            (
                "(defun-typed (f10 u64) ((a u64)) (abs a))",
                "(TYPED (-> (U64) U64) COMPILED)",
            ),
        ] {
            w.run(form);
            let name = form.split_whitespace().nth(1).unwrap();
            let name = name.trim_start_matches('(');
            w.check(&format!("(see-type '{name})"), want);
            w.check(&format!("(if (compiled-p '{name}) t nil)"), "T");
        }
    });
}

/// `body` signals an error whose printed message contains `part`. The
/// definition-time errors of `defun-typed` carry no `error-class`, so the
/// class is only asserted where the kernel sets one (call-time argument
/// mismatches are TYPE-ERROR).
impl World {
    fn check_error(&self, body: &str, part: &str) {
        let message = self.agree(body);
        assert!(
            message.starts_with("Error") && (part.is_empty() || message.contains(part)),
            "{body}: {message} lacks {part}"
        );
    }

    fn check_error_class(&self, body: &str, class: &str, part: &str) {
        self.check(
            &format!("(handler-case {body} (error (e) (error-class e)))"),
            class,
        );
        self.check_error(body, part);
    }
}

/// Function bodies over `a` and `b`: well typed, ill typed and undecided.
const VERDICT_BODIES: &[&str] = &[
    "(+ a 1u8)",
    "(+ a 300)",
    "(+ a 1u8 300)",
    "(+ 1 2 a 3s16)",
    "(+ 1u8 2u16)",
    "(+ a b 7u64)",
    "(- a)",
    "(- (* a 1s8))",
    "(- 3 a 1s8)",
    "(* a 2.0 1u8)",
    "(/ a 2u8)",
    "(quotient a 3s32)",
    "(mod a 7u8)",
    "(remainder 100 (* a 1u32))",
    "(mod a 1.5)",
    "(1+ (* a 1u16))",
    "(sub1 (* a 1u64))",
    "(= a 4u8)",
    "(< a 300)",
    "(< (* a 1u8) 300)",
    "(>= 1u8 a b)",
    "(= a 1.0 2u8)",
    "(logand a 15u8)",
    "(logand (mod a 2) 15u8)",
    "(logand 1.5 a 15u8)",
    "(logior a 300 1u8)",
    "(logxor a b)",
    "(logand)",
    "(ash (* a 1u8) 3)",
    "(ash (* a 1u8) 70)",
    "(ash (* a 1u8) b)",
    "(ash a 2u8)",
    "(abs (* a 1s8))",
    "(abs a)",
    "(abs (* a 1.5))",
    "(max a 3u8)",
    "(max a 3u8 300)",
    "(min 1 2 (* a 1s16))",
    "(max (* a 1u8) (* b 1s8))",
    "(zerop (* a 1u8))",
    "(evenp (* a 1u64))",
    "(oddp a)",
    "(plusp (* a 1s8))",
    "(zerop 1.5)",
    "(to-u8 a)",
    "(to-u8 (+ a 1))",
    "(wrap-s8 (* a 1u64))",
    "(saturate-s64 (* a 1s8))",
    "(to-u8 1.5)",
    "(to-u8 (> a 1))",
    "(float (* a 1u8))",
    "(float32 (* a 1u64))",
    "(if (< a 1) 1u8 2u8)",
    "(if (< a 1) 1u8 2u16)",
    "(if (< a 1) 1u8 2)",
    "(list 1u8 2u8)",
    "(list a (* b 1s8))",
    "(cons 1u8 (list 2u16))",
    "(case a (4u8 1) (t 0))",
    "(case (* a 1u8) (4 1) (t 0))",
    "(case a (4 1) (5u8 2) (t 0))",
    "(case (* a 1.5) (4 1) (t 0))",
    "(let ((c 5u8)) (+ a c))",
    "(let-typed ((c u8 (to-u8 (+ a 1)))) (* c c))",
    "(let-typed ((c u8 5)) c)",
    "(let-typed ((c s64 5)) c)",
    "(let-typed ((v (array u16) a)) (aref v 0))",
    "(let-typed ((v (array u8) a)) (aref v 0))",
    "(aset a 0 (+ 1u16 (aref a 0)))",
    "(funcall (lambda (x) (+ x 1u8)) a)",
    "(mapcar (lambda (x) (+ x 1u8)) a)",
    "(while (< a 10u8) (setq a (+ a 1u8)))",
    "(gcd (* a 1u8) 3)",
    "(sqrt (* a 1u8))",
];

/// The checker in Lisp (lib/46) gives the native checker's verdict, and its
/// codegen mode accepts exactly the functions that the kernel compiles.
#[test]
fn both_checkers_agree_on_sized_integers() {
    in_world(|w| {
        let kind = |v: &str| v.split([' ', ')']).next().unwrap_or("").to_string();
        let mut seen = std::collections::BTreeMap::new();
        for body in VERDICT_BODIES {
            w.run(&format!("(defun $v (a b) (declare (no-compile)) {body})"));
            let native = w.run("(see-type '$v)");
            let lisp = w.run("(hm-see-type '$v)");
            *seen.entry(kind(&native)).or_insert(0) += 1;
            if kind(&native) == "(TYPE-ERROR" {
                assert_eq!(
                    kind(&lisp),
                    "(TYPE-ERROR",
                    "{body}: {native} against {lisp}"
                );
            } else {
                assert_eq!(lisp, native, "{body}");
            }
            let gate = w.run("(hm-compile-verdict '$v)");
            // With `b` unused its type is open, so only `a` is a parameter.
            w.run(&format!("(defun $w (a b) {body})"));
            if w.run("(compiled-p '$w)") == "()" {
                assert_ne!(kind(&gate), "(COMPILEABLE", "{body}: {gate}");
            } else {
                assert_eq!(
                    w.run("(cadr (see-type '$w))"),
                    w.run("(cadr (hm-compile-verdict '$v))"),
                    "{body}: {gate}"
                );
            }
        }
        assert!(
            seen["(CHECKED"] >= 35 && seen["(TYPE-ERROR"] >= 15,
            "{seen:?}"
        );
    });
}

/// Checking and compiling an operand once, not twice at each level: these took
/// minutes when nested calls were elaborated twice.
#[test]
fn nested_numeric_calls_compile_in_linear_time() {
    in_world(|w| {
        let nest = |open: &str, close: &str| format!("{}x{}", open.repeat(60), close.repeat(60));
        for (body, want) in [
            (nest("(abs ", ")"), "3"),
            (nest("(if (zerop ", ") 1 2)"), "2"),
            (nest("(if (evenp ", ") 1 2)"), "2"),
        ] {
            w.run(&format!("(defun $n (x) {body})"));
            assert_ne!(w.run("(compiled-p '$n)"), "()", "{body}");
            let got = w.run("($n -3)");
            assert!(got == want || got == "1", "{body}: {got}");
            w.run(&format!("(defun $m (x) (declare (no-compile)) {body})"));
            assert_eq!(w.run("($m -3)"), got, "{body}");
            assert_eq!(w.run("(hm-see-type '$m)"), "(CHECKED (-> (INT64) INT64))");
        }
    });
}

/// A call of a sized function through a record, a variant and an island.
#[test]
fn records_variants_and_islands_of_sized_integers() {
    in_world(|w| {
        w.run("(defrecord rec (x u8) (y s64) (z (array u8)))");
        assert_eq!(
            w.run("(see-type 'make-rec)"),
            "(TYPED (-> (U8 INT64 (ARRAY U8)) REC) COMPILED)"
        );
        assert_eq!(
            w.run("(rec-x (make-rec 7u8 1 (list->array (list 97u8 98u8))))"),
            "7u8"
        );
        // A string no longer fits an `(array u8)` field (it is not
        // `(array char)`); a plain integer for the u8 field does not either.
        let e = w.run("(make-rec 7u8 1 \"ab\")");
        assert!(e.contains("expected array"), "{e}");
        let e = w.run("(make-rec 7 1 (list->array (list 97u8 98u8)))");
        assert!(e.contains("expected u8 argument"), "{e}");
        w.run("(defvariant shape (disc (r u16)) (box (s u8)))");
        w.run("(defun $size (x) (variant-case x (disc (r) (to-u32 r)) (box (s) (to-u32 s))))");
        for see in ["see-type", "hm-see-type"] {
            assert_eq!(
                w.run(&format!("({see} '$size)")),
                "(CHECKED (-> (SHAPE) U32))"
            );
        }
        w.run("(defun $i1 (a) (+ a 1u8))");
        w.run("(defun $i2 (a) (declare (no-compile)) (* 2 ($i1 a)))");
        w.run("(defun $i3 (a) (declare (no-compile)) (wrap-s16 (* 3000 (to-s32 ($i2 (to-u8 (+ a 0)))))))");
        let installed = w.run("(island-install! (typed-island '($i1 $i2 $i3)))");
        assert_eq!(installed.matches("AGREE").count(), 3, "{installed}");
        assert!(!installed.contains("DISAGREE"), "{installed}");
        assert_eq!(w.run("($i3 100)"), "16176s16");
        assert_eq!(w.run("($i2 200u8)"), "146u8");
    });
}
