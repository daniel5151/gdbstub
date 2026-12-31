//! See the `gdbstub_e2e` crate docs.

// panicking is how tests report things
#![allow(clippy::panic)]

mod arches;
mod breakpoints;
mod catch_syscalls;
mod error_messages;
mod events;
mod examples;
mod extended_mode;
mod flash;
mod host_io;
mod info;
mod lldb;
mod memory;
mod registers;
mod reverse;
mod run_control;
mod smoke;
mod threads;
mod tracepoints;

/// The line in `demo.c` that's marked with `// LINE: <marker>`.
fn line(marker: &str) -> usize {
    let source = include_str!("../../guest/demo.c");
    let marker = format!("// LINE: {marker}");
    1 + source
        .lines()
        .position(|line| line.ends_with(&marker))
        .expect("no such marker")
}
