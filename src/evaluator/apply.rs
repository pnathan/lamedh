use super::*;
use crate::environment::DynamicBinding;
use smallvec::SmallVec;
pub(super) fn apply(
    func: &LispVal,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if let LispVal::Builtin(op) = func
        && super::core::kernel_fuel_armed()
    {
        // The size price of the builtin (docs/fuel.md F2).
        let after = super::prices::before(op, args, env)?;
        let result = apply_unpriced(func, args, env);
        super::prices::after(after, &result)?;
        return result;
    }
    apply_unpriced(func, args, env)
}

fn apply_unpriced(
    func: &LispVal,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match func {
        LispVal::Builtin(builtin) => match builtin {
            BuiltinFunc::Plus
            | BuiltinFunc::Minus
            | BuiltinFunc::Multiply
            | BuiltinFunc::Divide => apply_math_op(builtin, args, env),
            BuiltinFunc::Lessp
            | BuiltinFunc::Greaterp
            | BuiltinFunc::Zerop
            | BuiltinFunc::Remainder
            | BuiltinFunc::Expt => apply_numeric_primitives(builtin, args, env),
            BuiltinFunc::Car | BuiltinFunc::Cdr | BuiltinFunc::Cons => apply_list_op(builtin, args),
            // (append l1 l2 ... tail) — variadic (0.3 regularity), kernel-
            // fast (append is on stdlib hot paths). All but the last
            // argument must be proper lists; the last is shared as the tail
            // (so (append xs) = xs and (append) = ()). Borrowed elements use
            // inline storage for common appends; longer lists still need
            // pointer-sized reverse-traversal storage to avoid native
            // recursion while rebuilding an immutable spine.
            BuiltinFunc::Append => {
                if args.is_empty() {
                    return Ok(LispVal::Nil);
                }
                let mut items: SmallVec<[&LispVal; 16]> = SmallVec::new();
                for a in &args[..args.len() - 1] {
                    let mut cur = a;
                    loop {
                        match cur {
                            LispVal::Nil => break,
                            LispVal::Cons(cell2) => {
                                let car = &cell2.car;
                                let cdr = &cell2.cdr;
                                items.push(car);
                                cur = cdr;
                            }
                            other => {
                                return Err(crate::type_error(format!(
                                    "APPEND: expected a proper list, got tail {}",
                                    err_val(other)
                                )));
                            }
                        }
                    }
                }
                let mut out = args[args.len() - 1].clone();
                for v in items.iter().rev() {
                    out = LispVal::cons((**v).clone(), out);
                }
                Ok(out)
            }
            BuiltinFunc::Concat | BuiltinFunc::Index => apply_string_op(builtin, args),
            BuiltinFunc::Sort => apply_sort(args, env),
            BuiltinFunc::Sqrt
            | BuiltinFunc::Float
            | BuiltinFunc::Float32
            | BuiltinFunc::Sin
            | BuiltinFunc::Cos
            | BuiltinFunc::Tan
            | BuiltinFunc::Log
            | BuiltinFunc::Exp
            | BuiltinFunc::Floor
            | BuiltinFunc::Ceiling
            | BuiltinFunc::Round
            | BuiltinFunc::Truncate
            | BuiltinFunc::Gcd
            | BuiltinFunc::Lcm
            | BuiltinFunc::Isqrt
            | BuiltinFunc::Signum => apply_math_lib(builtin, args, env),
            BuiltinFunc::StringLength
            | BuiltinFunc::Substring
            | BuiltinFunc::CharCode
            | BuiltinFunc::CodeChar
            | BuiltinFunc::MakeChar
            | BuiltinFunc::StringToNumber
            | BuiltinFunc::NumberToString
            | BuiltinFunc::StringCasefold
            | BuiltinFunc::StringUpcase
            | BuiltinFunc::StringDowncase
            | BuiltinFunc::StringToList
            | BuiltinFunc::StringSplit
            | BuiltinFunc::StringJoin
            | BuiltinFunc::StringToUtf8
            | BuiltinFunc::Utf8ToString
            | BuiltinFunc::Utf8ToStringLossy
            | BuiltinFunc::Prin1ToString
            | BuiltinFunc::PrincToString => apply_string_lib(builtin, args),
            BuiltinFunc::CharAlphabetic
            | BuiltinFunc::CharNumeric
            | BuiltinFunc::CharUppercase
            | BuiltinFunc::CharLowercase => apply_char_class(builtin, args, env),
            BuiltinFunc::ReadFromString => {
                // (read-from-string "(+ 1 2)") — parse one s-expression into
                // data via the reader (issue #245). Enables Lisp-side tooling
                // (config parsing, code manipulation) without file I/O.
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "read-from-string takes exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::String(s) => {
                        crate::reader::read_with_depth_limit(s, env, env.reader_depth_limit())
                            .map_err(LispError::Generic)
                    }
                    other => Err(crate::type_error(format!(
                        "READ-FROM-STRING: expected a string, got {}",
                        err_val(other)
                    ))),
                }
            }
            BuiltinFunc::MakeError
            | BuiltinFunc::ErrorP
            | BuiltinFunc::ErrorMessage
            | BuiltinFunc::ErrorData
            | BuiltinFunc::ErrorClass
            | BuiltinFunc::MakeNativeError => apply_error_value_op(builtin, args, env),
            BuiltinFunc::PortOpenInputFile
            | BuiltinFunc::PortOpenOutputFile
            | BuiltinFunc::PortOpenAppendFile
            | BuiltinFunc::PortOpenInputBytes
            | BuiltinFunc::PortOpenOutputBytes
            | BuiltinFunc::PortOutputContents
            | BuiltinFunc::PortStdin
            | BuiltinFunc::PortStdout
            | BuiltinFunc::PortStderr
            | BuiltinFunc::PortReadByte
            | BuiltinFunc::PortReadBytes
            | BuiltinFunc::PortWriteByte
            | BuiltinFunc::PortWriteBytes
            | BuiltinFunc::PortFlush
            | BuiltinFunc::PortClose
            | BuiltinFunc::PortOpenP
            | BuiltinFunc::PortInputP
            | BuiltinFunc::PortOutputP
            | BuiltinFunc::PortSeekableP
            | BuiltinFunc::PortPosition
            | BuiltinFunc::PortSeek
            | BuiltinFunc::PortP
            | BuiltinFunc::PortName
            | BuiltinFunc::PortKind => apply_port_op(builtin, args, env),
            BuiltinFunc::NetResolve
            | BuiltinFunc::NetLocalAddr
            | BuiltinFunc::NetPeerAddr
            | BuiltinFunc::TcpConnect
            | BuiltinFunc::TcpListen
            | BuiltinFunc::TcpAccept
            | BuiltinFunc::TcpShutdown
            | BuiltinFunc::TcpSetReadTimeout
            | BuiltinFunc::TcpSetWriteTimeout
            | BuiltinFunc::NetHandleClose
            | BuiltinFunc::NetHandleOpenP
            | BuiltinFunc::NetHandleP
            | BuiltinFunc::NetHandleKind
            | BuiltinFunc::NetHandleName
            | BuiltinFunc::UdpBind
            | BuiltinFunc::UdpConnect
            | BuiltinFunc::UdpSendTo
            | BuiltinFunc::UdpSend
            | BuiltinFunc::UdpReceiveFrom
            | BuiltinFunc::UdpSetTimeout => apply_net_op(builtin, args, env),
            BuiltinFunc::TlsAvailableP
            | BuiltinFunc::TlsWrapClient
            | BuiltinFunc::TlsWrapClientInsecure
            | BuiltinFunc::TlsWrapServer
            | BuiltinFunc::TlsAlpnProtocol
            | BuiltinFunc::TlsPeerCertificates
            | BuiltinFunc::TlsPeerCertificateSummary
            | BuiltinFunc::TlsSniHostname => apply_tls_op(builtin, args, env),
            BuiltinFunc::RegexCompile
            | BuiltinFunc::RegexP
            | BuiltinFunc::RegexPattern
            | BuiltinFunc::RegexEscape
            | BuiltinFunc::RegexIsMatch
            | BuiltinFunc::RegexFind
            | BuiltinFunc::RegexFindAll
            | BuiltinFunc::RegexCaptures
            | BuiltinFunc::RegexCapturesNamed
            | BuiltinFunc::RegexReplace
            | BuiltinFunc::RegexReplaceAll
            | BuiltinFunc::RegexSplit => builtins_regex::apply_regex_op(builtin, args, env),
            BuiltinFunc::OsArgs
            | BuiltinFunc::OsExecutablePath
            | BuiltinFunc::OsCwd
            | BuiltinFunc::OsChdir
            | BuiltinFunc::OsEnvGet
            | BuiltinFunc::OsEnvList
            | BuiltinFunc::OsEnvSet
            | BuiltinFunc::OsEnvUnset
            | BuiltinFunc::OsPid
            | BuiltinFunc::OsPpid
            | BuiltinFunc::OsHostname
            | BuiltinFunc::OsNow
            | BuiltinFunc::OsMonotonicNanos
            | BuiltinFunc::OsSleep
            | BuiltinFunc::OsPrngStep
            | BuiltinFunc::OsRandomBytes
            | BuiltinFunc::OsSpawn
            | BuiltinFunc::OsProcessWait
            | BuiltinFunc::OsProcessTryWait
            | BuiltinFunc::OsProcessId
            | BuiltinFunc::OsProcessKill
            | BuiltinFunc::OsProcessTerminate
            | BuiltinFunc::OsProcessOpenP
            | BuiltinFunc::OsProcessP
            | BuiltinFunc::OsSignal
            | BuiltinFunc::OsLinuxStat
            | BuiltinFunc::OsLinuxReadlink => apply_os_op(builtin, args, env),
            BuiltinFunc::Evlis => {
                // evlis[m;a] — evaluate each element of m in environment a
                let (list, eval_env) = match args.len() {
                    1 => (&args[0], env.clone()),
                    2 => {
                        if let LispVal::Environment(e) = &args[1] {
                            (&args[0], e.clone())
                        } else {
                            return Err(crate::type_error(format!(
                                "EVLIS: second argument must be an environment, got {}",
                                err_val(&args[1])
                            )));
                        }
                    }
                    _ => {
                        return Err(crate::argument_count_error(
                            "evlis takes 1 or 2 arguments".to_string(),
                        ));
                    }
                };
                let _live = (args.len() == 1).then(|| eval_env.see_all_proclamations());
                let mut result = vec![];
                for form in list_to_vec(list)? {
                    result.push(super::expand::eval(&form, &eval_env)?);
                }
                let mut out = LispVal::Nil;
                for v in result.into_iter().rev() {
                    out = LispVal::cons(v, out);
                }
                Ok(out)
            }
            BuiltinFunc::Evcon => {
                // evcon[c;a] — evaluate clauses until one passes, return its value
                // Clauses: ((test value) ...) evaluated in env a
                let (clauses, eval_env) = match args.len() {
                    1 => (&args[0], env.clone()),
                    2 => {
                        if let LispVal::Environment(e) = &args[1] {
                            (&args[0], e.clone())
                        } else {
                            return Err(crate::type_error(format!(
                                "EVCON: second argument must be an environment, got {}",
                                err_val(&args[1])
                            )));
                        }
                    }
                    _ => {
                        return Err(crate::argument_count_error(
                            "evcon takes 1 or 2 arguments".to_string(),
                        ));
                    }
                };
                let mut cur = clauses.clone();
                loop {
                    match &cur {
                        LispVal::Nil => return Ok(LispVal::Nil),
                        LispVal::Cons(cell1) => {
                            let car = &cell1.car;
                            let cdr = &cell1.cdr;
                            let clause = list_to_vec(car)?;
                            if clause.len() != 2 {
                                return Err(LispError::Generic(format!(
                                    "EVCON: each clause must be (test value), got {}",
                                    err_val(car)
                                )));
                            }
                            let test = super::expand::eval(&clause[0], &eval_env)?;
                            if test != LispVal::Nil {
                                return super::expand::eval(&clause[1], &eval_env);
                            }
                            cur = cdr.clone();
                        }
                        other => {
                            return Err(crate::type_error(format!(
                                "EVCON: clauses must be a proper list, got tail {}",
                                err_val(other)
                            )));
                        }
                    }
                }
            }
            BuiltinFunc::Eval => match args.len() {
                1 => {
                    let _live = env.see_all_proclamations();
                    super::expand::eval(&args[0], env)
                }
                2 => {
                    if let LispVal::Environment(eval_env) = &args[1] {
                        super::expand::eval(&args[0], eval_env)
                    } else {
                        Err(crate::type_error(format!(
                            "EVAL: second argument must be an environment, got {}",
                            err_val(&args[1])
                        )))
                    }
                }
                _ => Err(crate::argument_count_error(
                    "eval takes 1 or 2 arguments".to_string(),
                )),
            },
            BuiltinFunc::Eq
            | BuiltinFunc::AtomEqual
            | BuiltinFunc::Not
            | BuiltinFunc::NumericEquals => apply_logical_op(builtin, args, env),
            BuiltinFunc::HashCode => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "hash-code requires exactly one argument".to_string(),
                    ));
                }
                // `Hash for LispVal` (src/lib.rs) is already required to
                // agree with `PartialEq for LispVal` (the relation EQUAL and
                // hash-table keys use) — it is the Hash impl backing the
                // native `HashTable` variant's `HashMap<LispVal, LispVal>`.
                // Reusing it here means hash-code inherits that invariant
                // for free: EQUAL a b implies (hash-code a) = (hash-code b).
                // For identity-compared types (arrays, hash tables, typed
                // arrays, environments, ports, ...) it hashes the
                // `Shared`/`Rc` allocation's address, giving each distinct
                // allocation its own bucket instead of the one degenerate
                // bucket a portable Lisp-level hash function is otherwise
                // stuck with (issue #474).
                Ok(LispVal::Number(crate::hash_code(&args[0])))
            }
            BuiltinFunc::MakeHashTable
            | BuiltinFunc::Get
            | BuiltinFunc::Set
            | BuiltinFunc::DeleteKey
            | BuiltinFunc::CurrentEnvironment
            | BuiltinFunc::Keys
            | BuiltinFunc::SexprRename => apply_hashtable_op(builtin, args, env),
            BuiltinFunc::Atom => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "atom requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Cons(_) => Ok(LispVal::Nil),
                    _ => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                }
            }
            BuiltinFunc::Print => {
                for arg in args {
                    crate::host_stdout::write(format_args!("{}", crate::printer::print(arg)))?;
                }
                crate::host_stdout::write(format_args!("\n"))?;
                Ok(LispVal::Nil)
            }
            BuiltinFunc::GetP | BuiltinFunc::PutP => apply_symbol_op(builtin, args, env),
            BuiltinFunc::Stringp => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "stringp requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::String(_) => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                    _ => Ok(LispVal::Nil),
                }
            }
            BuiltinFunc::Numberp => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "numberp requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Number(_)
                    | LispVal::Float(_)
                    | LispVal::Float32(_)
                    | LispVal::Sized(_)
                    | LispVal::U64(_) => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                    _ => Ok(LispVal::Nil),
                }
            }

            BuiltinFunc::Apply => apply_apply(args, env),

            // I/O functions
            BuiltinFunc::Read
            | BuiltinFunc::Prin1
            | BuiltinFunc::Princ
            | BuiltinFunc::Terpri
            | BuiltinFunc::Spaces => apply_io_op(builtin, args, env),

            // Process control: terminate with an optional exit code.  This is
            // deliberately not capability-gated — ending the process is not an
            // escape from the sandbox, and scripts/CI need it to report status
            // (issue #241).
            BuiltinFunc::Exit => {
                let code = match args {
                    [] => 0,
                    [LispVal::Number(n)] => *n as i32,
                    _ => {
                        return Err(LispError::Generic(
                            "exit takes an optional integer exit code".to_string(),
                        ));
                    }
                };
                // Fenced code may not end the host's process (#783).
                if crate::evaluator::core::inside_fence() {
                    return Err(LispError::Generic(
                        "exit: not allowed inside a with-fuel or with-capabilities fence"
                            .to_string(),
                    ));
                }
                // `process::exit` traps a wasm32-unknown-unknown instance.
                super::builtins_os::require_host("EXIT")?;
                use std::io::Write;
                let _ = std::io::stdout().flush();
                std::process::exit(code);
            }

            // Error handling
            BuiltinFunc::Error | BuiltinFunc::Errorset => apply_error_op(builtin, args, env),

            // List processing
            BuiltinFunc::Subst
            | BuiltinFunc::Sublis
            | BuiltinFunc::Assoc
            | BuiltinFunc::Maplist
            | BuiltinFunc::Mapcar => apply_list_processing(builtin, args, env),

            // Bitwise operations
            BuiltinFunc::Logor
            | BuiltinFunc::Logand
            | BuiltinFunc::Logxor
            | BuiltinFunc::Leftshift => apply_bitwise_op(builtin, args, env),

            // Sized integer conversions (issue #821): to-T / wrap-T /
            // saturate-T / integer-type.
            BuiltinFunc::IntConvert(_, _) | BuiltinFunc::IntegerType => {
                super::sized::apply_conv_op(builtin, args, env)
            }

            // Property list functions
            BuiltinFunc::Remprop | BuiltinFunc::Deflist => apply_plist_op(builtin, args, env),

            // Type predicates
            BuiltinFunc::Fixp => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "fixp requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Number(_) | LispVal::Sized(_) | LispVal::U64(_) => {
                        Ok(LispVal::Symbol(env.intern_symbol("T")))
                    }
                    _ => Ok(LispVal::Nil),
                }
            }
            BuiltinFunc::Charp => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "charp requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Char(_) => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                    _ => Ok(LispVal::Nil),
                }
            }
            BuiltinFunc::HashTablep => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "hash-table-p requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::HashTable(_) => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                    _ => Ok(LispVal::Nil),
                }
            }
            BuiltinFunc::Floatp => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "floatp requires exactly one argument".to_string(),
                    ));
                }
                // Any binary float, either width (issue #425), as in CL.
                match &args[0] {
                    LispVal::Float(_) | LispVal::Float32(_) => {
                        Ok(LispVal::Symbol(env.intern_symbol("T")))
                    }
                    _ => Ok(LispVal::Nil),
                }
            }
            BuiltinFunc::Float32p => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "float32p requires exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Float32(_) => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                    _ => Ok(LispVal::Nil),
                }
            }

            // New type predicates
            BuiltinFunc::Symbolp
            | BuiltinFunc::Boundp
            | BuiltinFunc::Functionp
            | BuiltinFunc::Macrop
            | BuiltinFunc::Arrayp
            | BuiltinFunc::TypedArrayp
            | BuiltinFunc::Extensionp => apply_type_predicates(builtin, args, env),
            BuiltinFunc::ExtensionTypeName => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "extension-type takes exactly one argument".to_string(),
                    ));
                }
                if let LispVal::Extension(e) = &args[0] {
                    Ok(LispVal::string(e.type_name().to_string()))
                } else {
                    Err(crate::type_error(format!(
                        "EXTENSION-TYPE: argument must be an extension value, got {}",
                        err_val(&args[0])
                    )))
                }
            }

            // New list operations
            BuiltinFunc::List
            | BuiltinFunc::Last
            | BuiltinFunc::Nth
            | BuiltinFunc::Nthcdr
            | BuiltinFunc::Efface => apply_new_list_ops(builtin, args, env),

            // New numeric operations
            BuiltinFunc::Mod
            | BuiltinFunc::Plusp
            | BuiltinFunc::Evenp
            | BuiltinFunc::Oddp
            | BuiltinFunc::Add1
            | BuiltinFunc::Sub1
            | BuiltinFunc::Random
            | BuiltinFunc::RandomSeed => apply_new_numeric_ops(builtin, args, env),

            // New bitwise operations
            BuiltinFunc::Ash | BuiltinFunc::Lognot | BuiltinFunc::Rot => {
                apply_new_bitwise_ops(builtin, args, env)
            }

            // Function operations
            BuiltinFunc::Funcall
            | BuiltinFunc::Macroexpand
            | BuiltinFunc::Wrap
            | BuiltinFunc::Unwrap => apply_function_ops(builtin, args, env),

            BuiltinFunc::RecordRef | BuiltinFunc::RecordWith => {
                apply_record_field_op(builtin, args, env)
            }
            BuiltinFunc::RecordDeclare
            | BuiltinFunc::RecordNew
            | BuiltinFunc::RecordBrand
            | BuiltinFunc::RecordCompiledP
            | BuiltinFunc::RecordFields
            | BuiltinFunc::VariantDeclare => apply_record_type_op(builtin, args, env),
            // (set sym val) — set SYM's GLOBAL value; both arguments
            // evaluated (Lisp 1.5 / CL SET). The value-level twin of the
            // quoting CSET macro, for computed symbols.
            BuiltinFunc::SetValue => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "set requires exactly two arguments: symbol value".to_string(),
                    ));
                }
                let LispVal::Symbol(s) = &args[0] else {
                    return Err(crate::type_error(format!(
                        "SET: first argument must be a symbol, got {}",
                        err_val(&args[0])
                    )));
                };
                let name = s.borrow().name.clone();
                crate::evaluator::core::check_definable(&name, "SET")?;
                let (old, interned_here) = env.global_set_symbol(s, args[1].clone());
                // Rebinding a typed name retires its typed edition (#673);
                // a gensym target has no typed edition to retire.
                if interned_here {
                    env.retire_rebound(&name, old.as_ref(), &args[1]);
                }
                Ok(args[1].clone())
            }
            // (declare-instance! 'name '(-> (shape ...) ret)) — register one
            // protocol instance scheme (0.3 typed protocols).
            BuiltinFunc::DeclareInstance => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "declare-instance! requires exactly two arguments: name scheme".to_string(),
                    ));
                }
                let LispVal::Symbol(s) = &args[0] else {
                    return Err(crate::type_error(
                        "DECLARE-INSTANCE!: name must be a symbol".to_string(),
                    ));
                };
                let name = s.borrow().name.clone();
                let rendered = env
                    .jit_declare_instance(&name, &args[1])
                    .map_err(LispError::Generic)?;
                Ok(LispVal::string(rendered))
            }
            // (declare-protocol-dispatch! 'name idx) — which argument
            // position the protocol dispatches on (fn-first protocols
            // like MAP dispatch on 1; the default is 0).
            BuiltinFunc::DeclareProtocolDispatch => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "declare-protocol-dispatch! requires exactly two arguments: name index"
                            .to_string(),
                    ));
                }
                let LispVal::Symbol(s) = &args[0] else {
                    return Err(crate::type_error(
                        "DECLARE-PROTOCOL-DISPATCH!: name must be a symbol".to_string(),
                    ));
                };
                let LispVal::Number(n) = &args[1] else {
                    return Err(crate::type_error(
                        "DECLARE-PROTOCOL-DISPATCH!: index must be an integer".to_string(),
                    ));
                };
                if *n < 0 {
                    return Err(crate::range_error(
                        "DECLARE-PROTOCOL-DISPATCH!: index must be non-negative".to_string(),
                    ));
                }
                let name = s.borrow().name.clone();
                env.jit_declare_protocol_dispatch(&name, *n as usize);
                Ok(args[0].clone())
            }
            // (capability-mask-allows-p 'name) — read-only introspection of
            // the dynamic capability mask (#320): T when no fence is active
            // or the active mask includes NAME. Used by the Lisp layer to
            // attenuate CUSTOM capabilities (which are not env features).
            BuiltinFunc::CapMaskAllowsP => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "capability-mask-allows-p takes exactly one argument".to_string(),
                    ));
                }
                let LispVal::Symbol(sym) = &args[0] else {
                    return Err(crate::type_error(
                        "CAPABILITY-MASK-ALLOWS-P: argument must be a symbol".to_string(),
                    ));
                };
                let name = sym.borrow().name.clone();
                if crate::evaluator::core::cap_mask_allows(&name) {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }
            // (require-capability 'cap) — T when CAP is effective, else an
            // error. In the kernel so that it calls no function a fenced
            // program could have rebound (#783).
            BuiltinFunc::RequireCapability => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "require-capability takes exactly one argument".to_string(),
                    ));
                }
                crate::evaluator::builtins_core::require_capability(&args[0], env)
            }
            // (monotonic-micros) — microseconds since an arbitrary process
            // epoch; the timing primitive under (time ...) in lib/26.
            BuiltinFunc::MonotonicMicros => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "monotonic-micros takes no arguments".to_string(),
                    ));
                }
                super::builtins_os::require_host("MONOTONIC-MICROS")?;
                static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                let epoch = EPOCH.get_or_init(std::time::Instant::now);
                Ok(LispVal::Number(epoch.elapsed().as_micros() as i64))
            }
            // (eval-depth-limit) — the current thread's recursion limit, in
            // pending non-tail calls (issue #520, #820).
            BuiltinFunc::EvalDepthLimit => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "eval-depth-limit takes no arguments".to_string(),
                    ));
                }
                Ok(LispVal::Number(
                    crate::evaluator::core::eval_depth_limit() as i64
                ))
            }
            // (set-eval-depth-limit! n) — set the recursion limit, at most the
            // host's ceiling (`lamedh --max-depth N`); returns the old limit.
            BuiltinFunc::SetEvalDepthLimit => {
                let [LispVal::Number(n)] = args else {
                    return Err(LispError::Generic(format!(
                        "SET-EVAL-DEPTH-LIMIT!: expected one positive integer, got {}",
                        err_val(&vec_to_list(args.to_vec()))
                    )));
                };
                crate::evaluator::core::set_eval_depth_limit_from_lisp(*n)
                    .map(|prev| LispVal::Number(prev as i64))
            }
            // (last-backtrace) — the frames of the most recently CAUGHT
            // error (innermost first), as a list of symbols.
            BuiltinFunc::LastBacktrace => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "last-backtrace takes no arguments".to_string(),
                    ));
                }
                Ok(vec_to_list(
                    crate::evaluator::core::bt_last()
                        .into_iter()
                        .map(|n| LispVal::Symbol(env.intern_symbol(&n)))
                        .collect(),
                ))
            }

            // Introspection
            BuiltinFunc::Describe
            | BuiltinFunc::SeeSource
            | BuiltinFunc::SeeType
            | BuiltinFunc::ExplainCompile
            | BuiltinFunc::ReadString
            | BuiltinFunc::DeclareType
            | BuiltinFunc::Disassemble
            | BuiltinFunc::Signature
            | BuiltinFunc::CompiledP
            | BuiltinFunc::WhyNotTyped => apply_introspection(builtin, args, env),

            // Sealed kernels + sealed bulk ops (issue #437)
            BuiltinFunc::SealedP
            | BuiltinFunc::WhyNotSealed
            | BuiltinFunc::ParMap
            | BuiltinFunc::ParFill => apply_parallel(builtin, args, env),

            // String/Symbol operations
            BuiltinFunc::Explode
            | BuiltinFunc::Implode
            | BuiltinFunc::Maknam
            | BuiltinFunc::Gensym
            | BuiltinFunc::Intern
            | BuiltinFunc::Plist => apply_string_symbol_ops(builtin, args, env),
            // Float comparisons (handle -0.0 vs 0.0 correctly)
            BuiltinFunc::FloatEqual => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "float= requires exactly two arguments".to_string(),
                    ));
                }
                let f1 = match &args[0] {
                    LispVal::Float(f) => *f,
                    LispVal::Float32(f) => f64::from(*f),
                    LispVal::Number(n) => *n as f64,
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLOAT=: expected numeric arguments, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let f2 = match &args[1] {
                    LispVal::Float(f) => *f,
                    LispVal::Float32(f) => f64::from(*f),
                    LispVal::Number(n) => *n as f64,
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLOAT=: expected numeric arguments, got {}",
                            err_val(&args[1])
                        )));
                    }
                };
                // Use bitwise equality to distinguish -0.0 from 0.0
                if f1.to_bits() == f2.to_bits() {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FloatLessp => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "float< requires exactly two arguments".to_string(),
                    ));
                }
                let f1 = match &args[0] {
                    LispVal::Float(f) => *f,
                    LispVal::Float32(f) => f64::from(*f),
                    LispVal::Number(n) => *n as f64,
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLOAT<: expected numeric arguments, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let f2 = match &args[1] {
                    LispVal::Float(f) => *f,
                    LispVal::Float32(f) => f64::from(*f),
                    LispVal::Number(n) => *n as f64,
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLOAT<: expected numeric arguments, got {}",
                            err_val(&args[1])
                        )));
                    }
                };
                if f1 < f2 {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FloatGreaterp => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "float> requires exactly two arguments".to_string(),
                    ));
                }
                let f1 = match &args[0] {
                    LispVal::Float(f) => *f,
                    LispVal::Float32(f) => f64::from(*f),
                    LispVal::Number(n) => *n as f64,
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLOAT>: expected numeric arguments, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let f2 = match &args[1] {
                    LispVal::Float(f) => *f,
                    LispVal::Float32(f) => f64::from(*f),
                    LispVal::Number(n) => *n as f64,
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLOAT>: expected numeric arguments, got {}",
                            err_val(&args[1])
                        )));
                    }
                };
                if f1 > f2 {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::LoadFile => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "load-file requires exactly one argument".to_string(),
                    ));
                }

                let filename = if let LispVal::String(path) = &args[0] {
                    path.clone()
                } else {
                    return Err(crate::type_error(format!(
                        "LOAD-FILE: expected a string filename, got {}",
                        err_val(&args[0])
                    )));
                };

                let _live = env.see_all_proclamations();
                crate::load_file(&filename, env)?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::ModuleSourceLookup => {
                // ($module-source-lookup "NAME") -- (source . origin) or NIL.
                // Checks host-registered sources, then embedded ones; see
                // crate::module_source_lookup. No capability required: both
                // tiers are pure in-memory lookups.
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "$MODULE-SOURCE-LOOKUP requires exactly one argument".to_string(),
                    ));
                }
                let name = match &args[0] {
                    LispVal::String(s) => crate::Shared::new(s.to_string()),
                    LispVal::Symbol(s) => crate::Shared::new(s.borrow().name.clone()),
                    other => {
                        return Err(crate::type_error(format!(
                            "$MODULE-SOURCE-LOOKUP: expected a string or symbol, got {}",
                            err_val(other)
                        )));
                    }
                };
                match crate::module_source_lookup(&name, env) {
                    Some((src, origin)) => Ok(LispVal::cons(
                        LispVal::string(src),
                        LispVal::string(origin.to_string()),
                    )),
                    None => Ok(LispVal::Nil),
                }
            }

            BuiltinFunc::ModuleSearchPaths => {
                // ($module-search-paths) -- the host-configured disk module
                // search paths, read-only from Lisp (see
                // Environment::add_module_search_path).
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "$MODULE-SEARCH-PATHS takes no arguments".to_string(),
                    ));
                }
                let mut out = LispVal::Nil;
                for p in env.module_search_paths().into_iter().rev() {
                    out = LispVal::cons(LispVal::string(p.display().to_string()), out);
                }
                Ok(out)
            }

            BuiltinFunc::AvailableModuleNames => {
                // ($available-module-names) -- every module name require
                // can resolve without the disk tier (host-registered plus
                // embedded), as a list of uppercase strings. Backs the
                // unknown-module error in lib/06-require.lisp.
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "$AVAILABLE-MODULE-NAMES takes no arguments".to_string(),
                    ));
                }
                let mut out = LispVal::Nil;
                for name in crate::available_module_names(env).into_iter().rev() {
                    out = LispVal::cons(LispVal::string(name), out);
                }
                Ok(out)
            }

            BuiltinFunc::EvalModuleSource => {
                // ($eval-module-source "NAME" "source text...") -- parse and
                // evaluate every top-level form in the source string at the
                // environment ROOT (see Environment::root_of), regardless of
                // the lexical frame `require` is itself running in. Errors
                // propagate as ordinary Lisp errors, prefixed
                // "NAME:line:col: ...".
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "$EVAL-MODULE-SOURCE requires exactly two arguments".to_string(),
                    ));
                }
                let display_name = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    other => {
                        return Err(crate::type_error(format!(
                            "$EVAL-MODULE-SOURCE: expected a string display name, got {}",
                            err_val(other)
                        )));
                    }
                };
                let source = match &args[1] {
                    LispVal::String(s) => s.clone(),
                    other => {
                        return Err(crate::type_error(format!(
                            "$EVAL-MODULE-SOURCE: expected a string source, got {}",
                            err_val(other)
                        )));
                    }
                };
                let root = Environment::root_of(env);
                crate::eval_module_source(&display_name, &source, &root)?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::ReadFile => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "read-file requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "READ-FILE: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let contents = std::fs::read_to_string(path.as_str())
                    .map_err(|e| LispError::Generic(format!("read-file: {e}")))?;
                Ok(LispVal::string(contents))
            }

            BuiltinFunc::ReadFileByte => {
                require_read_fs(env)?;
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "read-file-byte requires exactly two arguments: path offset".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "READ-FILE-BYTE: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let offset = match &args[1] {
                    LispVal::Number(n) if *n >= 0 => *n as u64,
                    _ => {
                        return Err(crate::number_error(
                            &args[1],
                            format!(
                                "READ-FILE-BYTE: offset must be a non-negative integer, got {}",
                                err_val(&args[1])
                            ),
                        ));
                    }
                };
                use std::io::{Read, Seek, SeekFrom};
                let mut file = std::fs::File::open(path.as_str())
                    .map_err(|e| LispError::Generic(format!("read-file-byte: {e}")))?;
                file.seek(SeekFrom::Start(offset))
                    .map_err(|e| LispError::Generic(format!("read-file-byte: seek: {e}")))?;
                let mut buf = [0u8; 1];
                let n = file
                    .read(&mut buf)
                    .map_err(|e| LispError::Generic(format!("read-file-byte: {e}")))?;
                if n == 0 {
                    Ok(LispVal::Nil)
                } else {
                    Ok(LispVal::Number(buf[0] as i64))
                }
            }

            BuiltinFunc::ReadFileSection => {
                // (read-file-section path offset len) — read up to LEN bytes at
                // OFFSET and decode them as UTF-8 STRICTLY (issue #359): invalid
                // bytes signal an error rather than the silent U+FFFD coercion
                // epic #253 bans. Use READ-FILE-SECTION-LOSSY for
                // replacement-character decoding, or READ-FILE-SECTION-BYTES to
                // get the raw bytes and cross the text boundary yourself.
                require_read_fs(env)?;
                let buf = read_file_section_bytes("READ-FILE-SECTION", args)?;
                match String::from_utf8(buf) {
                    Ok(s) => Ok(LispVal::string(s)),
                    Err(e) => {
                        let ue = e.utf8_error();
                        let total = e.as_bytes().len();
                        Err(LispError::Generic(format!(
                            "READ-FILE-SECTION: invalid UTF-8 at byte offset {} of {} ({}); use READ-FILE-SECTION-LOSSY for replacement-character decoding or READ-FILE-SECTION-BYTES for the raw bytes",
                            ue.valid_up_to(),
                            total,
                            match ue.error_len() {
                                Some(n) => format!("invalid {n}-byte sequence"),
                                None => "truncated sequence at end of input".to_string(),
                            }
                        )))
                    }
                }
            }

            BuiltinFunc::ReadFileSectionLossy => {
                // (read-file-section-lossy path offset len) — the explicit
                // opt-in to lossy UTF-8 decoding: invalid bytes become U+FFFD,
                // mirroring TEXT:UTF8->STRING-LOSSY (issue #359).
                require_read_fs(env)?;
                let buf = read_file_section_bytes("READ-FILE-SECTION-LOSSY", args)?;
                Ok(LispVal::string(String::from_utf8_lossy(&buf).into_owned()))
            }

            BuiltinFunc::ReadFileSectionBytes => {
                // (read-file-section-bytes path offset len) — the raw bytes as
                // a dense u8 array (the epic #253 byte-vector surface; a
                // byte is a `u8`, not a Char, since #818), no text decoding
                // at all. Cross the boundary explicitly with
                // TEXT:UTF8->STRING / -LOSSY or feed a codec (issue #359).
                require_read_fs(env)?;
                let buf = read_file_section_bytes("READ-FILE-SECTION-BYTES", args)?;
                bytes_to_array(buf)
            }

            BuiltinFunc::WriteFile => {
                require_create_fs(env)?;
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "write-file requires exactly two arguments: path content".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "WRITE-FILE: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let content = match &args[1] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "WRITE-FILE: content must be a string, got {}",
                            err_val(&args[1])
                        )));
                    }
                };
                std::fs::write(path.as_str(), content.as_bytes())
                    .map_err(|e| LispError::Generic(format!("write-file: {e}")))?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            // ── File metadata predicates ────────────────────────────────────
            BuiltinFunc::FileExistsP => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "file-exists-p requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-EXISTS-P: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                if std::path::Path::new(path.as_str()).exists() {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::DirectoryP => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "directory-p requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "DIRECTORY-P: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                if std::path::Path::new(path.as_str()).is_dir() {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FileP => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "file-p requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-P: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                if std::path::Path::new(path.as_str()).is_file() {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FileReadableP => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "file-readable-p requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-READABLE-P: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                // Opening for read is the most reliable check with std-only.
                if std::fs::File::open(path.as_str()).is_ok() {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FileWritableP => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "file-writable-p requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-WRITABLE-P: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let writable = std::fs::metadata(path.as_str())
                    .map(|m| !m.permissions().readonly())
                    .unwrap_or(false);
                if writable {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FileExecutableP => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "file-executable-p requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-EXECUTABLE-P: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let executable = std::fs::metadata(path.as_str())
                        .map(|m| m.permissions().mode() & 0o111 != 0)
                        .unwrap_or(false);
                    Ok(if executable {
                        LispVal::Symbol(env.intern_symbol("T"))
                    } else {
                        LispVal::Nil
                    })
                }
                #[cfg(not(unix))]
                {
                    let _ = path;
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::FileSize => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "file-size requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-SIZE: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let size = std::fs::metadata(path.as_str())
                    .map_err(|e| LispError::Generic(format!("file-size: {e}")))?
                    .len();
                Ok(LispVal::Number(size as i64))
            }

            BuiltinFunc::DirectoryFiles => {
                require_read_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "directory-files requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "DIRECTORY-FILES: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                let mut names: Vec<String> = std::fs::read_dir(path.as_str())
                    .map_err(|e| LispError::Generic(format!("directory-files: {e}")))?
                    .filter_map(|entry| entry.ok().and_then(|e| e.file_name().into_string().ok()))
                    .collect();
                names.sort();
                let list = names.into_iter().rev().fold(LispVal::Nil, |cdr, name| {
                    LispVal::cons(LispVal::string(name), cdr)
                });
                Ok(list)
            }

            BuiltinFunc::FileNewerP => {
                require_read_fs(env)?;
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "file-newer-p requires exactly two arguments: path1 path2".to_string(),
                    ));
                }
                let (p1, p2) = match (&args[0], &args[1]) {
                    (LispVal::String(a), LispVal::String(b)) => (a.clone(), b.clone()),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FILE-NEWER-P: both arguments must be strings, got {} and {}",
                            err_val(&args[0]),
                            err_val(&args[1])
                        )));
                    }
                };
                let mtime1 = std::fs::metadata(p1.as_str())
                    .and_then(|m| m.modified())
                    .map_err(|e| LispError::Generic(format!("file-newer-p: {p1}: {e}")))?;
                let mtime2 = std::fs::metadata(p2.as_str())
                    .and_then(|m| m.modified())
                    .map_err(|e| LispError::Generic(format!("file-newer-p: {p2}: {e}")))?;
                if mtime1 > mtime2 {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            // ── File mutation ───────────────────────────────────────────────
            BuiltinFunc::Chmod => {
                require_create_fs(env)?;
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "chmod requires exactly two arguments: path mode".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "CHMOD: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                // Mode: integer (use directly) or octal string like "755".
                let mode: u32 = match &args[1] {
                    LispVal::Number(n) if *n >= 0 => *n as u32,
                    LispVal::String(s) => u32::from_str_radix(s, 8).map_err(|_| {
                        LispError::Generic(format!("chmod: cannot parse \"{s}\" as an octal mode"))
                    })?,
                    _ => {
                        return Err(crate::type_error(format!(
                            "CHMOD: mode must be an integer or octal string, got {}",
                            err_val(&args[1])
                        )));
                    }
                };
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let perms = std::fs::Permissions::from_mode(mode);
                    std::fs::set_permissions(path.as_str(), perms)
                        .map_err(|e| LispError::Generic(format!("chmod: {e}")))?;
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                }
                #[cfg(not(unix))]
                {
                    let _ = (path, mode);
                    Err(LispError::Generic(
                        "chmod is only supported on Unix platforms".to_string(),
                    ))
                }
            }

            BuiltinFunc::CreateDirectory => {
                require_create_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "create-directory requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "CREATE-DIRECTORY: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                std::fs::create_dir_all(path.as_str())
                    .map_err(|e| LispError::Generic(format!("create-directory: {e}")))?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::DeleteFile => {
                require_create_fs(env)?;
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "delete-file requires exactly one argument".to_string(),
                    ));
                }
                let path = match &args[0] {
                    LispVal::String(s) => s.clone(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "DELETE-FILE: path must be a string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                std::fs::remove_file(path.as_str())
                    .map_err(|e| LispError::Generic(format!("delete-file: {e}")))?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::RenameFile => {
                // Renaming both observes the source path (existence probing
                // via error messages) and mutates the filesystem, so it
                // needs READ-FS in addition to CREATE-FS (issue #273).
                require_read_fs(env)?;
                require_create_fs(env)?;
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "rename-file requires exactly two arguments: from to".to_string(),
                    ));
                }
                let (from, to) = match (&args[0], &args[1]) {
                    (LispVal::String(a), LispVal::String(b)) => (a.clone(), b.clone()),
                    _ => {
                        return Err(crate::type_error(format!(
                            "RENAME-FILE: both arguments must be strings, got {} and {}",
                            err_val(&args[0]),
                            err_val(&args[1])
                        )));
                    }
                };
                std::fs::rename(from.as_str(), to.as_str())
                    .map_err(|e| LispError::Generic(format!("rename-file: {e}")))?;
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            // ── Temp filesystem ─────────────────────────────────────────────
            BuiltinFunc::MakeTempFile => {
                require_temp_fs(env)?;
                super::builtins_os::require_host("MAKE-TEMP-FILE")?;
                let prefix = match args.first() {
                    Some(LispVal::String(s)) => s.to_string(),
                    None => String::new(),
                    Some(other) => {
                        return Err(crate::type_error(format!(
                            "MAKE-TEMP-FILE: optional prefix must be a string, got {}",
                            err_val(other)
                        )));
                    }
                };
                if prefix.contains(['/', '\\', '\0']) || prefix.contains("..") {
                    return Err(crate::type_error(
                        "temp prefix must be a plain name without path separators or '..'"
                            .to_string(),
                    ));
                }
                let path = make_temp_path(&prefix, "");
                // Create the file atomically; fail if it somehow already exists.
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| LispError::Generic(format!("make-temp-file: {e}")))?;
                Ok(LispVal::string(path.to_string_lossy().into_owned()))
            }

            BuiltinFunc::MakeTempDirectory => {
                require_temp_fs(env)?;
                super::builtins_os::require_host("MAKE-TEMP-DIRECTORY")?;
                let prefix = match args.first() {
                    Some(LispVal::String(s)) => s.to_string(),
                    None => String::new(),
                    Some(other) => {
                        return Err(crate::type_error(format!(
                            "MAKE-TEMP-DIRECTORY: optional prefix must be a string, got {}",
                            err_val(other)
                        )));
                    }
                };
                if prefix.contains(['/', '\\', '\0']) || prefix.contains("..") {
                    return Err(crate::type_error(
                        "temp prefix must be a plain name without path separators or '..'"
                            .to_string(),
                    ));
                }
                let path = make_temp_path(&prefix, "");
                std::fs::create_dir(&path)
                    .map_err(|e| LispError::Generic(format!("make-temp-directory: {e}")))?;
                Ok(LispVal::string(path.to_string_lossy().into_owned()))
            }

            // Condition flags
            BuiltinFunc::SetFlag => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "set-flag requires exactly one argument".to_string(),
                    ));
                }
                let flag_name = match &args[0] {
                    LispVal::Symbol(s) => s.borrow().name.clone(),
                    LispVal::String(s) => s.to_string(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "SET-FLAG: expected a symbol or string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                env.set_flag(&flag_name);
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::ClearFlag => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "clear-flag requires exactly one argument".to_string(),
                    ));
                }
                let flag_name = match &args[0] {
                    LispVal::Symbol(s) => s.borrow().name.clone(),
                    LispVal::String(s) => s.to_string(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "CLEAR-FLAG: expected a symbol or string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                env.clear_flag(&flag_name);
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::FlagSetP => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "flag-set-p requires exactly one argument".to_string(),
                    ));
                }
                let flag_name = match &args[0] {
                    LispVal::Symbol(s) => s.borrow().name.clone(),
                    LispVal::String(s) => s.to_string(),
                    _ => {
                        return Err(crate::type_error(format!(
                            "FLAG-SET-P: expected a symbol or string, got {}",
                            err_val(&args[0])
                        )));
                    }
                };
                if env.flag_set(&flag_name) {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }

            BuiltinFunc::ClearAllFlags => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "clear-all-flags takes no arguments".to_string(),
                    ));
                }
                env.clear_all_flags();
                Ok(LispVal::Symbol(env.intern_symbol("T")))
            }

            BuiltinFunc::KernelFuelSet => {
                // (kernel-fuel-set! n-or-nil) — arm/disarm the current
                // thread's kernel step budget; returns the previous state
                // (a count or NIL) so callers can restore it on exit.
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "kernel-fuel-set! takes exactly one argument (a non-negative integer or nil)"
                            .to_string(),
                    ));
                }
                let requested = match &args[0] {
                    LispVal::Nil => None,
                    LispVal::Number(n) if *n >= 0 => Some(*n as u64),
                    other => {
                        return Err(crate::number_error(
                            other,
                            format!(
                                "KERNEL-FUEL-SET!: expected a non-negative integer or nil, got {}",
                                err_val(other)
                            ),
                        ));
                    }
                };
                let previous =
                    crate::evaluator::core::fuel_set_from_lisp(requested).map_err(|()| {
                        LispError::Generic(
                            "kernel-fuel-set!: cannot widen or disarm inside a fuel fence"
                                .to_string(),
                        )
                    })?;
                match previous {
                    Some(prev) => Ok(LispVal::Number(prev.min(i64::MAX as u64) as i64)),
                    None => Ok(LispVal::Nil),
                }
            }

            BuiltinFunc::KernelFuelRemaining => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "kernel-fuel-remaining takes no arguments".to_string(),
                    ));
                }
                match crate::evaluator::kernel_fuel_remaining() {
                    Some(n) => Ok(LispVal::Number(n.min(i64::MAX as u64) as i64)),
                    None => Ok(LispVal::Nil),
                }
            }

            BuiltinFunc::ReadAllPositioned => {
                // (read-all-positioned "src") — parse every top-level form in
                // the string, returning a list of (form line col) triples
                // with 1-based reader positions (issue #171 phase 2a: the
                // substrate for SGREP-FILE's file:line hits). Pure parsing:
                // no capability required; pair with READ-FILE (READ-FS) to
                // read source from disk. Honors the environment's reader
                // depth limit like the other evaluator-facing entry points.
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "read-all-positioned takes exactly one argument (a string)".to_string(),
                    ));
                }
                let LispVal::String(src) = &args[0] else {
                    return Err(crate::type_error(format!(
                        "READ-ALL-POSITIONED: expected a string, got {}",
                        err_val(&args[0])
                    )));
                };
                let src = crate::reader::strip_shebang(src);
                let limit = env.reader_depth_limit();
                let mut triples: Vec<LispVal> = Vec::new();
                let mut rest = src;
                loop {
                    rest = crate::reader::skip_ws(rest);
                    let offset = src.len() - rest.len();
                    match crate::reader::read_next_with_depth_limit_in_source(
                        src, offset, rest, env, limit,
                    ) {
                        Ok(None) => break,
                        Ok(Some((form, rem))) => {
                            let (line, col) = crate::reader::position_of(src, offset);
                            triples.push(vec_to_list(vec![
                                form,
                                LispVal::Number(line as i64),
                                LispVal::Number(col as i64),
                            ]));
                            rest = rem;
                        }
                        Err((err_offset, detail)) => {
                            return Err(LispError::Generic(crate::reader::format_parse_error(
                                src,
                                offset + err_offset,
                                &detail,
                            )));
                        }
                    }
                }
                let mut out = LispVal::Nil;
                for t in triples.into_iter().rev() {
                    out = LispVal::cons(t, out);
                }
                Ok(out)
            }

            // Capabilities / features (read-only from Lisp)
            BuiltinFunc::FeatureEnabledP => {
                // Mask-aware (#320): inside a WITH-CAPABILITIES extent an
                // attenuated capability reads as disabled, so the Lisp-level
                // capability introspection follows the dynamic fence.
                let name = feature_name_arg(args, "feature-enabled-p")?;
                if env.feature_enabled(&name) && crate::evaluator::core::cap_mask_allows(&name) {
                    Ok(LispVal::Symbol(env.intern_symbol("T")))
                } else {
                    Ok(LispVal::Nil)
                }
            }
            BuiltinFunc::HostFeatures => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "host-features takes no arguments".to_string(),
                    ));
                }
                let mut names = env.reader_features_list();
                names.sort();
                Ok(names.into_iter().rev().fold(LispVal::Nil, |cdr, n| {
                    LispVal::cons(LispVal::Symbol(env.intern_symbol(&n)), cdr)
                }))
            }
            BuiltinFunc::Features => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "features takes no arguments".to_string(),
                    ));
                }
                let mut names = env.features_list();
                names.sort();
                let list = names.into_iter().rev().fold(LispVal::Nil, |cdr, n| {
                    LispVal::cons(LispVal::string(n), cdr)
                });
                Ok(list)
            }
            BuiltinFunc::Shell => apply_shell(args, env),
            BuiltinFunc::TheEnvironment => {
                if !args.is_empty() {
                    return Err(crate::argument_count_error(
                        "the-environment takes no arguments".to_string(),
                    ));
                }
                Ok(LispVal::Environment(env.clone()))
            }
            BuiltinFunc::MakeEnvironment => match args.len() {
                0 => Ok(LispVal::Environment(Environment::new_with_builtins())),
                1 => {
                    if let LispVal::Environment(parent) = &args[0] {
                        Ok(LispVal::Environment(Environment::new_made_child(parent)))
                    } else {
                        Err(crate::type_error(format!(
                            "MAKE-ENVIRONMENT: argument must be an environment, got {}",
                            err_val(&args[0])
                        )))
                    }
                }
                _ => Err(crate::argument_count_error(
                    "make-environment takes 0 or 1 arguments".to_string(),
                )),
            },
            BuiltinFunc::Optimize => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "optimize takes exactly one argument".to_string(),
                    ));
                }
                Ok(crate::optimizer::optimize(&args[0]))
            }
            // ── Arrays ─────────────────────────────────────────────────────
            BuiltinFunc::MakeArray => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "array takes exactly one argument".to_string(),
                    ));
                }
                const MAX_ARRAY: i64 = 16 * 1024 * 1024; // 16 M elements
                let n = match &args[0] {
                    LispVal::Number(n) if *n >= 0 && *n <= MAX_ARRAY => *n as usize,
                    LispVal::Number(n) if *n > MAX_ARRAY => {
                        return Err(crate::range_error(format!(
                            "array: size {n} exceeds maximum of {MAX_ARRAY}"
                        )));
                    }
                    _ => {
                        return Err(crate::number_error(
                            &args[0],
                            format!(
                                "ARRAY: size must be a non-negative integer, got {}",
                                err_val(&args[0])
                            ),
                        ));
                    }
                };
                let v = vec![LispVal::Nil; n];
                Ok(LispVal::Array(Shared::new(SharedCell::new(v))))
            }
            BuiltinFunc::ArrayFetch => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "aref/fetch takes exactly two arguments".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Array(a) => {
                        let idx = match &args[1] {
                            LispVal::Number(n) if *n >= 0 => *n as usize,
                            _ => {
                                return Err(crate::number_error(
                                    &args[1],
                                    format!(
                                        "AREF/FETCH: index must be a non-negative integer, got {}",
                                        err_val(&args[1])
                                    ),
                                ));
                            }
                        };
                        let v = a.borrow();
                        if idx >= v.len() {
                            return Err(crate::range_error(format!(
                                "aref/fetch: index {idx} out of bounds (length {})",
                                v.len()
                            )));
                        }
                        Ok(v[idx].clone())
                    }
                    LispVal::TypedArray(a) => {
                        let idx = match &args[1] {
                            LispVal::Number(n) if *n >= 0 => *n as usize,
                            _ => {
                                return Err(crate::number_error(
                                    &args[1],
                                    format!(
                                        "AREF/FETCH: index must be a non-negative integer, got {}",
                                        err_val(&args[1])
                                    ),
                                ));
                            }
                        };
                        a.get(idx).ok_or_else(|| {
                            crate::range_error(format!(
                                "aref/fetch: index {idx} out of bounds (length {})",
                                a.len()
                            ))
                        })
                    }
                    _ => Err(crate::type_error(format!(
                        "AREF/FETCH: first argument must be an array, got {}",
                        err_val(&args[0])
                    ))),
                }
            }
            BuiltinFunc::ArrayStore => {
                if args.len() != 3 {
                    return Err(crate::argument_count_error(
                        "store takes exactly three arguments".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Array(a) => {
                        let idx = match &args[1] {
                            LispVal::Number(n) if *n >= 0 => *n as usize,
                            _ => {
                                return Err(crate::number_error(
                                    &args[1],
                                    format!(
                                        "STORE: index must be a non-negative integer, got {}",
                                        err_val(&args[1])
                                    ),
                                ));
                            }
                        };
                        let val = args[2].clone();
                        let mut v = a.borrow_mut();
                        if idx >= v.len() {
                            return Err(crate::range_error(format!(
                                "store: index {idx} out of bounds (length {})",
                                v.len()
                            )));
                        }
                        v[idx] = val.clone();
                        Ok(val)
                    }
                    LispVal::TypedArray(a) => {
                        let idx = match &args[1] {
                            LispVal::Number(n) if *n >= 0 => *n as usize,
                            _ => {
                                return Err(crate::number_error(
                                    &args[1],
                                    format!(
                                        "STORE: index must be a non-negative integer, got {}",
                                        err_val(&args[1])
                                    ),
                                ));
                            }
                        };
                        let val = args[2].clone();
                        a.set(idx, &val).map_err(|e| {
                            if e == a.store_error(&val) {
                                crate::type_error(e)
                            } else {
                                crate::range_error(e)
                            }
                        })?;
                        Ok(val)
                    }
                    _ => Err(crate::type_error(format!(
                        "STORE: first argument must be an array, got {}",
                        err_val(&args[0])
                    ))),
                }
            }
            BuiltinFunc::ArrayLength => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "array-length* takes exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Array(a) => Ok(LispVal::Number(a.borrow().len() as i64)),
                    LispVal::TypedArray(a) => Ok(LispVal::Number(a.len() as i64)),
                    _ => Err(crate::type_error(format!(
                        "ARRAY-LENGTH*: argument must be an array, got {}",
                        err_val(&args[0])
                    ))),
                }
            }
            BuiltinFunc::MakeTypedArray => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "typed-array takes exactly two arguments (n elem-type)".to_string(),
                    ));
                }
                const MAX_ARRAY: i64 = 16 * 1024 * 1024; // 16 M elements, matching MakeArray
                let n = match &args[0] {
                    LispVal::Number(n) if *n >= 0 && *n <= MAX_ARRAY => *n as usize,
                    LispVal::Number(n) if *n > MAX_ARRAY => {
                        return Err(crate::range_error(format!(
                            "typed-array: size {n} exceeds maximum of {MAX_ARRAY}"
                        )));
                    }
                    _ => {
                        return Err(crate::number_error(
                            &args[0],
                            format!(
                                "TYPED-ARRAY: size must be a non-negative integer, got {}",
                                err_val(&args[0])
                            ),
                        ));
                    }
                };
                let elem = match &args[1] {
                    LispVal::Symbol(s) => {
                        let name = &s.borrow().name;
                        ElemTy::from_name(name).ok_or_else(|| {
                            crate::type_error(format!(
                                "TYPED-ARRAY: unknown element type '{name}', expected \
                                 'int64, 'float64, 'float32 or a declared width ('s8 .. 'u64)"
                            ))
                        })?
                    }
                    other => {
                        return Err(crate::type_error(format!(
                            "TYPED-ARRAY: element type must be a symbol, got {}",
                            err_val(other)
                        )));
                    }
                };
                Ok(LispVal::TypedArray(Shared::new(TypedArrayObj::new(
                    elem, n,
                ))))
            }
            // Elementwise SIMD array ops (issue: JIT SIMD array-op family):
            // out-param, wrapping, iterating min(len out, len a, len b). This
            // is the tree-walker's reference implementation — the typed JIT
            // compiles the same semantics to a vectorized native loop
            // (`Core::ArrayMap2`) and a scalar Core-interpreter fallback
            // (`src/jit/runtime.rs::array_map2`); all three must agree
            // bit-for-bit (elementwise ops have no reduction/reassociation).
            BuiltinFunc::ArrayAddBang | BuiltinFunc::ArraySubBang | BuiltinFunc::ArrayMulBang => {
                let name = match builtin {
                    BuiltinFunc::ArrayAddBang => "array-add!",
                    BuiltinFunc::ArraySubBang => "array-sub!",
                    _ => "array-mul!",
                };
                if args.len() != 3 {
                    return Err(crate::argument_count_error(format!(
                        "{name}: takes exactly three arguments (out a b)"
                    )));
                }
                let (Some(out), Some(a), Some(b)) = (
                    ElemArray::of(&args[0]),
                    ElemArray::of(&args[1]),
                    ElemArray::of(&args[2]),
                ) else {
                    return Err(crate::type_error(format!(
                        "{name}: all three arguments must be arrays"
                    )));
                };
                out.refuse_sized(name)?;
                a.refuse_sized(name)?;
                b.refuse_sized(name)?;
                let min_len = out.len().min(a.len()).min(b.len());
                for i in 0..min_len {
                    // Short-lived borrows, one statement each: `out` may
                    // alias `a` and/or `b` (e.g. `(array-add! v v w)`), and
                    // each element only ever depends on its OWN index, so
                    // reading both operands before writing `out[i]` is
                    // sufficient — no need to hold any borrow across the
                    // whole loop.
                    let x = a.get(i);
                    let y = b.get(i);
                    let r = match (&x, &y) {
                        (LispVal::Number(xi), LispVal::Number(yi)) => {
                            let ri = match builtin {
                                BuiltinFunc::ArrayAddBang => xi.wrapping_add(*yi),
                                BuiltinFunc::ArraySubBang => xi.wrapping_sub(*yi),
                                _ => xi.wrapping_mul(*yi),
                            };
                            LispVal::Number(ri)
                        }
                        (LispVal::Float(xf), LispVal::Float(yf)) => {
                            let rf = match builtin {
                                BuiltinFunc::ArrayAddBang => xf + yf,
                                BuiltinFunc::ArraySubBang => xf - yf,
                                _ => xf * yf,
                            };
                            LispVal::Float(rf)
                        }
                        (LispVal::Float32(xf), LispVal::Float32(yf)) => {
                            let rf = match builtin {
                                BuiltinFunc::ArrayAddBang => xf + yf,
                                BuiltinFunc::ArraySubBang => xf - yf,
                                _ => xf * yf,
                            };
                            LispVal::Float32(rf)
                        }
                        _ => {
                            return Err(LispError::Generic(format!(
                                "{name}: elements at index {i} are not the same numeric type ({} vs {})",
                                err_val(&x),
                                err_val(&y)
                            )));
                        }
                    };
                    out.set(i, r, name)?;
                }
                Ok(args[0].clone())
            }
            // Array reductions (tree-walker reference). int64 elements: a
            // wrapping sum (associative, exact in any order). If any element
            // is a float (and all are numeric) the reduction is float64, with
            // the Fortran `SUM` contract: the result approximates the
            // mathematical sum and the addition order is UNSPECIFIED. This
            // implementation uses `crate::f64_reduce_by` (8 strided lanes,
            // balanced combine, in-order tail) — the same shape the typed
            // JIT's tiers use, so they happen to agree bit-for-bit; that is
            // an implementation property, not a guarantee. Dot rounds each
            // product (no FMA) and reduces the products the same way.
            // float32 operands (issue #425) reduce in `f32` with
            // `crate::f32_reduce_by` unless a float64 is involved.
            // The rest of the elementwise family (#394): tree-walker
            // reference for `Core::ArrayOp` (`runtime.rs::array_op`), which
            // every typed tier calls. Same contract as above: out-param,
            // `min(len)` of the array operands, int64 wraps. `array-div!` is
            // float-only (int64 division would need a divide-by-zero
            // story); `array-fma!` on floats is fused (`mul_add`, one
            // rounding in the operands' own precision).
            BuiltinFunc::ArrayDivBang
            | BuiltinFunc::ArrayScaleBang
            | BuiltinFunc::ArrayFmaBang
            | BuiltinFunc::ArrayNegBang => {
                let (name, arity, shape) = match builtin {
                    BuiltinFunc::ArrayDivBang => ("array-div!", 3, "(out a b)"),
                    BuiltinFunc::ArrayScaleBang => ("array-scale!", 3, "(out a s)"),
                    BuiltinFunc::ArrayFmaBang => ("array-fma!", 4, "(out a b c)"),
                    _ => ("array-neg!", 2, "(out a)"),
                };
                if args.len() != arity {
                    return Err(crate::argument_count_error(format!(
                        "{name}: takes exactly {arity} arguments {shape}"
                    )));
                }
                let scale = matches!(builtin, BuiltinFunc::ArrayScaleBang);
                let mut arrays = Vec::with_capacity(arity);
                for (i, a) in args.iter().enumerate() {
                    if scale && i == 2 {
                        continue;
                    }
                    match ElemArray::of(a) {
                        Some(arr) => {
                            arr.refuse_sized(name)?;
                            arrays.push(arr)
                        }
                        None => {
                            return Err(crate::type_error(format!(
                                "{name}: {shape} -- every operand but the scale factor must be an array"
                            )));
                        }
                    }
                }
                let min_len = arrays.iter().map(|a| a.len()).min().unwrap_or(0);
                for i in 0..min_len {
                    // Read every input before writing `out[i]` (`out` may
                    // alias an input; each element depends only on index i).
                    let mut xs: Vec<LispVal> = arrays[1..].iter().map(|a| a.get(i)).collect();
                    if scale {
                        xs.push(args[2].clone());
                    }
                    let ints: Option<Vec<i64>> = xs
                        .iter()
                        .map(|x| match x {
                            LispVal::Number(n) => Some(*n),
                            _ => None,
                        })
                        .collect();
                    let floats: Option<Vec<f64>> = xs
                        .iter()
                        .map(|x| match x {
                            LispVal::Float(f) => Some(*f),
                            _ => None,
                        })
                        .collect();
                    let f32s: Option<Vec<f32>> = xs
                        .iter()
                        .map(|x| match x {
                            LispVal::Float32(f) => Some(*f),
                            _ => None,
                        })
                        .collect();
                    let r = match (builtin, ints, floats, f32s) {
                        (BuiltinFunc::ArrayDivBang, _, Some(f), _) => LispVal::Float(f[0] / f[1]),
                        (BuiltinFunc::ArrayDivBang, _, _, Some(f)) => LispVal::Float32(f[0] / f[1]),
                        (BuiltinFunc::ArrayDivBang, Some(_), _, _) => {
                            return Err(LispError::Generic(format!(
                                "{name}: float elements only; int64 division is not supported \
                                 (index {i})"
                            )));
                        }
                        (BuiltinFunc::ArrayScaleBang, Some(n), _, _) => {
                            LispVal::Number(n[0].wrapping_mul(n[1]))
                        }
                        (BuiltinFunc::ArrayScaleBang, _, Some(f), _) => LispVal::Float(f[0] * f[1]),
                        (BuiltinFunc::ArrayScaleBang, _, _, Some(f)) => {
                            LispVal::Float32(f[0] * f[1])
                        }
                        (BuiltinFunc::ArrayFmaBang, Some(n), _, _) => {
                            LispVal::Number(n[0].wrapping_mul(n[1]).wrapping_add(n[2]))
                        }
                        (BuiltinFunc::ArrayFmaBang, _, Some(f), _) => {
                            LispVal::Float(f[0].mul_add(f[1], f[2]))
                        }
                        (BuiltinFunc::ArrayFmaBang, _, _, Some(f)) => {
                            LispVal::Float32(f[0].mul_add(f[1], f[2]))
                        }
                        (BuiltinFunc::ArrayNegBang, Some(n), _, _) => {
                            LispVal::Number(n[0].wrapping_neg())
                        }
                        (BuiltinFunc::ArrayNegBang, _, Some(f), _) => LispVal::Float(-f[0]),
                        (BuiltinFunc::ArrayNegBang, _, _, Some(f)) => LispVal::Float32(-f[0]),
                        _ => {
                            return Err(LispError::Generic(format!(
                                "{name}: operands at index {i} are not all int64, all float64 or all float32 ({})",
                                xs.iter().map(err_val).collect::<Vec<_>>().join(" vs ")
                            )));
                        }
                    };
                    arrays[0].set(i, r, name)?;
                }
                Ok(args[0].clone())
            }
            BuiltinFunc::ArraySum => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "array-sum: takes exactly one argument".to_string(),
                    ));
                }
                match reduce_operand("array-sum", &args[0])? {
                    ReduceNums::I(v) => Ok(LispVal::Number(
                        v.iter().fold(0i64, |acc, x| acc.wrapping_add(*x)),
                    )),
                    ReduceNums::F32(v) => {
                        Ok(LispVal::Float32(crate::f32_reduce_by(v.len(), |i| v[i])))
                    }
                    ReduceNums::F(v) => Ok(LispVal::Float(crate::f64_reduce_by(v.len(), |i| v[i]))),
                }
            }
            BuiltinFunc::ArrayDot => {
                if args.len() != 2 {
                    return Err(crate::argument_count_error(
                        "array-dot: takes exactly two arguments".to_string(),
                    ));
                }
                let a = reduce_operand("array-dot", &args[0])?;
                let b = reduce_operand("array-dot", &args[1])?;
                match (a, b) {
                    (ReduceNums::I(x), ReduceNums::I(y)) => {
                        let n = x.len().min(y.len());
                        let mut acc: i64 = 0;
                        for i in 0..n {
                            acc = acc.wrapping_add(x[i].wrapping_mul(y[i]));
                        }
                        Ok(LispVal::Number(acc))
                    }
                    // float32 contagion (issue #425): f32 products and an
                    // f32 reduction unless a float64 is involved.
                    (a @ (ReduceNums::F32(_) | ReduceNums::I(_)), b)
                        if !matches!(b, ReduceNums::F(_)) =>
                    {
                        let (x, y) = (a.into_f32(), b.into_f32());
                        let n = x.len().min(y.len());
                        Ok(LispVal::Float32(crate::f32_reduce_by(n, |i| x[i] * y[i])))
                    }
                    (a, b) => {
                        let (x, y) = (a.into_f64(), b.into_f64());
                        let n = x.len().min(y.len());
                        Ok(LispVal::Float(crate::f64_reduce_by(n, |i| x[i] * y[i])))
                    }
                }
            }
            BuiltinFunc::Length => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "length takes exactly one argument".to_string(),
                    ));
                }
                // CL-style polymorphic length: proper lists, strings (in
                // characters, matching STRING-LENGTH*), and arrays (issue #245).
                match &args[0] {
                    LispVal::String(s) => Ok(LispVal::Number(s.char_count() as i64)),
                    LispVal::Array(a) => Ok(LispVal::Number(a.borrow().len() as i64)),
                    LispVal::TypedArray(a) => Ok(LispVal::Number(a.len() as i64)),
                    // 0.3 census: hash tables too — one LENGTH for every
                    // sized collection.
                    LispVal::HashTable(h) => Ok(LispVal::Number(h.borrow().len() as i64)),
                    other => Ok(LispVal::Number(proper_list_len(other)? as i64)),
                }
            }
            BuiltinFunc::ListToArray => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "list->array takes exactly one argument".to_string(),
                    ));
                }
                Ok(LispVal::Array(Shared::new(SharedCell::new(list_to_vec(
                    &args[0],
                )?))))
            }
            BuiltinFunc::ArrayToList => {
                if args.len() != 1 {
                    return Err(crate::argument_count_error(
                        "array->list takes exactly one argument".to_string(),
                    ));
                }
                match &args[0] {
                    LispVal::Array(a) => Ok(vec_to_list(a.borrow().clone())),
                    LispVal::TypedArray(a) => {
                        let items: Vec<LispVal> = (0..a.len()).map(|i| a.get(i).unwrap()).collect();
                        Ok(vec_to_list(items))
                    }
                    _ => Err(crate::type_error(format!(
                        "ARRAY->LIST: argument must be an array, got {}",
                        err_val(&args[0])
                    ))),
                }
            }

            // ── Concurrency primitives (concurrency feature) ─────────────────
            #[cfg(feature = "concurrency")]
            BuiltinFunc::MakeChannel => apply_make_channel(args),
            #[cfg(feature = "concurrency")]
            BuiltinFunc::SpawnProcess => apply_spawn(args, env),
            #[cfg(feature = "concurrency")]
            BuiltinFunc::ChannelSend => apply_channel_send(args, env),
            #[cfg(feature = "concurrency")]
            BuiltinFunc::ChannelRecv => apply_channel_recv(args, env),
            #[cfg(feature = "concurrency")]
            BuiltinFunc::ChannelRecvTimeout => apply_channel_recv_timeout(args, env),
            #[cfg(feature = "concurrency")]
            BuiltinFunc::CloneInterpreter => apply_clone_interpreter(args, env),
        },
        LispVal::Lambda(lambda) => {
            // Fast path: a compiled fixed-arity lambda with no dynamic
            // parameter gets the same slot frame (issue #200 M3) the compiled
            // TCO path in `exec_step` builds — one Vec instead of a per-call
            // hash map. Everything else takes the general path below.
            if let Some(compiled) = &lambda.compiled
                && lambda.rest_param_id.is_none()
                && lambda.params.len() == args.len()
                && !super::compile::lambda_params_dynamic(lambda)
            {
                let new_env = Environment::new_child_with_slots(
                    &lambda.env,
                    lambda.param_routing.clone(),
                    crate::environment::slot_vec_from(args),
                );
                new_env.set_horizon(lambda.elaborated_at);
                // The body runs in a new run while this caller waits: one
                // pending-call unit, taken here and known to that run (#820).
                let _unit = super::core::CallUnit::take()?;
                return super::compile::exec_held(compiled, &new_env, true);
            }
            // Create new environment with:
            // - Lexical parent: lambda.env (captured closure environment)
            // - Dynamic parent: env (caller's environment for dynamic variable lookup)
            let new_env = Environment::new_child_with_dynamic(&lambda.env, env);
            new_env.set_horizon(lambda.elaborated_at);
            let mut guards: Vec<DynamicBinding> = Vec::new();
            if let Some(rest_param_id) = lambda.rest_param_id {
                if args.len() < lambda.params.len() {
                    return Err(arity_error("lambda", lambda.params.len(), true, args.len()));
                }
                for (id, arg) in lambda.param_ids.iter().zip(args.iter()) {
                    if lambda.dynamic_params.contains(id)
                        && let Some(sym) = new_env.symbol_by_id(*id)
                    {
                        guards.push(DynamicBinding::install(sym, arg.clone()));
                        continue;
                    }
                    new_env.set_id(*id, arg.clone());
                }
                let rest_args = rest_list(args[lambda.params.len()..].to_vec())?;
                if lambda.dynamic_params.contains(&rest_param_id)
                    && let Some(sym) = new_env.symbol_by_id(rest_param_id)
                {
                    guards.push(DynamicBinding::install(sym, rest_args));
                } else {
                    new_env.set_id(rest_param_id, rest_args);
                }
            } else {
                if lambda.params.len() != args.len() {
                    return Err(arity_error(
                        "lambda",
                        lambda.params.len(),
                        false,
                        args.len(),
                    ));
                }
                for (id, arg) in lambda.param_ids.iter().zip(args) {
                    if lambda.dynamic_params.contains(id)
                        && let Some(sym) = new_env.symbol_by_id(*id)
                    {
                        guards.push(DynamicBinding::install(sym, arg.clone()));
                        continue;
                    }
                    new_env.set_id(*id, arg.clone());
                }
            }

            // Use the compiled body when available; fall back to tree-walker.
            // The body runs in a new run while this caller waits: one
            // pending-call unit, taken here and known to that run (#820).
            // Restore dynamic bindings in reverse (LIFO) order so duplicate
            // dynamic parameter names end up back at the original global.
            let _unit = super::core::CallUnit::take()?;
            let result = match &lambda.compiled {
                Some(compiled) => super::compile::exec_held(compiled, &new_env, true),
                None => super::functions::interp_held(&lambda.body, &new_env, true),
            };
            while let Some(g) = guards.pop() {
                drop(g);
            }
            result
        }
        LispVal::Native(f) if super::core::kernel_fuel_armed() => {
            match super::metered::call(f, crate::environment::slot_vec_from(args), env)? {
                Ok(step) => {
                    // The run takes the unit itself if the step enters a body.
                    super::core::check_stack()?;
                    super::functions::trampoline_loop(step)
                }
                Err(args) => f(&args, env),
            }
        }
        LispVal::Native(f) => f(args, env),
        LispVal::Unwrapped(f) => apply(f, args, env),
        // An operative applied to values receives them as its operands, and
        // the environment of the caller (#776).
        LispVal::Vau(_) | LispVal::Fexpr(_) | LispVal::Wrapped(_) => {
            super::core::check_stack()?;
            let args = crate::environment::slot_vec_from(args);
            super::functions::trampoline_loop(apply_values_step(func, args, env)?)
        }
        _ => Err(not_a_function(func, env)),
    }
}

