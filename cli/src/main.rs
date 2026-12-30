//! Command-line interface and interactive REPL for the Lamedh Lisp interpreter.
//!
//! # Crate: `lamedh-cli`  (binary name: `lamedh`)
//!
//! This is the thin driver crate that wires the [`lamedh`] library to a
//! terminal.  It is intentionally minimal: all interpreter logic lives in the
//! library crate; this crate only adds argument parsing ([`clap`]) and
//! line-editing ([`rustyline`]).
//!
//! ## Usage
//!
//! ```text
//! # Start the interactive REPL
//! lamedh
//!
//! # Run a script (shebang lines are supported); extra args land in *ARGV*
//! lamedh script.lisp arg1 arg2
//!
//! # Load one or more files before the REPL (or before -s)
//! lamedh -i prelude.lisp -i src/
//!
//! # Evaluate a single s-expression and print the result, then exit
//! lamedh -s "(+ 1 2 3)"
//! ```
//!
//! ## Startup sequence
//!
//! 1. The Prelude is loaded, the standard startup
//!    ([`lamedh::environment::Environment::with_prelude`]); `--library` adds
//!    to it and `--naked` takes it away.
//! 2. `*ARGV*` is bound to any arguments following the script path (or `()`).
//! 3. Each `-i path` argument is processed in order.  Directories are expanded
//!    to all `*.lisp` files sorted by name; files are loaded directly.
//! 4. If a positional script path was supplied, it is loaded and the process
//!    exits.  If `-s expr` was supplied, `expr` is evaluated and printed, then
//!    the process exits.  In these batch modes any load error exits with
//!    status 1 (issue #239).
//! 5. Otherwise the REPL loop starts, using rustyline for history and
//!    line-editing.  History persists across sessions in `~/.lamedh_history`
//!    (loaded on startup, and saved after each accepted entry so it survives
//!    `(exit)` — which exits the process from inside the evaluator — as well
//!    as Ctrl-D), and Tab completes on the names of every symbol currently
//!    interned in the environment (builtins, stdlib functions, and user
//!    definitions).  Incomplete input (unclosed parens/strings) prompts for
//!    continuation lines; Ctrl-C cancels the current input; exit with Ctrl-D
//!    or `(exit)`.
//!
//! ## Cargo manifest
//!
//! ```toml
//! [package]
//! name    = "lamedh-cli"
//! version = "0.1.2"
//! edition = "2024"
//!
//! [[bin]]
//! name = "lamedh"
//! path = "src/main.rs"
//!
//! [dependencies]
//! lamedh    = { path = "..", default-features = false }
//! rustyline = "14.0.0"
//! clap      = { version = "4.5.4", features = ["derive"] }
//! dirs      = "6"
//!
//! [features]
//! default = ["jit"]
//! jit = ["lamedh/jit"]
//! ```

use clap::Parser;
use lamedh::check;
use lamedh::{
    Shared, environment::Environment, eval_all, formatter, load_directory, load_file, printer,
    test_runner,
};
use rustyline::completion::{Completer, Pair};
use rustyline::error::ReadlineError;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::validate::Validator;
use rustyline::{Context, Helper};
use std::fs;

/// `eprintln!` that does not panic when stderr's reader has gone.
macro_rules! errln {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

/// `println!` that does not panic when stdout's reader has gone (issue #767).
macro_rules! outln {
    ($($arg:tt)*) => {{
        use std::io::Write;
        if let Err(e) = writeln!(std::io::stdout(), $($arg)*) {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                std::process::exit(EXIT_BROKEN_PIPE);
            }
            panic!("failed printing to stdout: {e}");
        }
    }};
}

mod mcp;

/// Arm this thread's kernel fuel budget for the next top-level execution unit,
/// or disarm it. Reuses the existing `WITH-FUEL` kernel counter (issue #284):
/// every trampoline step charges one unit and exhaustion raises a catchable
/// `fuel exhausted` error. Called before each script run / `-s` expression /
/// REPL line when `--fuel` is set. A metered unit runs no compiled code:
/// a compiled function runs its Lisp source, so that every step counts.
fn arm_fuel(fuel: Option<u64>) {
    lamedh::evaluator::set_kernel_fuel(fuel);
}

