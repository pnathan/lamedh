/-!
# Binary64 floating point (#1019)

A float of Core is its 64 bits (IEEE 754 binary64), and every operation is
defined here over exact integers: the operands are decoded to `± m · 2^e`,
the exact result is computed as a ratio of natural numbers, and `ofRatio`,
the one place that rounds, rounds it to the nearest float, ties to even.
Lean's own `Float` is not used: the kernel cannot compute with it, so
nothing could be proved about a result, and its `toString` is not the
shortest text. Here `decide` computes the same bits that the program does.

An operation whose result is not a number returns the one bit pattern
`nan`; the reference may return another, but no program can tell them apart
(all print `NaN` and are `EQ`).

Not here: the transcendental functions, whose results in the reference are
those of the platform's math library. Binary32 is `Lamedh.Float32`.
-/
namespace Lamedh.F64

/-- A decoded float: `fin neg m e` is `(-1)^neg · m · 2^e`. -/
inductive Num where
  | nan : Num
  | inf : Bool → Num
  | fin : Bool → Nat → Int → Num
deriving Repr, DecidableEq

def decode (b : BitVec 64) : Num :=
  let ex : Nat := b.toNat / 2 ^ 52 % 2048
  let fr : Nat := b.toNat % 2 ^ 52
  if ex = 2047 then (if fr = 0 then .inf b.msb else .nan)
  else if ex = 0 then .fin b.msb fr (-1074)
  else .fin b.msb (fr + 2 ^ 52) ((ex : Int) - 1075)

/-- The float with sign `neg` and the other 63 bits `body`. -/
def pack (neg : Bool) (body : Nat) : BitVec 64 :=
  BitVec.ofNat 64 ((if neg then 2 ^ 63 else 0) + body)

def nan : BitVec 64 := pack false (2047 * 2 ^ 52 + 2 ^ 51)
def inf (neg : Bool) : BitVec 64 := pack neg (2047 * 2 ^ 52)
def zero (neg : Bool) : BitVec 64 := pack neg 0
def one : BitVec 64 := pack false (1023 * 2 ^ 52)

/-- The float nearest to `± n/d`, ties to even; `d` is not zero.

The unit of the last place is `2^e`: `e` is `-1074` or the exponent that
makes the quotient `q` a number of 53 bits. The 63 bits below the sign are
then `(e + 1074) · 2^52 + q`, for a subnormal result too, and a `q` that
rounds up to `2^53` carries into the exponent by itself. -/
def ofRatio (neg : Bool) (n d : Nat) : BitVec 64 :=
  if n = 0 then zero neg
  else
    let scaled (e : Int) : Nat × Nat := (n * 2 ^ (-e).toNat, d * 2 ^ e.toNat)
    let e₀ : Int := max ((n.log2 : Int) - d.log2 - 53) (-1074)
    let (a, b) := scaled e₀
    let e := if a / b < 2 ^ 53 then e₀ else e₀ + 1
    let (a, b) := scaled e
    let q := a / b
    let r := a % b
    let q := if 2 * r > b ∨ (2 * r = b ∧ q % 2 = 1) then q + 1 else q
    let body := (e + 1074).toNat * 2 ^ 52 + q
    if body < 2047 * 2 ^ 52 then pack neg body else inf neg

/-- The float nearest to `± m · 2^e`. -/
def ofScaled (neg : Bool) (m : Nat) (e : Int) : BitVec 64 :=
  ofRatio neg (m * 2 ^ e.toNat) (2 ^ (-e).toNat)

/-- The float nearest to an integer. -/
def ofInt (i : Int) : BitVec 64 := ofRatio (i < 0) i.natAbs 1

def isNaN (b : BitVec 64) : Bool := decode b == .nan

def neg (b : BitVec 64) : BitVec 64 :=
  match decode b with
  | .nan => nan
  | _ => b ^^^ BitVec.ofNat 64 (2 ^ 63)

