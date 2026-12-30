//! Integers of a declared width (issue #821): literals, conversions,
//! arithmetic with the `OVERFLOW` flag, comparison, equality and the places
//! that tell types apart. Every program runs five ways: at top level, in a
//! compiled `defun`, in a `defun` that is not compiled, under `with-fuel`, and
//! as an argument of a function compiled for `int64`. All must agree.

use lamedh::environment::Environment;
use lamedh::sized::{IntConvTarget, IntTy};
use lamedh::{LispVal, Shared, eval_all, eval_line, with_large_stack};

/// Run `test` with one fresh world. The programs of a test share it: a world
/// for each of some thousand programs takes gigabytes. It is not a copy of the
/// thread's prototype, because compiled library functions of a copy set the
/// flags of the prototype (#1142).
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

    /// The result of `body`, the same in every way of running it.
    fn agree(&self, body: &str) -> String {
        let first = self.run(body);
        for src in [
            format!("(defun $case () {body})\n($case)"),
            format!("(defun $case () (declare (no-compile)) {body})\n($case)"),
            format!("(with-fuel 1000000 {body})"),
            format!("(funcall (lambda ($thunk) (funcall $thunk)) (lambda () {body}))"),
        ] {
            assert_eq!(self.run(&src), first, "{src}");
        }
        first
    }

    fn check(&self, body: &str, want: &str) {
        assert_eq!(self.agree(body), want, "{body}");
    }

    /// `body` gives `want`, and sets `OVERFLOW` or leaves it clear.
    fn check_flag(&self, body: &str, want: &str, overflow: bool) {
        let flag = if overflow { "T" } else { "()" };
        self.check(
            &format!(
                "(progn (clear-all-flags) (let ((r {body})) (list r (flag-set-p 'overflow))))"
            ),
            &format!("({want} {flag})"),
        );
    }

    /// `body` signals an error of `class` whose message contains `part`.
    fn check_error(&self, body: &str, class: &str, part: &str) {
        self.check(
            &format!("(handler-case {body} (error (e) (error-class e)))"),
            class,
        );
        let message = self.agree(body);
        assert!(
            message.starts_with("Error") && message.contains(part),
            "{body}: {message} lacks {part}"
        );
    }
}

/// `v` wrapped to `ty` by arithmetic, not by the shifts and casts under test.
fn wrapped(ty: IntTy, v: i128) -> i128 {
    let modulus = 1i128 << ty.bits();
    let low = v.rem_euclid(modulus);
    if low > ty.max() { low - modulus } else { low }
}

fn literal(ty: IntTy, v: i128) -> String {
    format!("{v}{}", ty.suffix())
}

/// The edges of `ty`, one step beyond them, and small numbers.
fn edges(ty: IntTy) -> Vec<i128> {
    vec![
        ty.min() - 1,
        ty.min(),
        ty.min() + 1,
        -1,
        0,
        1,
        2,
        ty.max() - 1,
        ty.max(),
        ty.max() + 1,
    ]
}

/// The exact result of `(op a b)`; `None` for a division by zero.
fn exact(op: &str, a: i128, b: i128) -> Option<i128> {
    // The largest u64 products exceed i128; their low bits are exact modulo
    // 2^64, and any value above u64::MAX tells that they do not fit.
    match op {
        "+" => Some(a + b),
        "-" => Some(a - b),
        "*" => Some(a.checked_mul(b).unwrap_or_else(|| {
            (1 << 100) + ((a as u128 % (1 << 64)).wrapping_mul(b as u128) % (1 << 64)) as i128
        })),
        "quotient" => a.checked_div(b),
        "remainder" => a.checked_rem(b),
        "mod" => a.checked_rem_euclid(b),
        _ => unreachable!(),
    }
}

