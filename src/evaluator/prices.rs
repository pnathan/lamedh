//! What a builtin costs beyond the step of its call, while a fuel budget is
//! armed: the size prices of `docs/fuel.md` (#809).
//!
//! [`before`] charges what the arguments determine, before the builtin runs,
//! and says what is left to charge on the result ([`After`]). A builtin whose
//! price depends on how far a pure search goes is charged by running the
//! search here first, so its implementation knows nothing about fuel. Charges
//! that fall between the effects of a builtin (`sort`, `load-file`, `read`)
//! are made where the effects are.
//!
//! Walks stop as soon as they have cost more than is left, so a value whose
//! shared parts make it exponentially large as a tree is safe to measure.

use super::core::{charge_kernel_fuel_n, fuel_give_back, kernel_fuel_remaining};
use super::*;
use std::collections::HashSet;

/// A call into the operating system.
const SYSTEM_CALL: u64 = 100;
/// A new interpreter.
const INTERPRETER: u64 = 100_000;

/// What to charge once the builtin has returned.
pub(super) enum After {
    Nothing,
    /// `T(result)`.
    Size,
    /// 1 per element of the list, or per entry of the table, returned.
    Elements,
    /// This much was charged for the data requested. The result says how much
    /// of it arrived.
    Requested(u64),
}

/// Units spent by one walk. They are charged together at the end, or as soon
/// as the budget cannot pay for them, which nothing can tell apart.
struct Meter {
    spent: u64,
    left: u64,
}

impl Meter {
    fn new() -> Self {
        Meter {
            spent: 0,
            left: kernel_fuel_remaining().unwrap_or(u64::MAX),
        }
    }

    #[inline]
    fn spend(&mut self, units: u64) -> Result<(), LispError> {
        self.spent = self.spent.saturating_add(units);
        if self.spent > self.left {
            charge_kernel_fuel_n(self.spent)?;
        }
        Ok(())
    }

    fn text(&mut self, bytes: usize) -> Result<(), LispError> {
        self.spend(blocks(bytes as u64))
    }

    fn settle(self) -> Result<(), LispError> {
        charge_kernel_fuel_n(self.spent)
    }
}

/// `B` of this many bytes.
fn blocks(bytes: u64) -> u64 {
    bytes.div_ceil(32)
}

/// What a symbol costs for its name: nothing, unless it takes more than one
/// block.
fn long_name(symbol: &Shared<SharedCell<crate::Symbol>>) -> u64 {
    blocks(symbol.borrow().name.len() as u64).saturating_sub(1)
}

/// The bytes of one element of a numeric array.
fn elem_bytes(elem: ElemTy) -> u64 {
    match elem {
        // One 64-bit word per element also for a declared width (issue #821).
        ElemTy::Int64 | ElemTy::Float64 | ElemTy::Sized(_) => 8,
        ElemTy::Float32 => 4,
    }
}

/// `L(list)`: its conses. The tail of an improper list is not counted.
fn walk_list(m: &mut Meter, list: &LispVal) -> Result<(), LispError> {
    let mut cur = list;
    while let LispVal::Cons(cell) = cur {
        m.spend(1)?;
        cur = &cell.cdr;
    }
    Ok(())
}

/// The value-structured parts that `T` and `H` count.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    /// `T`: every part.
    Tree,
    /// `H`: not the contents of what `equal` compares by identity.
    Hash,
}

enum Visit {
    Value(LispVal),
    /// Everything inside the array at this address has been visited.
    Leave(usize),
}

/// `T(value)` or `H(value)`.
fn walk(m: &mut Meter, value: &LispVal, measure: Measure) -> Result<(), LispError> {
    /// Charge a part that has no parts of its own, or queue it.
    fn enter(
        m: &mut Meter,
        pending: &mut Vec<Visit>,
        v: &LispVal,
        measure: Measure,
    ) -> Result<(), LispError> {
        match v {
            LispVal::String(s) => m.text(s.len()),
            // Free, unless its name takes more than one block.
            LispVal::Symbol(s) if measure == Measure::Tree => m.spend(long_name(s)),
            LispVal::TypedArray(a) if measure == Measure::Tree => m.spend(a.len() as u64),
            LispVal::Array(_) if measure == Measure::Hash => Ok(()),
            LispVal::Cons(_) | LispVal::Array(_) | LispVal::Struct(_) | LispVal::Error(_) => {
                pending.push(Visit::Value(v.clone()));
                Ok(())
            }
            _ => Ok(()),
        }
    }
    let mut pending = Vec::new();
    // The arrays that the part being visited is inside of.
    let mut open: HashSet<usize> = HashSet::new();
    enter(m, &mut pending, value, measure)?;
    while let Some(visit) = pending.pop() {
        match visit {
            Visit::Leave(address) => {
                open.remove(&address);
            }
            Visit::Value(LispVal::Cons(ref cell)) => {
                m.spend(1)?;
                enter(m, &mut pending, &cell.cdr, measure)?;
                enter(m, &mut pending, &cell.car, measure)?;
            }
            Visit::Value(LispVal::Struct(ref record)) => {
                m.spend(record.fields.len() as u64)?;
                for field in record.fields.iter() {
                    enter(m, &mut pending, field, measure)?;
                }
            }
            Visit::Value(LispVal::Error(ref e)) => {
                m.spend(2)?;
                m.text(e.message.len())?;
                enter(m, &mut pending, &e.data, measure)?;
            }
            Visit::Value(LispVal::Array(ref a)) => {
                let address = Shared::as_ptr(a) as usize;
                if open.insert(address) {
                    let items = a.borrow();
                    m.spend(items.len() as u64)?;
                    pending.push(Visit::Leave(address));
                    for item in items.iter() {
                        enter(m, &mut pending, item, measure)?;
                    }
                }
            }
            Visit::Value(_) => {}
        }
    }
    Ok(())
}

