//! Consing and tree-structure benchmark suite, hand-written Rust reference.
//!
//! Two columns, both computing the same checksums as ../lisp/consing.lisp:
//! - `rust`: a minimal dynamically typed Lisp value, `V` (16 bytes: Nil, Int,
//!   Sym, or `Cons(Rc<(V, V)>)` = one 40-byte allocation per cons cell).
//!   Same algorithms as the Lisp source over the same structures, so the gap
//!   to Lamedh is representation + interpretation, not algorithm.
//! - `rust-vec` (`name@vec` lines): contiguous `Vec`/`Box`/`HashMap` code a
//!   Rust programmer would write instead.
//!
//! Usage: consing_bench [NAME...]; CONSING_ONESHOT=1 runs each once untimed.
use std::collections::HashMap;
use std::hint::black_box;
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone, PartialEq)]
enum V {
    Nil,
    Int(i64),
    Sym(u32),
    Cons(Rc<(V, V)>),
}
use V::*;

fn cons(a: V, d: V) -> V {
    Cons(Rc::new((a, d)))
}
impl V {
    fn car(&self) -> &V {
        match self {
            Cons(c) => &c.0,
            _ => &Nil,
        }
    }
    fn cdr(&self) -> &V {
        match self {
            Cons(c) => &c.1,
            _ => &Nil,
        }
    }
    fn int(&self) -> i64 {
        match self {
            Int(i) => *i,
            _ => panic!("not an int"),
        }
    }
    fn is_nil(&self) -> bool {
        matches!(self, Nil)
    }
    fn cadr(&self) -> &V {
        self.cdr().car()
    }
    fn cddr(&self) -> &V {
        self.cdr().cdr()
    }
    fn caddr(&self) -> &V {
        self.cddr().car()
    }
    fn cadddr(&self) -> &V {
        self.cddr().cdr().car()
    }
}
fn list(items: &[V]) -> V {
    items.iter().rev().fold(Nil, |acc, x| cons(x.clone(), acc))
}

// Symbols: a tiny interner; well-known ids first.
const S_PLUS: u32 = 0;
const S_MINUS: u32 = 1;
const S_TIMES: u32 = 2;
const S_DIV: u32 = 3;
const S_X: u32 = 4;
const S_R: u32 = 5;
const S_B: u32 = 6;
struct Interner {
    map: HashMap<String, u32>,
}
impl Interner {
    fn new() -> Self {
        let mut i = Interner {
            map: HashMap::new(),
        };
        for s in ["+", "-", "*", "/", "X", "R", "B", "A", "Y", "ERROR"] {
            i.intern(s);
        }
        i
    }
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.map.get(s) {
            return id;
        }
        let id = self.map.len() as u32;
        self.map.insert(s.to_string(), id);
        id
    }
}

// ---- harness -----------------------------------------------------------------
const TARGET_NS: u128 = 100_000_000;
fn emit(name: &str, blk: usize, ops: u64, ns: u128, chk: i64) {
    println!("RESULT {name} {blk} {ops} {ns} {chk}");
}
fn bench(name: &str, ops: u64, f: &mut dyn FnMut() -> i64) {
    if std::env::var_os("CONSING_ONESHOT").is_some() {
        emit(name, 0, ops, 0, f());
        return;
    }
    black_box(f()); // warmup
    for blk in 0..3 {
        let t0 = Instant::now();
        let mut iters = 0u64;
        loop {
            let chk = black_box(f());
            iters += 1;
            let el = t0.elapsed().as_nanos();
            if el >= TARGET_NS {
                emit(name, blk, ops * iters, el, chk);
                break;
            }
        }
    }
}