fn arithmetic_table(ty: IntTy) {
    in_world(move |w| {
        for op in ["+", "-", "*", "quotient", "remainder", "mod"] {
            for a in edges(ty).into_iter().filter(|a| ty.contains(*a)) {
                for b in edges(ty) {
                    let sized_a = literal(ty, a);
                    // A sized operand on both sides, or a plain one in range.
                    let mut forms = vec![];
                    if ty.contains(b) {
                        forms.push(format!("({op} {sized_a} {})", literal(ty, b)));
                    }
                    if i64::try_from(b).is_ok() {
                        forms.push(format!("({op} {sized_a} {b})"));
                    }
                    for form in forms {
                        if !ty.contains(b) {
                            w.check_error(&form, "RANGE-ERROR", "out of range for");
                        } else if let Some(r) = exact(op, a, b) {
                            let want = literal(ty, wrapped(ty, r));
                            w.check_flag(&form, &want, !ty.contains(r));
                        } else {
                            w.check_error(&form, "ARITHMETIC-ERROR", "Division by zero");
                        }
                    }
                }
            }
        }
    });
}

macro_rules! arithmetic_tables {
    ($($name:ident $ty:ident)*) => {$(
        #[test]
        fn $name() {
            arithmetic_table(IntTy::$ty);
        }
    )*};
}

arithmetic_tables! {
    arithmetic_s8 S8
    arithmetic_u8 U8
    arithmetic_s16 S16
    arithmetic_u16 U16
    arithmetic_s32 S32
    arithmetic_u32 U32
    arithmetic_u64 U64
}

#[test]
fn several_operands_wrap_at_every_step() {
    in_world(|w| {
        // All operands count after an overflow, and it stays recorded.
        w.check_flag(
            "(* 18446744073709551615u64 18446744073709551615u64 3)",
            "3u64",
            true,
        );
        w.check_flag("(+ 200u8 100 1)", "45u8", true);
        w.check_flag("(+ 100s8 100s8 -100)", "100s8", true);
        w.check_flag("(- 200u8 201 1)", "254u8", true);
        w.check_flag("(* 16u8 16 3)", "0u8", true);
        w.check_flag("(+ 1u8 2 3)", "6u8", false);
        w.check_flag("(+ 5u8)", "5u8", false);
        // Whether it is an error does not depend on the order.
        w.check_flag("(+ 200 100 1u8)", "45u8", true);
        for form in ["(+ 200 300 1u8)", "(+ 1u8 200 300)", "(+ 300 1u8 200)"] {
            w.check_error(
                form,
                "RANGE-ERROR",
                "+: 300 is out of range for U8 (0..=255)",
            );
        }
    });
}

#[test]
fn one_operand_and_other_names() {
    in_world(|w| {
        for (form, want, overflow) in [
            ("(- 1u8)", "255u8", true),
            ("(- 0u8)", "0u8", false),
            ("(- -128s8)", "-128s8", true),
            ("(abs -128s8)", "-128s8", true),
            ("(abs -5s8)", "5s8", false),
            (
                "(abs 18446744073709551615u64)",
                "18446744073709551615u64",
                false,
            ),
            ("(1+ 255u8)", "0u8", true),
            ("(1- 0u8)", "255u8", true),
            ("(add1 18446744073709551615u64)", "0u64", true),
            ("(sub1 -32768s16)", "32767s16", true),
            ("(/ 7u8 2)", "3u8", false),
            ("(signum -5s8)", "-1s8", false),
            ("(max 1u8 200 3)", "200u8", false),
            ("(max 200 1u8 3)", "200u8", false),
            ("(min 300 200u16 5)", "5u16", false),
            ("(let ((x 255u8)) (incf x) x)", "0u8", true),
            ("(apply (function +) (list 1u8 2))", "3u8", false),
            ("(reduce (function +) (list 1u8 2u8 254u8))", "1u8", true),
            (
                "(float 18446744073709551615u64)",
                "18446744073709552000.0",
                false,
            ),
            ("(float32 5u8)", "5.0f0", false),
        ] {
            w.check_flag(form, want, overflow);
        }
        w.check_error("(max 1u8 300)", "RANGE-ERROR", "out of range for U8");
        // The other kinds of number are as before.
        w.check(
            "(list (max 1 2 3) (max 1.5 2) (min 2.5f0 7))",
            "(3 2.0 2.5f0)",
        );
    });
}