/// A character that ends a Lisp token: whitespace or a reader special char.
/// Used both to find the token under the cursor and to reject symbol names
/// that could not be re-typed as a single token.
fn is_token_delimiter(c: char) -> bool {
    c.is_whitespace() || "()'\"`,;".contains(c)
}

/// Byte offset where the token under `pos` begins: scan back from `pos` for a
/// delimiter and start just after it (or at 0). `pos` is a rustyline cursor
/// byte offset, always on a char boundary, so the slicing here never panics.
fn token_start(line: &str, pos: usize) -> usize {
    line[..pos]
        .rfind(is_token_delimiter)
        .map(|i| i + 1)
        .unwrap_or(0)
}

/// Completion candidates (lowercased, ready to insert) for `prefix` against the
/// interned symbol `names`. Symbols are interned uppercase and the reader
/// upcases on read, so we match case-insensitively and display lowercase.
///
/// Names that embed a delimiter — e.g. a symbol made via `(intern "a b")` — are
/// dropped: inserting one would split the edit line into several tokens instead
/// of completing a single identifier.
fn symbol_completions(names: Vec<String>, prefix: &str) -> Vec<String> {
    let upper_prefix = prefix.to_uppercase();
    let mut out: Vec<String> = names
        .into_iter()
        .filter(|name| name.starts_with(&upper_prefix))
        .filter(|name| !name.chars().any(is_token_delimiter))
        .map(|name| name.to_lowercase())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `rustyline` line-editor helper providing tab-completion over every symbol
/// currently interned in the interpreter's global symbol table (builtins,
/// stdlib functions, and anything the user has defined at the REPL).
///
/// Hinting/highlighting/validation are left at their default (no-op)
/// implementations; only completion is customized.
struct LispHelper {
    env: Shared<Environment>,
}

impl Helper for LispHelper {}
impl Hinter for LispHelper {
    type Hint = String;
}
impl Highlighter for LispHelper {}
impl Validator for LispHelper {}

impl Completer for LispHelper {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let start = token_start(line, pos);
        let prefix = &line[start..pos];
        if prefix.is_empty() {
            return Ok((pos, vec![]));
        }
        let matches: Vec<Pair> = symbol_completions(self.env.all_symbol_names(), prefix)
            .into_iter()
            .map(|display| Pair {
                display: display.clone(),
                replacement: display,
            })
            .collect();
        Ok((start, matches))
    }
}

/// Command-line arguments for the `lamedh` binary.
///
/// Parsed by [`clap`] via the `#[derive(Parser)]` macro.
#[derive(Parser, Debug)]
// `name` is the binary the user typed: without it clap takes the crate name
// and `--version` printed `lamedh-cli 0.5.0` (issue #823).
#[command(name = "lamedh", author, version, about, long_about = None)]
struct Args {
    /// Load a file or directory of `.lisp` files before entering the REPL (or
    /// before `-s`).  May be specified multiple times; each path is processed
    /// in order.  Directories are expanded to all `*.lisp` files sorted by
    /// filename — numeric prefixes (`00-`, `01-`, …) control load order.
    #[arg(short = 'i', long = "load", alias = "i", value_name = "PATH", action = clap::ArgAction::Append)]
    i: Vec<String>,

    /// Evaluate one or more s-expressions and print the results, then exit.
    /// Mutually exclusive with the interactive REPL: if `-s` is present the
    /// REPL is not started.
    /// Repeatable: each -s string is evaluated in order, in one shared
    /// environment.
    #[arg(short = 's', long = "eval", alias = "s", value_name = "EXPR", action = clap::ArgAction::Append)]
    s: Vec<String>,

    /// Grant a sandbox capability to the interpreter.  May be specified
    /// multiple times.  Known capabilities: READ-FS, CREATE-FS, TEMP-FS,
    /// SHELL, IO, NET-DNS, NET-CONNECT, NET-LISTEN, OS-ENV, OS-ENV-WRITE,
    /// OS-PROCESS, OS-SIGNAL.  Capability names are case-insensitive.
    ///
    /// By default all capabilities are enabled.  Use `--sandbox` to start
    /// with none, then grant individual ones with `-c`.
    ///
    /// Example: `lamedh --sandbox --capability READ-FS --capability SHELL`
    #[arg(long = "capability", short = 'c', action = clap::ArgAction::Append)]
    capabilities: Vec<String>,

    /// Start with all capabilities disabled (sandboxed).  Individual
    /// capabilities can still be granted with `--capability`.
    #[arg(long)]
    sandbox: bool,

