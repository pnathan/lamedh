// LispVal is intentionally used as a HashMap key (interior mutability is by design).
#![allow(clippy::mutable_key_type)]

use lamedh::ordered::OrderedMap;
/// Tests targeting uncovered lines in printer.rs to improve coverage.
///
/// Uncovered lines identified from llvm-cov output:
///   24-29 : String escape characters (\n, \t, \r, \0)
///   38    : LispVal::Fexpr  -> "<fexpr>"
///   39    : LispVal::Macro  -> "<macro>"
///
/// LispVal::HashTable -> "<hash-table>" (line 40) is also tested here for
/// completeness even if already covered.
use lamedh::{
    Fexpr, Lambda, LispVal, Macro, Shared, SharedCell, environment::Environment, printer::print,
};

// ── String escape characters ──────────────────────────────────────────────────

#[test]
fn test_print_string_with_newline() {
    let s = LispVal::string("hello\nworld");
    assert_eq!(print(&s), "\"hello\\nworld\"");
}

#[test]
fn test_print_string_with_tab() {
    let s = LispVal::string("tab\there");
    assert_eq!(print(&s), "\"tab\\there\"");
}

#[test]
fn test_print_string_with_carriage_return() {
    let s = LispVal::string("cr\rend");
    assert_eq!(print(&s), "\"cr\\rend\"");
}

#[test]
fn test_print_string_with_null_byte() {
    let s = LispVal::string("null\0byte");
    assert_eq!(print(&s), "\"null\\0byte\"");
}

#[test]
fn test_print_string_with_backslash() {
    let s = LispVal::string("back\\slash");
    assert_eq!(print(&s), "\"back\\\\slash\"");
}

#[test]
fn test_print_string_with_double_quote() {
    let s = LispVal::string("say \"hi\"");
    assert_eq!(print(&s), "\"say \\\"hi\\\"\"");
}

#[test]
fn test_print_string_all_escapes_combined() {
    // A string containing every special character in one go.
    let s = LispVal::string("\"\\\n\t\r\0");
    assert_eq!(print(&s), "\"\\\"\\\\\\n\\t\\r\\0\"");
}

#[test]
fn test_print_string_no_escapes_needed() {
    let s = LispVal::string("plain text 123");
    assert_eq!(print(&s), "\"plain text 123\"");
}

// ── LispVal::Fexpr ────────────────────────────────────────────────────────────

#[test]
fn test_print_fexpr() {
    let env = Environment::new_with_builtins();
    let fexpr = LispVal::Fexpr(Shared::new(Fexpr {
        params: vec!["X".to_string()],
        body: Box::new(LispVal::Nil),
        env: env.clone(),
        param_ids: vec![0],
        compiled: None,
        dynamic_params: Default::default(),
        elaborated_at: 0,
    }));
    assert_eq!(print(&fexpr), "<fexpr>");
}

// ── LispVal::Macro ────────────────────────────────────────────────────────────

#[test]
fn test_print_macro() {
    let env = Environment::new_with_builtins();
    let mac = LispVal::Macro(Shared::new(Macro {
        params: vec!["X".to_string()],
        rest_param: None,
        body: Box::new(LispVal::Nil),
        env: env.clone(),
        param_ids: vec![0],
        rest_param_id: None,
        compiled: None,
        dynamic_params: Default::default(),
        elaborated_at: 0,
    }));
    assert_eq!(print(&mac), "<macro>");
}

#[test]
fn test_print_macro_with_rest_param() {
    let env = Environment::new_with_builtins();
    let mac = LispVal::Macro(Shared::new(Macro {
        params: vec![],
        rest_param: Some("ARGS".to_string()),
        body: Box::new(LispVal::Number(0)),
        env: env.clone(),
        param_ids: vec![],
        rest_param_id: Some(0),
        compiled: None,
        dynamic_params: Default::default(),
        elaborated_at: 0,
    }));
    assert_eq!(print(&mac), "<macro>");
}

// ── LispVal::HashTable ────────────────────────────────────────────────────────

#[test]
fn test_print_empty_hash_table() {
    let ht = LispVal::HashTable(Shared::new(SharedCell::new(
        OrderedMap::<LispVal, LispVal>::new(),
    )));
    assert_eq!(print(&ht), "<hash-table>");
}

#[test]
fn test_print_nonempty_hash_table() {
    let mut map: OrderedMap<LispVal, LispVal> = OrderedMap::new();
    map.insert(LispVal::Number(1), LispVal::Number(42));
    let ht = LispVal::HashTable(Shared::new(SharedCell::new(map)));
    assert_eq!(print(&ht), "<hash-table>");
}

// ── LispVal::Lambda (already covered, but included for completeness) ──────────

#[test]
fn test_print_lambda() {
    let env = Environment::new_with_builtins();
    let lam = LispVal::Lambda(lamedh::Shared::new(Lambda {
        params: vec!["X".to_string()],
        rest_param: None,
        body: Box::new(LispVal::Number(1)),
        env: env.clone(),
        param_routing: lamedh::Shared::new(vec![0]),
        param_ids: vec![0],
        rest_param_id: None,
        compiled: None,
        dynamic_params: Default::default(),
        elaborated_at: 0,
    }));
    assert_eq!(print(&lam), "<lambda>");
}

// ── Dotted pairs and nested cons cells ───────────────────────────────────────

#[test]
fn test_print_deeply_nested_dotted_pair() {
    // ((a . b) . c)
    let env = Environment::new();
    let inner = LispVal::cons(
        LispVal::Symbol(env.intern_symbol("A")),
        LispVal::Symbol(env.intern_symbol("B")),
    );
    let outer = LispVal::cons(inner, LispVal::Symbol(env.intern_symbol("C")));
    assert_eq!(print(&outer), "((A . B) . C)");
}

#[test]
fn test_print_list_with_dotted_tail() {
    // (1 2 . 3)
    let list = LispVal::cons(
        LispVal::Number(1),
        LispVal::cons(LispVal::Number(2), LispVal::Number(3)),
    );
    assert_eq!(print(&list), "(1 2 . 3)");
}

// ── Additional scalar types ───────────────────────────────────────────────────

#[test]
fn test_print_float() {
    assert_eq!(print(&LispVal::Float(3.25)), "3.25");
}

#[test]
fn test_print_negative_number() {
    assert_eq!(print(&LispVal::Number(-42)), "-42");
}

#[test]
fn test_print_builtin() {
    assert_eq!(
        print(&LispVal::Builtin(lamedh::BuiltinFunc::Plus)),
        "<builtin>"
    );
}
