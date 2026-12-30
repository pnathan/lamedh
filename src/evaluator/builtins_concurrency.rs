/// Concurrency primitives: make-channel, channel-send, channel-recv,
/// channel-recv-timeout, clone-interpreter.
///
/// Values cross thread boundaries via printer serialisation (send side) and
/// reader deserialisation (receive side) so that the `Rc`-based [`LispVal`]
/// type does not need to be `Send`.
///
/// This module is compiled only when the `concurrency` feature is enabled.
use super::*;
use crate::{ChannelMessage, ChannelObj};
use std::sync::{Arc, mpsc};

/// `(make-channel)` — create a new channel and return it as a `LispVal::Channel`.
///
/// Both the sender and receiver are bundled into the same value.  To get two
/// independent endpoints, use `(clone-channel ch)` (future) or pass the same
/// channel object to both parties.
pub(super) fn apply_make_channel(args: &[LispVal]) -> Result<LispVal, LispError> {
    if !args.is_empty() {
        return Err(crate::argument_count_error(
            "make-channel takes no arguments".to_string(),
        ));
    }
    let (sender, receiver) = mpsc::channel::<ChannelMessage>();
    Ok(LispVal::Channel(Arc::new(ChannelObj {
        sender,
        receiver: std::sync::Mutex::new(receiver),
    })))
}

/// `(channel-send channel value)` — send `value` through `channel`.
///
/// The value is rendered by the printer into a string and sent across the
/// channel.  Returns `T` on success or signals an error if the receiver has
/// been dropped.
pub(super) fn apply_channel_send(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if args.len() != 2 {
        return Err(crate::argument_count_error(
            "channel-send requires exactly two arguments: channel value".to_string(),
        ));
    }
    let ch = match &args[0] {
        LispVal::Channel(c) => Arc::clone(c),
        _ => {
            return Err(crate::type_error(format!(
                "CHANNEL-SEND: first argument must be a channel, got {}",
                err_val(&args[0])
            )));
        }
    };
    let serialised = crate::printer::print_unabridged(&args[1]);
    ch.sender
        .send(serialised.into())
        .map_err(|e| LispError::Generic(format!("channel-send: receiver disconnected: {e}")))?;
    Ok(LispVal::Symbol(env.intern_symbol("T")))
}

/// `(channel-recv channel)` — block until a value is available on `channel`.
///
/// Deserialises the received string back into a [`LispVal`] using the reader.
/// Returns `NIL` if the sender has been dropped and the channel is empty.
pub(super) fn apply_channel_recv(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if args.len() != 1 {
        return Err(crate::argument_count_error(
            "channel-recv requires exactly one argument: channel".to_string(),
        ));
    }
    let ch = match &args[0] {
        LispVal::Channel(c) => Arc::clone(c),
        _ => {
            return Err(crate::type_error(format!(
                "CHANNEL-RECV: argument must be a channel, got {}",
                err_val(&args[0])
            )));
        }
    };
    let guard = ch
        .receiver
        .lock()
        .map_err(|e| LispError::Generic(format!("channel-recv: receiver mutex poisoned: {e}")))?;
    match guard.recv() {
        Ok(message) => receive(message, env),
        Err(_) => Ok(LispVal::Nil), // sender dropped, channel empty
    }
}

/// `(channel-recv-timeout channel milliseconds)` — receive with a timeout.
///
/// Returns the received value on success, or `NIL` if the timeout expires
/// before a value arrives (or if the sender has been dropped).
pub(super) fn apply_channel_recv_timeout(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if args.len() != 2 {
        return Err(crate::argument_count_error(
            "channel-recv-timeout requires exactly two arguments: channel milliseconds".to_string(),
        ));
    }
    let ch = match &args[0] {
        LispVal::Channel(c) => Arc::clone(c),
        _ => {
            return Err(crate::type_error(format!(
                "CHANNEL-RECV-TIMEOUT: first argument must be a channel, got {}",
                err_val(&args[0])
            )));
        }
    };
    let ms = match &args[1] {
        LispVal::Number(n) if *n >= 0 => *n as u64,
        _ => {
            return Err(crate::number_error(
                &args[1],
                format!(
                    "CHANNEL-RECV-TIMEOUT: second argument must be a non-negative integer (ms), got {}",
                    err_val(&args[1])
                ),
            ));
        }
    };
    let timeout = std::time::Duration::from_millis(ms);
    let guard = ch.receiver.lock().map_err(|e| {
        LispError::Generic(format!(
            "channel-recv-timeout: receiver mutex poisoned: {e}"
        ))
    })?;
    match guard.recv_timeout(timeout) {
        Ok(message) => receive(message, env),
        Err(_) => Ok(LispVal::Nil), // timeout or sender dropped
    }
}

