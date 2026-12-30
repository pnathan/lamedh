// Gated OFF by default (see the `fuzz` feature in Cargo.toml): this whole
// binary is a minutes-long randomized fuzz battery. `cargo test` compiles it
// to nothing; `cargo test --features fuzz` (the ship gauntlet + CI, in
// release) runs it. `BRUTAL=1` still scales every batch to its deep sweep.
#![cfg(feature = "fuzz")]

//! # Brutal correctness suite
//!
//! A ruthless, randomized **differential + metamorphic** correctness harness for
//! Lamedh's execution tiers. The interpreter is growing a typed JIT (type
//! inference, closure compilation, a native Cranelift backend, and — soon —
//! multithreading). Each of those tiers is a *separate implementation of the
//! same semantics*, and the only way a soundness bug survives is if every tier
//! agrees on a wrong answer. This suite makes that vanishingly unlikely by
//! cross-checking the tiers against each other **and** against an independent
//! reference oracle, over millions of generated cases.
//!
//! This is deliberately **not** a fast CI gate. It is a heavy correctness
//! instrument. Crank the volume with environment variables:
//!
//! ```text
//! BRUTAL_PROGRAMS=20000 BRUTAL_INPUTS=64 cargo test --test brutal_correctness -- --nocapture
//! BRUTAL=1 cargo test --release --test brutal_correctness          # ~millions of cases
//! BRUTAL=1 cargo test --release --features jit --test brutal_correctness   # + native tier
//! ```
//!
//! ## What is checked
//!
//! For every randomly generated *well-typed* program (a DAG of `defun-typed`
//! functions over `int64`/`float64`/`bool`) and every random input vector we
//! run, and force into agreement, **four independent evaluators**:
//!
//! 1. the **compiled edition** (`Jit::compile_all` + `call`) — the closure tree
//!    by default, or, under `--features jit`, the **native Cranelift** code;
//! 2. the **typed-core reference interpreter** (`Jit::deoptimize_all` + `call`),
//! 3. the **tracing interpreter** (`Jit::trace_call`, a third code path), and
//! 4. an **independent Rust oracle** that interprets the generator's own AST
//!    with the exact documented semantics (wrapping integer arithmetic,
//!    `/`/`mod`-by-zero signals, IEEE-754 `float64`).
//!
//! Float results are compared **bit-for-bit** (catching `-0.0`/rounding bugs),
//! except that any NaN equals any NaN (payload bits are not language semantics
//! and the native backend may canonicalise them differently).
//!
//! On top of N-way agreement we assert:
//! - **structural soundness** of every lowered typed-core tree (`verify_core`):
//!   no out-of-bounds slot or callee id can hide until a lucky input hits it;
//! - **trace determinism**: tracing the same call twice yields an identical log,
//!   and the log's final word equals the returned value;
//! - **metamorphic laws**: deopt/recompile idempotence, redefinition propagation
//!   through call cells, and source-optimizer semantic preservation;
//! - **abstract-interpretation soundness**: an interval domain over-approximates
//!   the concrete result whenever the analysis proves no overflow occurs;
//! - **configuration agreement** (#813): every definition form, with and without
//!   a fuel budget and with each source optimizer, gives the same value, error
//!   and `OVERFLOW` flag;
//! - **untyped/typed cross-tier agreement** on the pure-arithmetic overlap, where
//!   the tree-walking interpreter and the JIT must compute the same word;
//! - **string correctness** for the untyped tree-walker: random `concat`/`index`
//!   expressions vs an independent string oracle, plus the algebraic laws those
//!   ops obey (associativity via the oracle, empty-string identity, char
//!   indexing, out-of-bounds erroring, and reflexive structural `equal`).

use lamedh::environment::Environment;
use lamedh::eval_str;
use lamedh::jit::{Jit, Value, core_node_count, verify_core};
use lamedh::reader::read;

// ===========================================================================
// Deterministic PRNG (SplitMix64). No external deps; reproducible by seed.
// ===========================================================================

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `[0, n)` (n > 0).
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    fn bool(&mut self) -> bool {
        self.next_u64() & 1 == 0
    }
    /// A "nasty" i64: biased toward boundary values that break naive arithmetic.
    fn nasty_i64(&mut self) -> i64 {
        match self.below(12) {
            0 => 0,
            1 => 1,
            2 => -1,
            3 => i64::MAX,
            4 => i64::MIN,
            5 => i64::MAX - 1,
            6 => i64::MIN + 1,
            7 => 2,
            8 => -2,
            9 => (self.next_u64() % 1_000) as i64 - 500,
            10 => 3_037_000_500, // ~sqrt(i64::MAX); squares overflow
            _ => self.next_u64() as i64,
        }
    }
    /// A "nasty" f64: boundary values that break naive float code, plus a few
    /// finite ones. Includes NaN, ±∞, ±0, subnormals, and the f64 extremes.
    fn nasty_f64(&mut self) -> f64 {
        match self.below(16) {
            0 => 0.0,
            1 => -0.0,
            2 => 1.0,
            3 => -1.0,
            4 => 0.5,
            5 => f64::INFINITY,
            6 => f64::NEG_INFINITY,
            7 => f64::NAN,
            8 => f64::MIN_POSITIVE,
            9 => f64::MAX,
            10 => f64::MIN,
            11 => 1e300,
            12 => -1e-300,
            13 => 4.9e-324, // smallest subnormal
            14 => (self.next_u64() % 2_000) as f64 / 8.0 - 125.0,
            _ => f64::from_bits(self.next_u64()),
        }
    }
}

// ===========================================================================
// The generator's own AST + an INDEPENDENT reference oracle.
//
// This AST is rendered to `defun-typed` source for the JIT, and *separately*
// interpreted in Rust by `OType`-aware evaluation here. Two implementations of
// the same semantics ⇒ a true differential oracle.
// ===========================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GTy {
    Int,
    Bool,
    Float,
}

impl GTy {
    fn lisp(self) -> &'static str {
        match self {
            GTy::Int => "int64",
            GTy::Bool => "bool",
            GTy::Float => "float64",
        }
    }
}

/// A reader-and-oracle-safe float literal: `(value, source-text)` pairs chosen so
/// the rendered text parses back to *exactly* `value` (no round-trip drift).
/// Non-finite and signed-zero values enter only through call arguments, never as
/// literals (the reader has no `inf`/`NaN` syntax).
const FLOAT_LITS: &[(f64, &str)] = &[
    (0.0, "0.0"),
    (1.0, "1.0"),
    (2.0, "2.0"),
    (-1.0, "-1.0"),
    (0.5, "0.5"),
    (-0.5, "-0.5"),
    (0.25, "0.25"),
    (3.0, "3.0"),
    (-4.0, "-4.0"),
    (10.0, "10.0"),
    (100.0, "100.0"),
    (-2.5, "-2.5"),
];

