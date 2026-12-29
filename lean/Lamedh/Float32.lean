import Lamedh.Float64

/-!
# Binary32 floating point (`float32`, #425)

A `float32` is its 32 bits. An operation widens its operands to binary64,
which is exact, computes there, and rounds the result once with `narrow`.
For `+ - * /` and the square root that is the correctly rounded binary32
result: binary64 has more than twice the precision plus two bits.
-/
namespace Lamedh.F32

open Lamedh.F64 (Num)

def decode (b : BitVec 32) : Num :=
  let ex : Nat := b.toNat / 2 ^ 23 % 256
  let fr : Nat := b.toNat % 2 ^ 23
  if ex = 255 then (if fr = 0 then .inf b.msb else .nan)
  else if ex = 0 then .fin b.msb fr (-149)
  else .fin b.msb (fr + 2 ^ 23) ((ex : Int) - 150)

def pack (neg : Bool) (body : Nat) : BitVec 32 :=
  BitVec.ofNat 32 ((if neg then 2 ^ 31 else 0) + body)

def nan : BitVec 32 := pack false (255 * 2 ^ 23 + 2 ^ 22)
def inf (neg : Bool) : BitVec 32 := pack neg (255 * 2 ^ 23)
def zero (neg : Bool) : BitVec 32 := pack neg 0

/-- `F64.ofRatio` for 24 bits: the float nearest to `± n/d`, ties to even. -/
def ofRatio (neg : Bool) (n d : Nat) : BitVec 32 :=
  if n = 0 then zero neg
  else
    let scaled (e : Int) : Nat × Nat := (n * 2 ^ (-e).toNat, d * 2 ^ e.toNat)
    let e₀ : Int := max ((n.log2 : Int) - d.log2 - 24) (-149)
    let (a, b) := scaled e₀
    let e := if a / b < 2 ^ 24 then e₀ else e₀ + 1
    let (a, b) := scaled e
    let q := a / b
    let r := a % b
    let q := if 2 * r > b ∨ (2 * r = b ∧ q % 2 = 1) then q + 1 else q
    let body := (e + 149).toNat * 2 ^ 23 + q
    if body < 255 * 2 ^ 23 then pack neg body else inf neg

/-- The float nearest to an integer, rounded once. -/
def ofInt (i : Int) : BitVec 32 := ofRatio (i < 0) i.natAbs 1

/-- The binary64 float nearest to a binary32 one, which is exact. -/
def widen (x : BitVec 32) : BitVec 64 :=
  match decode x with
  | .nan => F64.nan
  | .inf a => F64.inf a
  | .fin a m e => if m = 0 then F64.zero a else F64.ofScaled a m e

/-- The binary32 float nearest to a binary64 one, ties to even. -/
def narrow (x : BitVec 64) : BitVec 32 :=
  match F64.decode x with
  | .nan => nan
  | .inf a => inf a
  | .fin a m e =>
    if m = 0 then zero a else ofRatio a (m * 2 ^ e.toNat) (2 ^ (-e).toNat)

/-- A binary64 operation, rounded once to binary32. -/
def lift2 (k : BitVec 64 → BitVec 64 → BitVec 64) (x y : BitVec 32) : BitVec 32 :=
  narrow (k (widen x) (widen y))

def add := lift2 F64.add
def sub := lift2 F64.sub
def mul := lift2 F64.mul
def div := lift2 F64.div
def neg (x : BitVec 32) : BitVec 32 := narrow (F64.neg (widen x))

/-- The float nearest to `± n · 10^e`, rounded from the decimal itself. -/
def ofDecimal (neg : Bool) (n : Nat) (e : Int) : BitVec 32 :=
  let top := (Nat.toDigits 10 n).length + e
  if n = 0 ∨ top < -60 then zero neg
  else if top > 60 then inf neg
  else ofRatio neg (n * 10 ^ e.toNat) (10 ^ (-e).toNat)

/-- The text of a `float32` without its suffix: the shortest digits that read
back as the same `float32`. -/
def digitsText (x : BitVec 32) : String :=
  match decode x with
  | .nan => "NaN"
  | .inf a => if a then "-inf" else "inf"
  | .fin a m e =>
    F64.plainText (fun c s => ofDecimal false c s == pack false (x.toNat % 2 ^ 31)) a m e 9

/-- The printed form: a finite one ends in the exponent marker `f0`. -/
def toText (x : BitVec 32) : String :=
  match decode x with
  | .fin .. => digitsText x ++ "f0"
  | _ => digitsText x

end Lamedh.F32