    /// Start with no Lisp library at all: only the builtins and special
    /// forms (no `defun`, no `require`). Fastest startup.
    #[arg(long, conflicts_with = "prelude")]
    naked: bool,

    /// Start with only the Prelude (`defun`, lists, strings, math, control,
    /// conditions, format, CL compatibility, `require`). This is the default;
    /// the flag is kept for existing scripts.
    #[arg(long)]
    prelude: bool,

    /// Load the named library (e.g. `json`, `http`, `match`) and its
    /// dependencies before the script, `-s` or REPL runs. Repeatable. The
    /// default world is the Prelude; libraries load only when named here or by
    /// `(require 'name)`. `--library all` gives the whole standard library.
    #[arg(long = "library", short = 'l', value_name = "NAME", action = clap::ArgAction::Append)]
    libraries: Vec<String>,

    /// Statically check the given file(s) without executing them: report
    /// parse errors, unbound function calls (with did-you-mean / CL-ism
    /// guidance), and provable arity mismatches.  Exit 0 if clean, 1 if there
    /// are warnings, 2 if a file failed to parse or read.  The files to check
    /// are the positional arguments; `--check` with no files is an error.
    #[arg(long)]
    check: bool,

    /// Output format for `--check`/`--test` diagnostics: `human` (default)
    /// writes plain text; `sexpr` writes one readable s-expression per
    /// finding/failing test (see docs/check.md and docs/testing-cli.md for
    /// the schemas).
    #[arg(long = "error-format", value_name = "FORMAT", default_value = "human")]
    error_format: String,

    /// Rewrite the given file(s) in place to canonical form and print one
    /// line per file that changed. Exit 2 if a file cannot be read or
    /// parsed. The files to format are the positional arguments.
    #[arg(long)]
    fmt: bool,

    /// Like `--fmt` but writes nothing: prints one line per file that would
    /// change and exits 1 if any would, 0 if every file is already
    /// canonical. Exit 2 if a file cannot be read or parsed.
    #[arg(long = "fmt-check")]
    fmt_check: bool,

    /// Run every test registered (via `deftest`) by loading the given
    /// file(s)/directories, then report pass/fail. Directories load sorted
    /// `*.lisp` files, same rule as `-i`. Prints one line per failing test,
    /// then a `test result: N passed; M failed` summary line. Exit 0 if
    /// every test passed, 1 if any failed, 2 on a load/parse failure. The
    /// files to test are the positional arguments; `--test` with no files
    /// is an error.
    #[arg(long)]
    test: bool,

    /// Run as a Model Context Protocol (MCP) server over stdio: read
    /// newline-delimited JSON-RPC 2.0 requests on stdin and write responses on
    /// stdout, driving one persistent interpreter environment. Unlike the
    /// interactive CLI, `--mcp` starts fully sandboxed (all capabilities OFF)
    /// because it evaluates untrusted, agent-generated code; grant specific
    /// capabilities with `--capability`. See docs/mcp.md.
    #[arg(long)]
    mcp: bool,

    /// Per-execution step budget (kernel fuel): a backstop so runaway code
    /// terminates with a `fuel exhausted` error instead of hanging. Applies
    /// per top-level execution unit — a script run, each `-s` expression, or
    /// each REPL line. In `--mcp` mode it applies per tool call and defaults
    /// to a generous 100000000 even without this flag. Arming fuel disables
    /// the native JIT for that unit (see docs).
    #[arg(long, value_name = "N")]
    fuel: Option<u64>,

    /// Maximum interpreted recursion depth, in nested eval frames (default
    /// 10000). Deep non-tail recursion past it is a recoverable `recursion
    /// limit exceeded` error. It is also the ceiling for Lisp's
    /// `(set-eval-depth-limit! n)`. The interpreter runs on a 512 MiB stack;
    /// a limit far above the default can exhaust it and abort the process.
    /// Compiled (JIT) code has its own non-tail call limit (see docs).
    #[arg(long = "max-depth", value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    max_depth: Option<u64>,

    /// Script file to run, followed by arguments for the script.  The
    /// arguments are exposed to Lisp as the list *ARGV* (strings).  The
    /// process exits after the script finishes; use (exit n) to set the
    /// exit code.  A leading `#!` line in the script is ignored.
    #[arg(
        value_name = "SCRIPT [ARGS]...",
        trailing_var_arg = true,
        allow_hyphen_values = false
    )]
    script: Vec<String>,
}

