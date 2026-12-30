//! Rust ↔ Lisp conversion traits for embedders (issue #431).
//!
//! Host builtins otherwise hand-roll `LispVal` construction and destructuring
//! (`match args[0] { LispVal::Float(..) | LispVal::Number(..) => ..}`), which
//! couples every host function to the `LispVal` enum's guts. These traits keep
//! hosts on a stable, typed surface:
//!
//! ```
//! use lamedh::convert::ArgsExt;
//! use lamedh::environment::Environment;
//! use lamedh::{LispVal, eval_str};
//!
//! let env = Environment::with_stdlib();
//! env.register_fn("MAKE-THING", |args, _env| {
//!     let (x, y, name): (f64, f64, String) = args.parse("MAKE-THING")?;
//!     Ok(LispVal::from(format!("{name}@{x},{y}")))
//! });
//! let r = eval_str("(make-thing 1 2.5 \"door\")", &env).unwrap();
//! assert_eq!(r, LispVal::from("door@1,2.5"));
//! let e = eval_str("(make-thing 1 2.5 42)", &env).unwrap_err().to_string();
//! assert!(e.contains("MAKE-THING: argument 3 (of 3) expects string, got 42"), "{e}");
//! ```
//!
//! ## Encodings
//!
//! | Rust | Lisp |
//! |---|---|
//! | `i8..i64`, `u8..u32`, `isize` | integer (`ToLisp`); all ints incl. `u64`/`usize` (`FromLisp`, range-checked) |
//! | `f64`, `f32` | float; `FromLisp` also accepts an integer. `f32` widens on the way out (#425) |
//! | `bool` | `T` / `NIL`; `FromLisp` takes any value by truthiness |
//! | `String`, `&str` | string |
//! | `Vec<T>` | proper list |
//! | `Option<T>` | `NIL` ↔ `None`, otherwise `T`'s encoding |
//! | `(A,)`..`(A,..,F)` | proper list of fixed length |
//! | `()` | `NIL` |
//! | [`LispVal`] | itself |
//!
//! `u64`/`usize` have no `ToLisp` impl: a value above `i64::MAX` has no
//! integer representation, and silently wrapping would corrupt it. Convert
//! explicitly (`i64::try_from(n)`) where the range is known.
//!
//! `Option<T>` is lossy when `T`'s own encoding can be `NIL` (`Some(false)`,
//! `Some(vec![])`, `Some(None)` all encode to `NIL` and decode to `None`).

use crate::environment::Environment;
use crate::{LispError, LispVal, Shared};

/// A conversion failure: what was expected and what was found. Carries no
/// position; [`ArgsExt::parse`] adds the function name and argument index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertError {
    /// The expected type, in Lisp terms (`"integer"`, `"list of string"`).
    pub expected: String,
    /// The offending value, rendered (and truncated) for a message.
    pub got: String,
}

impl ConvertError {
    fn new(expected: impl Into<String>, got: &LispVal) -> ConvertError {
        ConvertError {
            expected: expected.into(),
            got: crate::err_val_display(got),
        }
    }
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "expected {}, got {}", self.expected, self.got)
    }
}

impl std::error::Error for ConvertError {}

impl From<ConvertError> for LispError {
    fn from(e: ConvertError) -> LispError {
        LispError::Generic(e.to_string())
    }
}

/// Convert a Rust value into a Lisp value.
pub trait ToLisp {
    /// The Lisp encoding of `self`. `env` supplies interned symbols (`T`).
    fn to_lisp(&self, env: &Shared<Environment>) -> LispVal;
}

/// Extract a Rust value from a Lisp value.
pub trait FromLisp: Sized {
    /// The Lisp-side name of this type, for error messages.
    fn expected() -> String;

    /// May a trailing argument of this type be omitted ([`ArgsExt::parse`])?
    /// Only `Option<T>` is.
    const OPTIONAL: bool = false;

    /// Decode `val`.
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError>;
}

// --- identity ---------------------------------------------------------------

impl ToLisp for LispVal {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        self.clone()
    }
}