// ---- helpers (same as the Lisp) ---------------------------------------------------
fn lcg(x: i64) -> i64 {
    (x * 1664525 + 1013904223).rem_euclid(4294967296)
}
fn rand_vec(n: usize, mut x: i64) -> Vec<i64> {
    // (rand-list n x nil) conses x, lcg(x), ... so the list is reversed.
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(x);
        x = lcg(x);
    }
    v.reverse();
    v
}
fn vlist(xs: &[i64]) -> V {
    xs.iter().rev().fold(Nil, |acc, &x| cons(Int(x), acc))
}
fn iota(n: i64) -> V {
    let mut acc = Nil;
    for k in (1..=n).rev() {
        acc = cons(Int(k), acc);
    }
    acc
}
fn rev(mut l: &V, mut acc: V) -> V {
    while let Cons(c) = l {
        acc = cons(c.0.clone(), acc);
        l = &c.1;
    }
    acc
}
fn lhash(mut l: &V) -> i64 {
    let mut acc = 0i64;
    while let Cons(c) = l {
        acc = (acc * 31 + c.0.int()).rem_euclid(1000000007);
        l = &c.1;
    }
    acc
}
fn lhash_slice(xs: &[i64]) -> i64 {
    xs.iter()
        .fold(0, |acc, &x| (acc * 31 + x).rem_euclid(1000000007))
}
fn tsize(e: &V) -> i64 {
    match e {
        Cons(c) => 1 + tsize(&c.0) + tsize(&c.1),
        _ => 1,
    }
}
fn length(mut l: &V) -> i64 {
    let mut n = 0;
    while let Cons(c) = l {
        n += 1;
        l = &c.1;
    }
    n
}
fn map(l: &V, f: impl Fn(&V) -> V) -> V {
    let mut out = Nil;
    let mut p = l;
    while let Cons(c) = p {
        out = cons(f(&c.0), out);
        p = &c.1;
    }
    rev(&out, Nil)
}
fn filter(l: &V, f: impl Fn(&V) -> bool) -> V {
    let mut out = Nil;
    let mut p = l;
    while let Cons(c) = p {
        if f(&c.0) {
            out = cons(c.0.clone(), out);
        }
        p = &c.1;
    }
    rev(&out, Nil)
}
fn append(a: &V, b: &V) -> V {
    rev(&rev(a, Nil), b.clone())
}
fn nth(mut i: i64, mut l: &V) -> &V {
    while i > 0 {
        l = l.cdr();
        i -= 1;
    }
    l.car()
}
fn veq(a: &V, b: &V) -> bool {
    a == b // derived PartialEq: structural, recursive on car and cdr
}

fn split(l: &V) -> (V, V) {
    let (mut a, mut b) = (Nil, Nil);
    let mut p = l;
    while let Cons(c) = p {
        let na = cons(c.0.clone(), b);
        b = a;
        a = na;
        p = &c.1;
    }
    // (split l a b) -> (split (cdr l) (cons (car l) b) a): returns (a . b)
    (a, b)
}
fn merge2(mut a: &V, mut b: &V) -> V {
    let mut acc = Nil;
    loop {
        if a.is_nil() {
            return rev(&acc, b.clone());
        }
        if b.is_nil() {
            return rev(&acc, a.clone());
        }
        if b.car().int() < a.car().int() {
            acc = cons(b.car().clone(), acc);
            b = b.cdr();
        } else {
            acc = cons(a.car().clone(), acc);
            a = a.cdr();
        }
    }
}
fn msort(l: &V) -> V {
    if l.is_nil() || l.cdr().is_nil() {
        return l.clone();
    }
    let (a, b) = split(l);
    merge2(&msort(&a), &msort(&b))
}

// ---- trees ---------------------------------------------------------------------
fn bt_make(d: u32) -> V {
    if d == 0 {
        cons(Nil, Nil)
    } else {
        cons(bt_make(d - 1), bt_make(d - 1))
    }
}
fn bt_check(t: &V) -> i64 {
    if t.car().is_nil() {
        1
    } else {
        1 + bt_check(t.car()) + bt_check(t.cdr())
    }
}
struct BoxTree(Option<Box<(BoxTree, BoxTree)>>);
fn bb_make(d: u32) -> BoxTree {
    if d == 0 {
        BoxTree(None)
    } else {
        BoxTree(Some(Box::new((bb_make(d - 1), bb_make(d - 1)))))
    }
}
fn bb_check(t: &BoxTree) -> i64 {
    match &t.0 {
        None => 1,
        Some(b) => 1 + bb_check(&b.0) + bb_check(&b.1),
    }
}
fn binary_trees(maxd: u32, make: &dyn Fn(u32) -> i64) -> i64 {
    let stretch = make(maxd + 1);
    let mut acc = 0;
    let mut d = 4;
    while d <= maxd {
        for _ in 0..(1i64 << (maxd - d + 4)) {
            acc += make(d);
        }
        d += 2;
    }
    stretch + acc + make(maxd)
}

