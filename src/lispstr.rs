//! The payload of [`LispVal::String`](crate::LispVal::String): an immutable
//! UTF-8 string plus one flag, computed once when the value is made, that says
//! whether every byte is ASCII (issue #818).
//!
//! Lisp indexes strings by *character*, but the text is UTF-8, so character
//! index `i` is not byte offset `i` once the string holds a multi-byte
//! character. Walking from the start on every access made `(char-at s i)`
//! O(n), so a loop over a long string was quadratic. [`LispStr`] keeps the
//! text and the ASCII flag; for an ASCII string every byte is one character,
//! so [`char_count`](LispStr::char_count), [`byte_of_char`](LispStr::byte_of_char)
//! and [`char_slice`](LispStr::char_slice) are O(1). For any other string they
//! walk the text exactly as before. The text never changes after the value
//! is made — there is no `&mut` access — so the flag cannot go stale.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;

/// An immutable UTF-8 string with a precomputed all-ASCII flag (#818).
///
/// Compares, hashes and prints as its text alone. Cloning is a `String` copy;
/// in a [`LispVal`](crate::LispVal) it sits behind a
/// [`Shared`](crate::Shared) handle, so cloning the value is a refcount bump
/// and identity (`eq`) stays pointer equality.
#[derive(Clone)]
pub struct LispStr {
    text: String,
    ascii: bool,
}

impl LispStr {
    /// Wrap `text`, computing the ASCII flag in one pass.
    pub fn new(text: String) -> Self {
        let ascii = text.is_ascii();
        LispStr { text, ascii }
    }

    /// Wrap `text` whose ASCII flag the caller knows, without reading it.
    pub(crate) fn with_ascii_flag(text: String, ascii: bool) -> Self {
        debug_assert_eq!(ascii, text.is_ascii());
        LispStr { text, ascii }
    }

    /// Whether every byte of the text is ASCII, so character index == byte
    /// offset and every character is one byte.
    pub fn is_ascii(&self) -> bool {
        self.ascii
    }

    /// The number of characters in the text. O(1) for an ASCII string.
    pub fn char_count(&self) -> usize {
        if self.ascii {
            self.text.len()
        } else {
            self.text.chars().count()
        }
    }

    /// The byte offset of character `i`; `i` equal to the character count
    /// gives the byte length. `None` when `i` is past the end. O(1) for an
    /// ASCII string.
    pub fn byte_of_char(&self, i: usize) -> Option<usize> {
        if self.ascii {
            (i <= self.text.len()).then_some(i)
        } else {
            match self.text.char_indices().nth(i) {
                Some((byte, _)) => Some(byte),
                None if i == self.text.chars().count() => Some(self.text.len()),
                None => None,
            }
        }
    }

    /// The characters `i..j` of the text, or `None` when `i > j` or either
    /// index is past the character count. O(1) for an ASCII string.
    pub fn char_slice(&self, i: usize, j: usize) -> Option<&str> {
        if i > j {
            return None;
        }
        if self.ascii {
            return self.text.get(i..j);
        }
        let tail = &self.text[self.byte_of_char(i)?..];
        let mut rest = tail.chars();
        for _ in i..j {
            rest.next()?;
        }
        Some(&tail[..tail.len() - rest.as_str().len()])
    }

    /// The text as a `&str`. Inherent, so that `payload.as_str()` keeps
    /// working now that the payload derefs to `str`, whose own `as_str` is
    /// unstable.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The text as an owned `String`, for callers that need one.
    pub fn into_string(self) -> String {
        self.text
    }
}

impl Deref for LispStr {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        &self.text
    }
}

impl AsRef<str> for LispStr {
    #[inline]
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl Borrow<str> for LispStr {
    #[inline]
    fn borrow(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for LispStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for LispStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.text, f)
    }
}

impl PartialEq for LispStr {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for LispStr {}

impl std::hash::Hash for LispStr {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl From<String> for LispStr {
    #[inline]
    fn from(text: String) -> Self {
        LispStr::new(text)
    }
}

impl From<&str> for LispStr {
    #[inline]
    fn from(text: &str) -> Self {
        LispStr::new(text.to_string())
    }
}