/// The error for applying a non-callable value (issue #521). The value is
/// rendered with the Lisp printer, never Rust `Debug`. A macro says why it
/// cannot be applied, and a bare symbol — a quoted name passed where a
/// function object is needed, as in `(mapcar 'car ...)` — says what the
/// name is bound to, so the fix (`#'car`) is visible from the message.
fn not_a_function(func: &LispVal, env: &Shared<Environment>) -> LispError {
    let msg = match func {
        LispVal::Macro(_) => {
            "Not a function: <macro> (a macro transforms unevaluated code and cannot be applied)"
                .to_string()
        }
        LispVal::Symbol(s) => {
            let name = s.borrow().name.clone();
            match env.get(&name) {
                Some(
                    LispVal::Lambda(_)
                    | LispVal::Builtin(_)
                    | LispVal::Native(_)
                    | LispVal::Fexpr(_)
                    | LispVal::Vau(_)
                    | LispVal::Wrapped(_)
                    | LispVal::Unwrapped(_),
                ) => format!(
                    "Not a function: the symbol {name} (pass the function it names with #'{name})"
                ),
                Some(LispVal::Macro(_)) => format!(
                    "Not a function: the symbol {name}, which names a macro; a macro cannot be applied"
                ),
                Some(_) => format!("Not a function: the symbol {name}"),
                None => format!(
                    "Not a function: the symbol {name}{}",
                    crate::teaching_errors::removed_mutator_suffix(&name)
                ),
            }
        }
        _ => format!("Not a function: {}", err_val(func)),
    };
    crate::type_error(msg)
}

