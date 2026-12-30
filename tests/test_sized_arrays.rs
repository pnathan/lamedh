//! Typed arrays whose elements are integers of a declared width (issue #821):
//! `(typed-array n 'u8)` and the other six widths, one 64-bit word per
//! element. Every program runs in one fresh world per test function; the
//! changing-function test compares the interpreted, compiled and metered
//! editions, and a typed array with an ordinary array of sized values.

use lamedh::environment::Environment;
use lamedh::sized::IntTy;
use lamedh::{Shared, eval_all, with_large_stack};

/// What `compiled-p` says of a compiled function: the tier of this build.
const COMPILED: &str = if cfg!(feature = "jit") {
    "NATIVE"
} else {
    "CLOSURE"
};

/// Run `test` with one fresh world (see `in_world` in
/// tests/test_sized_integers.rs: it is not a copy of the thread's
/// prototype, because compiled library functions of a copy set the flags
/// of the prototype, #1142).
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

    fn check(&self, body: &str, want: &str) {
        assert_eq!(self.run(body), want, "{body}");
    }

    /// `body` signals an error of `class` whose message contains `part`.
    fn check_error_class(&self, body: &str, class: &str, part: &str) {
        self.check(
            &format!("(handler-case {body} (error (e) (error-class e)))"),
            class,
        );
        let message = self.run(body);
        assert!(
            message.starts_with("Error") && message.contains(part),
            "{body}: {message} lacks {part}"
        );
    }
}

/// The literal of `v` at width `ty`.
fn literal(ty: IntTy, v: i128) -> String {
    format!("{v}{}", ty.suffix())
}

