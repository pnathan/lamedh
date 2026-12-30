//! Format [`LispVal`] values as readable Lisp text.
//!
//! The single public function [`print()`] converts any [`LispVal`] to a `String`
//! suitable for display in a REPL or written to a file.  The output is valid
//! input for the [`crate::reader`] for all self-representing types (numbers,
//! strings, symbols, lists) — with the exception of opaque types like
//! `<lambda>`, `<builtin>`, and `<hash-table>` which are not readable.
//!
//! ## Format rules
//!
//! | Value | Output |
//! |-------|--------|
//! | `Symbol("FOO")` | `FOO` |
//! | `Number(42)` | `42` |
//! | `Char(97)` | `'a'` (same escapes as the reader: `\n \t \r \\ \' \0`) |
//! | `Float(3.0)` | `3.0` (always includes `.`) |
//! | `Sized(U8 255)` | `255u8` (round-trips; issue #821) |
//! | `String("hi\n")` | `"hi\n"` (escaped) |
//! | `Nil` | `()` |
//! | Proper list `(a b c)` | `(A B C)` |
//! | Dotted pair `(a . b)` | `(A . B)` |
//! | `Lambda` | `<lambda>` |
//! | `Builtin` | `<builtin>` |
//! | `HashTable` | `<hash-table>` |
//! | `Array` | `#(1 2 3)` (round-trips via the reader's `#(...)` literal) |
//! | `TypedArray` | `#<typed-array:int64 1 2 3>` (not readable) |
//! | `Struct` | `#S(TYPE field...)` (round-trips via the reader) |
//! | `Extension` | via [`crate::LispValExtension::display`] |
//! | `Port` | `#<port:kind "name" open|closed>` |

use std::fmt::Write;

use crate::LispVal;

/// Format `val` as readable Lisp text.
///
/// The result is suitable for display in a REPL (`PRIN1` semantics: strings
/// are double-quoted with escapes).  For most self-representing types the
/// output round-trips through [`crate::reader::read`]; opaque types emit
/// non-readable tags like `<lambda>`.
pub fn print(val: &LispVal) -> String {
    let mut out = String::new();
    write_val(&mut out, val);
    out
}