/// Apply a callable to an **owned** argument vector, moving each value into the
/// lambda's environment frame instead of cloning it.
///
/// Called from `eval_application` in `eval_step` for builtin/native callables
/// (the path taken when the head is neither a Lambda nor a Fexpr/Vau/Macro).
/// For `LispVal::Lambda` the args are consumed via `into_iter()`/`drain` so
/// no per-argument clone is needed. All other callables (builtins, natives,
/// fexprs, macros) fall through to [`apply`] via a slice reference.
pub(super) fn apply_owned(
    func: &LispVal,
    args: SmallVec<[LispVal; 4]>,
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match func {
        LispVal::Lambda(lambda) => {
            // Fast path: a compiled fixed-arity lambda with no dynamic
            // parameter gets the same slot frame (issue #200 M3) the compiled
            // TCO path in `exec_step` builds — one Vec instead of a per-call
            // hash map. Everything else takes the general path below.
            if let Some(compiled) = &lambda.compiled
                && lambda.rest_param_id.is_none()
                && lambda.params.len() == args.len()
                && !super::compile::lambda_params_dynamic(lambda)
            {
                let new_env = Environment::new_child_with_slots(
                    &lambda.env,
                    lambda.param_routing.clone(),
                    args,
                );
                new_env.set_horizon(lambda.elaborated_at);
                // The body runs in a new run while this caller waits: one
                // pending-call unit, taken here and known to that run (#820).
                let _unit = super::core::CallUnit::take()?;
                return super::compile::exec_held(compiled, &new_env, true);
            }
            // Create new environment with:
            // - Lexical parent: lambda.env (captured closure environment)
            // - Dynamic parent: env (caller's environment for dynamic variable lookup)
            let new_env = Environment::new_child_with_dynamic(&lambda.env, env);
            new_env.set_horizon(lambda.elaborated_at);
            let mut guards: Vec<DynamicBinding> = Vec::new();
            if let Some(rest_param_id) = lambda.rest_param_id {
                if args.len() < lambda.params.len() {
                    return Err(arity_error("lambda", lambda.params.len(), true, args.len()));
                }
                // Move fixed args into the frame, keep the rest for the &rest list.
                let n_fixed = lambda.params.len();
                let mut args = args;
                for (id, arg) in lambda.param_ids.iter().zip(args.drain(..n_fixed)) {
                    if lambda.dynamic_params.contains(id)
                        && let Some(sym) = new_env.symbol_by_id(*id)
                    {
                        guards.push(DynamicBinding::install(sym, arg));
                        continue;
                    }
                    new_env.set_id(*id, arg);
                }
                let rest_args = rest_list(args.into_vec())?;
                if lambda.dynamic_params.contains(&rest_param_id)
                    && let Some(sym) = new_env.symbol_by_id(rest_param_id)
                {
                    guards.push(DynamicBinding::install(sym, rest_args));
                } else {
                    new_env.set_id(rest_param_id, rest_args);
                }
            } else {
                if lambda.params.len() != args.len() {
                    return Err(arity_error(
                        "lambda",
                        lambda.params.len(),
                        false,
                        args.len(),
                    ));
                }
                // Move every arg directly into the frame — no clone.
                for (id, arg) in lambda.param_ids.iter().zip(args) {
                    if lambda.dynamic_params.contains(id)
                        && let Some(sym) = new_env.symbol_by_id(*id)
                    {
                        guards.push(DynamicBinding::install(sym, arg));
                        continue;
                    }
                    new_env.set_id(*id, arg);
                }
            }
            // Use the compiled body when available; fall back to tree-walker.
            // The body runs in a new run while this caller waits: one
            // pending-call unit, taken here and known to that run (#820).
            // Restore dynamic bindings in reverse (LIFO) order so duplicate
            // dynamic parameter names end up back at the original global.
            let _unit = super::core::CallUnit::take()?;
            let result = match &lambda.compiled {
                Some(compiled) => super::compile::exec_held(compiled, &new_env, true),
                None => super::functions::interp_held(&lambda.body, &new_env, true),
            };
            while let Some(g) = guards.pop() {
                drop(g);
            }
            result
        }
        // For all other callables (builtins, natives, fexprs, macros) the
        // existing borrowed-slice path is correct.
        other => apply(other, &args, env),
    }
}

