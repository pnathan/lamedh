// Freeing a cons structure takes constant native stack (#619, #652).
//
// Each test runs on an 8 MiB thread, the size of a typical main thread, not on
// the 512 MiB `with_large_stack` thread: before the iterative `Drop for
// LispVal`, freeing a 1,000,000-element list there aborted the process with a
// stack overflow (and under wasm32 a 10,000-element list trapped the
// instance).

use lamedh::{LispVal, Shared, environment::Environment, eval_str, printer};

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
    LispVal::Cons {
        car: Shared::new(car),
        cdr: Shared::new(cdr),
    }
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
        while let LispVal::Cons { cdr, .. } = cur {
            len += 1;
            cur = cdr.as_ref();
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
