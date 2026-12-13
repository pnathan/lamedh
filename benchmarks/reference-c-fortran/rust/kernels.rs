//! Reference Rust implementations of the lamedh benchmark kernels (same
//! algorithms and sizes as ../c/kernels.c). Built standalone with rustc, not
//! part of the workspace. Usage: kernels KERNEL REPS [setup-only].
//! Cons cells use Rc, the same ownership model as lamedh's runtime, so
//! lists/msort here measure refcounted allocation rather than an arena.
use std::hint::black_box as bb;
use std::rc::Rc;
use std::time::Instant;

#[inline(never)]
fn fib(n: i64) -> i64 { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
#[inline(never)]
fn ack(m: i64, n: i64) -> i64 {
    if m == 0 { n + 1 } else if n == 0 { ack(m - 1, 1) } else { ack(m - 1, ack(m, n - 1)) }
}
#[inline(never)]
fn tsum(n: i64, acc: i64) -> i64 { if n == 0 { acc } else { tsum(n - 1, acc + n) } }

#[inline(never)]
fn sieve(n: i64) -> i64 {
    let lim = (n + 1) as usize;
    let mut a = vec![0i64; lim];
    for k in 0..lim { a[k] = 0; }
    let mut c = 0;
    for i in 2..lim {
        if a[i] == 0 {
            c += 1;
            let mut j = i * i;
            while j < lim { a[j] = 1; j += i; }
        }
    }
    c
}
#[inline(never)]
fn prefix(n: usize, reps: i64) -> i64 {
    let mut a = vec![0i64; n];
    let mut tot = 0;
    for r in 0..reps {
        for i in 0..n { a[i] = ((i as i64 + r) * 7) % 13; }
        for i in 1..n { a[i] += a[i - 1]; }
        tot += a[n - 1];
    }
    tot
}
#[inline(never)]
fn mandel_iter(cx: f64, cy: f64) -> i64 {
    let (mut zx, mut zy, mut i) = (0.0f64, 0.0f64, 0);
    while i < 100 && zx * zx + zy * zy < 4.0 {
        let tx = zx * zx - zy * zy + cx;
        zy = 2.0 * (zx * zy) + cy;
        zx = tx;
        i += 1;
    }
    i
}
#[inline(never)]
fn mandel(n: i64) -> i64 {
    let fnn = n as f64;
    let mut c = 0;
    for y in 0..n {
        for x in 0..n {
            if mandel_iter(2.5 * (x as f64 / fnn) - 2.0, 2.5 * (y as f64 / fnn) - 1.25) == 100 { c += 1; }
        }
    }
    c
}
macro_rules! dot { ($name:ident, $t:ty) => {
    #[inline(never)]
    fn $name(a: &[$t], b: &[$t], reps: i64) -> $t {
        let mut s: $t = 0.0;
        for _ in 0..reps { for i in 0..a.len() { s += a[i] * b[i]; } }
        s
    }
}}
dot!(dot64, f64);
dot!(dot32, f32);
// One streaming pass per call (see c/kernels.c: an inner reps loop invites
// loop interchange, which turns saxpy into register arithmetic).
macro_rules! saxpy { ($name:ident, $pass:ident, $t:ty) => {
    #[inline(never)]
    fn $pass(y: &mut [$t], x: &[$t], k: $t) {
        for i in 0..y.len() { y[i] = k * x[i] + y[i]; }
    }
    #[inline(never)]
    fn $name(y: &mut [$t], x: &[$t], k: $t, reps: i64) -> $t {
        let n = y.len();
        for _ in 0..reps { $pass(bb(&mut *y), x, k); }
        y[7] + y[n / 2] + y[n - 1]
    }
}}
saxpy!(saxpy64, saxpy64_pass, f64);
saxpy!(saxpy32, saxpy32_pass, f32);

enum List { Nil, Cons(i64, Rc<List>) }
use List::*;
fn cons(a: i64, d: Rc<List>) -> Rc<List> { Rc::new(Cons(a, d)) }
fn build(mut n: i64, mut acc: Rc<List>) -> Rc<List> { while n != 0 { acc = cons(n, acc); n -= 1; } acc }
fn rev(mut l: &Rc<List>, mut acc: Rc<List>) -> Rc<List> {
    while let Cons(a, d) = &**l { acc = cons(*a, acc); l = d; }
    acc
}
fn drop_list(mut l: Rc<List>) {
    // iterative drop, so a 10^6 list does not overflow the stack
    while let Ok(Cons(_, d)) = Rc::try_unwrap(l) { l = d; }
}
#[inline(never)]
fn lists(n: i64, reps: i64) -> i64 {
    let mut tot = 0;
    for _ in 0..reps {
        let b = build(n, Rc::new(Nil));
        let r = rev(&b, Rc::new(Nil));
        drop_list(b);
        if let Cons(a, _) = &*r { tot += a; }
        drop_list(r);
    }
    tot
}
fn gen(mut n: i64, mut x: i64, mut acc: Rc<List>) -> Rc<List> {
    while n != 0 { acc = cons(x, acc); x = (x * 1664525 + 1013904223) % 4294967296; n -= 1; }
    acc
}
fn split(mut l: &Rc<List>) -> (Rc<List>, Rc<List>) {
    let (mut a, mut b) = (Rc::new(Nil), Rc::new(Nil));
    while let Cons(x, d) = &**l { let t = cons(*x, b); b = a; a = t; l = d; }
    (a, b)
}
fn merge(mut a: Rc<List>, mut b: Rc<List>) -> Rc<List> {
    let mut acc = Rc::new(Nil);
    loop {
        let (av, bv) = match (&*a, &*b) {
            (Nil, _) => return rev(&acc, b),
            (_, Nil) => return rev(&acc, a),
            (Cons(x, _), Cons(y, _)) => (*x, *y),
        };
        if bv < av {
            acc = cons(bv, acc);
            let n = if let Cons(_, d) = &*b { d.clone() } else { unreachable!() };
            b = n;
        } else {
            acc = cons(av, acc);
            let n = if let Cons(_, d) = &*a { d.clone() } else { unreachable!() };
            a = n;
        }
    }
}
fn msort(l: Rc<List>) -> Rc<List> {
    match &*l {
        Nil => l,
        Cons(_, d) if matches!(**d, Nil) => l,
        _ => { let (a, b) = split(&l); merge(msort(a), msort(b)) }
    }
}
fn check(mut l: &Rc<List>) -> i64 {
    let (mut prev, mut acc) = (0i64, 0i64);
    while let Cons(x, d) = &**l {
        if *x < prev { return -1; }
        prev = *x;
        acc = (acc * 31 + x) % 1000000007;
        l = d;
    }
    acc
}
#[inline(never)]
fn msort_run(n: i64) -> i64 {
    let s = msort(gen(n, 42, Rc::new(Nil)));
    let c = check(&s);
    drop_list(s);
    c
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let k = args[1].as_str();
    let reps: usize = args[2].parse().unwrap();
    let setup_only = args.get(3).map(|s| s == "setup-only").unwrap_or(false);
    let n = bb(65536usize);
    let (mut a64, mut b64) = (vec![0f64; n], vec![0f64; n]);
    let (mut a32, mut b32) = (vec![0f32; n], vec![0f32; n]);
    let mut ts = Vec::new();
    let mut prev = String::new();
    let mut res = String::new();
    for r in 0..reps {
        for i in 0..n { a64[i] = (i % 3) as f64; b64[i] = (i % 2) as f64; a32[i] = (i % 3) as f32; b32[i] = (i % 2) as f32; }
        let t0 = Instant::now();
        res = if setup_only { "skip".to_string() } else { match k {
            "fib" => fib(bb(32)).to_string(),
            "ack" => ack(bb(3), bb(8)).to_string(),
            "tailsum" => tsum(bb(10_000_000), 0).to_string(),
            "sieve" => { let mut t = 0; for _ in 0..bb(3) { t += sieve(bb(1_000_000)); } t.to_string() }
            "prefix" => prefix(bb(1_000_000), bb(3)).to_string(),
            "mandel" => mandel(bb(300)).to_string(),
            "lists" => lists(bb(1_000_000), bb(3)).to_string(),
            "msort" => msort_run(bb(100_000)).to_string(),
            "dot64" => format!("{:.1}", dot64(&a64, &b64, bb(100))),
            "dot32" => format!("{:.1}", dot32(&a32, &b32, bb(100))),
            "saxpy64" => format!("{:.1}", saxpy64(&mut b64, &a64, bb(2.0), bb(100))),
            "saxpy32" => format!("{:.1}", saxpy32(&mut b32, &a32, bb(2.0), bb(100))),
            _ => panic!("unknown kernel {}", k),
        }};
        ts.push(t0.elapsed().as_nanos() as i64);
        if r > 0 && res != prev { panic!("result changed"); }
        prev = res.clone();
    }
    ts.sort();
    println!("{k} {res} {} {}", ts[reps / 2], ts[0]);
}
