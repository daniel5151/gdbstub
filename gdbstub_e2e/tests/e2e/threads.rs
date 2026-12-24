//! Targets with multiple threads.

use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        threads: Threads::Multi(3),
        ..Default::default()
    }
}

#[test]
fn list() {
    let mut s = Session::gdb(config());
    let reply = transcript!(
        s,
        "
        > info threads
        (core-1)
        (core-2)
        (core-3)
        "
    );
    assert!(!reply.output.contains("core-4"));
}

#[test]
fn registers_are_per_thread() {
    let mut s = Session::gdb(config());
    for tid in [2, 3, 1] {
        cmd!(s, "thread {tid}");
        for r in [0, 7, 12] {
            assert_eq!(s.eval(&format!("$r{r}")), tid << 16 | 0x100 | r);
        }
    }
    transcript!(
        s,
        "
        > thread 2
        > set $r3 = 0x55
        @ write_register(tid=2, Gpr(3), 0x55)
        > flushregs
        "
    );
    assert_eq!(s.eval("$r3"), 0x55);
    for tid in [1, 3] {
        cmd!(s, "thread {tid}");
        assert_eq!(s.eval("$r3"), tid << 16 | 0x103);
    }
}

#[test]
fn write_all_registers() {
    let mut s = Session::gdb(Config {
        single_register_access: false,
        ..config()
    });
    let main = s.eval("&main");
    transcript!(
        s,
        "
        > thread 2
        > set $r3 = 0x55
        @ write_registers(tid=2, r0=0x20100, pc={main:#x})
        > thread 1
        "
    );
    assert_eq!(s.eval("$r3"), 0x10103);
}

#[test]
fn memory_access_is_per_thread() {
    let mut s = Session::gdb(config());
    let addr = s.eval("&counter");
    for tid in [2, 3, 1] {
        transcript!(
            s,
            r#"
            > thread {tid}
            > set var counter = 1
            @ write_addrs({addr:#x}, "\x01\x00\x00\x00", tid={tid})
            "#
        );
    }
}

#[test]
fn hex_memory_access_is_per_thread() {
    let mut s = Session::gdb(Config {
        x_upcase_packet: false,
        ..config()
    });
    let addr = s.eval("&counter");
    transcript!(
        s,
        r#"
        > thread 2
        > set var counter = 1
        @ write_addrs({addr:#x}, "\x01\x00\x00\x00", tid=2)
        > p counter
        = 1
        "#
    );
}

#[test]
fn step_one_thread() {
    let mut s = Session::gdb(config());
    let main = s.eval("&main");
    transcript!(
        s,
        "
        > set scheduler-locking on
        > thread 2
        > stepi
        @ set_resume_action_step(tid=2)
        @ resume()
        !@ set_resume_action_continue
        "
    );
    assert_eq!(s.eval("$pc"), main + 4);
    for tid in [1, 3] {
        cmd!(s, "thread {tid}");
        assert_eq!(s.eval("$pc"), main);
    }
}

#[test]
fn step_one_thread_without_vcont() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set remote verbose-resume-packet off
        > set scheduler-locking on
        > thread 2
        > stepi
        @ set_resume_action_step(tid=2)
        @ resume()
        !@ set_resume_action_continue
        "
    );
}

/// GDB only specifies which thread to step if it's different from the last time
/// that it did so, regardless of which threads have stopped since.
#[test]
fn step_without_vcont_after_other_thread_stopped() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set scheduler-locking on
        > set remote verbose-resume-packet off
        > stepi
        > set remote verbose-resume-packet on
        > thread 2
        > stepi
        > set remote verbose-resume-packet off
        > thread 1
        > stepi
        @ set_resume_action_step(tid=1)
        @ resume()
        "
    );
}

#[test]
fn step_while_others_run() {
    let mut s = Session::gdb(config());
    let main = s.eval("&main");
    transcript!(
        s,
        "
        > thread 2
        > stepi
        @ set_resume_action_continue(all)
        @ set_resume_action_step(tid=2)
        @ resume()
        "
    );
    assert_eq!(s.eval("$_thread"), 2);
    assert_eq!(s.eval("$pc"), main + 4);
    cmd!(s, "thread 1");
    assert_eq!(s.eval("$pc"), main + 4);
}

#[test]
fn range_step() {
    let mut s = Session::gdb(config());
    let reply = transcript!(
        s,
        "
        > set scheduler-locking on
        > thread 2
        > next
        "
    );
    assert!(
        reply
            .calls
            .iter()
            .any(|call| call.starts_with("set_resume_action_range_step(tid=2, 0x"))
    );
}

#[test]
fn signal() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set scheduler-locking on
        > thread 2
        > queue-signal SIGUSR1
        > stepi
        @ set_resume_action_step(tid=2, signal=30)
        > queue-signal SIGUSR1
        > continue
        @ set_resume_action_continue(tid=2, signal=30)
        "
    );
}

#[test]
fn breakpoint_in_other_thread() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > thread 2
        > set $pc = &bump
        > thread 1
        > break *((char *)&bump + 8)
        > continue
        hit Breakpoint 1
        "
    );
    assert_eq!(s.eval("$_thread"), 2);
    assert_eq!(s.eval("$r4"), 0x20104);
}

#[test]
fn watchpoint_in_other_thread() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > thread 3
        > set $pc = &bump
        > thread 1
        > watch counter
        > continue
        New value =
        "
    );
    assert_eq!(s.eval("$_thread"), 3);
}

#[test]
fn interrupt() {
    let mut s = Session::gdb(Config {
        guest: false,
        ..config()
    });
    s.resume_and_interrupt().prints("SIGINT").calls(&[
        "set_resume_action_continue(all)",
        "resume()",
        "interrupt()",
    ]);
    cmd!(s, "stepi").calls(&["resume()"]);
}