/// The CLI's global allocator (see the `mimalloc` dependency note in
/// `cli/Cargo.toml`). Library embedders are unaffected.
#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let args = Args::parse();
    // The tree-walking interpreter uses large stack frames; run it on a big
    // stack so reasonable recursion depths work, while the depth guard (#61)
    // turns runaway recursion into a recoverable error instead of an abort.
    lamedh::with_large_stack(move || run(args));
}

/// The status a shell reports for a filter killed by SIGPIPE.
const EXIT_BROKEN_PIPE: i32 = 141;

/// Report an error that ends the run. A closed stdout (`lamedh ... | head`)
/// is how a pipeline says "enough", so that one ends quietly (issue #767).
fn exit_quietly_on_broken_pipe(e: &lamedh::LispError) {
    if lamedh::is_stdout_broken_pipe(e) {
        std::process::exit(EXIT_BROKEN_PIPE);
    }
}

/// Load one `-i` path (file or directory).  Returns `false` on any error.
fn load_path(path: &str, env: &Shared<Environment>) -> bool {
    let metadata = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            errln!(
                "error: cannot load {path}: {}",
                e.to_string().to_lowercase()
            );
            return false;
        }
    };
    // Load errors already name the file (and line/column), so print them
    // without an extra prefix.
    if metadata.is_dir() {
        if let Err(e) = load_directory(path, env) {
            exit_quietly_on_broken_pipe(&e);
            errln!("{e}");
            return false;
        }
    } else if metadata.is_file()
        && let Err(e) = load_file(path, env)
    {
        exit_quietly_on_broken_pipe(&e);
        errln!("{e}");
        return false;
    }
    true
}

/// End a batch run without dropping the interpreter world. The process is
/// about to exit and the OS reclaims the memory; walking and freeing every
/// cons, symbol and closure first cost ~26M instructions (~5 ms, 3.4% of a
/// full-stdlib boot) for nothing. No `Drop` in the world has an effect
/// outside the process that exit would not have anyway: files and sockets
/// are unbuffered `std` handles the OS closes, and `ChildObj`'s drop only
/// reaps an already-exited child, which exit makes moot. `(exit n)` already
/// skipped teardown the same way, via `std::process::exit`.
fn skip_teardown(env: Shared<Environment>) {
    std::mem::forget(env);
}

/// Warn when evaluation newly set the OVERFLOW condition flag (issue #244):
/// wrapping integer arithmetic is silent at the value level, so surface the
/// transition once at the top level where a human (or agent) can see it.
fn warn_on_overflow(env: &Environment, had_overflow: bool) {
    if !had_overflow && env.flag_set("OVERFLOW") {
        errln!(
            "warning: integer overflow — a result wrapped around or an integer \
             literal exceeded i64 and read as a float (check (flag-set-p 'overflow); reset with (clear-flag 'overflow))"
        );
    }
}

/// The capability names granted by default (everything). Shared by every
/// mode that builds a "developer tool, not a sandbox" environment: plain
/// batch/REPL mode and `--test` (script-mode semantics, since a test file is
/// just another script). `--sandbox` reverts to none of these; `-c` then
/// grants individual ones back on top.
const DEFAULT_CAPABILITIES: &[&str] = &[
    "READ-FS",
    "CREATE-FS",
    "TEMP-FS",
    "SHELL",
    "IO",
    "NET-DNS",
    "NET-CONNECT",
    "NET-LISTEN",
    "OS-ENV",
    "OS-ENV-WRITE",
    "OS-PROCESS",
    "OS-SIGNAL",
];

/// Reject unknown `-c/--capability` names before any mode evaluates
/// anything (issue #822): a typo must not silently yield a different
/// sandbox from the one requested. Exits 2 naming the bad flag, listing
/// the known capabilities, and suggesting the nearest one.
fn validate_capabilities(args: &Args) {
    for cap in &args.capabilities {
        let upper = cap.to_uppercase();
        if DEFAULT_CAPABILITIES.contains(&upper.as_str()) {
            continue;
        }
        let nearest = DEFAULT_CAPABILITIES
            .iter()
            .min_by_key(|known| levenshtein(&upper, known))
            .copied()
            .unwrap_or("");
        errln!(
            "error: unknown capability {cap:?} (did you mean {nearest}?); \
             known capabilities: {}",
            DEFAULT_CAPABILITIES.join(", ")
        );
        std::process::exit(2);
    }
}