/// The error for a record value whose shape predates its type's current
/// definition (`defrecord` re-run with more fields): the field the registry
/// names is not in this instance.
pub(crate) fn stale_record_shape(type_name: &str, field: &str) -> LispError {
    LispError::Generic(format!(
        "stale record shape: {type_name} has no field {} in this instance",
        field.to_uppercase()
    ))
}

/// `record-ref` / `record-with` (issue #308): by-name record field access
/// over the one record representation (`LispVal::Struct`), via the
/// registry's field table for the value's brand — this is the primitive
/// whose absence was issue #305 (native structs were reachable only through
/// nominal accessors).
///
/// `(record-ref v 'field)` reads; `(record-with v 'field x)` returns a new
/// record with the field replaced (functional update — records are values).
fn apply_record_field_op(
    builtin: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    let is_ref = matches!(builtin, BuiltinFunc::RecordRef);
    let (op, want) = if is_ref {
        ("record-ref", 2)
    } else {
        ("record-with", 3)
    };
    if args.len() != want {
        return Err(crate::argument_count_error(format!(
            "{op} requires exactly {want} arguments"
        )));
    }
    let field_sym = match &args[1] {
        LispVal::Symbol(s) => s.borrow(),
        other => {
            return Err(crate::type_error(format!(
                "{}: field must be a symbol, got {}",
                op.to_uppercase(),
                err_val(other)
            )));
        }
    };

    // Resolve (brand, field index, arity) for either representation.
    match &args[0] {
        LispVal::Struct(obj) => {
            let field = field_sym.name.as_str();
            let idx = env
                .jit_struct_field_index(&obj.type_name, field)
                .ok_or_else(|| {
                    LispError::Generic(format!("{op}: unknown record type {}", obj.type_name))
                })?;
            let idx = idx.ok_or_else(|| {
                LispError::Generic(format!(
                    "{op}: record {} has no field {}",
                    obj.type_name,
                    field.to_lowercase()
                ))
            })?;
            // A value built before its type was redefined with more fields
            // keeps its old (shorter) shape: the registry's index can lie
            // past its end. Raise, never index out of bounds.
            if idx >= obj.fields.len() {
                return Err(stale_record_shape(&obj.type_name, field));
            }
            if is_ref {
                Ok(obj.fields[idx].clone())
            } else {
                let mut fields = obj.fields.clone();
                fields[idx] = args[2].clone();
                Ok(LispVal::Struct(Shared::new(crate::StructObj {
                    type_name: obj.type_name.clone(),
                    fields,
                })))
            }
        }
        other => Err(crate::type_error(format!(
            "{}: not a record value, got {}",
            op.to_uppercase(),
            err_val(other)
        ))),
    }
}