#[derive(Clone, Copy, Debug)]
enum IBin {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}
#[derive(Clone, Copy, Debug)]
enum ICmp {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

#[derive(Clone, Debug)]
enum E {
    LitI(i64),
    LitB(bool),
    LitF(f64, &'static str), // (value, reader-safe source text)
    Var(String),
    Bin(IBin, Box<E>, Box<E>),
    Cmp(ICmp, Box<E>, Box<E>),
    Not(Box<E>),
    And(Box<E>, Box<E>),
    Or(Box<E>, Box<E>),
    If(Box<E>, Box<E>, Box<E>),
    Let(String, GTy, Box<E>, Box<E>),
    /// A parallel `let` of several bindings (#789): every init is evaluated in
    /// the outer scope.
    LetPar(Vec<(String, GTy, E)>, Box<E>),
    Call(usize, Vec<E>), // callee index into the program's function table
}

#[derive(Clone)]
struct FnDef {
    name: String,
    params: Vec<(String, GTy)>,
    ret: GTy,
    body: E,
}

/// A boxed reference value the oracle computes in.
#[derive(Clone, Copy, Debug)]
enum OVal {
    I(i64),
    B(bool),
    F(f64),
}

impl OVal {
    fn to_value(self) -> Value {
        match self {
            OVal::I(n) => Value::Int(n),
            OVal::B(b) => Value::Bool(b),
            OVal::F(f) => Value::Float(f),
        }
    }
}

/// An integer division by zero: the program signals and has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DivByZero;

/// The reference oracle: interpret `e` with `scope` (name→value) over the whole
/// program `prog` (so `Call`s resolve to earlier functions). Semantics mirror
/// `jit::eval_core` exactly: wrapping integer arithmetic, `/`/`mod` by zero
/// ends the whole evaluation with [`DivByZero`],
/// `MIN/-1` wraps (div) / yields 0 (mod), short-circuit `and`/`or`.
fn oracle(e: &E, scope: &mut Vec<(String, OVal)>, prog: &[FnDef]) -> Result<OVal, DivByZero> {
    Ok(match e {
        E::LitI(n) => OVal::I(*n),
        E::LitB(b) => OVal::B(*b),
        E::LitF(f, _) => OVal::F(*f),
        E::Var(name) => scope
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .unwrap_or_else(|| panic!("oracle: unbound var {name}")),
        // Arithmetic is operand-type directed (exactly like the JIT elaborator):
        // both operands int ⇒ wrapping int op; both float ⇒ IEEE f64 op.
        E::Bin(op, a, b) => match (oracle(a, scope, prog)?, oracle(b, scope, prog)?) {
            (OVal::I(x), OVal::I(y)) => OVal::I(match op {
                IBin::Add => x.wrapping_add(y),
                IBin::Sub => x.wrapping_sub(y),
                IBin::Mul => x.wrapping_mul(y),
                IBin::Div => {
                    if y == 0 {
                        return Err(DivByZero);
                    } else {
                        x.wrapping_div(y)
                    }
                }
                IBin::Mod => {
                    // Euclidean, matching the evaluator's MOD (#280); the
                    // MIN % -1 intermediate overflow yields the exact 0.
                    if y == 0 {
                        return Err(DivByZero);
                    } else {
                        x.checked_rem_euclid(y).unwrap_or(0)
                    }
                }
            }),
            (OVal::F(x), OVal::F(y)) => OVal::F(match op {
                IBin::Add => x + y,
                IBin::Sub => x - y,
                IBin::Mul => x * y,
                IBin::Div => x / y,
                IBin::Mod => x % y, // unreachable: float mod is type-rejected
            }),
            (a, b) => panic!("oracle: ill-typed Bin operands {a:?} {b:?}"),
        },
        E::Cmp(op, a, b) => {
            let r = match (oracle(a, scope, prog)?, oracle(b, scope, prog)?) {
                (OVal::I(x), OVal::I(y)) => cmp(*op, x, y),
                (OVal::F(x), OVal::F(y)) => cmp(*op, x, y),
                (a, b) => panic!("oracle: ill-typed Cmp operands {a:?} {b:?}"),
            };
            OVal::B(r)
        }
        E::Not(a) => OVal::B(!oracle_b(a, scope, prog)?),
        E::And(a, b) => OVal::B(oracle_b(a, scope, prog)? && oracle_b(b, scope, prog)?),
        E::Or(a, b) => OVal::B(oracle_b(a, scope, prog)? || oracle_b(b, scope, prog)?),
        E::If(c, t, f) => {
            if oracle_b(c, scope, prog)? {
                oracle(t, scope, prog)?
            } else {
                oracle(f, scope, prog)?
            }
        }
        E::Let(name, _ty, init, body) => {
            let v = oracle(init, scope, prog)?;
            scope.push((name.clone(), v));
            let r = oracle(body, scope, prog)?;
            scope.pop();
            r
        }
        E::LetPar(bindings, body) => {
            let vals: Vec<(String, OVal)> = bindings
                .iter()
                .map(|(name, _, init)| Ok((name.clone(), oracle(init, scope, prog)?)))
                .collect::<Result<_, DivByZero>>()?;
            let outer = scope.len();
            scope.extend(vals);
            let r = oracle(body, scope, prog)?;
            scope.truncate(outer);
            r
        }
        E::Call(idx, args) => {
            let callee = &prog[*idx];
            let mut callee_scope: Vec<(String, OVal)> = Vec::new();
            for ((pname, _pty), a) in callee.params.iter().zip(args) {
                let v = oracle(a, scope, prog)?;
                callee_scope.push((pname.clone(), v));
            }
            oracle(&callee.body, &mut callee_scope, prog)?
        }
    })
}
fn cmp<T: PartialOrd>(op: ICmp, x: T, y: T) -> bool {
    match op {
        ICmp::Lt => x < y,
        ICmp::Gt => x > y,
        ICmp::Le => x <= y,
        ICmp::Ge => x >= y,
        ICmp::Eq => x == y,
        ICmp::Ne => x != y,
    }
}
/// The oracle on a program that divides by nothing.
fn oracle_i(e: &E, scope: &mut Vec<(String, OVal)>, prog: &[FnDef]) -> i64 {
    match oracle(e, scope, prog).expect("no division in this program") {
        OVal::I(n) => n,
        other => panic!("oracle: expected int, got {other:?}"),
    }
}
fn oracle_b(e: &E, scope: &mut Vec<(String, OVal)>, prog: &[FnDef]) -> Result<bool, DivByZero> {
    match oracle(e, scope, prog)? {
        OVal::B(b) => Ok(b),
        other => panic!("oracle: expected bool, got {other:?}"),
    }
}

// ===========================================================================
// Rendering an `E` to `defun-typed` Lisp source.
// ===========================================================================

fn render(e: &E, prog: &[FnDef], out: &mut String) {
    match e {
        E::LitI(n) => out.push_str(&n.to_string()),
        E::LitB(b) => out.push_str(if *b { "true" } else { "false" }),
        E::LitF(_, text) => out.push_str(text),
        E::Var(name) => out.push_str(name),
        E::Bin(op, a, b) => {
            let s = match op {
                IBin::Add => "+",
                IBin::Sub => "-",
                IBin::Mul => "*",
                IBin::Div => "/",
                IBin::Mod => "mod",
            };
            render_call(s, &[a, b], prog, out);
        }
        E::Cmp(op, a, b) => {
            let s = match op {
                ICmp::Lt => "<",
                ICmp::Gt => ">",
                ICmp::Le => "<=",
                ICmp::Ge => ">=",
                ICmp::Eq => "=",
                ICmp::Ne => "/=",
            };
            render_call(s, &[a, b], prog, out);
        }
        E::Not(a) => render_call("not", &[a], prog, out),
        E::And(a, b) => render_call("and", &[a, b], prog, out),
        E::Or(a, b) => render_call("or", &[a, b], prog, out),
        E::If(c, t, f) => render_call("if", &[c, t, f], prog, out),
        E::Let(name, ty, init, body) => {
            out.push_str("(let-typed ((");
            out.push_str(name);
            out.push(' ');
            out.push_str(ty.lisp());
            out.push(' ');
            render(init, prog, out);
            out.push_str(")) ");
            render(body, prog, out);
            out.push(')');
        }
        E::LetPar(bindings, body) => {
            out.push_str("(let (");
            for (name, _, init) in bindings {
                out.push('(');
                out.push_str(name);
                out.push(' ');
                render(init, prog, out);
                out.push(')');
            }
            out.push_str(") ");
            render(body, prog, out);
            out.push(')');
        }
        E::Call(idx, args) => {
            let name = prog[*idx].name.clone();
            out.push('(');
            out.push_str(&name);
            for a in args {
                out.push(' ');
                render(a, prog, out);
            }
            out.push(')');
        }
    }
}
fn render_call(head: &str, args: &[&E], prog: &[FnDef], out: &mut String) {
    out.push('(');
    out.push_str(head);
    for a in args {
        out.push(' ');
        render(a, prog, out);
    }
    out.push(')');
}

fn render_defun(f: &FnDef, prog: &[FnDef]) -> String {
    let mut s = String::new();
    s.push_str("(defun-typed (");
    s.push_str(&f.name);
    s.push(' ');
    s.push_str(f.ret.lisp());
    s.push_str(") (");
    for (i, (pn, pt)) in f.params.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push('(');
        s.push_str(pn);
        s.push(' ');
        s.push_str(pt.lisp());
        s.push(')');
    }
    s.push_str(") ");
    render(&f.body, prog, &mut s);
    s.push(')');
    s
}

// ===========================================================================
// The generator: random WELL-TYPED programs.
// ===========================================================================

struct Gen<'a> {
    rng: &'a mut Rng,
}

impl Gen<'_> {
    /// Generate a well-typed expression of type `want`, given visible bindings
    /// `scope` and the already-defined functions `prog`. `fuel` bounds depth.
    fn expr(
        &mut self,
        want: GTy,
        scope: &[(String, GTy)],
        prog: &[FnDef],
        fuel: u32,
        let_ctr: &mut usize,
    ) -> E {
        if fuel == 0 {
            return self.leaf(want, scope);
        }
        // Functions of the wanted return type that we could call.
        let callable: Vec<usize> = prog
            .iter()
            .enumerate()
            .filter(|(_, f)| f.ret == want)
            .map(|(i, _)| i)
            .collect();

        match want {
            GTy::Int | GTy::Float => {
                let nty = want; // int or float; arithmetic stays within the type
                let choice = self.rng.below(7);
                match choice {
                    0 | 1 => {
                        // `mod` is int64-only in the type system; never emit it for float.
                        let n = if nty == GTy::Int { 5 } else { 4 };
                        let op = match self.rng.below(n) {
                            0 => IBin::Add,
                            1 => IBin::Sub,
                            2 => IBin::Mul,
                            3 => IBin::Div,
                            _ => IBin::Mod,
                        };
                        E::Bin(
                            op,
                            Box::new(self.expr(nty, scope, prog, fuel - 1, let_ctr)),
                            Box::new(self.expr(nty, scope, prog, fuel - 1, let_ctr)),
                        )
                    }
                    2 => E::If(
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                        Box::new(self.expr(nty, scope, prog, fuel - 1, let_ctr)),
                        Box::new(self.expr(nty, scope, prog, fuel - 1, let_ctr)),
                    ),
                    3 => self.gen_let(nty, scope, prog, fuel, let_ctr),
                    4 if !callable.is_empty() => {
                        self.gen_call(callable, scope, prog, fuel, let_ctr)
                    }
                    _ => self.leaf(nty, scope),
                }
            }
            GTy::Bool => {
                let choice = self.rng.below(7);
                match choice {
                    0 | 1 => {
                        let op = match self.rng.below(6) {
                            0 => ICmp::Lt,
                            1 => ICmp::Gt,
                            2 => ICmp::Le,
                            3 => ICmp::Ge,
                            4 => ICmp::Eq,
                            _ => ICmp::Ne,
                        };
                        // Comparisons are operand-type directed: pick int OR float
                        // operands (both the same type), mirroring the elaborator.
                        let oty = self.num_ty();
                        E::Cmp(
                            op,
                            Box::new(self.expr(oty, scope, prog, fuel - 1, let_ctr)),
                            Box::new(self.expr(oty, scope, prog, fuel - 1, let_ctr)),
                        )
                    }
                    2 => E::And(
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                    ),
                    3 => E::Or(
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                    ),
                    4 => E::Not(Box::new(self.expr(
                        GTy::Bool,
                        scope,
                        prog,
                        fuel - 1,
                        let_ctr,
                    ))),
                    5 if !callable.is_empty() => {
                        self.gen_call(callable, scope, prog, fuel, let_ctr)
                    }
                    _ => E::If(
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                        Box::new(self.expr(GTy::Bool, scope, prog, fuel - 1, let_ctr)),
                    ),
                }
            }
        }
    }

    /// A random type for a parameter, return value, or `let` binding.
    fn rand_ty(&mut self) -> GTy {
        match self.rng.below(3) {
            0 => GTy::Int,
            1 => GTy::Bool,
            _ => GTy::Float,
        }
    }
    /// A random *numeric* type (the only ones arithmetic/comparison operands take).
    fn num_ty(&mut self) -> GTy {
        if self.rng.bool() {
            GTy::Int
        } else {
            GTy::Float
        }
    }

    fn gen_let(
        &mut self,
        want: GTy,
        scope: &[(String, GTy)],
        prog: &[FnDef],
        fuel: u32,
        let_ctr: &mut usize,
    ) -> E {
        if self.rng.bool() {
            return self.gen_let_par(want, scope, prog, fuel, let_ctr);
        }
        let bty = self.rand_ty();
        let init = self.expr(bty, scope, prog, fuel - 1, let_ctr);
        let name = format!("l{}", *let_ctr);
        *let_ctr += 1;
        let mut inner = scope.to_vec();
        inner.push((name.clone(), bty));
        let body = self.expr(want, &inner, prog, fuel - 1, let_ctr);
        E::Let(name, bty, Box::new(init), Box::new(body))
    }

    /// A parallel `let` of 2 or 3 distinct names, most of them shadowing a
    /// visible variable, whose inits often read a name a sibling rebinds.
    fn gen_let_par(
        &mut self,
        want: GTy,
        scope: &[(String, GTy)],
        prog: &[FnDef],
        fuel: u32,
        let_ctr: &mut usize,
    ) -> E {
        let n = 2 + self.rng.below(2);
        let mut bindings: Vec<(String, GTy, E)> = Vec::with_capacity(n);
        for _ in 0..n {
            let shadow = &scope[self.rng.below(scope.len())].0;
            let taken = bindings.iter().any(|(b, _, _)| b == shadow);
            let name = if taken || self.rng.below(4) == 0 {
                *let_ctr += 1;
                format!("l{}", *let_ctr - 1)
            } else {
                shadow.clone()
            };
            let ty = self.rand_ty();
            let init = if self.rng.bool() {
                self.leaf(ty, scope)
            } else {
                self.expr(ty, scope, prog, fuel - 1, let_ctr)
            };
            bindings.push((name, ty, init));
        }
        let mut inner = scope.to_vec();
        inner.extend(bindings.iter().map(|(b, t, _)| (b.clone(), *t)));
        let body = self.expr(want, &inner, prog, fuel - 1, let_ctr);
        E::LetPar(bindings, Box::new(body))
    }

    fn gen_call(
        &mut self,
        callable: Vec<usize>,
        scope: &[(String, GTy)],
        prog: &[FnDef],
        fuel: u32,
        let_ctr: &mut usize,
    ) -> E {
        let idx = callable[self.rng.below(callable.len())];
        let param_tys: Vec<GTy> = prog[idx].params.iter().map(|(_, t)| *t).collect();
        let args = param_tys
            .iter()
            .map(|t| self.expr(*t, scope, prog, fuel - 1, let_ctr))
            .collect();
        E::Call(idx, args)
    }

    /// A leaf of the wanted type: a visible variable if one exists, else a literal.
    fn leaf(&mut self, want: GTy, scope: &[(String, GTy)]) -> E {
        let vars: Vec<&String> = scope
            .iter()
            .enumerate()
            .filter(|(i, (n, t))| *t == want && !scope[i + 1..].iter().any(|(m, _)| m == n))
            .map(|(_, (n, _))| n)
            .collect();
        match want {
            GTy::Int => {
                if !vars.is_empty() && self.rng.bool() {
                    E::Var(vars[self.rng.below(vars.len())].clone())
                } else {
                    // Keep literals in a reader-friendly range; extreme values
                    // enter through call arguments instead.
                    E::LitI(self.rng.below(2001) as i64 - 1000)
                }
            }
            GTy::Bool => {
                if !vars.is_empty() && self.rng.below(3) == 0 {
                    E::Var(vars[self.rng.below(vars.len())].clone())
                } else {
                    E::LitB(self.rng.bool())
                }
            }
            GTy::Float => {
                if !vars.is_empty() && self.rng.bool() {
                    E::Var(vars[self.rng.below(vars.len())].clone())
                } else {
                    let (v, t) = FLOAT_LITS[self.rng.below(FLOAT_LITS.len())];
                    E::LitF(v, t)
                }
            }
        }
    }

    fn program(&mut self, fuel: u32) -> Vec<FnDef> {
        let n_funcs = 1 + self.rng.below(4); // 1..=4
        let mut prog: Vec<FnDef> = Vec::new();
        for i in 0..n_funcs {
            let arity = 1 + self.rng.below(3); // 1..=3
            let params: Vec<(String, GTy)> = (0..arity)
                .map(|p| (format!("p{p}"), self.rand_ty()))
                .collect();
            let ret = self.rand_ty();
            let mut let_ctr = 0usize;
            let body = self.expr(ret, &params, &prog, fuel, &mut let_ctr);
            prog.push(FnDef {
                name: format!("f{i}"),
                params,
                ret,
                body,
            });
        }
        prog
    }
}

