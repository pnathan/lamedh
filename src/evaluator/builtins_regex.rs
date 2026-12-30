//! Regex kernel substrate (`lib/44-regex.lisp`).
//!
//! Every `REGEX-*` primitive here is a thin argument-parsing wrapper around
//! the `regex` crate, following the same "representation access is Rust,
//! policy is Lisp" split as the rest of the kernel (see `AGENTS.md`) --
//! `lib/44-regex.lisp` is expected to wrap these into the Lisp-facing
//! `REGEX` module names, predicates, and any higher-level convenience forms.
//!
//! **Representation.** A compiled pattern is an opaque host value,
//! [`CompiledRegex`], carried as `LispVal::Extension` (`LispVal::ext(...)`)
//! rather than a new `LispVal` variant -- matching regexes are pure,
//! deterministic computation over already-in-memory strings, so unlike
//! ports/network handles/TLS streams there is no host resource to model, no
//! open/close lifecycle, and therefore no need for a first-class kernel
//! representation or capability gate. Every primitive that takes a "regex"
//! argument accepts either a `CompiledRegex` extension or a plain pattern
//! string -- see [`coerce_regex`] -- so callers that only ever match a
//! pattern once don't need to call `REGEX-COMPILE*` first.
//!
//! **Positions are character indices, not byte offsets.** The `regex` crate
//! itself only knows about UTF-8 byte offsets; every primitive below
//! converts to/from character indices at the boundary (`byte_to_char_index`
//! / `char_index_to_byte`) so Lisp-level code never has to reason about
//! UTF-8 byte layout, matching how the rest of the kernel's string API
//! (`lib/30-text.lisp`, `STRING-LENGTH*`, `SUBSTRING*`, ...) is
//! character-indexed.
//!
//! **No capability gate.** Compiling and running a regex touches no host
//! resource (no filesystem, network, shell, or stdin), so -- unlike
//! `builtins_ports.rs`/`builtins_net.rs`/`builtins_tls.rs` -- nothing here
//! calls a `require_*` capability check.

use super::*;
use crate::LispValExtension;
use crate::lispstr::LispStr;
use std::hash::Hasher;

// ── Compiled-regex extension type ─────────────────────────────────────────

/// A compiled `regex::Regex`, wrapped as a [`crate::LispValExtension`] so it
/// can be carried as an opaque, printable `LispVal::Extension` value (see
/// this module's doc comment for why a new `LispVal` variant isn't
/// warranted).
#[derive(Debug)]
pub struct CompiledRegex {
    pub regex: regex::Regex,
}

impl LispValExtension for CompiledRegex {
    fn type_name(&self) -> &str {
        "REGEX"
    }

    fn display(&self) -> String {
        format!("#<REGEX {:?}>", self.regex.as_str())
    }

    // Identity equality: two compiled regexes are equal iff they were
    // compiled from the same source pattern (not e.g. by comparing the
    // compiled automaton), mirroring how ports/net-handles compare by name.
    fn eq_ext(&self, other: &dyn LispValExtension) -> bool {
        other
            .as_any()
            .downcast_ref::<CompiledRegex>()
            .is_some_and(|o| o.regex.as_str() == self.regex.as_str())
    }