/// Record type operations (issue #308 stage B): the kernel quartet behind
/// the one-door `defrecord`. `record-declare` registers a branded record
/// type whose fields may be ANY checkable type (the name becomes denotable
/// and nominal in the checker, row-subsumable via #299) without installing
/// typed functions; `record-new` constructs a StructObj value with arity
/// checking; `record-brand` reports a value's brand (both representations);
/// `record-compiled-p` reports whether a registered record's fields are all
/// natively storable (the tier introspection).
fn apply_record_type_op(
    builtin: &BuiltinFunc,
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    match builtin {
        BuiltinFunc::RecordDeclare => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "record-declare requires exactly two arguments: brand field-specs".to_string(),
                ));
            }
            // Parametric form (0.3 HM generics): (record-declare '(name p...)
            // '((field ty)...)) declares a generic record/ctor.
            if let LispVal::Cons(_) = &args[0] {
                let parts = list_to_vec(&args[0])?;
                let mut names = Vec::with_capacity(parts.len());
                for p in &parts {
                    let LispVal::Symbol(s) = p else {
                        return Err(LispError::Generic(
                            "RECORD-DECLARE: generic head must be (name param...) of symbols"
                                .to_string(),
                        ));
                    };
                    names.push(s.borrow().name.clone());
                }
                let (name, params) = names.split_first().ok_or_else(|| {
                    LispError::Generic("RECORD-DECLARE: empty generic head".to_string())
                })?;
                env.jit_declare_generic_record(name, params, &args[1])
                    .map_err(LispError::Generic)?;
                return Ok(LispVal::Symbol(env.intern_symbol(name)));
            }
            let LispVal::Symbol(brand) = &args[0] else {
                return Err(crate::type_error(format!(
                    "RECORD-DECLARE: brand must be a symbol, got {}",
                    err_val(&args[0])
                )));
            };
            let name = brand.borrow().name.clone();
            env.jit_declare_record(&name, &args[1])
                .map_err(LispError::Generic)?;
            Ok(LispVal::Symbol(brand.clone()))
        }
        BuiltinFunc::RecordNew => {
            // Zero field values are legal: a nullary variant constructor
            // like (none) builds an empty branded record.
            if args.is_empty() {
                return Err(crate::argument_count_error(
                    "record-new requires a brand".to_string(),
                ));
            }
            let LispVal::Symbol(brand) = &args[0] else {
                return Err(crate::type_error(format!(
                    "RECORD-NEW: brand must be a symbol, got {}",
                    err_val(&args[0])
                )));
            };
            let name = env.brand_name(brand);
            let n_fields = env.jit_struct_field_count(&name).ok_or_else(|| {
                LispError::Generic(format!("record-new: unknown record type {name}"))
            })?;
            if args.len() - 1 != n_fields {
                return Err(LispError::Generic(format!(
                    "record-new: {name} has {} field(s), got {} value(s)",
                    n_fields,
                    args.len() - 1
                )));
            }
            Ok(LispVal::Struct(Shared::new(crate::StructObj {
                type_name: name,
                fields: args[1..].iter().cloned().collect(),
            })))
        }
        BuiltinFunc::RecordBrand => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "record-brand requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Struct(obj) => Ok(LispVal::Symbol(env.intern_symbol(&obj.type_name))),
                _ => Ok(LispVal::Nil),
            }
        }
        BuiltinFunc::RecordCompiledP => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "record-compiled-p requires exactly one argument".to_string(),
                ));
            }
            let LispVal::Symbol(brand) = &args[0] else {
                return Err(crate::type_error(format!(
                    "RECORD-COMPILED-P: brand must be a symbol, got {}",
                    err_val(&args[0])
                )));
            };
            let name = brand.borrow().name.clone();
            match env.jit_record_compileable(&name) {
                Some(true) => Ok(LispVal::Symbol(env.intern_symbol("T"))),
                Some(false) => Ok(LispVal::Nil),
                None => Err(LispError::Generic(format!(
                    "record-compiled-p: unknown record type {name}"
                ))),
            }
        }
        BuiltinFunc::RecordFields => {
            if args.len() != 1 {
                return Err(crate::argument_count_error(
                    "record-fields requires exactly one argument".to_string(),
                ));
            }
            match &args[0] {
                LispVal::Struct(obj) => Ok(vec_to_list(obj.fields.to_vec())),
                other => Err(crate::type_error(format!(
                    "RECORD-FIELDS: not a record value, got {}",
                    err_val(other)
                ))),
            }
        }
        // (variant-declare 'name '(ctor ...)) — register the checker-level
        // union of constructor brands (#312 sums).
        BuiltinFunc::VariantDeclare => {
            if args.len() != 2 {
                return Err(crate::argument_count_error(
                    "variant-declare requires exactly two arguments: name ctors".to_string(),
                ));
            }
            // Parametric form: (variant-declare '(name p...) '(ctor...)).
            if let LispVal::Cons(_) = &args[0] {
                let parts = list_to_vec(&args[0])?;
                let mut names = Vec::with_capacity(parts.len());
                for p in &parts {
                    let LispVal::Symbol(s) = p else {
                        return Err(LispError::Generic(
                            "VARIANT-DECLARE: generic head must be (name param...) of symbols"
                                .to_string(),
                        ));
                    };
                    names.push(s.borrow().name.clone());
                }
                let (name, params) = names.split_first().ok_or_else(|| {
                    LispError::Generic("VARIANT-DECLARE: empty generic head".to_string())
                })?;
                let ctors = list_to_vec(&args[1])?
                    .into_iter()
                    .map(|c| match c {
                        LispVal::Symbol(ref s) => Ok(s.borrow().name.clone()),
                        _ => Err(crate::type_error(
                            "VARIANT-DECLARE: ctors must be symbols".to_string(),
                        )),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                env.jit_declare_generic_variant(name, params.len(), ctors)
                    .map_err(LispError::Generic)?;
                return Ok(LispVal::Symbol(env.intern_symbol(name)));
            }
            let LispVal::Symbol(name) = &args[0] else {
                return Err(crate::type_error(
                    "VARIANT-DECLARE: name must be a symbol".to_string(),
                ));
            };
            let mut ctors = Vec::new();
            let mut cur = args[1].clone();
            loop {
                match &cur {
                    LispVal::Nil => break,
                    LispVal::Cons(cell) => {
                        let car = &cell.car;
                        let cdr = &cell.cdr;
                        let LispVal::Symbol(c) = car else {
                            return Err(crate::type_error(
                                "VARIANT-DECLARE: ctors must be symbols".to_string(),
                            ));
                        };
                        ctors.push(c.borrow().name.clone());
                        cur = cdr.clone();
                    }
                    _ => {
                        return Err(crate::type_error(
                            "VARIANT-DECLARE: ctors must be a proper list".to_string(),
                        ));
                    }
                }
            }
            if ctors.is_empty() {
                return Err(LispError::Generic(
                    "VARIANT-DECLARE: a variant needs at least one constructor".to_string(),
                ));
            }
            env.jit_declare_variant(&name.borrow().name.clone(), ctors)
                .map_err(LispError::Generic)?;
            Ok(LispVal::Symbol(name.clone()))
        }
        _ => unreachable!("routed only for record type ops"),
    }
}