// ===========================================================================
// Wiring a generated program into a fresh Jit.
// ===========================================================================

fn build_jit(prog: &[FnDef]) -> Jit {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    for f in prog {
        let src = render_defun(f, prog);
        let form = read(&src, &env).unwrap_or_else(|e| panic!("read failed for `{src}`: {e}"));
        j.define(&form)
            .unwrap_or_else(|e| panic!("the generator emitted ill-typed source!\n  {src}\n  {e}"));
    }
    j
}

/// A random argument vector for `f`'s parameter types.
fn random_args(rng: &mut Rng, f: &FnDef) -> Vec<Value> {
    f.params
        .iter()
        .map(|(_, t)| match t {
            GTy::Int => Value::Int(rng.nasty_i64()),
            GTy::Bool => Value::Bool(rng.bool()),
            GTy::Float => Value::Float(rng.nasty_f64()),
        })
        .collect()
}

fn args_to_ovals(args: &[Value]) -> Vec<OVal> {
    args.iter()
        .map(|v| match v {
            Value::Int(n) => OVal::I(*n),
            Value::Bool(b) => OVal::B(*b),
            Value::Float(f) => OVal::F(*f),
            // The generator emits no float32 args (issue #425 has its own
            // differential suite, tests/test_float32.rs); widen exactly to
            // keep this mapping total.
            Value::Float32(f) => OVal::F(f64::from(*f)),
            // The generator never emits char args; carry the scalar value if it
            // ever does, keeping this mapping total.
            Value::Char(b) => OVal::I(*b as i64),
            // Sized integers have their own suite, tests/test_sized_compiled.rs.
            Value::Sized(_, n) => OVal::I(*n),
            // The generator emits only scalar argument types.
            Value::Array(_)
            | Value::Struct { .. }
            | Value::TypedArray(_)
            | Value::Boxed(_)
            | Value::List { .. }
            | Value::Pair(_, _) => {
                unreachable!("generator emits only scalar arguments")
            }
        })
        .collect()
}

/// Tier-agreement equality. Floats compare **bit-for-bit** (so a `-0.0` vs `0.0`
/// or a wrong rounding is caught) — except that *any* NaN equals *any* NaN, since
/// NaN payload bits are not part of the language semantics and the native
/// (Cranelift) backend may canonicalise them differently from Rust's `f64`.
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => {
            (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits()
        }
        _ => false,
    }
}

/// What a typed call did: its value, or a division by zero, the only error a
/// generated program can signal.
type Outcome = Result<Value, DivByZero>;

fn signalled(e: &str) -> Outcome {
    assert_eq!(e, "Division by zero", "typed call failed");
    Err(DivByZero)
}

fn outcome(j: &Jit, name: &str, args: &[Value]) -> Outcome {
    j.call(name, args).or_else(|e| signalled(&e))
}

fn out_eq(a: &Outcome, b: &Outcome) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => val_eq(a, b),
        (Err(_), Err(_)) => true,
        _ => false,
    }
}

// ===========================================================================
// THE MAIN EVENT: N-way differential over random programs.
// ===========================================================================

fn env_usize(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn brutal_differential_random_programs() {
    // Heavy recursion in the oracle/JIT for big random programs: run on a wide
    // stack just like the real interpreter does.
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        // Default is a SMOKE differential — enough random programs to catch a
        // gross tier disagreement on every `cargo test`, small enough to keep
        // the gauntlet fast (this suite is execution-bound; 4_000 programs was
        // ~5.5 min in debug). The deep sweep (millions of cases) is BRUTAL=1,
        // for CI / release checks. BRUTAL_PROGRAMS overrides either way.
        let n_programs = env_usize("BRUTAL_PROGRAMS", if brutal { 50_000 } else { 1_200 });
        let n_inputs = env_usize("BRUTAL_INPUTS", if brutal { 64 } else { 32 });
        let base_seed = env_usize("BRUTAL_SEED", 0xC0FFEE) as u64;

        let mut total_cases: u64 = 0;
        let mut total_nodes: u64 = 0;
        let mut n_signalled: u64 = 0;

        for pi in 0..n_programs {
            let mut grng = Rng::new(base_seed.wrapping_add(pi as u64));
            let fuel = 4 + grng.below(4) as u32; // 4..=7
            let prog = Gen { rng: &mut grng }.program(fuel);
            let j = build_jit(&prog);
            let entry = prog.len() - 1; // last fn can call all earlier ones
            let entry_name = &prog[entry].name;

            // ---- Structural soundness of EVERY lowered function. -----------
            for (id, f) in prog.iter().enumerate() {
                let tf = j
                    .get(&f.name)
                    .unwrap_or_else(|| panic!("{} missing from registry", f.name));
                let core = tf.core_clone().expect("defined fn must have core");
                verify_core(&core, tf.n_slots(), prog.len()).unwrap_or_else(|e| {
                    panic!(
                        "STRUCTURAL UNSOUNDNESS in {} (id {id}): {e}\n  core: {core:?}",
                        f.name
                    )
                });
                assert!(
                    core_node_count(&core) >= 1,
                    "{} lowered to an empty core",
                    f.name
                );
                total_nodes += core_node_count(&core) as u64;
            }

            // ---- Generate the input vectors for this program. --------------
            let mut irng = Rng::new(base_seed ^ (0xABCD_0000 + pi as u64));
            let inputs: Vec<Vec<Value>> = (0..n_inputs)
                .map(|_| random_args(&mut irng, &prog[entry]))
                .collect();

            // ---- Tier 1: compiled. -----------------------------------------
            j.compile_all();
            let compiled: Vec<Outcome> =
                inputs.iter().map(|a| outcome(&j, entry_name, a)).collect();

            // ---- Tier 2: typed-core interpreter. ---------------------------
            j.deoptimize_all();
            let interpreted: Vec<Outcome> =
                inputs.iter().map(|a| outcome(&j, entry_name, a)).collect();

            // ---- Tier 3 + 4: tracing interpreter & independent oracle. -----
            for (k, args) in inputs.iter().enumerate() {
                let traced = match j.trace_call(entry_name, args) {
                    Ok((traced, log)) => {
                        // Trace must be non-empty and end at the returned word.
                        assert!(!log.is_empty(), "empty trace for {entry_name}");
                        // Determinism: a second trace is byte-identical.
                        let (traced2, log2) = j.trace_call(entry_name, args).unwrap();
                        assert!(val_eq(&traced, &traced2), "trace non-determinism (value)");
                        assert_eq!(log, log2, "trace non-determinism (log)");
                        Ok(traced)
                    }
                    Err(e) => signalled(&e),
                };

                // Oracle: independent Rust interpretation of the same AST.
                let mut scope: Vec<(String, OVal)> = prog[entry]
                    .params
                    .iter()
                    .map(|(n, _)| n.clone())
                    .zip(args_to_ovals(args))
                    .collect();
                let oracle_val = oracle(&prog[entry].body, &mut scope, &prog).map(OVal::to_value);
                n_signalled += oracle_val.is_err() as u64;

                // FOUR-WAY AGREEMENT.
                let c = &compiled[k];
                let it = &interpreted[k];
                let mismatch =
                    !(out_eq(c, it) && out_eq(it, &traced) && out_eq(&traced, &oracle_val));
                if mismatch {
                    panic!(
                        "TIER DISAGREEMENT (program seed {}, input #{k} = {args:?})\n  \
                         compiled    = {c:?}\n  \
                         interpreted = {it:?}\n  \
                         traced      = {traced:?}\n  \
                         oracle      = {oracle_val:?}\n  \
                         source:\n{}",
                        base_seed.wrapping_add(pi as u64),
                        prog.iter()
                            .map(|f| render_defun(f, &prog))
                            .collect::<Vec<_>>()
                            .join("\n")
                    );
                }
                total_cases += 4;
            }
        }

        eprintln!(
            "brutal_differential: {n_programs} programs, {total_cases} tier-evaluations agreed \
             ({n_signalled} inputs divide by zero); {total_nodes} typed-core nodes structurally verified."
        );
    });
}

