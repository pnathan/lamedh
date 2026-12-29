//! `docs/kernel-inventory.tsv` lists the builtins that `lib/*.lisp` uses
//! (KERNEL.md Part XI, #608).
//!
//! The table is computed here, from the library sources, the builtins of
//! `Environment::new_with_builtins`, the primitive names of Lean Core
//! (`lean/Lamedh/{Prim,KPrim}.lean`) and the definitions of the Skin
//! (`skin/*.lisp`). A change to any of them that changes the table fails this
//! test. To rewrite the file:
//!
//!     UPDATE_KERNEL_INVENTORY=1 cargo test --test test_docs_kernel_inventory

use lamedh::environment::Environment;
use lamedh::reader::read_all;
use lamedh::{LispVal, Shared, with_large_stack};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

const TABLE: &str = "docs/kernel-inventory.tsv";

/// The files of the optional library (KERNEL.md Part I, "Language layers"):
/// the ones that need the machine.
const OPTIONAL: &[&str] = &[
    "07-shell.lisp",
    "31-ports.lisp",
    "37-net.lisp",
    "38-tcp.lisp",
    "39-udp.lisp",
    "40-http.lisp",
    "41-os.lisp",
    "42-os-linux.lisp",
    "43-tls.lisp",
];

/// Names of the optional library that a standard library file calls: threads
/// and channels (KERNEL.md Part I; modelling them in Lean is #1112).
const OPTIONAL_NAMES: &[&str] = &["CHANNEL-RECV", "SPAWN-THREAD"];

fn root(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn read(path: &str) -> String {
    fs::read_to_string(root(path)).unwrap_or_else(|e| panic!("cannot read {path}: {e}"))
}

fn lisp_files(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root(dir))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".lisp"))
        .collect();
    names.sort();
    names
}

fn sym(v: &LispVal) -> Option<String> {
    match v {
        LispVal::Symbol(s) => Some(s.borrow().name.clone()),
        _ => None,
    }
}

/// The elements of a list; a dotted tail counts as a last element.
fn items(v: &LispVal) -> Vec<LispVal> {
    let mut out = Vec::new();
    let mut v = v.clone();
    while let LispVal::Cons(c) = &v {
        out.push(c.car.clone());
        let next = c.cdr.clone();
        v = next;
    }
    if !matches!(v, LispVal::Nil) {
        out.push(v);
    }
    out
}

/// Every symbol anywhere in `v`: the names a parameter list or pattern binds.
fn all_symbols(v: &LispVal, out: &mut Vec<String>) {
    match v {
        LispVal::Cons(_) => items(v).iter().for_each(|x| all_symbols(x, out)),
        _ => out.extend(sym(v)),
    }
}

/// Collects the free names of code. It knows the binding forms the library
/// uses; the operands of any other operator are read as code.
struct Walk {
    scope: Vec<String>,
    free: BTreeSet<String>,
}

impl Walk {
    fn bind(&mut self, names: &LispVal) {
        all_symbols(names, &mut self.scope);
    }

    fn code_all(&mut self, xs: &[LispVal]) {
        xs.iter().for_each(|x| self.code(x));
    }

    /// `body` with the symbols of `names` bound.
    fn scoped(&mut self, names: &LispVal, body: &[LispVal]) {
        let depth = self.scope.len();
        self.bind(names);
        self.code_all(body);
        self.scope.truncate(depth);
    }

    fn code(&mut self, v: &LispVal) {
        if let Some(name) = sym(v) {
            if !self.scope.contains(&name) {
                self.free.insert(name);
            }
            return;
        }
        if !matches!(v, LispVal::Cons(_)) {
            return;
        }
        let xs = items(v);
        let head = sym(&xs[0]).unwrap_or_default();
        if !head.is_empty() {
            self.code(&xs[0]);
        }
        let depth = self.scope.len();
        match (head.as_str(), xs.len()) {
            ("QUOTE", _) => {}
            // Types, field names and patterns, not code, except the clauses
            // that hold an expression.
            ("DEFRECORD" | "DEFVARIANT" | "DEFPROTOCOL" | "DEFRULE", _) => {
                for (i, x) in xs.iter().enumerate() {
                    match (x, sym(x).as_deref()) {
                        (_, Some(":WHEN")) => self.code_all(&xs[i + 1..(i + 2).min(xs.len())]),
                        (LispVal::Cons(c), _) if sym(&c.car).as_deref() == Some(":INVARIANT") => {
                            self.code(&c.cdr);
                        }
                        _ => {}
                    }
                }
            }
            ("LAMBDA" | "VAU" | "$VAU" | "FEXPR" | "MACRO", 2..) => {
                self.scoped(&xs[1], &xs[2..]);
            }
            (
                "DEFUN" | "DEFUN*" | "DEFMACRO" | "DEFVAU" | "DEFEXPR" | "DEFUN-TYPED"
                | "DESTRUCTURING-BIND",
                3..,
            ) => {
                // DESTRUCTURING-BIND is (pattern value body...).
                if head == "DESTRUCTURING-BIND" {
                    self.code(&xs[2]);
                    self.scoped(&xs[1], &xs[3..]);
                } else {
                    self.scoped(&xs[2], &xs[3..]);
                }
            }
            ("DEF" | "DEFDYNAMIC" | "DEFVAR" | "LABEL", 3..) => self.code_all(&xs[2..]),
            ("LET" | "LET*", 3..) => {
                for b in items(&xs[1]) {
                    let pair = items(&b);
                    if let [name, init @ ..] = pair.as_slice() {
                        // A template may splice the whole binding list.
                        if sym(name).is_some_and(|n| n.starts_with("UNQUOTE")) {
                            self.code(&b);
                            continue;
                        }
                        self.code_all(init);
                        self.bind(name);
                    }
                }
                self.code_all(&xs[2..]);
            }
            ("DOLIST" | "DOTIMES" | "FOR" | "WITH-OPEN-FILE", 3..) => {
                let spec = items(&xs[1]);
                self.code_all(&spec[1..]);
                self.scoped(&spec[0], &xs[2..]);
            }
            ("PROG", 2..) => self.scoped(&xs[1], &xs[2..]),
            ("COND", _) => xs[1..].iter().for_each(|c| self.code_all(&items(c))),
            ("CASE" | "VARIANT-CASE" | "MATCH", 2..) => {
                self.code(&xs[1]);
                for c in &xs[2..] {
                    let c = items(c);
                    // The keys of CASE are data; the other two bind names.
                    let names = if head == "CASE" { &LispVal::Nil } else { &c[0] };
                    self.scoped(names, &c[1..]);
                }
            }
            ("HANDLER-CASE", 3) => {
                self.code(&xs[1]);
                let c = items(&xs[2]);
                self.scoped(&c[1], &c[2..]);
            }
            _ => self.code_all(&xs),
        }
        self.scope.truncate(depth);
    }
}