#[test]
fn literals_read_and_print() {
    in_world(|w| {
        for ty in IntTy::ALL {
            for v in edges(ty) {
                let src = literal(ty, v);
                if ty.contains(v) {
                    w.check(&src, &src);
                    w.check(&format!("(eq (read-from-string \"{src}\") {src})"), "T");
                    w.check(&format!("(string->number \"{src}\")"), &src);
                    w.check(&format!("(number->string {src})"), &format!("\"{src}\""));
                } else {
                    let message = w.run(&src);
                    let range = format!("{} ({}..={})", ty.name(), ty.min(), ty.max());
                    assert!(message.contains("parse error"), "{src}: {message}");
                    assert!(message.contains(&range), "{src}: {message}");
                    w.check(&format!("(string->number \"{src}\")"), "()");
                }
            }
        }
        // s64 is the plain integer.
        w.check("(eq 5s64 5)", "T");
        w.check("-9223372036854775808S64", "-9223372036854775808");
        w.check("5U8", "5u8");
        for bad in [
            "9223372036854775808s64",
            "99999999999999999999999999999999999999999999u64",
        ] {
            assert!(w.run(bad).contains("out of range for"), "{bad}");
        }
        // Tokens that only look alike.
        for (src, want) in [("(quote s8)", "S8"), ("(quote x5u8)", "X5U8")] {
            w.check(src, want);
        }
        for bad in ["5u7", "5u80", "5u8x", "1.5u8"] {
            assert!(w.run(bad).contains("parse error"), "{bad}");
        }
    });
}

#[test]
fn conversions() {
    in_world(|w| {
        let small = [IntTy::S8, IntTy::U16, IntTy::U64];
        for target in IntConvTarget::ALL {
            let suffix = target.suffix();
            let (lo, hi, print): (i128, i128, Box<dyn Fn(i128) -> String>) = match target.ty() {
                Some(ty) => (ty.min(), ty.max(), Box::new(move |v| literal(ty, v))),
                None => (
                    i64::MIN.into(),
                    i64::MAX.into(),
                    Box::new(|v: i128| v.to_string()),
                ),
            };
            let bits = target.ty().map_or(64, IntTy::bits);
            for v in [lo - 1, lo, -1, 0, 1, 127, 128, 255, 256, hi, hi + 1] {
                // The same integer as every type that holds it.
                let mut inputs: Vec<String> = small
                    .into_iter()
                    .filter(|ty| ty.contains(v))
                    .map(|ty| literal(ty, v))
                    .collect();
                if i64::try_from(v).is_ok() {
                    inputs.push(v.to_string());
                }
                let low = v.rem_euclid(1 << bits);
                let wrapped = if low > hi { low - (1 << bits) } else { low };
                for input in inputs {
                    if (lo..=hi).contains(&v) {
                        w.check(&format!("(to-{suffix} {input})"), &print(v));
                    } else {
                        w.check_error(
                            &format!("(to-{suffix} {input})"),
                            "RANGE-ERROR",
                            &format!("{v} is out of range for {}", suffix.to_uppercase()),
                        );
                    }
                    w.check_flag(&format!("(wrap-{suffix} {input})"), &print(wrapped), false);
                    let nearest = v.clamp(lo, hi);
                    w.check(&format!("(saturate-{suffix} {input})"), &print(nearest));
                }
            }
            for bad in ["1.0", "1.5f0", "\"5\"", "'a'", "nil"] {
                for kind in ["to", "wrap", "saturate"] {
                    let form = format!("({kind}-{suffix} {bad})");
                    w.check_error(&form, "TYPE-ERROR", "expected an integer");
                }
            }
        }
        w.check_error("(to-u8)", "ARITY-ERROR", "exactly one argument");
        for (form, want) in [
            ("(integer-type 5u8)", "U8"),
            ("(integer-type 5u64)", "U64"),
            ("(integer-type 5)", "S64"),
            ("(integer-type 5.0)", "()"),
            ("(integer-type 'a')", "()"),
        ] {
            w.check(form, want);
        }
    });
}