/// Make, store MIN and MAX, read, print, equality, copy, and every wrong
/// store with its error class, for all seven widths.
#[test]
fn make_store_read_print_equal_copy_wrong_stores_all_widths() {
    in_world(|w| {
        for ty in IntTy::ALL {
            let s = ty.suffix();
            let zero = literal(ty, 0);
            let min = literal(ty, ty.min());
            let max = literal(ty, ty.max());
            // Made zero-filled; reading gives the sized zero of the type.
            w.check(
                &format!("(typed-array 3 '{s})"),
                &format!("#<typed-array:{s} {zero} {zero} {zero}>"),
            );
            w.check(
                &format!(
                    "(let ((a (typed-array 2 '{s}))) (list (aref a 0) (array-length* a) (array->list a)))"
                ),
                &format!("({zero} 2 ({zero} {zero}))"),
            );
            // Store MIN and MAX (as sized values and as fitting plain
            // integers), read them back, print, list.
            w.check(
                &format!(
                    "(let ((a (typed-array 2 '{s}))) (aset a 0 {min}) (aset a 1 {max}) \
                     (list (aref a 0) (aref a 1) a (array->list a)))"
                ),
                &format!("({min} {max} #<typed-array:{s} {min} {max}> ({min} {max}))"),
            );
            // A plain integer that fits stores as the type. (A plain
            // integer is an i64, so u64's MAX has no plain spelling; use
            // i64's MAX there.)
            let plain_max = if ty.max() > i64::MAX as i128 {
                i64::MAX as i128
            } else {
                ty.max()
            };
            w.check(
                &format!("(let ((a (typed-array 2 '{s}))) (aset a 0 {}) (aset a 1 {}) (list (aref a 0) (aref a 1)))",
                    ty.min(), plain_max),
                &format!("({min} {})", literal(ty, plain_max)),
            );
            // Equality, as for a typed int64 array: `equal` on two
            // distinct arrays is identity (NIL), `equalp` is T, `eq` is
            // identity.
            w.check(
                &format!(
                    "(let ((a (typed-array 2 '{s})) (b (typed-array 2 '{s}))) \
                     (aset a 0 {min}) (aset b 0 {min}) \
                     (list (equal a b) (equalp a b) (eq a b) (eq a a) \
                           (equal a a) (equal b (typed-array 2 '{s}))))"
                ),
                "(() T () T T ())",
            );
            // The same for int64, so the sized case is not special.
            w.check(
                "(let ((a (typed-array 2 'int64)) (b (typed-array 2 'int64))) \
                  (aset a 0 -5) (aset b 0 -5) (list (equal a b) (equalp a b) (eq a b)))",
                "(() T ())",
            );
            // A copy through list->array is equal but not the same object.
            w.check(
                &format!(
                    "(let* ((a (typed-array 1 '{s})) (b (list->array (array->list a)))) \
                     (aset a 0 {max}) (list (equal a b) (eq a b) (aref b 0)))"
                ),
                &format!("(() () {zero})"),
            );
            // A plain integer that does not fit is a range-error; a float,
            // a character or another width is a type-error.
            w.check_error_class(
                &format!(
                    "(let ((a (typed-array 1 '{s}))) (aset a 0 {}))",
                    ty.min() - 1
                ),
                "RANGE-ERROR",
                "out of range",
            );
            if ty != IntTy::U64 {
                w.check_error_class(
                    &format!(
                        "(let ((a (typed-array 1 '{s}))) (aset a 0 {}))",
                        ty.max() + 1
                    ),
                    "RANGE-ERROR",
                    "out of range",
                );
            }
            w.check_error_class(
                &format!("(let ((a (typed-array 1 '{s}))) (aset a 0 1.5))"),
                "TYPE-ERROR",
                "cannot store",
            );
            w.check_error_class(
                &format!("(let ((a (typed-array 1 '{s}))) (aset a 0 #\\a))"),
                "TYPE-ERROR",
                "cannot store",
            );
            let other = IntTy::ALL.into_iter().find(|t| *t != ty).unwrap();
            w.check_error_class(
                &format!(
                    "(let ((a (typed-array 1 '{s}))) (aset a 0 {}))",
                    literal(other, 1)
                ),
                "TYPE-ERROR",
                "cannot store",
            );
            // The reverse: a sized value in an int64 or float64 typed array
            // is a type-error.
            w.check_error_class(
                &format!("(let ((a (typed-array 1 'int64))) (aset a 0 {min}))"),
                "TYPE-ERROR",
                "cannot store",
            );
            w.check_error_class(
                &format!("(let ((a (typed-array 1 'float64))) (aset a 0 {min}))"),
                "TYPE-ERROR",
                "cannot store",
            );
            // Out-of-bounds read and store are range-errors.
            w.check_error_class(
                &format!("(let ((a (typed-array 1 '{s}))) (aref a 1))"),
                "RANGE-ERROR",
                "out of bounds",
            );
            w.check_error_class(
                &format!("(let ((a (typed-array 1 '{s}))) (aset a 1 {zero}))"),
                "RANGE-ERROR",
                "out of bounds",
            );
        }
    });
}

/// A function that changes the array, compared in every mode: interpreted
/// (`declare (no-compile)`), compiled (`compiled-p` holds), under
/// `with-fuel`, with a typed array and with an ordinary array of sized
/// values — the result, the array after the call and the OVERFLOW flag
/// must all agree. MAX + 1 wraps to MIN and sets the flag.
#[test]
fn changing_function_agrees_in_every_mode() {
    in_world(|w| {
        for ty in IntTy::ALL {
            let s = ty.suffix();
            let one = literal(ty, 1);
            let min = literal(ty, ty.min());
            let max = literal(ty, ty.max());
            let zero = literal(ty, 0);
            let body = format!("(aset a 0 (+ {one} (aref a 0))) (aref a 0)");
            w.run(&format!(
                "(defun $bi-{s} (a) (declare (no-compile)) {body})"
            ));
            w.run(&format!("(defun* $bc-{s} ((a (array {s}))) {body})"));
            w.check(&format!("(compiled-p '$bc-{s})"), COMPILED);
            // The two array shapes: a typed array of the width, and an
            // ordinary array of sized values (copied in and back out).
            for (mk, printed) in [
                (
                    format!("(typed-array 2 '{s})"),
                    format!("#<typed-array:{s} {min} {zero}>"),
                ),
                (
                    format!("(list->array (list {max} {zero}))"),
                    format!("#({min} {zero})"),
                ),
            ] {
                let script = |f: &str, fuel: bool| {
                    let call = if fuel {
                        format!("(with-fuel 1000000 ({f} a))")
                    } else {
                        format!("({f} a)")
                    };
                    format!(
                        "(progn (clear-all-flags) (let ((a {mk})) (aset a 0 {max}) \
                         (let ((r {call})) (list r (aref a 0) a (flag-set-p 'overflow)))))"
                    )
                    .replace("{printed}", &printed)
                };
                let want = format!("({min} {min} {printed} T)");
                let interpreted = w.run(&script(&format!("$bi-{s}"), false));
                let compiled = w.run(&script(&format!("$bc-{s}"), false));
                let fueled = w.run(&script(&format!("$bc-{s}"), true));
                assert_eq!(interpreted, want, "interpreted, {s}, {mk}");
                assert_eq!(compiled, want, "compiled, {s}, {mk}");
                assert_eq!(fueled, want, "fueled, {s}, {mk}");
            }
        }
    });
}