/// Like [`print()`], but stops once the output exceeds `max_chars`
/// characters (the result may hold `max_chars + 1` characters, so callers
/// can tell it was cut). Shared structure is never expanded past the
/// limit: every level of nesting emits at least one character before its
/// children are visited, so a value like 25 levels of `(cons d d)` --
/// whose full printing has 2^25 leaves -- costs O(max_chars), not
/// O(printed size). For diagnostics that embed a user value.
pub fn print_limited(val: &LispVal, max_chars: usize) -> String {
    enum Task {
        Val(LispVal),
        /// The remaining cdr of a list being printed.
        Tail(LispVal),
        Text(String),
        /// The open array at this address has been printed.
        CloseArray(usize),
    }
    /// `out` plus its length in characters, kept as a running count so the
    /// limit check is O(1) rather than a rescan of `out` per piece (which
    /// made a print O(max_chars^2)).
    struct Bounded {
        out: String,
        chars: usize,
        max_chars: usize,
    }
    impl Bounded {
        fn full(&self) -> bool {
            self.chars > self.max_chars
        }
        fn push(&mut self, s: &str) {
            if self.full() {
                return;
            }
            let room = (self.max_chars - self.chars).saturating_add(1);
            for c in s.chars().take(room) {
                self.out.push(c);
                self.chars += 1;
            }
        }
    }
    fn push_seq(stack: &mut Vec<Task>, seq: Vec<Task>) {
        stack.extend(seq.into_iter().rev());
    }
    let mut out = Bounded {
        out: String::new(),
        chars: 0,
        max_chars,
    };
    let mut stack = vec![Task::Val(val.clone())];
    // Arrays on the path from the root to the value being printed. A set,
    // not a list: a path of nested arrays can be O(max_chars) deep, and a
    // linear membership test per level would be quadratic again.
    let mut open_arrays: std::collections::HashSet<usize> =
        ARRAYS_IN_PROGRESS.with(|s| s.borrow().iter().copied().collect());
    while let Some(task) = stack.pop() {
        if out.full() {
            break;
        }
        match task {
            Task::Text(s) => out.push(&s),
            Task::CloseArray(addr) => {
                open_arrays.remove(&addr);
            }
            Task::Tail(v) => match &v {
                LispVal::Nil => out.push(")"),
                LispVal::Cons(cell) => push_seq(
                    &mut stack,
                    vec![
                        Task::Text(" ".to_string()),
                        Task::Val(cell.car.clone()),
                        Task::Tail(cell.cdr.clone()),
                    ],
                ),
                other => push_seq(
                    &mut stack,
                    vec![
                        Task::Text(" . ".to_string()),
                        Task::Val(other.clone()),
                        Task::Text(")".to_string()),
                    ],
                ),
            },
            Task::Val(v) => match &v {
                LispVal::Cons(cell) => push_seq(
                    &mut stack,
                    vec![
                        Task::Text("(".to_string()),
                        Task::Val(cell.car.clone()),
                        Task::Tail(cell.cdr.clone()),
                    ],
                ),
                LispVal::Array(a) => {
                    let addr = crate::Shared::as_ptr(a) as *const () as usize;
                    if !open_arrays.insert(addr) {
                        out.push("#<circular-array>");
                        continue;
                    }
                    let limit = ARRAY_LIMIT.with(|l| l.get()).unwrap_or(usize::MAX);
                    let (elems, len) = {
                        let borrowed = a.borrow();
                        (
                            borrowed.iter().take(limit).cloned().collect::<Vec<_>>(),
                            borrowed.len(),
                        )
                    };
                    let mut seq = vec![Task::Text("#(".to_string())];
                    for (i, e) in elems.iter().enumerate() {
                        if i > 0 {
                            seq.push(Task::Text(" ".to_string()));
                        }
                        seq.push(Task::Val(e.clone()));
                    }
                    if len > elems.len() {
                        if !elems.is_empty() {
                            seq.push(Task::Text(" ".to_string()));
                        }
                        seq.push(Task::Text(format!("#<...{} more>", len - elems.len())));
                    }
                    seq.push(Task::Text(")".to_string()));
                    seq.push(Task::CloseArray(addr));
                    push_seq(&mut stack, seq);
                }
                LispVal::TypedArray(a) => {
                    let len = a.len();
                    let shown = ARRAY_LIMIT.with(|l| l.get()).map_or(len, |n| n.min(len));
                    let open = if a.is_empty() {
                        format!("#<typed-array:{}", a.elem)
                    } else {
                        format!("#<typed-array:{} ", a.elem)
                    };
                    let mut seq = vec![Task::Text(open)];
                    for i in 0..shown {
                        let Some(e) = a.get(i) else { break };
                        if i > 0 {
                            seq.push(Task::Text(" ".to_string()));
                        }
                        seq.push(Task::Val(e));
                    }
                    if shown < len {
                        if shown > 0 {
                            seq.push(Task::Text(" ".to_string()));
                        }
                        seq.push(Task::Text(format!("#<...{} more>", len - shown)));
                    }
                    seq.push(Task::Text(">".to_string()));
                    push_seq(&mut stack, seq);
                }
                LispVal::Struct(s) => {
                    let mut seq = vec![Task::Text(format!("#S({}", s.type_name))];
                    // Each field prints at least its space.
                    let room = max_chars.saturating_sub(out.chars).saturating_add(1);
                    for f in s.fields.iter().take(room) {
                        seq.push(Task::Text(" ".to_string()));
                        seq.push(Task::Val(f.clone()));
                    }
                    seq.push(Task::Text(")".to_string()));
                    push_seq(&mut stack, seq);
                }
                LispVal::Error(e) => {
                    let mut seq = vec![Task::Text(format!("#<error {:?}", e.message))];
                    if e.data != LispVal::Nil {
                        seq.push(Task::Text(" ".to_string()));
                        seq.push(Task::Val(e.data.clone()));
                    }
                    seq.push(Task::Text(">".to_string()));
                    push_seq(&mut stack, seq);
                }
                LispVal::String(s) => {
                    out.push("\"");
                    for c in s.chars() {
                        if out.full() {
                            break;
                        }
                        match c {
                            '"' => out.push("\\\""),
                            '\\' => out.push("\\\\"),
                            '\n' => out.push("\\n"),
                            '\t' => out.push("\\t"),
                            '\r' => out.push("\\r"),
                            '\0' => out.push("\\0"),
                            _ => out.push(&c.to_string()),
                        }
                    }
                    out.push("\"");
                }
                LispVal::Symbol(s) => {
                    out.push(&s.borrow().name);
                }
                other => {
                    let s = print(other);
                    out.push(&s);
                }
            },
        }
    }
    out.out
}