fn tree(m: &mut Meter, value: &LispVal) -> Result<(), LispError> {
    walk(m, value, Measure::Tree)
}

/// The next thing to compare.
enum Pair {
    Values(LispVal, LispVal),
    /// The fields from this one on of two records of one type.
    Fields(Shared<crate::StructObj>, Shared<crate::StructObj>, usize),
}

/// Two closures, macros or operatives as what `equal` looks at: their bodies,
/// whether everything else about them is the same, and how many parameters that
/// compared.
struct Bodies<'a> {
    a: &'a LispVal,
    b: &'a LispVal,
    alike: bool,
    params: usize,
}

fn bodies<'a>(a: &'a LispVal, b: &'a LispVal) -> Option<Bodies<'a>> {
    macro_rules! pair {
        ($a:ident, $b:ident, $params:expr, $alike:expr) => {
            Bodies {
                a: &$a.body,
                b: &$b.body,
                alike: Shared::ptr_eq(&$a.env, &$b.env) && $alike,
                params: $params,
            }
        };
    }
    Some(match (a, b) {
        (LispVal::Lambda(a), LispVal::Lambda(b)) => pair!(
            a,
            b,
            a.params.len(),
            a.params == b.params && a.rest_param == b.rest_param
        ),
        (LispVal::Macro(a), LispVal::Macro(b)) => pair!(
            a,
            b,
            a.params.len(),
            a.params == b.params && a.rest_param == b.rest_param
        ),
        (LispVal::Fexpr(a), LispVal::Fexpr(b)) => {
            pair!(a, b, a.params.len(), a.params == b.params)
        }
        (LispVal::Vau(a), LispVal::Vau(b)) => pair!(
            a,
            b,
            0,
            a.operands_param == b.operands_param
                && a.operands_tree == b.operands_tree
                && a.env_param == b.env_param
        ),
        _ => return None,
    })
}