/// Two parameters that are the same array: stores through one are seen
/// through the other, in compiled code (zero-copy) and interpreted.
#[test]
fn two_parameters_that_are_the_same_array() {
    in_world(|w| {
        w.run("(defun* $two ((a (array u16)) (b (array u16))) (aset b 1 9u16) (aset a 0 (aref b 1)) (aref a 0))");
        w.run("(defun $two-i (a b) (declare (no-compile)) (aset b 1 9u16) (aset a 0 (aref b 1)) (aref a 0))");
        w.check("(compiled-p '$two)", COMPILED);
        for f in ["$two", "$two-i"] {
            w.check(
                &format!("(let ((x (typed-array 2 'u16))) ({f} x x) (list (aref x 0) (aref x 1)))"),
                "(9u16 9u16)",
            );
            // ... and with an ordinary array (copied in once for both
            // parameters, written back once).
            w.check(
                &format!(
                    "(let ((x (list->array (list 0u16 0u16)))) ({f} x x) (list (aref x 0) (aref x 1)))"
                ),
                "(9u16 9u16)",
            );
        }
    });
}

/// A store through the second parameter only, both being one ordinary array:
/// the caller sees it, also under a fuel budget, where the store was lost.
#[test]
fn a_store_through_the_second_name_of_one_array_is_kept() {
    in_world(|w| {
        for (ty, items, want) in [
            ("int64", "1 2 0", "#(1 2 3)"),
            ("u8", "1u8 2u8 0u8", "#(1u8 2u8 3u8)"),
        ] {
            let three = if ty == "u8" { "3u8" } else { "3" };
            w.run(&format!(
                "(defun* $snd ((a (array {ty})) (b (array {ty}))) (aset b 2 {three}))"
            ));
            for call in ["($snd a a)", "(with-fuel 100000 ($snd a a))"] {
                w.check(
                    &format!("(let ((a (list->array (list {items})))) {call} a)"),
                    want,
                );
            }
        }
    });
}

/// An index out of range in compiled code is a range-error, read and store.
#[test]
fn index_out_of_range_in_compiled_code() {
    in_world(|w| {
        w.run("(defun* $oob-r ((a (array u16))) (aref a 5))");
        w.run("(defun* $oob-w ((a (array u16))) (aset a 5 1u16))");
        w.check("(compiled-p '$oob-r)", COMPILED);
        w.check("(compiled-p '$oob-w)", COMPILED);
        w.check_error_class(
            "($oob-r (typed-array 2 'u16))",
            "RANGE-ERROR",
            "out of bounds",
        );
        w.check_error_class(
            "($oob-w (typed-array 2 'u16))",
            "RANGE-ERROR",
            "out of bounds",
        );
    });
}

