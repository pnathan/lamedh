//! `docs/fuel.md`, the fuel price list (#809), agrees with the host where the
//! host already follows it: every builtin has exactly one price, and the step
//! counts of the worked examples are what the evaluator charges today. The
//! size prices are tested in `test_fuel_size_prices.rs`, the fence rules in
//! `test_fuel_budgets.rs`.

use lamedh::environment::Environment;
use lamedh::evaluator::{eval, kernel_fuel_remaining, set_kernel_fuel};
use lamedh::{LispVal, Shared, eval_line, reader, with_large_stack};
use std::collections::{BTreeMap, BTreeSet};

const PAGE: &str = include_str!("../docs/fuel.md");
const BUDGET: u64 = 1_000_000_000;
const EXAMPLES: usize = 28;

/// Builtins that exist only with the `concurrency` feature.
const CONCURRENCY: [&str; 6] = [
    "MAKE-CHANNEL",
    "CHANNEL-SEND",
    "CHANNEL-RECV",
    "CHANNEL-RECV-TIMEOUT",
    "SPAWN-THREAD",
    "CLONE-INTERPRETER",
];

/// Priced names that may be absent from the host: `wrap` and `unwrap` are
/// being added (#776), `rplaca` and `rplacd` are being removed (#817).
const MAY_BE_ABSENT: [&str; 4] = ["WRAP", "UNWRAP", "RPLACA", "RPLACD"];

fn section(name: &str) -> &'static str {
    let (open, close) = (format!("<!-- {name} -->"), format!("<!-- /{name} -->"));
    let start = PAGE.find(&open).expect("section start") + open.len();
    let end = PAGE.find(&close).expect("section end");
    &PAGE[start..end]
}

/// The cells of each table row of `text`, header and rule rows excluded.
fn rows(text: &str) -> Vec<Vec<&str>> {
    let table: Vec<Vec<&str>> = text
        .lines()
        .filter_map(|l| l.strip_prefix("| ")?.strip_suffix(" |"))
        .map(|l| l.split(" | ").map(str::trim).collect())
        .collect();
    table
        .into_iter()
        .filter(|r| !r[0].starts_with("---") && r[0] != "Form" && r[0] != "Primitive")
        .collect()
}

fn run(src: &str, env: &Shared<Environment>) -> LispVal {
    eval(&reader::read(src, env).expect(src), env).expect(src)
}

/// `T(form)`, the entry price of a form read from text (`docs/fuel.md` F9).
fn entry_price(form: &LispVal) -> u64 {
    match form {
        LispVal::Cons(cell) => 1 + entry_price(&cell.car) + entry_price(&cell.cdr),
        LispVal::String(s) => s.len().div_ceil(32) as u64,
        _ => 0,
    }
}

/// The units that evaluating `src` takes, less its entry price.
fn units(src: &str, env: &Shared<Environment>) -> u64 {
    let form = reader::read(src, env).expect(src);
    set_kernel_fuel(Some(BUDGET));
    let result = eval(&form, env);
    let left = kernel_fuel_remaining().expect("still armed");
    set_kernel_fuel(None);
    result.expect(src);
    BUDGET - left - entry_price(&form)
}

#[test]
fn every_builtin_has_exactly_one_price() {
    let mut priced: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows(section("fuel-prices")) {
        assert_eq!(row.len(), 2, "malformed row: {row:?}");
        for name in row[0].split('`').filter(|s| !s.trim().is_empty()) {
            *priced.entry(name.to_uppercase()).or_default() += 1;
        }
    }
    let twice: Vec<_> = priced.iter().filter(|(_, n)| **n > 1).collect();
    assert!(twice.is_empty(), "priced more than once: {twice:?}");

    let env = Environment::new_with_builtins();
    let builtins: BTreeSet<String> = env
        .bound_symbol_names()
        .into_iter()
        .filter(|n| matches!(env.get(n), Some(LispVal::Builtin(_))))
        .collect();
    assert!(builtins.len() > 300, "only {} builtins", builtins.len());
    let missing: Vec<_> = builtins
        .iter()
        .filter(|n| !priced.contains_key(*n))
        .collect();
    assert!(
        missing.is_empty(),
        "give these builtins a price in docs/fuel.md: {missing:?}"
    );
    let stale: Vec<_> = priced
        .keys()
        .filter(|n| !builtins.contains(*n) && !MAY_BE_ABSENT.contains(&n.as_str()))
        .filter(|n| cfg!(feature = "concurrency") || !CONCURRENCY.contains(&n.as_str()))
        .collect();
    assert!(
        stale.is_empty(),
        "docs/fuel.md prices names that are not builtins: {stale:?}"
    );
}

#[test]
fn step_examples_match_the_evaluator() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        let examples = rows(section("fuel-examples"));
        assert_eq!(examples.len(), EXAMPLES, "rows in the examples table");
        for row in examples {
            let form = row[0].trim_matches('`');
            let want: u64 = row[1].parse().expect("a unit count");
            assert_eq!(units(form, &env), want, "{form}");
        }
    });
}

#[test]
fn the_loop_formula_holds() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        let start = PAGE.find("(defun sum-to").expect("the worked loop");
        let len = PAGE[start..].find("\n```").expect("end of the block");
        run(&PAGE[start..start + len], &env);
        for x in [0u64, 1, 10, 1000] {
            assert_eq!(
                units(&format!("(sum-to {x})"), &env),
                14 * x + 13,
                "x = {x}"
            );
        }
    });
}

/// A round of an empty loop costs 1, whichever way the loop runs.
#[test]
fn a_round_of_an_empty_loop_is_not_free() {
    with_large_stack(|| {
        let env = Environment::with_stdlib();
        eval_line("(defdynamic *k* 0)", &env);
        for form in [
            "(for (i 0 1000))",
            "(for (*k* 0 1000))",
            "(dotimes (i 1000))",
        ] {
            let out = eval_line(
                &format!("(handler-case (with-fuel 200 {form} 1) (error (e) 2))"),
                &env,
            );
            assert_eq!(out, "2", "{form}");
        }
    });
}