impl FromLisp for LispVal {
    fn expected() -> String {
        "any value".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        Ok(val.clone())
    }
}

// --- integers ---------------------------------------------------------------

macro_rules! int_to_lisp {
    ($($t:ty),*) => {$(
        impl ToLisp for $t {
            fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
                LispVal::Number(*self as i64)
            }
        }
    )*};
}
int_to_lisp!(i8, i16, i32, i64, isize, u8, u16, u32);

macro_rules! int_from_lisp {
    ($($t:ty),*) => {$(
        impl FromLisp for $t {
            fn expected() -> String {
                concat!("integer (", stringify!($t), ")").to_string()
            }
            fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
                match val {
                    LispVal::Number(n) => <$t>::try_from(*n)
                        .map_err(|_| ConvertError::new(Self::expected(), val)),
                    _ => Err(ConvertError::new(Self::expected(), val)),
                }
            }
        }
    )*};
}
int_from_lisp!(i8, i16, i32, i64, isize, u16, u32, u64, usize);

/// A `u8` also comes from a `Char`, but only when its code point fits in a byte
/// (#818: a character is a Unicode scalar value, not a byte).
impl FromLisp for u8 {
    fn expected() -> String {
        "integer (u8) or a character of code 0-255".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        match val {
            LispVal::Number(n) => {
                u8::try_from(*n).map_err(|_| ConvertError::new(Self::expected(), val))
            }
            LispVal::Char(c) => {
                u8::try_from(*c as u32).map_err(|_| ConvertError::new(Self::expected(), val))
            }
            _ => Err(ConvertError::new(Self::expected(), val)),
        }
    }
}

// --- char ---------------------------------------------------------------------

impl ToLisp for char {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        LispVal::Char(*self)
    }
}

impl FromLisp for char {
    fn expected() -> String {
        "char".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        match val {
            LispVal::Char(c) => Ok(*c),
            _ => Err(ConvertError::new(Self::expected(), val)),
        }
    }
}

// --- floats -----------------------------------------------------------------

impl ToLisp for f64 {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        LispVal::Float(*self)
    }
}

/// `f32` widens to Lisp's `f64` float (#425: f32 stays a host-side storage
/// type; the interpreter's scalar float is always 64-bit).
impl ToLisp for f32 {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        LispVal::Float(*self as f64)
    }
}

impl FromLisp for f64 {
    fn expected() -> String {
        "number".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        match val {
            LispVal::Float(x) => Ok(*x),
            LispVal::Number(n) => Ok(*n as f64),
            _ => Err(ConvertError::new(Self::expected(), val)),
        }
    }
}

/// Narrows (round-to-nearest) from the interpreter's 64-bit float.
impl FromLisp for f32 {
    fn expected() -> String {
        "number".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        f64::from_lisp(val).map(|x| x as f32)
    }
}

// --- bool, strings ------------------------------------------------------------

impl ToLisp for bool {
    fn to_lisp(&self, env: &Shared<Environment>) -> LispVal {
        if *self {
            LispVal::Symbol(env.intern_symbol("T"))
        } else {
            LispVal::Nil
        }
    }
}

impl FromLisp for bool {
    fn expected() -> String {
        "boolean".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        Ok(val.is_truthy())
    }
}

impl ToLisp for str {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        LispVal::string(self.to_string())
    }
}

impl ToLisp for String {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        LispVal::string(self.clone())
    }
}

impl<T: ToLisp + ?Sized> ToLisp for &T {
    fn to_lisp(&self, env: &Shared<Environment>) -> LispVal {
        (**self).to_lisp(env)
    }
}

impl FromLisp for String {
    fn expected() -> String {
        "string".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        match val {
            LispVal::String(s) => Ok(s.to_string()),
            _ => Err(ConvertError::new(Self::expected(), val)),
        }
    }
}

// --- containers ---------------------------------------------------------------

impl<T: ToLisp> ToLisp for Vec<T> {
    fn to_lisp(&self, env: &Shared<Environment>) -> LispVal {
        LispVal::from(self.iter().map(|x| x.to_lisp(env)).collect::<Vec<_>>())
    }
}