/// Levenshtein edit distance, for the nearest-capability suggestion.
fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Grant `args`' capabilities to `env`: every [`DEFAULT_CAPABILITIES`] unless
/// `--sandbox` was passed, then any explicit `-c/--capability` flags on top.
fn grant_capabilities(args: &Args, env: &Shared<Environment>) {
    if !args.sandbox {
        for cap in DEFAULT_CAPABILITIES {
            env.enable_feature(cap);
        }
    }
    for cap in &args.capabilities {
        env.enable_feature(&cap.to_uppercase());
    }
}

/// Quote a Rust string as a Lisp string literal (escaping `"` and `\`).
/// Mirrors `check::sexpr_string` for `--test --error-format=sexpr` output.
fn sexpr_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `--fmt` / `--fmt-check`: rewrite (or report on) each file's canonical
/// form. Never returns.
fn run_fmt(args: &Args, check_only: bool) -> ! {
    use std::io::Write;
    let flag = if check_only { "--fmt-check" } else { "--fmt" };
    if args.script.is_empty() {
        errln!("error: {flag} requires one or more files");
        std::process::exit(2);
    }
    // A minimal kernel is enough: formatting only needs the reader (to
    // confirm the file parses, and to intern symbols along the way), never
    // evaluation.
    let env = Environment::new_with_builtins();
    let mut changed = false;
    let mut hard_error = false;
    for path in &args.script {
        let src = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                errln!("{path}: cannot read file: {e}");
                hard_error = true;
                continue;
            }
        };
        if let Err(e) = lamedh::reader::read_all(&src, &env) {
            errln!("{path}: {e}");
            hard_error = true;
            continue;
        }
        let formatted = formatter::format_source(&src);
        if formatted == src {
            continue;
        }
        changed = true;
        if !check_only && let Err(e) = fs::write(path, &formatted) {
            errln!("{path}: cannot write file: {e}");
            hard_error = true;
            continue;
        }
        let _ = writeln!(std::io::stdout(), "{path}");
    }
    if hard_error {
        std::process::exit(2);
    }
    std::process::exit(if check_only && changed { 1 } else { 0 });
}

/// The startup world: the Prelude, the standard startup (KERNEL.md, "Standard
/// startup"), or `--naked` for less, plus each `--library` (`all` = the whole standard library, loaded in
/// its canonical order). Uses the `_fresh` constructors: the CLI builds
/// exactly one environment per process, so the per-thread prototype cache
/// would only add a fork pass. Exits with status 2 if a library cannot load.
fn boot_environment(args: &Args) -> Shared<Environment> {
    let all = args.libraries.iter().any(|l| l.eq_ignore_ascii_case("all"));
    let only_prelude = args
        .libraries
        .iter()
        .all(|l| l.eq_ignore_ascii_case("prelude"));
    if args.naked && !only_prelude {
        errln!("error: --library needs require, which --naked does not load");
        std::process::exit(2);
    }
    let env = if args.naked {
        Environment::naked()
    } else if all {
        Environment::with_stdlib_fresh()
    } else {
        Environment::with_prelude_fresh()
    };
    for library in args
        .libraries
        .iter()
        .filter(|l| !l.eq_ignore_ascii_case("all"))
    {
        if let Err(e) = lamedh::require_module(library, &env) {
            // LispError's Display already carries an "Error: " prefix; strip
            // it so the CLI message has exactly one.
            let msg = e.to_string();
            let msg = msg.strip_prefix("Error: ").unwrap_or(&msg);
            errln!("error: --library {library}: {msg}");
            std::process::exit(2);
        }
    }
    env
}

