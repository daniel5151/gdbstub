//! The bare minimum. If these fail, there's little point in looking at the
//! rest.

use gdbstub_e2e::*;

#[test]
fn gdb() {
    let mut s = Session::gdb(Config::default());
    assert_eq!(s.eval("$pc"), 0x1000);
    transcript!(
        s,
        "
        > stepi
        @ step()
        > monitor hi
        you said: hi
        "
    );
    assert_eq!(s.eval("$pc"), 0x1004);
    s.resume_and_interrupt()
        .prints("SIGINT")
        .calls(&["resume()", "interrupt()"]);
}

#[test]
fn lldb() {
    let mut s = Session::lldb(Config::default());
    assert_eq!(s.eval("$pc"), 0x1000);
    transcript!(
        s,
        "
        > thread step-inst
        @ step()
        > process plugin packet monitor hi
        you said: hi
        "
    );
    assert_eq!(s.eval("$pc"), 0x1004);
    s.resume_and_interrupt()
        .prints("SIGINT")
        .calls(&["resume()", "interrupt()"]);
}
