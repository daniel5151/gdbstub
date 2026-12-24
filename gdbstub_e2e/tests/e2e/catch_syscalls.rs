//! `catch syscall`.

use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        ..Default::default()
    }
}

#[test]
fn all() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > catch syscall
        > continue
        call to syscall write
        @ enable_catch_syscalls(all)
        @ resume()
        @ disable_catch_syscalls()
        > continue
        returned from syscall write
        > continue
        call to syscall open
        > continue
        returned from syscall open
        > continue
        exited with code 021
        "
    );
}

#[test]
fn filtered() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > catch syscall 5
        > continue
        call to syscall open
        @ enable_catch_syscalls([5])
        @ resume()
        > continue
        returned from syscall open
        > continue
        exited with code 021
        "
    );
}

/// Each thread is in its own syscall.
#[test]
fn multiple_threads() {
    let mut s = Session::gdb(Config {
        threads: Threads::Multi(2),
        ..config()
    });
    transcript!(
        s,
        "
        > set scheduler-locking on
        > catch syscall
        > continue
        call to syscall write
        > thread 2
        > continue
        call to syscall write
        > thread 1
        > continue
        returned from syscall write
        "
    );
}

/// Reversing out of a syscall means that it gets entered all over again.
#[test]
fn reverse_out_of_entry() {
    let mut s = Session::gdb(Config {
        reverse_exec: true,
        ..config()
    });
    transcript!(
        s,
        "
        > catch syscall
        > continue
        call to syscall write
        > reverse-stepi
        > continue
        call to syscall write
        "
    );
}

#[test]
fn delete() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > catch syscall
        > continue
        call to syscall write
        > delete
        > continue
        exited with code 021
        !@ enable_catch_syscalls
        "
    );
}