/// `--test`: load the given files/directories, run every registered test,
/// and report pass/fail. Never returns.
fn run_test(args: &Args) -> ! {
    let sexpr = match args.error_format.as_str() {
        "human" => false,
        "sexpr" => true,
        other => {
            errln!("error: unknown --error-format '{other}' (expected 'human' or 'sexpr')");
            std::process::exit(2);
        }
    };
    if args.script.is_empty() {
        errln!("error: --test requires one or more files or directories");
        std::process::exit(2);
    }

    // Script-mode semantics: the same startup world as batch script/-s mode,
    // with every capability on (a test file is just another script), plus
    // the testing library `--test` runs (DEFTEST, the assertions).
    let env = boot_environment(args);
    if !args.naked
        && let Err(e) = lamedh::require_module("testing", &env)
    {
        errln!("error: --test could not load the testing library: {e}");
        std::process::exit(2);
    }
    grant_capabilities(args, &env);

    for path in &args.script {
        if !load_path(path, &env) {
            std::process::exit(2);
        }
    }

    let outcomes = match test_runner::run_registered_tests(&env) {
        Ok(o) => o,
        Err(e) => {
            errln!("{}", lamedh::format_error_with_backtrace(&e, &env));
            std::process::exit(2);
        }
    };

    let failed = outcomes.iter().filter(|o| !o.passed).count();
    for o in outcomes.iter().filter(|o| !o.passed) {
        let message = o.message.as_deref().unwrap_or("");
        if sexpr {
            outln!(
                "((test . {}) (status . fail) (message . {}))",
                sexpr_string(&o.name),
                sexpr_string(message),
            );
        } else {
            outln!("FAIL {}: {}", o.name, message);
        }
    }
    let passed = outcomes.len() - failed;
    outln!("test result: {passed} passed; {failed} failed");
    std::process::exit(if failed == 0 { 0 } else { 1 });
}

/// Static-check mode (`--check`): verify files without executing them, print
/// diagnostics in the requested format, and exit with the check exit code.
/// Never returns.
fn run_check(args: &Args) -> ! {
    let sexpr = match args.error_format.as_str() {
        "human" => false,
        "sexpr" => true,
        other => {
            errln!("error: unknown --error-format '{other}' (expected 'human' or 'sexpr')");
            std::process::exit(2);
        }
    };
    if args.script.is_empty() {
        errln!("error: --check requires one or more files to check");
        std::process::exit(2);
    }
    // Check against the world the files run in: the Prelude (or --naked) plus each --library, and the libraries the files REQUIRE.
    let env = boot_environment(args);
    let findings = check::check_paths_in(&env, &args.script);
    for f in &findings {
        if sexpr {
            outln!("{}", f.to_sexpr());
        } else {
            outln!("{}", f.to_human());
        }
    }
    std::process::exit(check::exit_code(&findings));
}