fn bst_insert(t: &V, k: i64) -> V {
    match t {
        Nil => cons(Int(k), cons(Nil, Nil)),
        _ => {
            let key = t.car().int();
            if k < key {
                cons(
                    t.car().clone(),
                    cons(bst_insert(t.cadr(), k), t.cddr().clone()),
                )
            } else if key < k {
                cons(
                    t.car().clone(),
                    cons(t.cadr().clone(), bst_insert(t.cddr(), k)),
                )
            } else {
                t.clone()
            }
        }
    }
}
fn bst_find(mut t: &V, k: i64) -> i64 {
    loop {
        if t.is_nil() {
            return 0;
        }
        let key = t.car().int();
        if k < key {
            t = t.cadr();
        } else if key < k {
            t = t.cddr();
        } else {
            return 1;
        }
    }
}
fn bst_sum(t: &V) -> i64 {
    if t.is_nil() {
        0
    } else {
        t.car().int() + bst_sum(t.cadr()) + bst_sum(t.cddr())
    }
}

fn red_p(n: &V) -> bool {
    matches!(n.car(), Sym(S_R))
}
fn mk(c: u32, l: V, k: V, r: V) -> V {
    list(&[Sym(c), l, k, r])
}
fn is_b(c: &V) -> bool {
    matches!(c, Sym(S_B))
}
fn balance(c: &V, l: V, k: V, r: V) -> V {
    if is_b(c) && red_p(&l) && red_p(l.cadr()) {
        let ll = l.cadr();
        return mk(
            S_R,
            mk(
                S_B,
                ll.cadr().clone(),
                ll.caddr().clone(),
                ll.cadddr().clone(),
            ),
            l.caddr().clone(),
            mk(S_B, l.cadddr().clone(), k, r),
        );
    }
    if is_b(c) && red_p(&l) && red_p(l.cadddr()) {
        let lr = l.cadddr();
        return mk(
            S_R,
            mk(S_B, l.cadr().clone(), l.caddr().clone(), lr.cadr().clone()),
            lr.caddr().clone(),
            mk(S_B, lr.cadddr().clone(), k, r),
        );
    }
    if is_b(c) && red_p(&r) && red_p(r.cadr()) {
        let rl = r.cadr();
        return mk(
            S_R,
            mk(S_B, l, k, rl.cadr().clone()),
            rl.caddr().clone(),
            mk(
                S_B,
                rl.cadddr().clone(),
                r.caddr().clone(),
                r.cadddr().clone(),
            ),
        );
    }
    if is_b(c) && red_p(&r) && red_p(r.cadddr()) {
        let rr = r.cadddr();
        return mk(
            S_R,
            mk(S_B, l, k, r.cadr().clone()),
            r.caddr().clone(),
            mk(
                S_B,
                rr.cadr().clone(),
                rr.caddr().clone(),
                rr.cadddr().clone(),
            ),
        );
    }
    list(&[c.clone(), l, k, r])
}
fn rb_ins(n: &V, k: i64) -> V {
    if n.is_nil() {
        return mk(S_R, Nil, Int(k), Nil);
    }
    let key = n.caddr().int();
    if k < key {
        balance(
            n.car(),
            rb_ins(n.cadr(), k),
            n.caddr().clone(),
            n.cadddr().clone(),
        )
    } else if key < k {
        balance(
            n.car(),
            n.cadr().clone(),
            n.caddr().clone(),
            rb_ins(n.cadddr(), k),
        )
    } else {
        n.clone()
    }
}
fn rb_insert(n: &V, k: i64) -> V {
    let s = rb_ins(n, k);
    mk(S_B, s.cadr().clone(), s.caddr().clone(), s.cadddr().clone())
}
fn rb_find(mut n: &V, k: i64) -> i64 {
    loop {
        if n.is_nil() {
            return 0;
        }
        let key = n.caddr().int();
        if k < key {
            n = n.cadr();
        } else if key < k {
            n = n.cadddr();
        } else {
            return 1;
        }
    }
}
fn rb_sum(n: &V) -> i64 {
    if n.is_nil() {
        0
    } else {
        n.caddr().int() + rb_sum(n.cadr()) + rb_sum(n.cadddr())
    }
}
fn rb_depth(n: &V) -> i64 {
    if n.is_nil() {
        0
    } else {
        1 + rb_depth(n.cadr()).max(rb_depth(n.cadddr()))
    }
}

