//! End-to-end tests that drive `gdbstub` using real GDB / LLDB clients.
//!
//! Every test launches an actual debugger, and connects it to a stub running
//! inside of the test process. The debugger is sent one command at a time, and
//! each command returns both what the debugger printed, _and_ which methods
//! `gdbstub` called on the target as a result.
//!
//! See the README for how to run these.

// this is a test harness: panicking is how it reports things
#![allow(clippy::panic)]

mod env;
mod log;
pub mod registers;
mod session;
mod target;

pub use env::example;
pub use env::gdb;
pub use env::guest;
pub use session::Client;
pub use session::Reply;
pub use session::Session;
pub use target::Config;
pub use target::Syscall;
pub use target::Threads;