// Appends `val` to `out`.  Everything is written into the one buffer, so
// printing is linear in the output size; a list's spine is walked in a loop
// and only `car`s recurse, so a long list costs no Rust stack (issue #509).
// Writing to a `String` cannot fail, so `write!` results are discarded.
fn write_val(out: &mut String, val: &LispVal) {
    match val {
        LispVal::Symbol(s) => {
            // Always print just the symbol name, regardless of plist
            out.push_str(&s.borrow().name)
        }
        LispVal::Number(n) => {
            let _ = write!(out, "{}", n);
        }
        LispVal::Char(b) => match b {
            b'\n' => out.push_str("'\\n'"),
            b'\t' => out.push_str("'\\t'"),
            b'\r' => out.push_str("'\\r'"),
            b'\\' => out.push_str("'\\\\'"),
            b'\'' => out.push_str("'\\''"),
            b'\0' => out.push_str("'\\0'"),
            _ => {
                let _ = write!(out, "'{}'", *b as char);
            }
        },
        LispVal::Float(f) => {
            let s = f.to_string();
            out.push_str(&s);
            if !(s.contains('.')
                || s.contains('e')
                || s.contains('E')
                || s.contains("inf")
                || s.contains("NaN"))
            {
                out.push_str(".0");
            }
        }
        // `float32` (issue #425): the shortest digits that round-trip
        // through `f32`, then the Common Lisp single-float exponent marker
        // `f0`, so `(float32 1.5)` prints `1.5f0` and reads back as the same
        // `float32`. Non-finite values print like their float64 forms.
        LispVal::Float32(f) => {
            let s = f.to_string();
            out.push_str(&s);
            if f.is_finite() {
                if !s.contains('.') {
                    out.push_str(".0");
                }
                out.push_str("f0");
            }
        }
        // Sized integers (issue #821) print as their readable literal:
        // `5s32`, `-3s8`, `255u8`, `18446744073709551615u64`, so the output
        // round-trips through the reader.
        LispVal::Sized(_) | LispVal::U64(_) => {
            if let Some((ty, v)) = val.as_sized() {
                out.push_str(&format!("{}{}", ty.value_of(v), ty.suffix()));
            }
        }
        LispVal::String(s) => {
            out.reserve(s.len() + 2);
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\t' => out.push_str("\\t"),
                    '\r' => out.push_str("\\r"),
                    '\0' => out.push_str("\\0"),
                    _ => out.push(c),
                }
            }
            out.push('"');
        }
        LispVal::Builtin(_) => out.push_str("<builtin>"),
        LispVal::Lambda(_) => out.push_str("<lambda>"),
        LispVal::Fexpr(_) => out.push_str("<fexpr>"),
        LispVal::Macro(_) => out.push_str("<macro>"),
        LispVal::Vau(_) => out.push_str("<vau>"),
        LispVal::Wrapped(op) => {
            out.push_str("<wrapped ");
            write_val(out, op);
            out.push('>');
        }
        LispVal::Unwrapped(func) => {
            out.push_str("<unwrapped ");
            write_val(out, func);
            out.push('>');
        }
        LispVal::Code(_) => out.push_str("<code>"),
        LispVal::HashTable(_) => out.push_str("<hash-table>"),
        // Contents, not just the length (issue #527). See `print_array`.
        // Nearly out of native stack: the printer with its own stack (#820).
        LispVal::Array(_) | LispVal::Struct(_) | LispVal::Error(_) if crate::stack::exhausted() => {
            out.push_str(&print_limited(val, usize::MAX));
        }
        LispVal::Array(a) => out.push_str(&print_array(a)),
        LispVal::TypedArray(a) => out.push_str(&print_typed_array(a)),
        // Readable record syntax (issue #308 stage D): field values in
        // declaration order, each printed readably, so the output round-trips
        // through the reader's #S literal (spawn/channel serialization).
        LispVal::Struct(s) => {
            let _ = write!(out, "#S({}", s.type_name);
            for f in &s.fields {
                out.push(' ');
                write_val(out, f);
            }
            out.push(')');
        }
        LispVal::Extension(e) => out.push_str(&e.display()),
        LispVal::Error(e) => {
            let _ = write!(out, "#<error {:?}", e.message);
            if e.data != LispVal::Nil {
                out.push(' ');
                write_val(out, &e.data);
            }
            out.push('>');
        }
        LispVal::Native(_) => out.push_str("<native>"),
        LispVal::Environment(_) => out.push_str("<environment>"),
        LispVal::Port(p) => {
            let _ = write!(
                out,
                "#<port:{} {:?} {}>",
                p.kind,
                p.name,
                if p.is_open() { "open" } else { "closed" }
            );
        }
        LispVal::NetHandle(h) => {
            let _ = write!(
                out,
                "#<net:{} {:?} {}>",
                h.kind,
                h.name,
                if h.is_open() { "open" } else { "closed" }
            );
        }
        LispVal::OsChild(c) => {
            let _ = write!(
                out,
                "#<process {:?} {}>",
                c.name,
                if c.is_open() { "running" } else { "reaped" }
            );
        }
        #[cfg(feature = "concurrency")]
        LispVal::Channel(_) => out.push_str("<channel>"),
        LispVal::Nil => out.push_str("()"),
        LispVal::Cons(_) => write_list(out, val),
    }
}

