//! Stepping, continuing, and interrupting.

use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        ..Default::default()
    }
}

#[test]
fn stepi() {
    let mut s = Session::gdb(config());
    let pc = s.eval("$pc");
    transcript!(
        s,
        "
        > stepi
        @ step()
        !@ resume
        "
    );
    assert_eq!(s.eval("$pc"), pc + 4);
}

#[test]
fn next_line() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > break main
        > continue
        "
    );
    for cmd in ["next", "step"] {
        let pc = s.eval("$pc");
        let reply = cmd!(s, "{cmd}");
        // the bounds of the first call to `resume_range_step`
        let (start, end) = {
            let hex = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
            let (start, end) = reply
                .calls
                .iter()
                .find_map(|call| call.strip_prefix("resume_range_step(")?.strip_suffix(')'))
                .and_then(|args| args.split_once(", "))
                .unwrap_or_else(|| panic!("no range step in {:?}", reply.calls));
            (hex(start), hex(end))
        };
        assert!(start <= pc && pc < end, "{start:#x} {pc:#x} {end:#x}");
        assert!(s.eval("$pc") >= end);
    }
}

#[test]
fn next_line_without_range_step() {
    let mut s = Session::gdb(Config {
        range_step: false,
        ..config()
    });
    transcript!(
        s,
        "
        > break main
        > continue
        LINE: start
        > next
        LINE: spin
        @ step()
        @ step()
        !@ resume_range_step
        "
    );
}

/// GDB falls back to breakpoints if the target can't single step.
#[test]
fn no_single_step() {
    let mut s = Session::gdb(Config {
        single_step: false,
        range_step: false,
        ..config()
    });
    let pc = s.eval("$pc");
    let next = pc + 4;
    transcript!(
        s,
        "
        > stepi
        !@ step
        @ add_sw_breakpoint({next:#x}, Arm32)
        @ resume()
        "
    );
    assert_eq!(s.eval("$pc"), pc + 4);
}

/// GDB falls back to `c` and `s` if it can't use `vCont`.
#[test]
fn without_vcont() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set remote verbose-resume-packet off
        > stepi
        @ step()
        > break bump
        > continue
        Breakpoint 1, bump (by=1)
        @ resume()
        > delete
        > continue
        exited with code 021
        @ resume()
        "
    );
}

#[test]
fn exit_code() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > continue
        exited with code 021
        @ resume()
        "
    );
}

#[test]
fn signal() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > signal SIGUSR1
        exited with code 021
        @ resume(signal=30)
        "
    );
}

#[test]
fn step_with_signal() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > queue-signal SIGUSR1
        > stepi
        @ step(signal=30)
        "
    );
}

#[test]
fn interrupt() {
    let mut s = Session::gdb(config());
    cmd!(s, "set var spin = 1");
    s.resume_and_interrupt()
        .prints("SIGINT")
        .calls(&["resume()", "interrupt()"]);
    transcript!(
        s,
        "
        > set var spin = 0
        > continue
        exited with code 021
        "
    );
}

#[test]
fn ack_mode() {
    let mut s = Session::gdb(Config {
        no_ack_mode: false,
        ..config()
    });
    let reply = transcript!(
        s,
        "
        > break bump
        > continue
        Breakpoint 1, bump
        "
    );
    assert!(reply.sent.starts_with(b"+"));
    transcript!(
        s,
        "
        > stepi
        @ step()
        > delete
        > continue
        exited with code 021
        "
    );
}