/// Whether `a` equals `b`, as `PartialEq for LispVal` has it, at `C(a, b)`.
fn compare(m: &mut Meter, a: &LispVal, b: &LispVal) -> Result<bool, LispError> {
    let mut pending: Vec<Pair> = vec![Pair::Values(a.clone(), b.clone())];
    while let Some(pair) = pending.pop() {
        let (a, b) = match pair {
            Pair::Values(a, b) => (a, b),
            Pair::Fields(a, b, i) => {
                let (Some(x), Some(y)) = (a.fields.get(i), b.fields.get(i)) else {
                    continue;
                };
                m.spend(1)?;
                let values = (x.clone(), y.clone());
                pending.push(Pair::Fields(a, b, i + 1));
                values
            }
        };
        match (&a, &b) {
            (LispVal::String(a), LispVal::String(b)) => {
                if a.len() != b.len() {
                    return Ok(false);
                }
                m.text(a.len())?;
                if a != b {
                    return Ok(false);
                }
            }
            (LispVal::Cons(a), LispVal::Cons(b)) => {
                if !Shared::ptr_eq(a, b) {
                    m.spend(1)?;
                    pending.push(Pair::Values(a.cdr.clone(), b.cdr.clone()));
                    pending.push(Pair::Values(a.car.clone(), b.car.clone()));
                }
            }
            (LispVal::Struct(a), LispVal::Struct(b)) => {
                if !Shared::ptr_eq(a, b) {
                    if a.type_name != b.type_name {
                        return Ok(false);
                    }
                    m.spend(1)?;
                    if a.fields.len() != b.fields.len() {
                        return Ok(false);
                    }
                    pending.push(Pair::Fields(a.clone(), b.clone(), 0));
                }
            }
            (LispVal::Error(a), LispVal::Error(b)) => {
                if !Shared::ptr_eq(a, b) {
                    m.spend(1)?;
                    if a.message.len() != b.message.len() {
                        return Ok(false);
                    }
                    m.text(a.message.len())?;
                    if a.message != b.message {
                        return Ok(false);
                    }
                    pending.push(Pair::Values(a.data.clone(), b.data.clone()));
                }
            }
            (LispVal::Wrapped(a), LispVal::Wrapped(b))
            | (LispVal::Unwrapped(a), LispVal::Unwrapped(b)) => {
                pending.push(Pair::Values((**a).clone(), (**b).clone()));
            }
            (a, b) => {
                if let Some(pair) = bodies(a, b) {
                    if !pair.alike {
                        return Ok(false);
                    }
                    m.spend(1 + pair.params as u64)?;
                    pending.push(Pair::Values(pair.a.clone(), pair.b.clone()));
                } else if a != b {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// `a` equals `b`, paid for by `C(a, b)` under a budget.
pub(super) fn equal(a: &LispVal, b: &LispVal) -> Result<bool, LispError> {
    if !super::core::kernel_fuel_armed() {
        return Ok(a == b);
    }
    let mut m = Meter::new();
    let same = compare(&mut m, a, b)?;
    m.settle()?;
    Ok(same)
}

/// Charge `L(list)`: the arguments of `apply`.
pub(super) fn charge_elements(list: &LispVal) -> Result<(), LispError> {
    if super::core::kernel_fuel_armed() {
        let mut m = Meter::new();
        walk_list(&mut m, list)?;
        m.settle()?;
    }
    Ok(())
}

/// Charge `B(text)`: text read from outside.
pub(super) fn charge_text(text: &str) -> Result<(), LispError> {
    charge_kernel_fuel_n(blocks(text.len() as u64))
}

/// Charge `T(value)`: a value sent to another interpreter, or converted for typed
/// code.
pub(super) fn charge_tree(value: &LispVal) -> Result<(), LispError> {
    if super::core::kernel_fuel_armed() {
        let mut m = Meter::new();
        tree(&mut m, value)?;
        m.settle()?;
    }
    Ok(())
}

/// Charge the length of the list `value`, proper or not.
pub(super) fn charge_length(value: &LispVal) -> Result<(), LispError> {
    let mut n = 0;
    let mut rest = value;
    while let LispVal::Cons(c) = rest {
        n += 1;
        rest = &c.cdr;
    }
    charge_kernel_fuel_n(n)
}

/// Charge for the names that a form binds without evaluating anything for them:
/// the parameters of a function that it makes, or the variables of a `PROG`.
/// Paid work pays for them too, because their number is the program's choice.
pub(super) fn charge_names(n: usize) -> Result<(), LispError> {
    if n < NAMES_PER_UNIT || !kernel_fuel_armed() {
        return Ok(());
    }
    charged_part(|| charge_kernel_fuel_n((n / NAMES_PER_UNIT) as u64))
}

const NAMES_PER_UNIT: usize = 8;

/// The text that printing `value` produces, or enough of it to exhaust the
/// budget.
fn printed(m: &Meter, value: &LispVal) -> String {
    crate::printer::print_limited(value, affordable(m))
}

/// The bytes of text that what is left can pay for.
fn affordable(m: &Meter) -> usize {
    let bytes = m.left.saturating_sub(m.spent).saturating_mul(32);
    usize::try_from(bytes).unwrap_or(usize::MAX - 1)
}

/// `T(value)` plus `B` of its printed text.
fn print_price(m: &mut Meter, value: &LispVal) -> Result<(), LispError> {
    tree(m, value)?;
    let text = printed(m, value);
    m.text(text.len())
}

/// The bytes of the text that `v` names or holds, 0 for anything else.
fn text_len(v: &LispVal) -> usize {
    match v {
        LispVal::String(s) => s.len(),
        LispVal::Symbol(s) => s.borrow().name.len(),
        _ => 0,
    }
}

/// The bytes of all the pieces of text in the list `pieces`. The list is
/// walked, at 1 per cons, by whoever built it; here only the text counts.
fn pieces_len(m: &mut Meter, pieces: &LispVal) -> Result<(u64, u64), LispError> {
    let (mut bytes, mut count) = (0u64, 0u64);
    let mut cur = pieces;
    while let LispVal::Cons(cell) = cur {
        bytes = bytes.saturating_add(text_len(&cell.car) as u64);
        count += 1;
        if m.spent.saturating_add(blocks(bytes)) > m.left {
            break;
        }
        cur = &cell.cdr;
    }
    Ok((bytes, count))
}

/// `T` of the source of the function `name`, 0 if it has none.
fn source(
    m: &mut Meter,
    name: Option<&LispVal>,
    env: &Shared<Environment>,
) -> Result<(), LispError> {
    if let Some(name) = name
        && let Ok(form) = super::introspection::see_source_form(name, env)
    {
        tree(m, &form)?;
    }
    Ok(())
}

/// The bytes of a pattern, at least 1, and whether it has yet to be compiled.
fn pattern_len(v: Option<&LispVal>) -> (u64, bool) {
    match v {
        Some(LispVal::String(s)) => (s.len().max(1) as u64, true),
        Some(LispVal::Extension(e)) => {
            let regex = e
                .as_any()
                .downcast_ref::<super::builtins_regex::CompiledRegex>();
            (
                regex.map_or(1, |r| r.regex.as_str().len().max(1)) as u64,
                false,
            )
        }
        _ => (1, false),
    }
}

/// The units for the data that a call asks for by its length argument.
fn requested(op: &BuiltinFunc, args: &[LispVal]) -> Option<u64> {
    let (at, text) = match op {
        BuiltinFunc::ReadFileSection | BuiltinFunc::ReadFileSectionLossy => (2, true),
        BuiltinFunc::ReadFileSectionBytes => (2, false),
        BuiltinFunc::PortReadBytes | BuiltinFunc::UdpReceiveFrom => (1, false),
        BuiltinFunc::OsRandomBytes => (0, false),
        _ => return None,
    };
    match args.get(at) {
        Some(LispVal::Number(n)) => {
            let n = u64::try_from(*n).unwrap_or(0);
            Some(if text { blocks(n) } else { n })
        }
        _ => None,
    }
}

/// Charge what finding the variable `sym` costs beyond its step: 1 for each
/// environment made by `make-environment` that the search passes.
#[inline]
pub(super) fn variable(
    sym: &Shared<SharedCell<crate::Symbol>>,
    env: &Environment,
) -> Result<(), LispError> {
    if env.has_made() && kernel_fuel_armed() {
        charge_kernel_fuel_n(u64::from(env.made_passed(sym)))?;
    }
    Ok(())
}

/// Charge what `op` costs before it runs. A wrong number or type of argument
/// is priced at 0 here and reported by the builtin.
///
/// Every builtin is named, so a new one does not compile without a price here.
/// `docs/fuel.md` has the list that this follows.
#[inline(never)]
pub(super) fn before(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<After, LispError> {
    use BuiltinFunc as B;
    let first = args.first();
    let mut m = Meter::new();
    // Many builtins look a symbol up by its name, and may copy it.
    for arg in args {
        if let LispVal::Symbol(s) = arg {
            m.spend(long_name(s))?;
        }
    }
    let after = match op {
        // No size price.
        B::Cons
        | B::Car
        | B::Cdr
        | B::Atom
        | B::Not
        | B::List
        | B::Funcall
        | B::Wrap
        | B::Unwrap
        | B::Plus
        | B::Minus
        | B::Multiply
        | B::Divide
        | B::Remainder
        | B::Mod
        | B::Expt
        | B::Add1
        | B::Sub1
        | B::NumericEquals
        | B::Lessp
        | B::Greaterp
        | B::Zerop
        | B::Plusp
        | B::Evenp
        | B::Oddp
        | B::FloatEqual
        | B::FloatLessp
        | B::FloatGreaterp
        | B::Sqrt
        | B::Float
        | B::Float32
        | B::Sin
        | B::Cos
        | B::Tan
        | B::Log
        | B::Exp
        | B::Floor
        | B::Ceiling
        | B::Round
        | B::Truncate
        | B::Gcd
        | B::Lcm
        | B::Isqrt
        | B::Signum
        | B::Random
        | B::RandomSeed
        | B::Logor
        | B::Logand
        | B::Logxor
        | B::Lognot
        | B::Leftshift
        | B::Ash
        | B::Rot
        | B::Stringp
        | B::Numberp
        | B::Fixp
        | B::Floatp
        | B::Float32p
        | B::IntConvert(_, _)
        | B::IntegerType
        | B::Charp
        | B::Symbolp
        | B::Boundp
        | B::Functionp
        | B::Macrop
        | B::HashTablep
        | B::Arrayp
        | B::TypedArrayp
        | B::Extensionp
        | B::ExtensionTypeName
        | B::ErrorP
        | B::CharCode
        | B::CodeChar
        | B::MakeChar
        | B::CharAlphabetic
        | B::CharNumeric
        | B::CharUppercase
        | B::CharLowercase
        | B::ArrayFetch
        | B::ArrayStore
        | B::ArrayLength
        | B::MakeHashTable
        | B::SetValue
        | B::Gensym
        | B::SetFlag
        | B::ClearFlag
        | B::FlagSetP
        | B::ClearAllFlags
        | B::RecordRef
        | B::RecordBrand
        | B::RecordCompiledP
        | B::ErrorData
        | B::ErrorClass
        | B::MakeNativeError
        | B::TheEnvironment
        | B::EvalDepthLimit
        | B::SetEvalDepthLimit
        | B::CapMaskAllowsP
        | B::FeatureEnabledP
        | B::KernelFuelSet
        | B::KernelFuelRemaining
        | B::Exit
        | B::Terpri
        | B::MonotonicMicros
        | B::CompiledP
        | B::SealedP
        | B::Signature
        | B::PortP
        | B::PortKind
        | B::PortOpenP
        | B::PortInputP
        | B::PortOutputP
        | B::PortSeekableP
        | B::PortPosition
        | B::PortStdin
        | B::PortStdout
        | B::PortStderr
        | B::PortOpenOutputBytes
        | B::NetHandleP
        | B::NetHandleKind
        | B::NetHandleOpenP
        | B::OsProcessP
        | B::OsProcessOpenP
        | B::OsProcessId
        | B::TlsAvailableP
        | B::RegexP
        | B::OsPrngStep => After::Nothing,
        #[cfg(feature = "concurrency")]
        B::MakeChannel => After::Nothing,

        // Priced where their parts run: the evaluation or the expansion is
        // what they cost, `apply` pays in `spread_apply` and `read` after the
        // line has arrived.
        B::Eval | B::Errorset | B::Evlis | B::Evcon | B::Macroexpand | B::Apply => After::Nothing,
        B::Read => After::Size,

        // Text and lists returned whole, whose size is known only then.
        B::ErrorMessage
        | B::PortName
        | B::NetHandleName
        | B::RegexPattern
        | B::NumberToString
        | B::PortOutputContents
        | B::ModuleSourceLookup
        | B::ModuleSearchPaths
        | B::AvailableModuleNames => After::Size,
        #[cfg(feature = "concurrency")]
        B::ChannelRecv | B::ChannelRecvTimeout => After::Size,
        B::Plist | B::Features | B::HostFeatures | B::LastBacktrace | B::CurrentEnvironment => {
            After::Elements
        }
        B::Length => {
            match first {
                Some(LispVal::String(s)) => m.text(s.len())?,
                Some(list) => walk_list(&mut m, list)?,
                None => {}
            }
            After::Nothing
        }
        B::Eq | B::AtomEqual => {
            if let [a, b] = args
                && !matches!((a, b), (LispVal::Cons(_), LispVal::Cons(_)))
            {
                compare(&mut m, a, b)?;
            }
            After::Nothing
        }
        B::Last => {
            if let Some(list) = first {
                walk_list(&mut m, list)?;
            }
            After::Nothing
        }
        B::Nth | B::Nthcdr => {
            if let [LispVal::Number(n), list] = args {
                let mut cur = list;
                // A negative count is a huge one to these builtins.
                let mut n = *n as u64;
                while n > 0
                    && let LispVal::Cons(cell) = cur
                {
                    m.spend(1)?;
                    cur = &cell.cdr;
                    n -= 1;
                }
            }
            After::Nothing
        }
        B::Append => {
            if let Some((_, copied)) = args.split_last() {
                for list in copied {
                    walk_list(&mut m, list)?;
                }
            }
            After::Nothing
        }
        B::Assoc => {
            if let [key, alist] = args {
                lookup(&mut m, key, alist)?;
            }
            After::Nothing
        }
        B::Efface => {
            if let [item, list] = args {
                let mut found = false;
                let mut cur = list;
                while let LispVal::Cons(cell) = cur {
                    if !found {
                        m.spend(1)?;
                        found = compare(&mut m, item, &cell.car)?;
                        if found {
                            cur = &cell.cdr;
                            continue;
                        }
                    }
                    m.spend(1)?;
                    cur = &cell.cdr;
                }
            }
            After::Nothing
        }
        B::Subst => {
            if let [_, old, form] = args {
                let mut pending = vec![form];
                while let Some(part) = pending.pop() {
                    m.spend(1)?;
                    if !compare(&mut m, old, part)?
                        && let LispVal::Cons(cell) = part
                    {
                        m.spend(1)?;
                        pending.push(&cell.cdr);
                        pending.push(&cell.car);
                    }
                }
            }
            After::Nothing
        }
        B::Sublis => {
            if let [alist, form] = args {
                let mut pending = vec![form];
                while let Some(part) = pending.pop() {
                    m.spend(1)?;
                    if let LispVal::Cons(cell) = part {
                        m.spend(1)?;
                        pending.push(&cell.cdr);
                        pending.push(&cell.car);
                    } else {
                        lookup(&mut m, part, alist)?;
                    }
                }
            }
            After::Nothing
        }
        B::HashCode => {
            if let Some(v) = first {
                walk(&mut m, v, Measure::Hash)?;
            }
            After::Nothing
        }
        B::Get | B::Set | B::DeleteKey => {
            if let [LispVal::HashTable(table), key, ..] = args {
                walk(&mut m, key, Measure::Hash)?;
                // Hashing and finding the key do no more than was just paid.
                let table = table.borrow();
                if let Some((stored, _)) = table.get_key_value(key) {
                    compare(&mut m, key, stored)?;
                }
            }
            After::Nothing
        }
        B::Keys => {
            if let Some(LispVal::HashTable(table)) = first {
                m.spend(table.borrow().len() as u64)?;
            }
            After::Nothing
        }
        B::MakeArray => {
            if let Some(LispVal::Number(n)) = first {
                m.spend(u64::try_from(*n).unwrap_or(0))?;
            }
            After::Nothing
        }
        B::MakeTypedArray => {
            if let [LispVal::Number(n), elem] = args {
                let size = match elem {
                    LispVal::Symbol(s) if s.borrow().name == "FLOAT32" => 4,
                    _ => 8,
                };
                m.spend(blocks(u64::try_from(*n).unwrap_or(0).saturating_mul(size)))?;
            }
            After::Nothing
        }
        B::ListToArray => {
            if let Some(list) = first {
                walk_list(&mut m, list)?;
            }
            After::Nothing
        }
        B::ArrayToList => {
            match first {
                Some(LispVal::Array(a)) => m.spend(a.borrow().len() as u64)?,
                Some(LispVal::TypedArray(a)) => m.spend(a.len() as u64)?,
                _ => {}
            }
            After::Nothing
        }
        B::ArrayAddBang
        | B::ArraySubBang
        | B::ArrayMulBang
        | B::ArrayDivBang
        | B::ArrayScaleBang
        | B::ArrayFmaBang
        | B::ArrayNegBang
        | B::ArraySum
        | B::ArrayDot => {
            for arg in args {
                match arg {
                    LispVal::Array(a) => m.spend(blocks(8 * a.borrow().len() as u64))?,
                    LispVal::TypedArray(a) => {
                        m.spend(blocks(elem_bytes(a.elem) * a.len() as u64))?;
                    }
                    _ => {}
                }
            }
            After::Nothing
        }
        B::RecordNew => {
            m.spend(args.len().saturating_sub(1) as u64)?;
            After::Nothing
        }
        B::RecordWith | B::RecordFields => {
            if let Some(LispVal::Struct(record)) = first {
                m.spend(record.fields.len() as u64)?;
            }
            After::Nothing
        }
        // The indicator's text is the key, and `putp` stores a copy of it.
        B::GetP | B::PutP | B::Remprop => {
            m.text(args.get(1).map_or(0, text_len))?;
            After::Nothing
        }
        B::Deflist => {
            if let [pairs, indicator] = args {
                let copied = blocks(text_len(indicator) as u64);
                let mut cur = pairs;
                while let LispVal::Cons(cell) = cur {
                    m.spend(1 + copied)?;
                    cur = &cell.cdr;
                }
            }
            After::Nothing
        }
        B::RequireCapability => {
            if let Some(cap) = first {
                tree(&mut m, cap)?;
            }
            if let Some(custom) = env.global_value("$CUSTOM-CAPABILITIES") {
                walk_list(&mut m, &custom)?;
            }
            After::Nothing
        }

        // Text.
        B::Spaces => {
            if let Some(LispVal::Number(n)) = first {
                m.spend(blocks(u64::try_from(*n).unwrap_or(0)))?;
            }
            After::Nothing
        }
        B::Concat => {
            let bytes = args.iter().map(|a| text_len(a) as u64);
            m.spend(blocks(bytes.fold(0, u64::saturating_add)))?;
            After::Nothing
        }
        B::Substring | B::Index | B::StringLength | B::StringToNumber | B::Intern => {
            m.text(first.map_or(0, text_len))?;
            After::Nothing
        }
        B::Implode | B::Maknam => {
            if let Some(pieces) = first {
                let (bytes, _) = pieces_len(&mut m, pieces)?;
                m.spend(blocks(bytes))?;
            }
            After::Nothing
        }
        B::StringJoin => {
            if let [pieces, separator] = args {
                let (bytes, count) = pieces_len(&mut m, pieces)?;
                let separators = (text_len(separator) as u64).saturating_mul(count.max(1) - 1);
                // The text read, then the text built, which is as long.
                let whole = blocks(bytes.saturating_add(separators));
                m.spend(whole)?;
                m.spend(whole)?;
            }
            After::Nothing
        }
        B::MakeError | B::Error => {
            match first {
                None | Some(LispVal::String(_)) => {}
                Some(LispVal::Error(_)) if matches!(op, B::Error) => {}
                Some(message) => print_price(&mut m, message)?,
            }
            After::Nothing
        }
        B::StringToUtf8 => {
            m.spend(first.map_or(0, text_len) as u64)?;
            After::Nothing
        }
        B::Utf8ToString | B::Utf8ToStringLossy | B::PortOpenInputBytes => {
            // 1 per byte of the argument (`D(data)`: an array of bytes costs
            // 1 per element, whatever its representation, #818).
            match first {
                Some(LispVal::Array(bytes)) => m.spend(bytes.borrow().len() as u64)?,
                Some(LispVal::TypedArray(bytes)) => m.spend(bytes.len() as u64)?,
                _ => {}
            }
            After::Nothing
        }
        B::StringCasefold
        | B::StringUpcase
        | B::StringDowncase
        | B::RegexEscape
        | B::StringToList
        | B::StringSplit
        | B::Explode
        | B::ReadString
        | B::ReadFromString
        | B::ReadAllPositioned => {
            m.text(first.map_or(0, text_len))?;
            After::Size
        }
        B::Print => {
            let mut bytes = 1; // the newline
            for arg in args {
                tree(&mut m, arg)?;
                bytes += printed(&m, arg).len();
                if m.spent.saturating_add(blocks(bytes as u64)) > m.left {
                    break;
                }
            }
            m.text(bytes)?;
            After::Nothing
        }
        B::Princ | B::PrincToString if matches!(first, Some(LispVal::String(_))) => {
            let bytes = first.map_or(0, text_len);
            m.text(bytes)?;
            m.text(bytes)?;
            After::Nothing
        }
        B::Prin1 | B::Princ | B::Prin1ToString | B::PrincToString => {
            if let Some(v) = first {
                print_price(&mut m, v)?;
            }
            After::Nothing
        }
        B::RegexCompile => {
            m.spend(first.map_or(0, text_len) as u64)?;
            After::Nothing
        }
        B::RegexIsMatch
        | B::RegexFind
        | B::RegexFindAll
        | B::RegexCaptures
        | B::RegexCapturesNamed
        | B::RegexReplace
        | B::RegexReplaceAll
        | B::RegexSplit => {
            let (pattern, uncompiled) = pattern_len(first);
            if uncompiled {
                m.spend(pattern)?;
            }
            let text = blocks(args.get(1).map_or(0, text_len) as u64);
            m.spend(pattern.saturating_mul(text))?;
            After::Size
        }

        // Callbacks. The list is known, so all of it is paid for at the start.
        B::Mapcar | B::Maplist => {
            if let Some(list) = args.get(1) {
                walk_list(&mut m, list)?;
            }
            After::Nothing
        }
        B::Sort => {
            if let Some(list) = first {
                walk_list(&mut m, list)?;
            }
            After::Nothing
        }
        B::ParMap | B::ParFill => {
            if let Some(LispVal::TypedArray(a)) = args.get(1) {
                m.spend(a.len() as u64)?;
            }
            After::Nothing
        }

        // Definitions and reflection.
        B::Optimize | B::SexprRename => {
            if let Some(form) = first {
                tree(&mut m, form)?;
            }
            After::Size
        }
        B::SeeSource => {
            source(&mut m, first, env)?;
            if args.get(1).is_some_and(|v| *v != LispVal::Nil)
                && let Some(name) = first
                && let Ok(form) = super::introspection::see_source_form(name, env)
            {
                // Deep nesting indents, so the text can outgrow the form.
                let mut text = String::new();
                let limit = affordable(&m);
                super::introspection::render_form_tree(&form, 0, &mut text, limit);
                m.text(text.len())?;
            }
            After::Nothing
        }
        B::SeeType | B::WhyNotTyped | B::WhyNotSealed | B::Disassemble | B::ExplainCompile => {
            source(&mut m, first, env)?;
            After::Nothing
        }
        B::Describe => {
            if let Some(v) = first {
                tree(&mut m, v)?;
                source(&mut m, first, env)?;
                if let LispVal::Symbol(name) = v
                    && let Some(value) = env.get(&name.borrow().name)
                {
                    tree(&mut m, &value)?;
                }
                m.text(super::introspection::describe_text(v, env).len())?;
            }
            After::Nothing
        }
        B::RecordDeclare
        | B::VariantDeclare
        | B::DeclareType
        | B::DeclareInstance
        | B::DeclareProtocolDispatch => {
            for arg in args {
                tree(&mut m, arg)?;
            }
            After::Nothing
        }
        // Its text is charged when it has been read.
        B::LoadFile => {
            m.spend(SYSTEM_CALL)?;
            m.text(first.map_or(0, text_len))?;
            After::Nothing
        }
        B::EvalModuleSource => {
            m.text(args.get(1).map_or(0, text_len))?;
            After::Nothing
        }

        // Ports and channels.
        B::PortReadByte | B::PortWriteByte => {
            m.spend(1)?;
            After::Nothing
        }
        B::PortReadBytes => {
            let units = requested(op, args).unwrap_or(0);
            m.spend(units)?;
            After::Requested(units)
        }
        B::PortWriteBytes => {
            if let Some(bytes) = args.get(1) {
                tree(&mut m, bytes)?;
            }
            After::Nothing
        }
        #[cfg(feature = "concurrency")]
        B::ChannelSend => {
            if let Some(v) = args.get(1) {
                tree(&mut m, v)?;
            }
            After::Nothing
        }

        // System calls.
        B::ReadFile
        | B::ReadFileByte
        | B::ReadFileSection
        | B::ReadFileSectionLossy
        | B::ReadFileSectionBytes
        | B::WriteFile
        | B::FileExistsP
        | B::DirectoryP
        | B::FileP
        | B::FileReadableP
        | B::FileWritableP
        | B::FileExecutableP
        | B::FileSize
        | B::DirectoryFiles
        | B::FileNewerP
        | B::Chmod
        | B::CreateDirectory
        | B::DeleteFile
        | B::RenameFile
        | B::MakeTempFile
        | B::MakeTempDirectory
        | B::OsLinuxStat
        | B::OsLinuxReadlink
        | B::PortOpenInputFile
        | B::PortOpenOutputFile
        | B::PortOpenAppendFile
        | B::PortFlush
        | B::PortClose
        | B::PortSeek
        | B::NetResolve
        | B::NetLocalAddr
        | B::NetPeerAddr
        | B::NetHandleClose
        | B::TcpConnect
        | B::TcpListen
        | B::TcpAccept
        | B::TcpShutdown
        | B::TcpSetReadTimeout
        | B::TcpSetWriteTimeout
        | B::UdpBind
        | B::UdpConnect
        | B::UdpSendTo
        | B::UdpSend
        | B::UdpReceiveFrom
        | B::UdpSetTimeout
        | B::TlsWrapClient
        | B::TlsWrapClientInsecure
        | B::TlsWrapServer
        | B::TlsAlpnProtocol
        | B::TlsPeerCertificates
        | B::TlsPeerCertificateSummary
        | B::TlsSniHostname
        | B::OsArgs
        | B::OsExecutablePath
        | B::OsCwd
        | B::OsChdir
        | B::OsEnvGet
        | B::OsEnvList
        | B::OsEnvSet
        | B::OsEnvUnset
        | B::OsPid
        | B::OsPpid
        | B::OsHostname
        | B::OsNow
        | B::OsMonotonicNanos
        | B::OsSleep
        | B::OsRandomBytes
        | B::OsSignal
        | B::Shell
        | B::OsSpawn
        | B::OsProcessWait
        | B::OsProcessTryWait
        | B::OsProcessKill
        | B::OsProcessTerminate => {
            m.spend(SYSTEM_CALL)?;
            for arg in args {
                tree(&mut m, arg)?;
            }
            match requested(op, args) {
                Some(units) => {
                    m.spend(units)?;
                    After::Requested(units)
                }
                None => After::Size,
            }
        }

        // New interpreters.
        #[cfg(feature = "concurrency")]
        B::SpawnProcess | B::CloneInterpreter => {
            m.spend(INTERPRETER)?;
            After::Nothing
        }
        B::MakeEnvironment => {
            if args.is_empty() {
                m.spend(INTERPRETER)?;
            }
            After::Nothing
        }
    };
    m.settle()?;
    Ok(after)
}

/// Charge what is left to charge once `op` has returned, or give back what was
/// charged for data that did not arrive.
#[inline(never)]
pub(super) fn after(after: After, result: &Result<LispVal, LispError>) -> Result<(), LispError> {
    let value = match (&after, result) {
        (After::Nothing, _) => return Ok(()),
        // Nothing arrived.
        (After::Requested(paid), Err(e)) => {
            if !matches!(e, LispError::FuelExhausted) {
                fuel_give_back(*paid);
            }
            return Ok(());
        }
        (_, Err(_)) => return Ok(()),
        (_, Ok(value)) => value,
    };
    let mut m = Meter::new();
    match after {
        After::Nothing => {}
        After::Size => tree(&mut m, value)?,
        After::Elements => match value {
            LispVal::HashTable(table) => m.spend(table.borrow().len() as u64)?,
            list => walk_list(&mut m, list)?,
        },
        After::Requested(paid) => {
            // The size of data already in memory, measured without paying.
            let mut size = Meter {
                spent: 0,
                left: u64::MAX,
            };
            tree(&mut size, value)?;
            if size.spent <= paid {
                fuel_give_back(paid - size.spent);
                return Ok(());
            }
            m.spend(size.spent - paid)?;
        }
    }
    m.settle()
}

/// Charge 1 plus `C(key, its car)` for each element of `alist` up to the one
/// that `key` finds.
fn lookup(m: &mut Meter, key: &LispVal, alist: &LispVal) -> Result<(), LispError> {
    let mut cur = alist;
    while let LispVal::Cons(cell) = cur {
        m.spend(1)?;
        if let LispVal::Cons(pair) = &cell.car
            && compare(m, key, &pair.car)?
        {
            return Ok(());
        }
        cur = &cell.cdr;
    }
    Ok(())
}