// Appends the list `list`. Pending tails live on an explicit stack, so neither
// a long list (#509) nor a deeply nested one (#619) recurses on the native
// stack: under `wasm32` that stack is about 1 MiB and overflowing it traps the
// instance. Only non-cons values go back through `write_val`.
fn write_list<'a>(out: &mut String, list: &'a LispVal) {
    let mut tails: smallvec::SmallVec<[&'a LispVal; 16]> = smallvec::SmallVec::new();
    let mut cur = list;
    loop {
        while let LispVal::Cons(cell2) = cur {
            let car = &cell2.car;
            let cdr = &cell2.cdr;
            out.push('(');
            tails.push(cdr);
            cur = car;
        }
        write_val(out, cur);
        loop {
            let Some(rest) = tails.pop() else {
                return;
            };
            match rest {
                LispVal::Cons(cell1) => {
                    let car = &cell1.car;
                    let cdr = &cell1.cdr;
                    out.push(' ');
                    tails.push(cdr);
                    cur = car;
                    break;
                }
                LispVal::Nil => out.push(')'),
                tail => {
                    out.push_str(" . ");
                    write_val(out, tail);
                    out.push(')');
                }
            }
        }
    }
}

/// Elements shown before an array is abridged (issue #527). Beyond it the
/// printer emits a `#<...N more>` marker, which the reader rejects, so an
/// abridged array can never read back as a silently shorter one.
pub const ARRAY_PRINT_LIMIT: usize = 100;

thread_local! {
    /// `None` while inside [`print_unabridged`]; otherwise the element limit.
    static ARRAY_LIMIT: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(Some(ARRAY_PRINT_LIMIT)) };
    /// Arrays currently being printed on this thread, by address: an array
    /// that (transitively) contains itself prints `#<circular-array>` at the
    /// back-reference instead of recursing forever.
    static ARRAYS_IN_PROGRESS: std::cell::RefCell<Vec<usize>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Like [`print()`], but arrays are never abridged, so every array whose
/// elements are readable round-trips through the reader. Used where the
/// printed text is a serialization (channel and spawn payloads) rather than
/// a display.
pub fn print_unabridged(val: &LispVal) -> String {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ARRAY_LIMIT.with(|l| l.set(self.0));
        }
    }
    let _restore = Restore(ARRAY_LIMIT.with(|l| l.replace(None)));
    print(val)
}

