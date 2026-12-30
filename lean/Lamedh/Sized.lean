/-!
# Integers of a declared width (#821)

The types `S8`, `U8`, `S16`, `U16`, `S32`, `U32` and `U64`. A value is its type and
the bits of that width, so none is out of range. The plain integer of Core
(`Value.int`) is `S64`, which is not one of these types.

An operation is computed on the integers that its operands stand for, without a
bound, and the result is brought into the width by its low bits; it overflows
when that changes it. What an operation takes, and the errors, are in
`Lamedh.Primitives`.
-/
namespace Lamedh

inductive IntTy where
  | s8 | u8 | s16 | u16 | s32 | u32 | u64
deriving Repr, DecidableEq

def IntTy.all : List IntTy := [.s8, .u8, .s16, .u16, .s32, .u32, .u64]

/-- The width in bits. -/
@[reducible] def IntTy.width : IntTy → Nat
  | .s8 | .u8 => 8
  | .s16 | .u16 => 16
  | .s32 | .u32 => 32
  | .u64 => 64

def IntTy.signed : IntTy → Bool
  | .s8 | .s16 | .s32 => true
  | .u8 | .u16 | .u32 | .u64 => false

/-- The name as a symbol. -/
def IntTy.name : IntTy → String
  | .s8 => "S8"
  | .u8 => "U8"
  | .s16 => "S16"
  | .u16 => "U16"
  | .s32 => "S32"
  | .u32 => "U32"
  | .u64 => "U64"

/-- The suffix of a literal. -/
def IntTy.suffix : IntTy → String
  | .s8 => "s8"
  | .u8 => "u8"
  | .s16 => "s16"
  | .u16 => "u16"
  | .s32 => "s32"
  | .u32 => "u32"
  | .u64 => "u64"

/-- The least value. -/
def IntTy.least (t : IntTy) : Int := if t.signed then -(2 ^ (t.width - 1)) else 0

/-- The greatest value. -/
def IntTy.greatest (t : IntTy) : Int := if t.signed then 2 ^ (t.width - 1) - 1 else 2 ^ t.width - 1

/-- The type and its range, for a message. -/
def IntTy.range (t : IntTy) : String := s!"{t.name} ({t.least}..={t.greatest})"

structure SizedInt where
  ty : IntTy
  bits : BitVec ty.width
deriving Repr, DecidableEq

/-- The integer that a value stands for. -/
def SizedInt.toInt (x : SizedInt) : Int := if x.ty.signed then x.bits.toInt else x.bits.toNat

/-- The value of type `t` with the low bits of `i`. -/
def IntTy.wrap (t : IntTy) (i : Int) : SizedInt := ⟨t, BitVec.ofInt t.width i⟩

/-- Is `i` a value of type `t`? -/
def IntTy.contains (t : IntTy) (i : Int) : Bool := (t.wrap i).toInt == i

/-- The literal: `5s32`. -/
def SizedInt.text (x : SizedInt) : String := toString x.toInt ++ x.ty.suffix

/-- A fold in which each step is wrapped; whether one of them overflowed. -/
def IntTy.fold (t : IntTy) (op : Int → Int → Int) (acc : Int) (over : Bool) :
    List Int → SizedInt × Bool
  | [] => (t.wrap acc, over)
  | x :: xs =>
    let exact := op acc x
    t.fold op (t.wrap exact).toInt (over || !t.contains exact) xs

/-- `x` shifted by `k` places, to the left if `k` is positive, and whether that
overflowed. At 64 places no bit is left in any width. -/
def SizedInt.shift (x : SizedInt) (k : Int) : SizedInt × Bool :=
  if 0 ≤ k then
    let exact := x.toInt * 2 ^ min k.toNat 64
    (x.ty.wrap exact, !x.ty.contains exact)
  else (x.ty.wrap (x.toInt / 2 ^ min (-k).toNat 64), false)

end Lamedh