// ===========================================================================
// Cross-tier: the untyped tree-walker vs the typed JIT on pure arithmetic.
//
// The two interpreters share integer wrapping semantics for `+ - *`, so on the
// pure-arithmetic overlap they must compute the SAME machine word. This is the
// only place the suite can pin the production tree-walker against the JIT.
// ===========================================================================

/// Generate a pure `+ - *` integer expression over `params`; render it twice:
/// once as untyped Lisp, once for the typed JIT. Both must equal the oracle.
fn gen_pure_arith(rng: &mut Rng, params: &[String], fuel: u32) -> E {
    if fuel == 0 || rng.below(3) == 0 {
        if !params.is_empty() && rng.bool() {
            return E::Var(params[rng.below(params.len())].clone());
        }
        return E::LitI(rng.below(401) as i64 - 200);
    }
    let op = match rng.below(3) {
        0 => IBin::Add,
        1 => IBin::Sub,
        _ => IBin::Mul,
    };
    E::Bin(
        op,
        Box::new(gen_pure_arith(rng, params, fuel - 1)),
        Box::new(gen_pure_arith(rng, params, fuel - 1)),
    )
}

#[test]
fn untyped_treewalker_matches_jit_on_pure_arithmetic() {
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        let n = env_usize("BRUTAL_ARITH", if brutal { 200_000 } else { 20_000 });
        let env = Environment::new_with_builtins();
        let params: Vec<String> = vec!["a".into(), "b".into(), "c".into()];
        let mut checked = 0u64;

        for s in 0..n {
            let mut rng = Rng::new(0x5EED ^ s as u64);
            let fuel = 3 + rng.below(3) as u32;
            let body = gen_pure_arith(&mut rng, &params, fuel);
            let prog = vec![FnDef {
                name: "g".into(),
                params: params.iter().map(|p| (p.clone(), GTy::Int)).collect(),
                ret: GTy::Int,
                body: body.clone(),
            }];

            let j = build_jit(&prog);
            j.compile_all();

            for _ in 0..4 {
                let a = rng.nasty_i64();
                let b = rng.nasty_i64();
                let c = rng.nasty_i64();
                let args = [Value::Int(a), Value::Int(b), Value::Int(c)];

                // Oracle.
                let mut scope = vec![
                    ("a".into(), OVal::I(a)),
                    ("b".into(), OVal::I(b)),
                    ("c".into(), OVal::I(c)),
                ];
                let want = oracle_i(&body, &mut scope, &prog);

                // JIT (compiled).
                let got_jit = match j.call("g", &args).unwrap() {
                    Value::Int(n) => n,
                    other => panic!("jit returned non-int {other:?}"),
                };

                // Untyped tree-walker: bind a/b/c and eval the rendered body.
                let mut src = String::new();
                render(&body, &prog, &mut src);
                let bound = format!("(let ((a {a}) (b {b}) (c {c})) {src})");
                let got_tw = match eval_str(&bound, &env).unwrap() {
                    lamedh::LispVal::Number(n) => n,
                    other => panic!("tree-walker returned non-number {other:?}"),
                };

                assert_eq!(want, got_jit, "oracle vs jit on `{src}` @ {args:?}");
                assert_eq!(
                    want, got_tw,
                    "oracle vs tree-walker on `{src}` @ a={a} b={b} c={c}"
                );
                checked += 1;
            }
        }
        eprintln!(
            "untyped_vs_jit: {checked} pure-arithmetic words agreed across both interpreters"
        );
    });
}

// ===========================================================================
// Tier-differential configuration matrix (issue #813, item 4).
//
// One generated program is run under every configuration, and every run must
// have the same outcome: the value or the division by zero that the
// independent Rust oracle computes, and the same `OVERFLOW` flag, which is
// observable (KERNEL.md, "Observational equivalence"). This guards the erasure
// invariant: a program's result does not depend on whether any part of it was
// type-checked, optimized, cached or compiled. The axes:
//
// - how each function is defined (`DefForm`): a `defun` pinned to the
//   interpreter, a compiled `defun`, `defun*` and `defun-typed`. The last two
//   have no interpreted variant to ask for (`no-compile` does not apply to
//   them); a fuel budget is what runs them from source;
// - with and without a fuel budget (`with-fuel`);
// - which source optimizer rewrote every function body first (`Opt`): none,
//   the kernel's `optimize`, or the library's `optimize-form`.
//
// The test checks that its configurations are real: `compiled-p` must answer
// for each function as its definition form promises, and both optimizers must
// have changed bodies.
// ===========================================================================

/// How a generated function is defined.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DefForm {
    /// `defun` pinned to the interpreter by `declaim`.
    Interpreted,
    Defun,
    DefunStar,
    DefunTyped,
}

/// The source optimizer that rewrites every function body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Opt {
    None,
    Kernel,
    Library,
}

/// The source that defines `f` under `form`, from a body rewritten by `opt`.
/// The definition is built as data and evaluated, because the optimizers leave
/// the operands of a macro such as `defun` alone.
fn matrix_definition(f: &FnDef, prog: &[FnDef], form: DefForm, opt: Opt) -> String {
    let mut body = String::new();
    render(&f.body, prog, &mut body);
    let body = match opt {
        Opt::None => format!("'{body}"),
        Opt::Kernel => format!("(optimize '{body})"),
        Opt::Library => format!("(optimize-form '{body})"),
    };
    let name = &f.name;
    let plain: Vec<&str> = f.params.iter().map(|(n, _)| n.as_str()).collect();
    let plain = plain.join(" ");
    let typed: Vec<String> = f
        .params
        .iter()
        .map(|(n, t)| format!("({n} {})", t.lisp()))
        .collect();
    let typed = typed.join(" ");
    let ret = f.ret.lisp();
    match form {
        DefForm::Interpreted => format!(
            "(declaim (no-compile {name}))\n(eval (list 'defun '{name} '({plain}) {body}))\n"
        ),
        DefForm::Defun => format!("(eval (list 'defun '{name} '({plain}) {body}))\n"),
        // Typed parameters and a return type: a bare `(p0)` would be read as
        // one parameter spelled flat, with the body as the next one.
        DefForm::DefunStar => {
            format!("(eval (list 'defun* '{name} '({typed}) '{ret} {body}))\n")
        }
        DefForm::DefunTyped => {
            format!("(eval (list 'defun-typed '({name} {ret}) '({typed}) {body}))\n")
        }
    }
}

/// Generator for the configuration matrix: int64 functions over the subset
/// that every definition form accepts.
struct MatrixGen<'a> {
    rng: &'a mut Rng,
}

impl MatrixGen<'_> {
    /// An int64-valued expression.
    fn mint(&mut self, scope: &[(String, GTy)], prog: &[FnDef], fuel: u32, ctr: &mut usize) -> E {
        if fuel == 0 || self.rng.below(4) == 0 {
            if self.rng.bool() {
                return E::Var(scope[self.rng.below(scope.len())].0.clone());
            }
            return E::LitI(self.rng.nasty_i64());
        }
        match self.rng.below(6) {
            0 | 1 => {
                let op = match self.rng.below(8) {
                    0 | 1 => IBin::Add,
                    2 | 3 => IBin::Sub,
                    4 | 5 => IBin::Mul,
                    6 => IBin::Div,
                    _ => IBin::Mod,
                };
                if self.rng.below(3) == 0 {
                    // Two small literals, which the optimizers can fold.
                    let mut lit = || Box::new(E::LitI(self.rng.below(41) as i64 - 20));
                    return E::Bin(op, lit(), lit());
                }
                E::Bin(
                    op,
                    Box::new(self.mint(scope, prog, fuel - 1, ctr)),
                    Box::new(self.mint(scope, prog, fuel - 1, ctr)),
                )
            }
            2 => E::If(
                Box::new(self.mbool(scope, prog, fuel - 1, ctr)),
                Box::new(self.mint(scope, prog, fuel - 1, ctr)),
                Box::new(self.mint(scope, prog, fuel - 1, ctr)),
            ),
            3 | 4 => self.mlet(scope, prog, fuel, ctr),
            _ if prog.is_empty() => self.mlet(scope, prog, fuel, ctr),
            _ => {
                let idx = self.rng.below(prog.len());
                let args = (0..prog[idx].params.len())
                    .map(|_| self.mint(scope, prog, fuel - 1, ctr))
                    .collect();
                E::Call(idx, args)
            }
        }
    }

    /// A parallel `let` of one to three bindings. Half of the names shadow a
    /// variable in scope, which the other initializers may read (#789).
    fn mlet(&mut self, scope: &[(String, GTy)], prog: &[FnDef], fuel: u32, ctr: &mut usize) -> E {
        let mut bindings: Vec<(String, GTy, E)> = Vec::new();
        for _ in 0..1 + self.rng.below(3) {
            let shadowed = scope[self.rng.below(scope.len())].0.clone();
            let name = if self.rng.bool() && bindings.iter().all(|(n, _, _)| *n != shadowed) {
                shadowed
            } else {
                *ctr += 1;
                format!("l{ctr}")
            };
            let init = self.mint(scope, prog, fuel - 1, ctr);
            bindings.push((name, GTy::Int, init));
        }
        let mut inner = scope.to_vec();
        for (name, ty, _) in &bindings {
            if inner.iter().all(|(n, _)| n != name) {
                inner.push((name.clone(), *ty));
            }
        }
        let body = self.mint(&inner, prog, fuel - 1, ctr);
        E::LetPar(bindings, Box::new(body))
    }

    /// A bool-valued expression: a comparison of two int64 expressions.
    fn mbool(&mut self, scope: &[(String, GTy)], prog: &[FnDef], fuel: u32, ctr: &mut usize) -> E {
        let op = match self.rng.below(6) {
            0 => ICmp::Lt,
            1 => ICmp::Gt,
            2 => ICmp::Le,
            3 => ICmp::Ge,
            4 => ICmp::Eq,
            _ => ICmp::Ne,
        };
        let f = fuel.saturating_sub(1);
        E::Cmp(
            op,
            Box::new(self.mint(scope, prog, f, ctr)),
            Box::new(self.mint(scope, prog, f, ctr)),
        )
    }

    /// A small DAG of int64 functions; later functions may call earlier ones.
    fn program(&mut self, fuel: u32) -> Vec<FnDef> {
        let n = 1 + self.rng.below(3);
        let mut prog: Vec<FnDef> = Vec::new();
        for i in 0..n {
            let arity = 1 + self.rng.below(3);
            let params: Vec<(String, GTy)> =
                (0..arity).map(|p| (format!("p{p}"), GTy::Int)).collect();
            let mut body = self.mint(&params, &prog, fuel, &mut 0);
            // Compare every parameter with an integer. A plain `defun` whose
            // parameter can still have any numeric type is not compiled.
            for (p, _) in &params {
                let test = E::Cmp(
                    ICmp::Lt,
                    Box::new(E::Var(p.clone())),
                    Box::new(E::LitI(self.rng.nasty_i64())),
                );
                let pick = E::If(Box::new(test), Box::new(E::LitI(1)), Box::new(E::LitI(2)));
                body = E::Bin(IBin::Sub, Box::new(body), Box::new(pick));
            }
            prog.push(FnDef {
                name: format!("mf{i}"),
                params,
                ret: GTy::Int,
                body,
            });
        }
        prog
    }
}

