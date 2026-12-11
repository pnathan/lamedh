//! Prototype WebAssembly tier for typed code (#672, design study).
//!
//! Lowers a typed function's inlined [`Core`] body to a tiny standalone
//! WebAssembly module, the way `native.rs` lowers it to Cranelift IR. The host
//! (JS `WebAssembly.Instance`, or wasmtime) instantiates the module against the
//! interpreter's own linear memory and function table, appends the exported
//! function to that table, and hands the index back to
//! [`super::Jit::wasm_tier_install`]; [`super::TypedFn`]'s `invoke_once` then
//! calls it through the same `(args_ptr, ctx_ptr) -> word` ABI the native
//! edition uses.
//!
//! The module has no imports beyond the interpreter's `memory` and
//! `__indirect_function_table`: runtime services (the index-error reporter)
//! are reached by `call_indirect` through Rust function pointers, which on
//! `wasm32` are indices into that table.
//!
//! Scope of the prototype: leaf functions over `int64`/`float64`/`float32`
//! scalars and flat typed arrays — literals, locals, arithmetic with the
//! kernel's overflow/div-by-zero flags, comparisons, `if`/`and`/`or`/`not`,
//! `let`/`setq`/sequences, `while` and literal-step `for` (with #436's
//! bounds-check versioning), `fetch`/`store`/`array-length*`, the
//! `float32` conversions, `sqrt` and `floor`/`ceiling`/`truncate`. Anything
//! else returns `Err` and the function stays on the closure tier.

use super::bounds::{self, Bound};
use super::runtime::Ctx;
use super::{BinOp, CmpOp, ConvOp, Core, FUnOp, NumKind, Ty};

/// The value representation of a WebAssembly local or stack value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rep {
    I64,
    F64,
    F32,
    I32,
}

impl Rep {
    fn valtype(self) -> u8 {
        match self {
            Rep::I32 => 0x7f,
            Rep::I64 => 0x7e,
            Rep::F32 => 0x7d,
            Rep::F64 => 0x7c,
        }
    }
    fn of_ty(ty: &Ty) -> Rep {
        match ty {
            Ty::Float64 => Rep::F64,
            Ty::Float32 => Rep::F32,
            _ => Rep::I64,
        }
    }
}

/// Runtime hook reached from generated code by `call_indirect`: record the
/// evaluator's out-of-range index error exactly as the closure tier does.
extern "C" fn rt_index_error(ctx: *const Ctx<'_>, idx: i64, len: i64, is_store: u32) {
    // SAFETY: generated code passes the `ctx` pointer it was called with,
    // which `TypedFn::invoke_once` derived from a live `&Ctx`.
    let ctx = unsafe { &*ctx };
    ctx.record_index_error(idx, len, is_store != 0);
}

/// Runtime hook for the libm intrinsics (`sin`, `cos`, `tan`, `exp`, `log`,
/// `round`): the very function the closure tier computes them with, so the
/// wasm tier is bit-identical to it on the same host.
extern "C" fn rt_ftrans(op: u64, x: f64) -> u64 {
    FUnOp::from_opcode(op).apply_word(x)
}

/// Type indices inside every emitted module.
const T_ENTRY: u32 = 0; // (args: i32, ctx: i32) -> i64
const T_INDEX_ERROR: u32 = 1; // (ctx: i32, idx: i64, len: i64, is_store: i32) -> ()
const T_FTRANS: u32 = 2; // (op: i64, x: f64) -> i64

/// Deepest nesting of versioned loops (each level doubles the inner loop).
const MAX_VERSION_DEPTH: usize = 2;

const ARGS: u32 = 0;
const CTX: u32 = 1;

struct Emitter {
    code: Vec<u8>,
    /// Representations of locals after the two parameters: slots first.
    locals: Vec<Rep>,
    /// Per Core slot representation.
    rep: Vec<Rep>,
    /// `(array slot, index slot)` pairs proven in bounds in the current loop copy.
    unchecked: Vec<(usize, usize)>,
    version_depth: usize,
    overflow_off: u32,
    div_zero_off: u32,
    rt_index_error: u32,
    rt_ftrans: u32,
}

type R<T> = Result<T, String>;

fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        let done = (v == 0 && b & 0x40 == 0) || (v == -1 && b & 0x40 != 0);
        if done {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn name(out: &mut Vec<u8>, s: &str) {
    uleb(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn section(module: &mut Vec<u8>, id: u8, body: &[u8]) {
    module.push(id);
    uleb(module, body.len() as u64);
    module.extend_from_slice(body);
}

fn unsupported(c: &Core) -> String {
    let mut s = format!("{c:?}");
    if let Some(cut) = s.find('(') {
        s.truncate(cut);
    }
    s.truncate(40);
    format!("wasm tier: unsupported Core node `{s}`")
}

impl Emitter {
    fn op(&mut self, b: u8) {
        self.code.push(b);
    }
    fn lget(&mut self, l: u32) {
        self.code.push(0x20);
        uleb(&mut self.code, l.into());
    }
    fn lset(&mut self, l: u32) {
        self.code.push(0x21);
        uleb(&mut self.code, l.into());
    }
    fn ltee(&mut self, l: u32) {
        self.code.push(0x22);
        uleb(&mut self.code, l.into());
    }
    fn i32c(&mut self, v: i32) {
        self.code.push(0x41);
        sleb(&mut self.code, v.into());
    }
    fn i64c(&mut self, v: i64) {
        self.code.push(0x42);
        sleb(&mut self.code, v);
    }
    fn f64c(&mut self, v: f64) {
        self.code.push(0x44);
        self.code.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    fn f32c(&mut self, bits: u32) {
        self.code.push(0x43);
        self.code.extend_from_slice(&bits.to_le_bytes());
    }
    /// A memory instruction with its `memarg`.
    fn mem(&mut self, opcode: u8, align: u32, offset: u32) {
        self.code.push(opcode);
        uleb(&mut self.code, align.into());
        uleb(&mut self.code, offset.into());
    }
    fn block(&mut self, opcode: u8, ty: Option<Rep>) {
        self.code.push(opcode);
        self.code.push(ty.map_or(0x40, Rep::valtype));
    }
    fn end(&mut self) {
        self.code.push(0x0b);
    }
    fn temp(&mut self, r: Rep) -> u32 {
        self.locals.push(r);
        2 + self.locals.len() as u32 - 1
    }
    fn slot(&self, s: usize) -> u32 {
        2 + s as u32
    }
    fn zero(&mut self, r: Rep) {
        match r {
            Rep::I64 => self.i64c(0),
            Rep::F64 => self.f64c(0.0),
            Rep::F32 => self.f32c(0),
            Rep::I32 => self.i32c(0),
        }
    }

    /// Reinterpret the value on the stack between word representations:
    /// a bit-exact view change, never a numeric conversion.
    fn convert(&mut self, from: Rep, to: Rep) {
        if from == to {
            return;
        }
        // Route everything through the I64 word.
        match from {
            Rep::I64 => {}
            Rep::F64 => self.op(0xbd), // i64.reinterpret_f64
            Rep::F32 => {
                self.op(0xbc); // i32.reinterpret_f32
                self.op(0xad); // i64.extend_i32_u
            }
            Rep::I32 => self.op(0xad),
        }
        match to {
            Rep::I64 => {}
            Rep::F64 => self.op(0xbf), // f64.reinterpret_i64
            Rep::F32 => {
                self.op(0xa7); // i32.wrap_i64
                self.op(0xbe); // f32.reinterpret_i32
            }
            Rep::I32 => self.op(0xa7),
        }
    }

    /// The representation `c` naturally produces (pure, no emission).
    fn natural(&self, c: &Core) -> Rep {
        match c {
            Core::LitF(_) | Core::IntToFloat(_) => Rep::F64,
            Core::Var(s) => self.rep[*s],
            Core::Bin(NumKind::F, ..) => Rep::F64,
            Core::Bin(NumKind::F32, ..) => Rep::F32,
            Core::If(_, a, b) => {
                let (x, y) = (self.natural(a), self.natural(b));
                if x == y { x } else { Rep::I64 }
            }
            Core::Let(_, _, b) => self.natural(b),
            Core::Seq(xs) => xs.last().map_or(Rep::I64, |x| self.natural(x)),
            Core::Assign(s, _) => self.rep[*s],
            Core::ArrayGetF32(..) | Core::ArraySetF32(..) => Rep::F32,
            Core::ArraySet(_, _, v) => match self.natural(v) {
                Rep::F32 => Rep::I64,
                r => r,
            },
            Core::Conv(ConvOp::F32ToF64, _) => Rep::F64,
            Core::Conv(_, _) => Rep::F32,
            Core::FUnary(FUnOp::Sqrt, _) => Rep::F64,
            _ => Rep::I64,
        }
    }

    /// Emit `c` leaving its word on the stack in representation `want`.
    fn val(&mut self, c: &Core, want: Rep) -> R<()> {
        match c {
            Core::LitI(n) => match want {
                Rep::I64 => self.i64c(*n),
                Rep::F64 => self.f64c(f64::from_bits(*n as u64)),
                Rep::F32 => self.f32c(*n as u32),
                Rep::I32 => self.i32c(*n as i32),
            },
            Core::LitF(f) => match want {
                Rep::F64 => self.f64c(*f),
                Rep::I64 => self.i64c(f.to_bits() as i64),
                Rep::F32 => self.f32c(f.to_bits() as u32),
                Rep::I32 => self.i32c(f.to_bits() as i32),
            },
            Core::ArrayGet(a, i) if want != Rep::I32 => self.array_get(a, i, 3, want)?,
            _ => {
                let r = self.nat(c)?;
                self.convert(r, want);
            }
        }
        Ok(())
    }

    /// Emit `c` as an `i32` truth value (word != 0).
    fn cond(&mut self, c: &Core) -> R<()> {
        match c {
            Core::Cmp(k, op, a, b) => {
                let (r, base) = match k {
                    NumKind::I => (Rep::I64, 0x51u8),
                    NumKind::F => (Rep::F64, 0x61),
                    NumKind::F32 => (Rep::F32, 0x5b),
                };
                self.val(a, r)?;
                self.val(b, r)?;
                let code = if matches!(k, NumKind::I) {
                    // i64: eq ne lt_s lt_u gt_s gt_u le_s le_u ge_s ge_u
                    match op {
                        CmpOp::Eq => 0x51,
                        CmpOp::Ne => 0x52,
                        CmpOp::Lt => 0x53,
                        CmpOp::Gt => 0x55,
                        CmpOp::Le => 0x57,
                        CmpOp::Ge => 0x59,
                    }
                } else {
                    base + match op {
                        CmpOp::Eq => 0,
                        CmpOp::Ne => 1,
                        CmpOp::Lt => 2,
                        CmpOp::Gt => 3,
                        CmpOp::Le => 4,
                        CmpOp::Ge => 5,
                    }
                };
                self.op(code);
            }
            Core::Not(a) => {
                self.cond(a)?;
                self.op(0x45); // i32.eqz
            }
            Core::And(a, b) => {
                self.cond(a)?;
                self.block(0x04, Some(Rep::I32));
                self.cond(b)?;
                self.op(0x05);
                self.i32c(0);
                self.end();
            }
            Core::Or(a, b) => {
                self.cond(a)?;
                self.block(0x04, Some(Rep::I32));
                self.i32c(1);
                self.op(0x05);
                self.cond(b)?;
                self.end();
            }
            Core::LitI(n) => self.i32c((*n != 0) as i32),
            _ => {
                self.val(c, Rep::I64)?;
                self.i64c(0);
                self.op(0x52); // i64.ne
            }
        }
        Ok(())
    }

    /// Emit `c` in its natural representation; returns it.
    fn nat(&mut self, c: &Core) -> R<Rep> {
        Ok(match c {
            Core::LitI(n) => {
                self.i64c(*n);
                Rep::I64
            }
            Core::LitF(f) => {
                self.f64c(*f);
                Rep::F64
            }
            Core::Var(s) => {
                self.lget(self.slot(*s));
                self.rep[*s]
            }
            Core::Bin(NumKind::I, op, a, b) => {
                self.int_bin(*op, a, b)?;
                Rep::I64
            }
            Core::Bin(k, op, a, b) => {
                let (r, base) = if matches!(k, NumKind::F) {
                    (Rep::F64, 0xa0u8)
                } else {
                    (Rep::F32, 0x92u8)
                };
                self.val(a, r)?;
                self.val(b, r)?;
                let off = match op {
                    BinOp::Add => 0,
                    BinOp::Sub => 1,
                    BinOp::Mul => 2,
                    BinOp::Div => 3,
                    _ => return Err(unsupported(c)),
                };
                self.op(base + off);
                r
            }
            Core::Cmp(..) | Core::Not(_) | Core::And(..) | Core::Or(..) => {
                self.cond(c)?;
                self.op(0xad); // i64.extend_i32_u
                Rep::I64
            }
            Core::If(t, a, b) => {
                let r = self.natural(c);
                self.cond(t)?;
                self.block(0x04, Some(r));
                self.val(a, r)?;
                self.op(0x05);
                self.val(b, r)?;
                self.end();
                r
            }
            Core::Let(s, init, body) => {
                self.val(init, self.rep[*s])?;
                self.lset(self.slot(*s));
                self.nat(body)?
            }
            Core::Seq(xs) => {
                let (last, init) = xs.split_last().ok_or("wasm tier: empty Seq")?;
                for x in init {
                    self.stmt(x)?;
                }
                self.nat(last)?
            }
            Core::Assign(s, v) => {
                let r = self.rep[*s];
                self.val(v, r)?;
                self.ltee(self.slot(*s));
                r
            }
            Core::While(..) | Core::For { .. } => {
                self.stmt(c)?;
                self.i64c(0);
                Rep::I64
            }
            Core::ArrayGet(a, i) => {
                self.array_get(a, i, 3, Rep::I64)?;
                Rep::I64
            }
            Core::ArrayGetF32(a, i) => {
                self.array_get(a, i, 2, Rep::F32)?;
                Rep::F32
            }
            Core::ArraySet(a, i, v) => {
                let r = self.natural(c);
                self.array_set(a, i, v, 3, r, true)?;
                r
            }
            Core::ArraySetF32(a, i, v) => {
                self.array_set(a, i, v, 2, Rep::F32, true)?;
                Rep::F32
            }
            Core::ArrayLen(a) => {
                self.val(a, Rep::I64)?;
                self.op(0xa7);
                self.mem(0x29, 3, 0); // i64.load
                Rep::I64
            }
            Core::IntToFloat(a) => {
                self.val(a, Rep::I64)?;
                self.op(0xb9); // f64.convert_i64_s
                Rep::F64
            }
            Core::Conv(op, a) => match op {
                ConvOp::F32ToF64 => {
                    self.val(a, Rep::F32)?;
                    self.op(0xbb); // f64.promote_f32
                    Rep::F64
                }
                ConvOp::F64ToF32 => {
                    self.val(a, Rep::F64)?;
                    self.op(0xb6); // f32.demote_f64
                    Rep::F32
                }
                ConvOp::IntToF32 => {
                    self.val(a, Rep::I64)?;
                    self.op(0xb4); // f32.convert_i64_s
                    Rep::F32
                }
            },
            Core::FUnary(op, a) => {
                self.val(a, Rep::F64)?;
                match op {
                    FUnOp::Sqrt => {
                        self.op(0x9f);
                        return Ok(Rep::F64);
                    }
                    FUnOp::Floor => self.op(0x9c),
                    FUnOp::Ceil => self.op(0x9b),
                    FUnOp::Trunc => self.op(0x9d),
                    _ => {
                        // libm through the table: (op, x) -> word.
                        let t = self.temp(Rep::F64);
                        self.lset(t);
                        self.i64c(op.opcode() as i64);
                        self.lget(t);
                        self.i32c(self.rt_ftrans as i32);
                        self.op(0x11);
                        uleb(&mut self.code, T_FTRANS.into());
                        uleb(&mut self.code, 0);
                        return Ok(Rep::I64);
                    }
                }
                // Saturating f64 -> i64, NaN -> 0: Rust's `as`.
                self.op(0xfc);
                uleb(&mut self.code, 6); // i64.trunc_sat_f64_s
                Rep::I64
            }
            _ => return Err(unsupported(c)),
        })
    }

    /// Emit `c` for effect only.
    fn stmt(&mut self, c: &Core) -> R<()> {
        match c {
            Core::LitI(_) | Core::LitF(_) | Core::Var(_) => {}
            Core::Seq(xs) => {
                for x in xs {
                    self.stmt(x)?;
                }
            }
            Core::Let(s, init, body) => {
                self.val(init, self.rep[*s])?;
                self.lset(self.slot(*s));
                self.stmt(body)?;
            }
            Core::Assign(s, v) => {
                self.val(v, self.rep[*s])?;
                self.lset(self.slot(*s));
            }
            Core::If(t, a, b) => {
                self.cond(t)?;
                self.block(0x04, None);
                self.stmt(a)?;
                self.op(0x05);
                self.stmt(b)?;
                self.end();
            }
            Core::While(t, b) => self.while_(t, b)?,
            Core::For {
                slot,
                start,
                end,
                step,
                body,
            } => self.for_(*slot, start, end, step, body)?,
            Core::ArraySet(a, i, v) => {
                let r = self.natural(c);
                self.array_set(a, i, v, 3, r, false)?;
            }
            Core::ArraySetF32(a, i, v) => self.array_set(a, i, v, 2, Rep::F32, false)?,
            _ => {
                self.nat(c)?;
                self.op(0x1a); // drop
            }
        }
        Ok(())
    }

    /// Set a `Ctx` flag byte when the `i32` on the stack is nonzero.
    fn set_flag(&mut self, off: u32) {
        self.block(0x04, None);
        self.lget(CTX);
        self.i32c(1);
        self.mem(0x3a, 0, off); // i32.store8
        self.end();
    }

    /// `int64` arithmetic with the kernel's OVERFLOW / DIV-BY-ZERO flags,
    /// mirroring `native.rs`'s `int_bin` value for value.
    fn int_bin(&mut self, op: BinOp, a: &Core, b: &Core) -> R<()> {
        let (x, y) = (self.temp(Rep::I64), self.temp(Rep::I64));
        self.val(a, Rep::I64)?;
        self.lset(x);
        self.val(b, Rep::I64)?;
        self.lset(y);
        let r = self.temp(Rep::I64);
        match op {
            BinOp::Add | BinOp::Sub => {
                self.lget(x);
                self.lget(y);
                self.op(if matches!(op, BinOp::Add) { 0x7c } else { 0x7d });
                self.lset(r);
                // add: ((x^r)&(y^r)) < 0; sub: ((x^y)&(x^r)) < 0
                if matches!(op, BinOp::Add) {
                    self.lget(x);
                    self.lget(r);
                    self.op(0x85);
                    self.lget(y);
                    self.lget(r);
                    self.op(0x85);
                } else {
                    self.lget(x);
                    self.lget(y);
                    self.op(0x85);
                    self.lget(x);
                    self.lget(r);
                    self.op(0x85);
                }
                self.op(0x83);
                self.i64c(0);
                self.op(0x53); // i64.lt_s
                self.set_flag(self.overflow_off);
                self.lget(r);
            }
            BinOp::Mul => {
                self.lget(x);
                self.lget(y);
                self.op(0x7e);
                self.lset(r);
                // overflow = x != 0 && (x == -1 ? y == MIN : r / x != y)
                self.lget(x);
                self.op(0x50); // i64.eqz
                self.block(0x04, Some(Rep::I32));
                self.i32c(0);
                self.op(0x05);
                self.lget(x);
                self.i64c(-1);
                self.op(0x51);
                self.block(0x04, Some(Rep::I32));
                self.lget(y);
                self.i64c(i64::MIN);
                self.op(0x51);
                self.op(0x05);
                self.lget(r);
                self.lget(x);
                self.op(0x7f); // div_s
                self.lget(y);
                self.op(0x52);
                self.end();
                self.end();
                self.set_flag(self.overflow_off);
                self.lget(r);
            }
            BinOp::Div | BinOp::Mod | BinOp::Rem => {
                let (zero, ovf) = (self.temp(Rep::I32), self.temp(Rep::I32));
                self.lget(y);
                self.op(0x50);
                self.ltee(zero);
                self.set_flag(self.div_zero_off);
                self.lget(x);
                self.i64c(i64::MIN);
                self.op(0x51);
                self.lget(y);
                self.i64c(-1);
                self.op(0x51);
                self.op(0x71); // i32.and
                self.lset(ovf);
                if !matches!(op, BinOp::Mod) {
                    self.lget(ovf);
                    self.set_flag(self.overflow_off);
                }
                // safe_y = (zero | ovf) ? 1 : y
                let sy = self.temp(Rep::I64);
                self.i64c(1);
                self.lget(y);
                self.lget(zero);
                self.lget(ovf);
                self.op(0x72); // i32.or
                self.op(0x1b); // select
                self.lset(sy);
                self.lget(x);
                self.lget(sy);
                match op {
                    BinOp::Div => self.op(0x7f),
                    _ => self.op(0x81), // rem_s
                }
                if matches!(op, BinOp::Mod) {
                    // Euclidean: r < 0 ? (y < 0 ? r - y : r + y) : r
                    self.lset(r);
                    self.lget(r);
                    self.i64c(0);
                    self.op(0x53);
                    self.block(0x04, Some(Rep::I64));
                    self.lget(r);
                    self.lget(y);
                    self.op(0x7d);
                    self.lget(r);
                    self.lget(y);
                    self.op(0x7c);
                    self.lget(y);
                    self.i64c(0);
                    self.op(0x53);
                    self.op(0x1b);
                    self.op(0x05);
                    self.lget(r);
                    self.end();
                }
                // y == 0 -> 0
                self.lset(r);
                self.i64c(0);
                self.lget(r);
                self.lget(zero);
                self.op(0x1b);
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::AShr => {
                self.lget(x);
                self.lget(y);
                self.op(match op {
                    BinOp::BitAnd => 0x83,
                    BinOp::BitOr => 0x84,
                    BinOp::BitXor => 0x85,
                    _ => 0x87,
                });
            }
            BinOp::Shl => {
                self.lget(x);
                self.lget(y);
                self.op(0x86);
                self.ltee(r);
                self.lget(y);
                self.op(0x87);
                self.lget(x);
                self.op(0x52);
                self.set_flag(self.overflow_off);
                self.lget(r);
            }
        }
        Ok(())
    }

    fn unchecked_pair(&self, a: &Core, i: &Core) -> Option<(usize, usize)> {
        match (a, i) {
            (Core::Var(a), Core::Var(i)) if self.unchecked.contains(&(*a, *i)) => Some((*a, *i)),
            _ => None,
        }
    }

    /// Push the element address `base + 8 + (i << shift)` (as `i32`); the
    /// caller adds the 8-byte header as the memarg offset.
    fn addr(&mut self, base: impl Fn(&mut Self), idx: impl Fn(&mut Self), shift: i32) {
        base(self);
        self.op(0xa7);
        idx(self);
        self.op(0xa7);
        self.i32c(shift);
        self.op(0x74); // i32.shl
        self.op(0x6a); // i32.add
    }

    fn load_op(shift: i32, r: Rep) -> (u8, u32) {
        match (shift, r) {
            (2, _) => (0x2a, 2), // f32.load
            (_, Rep::F64) => (0x2b, 3),
            (_, Rep::F32) => (0x2a, 2), // low half of the word
            _ => (0x29, 3),
        }
    }

    fn store_op(shift: i32, r: Rep) -> (u8, u32) {
        match (shift, r) {
            (2, _) => (0x38, 2),
            (_, Rep::F64) => (0x39, 3),
            _ => (0x37, 3),
        }
    }

    fn index_error(&mut self, idx: u32, len: u32, is_store: bool) {
        self.lget(CTX);
        self.lget(idx);
        self.lget(len);
        self.i32c(is_store as i32);
        self.i32c(self.rt_index_error as i32);
        self.op(0x11);
        uleb(&mut self.code, T_INDEX_ERROR.into());
        uleb(&mut self.code, 0);
    }

    fn array_get(&mut self, a: &Core, i: &Core, shift: i32, want: Rep) -> R<()> {
        let (op, align) = Self::load_op(shift, want);
        if let Some((sa, si)) = self.unchecked_pair(a, i) {
            let (la, li) = (self.slot(sa), self.slot(si));
            self.addr(|s| s.lget(la), |s| s.lget(li), shift);
            self.mem(op, align, 8);
            return Ok(());
        }
        let (p, ix, len) = (
            self.temp(Rep::I64),
            self.temp(Rep::I64),
            self.temp(Rep::I64),
        );
        self.val(a, Rep::I64)?;
        self.lset(p);
        self.val(i, Rep::I64)?;
        self.lset(ix);
        self.lget(p);
        self.op(0xa7);
        self.mem(0x29, 3, 0);
        self.ltee(len);
        self.lget(ix);
        self.op(0x56); // len >u ix
        self.block(0x04, Some(want));
        self.addr(|s| s.lget(p), |s| s.lget(ix), shift);
        self.mem(op, align, 8);
        self.op(0x05);
        self.index_error(ix, len, false);
        self.zero(want);
        self.end();
        Ok(())
    }

    /// `store`: evaluate array, index, value (in that order), then the
    /// bounds check; out of range records the error and stores nothing.
    fn array_set(
        &mut self,
        a: &Core,
        i: &Core,
        v: &Core,
        shift: i32,
        vr: Rep,
        keep: bool,
    ) -> R<()> {
        let (op, align) = Self::store_op(shift, vr);
        let tv = self.temp(vr);
        if let Some((sa, si)) = self.unchecked_pair(a, i) {
            self.val(v, vr)?;
            self.lset(tv);
            let (la, li) = (self.slot(sa), self.slot(si));
            self.addr(|s| s.lget(la), |s| s.lget(li), shift);
            self.lget(tv);
            self.mem(op, align, 8);
        } else {
            let (p, ix, len) = (
                self.temp(Rep::I64),
                self.temp(Rep::I64),
                self.temp(Rep::I64),
            );
            self.val(a, Rep::I64)?;
            self.lset(p);
            self.val(i, Rep::I64)?;
            self.lset(ix);
            self.val(v, vr)?;
            self.lset(tv);
            self.lget(p);
            self.op(0xa7);
            self.mem(0x29, 3, 0);
            self.ltee(len);
            self.lget(ix);
            self.op(0x56);
            self.block(0x04, None);
            self.addr(|s| s.lget(p), |s| s.lget(ix), shift);
            self.lget(tv);
            self.mem(op, align, 8);
            self.op(0x05);
            self.index_error(ix, len, true);
            self.end();
        }
        if keep {
            self.lget(tv);
        }
        Ok(())
    }

    /// `i64` word of a slot (for guards).
    fn slot_word(&mut self, s: usize) {
        self.lget(self.slot(s));
        let r = self.rep[s];
        self.convert(r, Rep::I64);
    }

    fn len_of(&mut self, a: usize) {
        self.slot_word(a);
        self.op(0xa7);
        self.mem(0x29, 3, 0);
    }

    /// Run `emit(fast)` twice under a one-time guard already on the stack.
    fn versioned(
        &mut self,
        pairs: &[(usize, usize)],
        emit: impl Fn(&mut Self, bool) -> R<()>,
    ) -> R<()> {
        self.block(0x04, None);
        self.version_depth += 1;
        let mark = self.unchecked.len();
        self.unchecked.extend_from_slice(pairs);
        emit(self, true)?;
        self.unchecked.truncate(mark);
        self.op(0x05);
        emit(self, false)?;
        self.version_depth -= 1;
        self.end();
        Ok(())
    }

    fn while_(&mut self, t: &Core, b: &Core) -> R<()> {
        if self.version_depth < MAX_VERSION_DEPTH
            && let Some(plan) = bounds::plan_while(t, b)
            // The wasm tier hoists only plain `a[i]` accesses; a plan made
            // only of offset accesses (`a[i + c]`) keeps every check.
            && !plan.arrays.is_empty()
        {
            // i0 >= 0 && n <= len(a) for every hoisted array.
            self.slot_word(plan.idx);
            self.i64c(0);
            self.op(0x59); // ge_s
            for &a in &plan.arrays {
                match plan.bound {
                    Bound::Var(n) => self.slot_word(n),
                    Bound::Lit(k) => self.i64c(k),
                    Bound::Len(x) => self.len_of(x),
                }
                self.len_of(a);
                self.op(0x57); // le_s
                self.op(0x71);
            }
            let pairs: Vec<_> = plan.arrays.iter().map(|&a| (a, plan.idx)).collect();
            let (idx, step) = (plan.idx, plan.step);
            self.versioned(&pairs, |s, fast| {
                s.while_loop(t, b, fast.then_some((idx, step)))
            })
        } else {
            self.while_loop(t, b, None)
        }
    }

    fn while_loop(&mut self, t: &Core, b: &Core, fast: Option<(usize, i64)>) -> R<()> {
        self.block(0x02, None);
        self.block(0x03, None);
        self.cond(t)?;
        self.op(0x45);
        self.op(0x0d); // br_if 1
        uleb(&mut self.code, 1);
        match (fast, b) {
            (Some((i, c)), Core::Seq(stmts)) => {
                let (_, init) = stmts.split_last().expect("plan_while saw a Seq");
                for st in init {
                    self.stmt(st)?;
                }
                // Provably non-overflowing increment (see bounds.rs).
                let l = self.slot(i);
                self.lget(l);
                self.i64c(c);
                self.op(0x7c);
                self.lset(l);
            }
            _ => self.stmt(b)?,
        }
        self.op(0x0c); // br 0
        uleb(&mut self.code, 0);
        self.end();
        self.end();
        Ok(())
    }

    fn for_(&mut self, slot: usize, start: &Core, end: &Core, step: &Core, body: &Core) -> R<()> {
        let Core::LitI(c) = *step else {
            return Err("wasm tier: `for` with a computed step".into());
        };
        if c == 0 {
            return Err("wasm tier: `for` with step 0".into());
        }
        let (ts, te) = (self.temp(Rep::I64), self.temp(Rep::I64));
        self.val(start, Rep::I64)?;
        self.lset(ts);
        self.val(end, Rep::I64)?;
        self.lset(te);
        let plan = (self.version_depth < MAX_VERSION_DEPTH)
            .then(|| bounds::plan_for(slot, start, end, step, body))
            .flatten();
        let Some(plan) = plan else {
            return self.for_loop(slot, ts, te, c, body);
        };
        // start >= 0 && end < len(a) for every hoisted array.
        self.lget(ts);
        self.i64c(0);
        self.op(0x59);
        for &a in &plan.arrays {
            self.lget(te);
            self.len_of(a);
            self.op(0x53); // lt_s
            self.op(0x71);
        }
        let pairs: Vec<_> = plan.arrays.iter().map(|&a| (a, slot)).collect();
        self.versioned(&pairs, |s, _| s.for_loop(slot, ts, te, c, body))
    }

    fn for_loop(&mut self, slot: usize, ts: u32, te: u32, c: i64, body: &Core) -> R<()> {
        let i = self.temp(Rep::I64);
        self.lget(ts);
        self.lset(i);
        self.block(0x02, None);
        self.block(0x03, None);
        self.lget(i);
        self.lget(te);
        self.op(if c > 0 { 0x55 } else { 0x53 }); // gt_s / lt_s: past the end
        self.op(0x0d);
        uleb(&mut self.code, 1);
        self.lget(i);
        let r = self.rep[slot];
        self.convert(Rep::I64, r);
        self.lset(self.slot(slot));
        self.stmt(body)?;
        // i + c would overflow: stop (no OVERFLOW flag), as the closure tier.
        self.lget(i);
        if c > 0 {
            self.i64c(i64::MAX - c);
            self.op(0x55);
        } else {
            self.i64c(i64::MIN - c);
            self.op(0x53);
        }
        self.op(0x0d);
        uleb(&mut self.code, 1);
        self.lget(i);
        self.i64c(c);
        self.op(0x7c);
        self.lset(i);
        self.op(0x0c);
        uleb(&mut self.code, 0);
        self.end();
        self.end();
        Ok(())
    }
}

/// Infer each slot's representation: parameters from their declared type,
/// other slots from what is stored in them (plus `float_slots`' reading
/// of float uses). Representation only: every access converts bit-exactly.
fn slot_reps(core: &Core, params: &[Ty], n_slots: usize) -> Vec<Rep> {
    let mut rep = vec![Rep::I64; n_slots];
    for (r, ty) in rep.iter_mut().zip(params) {
        *r = Rep::of_ty(ty);
    }
    let floats = bounds::float_slots(core, n_slots);
    for s in params.len()..n_slots {
        if floats[s] {
            rep[s] = Rep::F64;
        }
    }
    fn walk(c: &Core, e: &mut Emitter, np: usize) {
        if let Core::Let(s, init, _) | Core::Assign(s, init) = c
            && *s >= np
            && e.rep[*s] == Rep::I64
        {
            let r = e.natural(init);
            if r == Rep::F32 {
                e.rep[*s] = r;
            }
        }
        for ch in bounds::children_of(c) {
            walk(ch, e, np);
        }
    }
    let mut e = Emitter {
        code: vec![],
        locals: vec![],
        rep,
        unchecked: vec![],
        version_depth: 0,
        overflow_off: 0,
        div_zero_off: 0,
        rt_index_error: 0,
        rt_ftrans: 0,
    };
    // Two passes reach slots defined from other f32 slots.
    walk(core, &mut e, params.len());
    walk(core, &mut e, params.len());
    e.rep
}

/// Lower one typed function to a WebAssembly module exporting `f`.
pub(super) fn emit_module(core: &Core, params: &[Ty], n_slots: usize) -> Result<Vec<u8>, String> {
    let n_slots = n_slots.max(params.len());
    let rep = slot_reps(core, params, n_slots);
    let mut e = Emitter {
        code: vec![],
        locals: rep.clone(),
        rep,
        unchecked: vec![],
        version_depth: 0,
        overflow_off: Ctx::OVERFLOW_OFFSET as u32,
        div_zero_off: Ctx::DIV_BY_ZERO_OFFSET as u32,
        rt_index_error: rt_index_error as *const () as usize as u32,
        rt_ftrans: rt_ftrans as *const () as usize as u32,
    };
    // Prologue: load each parameter word from `args`.
    for (s, _) in params.iter().enumerate() {
        e.lget(ARGS);
        let (op, align) = match e.rep[s] {
            Rep::F64 => (0x2b, 3),
            Rep::F32 => (0x2a, 2),
            _ => (0x29, 3),
        };
        e.mem(op, align, 8 * s as u32);
        e.lset(e.slot(s));
    }
    e.val(core, Rep::I64)?;
    e.end();

    // Function body: locals declaration + code.
    let mut body = Vec::new();
    uleb(&mut body, e.locals.len() as u64);
    for r in &e.locals {
        uleb(&mut body, 1);
        body.push(r.valtype());
    }
    body.extend_from_slice(&e.code);

    let mut m = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    // Types.
    let mut types = Vec::new();
    uleb(&mut types, 3);
    types.extend_from_slice(&[0x60, 2, 0x7f, 0x7f, 1, 0x7e]);
    types.extend_from_slice(&[0x60, 4, 0x7f, 0x7e, 0x7e, 0x7f, 0]);
    types.extend_from_slice(&[0x60, 2, 0x7e, 0x7c, 1, 0x7e]);
    section(&mut m, 1, &types);
    // Imports: the interpreter's memory and function table.
    let mut imports = Vec::new();
    uleb(&mut imports, 2);
    name(&mut imports, "env");
    name(&mut imports, "memory");
    imports.extend_from_slice(&[0x02, 0x00, 0x00]);
    name(&mut imports, "env");
    name(&mut imports, "table");
    imports.extend_from_slice(&[0x01, 0x70, 0x00, 0x00]);
    section(&mut m, 2, &imports);
    // One function of type T_ENTRY.
    let mut funcs = Vec::new();
    uleb(&mut funcs, 1);
    uleb(&mut funcs, T_ENTRY.into());
    section(&mut m, 3, &funcs);
    let mut exports = Vec::new();
    uleb(&mut exports, 1);
    name(&mut exports, "f");
    exports.extend_from_slice(&[0x00, 0x00]);
    section(&mut m, 7, &exports);
    let mut code = Vec::new();
    uleb(&mut code, 1);
    uleb(&mut code, body.len() as u64);
    code.extend_from_slice(&body);
    section(&mut m, 10, &code);
    Ok(m)
}