/// The names in the `| .prim => "NAME"` lines of a Lean primitive file.
fn lean_names(src: &str) -> BTreeSet<String> {
    src.lines()
        .filter_map(|l| l.trim().strip_prefix("| .")?.split_once("=> \""))
        .map(|(_, r)| r.trim_end_matches('"').to_string())
        .collect()
}

/// The names that lines starting with `(def name`, `(defun name` and the like
/// define.
fn defined(src: &str) -> BTreeSet<String> {
    src.lines()
        .filter_map(|l| {
            let r = ["(def ", "(defun ", "(defun* ", "(defmacro ", "(defvau "]
                .iter()
                .find_map(|p| l.trim_start().strip_prefix(p))?;
            Some(
                r.split([' ', '(', ')'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_uppercase(),
            )
        })
        .collect()
}

fn is_builtin(env: &Shared<Environment>, name: &str) -> bool {
    matches!(env.get(name), Some(LispVal::Builtin(_)))
}

fn table() -> String {
    let env = Environment::new_with_builtins();
    let world = read("skin/world.txt");
    let layer = |file: &str| -> usize {
        if world.lines().any(|l| l == format!("lib/{file}")) {
            0
        } else if OPTIONAL.contains(&file) {
            2
        } else {
            1
        }
    };
    let mut core = lean_names(&read("lean/Lamedh/Prim.lean"));
    core.extend(lean_names(&read("lean/Lamedh/KPrim.lean")));
    let skin: BTreeSet<String> = lisp_files("skin")
        .iter()
        .flat_map(|f| defined(&read(&format!("skin/{f}"))))
        .collect();

    let mut uses: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for file in lisp_files("lib") {
        let src = read(&format!("lib/{file}"));
        let mut w = Walk {
            scope: Vec::new(),
            free: BTreeSet::new(),
        };
        w.code_all(&read_all(&src, &env).unwrap_or_else(|e| panic!("{file}: {e}")));
        for name in w.free.iter().filter(|n| is_builtin(&env, n)) {
            let e = uses.entry(name.clone()).or_insert((layer(&file), 0));
            e.0 = e.0.min(layer(&file));
            e.1 += 1;
        }
    }

    let mut rows: Vec<_> = uses
        .iter()
        .map(|(name, (layer, files))| {
            let optional = OPTIONAL_NAMES.contains(&name.as_str());
            let layer = if optional { &2 } else { layer };
            let lean = if core.contains(name) {
                "core"
            } else if skin.contains(name) {
                "skin"
            } else {
                "none"
            };
            (*layer, lean, name.to_ascii_lowercase(), *files)
        })
        .collect();
    rows.sort();
    let mut out = String::from("name\tlayer\tlean\tfiles\n");
    for (layer, lean, name, files) in rows {
        let layer = ["prelude", "standard", "optional"][layer];
        out.push_str(&format!("{name}\t{layer}\t{lean}\t{files}\n"));
    }
    out
}

/// Rows whose builtin exists only with the `concurrency` feature.
const THREAD_ROWS: [&str; 2] = ["channel-recv", "spawn-thread"];

/// The checked-in table, which is that of the default features, cut down to
/// the builtins this build has.
fn expected() -> String {
    read(TABLE)
        .split_inclusive('\n')
        .filter(|row| {
            let name = row.split('\t').next().unwrap_or("");
            cfg!(feature = "concurrency") || !THREAD_ROWS.contains(&name)
        })
        .collect()
}

#[test]
fn kernel_inventory_is_current() {
    let now = with_large_stack(table);
    if std::env::var_os("UPDATE_KERNEL_INVENTORY").is_some() {
        if !cfg!(feature = "concurrency") {
            panic!("regenerate {TABLE} with the default features");
        }
        fs::write(root(TABLE), &now).unwrap();
    }
    assert!(
        expected() == now,
        "{TABLE} is out of date; run \
         UPDATE_KERNEL_INVENTORY=1 cargo test --test test_docs_kernel_inventory"
    );
}