/// Shared open+seek+read for the `READ-FILE-SECTION*` family (issue #359):
/// read up to `len` bytes of `path` starting at byte `offset`, returning the
/// raw bytes with no text decoding. The three surface builtins differ only in
/// how they turn these bytes into a value — strict decode, explicit lossy
/// decode, or the raw byte array — so the byte read lives here
/// once. `who` names the caller for error messages.
fn read_file_section_bytes(who: &str, args: &[LispVal]) -> Result<Vec<u8>, LispError> {
    if args.len() != 3 {
        return Err(crate::argument_count_error(format!(
            "{who} requires exactly three arguments: path offset len"
        )));
    }
    let path = match &args[0] {
        LispVal::String(s) => s.clone(),
        _ => {
            return Err(crate::type_error(format!(
                "{who}: path must be a string, got {}",
                err_val(&args[0])
            )));
        }
    };
    let offset = match &args[1] {
        LispVal::Number(n) if *n >= 0 => *n as u64,
        _ => {
            return Err(crate::number_error(
                &args[1],
                format!(
                    "{who}: offset must be a non-negative integer, got {}",
                    err_val(&args[1])
                ),
            ));
        }
    };
    let len = match &args[2] {
        LispVal::Number(n) if *n >= 0 => size_from(who, *n)?,
        _ => {
            return Err(crate::number_error(
                &args[2],
                format!(
                    "{who}: len must be a non-negative integer, got {}",
                    err_val(&args[2])
                ),
            ));
        }
    };
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path.as_str())
        .map_err(|e| LispError::Generic(format!("{who}: {e}")))?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| LispError::Generic(format!("{who}: seek: {e}")))?;
    let mut buf =
        crate::zeroed_buffer(len).map_err(|e| LispError::Generic(format!("{who}: {e}")))?;
    let n = file
        .read(&mut buf)
        .map_err(|e| LispError::Generic(format!("{who}: {e}")))?;
    buf.truncate(n);
    Ok(buf)
}

