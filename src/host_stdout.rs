//! Fallible writes to the process's stdout (issue #767). `print!` panics when
//! the reader of a pipe goes away; these return a Lisp error instead, so an
//! embedder's `handler-case` can trap it.

use crate::LispError;
use std::io::{self, Write};
use std::sync::OnceLock;

const FAILED: &str = "cannot write to standard output";

/// The message of the first broken pipe seen on stdout.
static BROKEN_PIPE: OnceLock<String> = OnceLock::new();

/// Name stdout in `e`, and record it if it says the reader is gone.
pub(crate) fn wrap(e: io::Error) -> io::Error {
    let kind = e.kind();
    let text = format!("{FAILED}: {e}");
    if kind == io::ErrorKind::BrokenPipe {
        let _ = BROKEN_PIPE.set(text.clone());
    }
    io::Error::new(kind, text)
}

fn lisp_error(e: io::Error) -> LispError {
    LispError::Generic(wrap(e).to_string())
}

pub(crate) fn write(args: std::fmt::Arguments<'_>) -> Result<(), LispError> {
    io::stdout().write_fmt(args).map_err(lisp_error)
}

pub(crate) fn flush() -> Result<(), LispError> {
    io::stdout().flush().map_err(lisp_error)
}

/// Write a diagnostic line to stderr. Unlike `eprintln!`, a closed stderr
/// (`2>&1 | head`) is not a panic; there is nowhere left to report it.
pub(crate) fn warn(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr(), "{args}");
}

/// True if `err` reports that stdout's pipe was closed by its reader. A driver
/// can use this to end quietly, as Unix filters do.
pub fn is_stdout_broken_pipe(err: &LispError) -> bool {
    BROKEN_PIPE
        .get()
        .is_some_and(|text| err.to_string().contains(text.as_str()))
}