    fn hash_ext(&self, state: &mut dyn Hasher) {
        // `Hash::hash` is generic over `H: Hasher` (so `Sized`), which a
        // `&mut dyn Hasher` trait object can't satisfy -- write the pattern
        // bytes directly via the (non-generic, dyn-compatible) `Hasher::write`.
        state.write(self.regex.as_str().as_bytes());
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ── re-or-string coercion ─────────────────────────────────────────────────

/// Either a borrowed, already-compiled [`regex::Regex`] (from a
/// `CompiledRegex` extension argument) or one freshly compiled from a
/// pattern string argument. [`coerce_regex`] returns this instead of `&Regex`
/// directly because the string case has nowhere else to own the freshly
/// compiled `Regex` for the duration of the call.
enum CoercedRegex<'a> {
    Borrowed(&'a regex::Regex),
    Owned(regex::Regex),
}

impl std::ops::Deref for CoercedRegex<'_> {
    type Target = regex::Regex;

    fn deref(&self) -> &regex::Regex {
        match self {
            CoercedRegex::Borrowed(re) => re,
            CoercedRegex::Owned(re) => re,
        }
    }
}

/// Accept either a compiled regex (`LispVal::Extension(CompiledRegex)`) or a
/// plain pattern string (`LispVal::String`), compiling the latter on the
/// fly. Every `REGEX-*` primitive that takes a "regex" argument goes through
/// this so `(regex-is-match* "^[0-9]+$" s)` and
/// `(regex-is-match* (regex-compile* "^[0-9]+$") s)` both work.
fn coerce_regex<'a>(v: &'a LispVal, who: &str) -> Result<CoercedRegex<'a>, LispError> {
    match v {
        LispVal::Extension(ext) => {
            let compiled = ext
                .as_any()
                .downcast_ref::<CompiledRegex>()
                .ok_or_else(|| {
                    crate::type_error(format!(
                        "{}: expected a compiled regex or a pattern string, got extension type {}",
                        who.to_uppercase(),
                        ext.type_name()
                    ))
                })?;
            Ok(CoercedRegex::Borrowed(&compiled.regex))
        }
        LispVal::String(s) => regex::Regex::new(s).map(CoercedRegex::Owned).map_err(|e| {
            LispError::Generic(format!(
                "{}: invalid regex pattern {s:?}: {e}",
                who.to_uppercase()
            ))
        }),
        other => Err(crate::type_error(format!(
            "{}: expected a compiled regex or a pattern string, got {}",
            who.to_uppercase(),
            err_val(other)
        ))),
    }
}

// ── Character-index <-> byte-offset conversion ────────────────────────────

/// Count the characters in `s` up to (but not including) byte offset
/// `byte_idx`. `byte_idx` must land on a UTF-8 char boundary -- true of
/// every offset this module feeds it, since they all come from `regex`
/// match boundaries or from [`char_index_to_byte`] itself. O(1) for an
/// ASCII string through the precomputed flag (#818).
fn byte_to_char_index(s: &LispStr, byte_idx: usize) -> i64 {
    if s.is_ascii() {
        byte_idx as i64
    } else {
        s[..byte_idx].chars().count() as i64
    }
}

/// The same count for a plain `&str` slice (a match's text or a mid-string
/// tail), where no `LispStr` flag is available.
fn byte_to_char_index_str(s: &str, byte_idx: usize) -> i64 {
    s[..byte_idx].chars().count() as i64
}

/// `s` with the first `limit` matches (all for 0) replaced by `template`.
///
/// Each replacement costs `B(template)`, and the caller pays for the result.
/// Neither is known before the search, so under a fuel budget the work stops as
/// soon as both together cost more than is left.
fn replace(re: &regex::Regex, s: &str, limit: usize, template: &str) -> Result<String, LispError> {
    let Some(left) = super::core::kernel_fuel_remaining() else {
        return Ok(re.replacen(s, limit, template).into_owned());
    };
    let each = template.len().div_ceil(32) as u64;
    let (mut templates, mut written) = (0u64, 0u64);
    let expand = |caps: &regex::Captures<'_>| {
        templates = templates.saturating_add(each);
        let mut out = String::new();
        if templates.saturating_add(written / 32) > left {
            return out;
        }
        let mut pieces = template_pieces(template);
        while templates.saturating_add(written / 32) <= left
            && let Some(piece) = pieces.next()
        {
            let before = out.len();
            caps.expand(piece, &mut out);
            written += (out.len() - before) as u64;
        }
        out
    };
    let result = re.replacen(s, limit, expand).into_owned();
    super::core::charge_kernel_fuel_n(templates)?;
    Ok(result)
}