#[test]
fn types_do_not_mix() {
    in_world(|w| {
        for op in [
            "+",
            "-",
            "*",
            "quotient",
            "remainder",
            "mod",
            "=",
            "<",
            ">",
            "<=",
            ">=",
            "max",
            "min",
        ] {
            for other in ["2u16", "2s8", "2u64", "2.0", "2.0f0", "'b'", "\"2\""] {
                w.check_error(&format!("({op} 1u8 {other})"), "TYPE-ERROR", "");
                w.check_error(&format!("({op} {other} 1u8)"), "TYPE-ERROR", "");
            }
        }
        for op in ["logand", "logior", "logxor"] {
            for other in ["2u16", "2.0", "'b'"] {
                w.check_error(&format!("({op} 1u8 {other})"), "TYPE-ERROR", "");
            }
            w.check_error(&format!("({op} 1u8 256)"), "RANGE-ERROR", "out of range");
        }
        // An index, a count or a character code is a plain integer.
        for form in [
            "(nth 1u8 '(a b))",
            "(aref (make-array 3) 1u8)",
            "(make-array 3u8)",
            "(substring \"abc\" 1u8 2)",
            "(code-char 97u8)",
            "(ash 1 1u8)",
            "(ash 1u8 1u8)",
            "(sqrt 4u8)",
        ] {
            w.check_error(form, "TYPE-ERROR", "");
        }
    });
}

#[test]
fn comparison() {
    in_world(|w| {
        for (form, want) in [
            ("(< 1u8 2u8 3u8)", "T"),
            ("(< 1u8 3u8 2u8)", "()"),
            // u64 is unsigned, and a plain integer is compared by value.
            ("(> 18446744073709551615u64 1u64 0)", "T"),
            ("(< 18446744073709551615u64 -1)", "()"),
            ("(< 1u8 300)", "T"),
            ("(= 1u8 1 1u8)", "T"),
            ("(= 44u8 300)", "()"),
            ("(<= 1u8 1 2)", "T"),
            ("(>= 1u8 2)", "()"),
            ("(/= 1u8 1)", "()"),
            ("(sort (list 3u8 1u8 2u8) (function <))", "(1u8 2u8 3u8)"),
        ] {
            w.check(form, want);
        }
    });
}

#[test]
fn equality_and_keys() {
    in_world(|w| {
        for eq in ["eq", "eql", "equal"] {
            w.check(&format!("({eq} 1u8 1u8)"), "T");
            w.check(&format!("({eq} 1u64 1u64)"), "T");
            for other in ["1", "1s8", "1u64", "2u8", "1.0", "'a'"] {
                w.check(&format!("({eq} 1u8 {other})"), "()");
                w.check(&format!("({eq} {other} 1u8)"), "()");
            }
        }
        w.check("(equal '(1u8 2) '(1u8 2))", "T");
        w.check("(member 1u8 '(1 1s8 1u8))", "(1u8)");
        w.check("(assoc 1u8 '((1 . a) (1u8 . b)))", "(1u8 . B)");
        w.check("(case 1u8 (1 'plain) (1u8 'sized))", "SIZED");
        w.check(
            "(let ((h (make-hash-table)))
               (sethash h 1u8 'a) (sethash h 1 'b) (sethash h 1u64 'c)
               (list (gethash h 1u8) (gethash h 1) (gethash h 1u64) (gethash h 1s8)))",
            "(A B C ())",
        );
        // EQUALP compares the numbers, whatever their types.
        for (a, b, want) in [
            ("1u8", "1", "T"),
            ("1u8", "1s16", "T"),
            ("1u8", "1.0", "T"),
            ("1u8", "1.0f0", "T"),
            ("1u8", "1.5", "()"),
            ("255u8", "-1s8", "()"),
            ("18446744073709551615u64", "-1", "()"),
            ("18446744073709551615u64", "-1s8", "()"),
            ("9223372036854775808u64", "9223372036854775808.0", "T"),
            ("9223372036854775809u64", "9223372036854775808.0", "()"),
            ("9223372036854775809u64", "9223372036854775809u64", "T"),
        ] {
            w.check(&format!("(equalp {a} {b})"), want);
            w.check(&format!("(equalp {b} {a})"), want);
            w.check(&format!("(equalp (list {a}) (list {b}))"), want);
        }
    });
}