/// Clone `prog` with every function name suffixed by `tag`, so that each
/// configuration defines fresh names in the shared environment. A reused name
/// would keep the previous configuration's `no-compile` pin and compiled
/// edition.
fn tag_prog(prog: &[FnDef], tag: &str) -> Vec<FnDef> {
    prog.iter()
        .map(|f| FnDef {
            name: format!("{}{tag}", f.name),
            ..f.clone()
        })
        .collect()
}

/// A call of `f` that evaluates to `(outcome overflow-flag)`, where a
/// signalled error's outcome is its message.
fn matrix_call(f: &FnDef, args: &[i64], fuel_armed: bool) -> String {
    let args: Vec<String> = args.iter().map(i64::to_string).collect();
    let run = format!(
        "(progn (clear-flag 'overflow) \
           (let ((v (handler-case ({} {}) (error (c) (error-message c))))) \
             (list v (flag-set-p 'overflow))))",
        f.name,
        args.join(" ")
    );
    if fuel_armed {
        format!("(with-fuel 5000000 {run})\n")
    } else {
        format!("{run}\n")
    }
}

#[test]
fn tier_differential_configuration_matrix() {
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        let n_programs = env_usize("BRUTAL_MATRIX", if brutal { 1_000 } else { 60 });
        let n_inputs = env_usize("BRUTAL_MATRIX_INPUTS", if brutal { 8 } else { 4 });
        let base_seed = env_usize("BRUTAL_SEED", 0xC0FFEE) as u64;
        let print = |v: &lamedh::LispVal| lamedh::printer::print(v);
        // One environment for the whole battery: a forked world per
        // configuration is not freed (its environment graph has Rc cycles).
        let env = Environment::with_stdlib();
        let (mut total, mut n_signalled, mut n_overflowed) = (0u64, 0u64, 0u64);
        let mut n_rewritten = [0u64; 2];

        for pi in 0..n_programs {
            let mut grng = Rng::new(base_seed.wrapping_add((pi as u64).wrapping_mul(0x9E37)));
            let fuel = 3 + grng.below(3) as u32;
            let prog = MatrixGen { rng: &mut grng }.program(fuel);
            let entry = prog.len() - 1;

            for (i, opt) in ["optimize", "optimize-form"].iter().enumerate() {
                for f in &prog {
                    let mut body = String::new();
                    render(&f.body, &prog, &mut body);
                    let changed = format!("(null (equal '{body} ({opt} '{body})))");
                    n_rewritten[i] += (print(&eval_str(&changed, &env).unwrap()) == "T") as u64;
                }
            }

            let mut irng = Rng::new(base_seed ^ (0xABCD_0000u64.wrapping_add(pi as u64)));
            let inputs: Vec<Vec<i64>> = (0..n_inputs)
                .map(|_| {
                    let params = prog[entry].params.iter();
                    params.map(|_| irng.nasty_i64()).collect()
                })
                .collect();
            let wants: Vec<String> = inputs
                .iter()
                .map(|args| {
                    let mut scope: Vec<(String, OVal)> = prog[entry]
                        .params
                        .iter()
                        .zip(args)
                        .map(|((n, _), a)| (n.clone(), OVal::I(*a)))
                        .collect();
                    match oracle(&prog[entry].body, &mut scope, &prog) {
                        Ok(OVal::I(n)) => n.to_string(),
                        Ok(other) => panic!("oracle: expected int, got {other:?}"),
                        Err(DivByZero) => "\"Division by zero\"".to_string(),
                    }
                })
                .collect();

            // The first configuration, the plain interpreter, decides the flag.
            let mut reference: Option<Vec<String>> = None;
            let mut config_id = 0usize;
            for form in [
                DefForm::Interpreted,
                DefForm::Defun,
                DefForm::DefunStar,
                DefForm::DefunTyped,
            ] {
                for opt in [Opt::None, Opt::Kernel, Opt::Library] {
                    for fuel_armed in [false, true] {
                        config_id += 1;
                        let tprog = tag_prog(&prog, &format!("_m{pi}c{config_id}"));
                        let mut src = String::new();
                        for f in &tprog {
                            src.push_str(&matrix_definition(f, &tprog, form, opt));
                        }
                        let at = format!("program {pi}, {form:?}, {opt:?}, fuel={fuel_armed}");
                        lamedh::eval_all(&src, &env)
                            .unwrap_or_else(|e| panic!("{at}: {e}\nsource:\n{src}"));
                        for f in &tprog {
                            let compiled =
                                eval_str(&format!("(compiled-p '{})", f.name), &env).unwrap();
                            assert_eq!(
                                print(&compiled) == "()",
                                form == DefForm::Interpreted,
                                "{at}: (compiled-p '{}) is {}\nsource:\n{src}",
                                f.name,
                                print(&compiled)
                            );
                        }

                        let got: Vec<String> = inputs
                            .iter()
                            .map(|args| {
                                let call = matrix_call(&tprog[entry], args, fuel_armed);
                                let v = eval_str(&call, &env)
                                    .unwrap_or_else(|e| panic!("{at}: {e}\n{call}\n{src}"));
                                print(&v)
                            })
                            .collect();
                        let reference = reference.get_or_insert_with(|| got.clone());
                        for (k, got) in got.iter().enumerate() {
                            assert!(
                                got.starts_with(&format!("({} ", wants[k])) && *got == reference[k],
                                "TIER MATRIX DIVERGENCE ({at}, input {:?})\n  \
                                 got         = {got}\n  \
                                 interpreter = {}\n  \
                                 oracle      = {}\nsource:\n{src}",
                                inputs[k],
                                reference[k],
                                wants[k],
                            );
                            total += 1;
                        }
                    }
                }
            }
            for r in reference.iter().flatten() {
                n_signalled += r.contains("Division by zero") as u64;
                n_overflowed += r.ends_with(" T)") as u64;
            }
        }
        eprintln!(
            "tier_matrix: {total} runs agreed; of {} inputs {n_signalled} divide by zero and \
             {n_overflowed} overflow; optimize and optimize-form rewrote {n_rewritten:?} bodies",
            n_programs * n_inputs
        );
        assert!(
            n_rewritten.iter().all(|n| *n > 0) && n_signalled > 0 && n_overflowed > 0,
            "the battery no longer exercises what it claims"
        );
    });
}

// ===========================================================================
// Abstract interpretation: an interval domain over-approximates the concrete
// result; whenever the analysis PROVES no overflow, the concrete value must lie
// inside the computed interval. A miscompile that produced an out-of-range
// value would be caught here even without a matching oracle case.
// ===========================================================================

#[derive(Clone, Copy, Debug)]
struct Iv {
    lo: i128,
    hi: i128,
}