fn run(args: Args) {
    // Before any mode evaluates anything: an unknown capability name is a
    // usage error in plain, --test and --mcp modes alike (issue #822).
    validate_capabilities(&args);

    // Before any mode builds an environment: the depth limit is per-thread,
    // and this is the interpreter thread (issue #520).
    if let Some(n) = args.max_depth {
        lamedh::set_eval_depth_limit(n as usize);
    }

    // Static-check, format, and test modes short-circuit everything else:
    // none of them load -i files or start a REPL, and each builds its own
    // environment sized to what it actually needs.
    if args.check {
        run_check(&args);
    }
    if args.fmt || args.fmt_check {
        run_fmt(&args, args.fmt_check);
    }
    if args.test {
        run_test(&args);
    }

    // MCP server mode: one persistent, sandboxed-by-default environment driven
    // over stdio. Handles its own capability grants and per-call fuel; never
    // returns (it runs its own read/dispatch loop until stdin closes).
    if args.mcp {
        mcp::run_mcp(&args);
    }

    // Use the embedded stdlib so the interpreter is self-contained. A lib/
    // directory on disk can still override or extend it via -i.
    //
    // The `_fresh` variant: the CLI builds exactly one environment per
    // process, so `with_stdlib()`'s per-thread prototype cache would only
    // add a fork pass and retain a second copy of the world for the life of
    // the process. The result is identical either way.
    let env = boot_environment(&args);

    // By default every capability is on — the CLI is a developer tool, not
    // a sandbox.  `--sandbox` reverts to all-off, and `-c` can then grant
    // individual ones back.
    grant_capabilities(&args, &env);

    // Split the positional args into the script path and its arguments, and
    // expose the latter as *ARGV* (a list of strings; () when absent).
    let script = args.script.first().cloned();
    let argv = lamedh::LispVal::list(args.script.iter().skip(1).map(String::as_str));
    env.set("*ARGV*".to_string(), argv);

    // Batch mode (a script path or -s): a failed -i load is fatal (issue
    // #239) so CI and agent pipelines can trust the exit code.  In REPL mode
    // a failed load is reported but the session still starts.
    let batch = script.is_some() || !args.s.is_empty();

    // Load files from -i flag
    for path in &args.i {
        if !load_path(path, &env) && batch {
            std::process::exit(1);
        }
    }

    // Run a positional script file, then exit. The whole script run is one
    // execution unit, so arm the fuel budget once around the load (issue #284).
    if let Some(script_path) = script {
        arm_fuel(args.fuel);
        let had_overflow = env.flag_set("OVERFLOW");
        if let Err(e) = load_file(&script_path, &env) {
            exit_quietly_on_broken_pipe(&e);
            errln!("{}", lamedh::format_error_with_backtrace(&e, &env));
            std::process::exit(1);
        }
        warn_on_overflow(&env, had_overflow);
        skip_teardown(env);
        return;
    }

    // Execute s-expression(s) from -s flags (repeatable, shared env).
    if !args.s.is_empty() {
        for sexp in &args.s {
            // Each -s expression is its own execution unit: re-arm fuel so a
            // budget is not shared across them.
            arm_fuel(args.fuel);
            let had_overflow = env.flag_set("OVERFLOW");
            match eval_all(sexp, &env) {
                Ok(results) => {
                    for r in results {
                        outln!("{}", printer::print(&r));
                    }
                    warn_on_overflow(&env, had_overflow);
                }
                Err(e) => {
                    exit_quietly_on_broken_pipe(&e);
                    errln!("{}", lamedh::format_error_with_backtrace(&e, &env));
                    std::process::exit(1);
                }
            }
        }
        skip_teardown(env);
        return;
    }

    // If no script and no -s flag, start REPL. Configure history (persisted
    // across sessions to ~/.lamedh_history) and tab-completion over every
    // symbol currently interned in the environment.
    let config = match rustyline::Config::builder().max_history_size(1000) {
        Ok(builder) => builder.build(),
        Err(e) => {
            errln!("Failed to configure line editor: {e}");
            std::process::exit(1);
        }
    };
    let mut rl = match rustyline::Editor::with_config(config) {
        Ok(editor) => editor,
        Err(e) => {
            errln!("Failed to initialize line editor: {e}");
            std::process::exit(1);
        }
    };
    rl.set_helper(Some(LispHelper { env: env.clone() }));

    let history_path = dirs::home_dir().map(|p| p.join(".lamedh_history"));
    if let Some(ref path) = history_path {
        let _ = rl.load_history(path);
    }

    outln!("Lamedh (ל) {} — Lisp 1.5", env!("CARGO_PKG_VERSION"));
    outln!("Type (help) for help (it loads the help library on first use)");
    outln!("Press Ctrl+D or type (exit) to quit; Ctrl+C cancels the current input");

    // Multi-line input: lines accumulate in `buffer` until the form is
    // complete (balanced parens / closed strings), then the whole buffer is
    // evaluated (issue #240).  eval_all, not eval_str, so several forms on
    // one line all run — matching -s.
    let mut buffer = String::new();
    loop {
        let prompt = if buffer.is_empty() {
            "(ל)> ".to_string()
        } else {
            " ...> ".to_string()
        };
        match rl.readline(&prompt) {
            Ok(line) => {
                if buffer.is_empty() && line.trim().is_empty() {
                    continue;
                }
                if !buffer.is_empty() {
                    buffer.push('\n');
                }
                buffer.push_str(&line);
                if lamedh::reader::is_incomplete(&buffer) {
                    continue;
                }
                let input = std::mem::take(&mut buffer);
                let _ = rl.add_history_entry(input.as_str());
                // Persist eagerly, before evaluating: `(exit)` calls
                // `std::process::exit` from inside the evaluator and never
                // returns to the post-loop save, so a deferred-only save would
                // silently drop the whole session's history. Saving here also
                // survives a crash or non-local exit mid-eval.
                if let Some(ref path) = history_path {
                    let _ = rl.save_history(path);
                }
                // Each accepted REPL line is one execution unit.
                arm_fuel(args.fuel);
                let had_overflow = env.flag_set("OVERFLOW");
                let mut outcome = eval_all(&input, &env);
                // The one autoload: a newcomer's first `(help)` loads the
                // help library instead of reporting it unloaded (#833).
                if let Err(e) = &outcome
                    && is_unloaded_help_call(&input, e)
                    && eval_all("(require 'help-system)", &env).is_ok()
                {
                    outln!("; loaded library HELP-SYSTEM");
                    outcome = eval_all(&input, &env);
                }
                match outcome {
                    Ok(results) => {
                        for r in results {
                            outln!("{}", printer::print(&r));
                        }
                    }
                    Err(e) => {
                        exit_quietly_on_broken_pipe(&e);
                        outln!("{}", lamedh::format_error_with_backtrace(&e, &env));
                    }
                }
                warn_on_overflow(&env, had_overflow);
            }
            Err(ReadlineError::Interrupted) => {
                if buffer.is_empty() {
                    outln!("Ctrl-C (press Ctrl-D or type (exit) to quit)");
                } else {
                    buffer.clear();
                    outln!("(input cancelled)");
                }
            }
            Err(ReadlineError::Eof) => {
                outln!("Ctrl-D");
                break;
            }
            Err(err) => {
                outln!("Error: {err:?}");
                break;
            }
        }
    }

    if let Some(ref path) = history_path {
        let _ = rl.save_history(path);
    }
}

