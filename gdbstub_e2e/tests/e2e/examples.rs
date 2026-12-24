//! Smoke tests for the binaries in the repo's `examples` directory.

use gdbstub_e2e::*;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Kills the process on drop, so that nothing is left behind.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Start an example, and run some GDB commands against it. Returns what GDB
/// printed, along with the still running example.
fn debug(name: &str, commands: &[&str]) -> (String, Process) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("socket");
    let mut server = Process(
        Command::new(example(name))
            .arg("--uds")
            .arg(&socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_until("the example to start listening", || {
        assert!(server.0.try_wait().unwrap().is_none(), "example exited");
        let sockets = std::fs::read_to_string("/proc/net/unix").unwrap();
        let socket = socket.to_str().unwrap();
        // the fourth column has a flag set for sockets that accept connections
        sockets.lines().any(|line| {
            line.ends_with(socket) && line.split_whitespace().nth(3) == Some("00010000")
        })
    });

    let output = dir.path().join("output");
    let file = std::fs::File::create(&output).unwrap();
    let mut cmd = Command::new(gdb());
    cmd.args(["-nx", "-q", "-batch"]);
    let connect = format!("target remote {}", socket.display());
    for command in [connect.as_str()].iter().chain(commands) {
        cmd.args(["-ex", command]);
    }
    let mut client = Process(
        cmd.env("HOME", dir.path())
            .env("LC_ALL", "C.UTF-8")
            .env_remove("DEBUGINFOD_URLS")
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .spawn()
            .unwrap(),
    );
    wait_until("GDB to exit", || client.0.try_wait().unwrap().is_some());

    (std::fs::read_to_string(output).unwrap(), server)
}

#[track_caller]
fn assert_prints(output: &str, expected: &[&str]) {
    for text in expected {
        assert!(output.contains(text), "expected {text:?} in:\n{output}");
    }
}

#[test]
fn armv4t() {
    let (output, mut server) = debug(
        "armv4t",
        &[
            "p/x $pc",
            "p/x $sp",
            "p/x $lr",
            "break *($pc + 4)",
            "continue",
            "p/x $pc",
            "stepi",
            "reverse-stepi",
            "p/x $pc",
            "monitor ping",
            "detach",
        ],
    );
    assert_prints(
        &output,
        &[
            "$1 = 0x55550000",
            "$2 = 0x10000000",
            "$3 = 0x12345678",
            "Breakpoint 1, ",
            "$4 = 0x55550004",
            "$5 = 0x55550004",
            "pong!",
            "detached",
        ],
    );
    // once detached, the example runs to completion on its own
    wait_until("the example to exit", || {
        server.0.try_wait().unwrap().is_some()
    });
    assert!(server.0.wait().unwrap().success());
}

#[test]
fn armv4t_exit() {
    let (output, _server) = debug("armv4t", &["continue"]);
    assert_prints(
        &output,
        &[
            "Program completed. Return value: 32773",
            "exited with code 05",
        ],
    );
}

#[test]
fn armv4t_multicore() {
    let (output, mut server) = debug(
        "armv4t_multicore",
        &[
            "info threads",
            "p/x $pc",
            "break *($pc + 4)",
            "continue",
            "p/x $pc",
            "continue",
            "p/x $pc",
            "detach",
        ],
    );
    assert_prints(
        &output,
        &[
            "Thread 1.1",
            "Thread 1.2",
            "$1 = 0x55550000",
            "Thread 1 hit Breakpoint 1, ",
            "$2 = 0x55550004",
            "Thread 2 hit Breakpoint 1, ",
            "$3 = 0x55550004",
            "detached",
        ],
    );
    wait_until("the example to exit", || {
        server.0.try_wait().unwrap().is_some()
    });
    assert!(server.0.wait().unwrap().success());
}