impl<T: FromLisp> FromLisp for Vec<T> {
    fn expected() -> String {
        format!("list of {}", T::expected())
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        let mut out = Vec::new();
        let mut cur = val;
        loop {
            match cur {
                LispVal::Nil => return Ok(out),
                LispVal::Cons(cell) => {
                    let car = &cell.car;
                    let cdr = &cell.cdr;
                    let i = out.len();
                    out.push(T::from_lisp(car).map_err(|e| ConvertError {
                        expected: Self::expected(),
                        got: format!("element {}: {}", i + 1, e),
                    })?);
                    cur = cdr;
                }
                _ => return Err(ConvertError::new(Self::expected(), val)),
            }
        }
    }
}

impl<T: ToLisp> ToLisp for Option<T> {
    fn to_lisp(&self, env: &Shared<Environment>) -> LispVal {
        match self {
            Some(x) => x.to_lisp(env),
            None => LispVal::Nil,
        }
    }
}

impl<T: FromLisp> FromLisp for Option<T> {
    fn expected() -> String {
        format!("{} or NIL", T::expected())
    }
    const OPTIONAL: bool = true;
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        match val {
            LispVal::Nil => Ok(None),
            v => T::from_lisp(v).map(Some).map_err(|e| ConvertError {
                expected: Self::expected(),
                got: e.got,
            }),
        }
    }
}

impl ToLisp for () {
    fn to_lisp(&self, _env: &Shared<Environment>) -> LispVal {
        LispVal::Nil
    }
}

impl FromLisp for () {
    fn expected() -> String {
        "NIL".into()
    }
    fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
        match val {
            LispVal::Nil => Ok(()),
            _ => Err(ConvertError::new(Self::expected(), val)),
        }
    }
}

macro_rules! tuple_impls {
    ($n:expr; $($t:ident : $i:tt),+) => {
        impl<$($t: ToLisp),+> ToLisp for ($($t,)+) {
            fn to_lisp(&self, env: &Shared<Environment>) -> LispVal {
                LispVal::from(vec![$(self.$i.to_lisp(env)),+])
            }
        }

        impl<$($t: FromLisp),+> FromLisp for ($($t,)+) {
            fn expected() -> String {
                let parts: Vec<String> = vec![$($t::expected()),+];
                format!("list of {} ({})", $n, parts.join(", "))
            }
            fn from_lisp(val: &LispVal) -> Result<Self, ConvertError> {
                let items: Vec<LispVal> = match val.as_list_vec() {
                    Ok(v) if v.len() == $n => v,
                    _ => return Err(ConvertError::new(Self::expected(), val)),
                };
                Ok(($(
                    $t::from_lisp(&items[$i]).map_err(|e| ConvertError {
                        expected: Self::expected(),
                        got: format!("element {}: {}", $i + 1, e),
                    })?,
                )+))
            }
        }

        impl<$($t: FromLisp),+> FromArgs for ($($t,)+) {
            fn from_args(name: &str, args: &[LispVal]) -> Result<Self, LispError> {
                let required = [$(!$t::OPTIONAL),+].iter().rposition(|r| *r).map_or(0, |p| p + 1);
                if args.len() < required || args.len() > $n {
                    return Err(arity_error(name, required, $n, args.len()));
                }
                Ok(($(
                    match args.get($i) {
                        Some(a) => $t::from_lisp(a).map_err(|e| arg_error(name, $i, $n, &e))?,
                        // An omitted trailing optional decodes as NIL.
                        None => $t::from_lisp(&LispVal::Nil)
                            .map_err(|e| arg_error(name, $i, $n, &e))?,
                    },
                )+))
            }
        }
    };
}

tuple_impls!(1; A: 0);
tuple_impls!(2; A: 0, B: 1);
tuple_impls!(3; A: 0, B: 1, C: 2);
tuple_impls!(4; A: 0, B: 1, C: 2, D: 3);
tuple_impls!(5; A: 0, B: 1, C: 2, D: 3, E: 4);
tuple_impls!(6; A: 0, B: 1, C: 2, D: 3, E: 4, F: 5);