#[test]
fn predicates_and_type_of() {
    in_world(|w| {
        for (form, want) in [
            (
                "(list (numberp 5u8) (fixp 5u64) (floatp 5u8) (charp 5u8))",
                "(T T () ())",
            ),
            ("(list (zerop 0u8) (zerop 1u64))", "(T ())"),
            ("(list (plusp 200u8) (plusp 0u8) (plusp -1s8))", "(T () ())"),
            ("(list (minusp 200u8) (minusp -1s8))", "(() T)"),
            ("(plusp 18446744073709551615u64)", "T"),
            (
                "(list (evenp 4u8) (oddp 4u8) (evenp -3s8) (oddp -3s8))",
                "(T () () T)",
            ),
            ("(oddp 18446744073709551615u64)", "T"),
            (
                "(list (type-of 5u8) (type-of 5s32) (type-of 5u64) (type-of 5))",
                "(U8 S32 U64 INTEGER)",
            ),
        ] {
            w.check(form, want);
        }
    });
}

#[test]
fn bit_operations() {
    in_world(|w| {
        for (form, want, overflow) in [
            ("(logand 255u8 15 3)", "3u8", false),
            ("(logior 240u8 15)", "255u8", false),
            ("(logxor -1s8 1)", "-2s8", false),
            ("(logand 18446744073709551615u64 1)", "1u64", false),
            ("(lognot 0u8)", "255u8", false),
            ("(lognot 1s8)", "-2s8", false),
            ("(lognot 0u64)", "18446744073709551615u64", false),
            ("(ash 1u8 7)", "128u8", false),
            ("(ash 1u8 8)", "0u8", true),
            ("(ash 200u8 1)", "144u8", true),
            ("(ash 1s8 7)", "-128s8", true),
            ("(ash -1s8 7)", "-128s8", false),
            ("(ash 0u8 1000)", "0u8", false),
            ("(ash 1u64 63)", "9223372036854775808u64", false),
            ("(ash 18446744073709551615u64 64)", "0u64", true),
            ("(ash 18446744073709551615u64 -63)", "1u64", false),
            (
                "(ash 18446744073709551615u64 -9223372036854775808)",
                "0u64",
                false,
            ),
            ("(ash -128s8 -100)", "-1s8", false),
            ("(leftshift 1u8 9223372036854775807)", "0u8", true),
            ("(rot 129u8 1)", "3u8", false),
            ("(rot 1u8 -1)", "128u8", false),
            ("(rot -128s8 1)", "1s8", false),
            ("(rot 9223372036854775809u64 1)", "3u64", false),
        ] {
            w.check_flag(form, want, overflow);
        }
    });
}

#[test]
fn compiled_functions_do_not_take_a_sized_value_for_a_plain_one() {
    in_world(|w| {
        w.run("(defun add-one (x) (+ x 1))");
        assert_ne!(w.run("(compiled-p 'add-one)"), "()");
        w.check_flag("(add-one 255u8)", "0u8", true);
        w.check("(list (add-one 5u8) (add-one 5))", "(6u8 6)");
        w.run("(defun sum-to (n acc) (if (zerop n) acc (sum-to (- n 1) (+ acc n))))");
        w.check_flag("(sum-to 100u8 0u8)", "186u8", true);
        w.check("(sum-to 100 0)", "5050");
        // A sized literal in the body: the function IS compiled now (issue
        // #821), but a plain integer argument does not fit its `u8` parameter,
        // so the call falls back to the closure and gives the interpreter's
        // result.
        w.run("(defun twice (x) (* 2u8 x))");
        assert_ne!(w.run("(compiled-p 'twice)"), "()");
        w.check_flag("(twice 200)", "144u8", true);
        w.check_flag("(twice 200u8)", "144u8", true);
        w.run("(defun* typed ((x int64)) (+ x 1))");
        w.check_error("(typed 5u8)", "TYPE-ERROR", "");
        w.check("(optimize '(+ 1u8 300))", "(+ 1u8 300)");
        w.check("(optimize-form '(if 0u8 1 2))", "1");
    });
}