/// A histogram over a `u8` array of byte values, accumulated in a `u32`
/// array: interpreted, compiled and metered agree.
#[test]
fn histogram_over_u8_array() {
    in_world(|w| {
        // The packed counts of 99, 98, 97 as one u32 (10202 = 1*10000 +
        // 2*100 + 2); `list` is not compiled, so the body returns arithmetic.
        let body = "(let ((i 0)) \
            (while (< i (array-length* d)) \
              (let ((b (to-s64 (aref d i)))) \
                (aset h b (+ 1u32 (aref h b)))) \
              (setq i (+ i 1)))) \
            (+ (* 10000u32 (aref h 99)) (* 100u32 (aref h 98)) (aref h 97))";
        w.run(&format!(
            "(defun $hist-i (h d) (declare (no-compile)) {body})"
        ));
        w.run(&format!(
            "(defun* $hist-c ((h (array u32)) (d (array u8))) {body})"
        ));
        w.check("(compiled-p '$hist-c)", COMPILED);
        let mk = "(let ((h (typed-array 256 'u32)) (d (typed-array 5 'u8))) \
            (aset d 0 97u8) (aset d 1 98u8) (aset d 2 97u8) (aset d 3 99u8) (aset d 4 98u8)";
        let want = "10202u32";
        w.check(&format!("{mk} ($hist-i h d))"), want);
        w.check(&format!("{mk} ($hist-c h d))"), want);
        w.check(&format!("{mk} (with-fuel 1000000 ($hist-c h d)))"), want);
        // The h array really holds the counts (checked through the caller's
        // own buffer, zero-copy).
        w.check(
            &format!("{mk} (let ((r ($hist-c h d))) (list r (aref h 97) (aref h 98) (aref h 99) (aref h 100))))"),
            "(10202u32 2u32 2u32 1u32 0u32)",
        );
    });
}

/// A checksum with wrapping `u32` arithmetic over a `u8` array: interpreted,
/// compiled and metered agree on the wrapped sum and the OVERFLOW flag.
#[test]
fn wrapping_u32_checksum_over_u8_array() {
    in_world(|w| {
        let body = "(let ((acc 0u32) (i 0)) \
            (while (< i (array-length* d)) \
              (setq acc (+ acc (* 31u32 (to-u32 (aref d i))))) \
              (setq i (+ i 1))) \
            acc)";
        w.run(&format!("(defun $ck-i (d) (declare (no-compile)) {body})"));
        w.run(&format!("(defun* $ck-c ((d (array u8))) {body})"));
        w.check("(compiled-p '$ck-c)", COMPILED);
        let mk = "(let ((d (typed-array 4 'u8))) (aset d 0 200u8) (aset d 1 100u8) (aset d 2 255u8) (aset d 3 7u8)";
        let script = |f: &str, fuel: bool| {
            let call = if fuel {
                format!("(with-fuel 1000000 ({f} d))")
            } else {
                format!("({f} d)")
            };
            format!(
                "{mk} (progn (clear-all-flags) (let ((r {call})) (list r (flag-set-p 'overflow)))))"
            )
        };
        // 31*200=6200; +31*100=9300 -> 9300... 6200+3100=9300;
        // +31*255=7905 -> 17205; +31*7=217 -> 17422, within u32, no flag.
        let want = w.run(&script("$ck-i", false));
        assert_eq!(want, "(17422u32 ())", "{want}");
        assert_eq!(w.run(&script("$ck-c", false)), want);
        assert_eq!(w.run(&script("$ck-c", true)), want);
        // A checksum that wraps u32: 0xFFFFFFFF + 31 wraps to 30 and sets
        // the OVERFLOW flag, in every mode.
        w.check(
            "(let ((d (typed-array 1 'u8))) (aset d 0 255u8) \
              (progn (clear-all-flags) (list ($ck-c d) (flag-set-p 'overflow))))",
            "(7905u32 ())",
        );
        w.check(
            "(let ((acc 4294967295u32)) \
              (progn (clear-all-flags) (list (wrap-u32 (+ acc 31u32)) (flag-set-p 'overflow))))",
            "(30u32 T)",
        );
        // The wrapping step itself, compiled: acc 0xFFFFFFFF + 31*255
        // wraps and flags.
        w.run("(defun* $wrap1 ((acc u32) (b u8)) (+ acc (* 31u32 (to-u32 b))))");
        w.check("(compiled-p '$wrap1)", COMPILED);
        w.check(
            "(progn (clear-all-flags) (list ($wrap1 4294967295u32 255u8) (flag-set-p 'overflow)))",
            "(7904u32 T)",
        );
    });
}

