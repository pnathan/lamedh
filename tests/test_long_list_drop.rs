//! Freeing a long list must not need stack proportional to its length.
//!
//! The derived drop glue for a cons chain recursed once per cell, so a
//! `wasm32` host (about 1 MiB of engine stack) trapped freeing a list of
//! about 10,000 elements. `impl Drop for LispVal` now unlinks the spine
//! iteratively. These tests free long lists on a deliberately small native
//! stack, where the old recursion overflowed.

use lamedh::{LispVal, Shared};
use std::thread;

/// Plenty for the test itself, far too little for one frame per cell.
const SMALL_STACK: usize = 256 * 1024;
const LEN: i64 = 1_000_000;

fn build(n: i64) -> LispVal {
    let mut list = LispVal::Nil;
    for i in 0..n {
        list = LispVal::Cons {
            car: Shared::new(LispVal::Number(i)),
            cdr: Shared::new(list),
        };
    }
    list
}

fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("the drop overflowed the stack");
}

#[test]
fn dropping_a_million_element_list_uses_constant_stack() {
    on_small_stack(|| drop(build(LEN)));
}

#[test]
fn a_shared_tail_survives_the_owner_being_dropped() {
    on_small_stack(|| {
        let tail = build(LEN);
        let LispVal::Cons { cdr, .. } = &tail else {
            panic!("expected a cons");
        };
        let shared_tail = Shared::clone(cdr);
        let head = LispVal::Cons {
            car: Shared::new(LispVal::Number(-1)),
            cdr: Shared::new(tail),
        };
        drop(head);
        // The walk stopped at the shared cell: the tail is intact.
        let mut n = 0;
        let mut cur: &LispVal = &shared_tail;
        while let LispVal::Cons { cdr, .. } = cur {
            n += 1;
            cur = cdr;
        }
        assert_eq!(n, LEN - 1);
        drop(shared_tail);
    });
}

#[test]
fn a_list_built_and_freed_by_lisp_code() {
    // 64 MiB: enough to load the prelude, far too little for one drop frame
    // per cell of a 2,000,000-element list.
    thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let env = lamedh::environment::Environment::with_prelude_fresh();
            let n = lamedh::eval_str("(length (make-list 2000000 7))", &env).expect("eval");
            assert_eq!(n, LispVal::Number(2_000_000));
        })
        .expect("spawn")
        .join()
        .expect("freeing the list overflowed the stack");
}