#[test]
fn protocol_instances_for_each_width() {
    in_world(|w| {
        w.run(
            "(defprotocol width)
             (definstance width ((n u8)) any (list 'u8 n))
             (definstance width ((n s16)) any (list 's16 n))
             (definstance width ((n int64)) any (list 'int64 n))",
        );
        w.check("(width 5u8)", "(U8 5u8)");
        w.check("(width 5s16)", "(S16 5s16)");
        w.check("(width 5)", "(INT64 5)");
        w.check_error("(width 5u32)", "USER-ERROR", "no WIDTH instance for U32");
    });
}

#[test]
#[cfg(feature = "concurrency")]
fn spawn_copies_sized_values() {
    in_world(|w| {
        w.check(
            "(await (spawn () (list 3s16 18446744073709551615u64)))",
            "(3s16 18446744073709551615u64)",
        );
    });
}

#[test]
fn libraries_tell_sized_integers_from_plain_ones() {
    in_world(|w| {
        for (form, want) in [
            // Text that a program reads as a plain integer stays one.
            ("(parse-integer \"5u8\")", "()"),
            (
                "(format nil \"~a ~x ~b\" 5u8 255u8 -128s8)",
                "\"5u8 FF -10000000\"",
            ),
            (
                "(format nil \"~x\" 18446744073709551615u64)",
                "\"FFFFFFFFFFFFFFFF\"",
            ),
            (
                "(format nil \"~d ~,2f ~f ~,2f\" 5u8 -5s16 18446744073709551615u64 7u32)",
                "\"5 -5.00 18446744073709551615.0 7.00\"",
            ),
            // JSON numbers have no suffix.
            (
                "(json:stringify (list->array '(5u8 -300s16 18446744073709551615u64)))",
                "\"[5,-300,18446744073709551615]\"",
            ),
        ] {
            w.check(form, want);
        }
        // The native checker knows these types now (issue #821): a sized
        // literal is its type, and the function compiles. (`five` is defined
        // once here so every run mode reads the same registry entry.)
        w.run("(defun five () 5u8)");
        w.check("(see-type 'five)", "(TYPED (-> () U8) COMPILED)");
        w.check("(compiled-p 'five)", "NATIVE");
        {
            let (form, want) = ("(hm-see-type 'five)", "(CHECKED (-> () ANY))");
            w.check(form, want);
        }
        // Bounds that these functions compute with.
        for form in [
            "(string-pad-left \"abc\" 2u8)",
            "(string-pad-right \"abc\" 5u32)",
            "(range 0u8 300)",
            "(range 0 300u16)",
            "(range 0 300 1u8)",
            "(subseq '(a b c) 2u8 1u8)",
            "(subseq '(a b c) 1u8)",
            "(subseq \"abc\" 1u8)",
        ] {
            let error = w.agree(form);
            assert!(error.starts_with("Error"), "{form}: {error}");
        }
        w.check_error("(url:parse \"http://a:80u8/\")", "USER-ERROR", "");
        w.check_error("(elaborate '(+ 1u8 2))", "USER-ERROR", "not a Core datum");
    });
}

#[test]
fn a_copied_world_keeps_sized_values() {
    with_large_stack(|| {
        // The first call builds the prototype, the second copies it.
        Environment::with_stdlib();
        let env = Environment::with_stdlib();
        assert_eq!(eval_line("(def x '(5u8 5u64))", &env), "X");
        assert_eq!(eval_line("x", &env), "(5u8 5u64)");
    });
}

#[test]
fn constructor_and_accessor() {
    assert_eq!(
        LispVal::sized(IntTy::U8, 5).as_sized(),
        Some((IntTy::U8, 5))
    );
    assert_eq!(
        LispVal::sized(IntTy::S8, 200).as_sized(),
        Some((IntTy::S8, -56))
    );
    let max = LispVal::sized(IntTy::U64, -1);
    assert_eq!(max.as_sized(), Some((IntTy::U64, -1)));
    assert_eq!(IntTy::U64.value_of(-1), i128::from(u64::MAX));
    assert_eq!(LispVal::Number(5).as_sized(), None);
    assert_eq!(std::mem::size_of::<LispVal>(), 16);
    assert_eq!(std::mem::size_of::<Option<LispVal>>(), 16);
}