/// Interval transfer for `+ - *` over `E`s built from `Var(range)`/`LitI`.
/// `None` means the analysis bailed (unsupported node) — we then skip the check.
fn interval(e: &E, vars: &[(String, Iv)]) -> Option<Iv> {
    match e {
        E::LitI(n) => Some(Iv {
            lo: *n as i128,
            hi: *n as i128,
        }),
        E::Var(name) => vars.iter().find(|(n, _)| n == name).map(|(_, iv)| *iv),
        E::Bin(op, a, b) => {
            let x = interval(a, vars)?;
            let y = interval(b, vars)?;
            match op {
                IBin::Add => Some(Iv {
                    lo: x.lo + y.lo,
                    hi: x.hi + y.hi,
                }),
                IBin::Sub => Some(Iv {
                    lo: x.lo - y.hi,
                    hi: x.hi - y.lo,
                }),
                IBin::Mul => {
                    let ps = [x.lo * y.lo, x.lo * y.hi, x.hi * y.lo, x.hi * y.hi];
                    Some(Iv {
                        lo: *ps.iter().min().unwrap(),
                        hi: *ps.iter().max().unwrap(),
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

#[test]
fn abstract_interpretation_soundness() {
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        let n = env_usize("BRUTAL_ABSINT", if brutal { 100_000 } else { 10_000 });
        let params: Vec<String> = vec!["a".into(), "b".into()];
        // Bounded input ranges so the interval analysis can prove non-overflow.
        const LO: i64 = -10_000;
        const HI: i64 = 10_000;
        let mut proven = 0u64;
        let mut skipped = 0u64;

        for s in 0..n {
            let mut rng = Rng::new(0xABACABB ^ s as u64);
            let fuel = 2 + rng.below(3) as u32;
            let body = gen_pure_arith(&mut rng, &params, fuel);
            let prog = vec![FnDef {
                name: "h".into(),
                params: params.iter().map(|p| (p.clone(), GTy::Int)).collect(),
                ret: GTy::Int,
                body: body.clone(),
            }];
            let vars = vec![
                (
                    "a".to_string(),
                    Iv {
                        lo: LO as i128,
                        hi: HI as i128,
                    },
                ),
                (
                    "b".to_string(),
                    Iv {
                        lo: LO as i128,
                        hi: HI as i128,
                    },
                ),
            ];
            let iv = match interval(&body, &vars) {
                Some(iv) => iv,
                None => {
                    skipped += 1;
                    continue;
                }
            };
            // Only assert soundness where wrapping cannot occur.
            if iv.lo < i64::MIN as i128 || iv.hi > i64::MAX as i128 {
                skipped += 1;
                continue;
            }

            let j = build_jit(&prog);
            j.compile_all();

            for _ in 0..8 {
                let a = (LO as i128 + (rng.next_u64() as i128 % (HI - LO + 1) as i128)) as i64;
                let b = (LO as i128 + (rng.next_u64() as i128 % (HI - LO + 1) as i128)) as i64;
                let got = match j.call("h", &[Value::Int(a), Value::Int(b)]).unwrap() {
                    Value::Int(n) => n as i128,
                    other => panic!("non-int {other:?}"),
                };
                assert!(
                    got >= iv.lo && got <= iv.hi,
                    "ABSTRACT-INTERP UNSOUND: result {got} escaped interval [{},{}] for a={a} b={b}",
                    iv.lo,
                    iv.hi
                );
                proven += 1;
            }
        }
        eprintln!(
            "abstract_interpretation: {proven} concrete results contained in proven-safe intervals \
             ({skipped} expressions skipped as possibly-overflowing)"
        );
    });
}

// ===========================================================================
// Metamorphic laws on the typed JIT.
// ===========================================================================

#[test]
fn metamorphic_deopt_recompile_idempotence() {
    lamedh::with_large_stack(|| {
        let n = env_usize("BRUTAL_META", 3_000);
        for pi in 0..n {
            let mut grng = Rng::new(0xDEAD_0000 + pi as u64);
            let fuel = 4 + grng.below(3) as u32;
            let prog = Gen { rng: &mut grng }.program(fuel);
            let j = build_jit(&prog);
            let entry = &prog[prog.len() - 1].name;

            let mut irng = Rng::new(0xBEEF_0000 + pi as u64);
            let args = random_args(&mut irng, &prog[prog.len() - 1]);

            // Baseline (compiled).
            j.compile_all();
            let gen0 = j.get(entry).unwrap().generation();
            let r0 = outcome(&j, entry, &args);

            // Deopt then interpret: same result.
            j.deoptimize_all();
            assert!(!j.get(entry).unwrap().is_compiled());
            let r1 = outcome(&j, entry, &args);
            assert!(out_eq(&r0, &r1), "deopt changed the result for {entry}");

            // Recompile: result stable, generation strictly advances (idempotent
            // semantics, fresh edition).
            j.compile_all();
            let gen1 = j.get(entry).unwrap().generation();
            let r2 = outcome(&j, entry, &args);
            assert!(out_eq(&r0, &r2), "recompile changed the result for {entry}");
            assert!(gen1 > gen0, "recompile did not advance generation");

            // Recompiling again keeps the answer.
            j.compile_all();
            let r3 = outcome(&j, entry, &args);
            assert!(out_eq(&r0, &r3), "second recompile changed the result");
        }
    });
}

#[test]
fn metamorphic_redefinition_propagates_through_call_cell() {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    let def = |src: &str| read(src, &env).unwrap();

    j.define(&def("(defun-typed (base int64) ((x int64)) (* x x))"))
        .unwrap();
    // `user` is compiled once, calling `base` through the registry cell.
    j.define(&def(
        "(defun-typed (user int64) ((x int64)) (+ (base x) 1))",
    ))
    .unwrap();
    j.compile_all();
    assert_eq!(j.call("USER", &[Value::Int(5)]).unwrap(), Value::Int(26)); // 25+1

    // Redefine the callee; the caller is never recompiled but must see the change.
    j.define(&def("(defun-typed (base int64) ((x int64)) (* x (* x x)))"))
        .unwrap();
    assert_eq!(j.call("USER", &[Value::Int(5)]).unwrap(), Value::Int(126)); // 125+1

    // The traced reference path must agree with the (cell-routed) compiled path.
    let (traced, _) = j.trace_call("USER", &[Value::Int(5)]).unwrap();
    assert_eq!(traced, Value::Int(126));
}

// ===========================================================================
// Metamorphic: the source optimizer preserves untyped semantics.
//   eval( (optimize 'F) )  ==  eval( F )
// ===========================================================================

/// Render a closed (variable-free) small-int arithmetic form as untyped Lisp.
fn gen_closed_arith(rng: &mut Rng, fuel: u32) -> String {
    if fuel == 0 || rng.below(3) == 0 {
        return (rng.below(41) as i64 - 20).to_string();
    }
    let op = match rng.below(3) {
        0 => "+",
        1 => "-",
        _ => "*",
    };
    format!(
        "({op} {} {})",
        gen_closed_arith(rng, fuel - 1),
        gen_closed_arith(rng, fuel - 1)
    )
}

#[test]
fn metamorphic_optimizer_preserves_semantics() {
    lamedh::with_large_stack(|| {
        let n = env_usize("BRUTAL_OPT", 50_000);
        let env = Environment::new_with_builtins();
        for s in 0..n {
            let mut rng = Rng::new(0x0071_0000u64.wrapping_add(s as u64));
            let form = gen_closed_arith(&mut rng, 4);
            let raw = eval_str(&form, &env).unwrap();
            // `(optimize '<form>)` returns the rewritten form; eval it and compare.
            let opt_then_eval = eval_str(&format!("(eval (optimize '{form}))"), &env).unwrap();
            assert_eq!(
                raw, opt_then_eval,
                "OPTIMIZER CHANGED SEMANTICS for `{form}`: {raw:?} vs {opt_then_eval:?}"
            );
        }
    });
}

// ===========================================================================
// Curated float differential: exact-bit agreement across tiers, including the
// nasty values (NaN, infinities, signed zero, subnormals).
// ===========================================================================

#[test]
fn float_tiers_agree_bit_for_bit() {
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    let def = |s: &str| read(s, &env).unwrap();
    for src in [
        "(defun-typed (fadd float64) ((x float64) (y float64)) (+ x y))",
        "(defun-typed (fsub float64) ((x float64) (y float64)) (- x y))",
        "(defun-typed (fmul float64) ((x float64) (y float64)) (* x y))",
        "(defun-typed (fdiv float64) ((x float64) (y float64)) (/ x y))",
        "(defun-typed (fcmp bool) ((x float64) (y float64)) (< x y))",
        "(defun-typed (fmix float64) ((x float64) (y float64)) \
           (if (< x y) (* x y) (- x y)))",
    ] {
        j.define(&def(src)).unwrap();
    }

    let nasty = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::MIN_POSITIVE,
        f64::MAX,
        f64::MIN,
        1e300,
        -1e-300,
        std::f64::consts::PI,
    ];

    for &x in &nasty {
        for &y in &nasty {
            let a = [Value::Float(x), Value::Float(y)];
            for fname in ["FADD", "FSUB", "FMUL", "FDIV", "FCMP", "FMIX"] {
                j.compile_all();
                let c = j.call(fname, &a).unwrap();
                j.deoptimize_all();
                let it = j.call(fname, &a).unwrap();
                let (tr, _) = j.trace_call(fname, &a).unwrap();
                assert!(
                    val_eq(&c, &it) && val_eq(&it, &tr),
                    "float tier disagreement on {fname}({x}, {y}): {c:?} / {it:?} / {tr:?}"
                );
            }
        }
    }
}

// ===========================================================================
// Curated recursive differential sweep against hand-written Rust references.
// Mirrors classic kernels (fib/fact/gcd/ackermann/power/sum) at scale.
// ===========================================================================

#[test]
fn recursive_kernels_match_rust_references() {
    lamedh::with_large_stack(|| {
        let env = Environment::new_with_builtins();
        let mut j = Jit::new();
        let def = |s: &str| read(s, &env).unwrap();
        for src in [
            "(defun-typed (fib int64) ((n int64)) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))",
            "(defun-typed (fact int64) ((n int64)) (if (<= n 1) 1 (* n (fact (- n 1)))))",
            "(defun-typed (gcd int64) ((a int64) (b int64)) (if (= b 0) a (gcd b (mod a b))))",
            "(defun-typed (pw int64) ((b int64) (e int64)) (if (= e 0) 1 (* b (pw b (- e 1)))))",
            "(defun-typed (sum int64) ((n int64)) (if (= n 0) 0 (+ n (sum (- n 1)))))",
            "(defun-typed (ack int64) ((m int64) (n int64)) \
               (if (= m 0) (+ n 1) (if (= n 0) (ack (- m 1) 1) (ack (- m 1) (ack m (- n 1))))))",
        ] {
            j.define(&def(src)).unwrap();
        }

        fn rfib(n: i64) -> i64 {
            if n < 2 {
                n
            } else {
                rfib(n - 1).wrapping_add(rfib(n - 2))
            }
        }
        fn rfact(n: i64) -> i64 {
            if n <= 1 {
                1
            } else {
                n.wrapping_mul(rfact(n - 1))
            }
        }
        fn rgcd(a: i64, b: i64) -> i64 {
            if b == 0 {
                a
            } else {
                rgcd(b, a.checked_rem(b).unwrap_or(0))
            }
        }
        fn rpw(b: i64, e: i64) -> i64 {
            if e == 0 {
                1
            } else {
                b.wrapping_mul(rpw(b, e - 1))
            }
        }
        fn rsum(n: i64) -> i64 {
            if n == 0 {
                0
            } else {
                n.wrapping_add(rsum(n - 1))
            }
        }
        fn rack(m: i64, n: i64) -> i64 {
            if m == 0 {
                n + 1
            } else if n == 0 {
                rack(m - 1, 1)
            } else {
                rack(m - 1, rack(m, n - 1))
            }
        }

        let check = |j: &Jit, name: &str, args: &[i64], want: i64| {
            let a: Vec<Value> = args.iter().map(|&n| Value::Int(n)).collect();
            j.compile_all();
            let c = j.call(name, &a).unwrap();
            j.deoptimize_all();
            let it = j.call(name, &a).unwrap();
            j.compile_all();
            assert_eq!(c, Value::Int(want), "{name}{args:?} compiled");
            assert_eq!(it, Value::Int(want), "{name}{args:?} interpreted");
        };

        for n in 0..28 {
            check(&j, "FIB", &[n], rfib(n));
            check(&j, "FACT", &[n], rfact(n));
            check(&j, "SUM", &[n * 30], rsum(n * 30));
        }
        for a in 0..50 {
            for b in 0..50 {
                check(&j, "GCD", &[a, b], rgcd(a, b));
            }
        }
        for b in -6..6 {
            for e in 0..20 {
                check(&j, "PW", &[b, e], rpw(b, e));
            }
        }
        for m in 0..3 {
            for n in 0..6 {
                check(&j, "ACK", &[m, n], rack(m, n));
            }
        }
    });
}

// ===========================================================================
// STRINGS: differential + metamorphic correctness for the untyped tree-walker.
//
// Strings are not part of the typed JIT (its types are int64/float64/bool), so
// the correctness oracle here targets the production tree-walking interpreter
// directly: random `concat`/`index` expressions over random strings are checked
// against an independent Rust string oracle, plus the algebraic laws those ops
// must obey (associativity, identity, char-indexing, reflexive `equal`).
// ===========================================================================

/// A string-valued expression in the string mini-language.
#[derive(Clone, Debug)]
enum SE {
    Lit(String),
    Var(String),
    Concat(Vec<SE>),
}

/// Independent oracle: the exact string this expression denotes.
fn oracle_s(e: &SE, scope: &[(String, String)]) -> String {
    match e {
        SE::Lit(s) => s.clone(),
        SE::Var(name) => scope
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("string oracle: unbound {name}")),
        SE::Concat(parts) => parts.iter().map(|p| oracle_s(p, scope)).collect(),
    }
}

/// Render a string expression to untyped Lisp.
fn render_s(e: &SE, out: &mut String) {
    match e {
        SE::Lit(s) => {
            out.push('"');
            out.push_str(s);
            out.push('"');
        }
        SE::Var(name) => out.push_str(name),
        SE::Concat(parts) => {
            out.push_str("(concat");
            for p in parts {
                out.push(' ');
                render_s(p, out);
            }
            out.push(')');
        }
    }
}

/// A reader-safe random string: ASCII letters/digits/space only (no `"` or `\`,
/// which would need escaping), length 0..=5.
fn rand_string(rng: &mut Rng) -> String {
    const ALPHA: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 ";
    let len = rng.below(6);
    (0..len)
        .map(|_| ALPHA[rng.below(ALPHA.len())] as char)
        .collect()
}

fn gen_se(rng: &mut Rng, vars: &[String], fuel: u32) -> SE {
    if fuel == 0 || rng.below(3) == 0 {
        if !vars.is_empty() && rng.bool() {
            return SE::Var(vars[rng.below(vars.len())].clone());
        }
        return SE::Lit(rand_string(rng));
    }
    let n = 2 + rng.below(2); // 2..=3 children
    let parts = (0..n).map(|_| gen_se(rng, vars, fuel - 1)).collect();
    SE::Concat(parts)
}

#[test]
fn strings_differential_and_metamorphic() {
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        let n = env_usize("BRUTAL_STRINGS", if brutal { 200_000 } else { 20_000 });
        // `with_stdlib` so the Lisp-level `equal` (structural equality) is present
        // alongside the `concat`/`index` builtins.
        let env = Environment::with_stdlib();
        let mut checked = 0u64;

        for s in 0..n {
            let mut rng = Rng::new(0x57A1_4E65u64.wrapping_add(s as u64));
            // 1..=3 string variables with random bindings.
            let nvars = 1 + rng.below(3);
            let scope: Vec<(String, String)> = (0..nvars)
                .map(|k| (format!("s{k}"), rand_string(&mut rng)))
                .collect();
            let var_names: Vec<String> = scope.iter().map(|(n, _)| n.clone()).collect();

            let fuel = 1 + rng.below(3) as u32;
            let expr = gen_se(&mut rng, &var_names, fuel);
            let want = oracle_s(&expr, &scope);

            // Build the `let` prelude binding the variables.
            let mut bindings = String::new();
            for (name, val) in &scope {
                bindings.push_str(&format!("({name} \"{val}\") "));
            }
            let mut body = String::new();
            render_s(&expr, &mut body);
            let prog = format!("(let ({bindings}) {body})");

            // Differential: interpreter result == oracle string.
            match &eval_str(&prog, &env).unwrap() {
                lamedh::LispVal::String(got) => assert_eq!(
                    got.as_str(),
                    want,
                    "STRING DIFFERENTIAL mismatch for `{prog}`: got {got:?} want {want:?}"
                ),
                other => panic!("expected a string from `{prog}`, got {other:?}"),
            }

            // Metamorphic 1: right/left identity with the empty string.
            let id_r = format!("(let ({bindings}) (concat {body} \"\"))");
            let id_l = format!("(let ({bindings}) (concat \"\" {body}))");
            for p in [&id_r, &id_l] {
                match &eval_str(p, &env).unwrap() {
                    lamedh::LispVal::String(got) => {
                        assert_eq!(got.as_str(), want, "STRING IDENTITY law broke for `{p}`")
                    }
                    other => panic!("expected string, got {other:?}"),
                }
            }

            // Metamorphic 2: `(equal X X)` is true (reflexivity through the reader).
            let refl = format!("(let ({bindings}) (equal {body} {body}))");
            assert!(
                eval_str(&refl, &env).unwrap().is_truthy(),
                "STRING `equal` not reflexive for `{refl}`"
            );

            // Metamorphic 3: char-indexing agrees with the oracle, and reading one
            // past the end is an out-of-bounds error (not a wrong char / panic).
            let chars: Vec<char> = want.chars().collect();
            // Probe a couple of in-bounds positions and the first OOB position.
            if !chars.is_empty() {
                let i = rng.below(chars.len());
                let q = format!("(let ({bindings}) (index {body} {i}))");
                match &eval_str(&q, &env).unwrap() {
                    lamedh::LispVal::String(got) => assert_eq!(
                        got.as_str(),
                        chars[i].to_string(),
                        "STRING INDEX mismatch at {i} for `{q}`"
                    ),
                    other => panic!("expected single-char string, got {other:?}"),
                }
            }
            let oob = format!("(let ({bindings}) (index {body} {}))", chars.len());
            assert!(
                eval_str(&oob, &env).is_err(),
                "STRING INDEX out-of-bounds should error for `{oob}`"
            );

            checked += 1;
        }
        eprintln!("strings: {checked} concat/index expressions agreed with the oracle + laws");
    });
}

// ===========================================================================
// Boxed handles (issue #476): the opaque `boxed` tier.
//
// The arithmetic battery above cannot reach this code at all — its generator
// emits only `int64`/`float64`/`bool` (`GTy`), so a `Value::Boxed` never
// appears and `args_to_ovals` routes it to `unreachable!`. Everything below
// exists to close that hole: randomized, adversarial coverage of boxed
// handles across every tier.
//
// ## Why there is no Rust oracle here
//
// The arithmetic suite compares the tiers against an independent Rust
// interpreter of the generator's own AST. That trick is unavailable for
// boxed: a "reference" implementation of boxed `equal`/`hash-code` would be
// `PartialEq for LispVal` and `crate::hash_code` — the *same* functions the
// intrinsics call (deliberately shared, so the builtin and the intrinsic
// cannot drift). Comparing them to themselves would pass while proving
// nothing.
//
// So the checks here are **metamorphic and differential** instead:
//
//   1. `EQUAL a b` ⇒ `hash-code a == hash-code b`. This is the actual
//      contract, it needs no oracle, and it is genuinely falsifiable — a
//      membrane that boxed the wrong cell, or an intrinsic that hashed a
//      handle word instead of its referent, breaks it immediately.
//   2. Tier agreement over three independent code paths (see below).
//   3. Typed-tier `equal` vs the tree-walker's `EQUAL` on the same pair.
//      The relation is shared, so this does not test the relation — it tests
//      the *membrane*: boxing in, handle movement, and unboxing out.
//   4. Round-trip identity: a boxed value through a typed function comes back
//      `EQUAL` to what went in, whatever it was.
//   5. Panic-freedom on adversarial array indices (the documented contract is
//      "record an error, substitute a safe value", never unwind).
//
// ## The three code paths
//
// `agree3` runs each call through the compiled edition (native Cranelift
// under `--features jit`, the closure tree otherwise), the typed-core
// reference interpreter (`deoptimize_all`), and the tracing interpreter
// (`trace_call`) — three separate implementations of boxed movement and the
// `BoxedOp` intrinsics. Note the honest limit: with `jit` on, the *closure*
// edition is shadowed by native (`TypedFn::invoke_once` prefers it), so the
// closure tier is exercised by the `--no-default-features` leg of the
// gauntlet rather than within this run.
// ===========================================================================

use lamedh::{LispVal, Shared, SharedCell};

/// A pool of already-generated values, so the generator can hand back an
/// *aliased* value (the same `Shared` allocation) rather than only ever fresh
/// ones. This matters: `LispVal`'s equality for arrays/hash-tables is identity
/// (`Shared::ptr_eq`), so two structurally identical but distinct arrays are
/// NOT equal and constrain nothing — while the same array handed over twice
/// IS equal and therefore MUST hash equally. Without aliasing, the
/// equal-implies-same-hash law would be vacuous for every identity type.
fn rand_lispval(
    rng: &mut Rng,
    env: &Shared<Environment>,
    pool: &mut Vec<LispVal>,
    depth: u32,
) -> LispVal {
    // 1-in-4, reuse something already built (aliasing / structure sharing).
    if !pool.is_empty() && rng.below(4) == 0 {
        let i = rng.below(pool.len());
        return pool[i].clone();
    }
    let leaf = depth == 0;
    let pick = if leaf { rng.below(6) } else { rng.below(8) };
    let v = match pick {
        0 => LispVal::Nil,
        1 => LispVal::Number(rng.nasty_i64()),
        2 => LispVal::Float(rng.nasty_f64()),
        3 => LispVal::Char(char::from_u32(rng.below(0x300) as u32).unwrap_or('\0')),
        // A deliberately tiny symbol pool, so distinct draws collide often and
        // the interned-pointer equality path is actually exercised.
        4 => LispVal::Symbol(env.intern_symbol(["A", "B", "C", "NIL-ISH"][rng.below(4)])),
        5 => LispVal::string(["", "a", "aa", "\u{00e9}"][rng.below(4)]),
        6 => {
            let car = rand_lispval(rng, env, pool, depth - 1);
            let cdr = rand_lispval(rng, env, pool, depth - 1);
            LispVal::cons(car, cdr)
        }
        _ => {
            let n = rng.below(3);
            let items: Vec<LispVal> = (0..n)
                .map(|_| rand_lispval(rng, env, pool, depth - 1))
                .collect();
            LispVal::Array(Shared::new(SharedCell::new(items)))
        }
    };
    pool.push(v.clone());
    v
}

/// Call `name` through three independent code paths and assert they agree.
fn agree3(j: &Jit, name: &str, args: &[Value]) -> Value {
    j.compile_all();
    let compiled = j.call(name, args).unwrap();
    let (traced, _log) = j.trace_call(name, args).unwrap();
    j.deoptimize_all();
    let interpreted = j.call(name, args).unwrap();
    j.compile_all();
    assert!(
        val_eq_boxed(&compiled, &interpreted),
        "{name}: compiled vs typed-core interpreter disagree ({compiled:?} vs {interpreted:?})"
    );
    assert!(
        val_eq_boxed(&compiled, &traced),
        "{name}: compiled vs tracing interpreter disagree ({compiled:?} vs {traced:?})"
    );
    compiled
}

/// `val_eq` extended to boxed results (which compare by `LispVal` equality —
/// the same relation the intrinsic uses, which is the point: a tier that
/// unboxed the wrong cell yields a value that is not `EQUAL` to the others').
fn val_eq_boxed(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Boxed(x), Value::Boxed(y)) => x == y,
        _ => val_eq(a, b),
    }
}

