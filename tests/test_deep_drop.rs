// Freeing a value takes constant native stack (#619, #652, #1162).
//
// Each test runs on an 8 MiB thread, the size of a typical main thread, not on
// the 512 MiB `with_large_stack` thread: before the iterative `Drop for
// LispVal`, freeing a 1,000,000-element list there aborted the process with a
// stack overflow (and under wasm32 a 10,000-element list trapped the
// instance).

use lamedh::{
    ErrorObj, LispVal, Shared, SharedCell, StructObj, environment::Environment, eval_str, printer,
};
use std::collections::HashMap;

const SMALL_STACK: usize = 8 << 20;

fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("test thread panicked or overflowed");
}

fn cons(car: LispVal, cdr: LispVal) -> LispVal {
    LispVal::cons(car, cdr)
}

#[test]
fn long_list_drops_on_small_stack() {
    on_small_stack(|| {
        let mut list = LispVal::Nil;
        for i in 0..2_000_000 {
            list = cons(LispVal::Number(i), list);
        }
        drop(list);
    });
}

#[test]
fn deep_car_nesting_drops_on_small_stack() {
    on_small_stack(|| {
        let mut nest = LispVal::Nil;
        for _ in 0..2_000_000 {
            nest = cons(nest, LispVal::Nil);
        }
        drop(nest);
    });
}

#[test]
fn shared_tail_survives_dropping_one_owner() {
    on_small_stack(|| {
        let mut tail = LispVal::Nil;
        for i in 0..100_000 {
            tail = cons(LispVal::Number(i), tail);
        }
        let a = cons(LispVal::Number(-1), tail.clone());
        let b = cons(LispVal::Number(-2), tail.clone());
        drop(tail);
        drop(a);
        // `b` still owns the whole shared tail.
        let mut len = 0;
        let mut cur = &b;
        while let LispVal::Cons(cell) = cur {
            let cdr = &cell.cdr;
            len += 1;
            cur = cdr;
        }
        assert_eq!(len, 100_001);
        drop(b);
    });
}

#[test]
fn lisp_built_long_list_drops_on_small_stack() {
    on_small_stack(|| {
        let env = Environment::new_with_builtins();
        let v = eval_str(
            "(prog (x i) (setq i 0) (setq x nil) \
             loop (cond ((= i 1000000) (return 1))) \
             (setq x (cons i x)) (setq i (+ i 1)) (go loop))",
            &env,
        )
        .expect("evaluates");
        assert_eq!(printer::print(&v), "1");
    });
}

const DEPTH: usize = 2_000_000;

/// Nest `wrap` `DEPTH` levels deep and free the result.
fn nest_and_drop(wrap: fn(LispVal) -> LispVal) {
    on_small_stack(move || {
        let mut v = LispVal::Nil;
        for _ in 0..DEPTH {
            v = wrap(v);
        }
        drop(v);
    });
}

fn record(v: LispVal) -> LispVal {
    LispVal::Struct(Shared::new(StructObj::new("BOX", [v])))
}

fn error(v: LispVal) -> LispVal {
    LispVal::Error(Shared::new(ErrorObj {
        message: String::new(),
        data: v,
    }))
}

fn array(v: LispVal) -> LispVal {
    LispVal::Array(Shared::new(SharedCell::new(vec![LispVal::Number(1), v])))
}

fn table(v: LispVal) -> LispVal {
    LispVal::HashTable(Shared::new(SharedCell::new(HashMap::from([(
        LispVal::Number(1),
        v,
    )]))))
}

#[test]
fn deep_records_drop_on_small_stack() {
    nest_and_drop(record);
}

#[test]
fn deep_errors_drop_on_small_stack() {
    nest_and_drop(error);
}

#[test]
fn deep_arrays_drop_on_small_stack() {
    nest_and_drop(array);
}

#[test]
fn deep_hash_tables_drop_on_small_stack() {
    nest_and_drop(table);
}

#[test]
fn deep_mixed_containers_drop_on_small_stack() {
    nest_and_drop(|v| table(array(error(record(cons(v, LispVal::Nil))))));
}

#[test]
fn shared_record_survives_dropping_one_owner() {
    let inner = record(record(LispVal::Number(7)));
    let outer = record(array(inner.clone()));
    drop(outer);
    assert_eq!(inner, record(record(LispVal::Number(7))));
}

/// A `Weak` stops the worklist from emptying a container; freeing it must
/// still end, and free what is below it.
#[test]
fn weakly_held_containers_drop() {
    fn check<T>(outer: Shared<T>, wrap: fn(Shared<T>) -> LispVal) {
        let weak = Shared::downgrade(&outer);
        drop(wrap(outer));
        assert!(weak.upgrade().is_none());
    }
    on_small_stack(|| {
        let child = Shared::new(StructObj::new("BOX", [record(LispVal::Nil)]));
        let child_weak = Shared::downgrade(&child);
        check(
            Shared::new(StructObj::new("BOX", [LispVal::Struct(child)])),
            LispVal::Struct,
        );
        assert!(child_weak.upgrade().is_none());
        check(
            Shared::new(ErrorObj {
                message: String::new(),
                data: error(LispVal::Nil),
            }),
            LispVal::Error,
        );
        check(
            Shared::new(lamedh::ConsCell {
                car: cons(LispVal::Nil, LispVal::Nil),
                cdr: LispVal::Nil,
            }),
            LispVal::Cons,
        );
    });
}

#[test]
fn lisp_built_record_chain_drops_on_small_stack() {
    on_small_stack(|| {
        let env = Environment::with_stdlib();
        let v = eval_str(
            "(let ((s nil)) (dotimes (i 1000000) (setq s (some s))) 1)",
            &env,
        )
        .expect("evaluates");
        assert_eq!(printer::print(&v), "1");
    });
}