/// An operand of the tree-walker's elementwise array family: a general
/// `LispVal::Array` or a flat `LispVal::TypedArray` (whose `set` applies the
/// element type's store conversion — a `float32` array rounds).
enum ElemArray<'a> {
    General(&'a Shared<SharedCell<Vec<LispVal>>>),
    Typed(&'a Shared<TypedArrayObj>),
}

impl<'a> ElemArray<'a> {
    fn of(v: &'a LispVal) -> Option<Self> {
        match v {
            LispVal::Array(a) => Some(ElemArray::General(a)),
            LispVal::TypedArray(t) => Some(ElemArray::Typed(t)),
            _ => None,
        }
    }

    fn len(&self) -> usize {
        match self {
            ElemArray::General(a) => a.borrow().len(),
            ElemArray::Typed(t) => t.len(),
        }
    }

    /// Callers stay below `len()`.
    fn get(&self, i: usize) -> LispVal {
        match self {
            ElemArray::General(a) => a.borrow()[i].clone(),
            ElemArray::Typed(t) => t.get(i).unwrap_or(LispVal::Nil),
        }
    }

    fn set(&self, i: usize, v: LispVal, name: &str) -> Result<(), LispError> {
        match self {
            ElemArray::General(a) => {
                a.borrow_mut()[i] = v;
                Ok(())
            }
            ElemArray::Typed(t) => t
                .set(i, &v)
                .map_err(|e| LispError::Generic(format!("{name}: {e}"))),
        }
    }

    /// The elementwise whole-array ops do not run over sized elements
    /// (issue #821): the result word would need the width's wrap semantics,
    /// which the one-word int64 path does not give. Refuse with a clear
    /// message, as compiled code does.
    fn refuse_sized(&self, name: &str) -> Result<(), LispError> {
        match self {
            ElemArray::Typed(t) if matches!(t.elem, ElemTy::Sized(_)) => {
                Err(crate::type_error(format!(
                    "{name}: elementwise array ops do not take a typed array of {} elements; \
                     use an explicit loop",
                    t.elem
                )))
            }
            _ => Ok(()),
        }
    }
}

/// Numeric contents of an `array-sum`/`array-dot` operand: all-int64,
/// float32 (issue #425: some element was a float32 and none a float64;
/// integers round to `f32`), or float64 (some element was a float64;
/// integers and float32s convert).
enum ReduceNums {
    I(Vec<i64>),
    F32(Vec<f32>),
    F(Vec<f64>),
}

impl ReduceNums {
    fn into_f64(self) -> Vec<f64> {
        match self {
            ReduceNums::I(v) => v.into_iter().map(|x| x as f64).collect(),
            ReduceNums::F32(v) => v.into_iter().map(f64::from).collect(),
            ReduceNums::F(v) => v,
        }
    }

    /// Only called when neither side is float64.
    fn into_f32(self) -> Vec<f32> {
        match self {
            ReduceNums::I(v) => v.into_iter().map(|x| x as f32).collect(),
            ReduceNums::F32(v) => v,
            ReduceNums::F(v) => v.into_iter().map(|x| x as f32).collect(),
        }
    }
}

fn reduce_operand(name: &str, v: &LispVal) -> Result<ReduceNums, LispError> {
    match v {
        LispVal::Array(a) => {
            let a = a.borrow();
            let mut any_f32 = false;
            for x in a.iter() {
                match x {
                    LispVal::Number(_) => {}
                    LispVal::Float32(_) => any_f32 = true,
                    LispVal::Float(_) => {
                        return Ok(ReduceNums::F(
                            a.iter()
                                .map(|x| match x {
                                    LispVal::Number(n) => Ok(*n as f64),
                                    LispVal::Float(f) => Ok(*f),
                                    LispVal::Float32(f) => Ok(f64::from(*f)),
                                    _ => Err(crate::type_error(format!(
                                        "{name}: elements must be numbers, got {}",
                                        err_val(x)
                                    ))),
                                })
                                .collect::<Result<Vec<f64>, _>>()?,
                        ));
                    }
                    _ => {
                        return Err(crate::type_error(format!(
                            "{name}: elements must be numbers, got {}",
                            err_val(x)
                        )));
                    }
                }
            }
            let ints = a.iter().map(|x| match x {
                LispVal::Number(n) => *n,
                _ => 0,
            });
            if any_f32 {
                Ok(ReduceNums::F32(
                    a.iter()
                        .map(|x| match x {
                            LispVal::Float32(f) => *f,
                            LispVal::Number(n) => *n as f32,
                            _ => unreachable!("checked above"),
                        })
                        .collect(),
                ))
            } else {
                Ok(ReduceNums::I(ints.collect()))
            }
        }
        LispVal::TypedArray(t) => {
            if let Some(v) = t.with_f32_slice(|xs| xs.to_vec()) {
                return Ok(ReduceNums::F32(v));
            }
            let data = t.data.borrow();
            let len = data[0] as usize;
            let words = &data[1..=len];
            Ok(match t.elem {
                crate::ElemTy::Int64 => ReduceNums::I(words.iter().map(|w| *w as i64).collect()),
                crate::ElemTy::Float64 => {
                    ReduceNums::F(words.iter().map(|w| f64::from_bits(*w)).collect())
                }
                // Whole-array reductions do not run over sized elements
                // (issue #821): use an explicit loop.
                crate::ElemTy::Sized(t) => {
                    return Err(crate::type_error(format!(
                        "{name}: array-sum/array-dot do not take a typed array of {} elements; \
                         use an explicit loop",
                        t.suffix()
                    )));
                }
                crate::ElemTy::Float32 => unreachable!("handled above"),
            })
        }
        _ => Err(crate::type_error(format!(
            "{name}: argument must be an array, got {}",
            err_val(v)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_long_lists_without_native_recursion() {
        std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let env = Shared::new(Environment::new());
                let mut first = LispVal::Nil;
                for i in (0..50_000i64).rev() {
                    first = LispVal::cons(LispVal::Number(i), first);
                }
                let mut second = LispVal::Nil;
                for i in (50_000..100_000i64).rev() {
                    second = LispVal::cons(LispVal::Number(i), second);
                }
                let args = [first, second, LispVal::Number(-1)];
                let out = apply_unpriced(&LispVal::Builtin(BuiltinFunc::Append), &args, &env)
                    .expect("proper input lists");

                let mut cur = &out;
                for expected in 0..100_000i64 {
                    let LispVal::Cons(cell) = cur else {
                        panic!("append ended early at {expected}");
                    };
                    assert_eq!(cell.car, LispVal::Number(expected));
                    cur = &cell.cdr;
                }
                assert_eq!(*cur, LispVal::Number(-1));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn append_reports_the_first_improper_argument() {
        let env = Shared::new(Environment::new());
        let args = [
            LispVal::cons(LispVal::Number(1), LispVal::Number(2)),
            LispVal::cons(LispVal::Number(3), LispVal::Number(4)),
            LispVal::Nil,
        ];
        let Err(LispError::Native(error)) =
            apply_unpriced(&LispVal::Builtin(BuiltinFunc::Append), &args, &env)
        else {
            panic!("improper input unexpectedly succeeded");
        };
        assert!(error.message.contains("got tail 2"), "{error:?}");
    }
}
