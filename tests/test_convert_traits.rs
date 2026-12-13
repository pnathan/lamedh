//! `ToLisp`/`FromLisp` and typed host-function registration (issue #431).

use lamedh::convert::{ArgsExt, FromLisp, ToLisp};
use lamedh::environment::Environment;
use lamedh::{LispVal, eval_str};

#[test]
fn register_fn_typed_round_trips_through_lisp() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        env.register_fn_typed("SCALE-ALL", |(k, xs): (f64, Vec<f64>)| {
            Ok(xs.into_iter().map(|x| x * k).collect::<Vec<f64>>())
        });
        env.register_fn_typed("DESCRIBE", |(name, n): (String, Option<i64>)| {
            Ok(format!("{name}:{}", n.unwrap_or(-1)))
        });
        env.register_fn_typed("EVEN?", |(n,): (i64,)| Ok(n % 2 == 0));
        let r = eval_str("(scale-all 2 '(1 2.5 3))", &env).unwrap();
        assert_eq!(Vec::<f64>::from_lisp(&r), Ok(vec![2.0, 5.0, 6.0]));
        assert_eq!(
            eval_str("(describe \"a\")", &env).unwrap(),
            LispVal::from("a:-1")
        );
        assert_eq!(
            eval_str("(describe \"a\" 7)", &env).unwrap(),
            LispVal::from("a:7")
        );
        // bool results are the interpreter's own T / NIL, usable in `if`.
        assert_eq!(
            eval_str("(if (even? 4) 1 2)", &env).unwrap(),
            LispVal::Number(1)
        );
        assert_eq!(eval_str("(even? 3)", &env).unwrap(), LispVal::Nil);
    });
}

#[test]
fn typed_registration_errors_carry_position_type_and_value() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        env.register_fn_typed("MAKE-THING", |(x, y, name): (f64, f64, String)| {
            Ok(format!("{name}@{x},{y}"))
        });
        let e = eval_str("(make-thing 1 2 3)", &env)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("MAKE-THING: argument 3 (of 3) expects string, got 3"),
            "{e}"
        );
        let e = eval_str("(make-thing 1)", &env).unwrap_err().to_string();
        assert!(e.contains("MAKE-THING: expected 3 arguments, got 1"), "{e}");
    });
}

#[test]
fn raw_register_fn_with_parse_helper() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        env.register_fn("SUM-PAIR", |args, env| {
            let (a, b): (i32, i32) = args.parse("SUM-PAIR")?;
            Ok((a + b).to_lisp(env))
        });
        assert_eq!(
            eval_str("(sum-pair 2 3)", &env).unwrap(),
            LispVal::Number(5)
        );
        let e = eval_str("(sum-pair 2 99999999999)", &env)
            .unwrap_err()
            .to_string();
        assert!(e.contains("argument 2 (of 2) expects integer (i32)"), "{e}");
    });
}
