//! `target extended-remote`, and everything that comes with it.

use gdbstub_e2e::*;

fn extended() -> Config {
    Config {
        guest: true,
        extended_mode: true,
        ..Default::default()
    }
}

/// `qCRC` starts with the name of an extended mode packet (`qC`).
#[test]
fn compare_sections() {
    let mut s = Session::gdb(extended());
    cmd!(s, "compare-sections .text").prints(": matched.");
}

#[test]
fn aslr() {
    let mut s = Session::gdb(extended());
    transcript!(
        s,
        r#"
        > set remote exec-file /bin/app

        > set disable-randomization on
        > starti
        @ cfg_aslr(enabled=false)
        @ run(Some("/bin/app"), [])

        > set disable-randomization off
        > starti
        @ cfg_aslr(enabled=true)
        @ run(Some("/bin/app"), [])
        "#
    );
}

fn exec_file() -> Session {
    let mut s = Session::gdb(extended());
    cmd!(s, "set remote exec-file /bin/app");
    s
}

#[test]
fn run_args() {
    let mut s = Session::gdb(extended());
    transcript!(
        s,
        r#"
        > starti a "b c" d
        @ run(None, ["a", "b c", "d"])
        > set remote exec-file /bin/app
        > set args
        > starti
        @ run(Some("/bin/app"), [])
        "#
    );
}

/// GDB falls back to `R` if it can't use `vRun`. Unlike with most packets,
/// sending a response to it breaks everything that follows.
#[test]
fn restart() {
    let mut s = Session::gdb(extended());
    let main = s.eval("&main");
    transcript!(
        s,
        "
        > set remote run-packet off
        > stepi
        > starti
        Program stopped.
        @ restart()
        "
    );
    assert_eq!(s.eval("$pc"), main);
    cmd!(s, "continue").prints("exited with code 021");
}

#[test]
fn run_multi_threaded() {
    let mut s = Session::gdb(Config {
        threads: Threads::Multi(3),
        ..extended()
    });
    transcript!(
        s,
        r#"
        > set remote exec-file /bin/app
        > starti
        @ run(Some("/bin/app"), [])
        > info threads
        Thread 1.1
        Thread 1.2
        Thread 1.3
        "#
    );
}

/// A new process starts over from the beginning.
#[test]
fn run_restarts() {
    let mut s = exec_file();
    let main = s.eval("&main");
    transcript!(
        s,
        "
        > stepi
        > starti
        "
    );
    assert_eq!(s.eval("$pc"), main);
    transcript!(
        s,
        r#"
        > continue
        exited with code 021
        > starti
        @ run(Some("/bin/app"), [])
        "#
    );
}

#[test]
fn environment() {
    let mut s = exec_file();
    transcript!(
        s,
        r#"
        > set environment FOO=a b
        > set environment EMPTY=
        > unset environment BAR
        > starti
        @ reset_env()
        @ set_env(EMPTY, None)
        @ set_env(FOO, Some("a b"))
        @ remove_env(BAR)
        @ run(Some("/bin/app"), [])
        "#
    );
}

#[test]
fn working_dir() {
    let mut s = exec_file();
    transcript!(
        s,
        r#"
        > set cwd /some/dir
        > starti
        @ cfg_working_dir(Some("/some/dir"))
        > set cwd
        > starti
        @ cfg_working_dir(None)
        "#
    );
}

#[test]
fn startup_with_shell() {
    let mut s = exec_file();
    for (setting, enabled) in [("off", false), ("on", true)] {
        transcript!(
            s,
            "
            > set startup-with-shell {setting}
            > starti
            @ cfg_startup_with_shell(enabled={enabled})
            "
        );
    }
}

#[test]
fn kill() {
    let mut s = exec_file();
    transcript!(
        s,
        r#"
        > kill
        @ kill(Some(1))
        > starti
        @ run(Some("/bin/app"), [])
        > stepi
        @ step()
        "#
    );
}

#[test]
fn detach_and_attach() {
    let mut s = exec_file();
    transcript!(
        s,
        "
        > detach
        detached
        > attach 1
        @ attach(1)
        > info inferiors
        process 1
        > stepi
        @ step()
        "
    );
}

#[test]
fn detach_without_extended_mode() {
    let mut s = Session::gdb(Config::default());
    cmd!(s, "detach");
    assert_eq!(s.stub_exit(), "Disconnect");
}

#[test]
fn kill_without_extended_mode() {
    let mut s = Session::gdb(Config::default());
    cmd!(s, "kill");
    assert_eq!(s.stub_exit(), "Kill");
}

/// GDB only uses `k` if `vKill` is disabled.
#[test]
fn kill_using_k_without_extended_mode() {
    let mut s = Session::launch(Client::Gdb, Config::default());
    cmd!(s, "set remote kill-packet off");
    // GDB refuses to use `k` if it can tell processes apart
    cmd!(s, "set remote multiprocess-feature-packet off");
    s.connect();
    cmd!(s, "kill");
    assert_eq!(s.stub_exit(), "Kill");
}