/-- `± m` as an integer. -/
def signed (neg : Bool) (m : Nat) : Int := if neg then -(m : Int) else m

def add (x y : BitVec 64) : BitVec 64 :=
  match decode x, decode y with
  | .nan, _ | _, .nan => nan
  | .inf a, .inf b => if a = b then inf a else nan
  | .inf a, _ | _, .inf a => inf a
  | .fin a m e, .fin b k f =>
    let g := min e f
    let i := signed a (m * 2 ^ (e - g).toNat) + signed b (k * 2 ^ (f - g).toNat)
    if i = 0 then zero (a && b) else ofScaled (i < 0) i.natAbs g

def sub (x y : BitVec 64) : BitVec 64 := add x (neg y)

def mul (x y : BitVec 64) : BitVec 64 :=
  match decode x, decode y with
  | .nan, _ | _, .nan => nan
  | .inf a, .inf b => inf (a != b)
  | .inf a, .fin b m _ | .fin b m _, .inf a => if m = 0 then nan else inf (a != b)
  | .fin a m e, .fin b k f => ofScaled (a != b) (m * k) (e + f)

def div (x y : BitVec 64) : BitVec 64 :=
  match decode x, decode y with
  | .nan, _ | _, .nan | .inf _, .inf _ => nan
  | .inf a, .fin b _ _ => inf (a != b)
  | .fin a _ _, .inf b => zero (a != b)
  | .fin a m e, .fin b k f =>
    if k = 0 then (if m = 0 then nan else inf (a != b))
    else ofRatio (a != b) (m * 2 ^ (e - f).toNat) (k * 2 ^ (f - e).toNat)

/-- The largest `r` with `r² ≤ n`, given that `r < start + 2^k`. -/
def isqrtFrom (n : Nat) : Nat → Nat → Nat
  | 0, r => r
  | k + 1, r => isqrtFrom n k (if (r + 2 ^ k) ^ 2 ≤ n then r + 2 ^ k else r)

/-- The square root of `m · 2^e` is taken of `m · 2^s · 2^(e - s)`, where
`e - s` is even and `s` is large enough for a root of more than 54 bits; one
more bit records whether the root is exact, which decides a tie. -/
def sqrt (x : BitVec 64) : BitVec 64 :=
  match decode x with
  | .nan => nan
  | .inf a => if a then nan else x
  | .fin a m e =>
    if m = 0 then x
    else if a then nan
    else
      let s : Nat := if e % 2 = 0 then 112 else 113
      let n := m * 2 ^ s
      let r := isqrtFrom n (n.log2 / 2 + 1) 0
      ofScaled false (2 * r + (if r * r = n then 0 else 1)) ((e - s) / 2 - 1)

/-! ## Comparison and rounding -/

/-- The exact order of two numbers; `none` if one is not a number. -/
def Num.cmp : Num → Num → Option Ordering
  | .nan, _ | _, .nan => none
  | .inf a, .inf b => some (compare b.toNat a.toNat)
  | .inf a, _ => some (if a then .lt else .gt)
  | _, .inf a => some (if a then .gt else .lt)
  | .fin a m e, .fin b k f =>
    let g := min e f
    some (compare (signed a (m * 2 ^ (e - g).toNat)) (signed b (k * 2 ^ (f - g).toNat)))

/-- The equality of `eq`, `equal` and hash-table keys: that of the numbers,
and one NaN equals another. -/
def same (x y : BitVec 64) : Bool :=
  match decode x, decode y with
  | .nan, .nan => true
  | a, b => a.cmp b == some .eq

inductive Mode where
  | floor | ceiling | round | truncate
deriving Repr, DecidableEq