/// True when `input` is a call to `help` (the whole REPL line starts with
/// `(help`, so re-evaluating it repeats no earlier side effect) and `err` is
/// the unbound-variable error for `HELP`: the help library is not loaded yet.
fn is_unloaded_help_call(input: &str, err: &lamedh::LispError) -> bool {
    let lower = input.trim_start().to_ascii_lowercase();
    let is_call = lower.strip_prefix("(help").is_some_and(|rest| {
        rest.chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == ')')
    });
    is_call
        && matches!(err, lamedh::LispError::Generic(m)
            if m.strip_prefix("unbound variable: HELP")
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')))
            || matches!(err, lamedh::LispError::Native(n)
            if n.class == lamedh::ConditionClass::UnboundVariable
                && n.message.strip_prefix("unbound variable: HELP")
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')))
}

#[cfg(test)]
mod tests {
    use super::{is_unloaded_help_call, symbol_completions, token_start};

    #[test]
    fn help_autoload_matches_only_a_leading_unbound_help_call() {
        let unbound = |m: &str| lamedh::LispError::Generic(m.to_string());
        let e =
            unbound("unbound variable: HELP — defined by library HELP-SYSTEM, which is not loaded");
        assert!(is_unloaded_help_call("(help)", &e));
        assert!(is_unloaded_help_call("  (HELP 'car)", &e));
        assert!(!is_unloaded_help_call("(helper)", &e));
        assert!(!is_unloaded_help_call("(progn (print 1) (help))", &e));
        assert!(!is_unloaded_help_call(
            "(help)",
            &unbound("unbound variable: HELPER")
        ));
    }

    #[test]
    fn token_start_finds_identifier_boundary() {
        assert_eq!(token_start("de", 2), 0);
        assert_eq!(token_start("(de", 3), 1);
        assert_eq!(token_start("(foo de", 7), 5);
        assert_eq!(token_start("(foo 'de", 8), 6); // quote is a delimiter
        assert_eq!(token_start("", 0), 0);
        // A multibyte char before an ASCII-boundary cursor must not panic.
        assert_eq!(token_start("(déf", "(déf".len()), 1);
    }

    #[test]
    fn completions_match_prefix_case_insensitively_and_lowercase() {
        let names = vec![
            "DEFUN".to_string(),
            "DEFMACRO".to_string(),
            "CAR".to_string(),
        ];
        let got = symbol_completions(names, "de");
        assert_eq!(got, vec!["defmacro".to_string(), "defun".to_string()]);
    }

    #[test]
    fn completions_skip_names_with_embedded_delimiters() {
        // A symbol made via (intern "foo bar") must never be offered — inserting
        // it would split the edit line into two tokens.
        let names = vec![
            "FOO BAR".to_string(), // embedded space
            "FOO".to_string(),
            "FOO(X".to_string(),  // embedded delimiter
            "FOO\"Q".to_string(), // embedded quote
        ];
        let got = symbol_completions(names, "foo");
        assert_eq!(got, vec!["foo".to_string()]);
    }

    #[test]
    fn completions_empty_when_no_match() {
        let names = vec!["CAR".to_string(), "CDR".to_string()];
        assert!(symbol_completions(names, "zzz").is_empty());
    }
}