// ---- symbolic --------------------------------------------------------------------
fn deriv(a: &V) -> V {
    match a {
        Cons(_) => {}
        Sym(S_X) => return Int(1),
        _ => return Int(0),
    }
    match a.car() {
        Sym(S_PLUS) => cons(Sym(S_PLUS), map(a.cdr(), deriv)),
        Sym(S_MINUS) => cons(Sym(S_MINUS), map(a.cdr(), deriv)),
        Sym(S_TIMES) => list(&[
            Sym(S_TIMES),
            a.clone(),
            cons(
                Sym(S_PLUS),
                map(a.cdr(), |x| list(&[Sym(S_DIV), deriv(x), x.clone()])),
            ),
        ]),
        Sym(S_DIV) => list(&[
            Sym(S_MINUS),
            list(&[Sym(S_DIV), deriv(a.cadr()), a.caddr().clone()]),
            list(&[
                Sym(S_DIV),
                a.cadr().clone(),
                list(&[
                    Sym(S_TIMES),
                    a.caddr().clone(),
                    a.caddr().clone(),
                    deriv(a.caddr()),
                ]),
            ]),
        ]),
        _ => Sym(9),
    }
}
fn is_num(v: &V) -> bool {
    matches!(v, Int(_))
}
fn nary(op: u32, args: V) -> V {
    if args.is_nil() {
        Int(if op == S_PLUS { 0 } else { 1 })
    } else if args.cdr().is_nil() {
        args.car().clone()
    } else {
        cons(Sym(op), args)
    }
}
fn non_nums(l: &V) -> V {
    filter(l, |x| !is_num(x))
}
fn fold_nums(l: &V, init: i64, f: impl Fn(i64, i64) -> i64) -> i64 {
    let mut acc = init;
    let mut p = l;
    while let Cons(c) = p {
        if let Int(i) = c.0 {
            acc = f(acc, i);
        }
        p = &c.1;
    }
    acc
}
fn simp_op(op: &V, args: V) -> V {
    match op {
        Sym(S_PLUS) => {
            let s = fold_nums(&args, 0, |a, b| a + b);
            let o = non_nums(&args);
            nary(
                S_PLUS,
                if s == 0 {
                    o
                } else {
                    append(&o, &list(&[Int(s)]))
                },
            )
        }
        Sym(S_TIMES) => {
            let p = fold_nums(&args, 1, |a, b| a * b);
            let o = non_nums(&args);
            if p == 0 {
                Int(0)
            } else if p == 1 {
                nary(S_TIMES, o)
            } else {
                nary(S_TIMES, cons(Int(p), o))
            }
        }
        Sym(S_MINUS) => {
            let (a0, a1) = (args.car(), args.cadr());
            if args.cdr().is_nil() {
                if let Int(i) = a0 {
                    Int(-i)
                } else {
                    list(&[Sym(S_MINUS), a0.clone()])
                }
            } else if let (Int(x), Int(y)) = (a0, a1) {
                Int(x - y)
            } else if *a1 == Int(0) {
                a0.clone()
            } else if a0 == a1 {
                Int(0)
            } else {
                cons(Sym(S_MINUS), args.clone())
            }
        }
        Sym(S_DIV) => {
            let (a0, a1) = (args.car(), args.cadr());
            if *a0 == Int(0) {
                Int(0)
            } else if *a1 == Int(1) {
                a0.clone()
            } else if a0 == a1 {
                Int(1)
            } else {
                cons(Sym(S_DIV), args.clone())
            }
        }
        _ => cons(op.clone(), args),
    }
}
fn simp(e: &V) -> V {
    match e {
        Cons(_) => simp_op(e.car(), map(e.cdr(), simp)),
        _ => e.clone(),
    }
}
fn read_expr(s: &str, it: &mut Interner) -> V {
    // Tiny reader for the two quoted expressions in the source.
    fn rd(toks: &[String], pos: &mut usize, it: &mut Interner) -> V {
        let t = &toks[*pos];
        *pos += 1;
        if t == "(" {
            let mut items = vec![];
            while toks[*pos] != ")" {
                items.push(rd(toks, pos, it));
            }
            *pos += 1;
            list(&items)
        } else if let Ok(i) = t.parse::<i64>() {
            Int(i)
        } else {
            Sym(it.intern(&t.to_uppercase()))
        }
    }
    let toks: Vec<String> = s
        .replace('(', " ( ")
        .replace(')', " ) ")
        .split_whitespace()
        .map(String::from)
        .collect();
    rd(&toks, &mut 0, it)
}

fn assq<'a>(k: &V, mut al: &'a V) -> &'a V {
    while let Cons(c) = al {
        if c.0.car() == k {
            return &c.0;
        }
        al = &c.1;
    }
    &Nil
}

