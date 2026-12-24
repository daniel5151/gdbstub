//! Breakpoints and watchpoints.

use crate::line;
use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        ..Default::default()
    }
}

#[test]
fn sw_breakpoint() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > break bump
        > continue
        Breakpoint 1, bump (by=1)
        "
    );
    let pc = s.eval("$pc");
    transcript!(
        s,
        "
        > continue
        Breakpoint 1, bump (by=2)
        @ add_sw_breakpoint({pc:#x}, Arm32)
        @ resume()
        @ remove_sw_breakpoint({pc:#x}, Arm32)

        > delete
        > continue
        exited with code 021
        !@ add_sw_breakpoint
        "
    );
}

#[test]
fn several() {
    let mut s = Session::gdb(config());
    let line = line("read-source");
    transcript!(
        s,
        "
        > break bump
        > break demo.c:{line}
        "
    );
    for by in 1..=3 {
        let reply = cmd!(s, "continue");
        reply.prints(&format!("Breakpoint 1, bump (by={by})"));
        let added = reply.calls.iter();
        let added = added.filter(|c| c.starts_with("add_sw_breakpoint("));
        assert_eq!(added.count(), 2);
    }
    transcript!(
        s,
        "
        > continue
        Breakpoint 2, main
        > continue
        exited with code 021
        "
    );
}

#[test]
fn conditional() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > break bump if by == 3
        > continue
        Breakpoint 1, bump (by=3)
        "
    );
}

/// `gdbstub` ignores conditions, but setting the breakpoint still has to work.
/// GDB double checks the condition on its own.
#[test]
fn condition_sent_to_target() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set remote conditional-breakpoints-packet on
        > set breakpoint condition-evaluation target
        > break bump if by == 3
        > continue
        Breakpoint 1, bump (by=3)
        > info breakpoints
        stop only if by == 3 (target evals)
        "
    );
}

#[test]
fn temporary() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > tbreak bump
        > continue
        Temporary breakpoint 1, bump
        > continue
        exited with code 021
        !@ add_sw_breakpoint
        "
    );
}

#[test]
fn hw_breakpoint() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > hbreak bump
        > continue
        Breakpoint 1, bump (by=1)
        !@ add_sw_breakpoint
        "
    );
    let pc = s.eval("$pc");
    transcript!(
        s,
        "
        > continue
        Breakpoint 1, bump (by=2)
        @ add_hw_breakpoint({pc:#x}, Arm32)
        @ resume()
        @ remove_hw_breakpoint({pc:#x}, Arm32)
        !@ add_sw_breakpoint

        > delete
        > continue
        exited with code 021
        !@ add_hw_breakpoint
        "
    );
}

fn watchpoint(cmd: &str, var: &str, kind: &str, expected: &[&str]) {
    let mut s = Session::gdb(config());
    let addr = s.eval(&format!("&{var}"));
    let expected = expected.join("\n");
    // GDB treats all of these the same
    let sent = match kind {
        "Write" => ";watch:",
        "Read" => ";rwatch:",
        _ => ";awatch:",
    };
    transcript!(
        s,
        "
        > {cmd} {var}
        > continue
        {expected}
        @ add_hw_watchpoint({addr:#x}, len=4, {kind})
        @ resume()
        @ remove_hw_watchpoint({addr:#x}, len=4, {kind})
        "
    )
    .sends(sent);
    transcript!(
        s,
        "
        > delete
        > continue
        exited with code 021
        !@ add_hw_watchpoint
        "
    );
}

#[test]
fn watch_write() {
    watchpoint(
        "watch",
        "counter",
        "Write",
        &[
            "Hardware watchpoint 1: counter",
            "Old value = 0",
            "New value = 1",
        ],
    );
}

#[test]
fn watch_read() {
    watchpoint(
        "rwatch",
        "source",
        "Read",
        &["Hardware read watchpoint 1: source", "Value = 7"],
    );
}

#[test]
fn watch_access() {
    watchpoint(
        "awatch",
        "source",
        "ReadWrite",
        &[
            "Hardware access (read/write) watchpoint 1: source",
            "Value = 7",
        ],
    );
}

#[test]
fn unsupported_sw_breakpoint() {
    let mut s = Session::gdb(Config {
        sw_breakpoint: false,
        ..config()
    });
    // GDB patches the code itself instead
    let reply = transcript!(
        s,
        "
        > set breakpoint always-inserted on
        > break bump
        "
    );
    reply
        .calls
        .iter()
        .find(|call| call.starts_with("write_addrs("))
        .expect("GDB should fall back to writing memory");
    transcript!(
        s,
        "
        > delete
        !@ add_sw_breakpoint
        !@ remove_sw_breakpoint
        "
    );
}

#[test]
fn unsupported_hw_breakpoint() {
    let mut s = Session::gdb(Config {
        hw_breakpoint: false,
        ..config()
    });
    transcript!(
        s,
        "
        > hbreak bump
        !> continue
        Cannot insert hardware breakpoint
        !@ add_hw_breakpoint
        !@ resume
        "
    );
}

#[test]
fn unsupported_watchpoint() {
    let mut s = Session::gdb(Config {
        hw_watchpoint: false,
        ..config()
    });
    for cmd in ["watch counter", "rwatch source", "awatch source"] {
        transcript!(
            s,
            "
            > {cmd}
            !> continue
            Could not insert hardware watchpoint
            !@ add_hw_watchpoint
            !@ resume
            > delete
            "
        );
    }
}

#[test]
fn nothing_supported() {
    let mut s = Session::gdb(Config {
        sw_breakpoint: false,
        hw_breakpoint: false,
        hw_watchpoint: false,
        ..config()
    });
    transcript!(
        s,
        "
        > hbreak bump
        !> continue
        Cannot insert hardware breakpoint
        !@ resume
        "
    );
}