/// A replacement template cut into pieces that hold at most one group
/// reference each, so that expanding them in turn expands the template.
fn template_pieces(template: &str) -> impl Iterator<Item = &str> {
    let mut rest = template;
    // Everything up to the last `}`: past it, no `${` is closed. Knowing that
    // keeps the scan for `}` from starting over at each one.
    let last_close = template.rfind('}');
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = if rest.starts_with("$$") {
            2
        } else if rest.starts_with("${") {
            let at = template.len() - rest.len();
            if last_close.is_some_and(|close| close > at) {
                rest.find('}').map_or(1, |close| close + 1)
            } else {
                1 // Unclosed, it is text.
            }
        } else {
            let from = usize::from(rest.starts_with('$'));
            rest[from..].find('$').map_or(rest.len(), |at| from + at)
        };
        let (piece, tail) = rest.split_at(end);
        rest = tail;
        Some(piece)
    })
}

/// The byte offset of character index `char_idx` in `s`, clamped to `s.len()`
/// when `char_idx` is at or past the end of the string. Used to turn a
/// caller-supplied `start-char` argument into a byte position to slice at.
/// O(1) for an ASCII string through [`LispStr::byte_of_char`] (#818).
fn char_index_to_byte(s: &LispStr, char_idx: usize) -> usize {
    s.byte_of_char(char_idx).unwrap_or(s.len())
}

// ── Argument helpers (mirrors builtins_net.rs / builtins_ports.rs) ────────

fn expect_lstr<'a>(args: &'a [LispVal], i: usize, who: &str) -> Result<&'a LispStr, LispError> {
    match args.get(i) {
        Some(LispVal::String(s)) => Ok(s),
        Some(other) => Err(crate::type_error(format!(
            "{}: expected a string, got {}",
            who.to_uppercase(),
            err_val(other)
        ))),
        None => Err(crate::argument_count_error(format!(
            "{who} requires a string argument"
        ))),
    }
}

fn expect_string(args: &[LispVal], i: usize, who: &str) -> Result<String, LispError> {
    match args.get(i) {
        Some(LispVal::String(s)) => Ok(s.to_string()),
        Some(other) => Err(crate::type_error(format!(
            "{}: expected a string, got {}",
            who.to_uppercase(),
            err_val(other)
        ))),
        None => Err(crate::argument_count_error(format!(
            "{who} requires a string argument"
        ))),
    }
}

/// `nil`/absent or a non-negative integer; used for `REGEX-FIND*`'s optional
/// `start-char` argument (character index to start searching from, default
/// 0).
fn optional_start_char(args: &[LispVal], i: usize, who: &str) -> Result<usize, LispError> {
    match args.get(i) {
        None | Some(LispVal::Nil) => Ok(0),
        Some(LispVal::Number(n)) if *n >= 0 => Ok(*n as usize),
        Some(other) => Err(crate::number_error(
            other,
            format!(
                "{}: expected a non-negative integer, got {}",
                who.to_uppercase(),
                err_val(other)
            ),
        )),
    }
}

/// `nil`/absent or a positive integer; used for `REGEX-SPLIT*`'s optional
/// `limit` argument. `nil`/absent means "no limit" (split on every match).
fn optional_limit(args: &[LispVal], i: usize, who: &str) -> Result<Option<usize>, LispError> {
    match args.get(i) {
        None | Some(LispVal::Nil) => Ok(None),
        Some(LispVal::Number(n)) if *n > 0 => Ok(Some(*n as usize)),
        Some(other) => Err(crate::number_error(
            other,
            format!(
                "{}: expected NIL or a positive integer, got {}",
                who.to_uppercase(),
                err_val(other)
            ),
        )),
    }
}

