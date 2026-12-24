//! A record of everything that happened during a session, in order.

use std::fmt::Write;
use std::sync::Arc;
use std::sync::Mutex;

/// Everything that's passed to [`log_call!`], anywhere in the crate.
///
/// Used to tell apart methods that weren't called from ones that don't exist.
#[linkme::distributed_slice]
pub static CALLS: [&str];

/// Log a call to a method of the target. e.g: `log_call!(self, "step()")`.
macro_rules! log_call {
    ($target:expr, $fmt:literal $($args:tt)*) => {{
        #[linkme::distributed_slice($crate::log::CALLS)]
        static CALL: &str = $fmt;
        $target.log.call(format!($fmt $($args)*))
    }};
}
pub(crate) use log_call;

pub enum Event {
    /// A command was sent to the debugger.
    Command(String),
    /// Bytes sent by the debugger to the stub.
    Rx(Vec<u8>),
    /// Bytes sent by the stub to the debugger.
    Tx(Vec<u8>),
    /// `gdbstub` called a method on the target.
    Call(String),
    /// The stub is done, either because the session ended, or due to an error.
    End(Result<String, String>),
}

#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Event>>>);

impl Log {
    fn with<T>(&self, f: impl FnOnce(&mut Vec<Event>) -> T) -> T {
        // the log is just as useful (if not more so!) after another thread
        // panics
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn push(&self, event: Event) {
        self.with(|log| match (log.last_mut(), event) {
            (Some(Event::Rx(last)), Event::Rx(new)) => last.extend(new),
            (Some(Event::Tx(last)), Event::Tx(new)) => last.extend(new),
            (_, event) => log.push(event),
        })
    }

    pub fn call(&self, call: String) {
        self.push(Event::Call(call))
    }

    /// Current position, for use with [`Log::calls_since`].
    pub fn position(&self) -> usize {
        self.with(|log| log.len())
    }

    pub fn calls_since(&self, position: usize) -> Vec<String> {
        self.with(|log| {
            log[position..]
                .iter()
                .filter_map(|event| match event {
                    Event::Call(call) => Some(call.clone()),
                    _ => None,
                })
                .collect()
        })
    }

    pub fn sent_since(&self, position: usize) -> Vec<u8> {
        self.with(|log| {
            log[position..]
                .iter()
                .filter_map(|event| match event {
                    Event::Tx(data) => Some(data.as_slice()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .concat()
        })
    }

    /// How the stub ended, if it has.
    pub fn end(&self) -> Option<Result<String, String>> {
        self.with(|log| {
            log.iter().rev().find_map(|event| match event {
                Event::End(end) => Some(end.clone()),
                _ => None,
            })
        })
    }

    /// Render the log for use in a panic message.
    ///
    /// Packets are only shown for the most recent commands, since connecting
    /// alone results in dozens of them.
    pub fn render(&self) -> String {
        const VERBOSE_COMMANDS: usize = 2;

        self.with(|log| {
            let is_command = |event: &Event| matches!(event, Event::Command(_));
            let total = log.iter().filter(|event| is_command(event)).count();

            let mut out = String::new();
            let mut seen = 0;
            for event in log.iter() {
                seen += is_command(event) as usize;
                let verbose = seen + VERBOSE_COMMANDS > total;
                let _ = match event {
                    Event::Command(cmd) => writeln!(out, "> {cmd}"),
                    Event::Call(call) => writeln!(out, "      {call}"),
                    Event::Rx(data) if verbose => writeln!(out, "   <- {}", data.escape_ascii()),
                    Event::Tx(data) if verbose => writeln!(out, "   -> {}", data.escape_ascii()),
                    Event::Rx(_) | Event::Tx(_) => Ok(()),
                    Event::End(Ok(reason)) => writeln!(out, "== stub exited: {reason}"),
                    Event::End(Err(e)) => writeln!(out, "== STUB FAILED: {e}"),
                };
            }
            out
        })
    }
}
