//! Fallible writes to the process's stdout (issue #767). `print!` panics when
//! the reader of a pipe goes away; these return a Lisp error instead, so an
//! embedder's `handler-case` can trap it.

use crate::LispError;
use std::io::{self, Write};
use std::sync::OnceLock;

/// The OS's wording for the first broken pipe seen on stdout.
static BROKEN_PIPE: OnceLock<String> = OnceLock::new();

/// Record `e` if it says stdout's reader is gone.
pub(crate) fn note(e: &io::Error) {
    if e.kind() == io::ErrorKind::BrokenPipe {
        let _ = BROKEN_PIPE.set(e.to_string());
    }
}

fn lisp_error(e: io::Error) -> LispError {
    note(&e);
    LispError::Generic(format!("cannot write to standard output: {e}"))
}

pub(crate) fn write(args: std::fmt::Arguments<'_>) -> Result<(), LispError> {
    io::stdout().write_fmt(args).map_err(lisp_error)
}

pub(crate) fn flush() -> Result<(), LispError> {
    io::stdout().flush().map_err(lisp_error)
}

/// True if `err` reports that stdout's pipe was closed by its reader. A driver
/// can use this to end quietly, as Unix filters do.
pub fn is_stdout_broken_pipe(err: &LispError) -> bool {
    BROKEN_PIPE
        .get()
        .is_some_and(|text| err.to_string().contains(text.as_str()))
}