// --- argument parsing -----------------------------------------------------------

/// A tuple of [`FromLisp`] types decoded from a builtin's argument slice.
/// Implemented for `()` and tuples of up to six elements.
pub trait FromArgs: Sized {
    /// Decode `args` for the function called `name`.
    fn from_args(name: &str, args: &[LispVal]) -> Result<Self, LispError>;
}

impl FromArgs for () {
    fn from_args(name: &str, args: &[LispVal]) -> Result<Self, LispError> {
        if args.is_empty() {
            Ok(())
        } else {
            Err(arity_error(name, 0, 0, args.len()))
        }
    }
}

fn arity_error(name: &str, min: usize, max: usize, got: usize) -> LispError {
    let want = if min == max {
        format!("{min}")
    } else {
        format!("{min} to {max}")
    };
    let plural = if max == 1 { "" } else { "s" };
    LispError::native(
        crate::ConditionClass::ArityError,
        format!("{name}: expected {want} argument{plural}, got {got}"),
    )
}

fn arg_error(name: &str, idx: usize, total: usize, e: &ConvertError) -> LispError {
    // `(of N)` only when it helps locate the argument.
    let of = if total > 1 {
        format!(" (of {total})")
    } else {
        String::new()
    };
    LispError::Generic(format!(
        "{name}: argument {}{of} expects {}, got {}",
        idx + 1,
        e.expected,
        e.got
    ))
}

/// `args.parse("NAME")?` on a builtin's argument slice.
pub trait ArgsExt {
    /// Decode the arguments into a tuple, with errors naming the function,
    /// the argument position, the expected type, and the offending value. A
    /// trailing `Option<T>` may be omitted.
    fn parse<T: FromArgs>(&self, name: &str) -> Result<T, LispError>;
}

impl ArgsExt for [LispVal] {
    fn parse<T: FromArgs>(&self, name: &str) -> Result<T, LispError> {
        T::from_args(name, self)
    }
}