/// Build a `(text start end)` triple, the shape every match-returning
/// primitive below (`REGEX-FIND*`, `REGEX-FIND-ALL*`, `REGEX-CAPTURES*`,
/// `REGEX-CAPTURES-NAMED*`) uses for a single match. `start`/`end` are
/// character indices, not byte offsets -- see this module's doc comment.
fn match_triple(text: &str, start_char: i64, end_char: i64) -> LispVal {
    vec_to_list(vec![
        LispVal::string(text.to_string()),
        LispVal::Number(start_char),
        LispVal::Number(end_char),
    ])
}

#[inline(never)]
pub(super) fn apply_regex_op(
    op: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let t = || LispVal::Symbol(env.intern_symbol("T"));
    match op {
        BuiltinFunc::RegexCompile => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "regex-compile* requires exactly one argument: pattern".to_string(),
                ));
            }
            let pattern = expect_string(args, 0, "regex-compile*")?;
            let re = regex::Regex::new(&pattern).map_err(|e| {
                LispError::Generic(format!(
                    "REGEX-COMPILE*: invalid regex pattern {pattern:?}: {e}"
                ))
            })?;
            Ok(LispVal::ext(CompiledRegex { regex: re }))
        }
        BuiltinFunc::RegexP => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "regex-p* requires exactly one argument".to_string(),
                ));
            }
            Ok(match &args[0] {
                LispVal::Extension(ext)
                    if ext.as_any().downcast_ref::<CompiledRegex>().is_some() =>
                {
                    t()
                }
                _ => LispVal::Nil,
            })
        }
        BuiltinFunc::RegexPattern => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "regex-pattern* requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Extension(ext) => {
                    let compiled = ext.as_any().downcast_ref::<CompiledRegex>().ok_or_else(
                        || {
                            crate::type_error(format!(
                                "REGEX-PATTERN*: expected a compiled regex, got extension type {}",
                                ext.type_name()
                            ))
                        },
                    )?;
                    Ok(LispVal::string(compiled.regex.as_str().to_string()))
                }
                other => Err(crate::type_error(format!(
                    "REGEX-PATTERN*: expected a compiled regex, got {}",
                    err_val(other)
                ))),
            }
        }
        BuiltinFunc::RegexEscape => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "regex-escape* requires exactly one argument".to_string(),
                ));
            }
            let s = expect_string(args, 0, "regex-escape*")?;
            Ok(LispVal::string(regex::escape(&s)))
        }
        BuiltinFunc::RegexIsMatch => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "regex-is-match* requires exactly two arguments: re s".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-is-match*")?;
            let s = expect_string(args, 1, "regex-is-match*")?;
            Ok(if re.is_match(&s) { t() } else { LispVal::Nil })
        }
        BuiltinFunc::RegexFind => {
            if args.len() < 2 || args.len() > 3 {
                return Err(crate::argument_count_error(
                    "regex-find* requires two or three arguments: re s [start-char]".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-find*")?;
            let s = expect_lstr(args, 1, "regex-find*")?;
            let start_char = optional_start_char(args, 2, "regex-find*")?;
            // Search from the byte position of start-char with FIND_AT, not
            // on a slice of S: the regex still sees the text before the
            // start, so `^`, `\b` and `\B` keep their meaning relative to S.
            // Match offsets are already relative to the whole string.
            let byte_start = char_index_to_byte(s, start_char);
            match re.find_at(s, byte_start) {
                Some(m) => {
                    let text = m.as_str();
                    let start = byte_to_char_index(s, m.start());
                    let end = byte_to_char_index(s, m.end());
                    Ok(match_triple(text, start, end))
                }
                None => Ok(LispVal::Nil),
            }
        }
        BuiltinFunc::RegexFindAll => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "regex-find-all* requires exactly two arguments: re s".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-find-all*")?;
            let s = expect_lstr(args, 1, "regex-find-all*")?;
            // Matches come in order, so each one counts characters only from
            // the end of the one before. For an ASCII string a byte span is a
            // character span outright (#818).
            let (mut byte, mut chars) = (0, 0);
            let items: Vec<LispVal> = re
                .find_iter(s)
                .map(|m| {
                    let start = chars
                        + if s.is_ascii() {
                            (m.start() - byte) as i64
                        } else {
                            byte_to_char_index_str(&s[byte..], m.start() - byte)
                        };
                    let end = start
                        + if s.is_ascii() {
                            m.len() as i64
                        } else {
                            byte_to_char_index_str(m.as_str(), m.len())
                        };
                    (byte, chars) = (m.end(), end);
                    match_triple(m.as_str(), start, end)
                })
                .collect();
            Ok(vec_to_list(items))
        }
        BuiltinFunc::RegexCaptures => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "regex-captures* requires exactly two arguments: re s".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-captures*")?;
            let s = expect_lstr(args, 1, "regex-captures*")?;
            match re.captures(s) {
                Some(caps) => {
                    let mut items = Vec::with_capacity(caps.len());
                    for i in 0..caps.len() {
                        let item = match caps.get(i) {
                            Some(m) => {
                                let start = byte_to_char_index(s, m.start());
                                let end = byte_to_char_index(s, m.end());
                                match_triple(m.as_str(), start, end)
                            }
                            None => LispVal::Nil,
                        };
                        items.push(item);
                    }
                    Ok(vec_to_list(items))
                }
                None => Ok(LispVal::Nil),
            }
        }
        BuiltinFunc::RegexCapturesNamed => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "regex-captures-named* requires exactly two arguments: re s".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-captures-named*")?;
            let s = expect_lstr(args, 1, "regex-captures-named*")?;
            match re.captures(s) {
                Some(caps) => {
                    let mut items = Vec::new();
                    for name in re.capture_names().flatten() {
                        let value = match caps.name(name) {
                            Some(m) => {
                                let start = byte_to_char_index(s, m.start());
                                let end = byte_to_char_index(s, m.end());
                                match_triple(m.as_str(), start, end)
                            }
                            None => LispVal::Nil,
                        };
                        items.push(LispVal::cons(LispVal::string(name.to_string()), value));
                    }
                    Ok(vec_to_list(items))
                }
                None => Ok(LispVal::Nil),
            }
        }
        BuiltinFunc::RegexReplace => {
            if args.len() != 3 {
                return Err(crate::argument_count_error(
                    "regex-replace* requires exactly three arguments: re s replacement".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-replace*")?;
            let s = expect_string(args, 1, "regex-replace*")?;
            let template = expect_string(args, 2, "regex-replace*")?;
            Ok(LispVal::string(replace(&re, &s, 1, &template)?))
        }
        BuiltinFunc::RegexReplaceAll => {
            if args.len() != 3 {
                return Err(crate::argument_count_error(
                    "regex-replace-all* requires exactly three arguments: re s replacement"
                        .to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-replace-all*")?;
            let s = expect_string(args, 1, "regex-replace-all*")?;
            let template = expect_string(args, 2, "regex-replace-all*")?;
            Ok(LispVal::string(replace(&re, &s, 0, &template)?))
        }
        BuiltinFunc::RegexSplit => {
            if args.len() < 2 || args.len() > 3 {
                return Err(crate::argument_count_error(
                    "regex-split* requires two or three arguments: re s [limit]".to_string(),
                ));
            }
            let re = coerce_regex(&args[0], "regex-split*")?;
            let s = expect_string(args, 1, "regex-split*")?;
            let limit = optional_limit(args, 2, "regex-split*")?;
            let parts: Vec<LispVal> = match limit {
                Some(n) => re
                    .splitn(&s, n)
                    .map(|p| LispVal::string(p.to_string()))
                    .collect(),
                None => re
                    .split(&s)
                    .map(|p| LispVal::string(p.to_string()))
                    .collect(),
            };
            Ok(vec_to_list(parts))
        }
        _ => Err(LispError::Generic("Not a regex operation".to_string())),
    }
}
