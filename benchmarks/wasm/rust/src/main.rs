//! Times stdlib startup and a few interpreter workloads. Prints one
//! `name ms` line per measurement (best of N runs).
use lamedh::environment::Environment;
use std::time::Instant;

const WORKLOADS: &[(&str, &str, &str)] = &[
    (
        "fib",
        "(defun fib (n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))",
        "(fib 22)",
    ),
    (
        "loop",
        "(defun lp (i acc) (if (= i 0) acc (lp (- i 1) (+ acc i))))",
        "(lp 300000 0)",
    ),
    (
        "list",
        "(defun build (n acc) (if (= n 0) acc (build (- n 1) (cons n acc))))",
        "(length (mapcar (lambda (x) (* x x)) (reverse (build 10000 nil))))",
    ),
    (
        "hash",
        "(defun hfill (h i) (if (= i 0) h (progn (sethash h i (* i 2)) (hfill h (- i 1)))))",
        "(gethash (hfill (make-hash-table) 50000) 777)",
    ),
    (
        "string",
        "(defun scat (i acc) (if (= i 0) acc (scat (- i 1) (concat acc \"x\"))))",
        "(length (scat 3000 \"\"))",
    ),
];

fn best<F: FnMut()>(reps: usize, mut f: F) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..reps {
        let t = Instant::now();
        f();
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
    }
    best
}

fn main() {
    let reps: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let only: Option<String> = std::env::args().nth(2);
    // `depth N [typed|untyped]`: probe how deep a non-tail recursion this host's stack holds,
    // with the depth guards lifted (a trap means the stack ran out).
    if only.as_deref() == Some("depth") {
        let n: usize = std::env::args()
            .nth(3)
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        lamedh::set_eval_depth_limit(usize::MAX / 2);
        lamedh::set_typed_call_depth_limit(usize::MAX / 2);
        let env = Environment::with_prelude_fresh();
        lamedh::eval_str("(defun td (n) (if (= n 0) 0 (+ 1 (td (- n 1)))))", &env).expect("td");
        lamedh::eval_str("(defun ud (n) (if (null n) 0 (+ 1 (ud (cdr n)))))", &env).expect("ud");
        let (kind, call) = match std::env::args().nth(4).as_deref() {
            Some("untyped") => ("untyped", format!("(ud (make-list {n} 1))")),
            _ => ("typed", format!("(td {n})")),
        };
        let r = lamedh::eval_str(&call, &env);
        println!("{kind} {n} {:?}", r.map(|v| lamedh::printer::print(&v)));
        return;
    }
    let want = |n: &str| only.as_deref().is_none_or(|o| o == n);
    if want("prelude") {
        println!(
            "prelude {:.2}",
            best(reps, || drop(Environment::with_prelude_fresh()))
        );
    }
    if want("stdlib") {
        println!(
            "stdlib {:.2}",
            best(reps, || drop(Environment::with_stdlib_fresh()))
        );
    }
    let env = Environment::with_stdlib_fresh();
    for (name, def, call) in WORKLOADS.iter().filter(|w| want(w.0)) {
        lamedh::eval_str(def, &env).expect("define");
        let ms = best(reps, || {
            lamedh::eval_str(call, &env).expect(name);
        });
        println!("{name} {ms:.2}");
    }
}