/// Print `len` elements as `open e0 e1 ... close`, abridged per
/// [`ARRAY_LIMIT`], guarding against an array that contains itself.
fn print_elements(
    addr: usize,
    open: &str,
    close: char,
    len: usize,
    elem: impl Fn(usize) -> Option<LispVal>,
) -> String {
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            ARRAYS_IN_PROGRESS.with(|s| s.borrow_mut().pop());
        }
    }
    if ARRAYS_IN_PROGRESS.with(|s| s.borrow().contains(&addr)) {
        return "#<circular-array>".to_string();
    }
    ARRAYS_IN_PROGRESS.with(|s| s.borrow_mut().push(addr));
    let _pop = Pop;
    let shown = ARRAY_LIMIT.with(|l| l.get()).map_or(len, |n| n.min(len));
    let mut out = open.to_string();
    for i in 0..shown {
        // Fetch each element afresh so no borrow is held across the
        // recursive `print` (an element may be this very array).
        let Some(v) = elem(i) else { break };
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&print(&v));
    }
    if shown < len {
        if shown > 0 {
            out.push(' ');
        }
        out.push_str(&format!("#<...{} more>", len - shown));
    }
    out.push(close);
    out
}

fn print_array(a: &crate::Shared<crate::SharedCell<Vec<LispVal>>>) -> String {
    let len = a.borrow().len();
    print_elements(
        crate::Shared::as_ptr(a) as *const () as usize,
        "#(",
        ')',
        len,
        |i| a.borrow().get(i).cloned(),
    )
}