impl Environment {
    /// Register a host function whose arguments and result are typed:
    /// arguments are decoded with [`FromArgs`] (so errors name the function,
    /// position, expected type and value) and the result encoded with
    /// [`ToLisp`].
    ///
    /// ```
    /// use lamedh::environment::Environment;
    /// use lamedh::{LispVal, eval_str};
    /// let env = Environment::with_stdlib();
    /// env.register_fn_typed("DIST", |(x, y): (f64, f64)| Ok((x * x + y * y).sqrt()));
    /// assert_eq!(eval_str("(dist 3 4)", &env).unwrap(), LispVal::Float(5.0));
    /// ```
    pub fn register_fn_typed<A, R, F>(&self, name: &str, f: F)
    where
        A: FromArgs,
        R: ToLisp,
        F: Fn(A) -> Result<R, LispError> + 'static,
    {
        let upper = name.to_uppercase();
        self.register_fn(&upper.clone(), move |args, env| {
            let a = A::from_args(&upper, args)?;
            Ok(f(a)?.to_lisp(env))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Shared<Environment> {
        Environment::new_with_builtins()
    }

    fn msg(e: LispError) -> String {
        match e {
            LispError::Generic(m) => m,
            LispError::Native(n) => n.message,
            other => panic!("unexpected error kind: {other:?}"),
        }
    }

    #[test]
    fn scalars_round_trip() {
        let e = env();
        assert_eq!(7i32.to_lisp(&e), LispVal::Number(7));
        assert_eq!(i32::from_lisp(&LispVal::Number(7)), Ok(7));
        assert_eq!(1.5f32.to_lisp(&e), LispVal::Float(1.5));
        assert_eq!(f32::from_lisp(&LispVal::Float(0.1)), Ok(0.1f64 as f32));
        assert_eq!(f64::from_lisp(&LispVal::Number(2)), Ok(2.0));
        assert_eq!("hi".to_lisp(&e), LispVal::string("hi"));
        assert_eq!(String::from_lisp(&"hi".to_lisp(&e)), Ok("hi".to_string()));
    }

    #[test]
    fn bool_uses_the_interned_t() {
        let e = env();
        let t = true.to_lisp(&e);
        assert!(matches!(&t, LispVal::Symbol(s) if s.borrow().name == "T"));
        assert_eq!(false.to_lisp(&e), LispVal::Nil);
        assert_eq!(bool::from_lisp(&t), Ok(true));
        assert_eq!(bool::from_lisp(&LispVal::Nil), Ok(false));
    }

    #[test]
    fn integer_range_is_checked() {
        let big = LispVal::Number(300);
        let err = u8::from_lisp(&big).unwrap_err();
        assert_eq!(err.got, "300");
        assert!(err.expected.contains("u8"), "{err}");
        assert!(u32::from_lisp(&LispVal::Number(-1)).is_err());
        assert_eq!(u64::from_lisp(&LispVal::Number(5)), Ok(5));
        assert!(i64::from_lisp(&LispVal::Float(1.0)).is_err());
    }

    #[test]
    fn vec_option_tuple_encode_and_decode() {
        let e = env();
        let v = vec![1i64, 2, 3];
        let l = v.to_lisp(&e);
        assert_eq!(Vec::<i64>::from_lisp(&l), Ok(v));
        assert_eq!(Option::<i64>::from_lisp(&LispVal::Nil), Ok(None));
        assert_eq!(Option::<i64>::from_lisp(&LispVal::Number(4)), Ok(Some(4)));
        let t = (1i64, "a".to_string(), 2.5f64);
        let tl = t.to_lisp(&e);
        assert_eq!(<(i64, String, f64)>::from_lisp(&tl), Ok(t));
        assert_eq!(().to_lisp(&e), LispVal::Nil);
    }

    #[test]
    fn nested_errors_locate_the_element() {
        let e = env();
        let l = LispVal::from(vec![LispVal::Number(1), "x".to_lisp(&e)]);
        let err = Vec::<i64>::from_lisp(&l).unwrap_err();
        assert!(err.expected.starts_with("list of integer"), "{err}");
        assert!(err.got.starts_with("element 2:"), "{err}");
        // An improper / non-list value.
        assert!(Vec::<i64>::from_lisp(&LispVal::Number(1)).is_err());
        // Wrong tuple length.
        assert!(<(i64, i64)>::from_lisp(&vec![1i64].to_lisp(&e)).is_err());
    }

    #[test]
    fn args_parse_success_and_messages() {
        let e = env();
        let args = [LispVal::Number(1), LispVal::Float(2.5), "door".to_lisp(&e)];
        let (x, y, name): (f64, f64, String) = args.parse("MAKE-THING").unwrap();
        assert_eq!((x, y, name.as_str()), (1.0, 2.5, "door"));

        let bad = [LispVal::Number(1), LispVal::Float(2.5), LispVal::Number(42)];
        let msg = bad.parse::<(f64, f64, String)>("MAKE-THING").unwrap_err();
        assert_eq!(
            self::msg(msg),
            "MAKE-THING: argument 3 (of 3) expects string, got 42"
        );
        let msg = args[..2]
            .parse::<(f64, f64, String)>("MAKE-THING")
            .unwrap_err();
        assert_eq!(self::msg(msg), "MAKE-THING: expected 3 arguments, got 2");
        let msg = args.parse::<(f64,)>("F").unwrap_err();
        assert_eq!(self::msg(msg), "F: expected 1 argument, got 3");
        assert!(([] as [LispVal; 0]).parse::<()>("F").is_ok());
    }

    #[test]
    fn trailing_option_may_be_omitted() {
        let args = [LispVal::Number(1)];
        let (a, b): (i64, Option<i64>) = args.parse("F").unwrap();
        assert_eq!((a, b), (1, None));
        let args = [LispVal::Number(1), LispVal::Number(2)];
        let (a, b): (i64, Option<i64>) = args.parse("F").unwrap();
        assert_eq!((a, b), (1, Some(2)));
        let none: [LispVal; 0] = [];
        let msg = none.parse::<(i64, Option<i64>)>("F").unwrap_err();
        assert_eq!(self::msg(msg), "F: expected 1 to 2 arguments, got 0");
    }
}
