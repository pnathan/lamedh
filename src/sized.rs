//! Integer values of a declared width (issue #821): the types, the values and
//! the conversions between them. `LispVal::Sized` holds the widths up to 32
//! bits and `LispVal::U64` the unsigned 64-bit integers; `LispVal::Number`
//! is the signed 64-bit integer, `s64`. Arithmetic is in
//! `evaluator/sized.rs`.

use crate::LispVal;

/// The type of a sized integer. `S64` is not one: it is `LispVal::Number`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum IntTy {
    /// Signed 8-bit.
    S8,
    /// Unsigned 8-bit.
    U8,
    /// Signed 16-bit.
    S16,
    /// Unsigned 16-bit.
    U16,
    /// Signed 32-bit.
    S32,
    /// Unsigned 32-bit.
    U32,
    /// Unsigned 64-bit.
    U64,
}

impl IntTy {
    /// All seven widths, in declaration order.
    pub const ALL: [IntTy; 7] = [
        IntTy::S8,
        IntTy::U8,
        IntTy::S16,
        IntTy::U16,
        IntTy::S32,
        IntTy::U32,
        IntTy::U64,
    ];

    /// The type name as a symbol: `S8` … `U64`.
    pub fn name(self) -> &'static str {
        match self {
            IntTy::S8 => "S8",
            IntTy::U8 => "U8",
            IntTy::S16 => "S16",
            IntTy::U16 => "U16",
            IntTy::S32 => "S32",
            IntTy::U32 => "U32",
            IntTy::U64 => "U64",
        }
    }

    /// The literal suffix: `s8` … `u64`.
    pub fn suffix(self) -> &'static str {
        match self {
            IntTy::S8 => "s8",
            IntTy::U8 => "u8",
            IntTy::S16 => "s16",
            IntTy::U16 => "u16",
            IntTy::S32 => "s32",
            IntTy::U32 => "u32",
            IntTy::U64 => "u64",
        }
    }

    /// Signedness.
    pub fn signed(self) -> bool {
        !matches!(self, IntTy::U8 | IntTy::U16 | IntTy::U32 | IntTy::U64)
    }

    /// The width in bits.
    pub fn bits(self) -> u32 {
        match self {
            IntTy::S8 | IntTy::U8 => 8,
            IntTy::S16 | IntTy::U16 => 16,
            IntTy::S32 | IntTy::U32 => 32,
            IntTy::U64 => 64,
        }
    }

    /// The minimum value, as `i128`.
    pub fn min(self) -> i128 {
        match self {
            IntTy::S8 => -128,
            IntTy::U8 => 0,
            IntTy::S16 => -32768,
            IntTy::U16 => 0,
            IntTy::S32 => -2_147_483_648,
            IntTy::U32 => 0,
            IntTy::U64 => 0,
        }
    }

    /// The maximum value, as `i128`.
    pub fn max(self) -> i128 {
        match self {
            IntTy::S8 => 127,
            IntTy::U8 => 255,
            IntTy::S16 => 32_767,
            IntTy::U16 => 65_535,
            IntTy::S32 => 2_147_483_647,
            IntTy::U32 => 4_294_967_295,
            IntTy::U64 => u64::MAX as i128,
        }
    }

    /// Whether `v` is a value of this type.
    pub fn contains(self, v: i128) -> bool {
        v >= self.min() && v <= self.max()
    }

    /// The low bits of `exact` as a payload: the value itself for a type of
    /// at most 32 bits, the bits for `U64`.
    fn wrap_payload(self, exact: i128) -> i64 {
        match self {
            IntTy::S8 => i64::from(exact as i8),
            IntTy::U8 => i64::from(exact as u8),
            IntTy::S16 => i64::from(exact as i16),
            IntTy::U16 => i64::from(exact as u16),
            IntTy::S32 => i64::from(exact as i32),
            IntTy::U32 => i64::from(exact as u32),
            IntTy::U64 => exact as i64,
        }
    }

    /// The value of this type with the low bits of `exact`.
    pub fn wrap(self, exact: i128) -> LispVal {
        LispVal::sized(self, self.wrap_payload(exact))
    }

    /// The integer that a payload from [`LispVal::as_sized`] stands for.
    pub fn value_of(self, payload: i64) -> i128 {
        if self == IntTy::U64 {
            i128::from(payload as u64)
        } else {
            i128::from(payload)
        }
    }
}

/// A sized integer of at most 32 bits: its type and its low 32 bits, 8 bytes
/// together, so that it fits the payload of a [`LispVal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SizedInt {
    ty: IntTy,
    bits: u32,
}

impl SizedInt {
    /// The type; never `U64`.
    pub fn ty(self) -> IntTy {
        self.ty
    }

    /// The value.
    pub fn value(self) -> i64 {
        if self.ty.signed() {
            i64::from(self.bits as i32)
        } else {
            i64::from(self.bits)
        }
    }
}

impl LispVal {
    /// The integer of type `ty` with the low bits of `payload`.
    pub fn sized(ty: IntTy, payload: i64) -> LispVal {
        if ty == IntTy::U64 {
            return LispVal::U64(payload as u64);
        }
        LispVal::Sized(SizedInt {
            ty,
            bits: ty.wrap_payload(i128::from(payload)) as u32,
        })
    }

    /// The type and payload of a sized integer; `None` for every other value,
    /// a plain `Number` included. The payload is the value, except for `U64`,
    /// where it holds the bits: [`IntTy::value_of`] gives the integer.
    pub fn as_sized(&self) -> Option<(IntTy, i64)> {
        match self {
            LispVal::Sized(v) => Some((v.ty, v.value())),
            LispVal::U64(v) => Some((IntTy::U64, *v as i64)),
            _ => None,
        }
    }