fn print_typed_array(a: &crate::Shared<crate::TypedArrayObj>) -> String {
    let open = if a.is_empty() {
        format!("#<typed-array:{}", a.elem)
    } else {
        format!("#<typed-array:{} ", a.elem)
    };
    print_elements(
        crate::Shared::as_ptr(a) as *const () as usize,
        &open,
        '>',
        a.len(),
        |i| a.get(i),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Environment;

    fn cons(car: LispVal, cdr: LispVal) -> LispVal {
        LispVal::cons(car, cdr)
    }

    fn symbol(s: &str, env: &mut Environment) -> LispVal {
        LispVal::Symbol(env.intern_symbol(s))
    }

    fn number(n: i64) -> LispVal {
        LispVal::Number(n)
    }

    #[test]
    fn test_print_nested_list() {
        let mut env = Environment::new();
        let list = cons(
            symbol("+", &mut env),
            cons(
                number(10),
                cons(
                    cons(
                        symbol("*", &mut env),
                        cons(number(5), cons(number(2), LispVal::Nil)),
                    ),
                    LispVal::Nil,
                ),
            ),
        );
        assert_eq!(print(&list), "(+ 10 (* 5 2))");
    }

    #[test]
    fn test_print_string() {
        let s = LispVal::string("hello world");
        assert_eq!(print(&s), "\"hello world\"");
    }

    #[test]
    fn test_print_dotted_list() {
        let mut env = Environment::new();
        let list = cons(symbol("a", &mut env), symbol("b", &mut env));
        assert_eq!(print(&list), "(a . b)");
    }

    #[test]
    fn test_print_complex_dotted_list() {
        let mut env = Environment::new();
        let list = cons(
            symbol("a", &mut env),
            cons(symbol("b", &mut env), symbol("c", &mut env)),
        );
        assert_eq!(print(&list), "(a b . c)");
    }

    #[test]
    fn test_print_nil() {
        assert_eq!(print(&LispVal::Nil), "()");
    }

    #[test]
    fn test_print_symbol_with_plist() {
        let env = Environment::new();
        let s = env.intern_symbol("a");
        s.borrow_mut()
            .plist
            .insert("key".to_string(), LispVal::string("value"));
        let lisp_val = LispVal::Symbol(s);
        // Symbols always print as just their name, regardless of plist
        assert_eq!(print(&lisp_val), "a");
    }
}

#[cfg(test)]
mod print_limited_tests {
    use super::*;
    use crate::environment::Environment;

    #[test]
    fn print_limited_matches_print_under_the_limit() {
        let env = Environment::new();
        let dotted = LispVal::cons(
            LispVal::Symbol(env.intern_symbol("a")),
            LispVal::Symbol(env.intern_symbol("b")),
        );
        let nested = LispVal::list(vec![
            LispVal::Symbol(env.intern_symbol("x")),
            LispVal::Number(1),
            LispVal::string("hi\n"),
            dotted,
            LispVal::Nil,
        ]);
        assert_eq!(print_limited(&nested, 1000), print(&nested));
        assert_eq!(print_limited(&nested, 1000), "(x 1 \"hi\\n\" (a . b) ())");
    }

    #[test]
    fn print_limited_stops_at_the_limit_on_shared_structure() {
        let env = Environment::new();
        let mut d = LispVal::Symbol(env.intern_symbol("x"));
        for _ in 0..25 {
            d = LispVal::cons(d.clone(), d);
        }
        let out = print_limited(&d, 60);
        assert_eq!(out.chars().count(), 61);
        assert!(out.starts_with("((((("), "{out}");
    }

    #[test]
    fn print_limited_accepts_usize_max() {
        let val = LispVal::list(vec![LispVal::Number(1), LispVal::string("hi")]);
        assert_eq!(print_limited(&val, usize::MAX), print(&val));
    }

    #[test]
    fn print_limited_marks_circular_arrays() {
        let env = Environment::new_with_builtins();
        let run = |code: &str| crate::eval_str(code, &env).unwrap();
        run("(setq a (array 2))");
        run("(store a 0 a)");
        run("(store a 1 a)");
        let a = run("a");
        assert_eq!(
            print_limited(&a, 100),
            "#(#<circular-array> #<circular-array>)"
        );
        // Siblings that repeat without a cycle still print in full.
        run("(setq b (array 1))");
        run("(store b 0 1)");
        let twice = LispVal::list(vec![run("b"), run("b")]);
        assert_eq!(print_limited(&twice, 100), "(#(1) #(1))");
    }

    /// A large limit costs time linear in the output. Before the running
    /// count, every piece rescanned the output (`chars().count()`) and
    /// every array level scanned the open-array path, so these prints were
    /// O(max_chars^2): ~10^11 steps for the string below.
    #[test]
    fn print_limited_is_linear_in_a_large_limit() {
        let long = LispVal::string("x".repeat(1_000_000));
        let out = print_limited(&long, 500_000);
        assert_eq!(out.chars().count(), 500_001);
        assert!(out.starts_with("\"xxx"), "{}", &out[..10]);

        let nums = LispVal::list((0..200_000).map(LispVal::Number));
        assert_eq!(print_limited(&nums, usize::MAX), print(&nums));

        // Arrays nested 20,000 deep: the circular-array check runs at every
        // level, so it has to be O(1) per level.
        let mut nested = LispVal::Nil;
        for _ in 0..20_000 {
            nested = LispVal::Array(crate::Shared::new(crate::SharedCell::new(vec![nested])));
        }
        let out = print_limited(&nested, usize::MAX);
        let expected = format!("{}(){}", "#(".repeat(20_000), ")".repeat(20_000));
        assert!(out == expected, "{}", &out[..10]);
        assert!(!out.contains("circular"));
        // Unwind the nesting iteratively so the drop does not recurse 20,000
        // frames deep on the test thread.
        while let LispVal::Array(a) = &nested {
            let inner = std::mem::replace(&mut a.borrow_mut()[0], LispVal::Nil);
            nested = inner;
        }
    }
}
