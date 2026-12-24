//! The basics, but with LLDB as the client.

use crate::line;
use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        host_info: true,
        process_info: true,
        ..Config::lldb()
    }
}

#[test]
fn registers() {
    let mut s = Session::lldb(config());
    assert_eq!(s.eval("$r3"), 0x10103);
    assert_eq!(s.eval("$sp"), 0x10_0000);
    assert_eq!(s.eval("$cpsr"), 0x10);
    transcript!(
        s,
        "
        > register write r3 0x1234
        @ write_register(tid=1, Gpr(3), 0x1234)
        > register read r3
        r3 = 0x00001234
        > register read r4
        r4 = 0x00010104
        "
    );
}

#[test]
fn memory() {
    let mut s = Session::lldb(config());
    let addr = s.eval("(unsigned)&buffer");
    transcript!(
        s,
        r#"
        > memory write -s 4 {addr:#x} 0x11223344
        @ write_addrs({addr:#x}, "D3\"\x11", tid=1)
        > memory read -f x -s 4 -c 1 {addr:#x}
        0x11223344
        "#
    );
}

/// LLDB expects a different format for binary reads than GDB does, so it must
/// not end up using them.
#[test]
fn binary_memory_reads_enabled() {
    let mut s = Session::lldb(Config {
        x_lowcase_packet: true,
        ..config()
    });
    let addr = s.eval("(unsigned)&buffer");
    transcript!(
        s,
        "
        > memory write {addr:#x} 0x62 0x7d 0x24 0x23 0x2a 0x00 0xff 0x5d
        > memory read -c 8 {addr:#x}
        62 7d 24 23 2a 00 ff 5d
        "
    );
}

#[test]
fn breakpoint_and_exit() {
    let mut s = Session::lldb(config());
    transcript!(
        s,
        "
        > breakpoint set -n bump
        > process continue
        stop reason = breakpoint 1.1
        @ resume()
        "
    );
    let pc = s.eval("$pc");
    // unlike GDB, LLDB inserts breakpoints right away
    transcript!(
        s,
        "
        > breakpoint delete -f
        @ remove_sw_breakpoint({pc:#x}, Arm32)
        > breakpoint set -n bump
        @ add_sw_breakpoint({pc:#x}, Arm32)
        > breakpoint delete -f
        @ remove_sw_breakpoint({pc:#x}, Arm32)
        > process continue
        exited with status = 17
        "
    );
}

#[test]
fn stepping() {
    let mut s = Session::lldb(config());
    let (spin, in_loop) = (line("spin"), line("loop"));
    transcript!(
        s,
        "
        > breakpoint set -n main
        > process continue
        > thread step-over
        demo.c:{spin}
        > breakpoint set -f demo.c -l {in_loop}
        > process continue
        > thread step-in
        bump(by=1)
        > thread step-out
        demo.c:{in_loop}
        "
    );
}

#[test]
fn watchpoint() {
    let mut s = Session::lldb(config());
    let addr = s.eval("(unsigned)&counter");
    transcript!(
        s,
        "
        > watchpoint set variable counter
        > process continue
        stop reason = watchpoint 1
        @ add_hw_watchpoint({addr:#x}, len=4, Write)
        "
    );
}

#[test]
fn threads() {
    let mut s = Session::lldb(Config {
        threads: Threads::Multi(3),
        ..config()
    });
    transcript!(
        s,
        "
        > thread list
        thread #1
        thread #2
        thread #3
        > thread select 2
        "
    );
    assert_eq!(s.eval("$r3"), 0x20103);
    transcript!(
        s,
        "
        > register write r3 0x55
        @ write_register(tid=2, Gpr(3), 0x55)
        > thread select 3
        "
    );
    assert_eq!(s.eval("$r3"), 0x30103);
    transcript!(
        s,
        "
        > thread step-inst
        @ set_resume_action_step(tid=3)
        @ resume()
        "
    );
}

#[test]
fn interrupt() {
    let mut s = Session::lldb(config());
    cmd!(s, "expression spin = 1");
    s.resume_and_interrupt()
        .prints("SIGINT")
        .calls(&["resume()", "interrupt()"]);
    transcript!(
        s,
        "
        > expression spin = 0
        > process continue
        exited with status = 17
        "
    );
}

/// The acknowledgement of a packet has to be sent right away, as LLDB won't do
/// anything until it arrives, even if the response takes a while.
#[test]
fn ack_mode_interrupt() {
    let mut s = Session::lldb(Config {
        no_ack_mode: false,
        ..config()
    });
    cmd!(s, "expression spin = 1");
    s.resume_and_interrupt()
        .prints("SIGINT")
        .calls(&["resume()", "interrupt()"]);
    cmd!(s, "process detach");
}

#[test]
fn host_and_process_info() {
    let mut s = Session::lldb(Config {
        guest: false,
        ..config()
    });
    transcript!(
        s,
        "
        > target list
        arch=armv4t-none-unknown-eabi
        pid=1
        > process status
        Process 1 stopped
        "
    );
}

#[test]
fn detach() {
    let mut s = Session::lldb(config());
    cmd!(s, "process detach");
    assert_eq!(s.stub_exit(), "Disconnect");
}

#[test]
fn kill() {
    let mut s = Session::lldb(config());
    cmd!(s, "process kill");
    assert_eq!(s.stub_exit(), "Kill");
}

/// LLDB waits for a response to `k`, even though the protocol doesn't have one.
#[test]
fn kill_in_extended_mode() {
    let mut s = Session::lldb(Config {
        extended_mode: true,
        ..config()
    });
    cmd!(s, "process kill").calls(&["kill(None)"]);
}

/// Registers can also be described with a target XML.
#[test]
fn target_xml() {
    let mut s = Session::lldb(Config {
        guest: true,
        target_xml: Some(vec![(
            "target.xml",
            r#"<target version="1.0">
                <architecture>armv4t</architecture>
                <feature name="org.gnu.gdb.arm.core">
                    <reg name="r0" bitsize="32"/><reg name="r1" bitsize="32"/>
                    <reg name="r2" bitsize="32"/><reg name="r3" bitsize="32"/>
                    <reg name="r4" bitsize="32"/><reg name="r5" bitsize="32"/>
                    <reg name="r6" bitsize="32"/><reg name="r7" bitsize="32"/>
                    <reg name="r8" bitsize="32"/><reg name="r9" bitsize="32"/>
                    <reg name="r10" bitsize="32"/><reg name="r11" bitsize="32"/>
                    <reg name="r12" bitsize="32"/><reg name="sp" bitsize="32" generic="sp"/>
                    <reg name="lr" bitsize="32" generic="ra"/>
                    <reg name="pc" bitsize="32" generic="pc"/>
                    <reg name="cpsr" bitsize="32" regnum="25" offset="164"/>
                </feature>
            </target>"#,
        )]),
        ..Default::default()
    });
    assert_eq!(s.eval("$r3"), 0x10103);
    assert_eq!(s.eval("$cpsr"), 0x10);
    cmd!(s, "register write r3 0x55").calls(&["write_register(tid=1, Gpr(3), 0x55)"]);
}