#[test]
fn brutal_boxed_equal_hash_contract_across_tiers() {
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        let n = env_usize("BRUTAL_BOXED", if brutal { 20_000 } else { 2_000 });
        let env = Environment::new_with_builtins();

        let mut j = Jit::new();
        for src in [
            "(defun-typed (b-eq bool) ((a boxed) (b boxed)) (equal a b))",
            "(defun-typed (b-hash int64) ((a boxed)) (hash-code a))",
            "(defun-typed (b-id boxed) ((a boxed)) a)",
            // Movement through control flow and a local binding: the handle
            // must survive an `if` and a `let-typed` unchanged.
            "(defun-typed (b-pick boxed) ((p bool) (a boxed) (b boxed)) (if p a b))",
        ] {
            let form = read(src, &env).unwrap_or_else(|e| panic!("read failed for `{src}`: {e}"));
            j.define(&form)
                .unwrap_or_else(|e| panic!("define failed for `{src}`: {e}"));
        }

        let mut equal_pairs = 0u64;
        let mut checked = 0u64;
        for s in 0..n {
            let mut rng = Rng::new(0xB0DED ^ s as u64);
            let mut pool: Vec<LispVal> = Vec::new();
            let a = rand_lispval(&mut rng, &env, &mut pool, 3);
            let b = rand_lispval(&mut rng, &env, &mut pool, 3);

            let va = Value::Boxed(a.clone());
            let vb = Value::Boxed(b.clone());

            // (2) three-way tier agreement on each observation.
            let eq = match agree3(&j, "b-eq", &[va.clone(), vb.clone()]) {
                Value::Bool(x) => x,
                other => panic!("b-eq returned {other:?}"),
            };
            let ha = match agree3(&j, "b-hash", std::slice::from_ref(&va)) {
                Value::Int(x) => x,
                other => panic!("b-hash returned {other:?}"),
            };
            let hb = match agree3(&j, "b-hash", std::slice::from_ref(&vb)) {
                Value::Int(x) => x,
                other => panic!("b-hash returned {other:?}"),
            };

            // (1) THE contract, oracle-free: EQUAL implies equal hashes.
            if eq {
                equal_pairs += 1;
                assert_eq!(
                    ha, hb,
                    "EQUAL values hashed differently: {a:?} vs {b:?} ({ha} vs {hb})"
                );
            }

            // (3) membrane check against the tree-walker's own EQUAL.
            // NOTE: this membrane (`jit::parse::value_to_lispval`) encodes a
            // `bool` result as `Number(0|1)`, NOT as `NIL`/`T` — unlike
            // `evaluator::functions::typed_to_lispval`, which does use
            // NIL/T. Both predate #476; the discrepancy is real but out of
            // scope here, so this test asserts the behavior that exists
            // rather than the one Lisp truthiness would suggest. Reading
            // `Number(0)` as "true" (only NIL is false in Lisp) would make
            // this assertion vacuous in the false direction.
            let tw = j.call_lisp("b-eq", &[a.clone(), b.clone()]).unwrap();
            let tw_true = match tw {
                LispVal::Number(n) => n != 0,
                LispVal::Nil => false,
                other => panic!("b-eq via call_lisp returned unexpected {other:?}"),
            };
            assert_eq!(
                eq, tw_true,
                "typed vs call_lisp EQUAL disagree on {a:?} / {b:?}"
            );

            // Cross-check the shared hasher is reached identically from the
            // typed tier and from ordinary Rust.
            assert_eq!(
                ha,
                lamedh::hash_code(&a),
                "typed hash-code != crate::hash_code on {a:?}"
            );

            // (4) round-trip identity, and movement through if/let.
            match agree3(&j, "b-id", std::slice::from_ref(&va)) {
                Value::Boxed(out) => assert!(out == a, "round-trip changed {a:?} into {out:?}"),
                other => panic!("b-id returned {other:?}"),
            }
            match agree3(&j, "b-pick", &[Value::Bool(true), va.clone(), vb.clone()]) {
                Value::Boxed(out) => {
                    assert!(out == a, "if-true branch returned {out:?}, want {a:?}")
                }
                other => panic!("b-pick returned {other:?}"),
            }
            checked += 1;
        }
        eprintln!(
            "brutal_boxed: {checked} value pairs agreed across 3 tiers; \
             {equal_pairs} were EQUAL and hashed identically"
        );
        assert!(
            equal_pairs > 0,
            "generator never produced an EQUAL pair — the hash law was never actually exercised"
        );
    });
}

