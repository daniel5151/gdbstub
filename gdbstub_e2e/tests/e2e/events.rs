//! Things that targets report of their own accord.

use gdbstub::common::Signal;
use gdbstub_e2e::*;

fn config(syscall: Syscall) -> Config {
    Config {
        guest: true,
        syscall: Some(syscall),
        ..Default::default()
    }
}

#[test]
fn print() {
    let mut s = Session::gdb(config(Syscall::Print("hello from the target\n")));
    transcript!(
        s,
        "
        > continue
        hello from the target
        exited with code 021
        @ resume()
        "
    );
}

#[test]
fn print_lldb() {
    let mut s = Session::lldb(Config {
        syscall: Some(Syscall::Print("hello from the target\n")),
        guest: true,
        ..Default::default()
    });
    transcript!(
        s,
        "
        > process continue
        hello from the target
        exited with status = 17
        "
    );
}

#[test]
fn terminated() {
    let mut s = Session::gdb(config(Syscall::Terminated(Signal::SIGSEGV)));
    cmd!(s, "continue").prints("Program terminated with signal SIGSEGV");
    assert_eq!(s.stub_exit(), "TargetTerminated(Signal(11))");
}

#[test]
fn library() {
    let mut s = Session::gdb(config(Syscall::Library));
    transcript!(
        s,
        "
        > set stop-on-solib-events 1
        > continue
        Stopped due to shared library event
        > continue
        exited with code 021
        "
    );
}

#[test]
fn exec() {
    let mut s = Session::gdb(config(Syscall::Exec("/bin/app")));
    transcript!(
        s,
        "
        > catch exec
        > continue
        process 1 is executing new program: /bin/app
        Catchpoint 1 (exec'd /bin/app)
        > continue
        exited with code 021
        "
    );
}

/// This isn't something GDB can stop on, so all it does is resume the target.
#[test]
fn vfork_done() {
    let mut s = Session::gdb(config(Syscall::VforkDone));
    transcript!(
        s,
        "
        > continue
        exited with code 021
        @ resume()
        @ resume()
        "
    );
}

/// GDB implicitly attaches to the child, and then detaches from it again. This
/// relies on telling processes apart.
fn catch_fork(kind: &str, syscall: Syscall) {
    let mut s = Session::gdb(config(syscall));
    transcript!(
        s,
        "
        > catch {kind}
        > continue
        Catchpoint 1 ({kind}ed process 2)
        > continue
        exited with code 021
        "
    );
}

#[test]
#[ignore = "requires multi-process support (#124)"]
fn fork() {
    catch_fork("fork", Syscall::Fork(2));
}

#[test]
#[ignore = "requires multi-process support (#124)"]
fn vfork() {
    catch_fork("vfork", Syscall::Vfork(2));
}

/// GDB keeps track of this, but doesn't show it outside of its MI interface.
#[test]
fn core() {
    let mut s = Session::gdb(Config {
        guest: true,
        threads: Threads::Multi(3),
        stop_core: true,
        ..Default::default()
    });
    transcript!(
        s,
        "
        > set scheduler-locking on
        > thread 2
        > stepi
        @ set_resume_action_step(tid=2)
        "
    )
    .sends("thread:p01.02;core:01;");
}
