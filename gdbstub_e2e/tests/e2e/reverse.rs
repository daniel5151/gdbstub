//! Reverse execution.

use gdbstub_e2e::*;

fn config(threads: Threads) -> Config {
    Config {
        guest: true,
        reverse_exec: true,
        threads,
        ..Default::default()
    }
}

fn reverse_stepi(threads: Threads) {
    let mut s = Session::gdb(config(threads));
    let tid = match threads {
        Threads::Single => 1,
        Threads::Multi(n) => n,
    };
    transcript!(
        s,
        "
        > set scheduler-locking on
        > thread {tid}
        "
    );
    let (pc, sp) = (s.eval("$pc"), s.eval("$sp"));
    cmd!(s, "stepi");
    assert_ne!(s.eval("$sp"), sp);
    transcript!(
        s,
        "
        > reverse-stepi
        @ reverse_step(tid={tid})
        !@ reverse_cont
        "
    );
    assert_eq!(s.eval("$pc"), pc);
    assert_eq!(s.eval("$sp"), sp);
}

fn reverse_continue(threads: Threads) {
    let mut s = Session::gdb(config(threads));
    // running out of history is worded differently in GDB 15 and GDB 17
    transcript!(
        s,
        "
        > set scheduler-locking on
        > break bump
        > continue
        bump (by=1)
        > continue
        bump (by=2)
        > continue
        bump (by=3)
        > finish
        > p counter
        = 6

        > reverse-continue
        Breakpoint 1,
        bump (by=3)
        @ reverse_cont()
        > p counter
        = 3

        > delete
        > reverse-continue
        ~ No more reverse-execution history|Reached end of recorded history
        @ reverse_cont()
        "
    )
    .sends("replaylog:begin;");
    cmd!(s, "p counter").prints("= 0");
    assert_eq!(s.eval("$pc"), s.eval("&main"));
    assert_eq!(s.eval("$sp"), 0x10_0000);
}

#[test]
fn stepi_single_thread() {
    reverse_stepi(Threads::Single);
}

#[test]
fn stepi_multi_thread() {
    reverse_stepi(Threads::Multi(2));
}

/// GDB only specifies which thread to step if it's different from the last time
/// that it did so, regardless of which threads have stopped since.
#[test]
fn stepi_after_other_thread_stopped() {
    let mut s = Session::gdb(config(Threads::Multi(2)));
    transcript!(
        s,
        "
        > set scheduler-locking on
        > stepi
        > stepi
        > reverse-stepi
        @ reverse_step(tid=1)
        > thread 2
        > stepi
        > thread 1
        > reverse-stepi
        @ reverse_step(tid=1)
        "
    );
}

/// If GDB doesn't ask for a particular thread, the one that was last selected,
/// or that last stopped, is stepped.
#[test]
fn stepi_any_thread() {
    let mut s = Session::gdb(config(Threads::Multi(2)));
    transcript!(
        s,
        "
        > thread 2
        > reverse-stepi
        @ reverse_step(tid=2)
        > set scheduler-locking on
        > thread 1
        > stepi
        > set scheduler-locking off
        > reverse-stepi
        @ reverse_step(tid=1)
        "
    );
}

#[test]
fn continue_single_thread() {
    reverse_continue(Threads::Single);
}

#[test]
fn continue_multi_thread() {
    reverse_continue(Threads::Multi(2));
}