    /// The integer a sized value stands for; 0 for any other value.
    pub(crate) fn sized_value(&self) -> i128 {
        self.as_sized().map_or(0, |(ty, v)| ty.value_of(v))
    }
}

/// Read a sized literal: `5s32`, `-3s8`, `255u8`, and `5s64`, which is the
/// plain 5. `None` when `token` does not have that form; `Err` with the message
/// when the number is out of range of its type.
pub(crate) fn parse_token(token: &str) -> Option<Result<LispVal, String>> {
    let (digits, _) = token.split_once(['s', 'S', 'u', 'U'])?;
    let unsigned = digits.strip_prefix('-').unwrap_or(digits);
    if unsigned.is_empty() || !unsigned.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let suffix = &token[digits.len()..];
    let target = IntConvTarget::ALL
        .into_iter()
        .find(|t| t.suffix().eq_ignore_ascii_case(suffix))?;
    // More digits than an i128 holds are out of range of every type.
    let value = digits.parse::<i128>().ok().filter(|v| target.contains(*v));
    Some(match value {
        Some(v) => Ok(target.value(v)),
        None => Err(format!(
            "integer literal {token} is out of range for {} ({}..={})",
            target.suffix().to_uppercase(),
            target.min(),
            target.max()
        )),
    })
}

/// The target of a `to-T` / `wrap-T` / `saturate-T` conversion: the seven
/// sized widths plus `s64` (the plain `Number`, returned untyped).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntConvTarget {
    /// Signed 8-bit.
    S8,
    /// Unsigned 8-bit.
    U8,
    /// Signed 16-bit.
    S16,
    /// Unsigned 16-bit.
    U16,
    /// Signed 32-bit.
    S32,
    /// Unsigned 32-bit.
    U32,
    /// Signed 64-bit — the plain `Number`; the conversion returns a `Number`.
    S64,
    /// Unsigned 64-bit.
    U64,
}

impl IntConvTarget {
    /// All eight targets, in declaration order.
    pub const ALL: [IntConvTarget; 8] = [
        IntConvTarget::S8,
        IntConvTarget::U8,
        IntConvTarget::S16,
        IntConvTarget::U16,
        IntConvTarget::S32,
        IntConvTarget::U32,
        IntConvTarget::S64,
        IntConvTarget::U64,
    ];

    /// The conversion name component: `s8` … `s64`, `u64`.
    pub fn suffix(self) -> &'static str {
        match self {
            IntConvTarget::S8 => "s8",
            IntConvTarget::U8 => "u8",
            IntConvTarget::S16 => "s16",
            IntConvTarget::U16 => "u16",
            IntConvTarget::S32 => "s32",
            IntConvTarget::U32 => "u32",
            IntConvTarget::S64 => "s64",
            IntConvTarget::U64 => "u64",
        }
    }

    /// The sized type, or `None` for `S64` (the plain `Number`).
    pub fn ty(self) -> Option<IntTy> {
        match self {
            IntConvTarget::S64 => None,
            IntConvTarget::S8 => Some(IntTy::S8),
            IntConvTarget::U8 => Some(IntTy::U8),
            IntConvTarget::S16 => Some(IntTy::S16),
            IntConvTarget::U16 => Some(IntTy::U16),
            IntConvTarget::S32 => Some(IntTy::S32),
            IntConvTarget::U32 => Some(IntTy::U32),
            IntConvTarget::U64 => Some(IntTy::U64),
        }
    }

    fn min(self) -> i128 {
        self.ty().map_or(i128::from(i64::MIN), IntTy::min)
    }

    fn max(self) -> i128 {
        self.ty().map_or(i128::from(i64::MAX), IntTy::max)
    }

    fn contains(self, v: i128) -> bool {
        v >= self.min() && v <= self.max()
    }

    /// The value of this type with the low bits of `v`.
    fn value(self, v: i128) -> LispVal {
        match self.ty() {
            Some(ty) => ty.wrap(v),
            None => LispVal::Number(v as i64),
        }
    }
}

/// The conversion mode of a `to-T` / `wrap-T` / `saturate-T` builtin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntConvKind {
    /// Signal an error when the value is out of range.
    To,
    /// Take the low bits.
    Wrap,
    /// Clamp to the range.
    Saturate,
}

impl IntConvKind {
    /// The first part of the builtin's name.
    pub(crate) fn name(self) -> &'static str {
        match self {
            IntConvKind::To => "TO",
            IntConvKind::Wrap => "WRAP",
            IntConvKind::Saturate => "SATURATE",
        }
    }
}

/// The middle of the message of an out-of-range `to-T`, by which the error of
/// compiled code gets its class.
pub(crate) const OUT_OF_RANGE: &str = " is out of range for ";

/// Convert an exact integer `v` to `target` under `kind`. `Err` is the
/// out-of-range message for `To` (it names the type and its range).
pub fn convert_int(kind: IntConvKind, target: IntConvTarget, v: i128) -> Result<LispVal, String> {
    let (lo, hi) = (target.min(), target.max());
    match kind {
        IntConvKind::To if !target.contains(v) => Err(format!(
            "TO-{0}: {v}{OUT_OF_RANGE}{0} ({lo}..={hi})",
            target.suffix().to_uppercase()
        )),
        IntConvKind::To | IntConvKind::Wrap => Ok(target.value(v)),
        IntConvKind::Saturate => Ok(target.value(v.clamp(lo, hi))),
    }
}