/-- An integer next to the float, as a signed 64-bit integer: the nearest one
of the range when it is outside, and 0 for a NaN. `round` rounds a tie away
from zero. -/
def toInt (mode : Mode) (x : BitVec 64) : Int :=
  let clamp (i : Int) : Int := max (-(2 ^ 63)) (min (2 ^ 63 - 1) i)
  match decode x with
  | .nan => 0
  | .inf a => if a then clamp (-(2 ^ 63)) else clamp (2 ^ 63)
  | .fin a m e =>
    let n := m * 2 ^ e.toNat
    let d := 2 ^ (-e).toNat
    let q := n / d
    let r := n % d
    let q := match mode with
      | .truncate => q
      | .round => if 2 * r ≥ d then q + 1 else q
      | .floor => if a ∧ r ≠ 0 then q + 1 else q
      | .ceiling => if ¬a ∧ r ≠ 0 then q + 1 else q
    clamp (signed a q)

/-! ## Decimal text -/

/-- The float nearest to `± n · 10^e`. An exponent far out of range is
answered without computing the power. -/
def ofDecimal (neg : Bool) (n : Nat) (e : Int) : BitVec 64 :=
  let top := (Nat.toDigits 10 n).length + e
  if n = 0 ∨ top < -400 then zero neg
  else if top > 400 then inf neg
  else ofRatio neg (n * 10 ^ e.toNat) (10 ^ (-e).toNat)

/-- The least number of digits, from `len` on, that reads back: the digits,
`len` or more of them, as a number. `good c s` says whether `c · 10^-s` reads
back. `n/d` is the absolute value, between `10^k` and `10^(k+1)`. Of the two
numbers of that length around it the nearer one is taken, if it reads back,
and the upper one of a tie, as in the reference. -/
def shortestFrom (good : Nat → Int → Bool) (n d : Nat) (k : Int) : Nat → Nat → Nat × Nat
  | 0, len => (0, len)
  | fuel + 1, len =>
    let shift : Int := len - 1 - k
    let a := n * 10 ^ shift.toNat
    let b := d * 10 ^ (-shift).toNat
    let q := a / b
    let r := a % b
    let (c₁, c₂) := if 2 * r < b then (q, q + 1) else (q + 1, q)
    if good c₁ (-shift) then (c₁, len)
    else if good c₂ (-shift) then (c₂, len)
    else shortestFrom good n d k fuel (len + 1)

/-- The finite float `± m · 2^e` in the shortest digits that read back, in
plain notation, always with a point. `digits` digits always do. -/
def plainText (good : Nat → Int → Bool) (a : Bool) (m : Nat) (e : Int) (digits : Nat) :
    String :=
  let sign := if a then "-" else ""
  if m = 0 then sign ++ "0.0"
  else
    let n := m * 2 ^ e.toNat
    let d := 2 ^ (-e).toNat
    let le10 (k : Int) : Bool := d * 10 ^ k.toNat ≤ n * 10 ^ (-k).toNat
    let k₀ : Int := ((m.log2 : Int) + e) * 30103 / 100000
    let k := if le10 (k₀ + 1) then k₀ + 1 else if le10 k₀ then k₀ else k₀ - 1
    let (c, len) := shortestFrom good n d k digits 1
    -- The value is `c · 10^(k + 1 - len)`. A carry gives `c` one digit more
    -- and a zero at its end.
    let digits := Nat.toDigits 10 c
    let point : Int := digits.length + k + 1 - len
    let digits := (digits.reverse.dropWhile (· == '0')).reverse
    let zeros (n : Int) : List Char := List.replicate n.toNat '0'
    let text :=
      if point ≤ 0 then '0' :: '.' :: zeros (-point) ++ digits
      else if digits.length ≤ point then digits ++ zeros (point - digits.length) ++ ['.', '0']
      else digits.take point.toNat ++ '.' :: digits.drop point.toNat
    sign ++ String.ofList text

/-- The text of a float. -/
def toText (x : BitVec 64) : String :=
  match decode x with
  | .nan => "NaN"
  | .inf a => if a then "-inf" else "inf"
  | .fin a m e =>
    plainText (fun c s => ofDecimal false c s == pack false (x.toNat % 2 ^ 63)) a m e 17

end Lamedh.F64