/// The whole-array operations keep refusing sized element types, interpreted
/// and compiled, with a clear message.
#[test]
fn whole_array_ops_refuse_sized_elements() {
    in_world(|w| {
        w.check_error_class(
            "(array-sum (typed-array 2 'u16))",
            "TYPE-ERROR",
            "do not take a typed array of u16",
        );
        w.check_error_class(
            "(array-dot (typed-array 2 'u16) (typed-array 2 'u16))",
            "TYPE-ERROR",
            "do not take a typed array of u16",
        );
        w.check_error_class(
            "(array-add! (typed-array 2 'u8) (typed-array 2 'u8) (typed-array 2 'u8))",
            "TYPE-ERROR",
            "do not take a typed array of u8",
        );
        // Compiled: the definition is refused, so the call runs
        // interpreted and raises the same clear error.
        w.run("(defun* $sm ((a (array u16))) (array-sum a))");
        w.check("(compiled-p '$sm)", "()"); // stays interpreted
        w.check_error_class("($sm (typed-array 2 'u16))", "TYPE-ERROR", "u16");
    });
}

/// A store answers the value it was given, and an ordinary array keeps it as
/// given, so storing a plain literal is well typed but not compiled: compiled
/// code would answer `5u8` where the interpreter answers `5`.
#[test]
fn a_plain_literal_store_keeps_the_function_interpreted() {
    in_world(|w| {
        w.run("(defun* $st ((a (array u8))) (aset a 0 5))");
        w.check("(compiled-p '$st)", "()");
        let why = w.run("(why-not-typed '$st)");
        assert!(why.contains("write it as 5u8"), "{why}");
        for call in ["($st a)", "(with-fuel 10000 ($st a))"] {
            w.check(
                &format!("(let ((a (typed-array 1 'u8))) (list {call} a))"),
                "(5 #<typed-array:u8 5u8>)",
            );
            w.check(
                &format!("(let ((a (list->array '(1u8)))) (list {call} a))"),
                "(5 #(5))",
            );
        }
        w.run("(defun* $sz ((a (array u8))) (aset a 0 5u8))");
        w.check("(compiled-p '$sz)", COMPILED);
    });
}

/// A typed island over `(array u8)` reads integers, not characters, from a
/// typed array and from an ordinary array of sized values.
#[test]
fn an_island_over_u8_arrays_reads_integers() {
    in_world(|w| {
        w.run("(defun* $br ((a (array u8))) (fetch a 0))");
        w.run("(defun* $br2 ((a (array u8))) (+ ($br a) 1u8))");
        w.run("(island-install! (typed-island '($br $br2)))");
        w.check("($br2 (list->array '(3u8 4u8)))", "4u8");
        w.check(
            "(let ((a (typed-array 1 'u8))) (aset a 0 255) ($br2 a))",
            "0u8",
        );
    });
}

/// `par-map!` and `par-fill!` over sized elements: the wrap and its flag, the
/// class of a value that does not fit, and the array unchanged after an error.
#[test]
fn bulk_operations_over_sized_elements() {
    in_world(|w| {
        w.run("(defun* $k8 ((x u8)) (+ x 200u8))");
        w.check(
            "(let ((a (typed-array 3 'u8))) (aset a 1 60) (clear-all-flags) \
              (list (par-map! '$k8 a) (flag-set-p 'overflow)))",
            "(#<typed-array:u8 200u8 4u8 200u8> T)",
        );
        w.run("(defun* $k64 ((x u64)) (- x 1u64))");
        w.check(
            "(array->list (par-map! '$k64 (typed-array 2 'u64) 1))",
            "(18446744073709551615u64 18446744073709551615u64)",
        );
        w.run("(defun* $f8 ((i int64)) (to-u8 (* i 100)))");
        w.check(
            "(array->list (par-fill! '$f8 (typed-array 3 'u8)))",
            "(0u8 100u8 200u8)",
        );
        for (kernel, class) in [
            ("(lambda (x) 256)", "RANGE-ERROR"),
            ("(lambda (x) 1s8)", "TYPE-ERROR"),
            ("(lambda (x) 1.0)", "TYPE-ERROR"),
        ] {
            for op in ["par-map!", "par-fill!"] {
                w.check(
                    &format!(
                        "(let ((a (typed-array 2 'u8))) (aset a 0 9) \
                          (list (handler-case ({op} {kernel} a) (error (e) (error-class e))) \
                                (array->list a)))"
                    ),
                    &format!("({class} (9u8 0u8))"),
                );
            }
        }
    });
}