fn main() {
    // Same 512 MiB stack as lamedh::with_large_stack (deep recursive drops).
    std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn run() {
    if let Ok(n) = std::env::var("CONSING_MEM") {
        let l = iota(n.parse().unwrap());
        println!("{}", length(&l));
        std::mem::forget(l); // exit without a deep recursive drop touching stack pages
        return;
    }
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let sel = |n: &str| argv.is_empty() || argv.iter().any(|a| a == n);
    let mut it = Interner::new();
    let n = 200_000i64;
    let xs = iota(n);
    let ys = iota(n);
    let short = iota(10);
    let xv: Vec<i64> = (1..=n).collect();
    let rsv = rand_vec(50000, 42);
    let rs = vlist(&rsv);
    macro_rules! b {
        ($name:expr, $ops:expr, $body:expr) => {
            if sel($name.split('@').next().unwrap()) {
                bench($name, $ops as u64, &mut || $body);
            }
        };
    }
    b!("cons-build", n, {
        let mut acc = Nil;
        for k in (1..=n).rev() {
            acc = cons(Int(k), acc);
        }
        acc.car().int()
    });
    b!("cons-build@vec", n, {
        let v: Vec<i64> = (1..=n).collect();
        black_box(&v);
        v[0]
    });
    b!("length", n, length(black_box(&xs)));
    b!("length@vec", n, black_box(&xv).len() as i64);
    b!("reverse", n, rev(&xs, Nil).car().int());
    b!("reverse-lisp", n, rev(&xs, Nil).car().int());
    b!("reverse@vec", n, {
        let v: Vec<i64> = xv.iter().rev().copied().collect();
        v[0]
    });
    b!("append", n, length(&append(&xs, &short)));
    b!("append@vec", n, {
        let mut v = xv.clone();
        v.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        v.len() as i64
    });
    b!("mapcar", n, map(&xs, |x| Int(x.int() + 1)).car().int());
    b!("mapcar@vec", n, {
        let v: Vec<i64> = xv.iter().map(|x| x + 1).collect();
        v[0]
    });
    b!("filter", n, filter(&xs, |x| x.int() % 2 == 0).car().int());
    b!("filter@vec", n, {
        let v: Vec<i64> = xv.iter().copied().filter(|x| x % 2 == 0).collect();
        v[0]
    });
    b!("fold", n, {
        let mut acc = 0;
        let mut p = &xs;
        while let Cons(c) = p {
            acc += c.0.int();
            p = &c.1;
        }
        acc
    });
    b!("fold@vec", n, black_box(&xv).iter().sum::<i64>());
    let xs1k = iota(1000);
    b!(
        "nth",
        1000,
        (0..1000).map(|i| nth(i, &xs1k).int()).sum::<i64>()
    );
    b!("sort", 50000, {
        let mut v: Vec<i64> = {
            let mut v = vec![];
            let mut p = &rs;
            while let Cons(c) = p {
                v.push(c.0.int());
                p = &c.1;
            }
            v
        };
        v.sort();
        lhash(&vlist(&v))
    });
    b!("sort@vec", 50000, {
        let mut v = rsv.clone();
        v.sort_unstable();
        lhash_slice(&v)
    });
    b!("msort", 50000, lhash(&msort(&rs)));
    b!("equal", n, veq(&xs, &ys) as i64);
    let bt_ops = binary_trees(12, &|d| bt_check(&bt_make(d)));
    b!(
        "binary-trees",
        bt_ops,
        binary_trees(12, &|d| bt_check(&bt_make(d)))
    );
    b!(
        "binary-trees@vec",
        bt_ops,
        binary_trees(12, &|d| bb_check(&bb_make(d)))
    );
    let tkeys = rand_vec(20000, 7);
    let bst = tkeys.iter().fold(Nil, |t, &k| bst_insert(&t, k));
    b!(
        "bst-insert",
        20000,
        bst_sum(&tkeys.iter().fold(Nil, |t, &k| bst_insert(&t, k)))
    );
    b!(
        "bst-lookup",
        20000,
        tkeys.iter().map(|&k| bst_find(&bst, k)).sum::<i64>()
    );
    b!("bst-fold", 20000, bst_sum(&bst));
    let btm: std::collections::BTreeMap<i64, ()> = tkeys.iter().map(|&k| (k, ())).collect();
    b!("bst-insert@vec", 20000, {
        let m: std::collections::BTreeMap<i64, ()> = tkeys.iter().map(|&k| (k, ())).collect();
        m.keys().sum::<i64>()
    });
    b!(
        "bst-lookup@vec",
        20000,
        tkeys.iter().filter(|k| btm.contains_key(k)).count() as i64
    );
    b!("bst-fold@vec", 20000, btm.keys().sum::<i64>());
    let rb = tkeys.iter().fold(Nil, |t, &k| rb_insert(&t, k));
    b!("rb-insert", 20000, {
        let t = tkeys.iter().fold(Nil, |t, &k| rb_insert(&t, k));
        rb_sum(&t) + 1_000_000_000_000_000 * rb_depth(&t)
    });
    b!(
        "rb-lookup",
        20000,
        tkeys.iter().map(|&k| rb_find(&rb, k)).sum::<i64>()
    );
    let dexpr = read_expr("(+ (* 3 x x) (* a x x) (* b x) 5)", &mut it);
    b!(
        "deriv",
        100,
        (0..100).map(|_| tsize(&deriv(&dexpr))).sum::<i64>()
    );
    let sexpr = deriv(&read_expr(
        "(+ (* 3 x x x) (* a x x) (* b x) (/ (* x x) (+ x 1)) (- (* x y) 7) 5)",
        &mut it,
    ));
    b!(
        "simplify",
        100,
        (0..100).map(|_| tsize(&simp(&sexpr))).sum::<i64>()
    );

    let keys = |it: &mut Interner, k: usize| -> Vec<u32> {
        (0..k).map(|i| it.intern(&format!("K{i}"))).collect()
    };
    let mkal = |ks: &[u32]| {
        list(
            &ks.iter()
                .enumerate()
                .map(|(i, &s)| cons(Sym(s), Int(i as i64)))
                .collect::<Vec<_>>(),
        )
    };
    let k16 = keys(&mut it, 16);
    let a16 = mkal(&k16);
    let k256 = keys(&mut it, 256);
    let a256 = mkal(&k256);
    b!(
        "alist-16",
        16,
        k16.iter()
            .map(|&s| assq(&Sym(s), &a16).cdr().int())
            .sum::<i64>()
    );
    b!(
        "alist-256",
        256,
        k256.iter()
            .map(|&s| assq(&Sym(s), &a256).cdr().int())
            .sum::<i64>()
    );
    let hn = 20000usize;
    let hsyms = keys(&mut it, hn);
    let hints: Vec<i64> = (0..hn as i64)
        .rev()
        .map(|i| (i * 2654435761).rem_euclid(4294967296))
        .collect();
    let fill_s = || {
        let mut h = HashMap::new();
        for (i, &s) in hsyms.iter().enumerate() {
            h.insert(s, i as i64);
        }
        h
    };
    let fill_i = || {
        let mut h = HashMap::new();
        for (i, &k) in hints.iter().enumerate() {
            h.insert(k, i as i64);
        }
        h
    };
    let hsym = fill_s();
    let hint = fill_i();
    b!("hash-put-sym", hn, {
        let h = fill_s();
        k16.iter().map(|s| h[s]).sum::<i64>()
    });
    b!(
        "hash-get-sym",
        hn,
        hsyms.iter().map(|s| hsym[s]).sum::<i64>()
    );
    b!("hash-put-int", hn, {
        let h = fill_i();
        hints[..16].iter().map(|k| h[k]).sum::<i64>()
    });
    b!(
        "hash-get-int",
        hn,
        hints.iter().map(|k| hint[k]).sum::<i64>()
    );
    let hstrs: Vec<String> = (0..hn).map(|i| format!("K{i}")).collect();
    let k0 = hsyms[0];
    b!(
        "intern",
        hn,
        hstrs.iter().filter(|s| it.intern(s) == k0).count() as i64
    );
    b!(
        "numstr",
        hn,
        (0..hn).map(|i| format!("K{i}").len() as i64).sum::<i64>()
    );

    if sel("drop-1m") && std::env::var_os("CONSING_ONESHOT").is_none() {
        for (tag, vec) in [("drop-1m", false), ("drop-1m@vec", true)] {
            for blk in 0..3 {
                let mut el = 0u128;
                for _ in 0..3 {
                    if vec {
                        let v: Vec<i64> = (1..=1_000_000).collect();
                        let t0 = Instant::now();
                        drop(black_box(v));
                        el += t0.elapsed().as_nanos();
                    } else {
                        let l = iota(1_000_000);
                        let t0 = Instant::now();
                        drop(black_box(l));
                        el += t0.elapsed().as_nanos();
                    }
                }
                emit(tag, blk, 3_000_000, el, 1_000_000);
            }
        }
    }
}
