//! Errors that come with a message.
//!
//! Clients ignore the message more often than not. Whenever they do, these
//! tests only check that it was sent, as opposed to checking that it _doesn't_
//! get printed. See `docs/error_messages_exploration.md` for an overview.

use gdbstub_e2e::*;
use std::io::Write;

const UNMAPPED: u32 = 0x20_0000;
const MSG: &str = "the MMU said no";
/// The error code that the target uses for everything.
const CODE_ONLY: &str = "$E0e#";

fn config(msg: &'static str) -> Config {
    Config {
        guest: true,
        unmapped: UNMAPPED..UNMAPPED + 0x1000,
        fail: Some(msg),
        ..Default::default()
    }
}

/// `None` if this version of GDB doesn't support error messages, which were
/// only added in mid-2024.
fn launch_gdb(cfg: Config) -> Option<Session> {
    let mut s = Session::launch(Client::Gdb, cfg);
    // unlike `show`, this doesn't fail if there's no such setting
    let supported = cmd!(s, "complete show remote error-message-packet")
        .output
        .contains("error-message-packet");
    if !supported {
        // unlike `eprintln!`, this shows up even if the test passes
        let _ = writeln!(
            std::io::stderr(),
            "warning: skipping an `error_messages` test, as this version of GDB doesn't support them"
        );
        return None;
    }
    Some(s)
}

fn gdb(cfg: Config) -> Option<Session> {
    let mut s = launch_gdb(cfg)?;
    s.connect();
    Some(s)
}

fn lldb_error(msg: &str) -> String {
    let hex: String = msg.bytes().map(|b| format!("{b:02x}")).collect();
    format!("$E0e;{hex}#")
}

#[test]
fn gdb_prints() {
    let Some(mut s) = gdb(config(MSG)) else {
        return;
    };
    transcript!(
        s,
        "
        !> set var $r3 = 1
        the MMU said no
        > hbreak bump
        !> continue
        Remote failure reply: the MMU said no
        !@ resume
        "
    );
}

#[test]
fn gdb_prints_extended_mode() {
    let cfg = Config {
        extended_mode: true,
        ..config(MSG)
    };
    let Some(mut s) = gdb(cfg) else {
        return;
    };
    transcript!(
        s,
        "
        !> starti
        the MMU said no
        > set cwd /nope
        !> starti
        entity not found
        !@ run
        "
    );
}

#[test]
fn gdb_prints_attach() {
    let cfg = Config {
        extended_mode: true,
        ..config(MSG)
    };
    let Some(mut s) = gdb(cfg) else {
        return;
    };
    transcript!(
        s,
        "
        > detach
        !> attach 1
        Attaching to process 1 failed: the MMU said no
        "
    );
}

#[test]
fn gdb_ignores() {
    let Some(mut s) = gdb(config(MSG)) else {
        return;
    };
    let error = format!("$E.{MSG}#");
    transcript!(
        s,
        "
        !> x/x {UNMAPPED:#x}
        Cannot access memory
        "
    )
    .sends(&error);
    transcript!(
        s,
        "
        !> set var *(int *){UNMAPPED:#x} = 1
        Cannot access memory
        "
    )
    .sends(&error);
    transcript!(
        s,
        "
        > break bump
        !> continue
        Cannot insert breakpoint
        !@ resume
        "
    )
    .sends(&error);
    transcript!(
        s,
        "
        > delete
        > watch counter
        !> continue
        Could not insert hardware watchpoint
        !@ resume
        "
    )
    .sends(&error);
}

/// GDB has no way of escaping these. LLDB does.
#[test]
fn reserved_characters() {
    // the repeated characters are there to trigger RLE
    const MSG: &str = "$pc #1 *ptr }x \u{e9} aaaaaaaaaaaaaaaa";
    let mut s = Session::lldb(config(MSG));
    transcript!(
        s,
        "
        !> memory read {UNMAPPED:#x}
        memory read failed
        "
    );

    let Some(mut s) = gdb(config(MSG)) else {
        return;
    };
    transcript!(
        s,
        "
        > hbreak bump
        !> continue
        ?pc ?1 ?ptr }}x \u{e9} aaaaaaaaaaaaaaaa
        "
    );
}

/// Neither memory accesses nor breakpoints print the message in LLDB 18. The
/// former do in more recent versions.
#[test]
fn lldb() {
    let mut s = Session::lldb(Config {
        // makes the hex a lot easier to check
        rle: false,
        ..config(MSG)
    });
    let error = lldb_error(MSG);
    transcript!(
        s,
        "
        !> memory read {UNMAPPED:#x}
        memory read failed for {UNMAPPED:#x}
        "
    )
    .sends(&error);
    transcript!(
        s,
        "
        !> memory write {UNMAPPED:#x} 1
        memory write failed for {UNMAPPED:#x}
        "
    )
    .sends(&error);
    // different versions put the error code in different places
    transcript!(
        s,
        "
        > breakpoint set -n bump
        ~ error: 14 sending the breakpoint request|error sending the breakpoint request: 14
        "
    )
    .sends(&error);
}

#[test]
fn unsupported_by_client() {
    let Some(mut s) = launch_gdb(config(MSG)) else {
        return;
    };
    s.run("set remote error-message-packet off");
    s.connect();
    transcript!(
        s,
        "
        > hbreak bump
        !> continue
        Remote failure reply: 0e
        "
    )
    .sends(CODE_ONLY);
}

#[test]
fn disabled_by_target() {
    let config = || Config {
        error_messages: false,
        ..config(MSG)
    };
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > hbreak bump
        !> continue
        Remote failure reply: 0e
        "
    )
    .sends(CODE_ONLY);

    let mut s = Session::lldb(config());
    transcript!(
        s,
        "
        !> memory read {UNMAPPED:#x}
        memory read failed
        "
    )
    .sends(CODE_ONLY);
}

#[test]
fn ext() {
    let config = |fail| Config {
        fail,
        error_messages_ext: true,
        rle: false,
        ..config(MSG)
    };
    let msg = format!("{MSG} (14)");

    let mut s = Session::lldb(config(Some(MSG)));
    transcript!(
        s,
        "
        !> memory read {UNMAPPED:#x}
        memory read failed
        "
    )
    .sends(&lldb_error(&msg));

    // the target doesn't have to come up with a message
    let mut s = Session::lldb(config(None));
    transcript!(
        s,
        "
        !> memory read {UNMAPPED:#x}
        memory read failed
        "
    )
    .sends("$E79#");

    let Some(mut s) = gdb(config(Some(MSG))) else {
        return;
    };
    transcript!(
        s,
        "
        > hbreak bump
        !> continue
        Remote failure reply: {msg}
        "
    );
}