/// Both type checkers give the same verdict for `aref`, `aset`,
/// `array-length*` and `typed-array` over `(array u16)`, as for int64.
#[test]
fn both_checkers_agree_on_sized_arrays() {
    in_world(|w| {
        // Over an annotated `(array u16)` (let-typed), both checkers give the
        // same verdict as for int64; storing a plain literal that fits is
        // well typed, one that does not fit is refused by both.
        for (body, want) in [
            (
                "(let-typed ((v (array u16) a)) (aref v 0))",
                "(CHECKED (-> ((ARRAY U16)) U16))",
            ),
            (
                "(let-typed ((v (array u16) a)) (aset v 0 (aref v 1)))",
                "(CHECKED (-> ((ARRAY U16)) U16))",
            ),
            (
                "(let-typed ((v (array u16) a)) (array-length* v))",
                "(CHECKED (-> ((ARRAY U16)) INT64))",
            ),
            (
                "(let-typed ((v (array u16) a)) (aset v 0 5) (aref v 0))",
                "(CHECKED (-> ((ARRAY U16)) U16))",
            ),
            (
                "(let-typed ((v (array u16) a)) (aset v 0 70000) (aref v 0))",
                "TYPE-ERROR",
            ),
            (
                "(typed-array 3 'u16)",
                "(CHECKED (FORALL (A) (-> (A) ANY)))",
            ),
            (
                "(array-length* (typed-array 3 'u16))",
                "(CHECKED (FORALL (A) (-> (A) INT64)))",
            ),
        ] {
            w.run(&format!("(defun $v (a) (declare (no-compile)) {body})"));
            let native = w.run("(see-type '$v)");
            let lisp = w.run("(hm-see-type '$v)");
            let kind = |v: &str| v.split([' ', ')']).next().unwrap_or("").to_string();
            if want == "TYPE-ERROR" {
                assert_eq!(kind(&native), "(TYPE-ERROR", "{body}: {native}");
                assert_eq!(kind(&lisp), "(TYPE-ERROR", "{body}: {lisp}");
            } else {
                assert_eq!(native, want, "{body}");
                assert_eq!(lisp, want, "{body}");
            }
        }
        // Unannotated arrays stay polymorphic, identically in both checkers.
        for body in ["(aref a 0)", "(aset a 0 (aref a 1))", "(array-length* a)"] {
            w.run(&format!("(defun $w (a) (declare (no-compile)) {body})"));
            assert_eq!(
                w.run("(see-type '$w)"),
                w.run("(hm-see-type '$w)"),
                "{body}"
            );
        }
    });
}

/// A typed array made in a spawned child, and one copied into a cloned world.
#[test]
#[cfg(feature = "concurrency")]
fn typed_arrays_in_other_worlds() {
    in_world(|w| {
        // The child is a new world that gets its program, and gives its
        // result, as text: an array crosses as a list of its elements.
        w.check(
            "(await (spawn () (let ((b (typed-array 3 'u16))) \
              (aset b 0 300) (aset b 1 7u16) (array->list b))))",
            "(300u16 7u16 0u16)",
        );
        // A forked world (fork_world, via CLONE-INTERPRETER) copies the typed
        // array with its element type: the copy reads the sized values.
        w.check(
            "(progn (setq *b* (typed-array 2 's8)) (aset *b* 0 -5s8) \
              (let ((e2 (clone-interpreter))) \
                (eval (quote (aref *b* 0)) e2)))",
            "-5s8",
        );
    });
}