/// `(clone-interpreter)` — deep-clone the current interpreter for use in a
/// new thread or isolated evaluation context.
///
/// Creates a fresh [`Environment`] with the full standard library loaded, then
/// copies all globally visible bindings from the current environment into it.
/// The resulting environment is returned as a `LispVal::Environment`.
///
/// Closures captured in the copied bindings still reference the original
/// environment chain; this is intentional — they share the immutable
/// read-only parts.  When `arc-val` is available this restriction will be
/// lifted.
pub(super) fn apply_clone_interpreter(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if !args.is_empty() {
        return Err(crate::argument_count_error(
            "clone-interpreter takes no arguments".to_string(),
        ));
    }
    // Build a fresh environment with the standard library.
    let new_env = crate::evaluator::core::with_limits_suspended(Environment::with_stdlib);
    // Copy all currently visible bindings on top.
    for (name, val) in env.all_bindings() {
        new_env.set(name, val);
    }
    Ok(LispVal::Environment(new_env))
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Take a message off a channel: return a finished child's unused fuel to the
/// budget that paid for it, then read the value.
fn receive(message: ChannelMessage, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    if let Some((payer, units)) = message.refund {
        crate::evaluator::core::fuel_refund(payer, units);
    }
    deserialise_value(&message.text, env)
}

/// Deserialise a `String` received from a channel back into a [`LispVal`].
fn deserialise_value(s: &str, env: &Shared<Environment>) -> Result<LispVal, LispError> {
    crate::reader::read_sent(s, env).map_err(|e| {
        LispError::Generic(format!("channel-recv: failed to parse received value: {e}"))
    })
}

/// The Lisp-visible message of a [`LispError`]: a signalled condition's
/// message, a native error's plain text, the kernel fuel wording — never a
/// Rust `Debug` rendering — so `(:ERROR msg class)` payloads read like the errors
/// they carry.
fn lisp_error_message(e: &LispError) -> String {
    match e {
        LispError::Generic(s) => s.clone(),
        LispError::Native(n) => n.message.clone(),
        LispError::Signaled(v) => match v.as_ref() {
            LispVal::Error(err) => err.message.clone(),
            other => crate::printer::print(other),
        },
        LispError::FuelExhausted => "fuel exhausted (kernel step budget)".to_string(),
        other => format!("{other}"),
    }
}

/// `(spawn-thread body-string caps-list fuel-or-nil)` — the kernel half of the
/// `spawn` operative (issue #140, capability-process design). Spins a fresh
/// 512 MiB interpreter thread with its own share-nothing environment: parse
/// the serialized BODY-STRING, grant the capabilities the child may have, arm
/// its fuel budget, evaluate, and post the result (or error) back over a
/// returned channel as a `(:ok value)` / `(:error "msg")` datum.
///
/// The child never holds authority its parent lacks, whoever calls this
/// builtin (#781, #783):
///
/// - Capabilities are CAPS-LIST intersected with what the parent effectively
///   holds: its host grants, less every enclosing `WITH-CAPABILITIES` fence.
///   A name the parent does not hold is dropped, not an error.
/// - The child inherits the parent's capability mask, so custom capabilities
///   the parent is fenced out of stay denied.
/// - A capability the host has scoped with a policy callback is not passed
///   on: the callback cannot cross threads, and granting the capability
///   without it would lift the host's restriction.
/// - Under a budget, the child's fuel is taken from it: FUEL, or as much as
///   possible, but at most all except 1/64 (docs/fuel.md F7). What the child
///   does not use comes back when its result is received. Code in the child can
///   lower its budget but not raise or disarm it.
///
/// Everything crossing the thread boundary is a `String`/`Vec<String>`/`u64`,
/// so the `Rc`-based `LispVal` never needs `Send`.
pub(super) fn apply_spawn(
    args: &[LispVal],
    env: &Shared<Environment>,
) -> Result<LispVal, LispError> {
    if args.len() != 3 {
        return Err(crate::argument_count_error(
            "spawn-thread requires exactly three arguments: body-string caps-list fuel".to_string(),
        ));
    }
    let body_src = match &args[0] {
        LispVal::String(s) => (**s).clone(),
        other => {
            return Err(crate::type_error(format!(
                "SPAWN-THREAD: body must be a string, got {}",
                err_val(other)
            )));
        }
    };
    let caps: Vec<String> = list_to_vec(&args[1])?
        .iter()
        .map(|c| match c {
            LispVal::Symbol(s) => Ok(s.borrow().name.to_uppercase()),
            LispVal::String(s) => Ok(s.to_uppercase()),
            other => Err(crate::type_error(format!(
                "SPAWN-THREAD: capability must be a symbol or string, got {}",
                err_val(other)
            ))),
        })
        .collect::<Result<_, _>>()?;
    let caps: Vec<String> = caps
        .into_iter()
        .filter(|c| {
            env.feature_enabled(c)
                && crate::evaluator::core::cap_mask_allows(c)
                && !env.capability_has_policy(c)
        })
        .collect();
    let mask = crate::evaluator::core::cap_mask_get();
    let fuel: Option<u64> = match &args[2] {
        LispVal::Nil => None,
        LispVal::Number(n) if *n >= 0 => Some(*n as u64),
        other => {
            return Err(crate::number_error(
                other,
                format!(
                    "SPAWN-THREAD: fuel must be a non-negative integer or nil, got {}",
                    err_val(other)
                ),
            ));
        }
    };
    let (fuel, payer) = crate::evaluator::core::fuel_take_for_child(fuel);

    // The result channel: the child holds the sender, the caller the whole
    // ChannelObj to `channel-recv` on.
    let (sender, receiver) = mpsc::channel::<ChannelMessage>();
    let handle = Arc::new(ChannelObj {
        sender: sender.clone(),
        receiver: std::sync::Mutex::new(receiver),
    });

    // Everything below is Send: String body, Vec<String> caps and mask,
    // u64 fuel and payer, and the Sender. The environment is built INSIDE the thread and
    // never crosses the boundary.
    std::thread::Builder::new()
        .stack_size(crate::INTERPRETER_STACK_SIZE)
        .spawn(move || {
            crate::stack::note_stack(crate::INTERPRETER_STACK_SIZE);
            // `_fresh`: this thread builds exactly one environment and then
            // exits, so the per-thread prototype cache behind with_stdlib()
            // would only add a fork pass and a second retained copy.
            let child = Environment::with_stdlib_fresh();
            for cap in &caps {
                child.enable_feature(cap);
            }
            crate::evaluator::core::cap_mask_set(mask);
            if let Some(f) = fuel {
                crate::evaluator::core::fuel_arm_child(f, payer.is_some());
            }
            let error_message = |e: &LispError| {
                // The class crosses the boundary as a symbol (or NIL) so the
                // parent's re-signalled error keeps it (#815).
                let class = match e.class() {
                    Some(c) => LispVal::Symbol(child.intern_symbol(c.lisp_name())),
                    None => LispVal::Nil,
                };
                format!(
                    "(:ERROR {} {})",
                    crate::printer::print(&LispVal::string(lisp_error_message(e))),
                    crate::printer::print(&class)
                )
            };
            let outcome = match crate::reader::read(&body_src, &child) {
                Ok(form) => match crate::evaluator::eval(&form, &child) {
                    // Sending the result is the last thing the budget pays for.
                    Ok(v) => match super::prices::charge_tree(&v) {
                        Ok(()) => format!("(:OK {})", crate::printer::print_unabridged(&v)),
                        Err(e) => error_message(&e),
                    },
                    Err(e) => error_message(&e),
                },
                Err(e) => format!("(:ERROR {} ())", crate::printer::print(&LispVal::string(e))),
            };
            // A disconnected receiver (caller dropped the handle) is fine.
            let unused = payer.map(|p| (p, crate::evaluator::core::fuel_unused()));
            let _ = sender.send(ChannelMessage {
                text: outcome,
                refund: unused,
            });
        })
        .map_err(|e| LispError::Generic(format!("spawn-thread: failed to spawn thread: {e}")))?;

    Ok(LispVal::Channel(handle))
}