#[test]
fn brutal_boxed_array_ops_are_panic_free_and_alias() {
    lamedh::with_large_stack(|| {
        let brutal = std::env::var("BRUTAL").is_ok();
        let n = env_usize("BRUTAL_BOXED_ARR", if brutal { 20_000 } else { 2_000 });
        let env = Environment::new_with_builtins();

        let mut j = Jit::new();
        for src in [
            "(defun-typed (b-len int64) ((a boxed)) (array-length* a))",
            "(defun-typed (b-get boxed) ((a boxed) (i int64)) (fetch a i))",
            "(defun-typed (b-put boxed) ((a boxed) (i int64) (v boxed)) (store a i v))",
        ] {
            let form = read(src, &env).unwrap_or_else(|e| panic!("read failed for `{src}`: {e}"));
            j.define(&form)
                .unwrap_or_else(|e| panic!("define failed for `{src}`: {e}"));
        }
        j.compile_all();

        let mut ok_reads = 0u64;
        let mut errors = 0u64;
        for s in 0..n {
            let mut rng = Rng::new(0xA88A_BEEF ^ s as u64);
            let mut pool: Vec<LispVal> = Vec::new();
            let len = rng.below(4);
            let items: Vec<LispVal> = (0..len)
                .map(|_| rand_lispval(&mut rng, &env, &mut pool, 2))
                .collect();
            let arr = LispVal::Array(Shared::new(SharedCell::new(items.clone())));
            // Index mix. A purely adversarial draw almost never lands in range
            // (lengths here are 0..3), which would leave the SUCCESS path of
            // `fetch` barely covered while the error path got hammered — so
            // half the draws are deliberately in range when one exists. The
            // rest stay hostile, split between the near misses (just past the
            // end, small negatives) and full-range `nasty_i64` draws
            // (`i64::MIN`/`i64::MAX`-ish), which would wrap if an index were
            // ever cast to `usize` unchecked. `% 8 - 3` alone never produces
            // the latter: `i64::MIN % 8 == 0`.
            let idx = if len > 0 && rng.below(2) == 0 {
                rng.below(len) as i64
            } else if rng.below(2) == 0 {
                rng.nasty_i64() % 8 - 3
            } else {
                rng.nasty_i64()
            };

            // A non-array receiver must ALSO be handled without unwinding.
            let receiver = if rng.below(8) == 0 {
                rand_lispval(&mut rng, &env, &mut pool, 1)
            } else {
                arr.clone()
            };
            // The receiver may be an ALIASED array drawn from the pool rather
            // than `arr`, so every expectation below is derived from the
            // receiver itself — never from `arr`/`items`.
            let recv_items: Option<Vec<LispVal>> = match &receiver {
                LispVal::Array(c) => Some(c.borrow().clone()),
                _ => None,
            };

            // Every call below is contractually panic-free: out of range or a
            // non-array receiver records an error and substitutes, never unwinds.
            match j.call("b-len", &[Value::Boxed(receiver.clone())]) {
                Ok(Value::Int(got)) => {
                    let want = recv_items.as_ref().unwrap_or_else(|| {
                        panic!("array-length* succeeded on a non-array {receiver:?}")
                    });
                    assert_eq!(got, want.len() as i64, "array-length* on {receiver:?}");
                }
                Ok(other) => panic!("b-len returned {other:?}"),
                Err(_) => errors += 1,
            }
            match j.call("b-get", &[Value::Boxed(receiver.clone()), Value::Int(idx)]) {
                Ok(Value::Boxed(got)) => {
                    let want = match &recv_items {
                        Some(its) if idx >= 0 && (idx as usize) < its.len() => {
                            Some(its[idx as usize].clone())
                        }
                        _ => None,
                    };
                    match want {
                        Some(w) => {
                            assert!(got == w, "fetch {idx} gave {got:?}, want {w:?}");
                            ok_reads += 1;
                        }
                        // A non-array receiver or an out-of-range index must
                        // surface as `Err` (a recorded error), never as a
                        // successful read of something.
                        None => panic!("fetch {idx} succeeded on {receiver:?} (got {got:?})"),
                    }
                }
                Ok(other) => panic!("b-get returned {other:?}"),
                Err(_) => errors += 1,
            }

            // The aliasing property: a store through a handle mutates the
            // CALLER's own LispVal::Array, with no write-back step, because the
            // root table holds a clone that shares the same `Shared`.
            if len > 0 {
                let i = rng.below(len) as i64;
                let fresh = LispVal::Number(rng.nasty_i64());
                // An in-range store on a real array has no failure mode: a
                // skipped `Err` here would hide a broken `store`, so unwrap.
                j.call(
                    "b-put",
                    &[
                        Value::Boxed(arr.clone()),
                        Value::Int(i),
                        Value::Boxed(fresh.clone()),
                    ],
                )
                .unwrap_or_else(|e| panic!("in-range store at {i} failed: {e}"));
                let LispVal::Array(cell) = &arr else {
                    unreachable!("arr is constructed as an array above")
                };
                let seen = cell.borrow()[i as usize].clone();
                assert!(
                    seen == fresh,
                    "store through a handle did not alias the caller's array \
                     (slot {i} is {seen:?}, want {fresh:?})"
                );
            }
        }
        eprintln!(
            "brutal_boxed_array: {ok_reads} in-range reads verified, {errors} recorded errors"
        );
    });
}
