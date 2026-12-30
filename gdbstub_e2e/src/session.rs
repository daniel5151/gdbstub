//! Launching and controlling a debugger.

use crate::env;
use crate::log::CALLS;
use crate::log::Event;
use crate::log::Log;
use crate::log::log_call;
use crate::registers::Registers;
use crate::target::Config;
use crate::target::RunStop;
use crate::target::Syscall;
use crate::target::TestTarget;
use crate::target::Threads;
use armv4t_machine::Stop;
use armv4t_machine::WatchKind as MachineWatchKind;
use gdbstub::arch::Arch;
use gdbstub::common::Signal;
use gdbstub::common::Tid;
use gdbstub::conn::Connection;
use gdbstub::stub::GdbStub;
use gdbstub::stub::GdbStubError;
use gdbstub::stub::state_machine::GdbStubState;
use gdbstub::stub::state_machine::StateToken;
use gdbstub::stub::state_machine::state;
use gdbstub::target::ext::base::reverse_exec::ReplayLogPosition;
use gdbstub::target::ext::breakpoints::WatchKind;
use gdbstub::target::ext::catch_syscalls::CatchSyscallPosition;
use regex::Regex;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fs::File;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixListener;
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;
use tempfile::TempDir;

/// How long to wait before concluding that something hung.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Marks the end of a message to / from the driver.
const END: &str = "-----END-----";

const DRIVER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/driver/driver.py");

/// Something for the driver to do. See `driver/driver.py`.
#[derive(Clone, Copy)]
enum Request<'a> {
    /// Run a debugger command.
    Cmd(&'a str),
    /// Evaluate an expression.
    Eval(&'a str),
    /// Open a prompt.
    Interact,
    /// LLDB only.
    Resume,
    /// LLDB only.
    Interrupt,
}

/// How the request shows up in the log.
impl Display for Request<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Request::Cmd(cmd) => write!(f, "{cmd}"),
            Request::Eval(expr) => write!(f, "(eval) {expr}"),
            Request::Interact => write!(f, "(interact)"),
            Request::Resume => write!(f, "(resume)"),
            Request::Interrupt => write!(f, "(interrupt)"),
        }
    }
}

/// Run a command that's expected to succeed, and return a [`Reply`]. Takes a
/// format string.
///
/// ```text
/// cmd!(s, "x/4xb {addr:#x}").prints("0x2a");
/// ```
///
/// This is for a single command with at most one check. Use
/// [`transcript!`](crate::transcript) for anything beyond that.
#[macro_export]
macro_rules! cmd {
    ($session:expr, $($cmd:tt)+) => {
        $session.run(&format!($($cmd)+))
    };
}

/// Run a series of commands, and check what each of them does. Takes a format
/// string.
///
/// ```text
/// transcript!(
///     s,
///     "
///     > continue
///     Breakpoint 1, bump
///     @ add_sw_breakpoint({addr:#x}, Arm32)
///     @ resume()
///     "
/// );
/// ```
///
/// | | |
/// | --- | --- |
/// | `> cmd` | run a command that's expected to succeed |
/// | `!> cmd` | run a command that's expected to fail with the error that follows |
/// | `@ call(args)` | the target got this call (see [`Reply::calls`]) |
/// | `!@ method` | the target never got this call (see [`Reply::never_calls`]) |
/// | `~ regex` | the debugger printed something that matches this |
/// | anything else | the debugger printed this (see [`Reply::prints`]) |
///
/// Both calls and output have to show up in the order they're listed, but there
/// may be others in between. `!@` applies to the entire command, regardless of
/// where it's listed. Leading and trailing whitespace is ignored.
///
/// `~` is meant for output that varies across debugger versions. List the known
/// variants explicitly (e.g: `~ foo|bar`) rather than broad wildcards so
/// unexpected changes still fail. Because this is a format string, literal
/// braces must be doubled (e.g: `\d{{4}}`).
///
/// Evaluates to the [`Reply`] of the _last_ command, for any checks that don't
/// have a syntax of their own.
///
/// That's all there is to it, and that's on purpose. Use regular code for
/// anything more involved.
#[macro_export]
macro_rules! transcript {
    ($session:expr, $($script:tt)+) => {
        $session.transcript(&format!($($script)+))
    };
}

/// Which debugger to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Client {
    Gdb,
    Lldb,
}

/// A stub runner that a debugger session can connect to.
pub(crate) trait Stub: Send {
    /// Run the stub until the debugger disconnects.
    fn run(&mut self, socket: UnixStream, log: Log) -> Result<String, String>;
}

impl Stub for TestTarget {
    fn run(&mut self, socket: UnixStream, log: Log) -> Result<String, String> {
        run_stub(socket, self, log)
    }
}

/// A running debugger, along with the stub it's connected to.
///
/// All methods panic if something unexpected happens, and will include a log of
/// the entire session when they do. This includes the stub failing with an
/// error, which is also checked for when the session is dropped.
pub struct Session {
    client: Client,
    debugger: Child,
    /// Connection to the driver.
    ctl: BufReader<UnixStream>,
    extended_mode: bool,
    /// `None` while the stub thread has it.
    target: Option<Box<dyn Stub>>,
    stub: Option<JoinHandle<Box<dyn Stub>>>,
    /// See [`connect_error`](Self::connect_error).
    expect_error: bool,
    log: Log,
    /// Everything the debugger prints ends up in here.
    output: File,
    dir: TempDir,
}

impl Session {
    /// Launch GDB, and connect it to a target.
    #[track_caller]
    pub fn gdb(cfg: Config) -> Session {
        let mut session = Session::launch(Client::Gdb, cfg);
        session.connect();
        session
    }

    /// Launch LLDB, and connect it to a target.
    #[track_caller]
    pub fn lldb(cfg: Config) -> Session {
        let mut session = Session::launch(Client::Lldb, cfg);
        session.connect();
        session
    }

    /// Launch a debugger without connecting it to the target yet. Useful to
    /// change settings that affect how it connects.
    #[track_caller]
    pub fn launch(client: Client, cfg: Config) -> Session {
        let symbols = (cfg.guest && cfg.symbols).then(env::guest);
        let extended_mode = cfg.extended_mode;
        let mut session = Session::launch_with(client, Some("armv4t"), |log| {
            Box::new(TestTarget::new(cfg, log))
        });
        session.extended_mode = extended_mode;
        if let Some(guest) = symbols {
            let guest = guest.display();
            session.run(&match client {
                Client::Gdb => format!("file {guest}"),
                Client::Lldb => format!("target create {guest}"),
            });
        }
        session
    }

    /// Launch a debugger against a register-only test target (does not
    /// [`connect`](Self::connect) yet).
    #[track_caller]
    pub fn registers<A: Arch + Send + 'static>(client: Client, target: Registers<A>) -> Session {
        Session::launch_with(client, None, |log| Box::new(target.with_log(log)))
    }

    #[track_caller]
    fn launch_with(
        client: Client,
        default_arch: Option<&str>,
        target: impl FnOnce(Log) -> Box<dyn Stub>,
    ) -> Session {
        let dir = tempfile::tempdir().expect("could not create temporary directory");
        let ctl_path = dir.path().join("ctl");
        let listener = UnixListener::bind(&ctl_path).expect("could not create control socket");

        let mut cmd = match client {
            Client::Gdb => {
                let mut cmd = Command::new(env::gdb());
                // not `-batch`, since that rules out `interactive_debug`
                cmd.args(["-nx", "-q"])
                    .args(["-ex", "set confirm off"])
                    .args(["-ex", "set pagination off"])
                    .args(["-ex", "set width 0"])
                    // don't try to make use of the host's files
                    .args(["-ex", "set sysroot /nonexistent"])
                    .args(["-ex", &format!("source {DRIVER}")]);
                if let Some(arch) = default_arch {
                    cmd.args(["-iex", &format!("set architecture {arch}")]);
                }
                cmd
            }
            Client::Lldb => {
                let mut cmd = Command::new(env::lldb());
                cmd.args(["--no-lldbinit", "--batch"]);
                if let Some(arch) = default_arch {
                    cmd.args(["-o", &format!("settings set target.default-arch {arch}")]);
                }
                cmd.args(["-o", &format!("command script import {DRIVER}")]);
                cmd
            }
        };
        let output = dir.path().join("output");
        let stdout = File::create(&output).expect("could not create output file");
        let output = File::open(&output).expect("could not open output file");
        let debugger = cmd
            .env("GDBSTUB_E2E_CTL", &ctl_path)
            // debuggers behave differently depending on the user's environment
            .env("HOME", dir.path())
            .env("LC_ALL", "C.UTF-8")
            .env_remove("DEBUGINFOD_URLS")
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(stdout.try_clone().expect("could not clone output file"))
            .stderr(stdout)
            .spawn()
            .unwrap_or_else(|e| panic!("could not launch {cmd:?}: {e}"));

        let log = Log::default();
        let mut session = Session {
            client,
            debugger,
            ctl: BufReader::new(UnixStream::pair().expect("could not create socket").0),
            extended_mode: false,
            target: Some(target(log.clone())),
            stub: None,
            expect_error: false,
            log,
            output,
            dir,
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(listener.accept()));
        session.ctl = match rx.recv_timeout(TIMEOUT) {
            Ok(Ok((ctl, _))) => BufReader::new(ctl),
            _ => session.fail("the debugger didn't start up"),
        };
        session.set_timeout(Some(TIMEOUT));
        session.printed(); // skip any startup messages
        session
    }

    /// Connect to the target.
    #[track_caller]
    pub fn connect(&mut self) -> Reply {
        let cmd = self.start_stub();
        self.run(&cmd)
    }

    /// Connect LLDB to the target as a remote platform rather than a process,
    /// enabling `platform file` commands against the stub.
    #[track_caller]
    pub fn connect_platform(&mut self) -> Reply {
        self.start_stub();
        self.run("platform select remote-gdb-server");
        let path = self.dir.path().join("stub");
        self.run(&format!(
            "platform connect unix-connect://{}",
            path.display()
        ))
    }

    /// Like [`connect`](Self::connect), but expects the stub to fail with an
    /// error during connection, returning the formatted error string.
    #[track_caller]
    pub fn connect_error(&mut self) -> String {
        self.expect_error = true;
        let cmd = self.start_stub();
        // We don't care how the debugger reacts after the stub disconnects.
        self.request(Request::Cmd(&cmd));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match self.log.end() {
                Some(Err(e)) => return e,
                Some(Ok(reason)) => self.fail(&format!("the stub didn't fail: {reason}")),
                None if Instant::now() > deadline => self.fail("the stub is still running"),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }

    /// Returns the command that connects the debugger to the stub.
    fn start_stub(&mut self) -> String {
        let mut target = self.target.take().expect("already connected");
        let extended = self.extended_mode;

        let path = self.dir.path().join("stub");
        // left over from a previous connection
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("could not create stub socket");
        let log = self.log.clone();
        self.stub = Some(std::thread::spawn(move || {
            let (socket, _) = listener.accept().expect("could not accept connection");
            // if the target panics, the test should fail as well
            let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                target.run(socket, log.clone())
            }));
            log.push(Event::End(end.unwrap_or_else(|_| Err("panicked".into()))));
            target
        }));

        let path = path.display();
        match self.client {
            Client::Gdb if extended => format!("target extended-remote {path}"),
            Client::Gdb => format!("target remote {path}"),
            Client::Lldb => format!("process connect --plugin gdb-remote unix-connect://{path}"),
        }
    }

    /// Wait for the stub to finish, and return why it did. e.g: `Kill`.
    #[track_caller]
    pub fn stub_exit(&mut self) -> String {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match self.log.end() {
                Some(Ok(reason)) => return reason,
                Some(Err(e)) => self.fail(&format!("the stub failed: {e}")),
                None if Instant::now() > deadline => self.fail("the stub is still running"),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }

    /// Disconnect GDB, and then connect to the very same target again.
    #[track_caller]
    pub fn reconnect(&mut self) -> Reply {
        self.run("disconnect");
        let stub = self.stub.take().expect("not connected");
        let deadline = Instant::now() + TIMEOUT;
        while !stub.is_finished() {
            if Instant::now() > deadline {
                self.fail("the stub didn't notice the disconnect");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        match stub.join() {
            Ok(target) => self.target = Some(target),
            Err(_) => self.fail("the stub thread panicked"),
        }
        self.connect()
    }

    /// See [`cmd!`].
    #[track_caller]
    pub fn run(&mut self, cmd: &str) -> Reply {
        let (ok, reply) = self.request(Request::Cmd(cmd));
        match ok {
            true => reply,
            false => self.fail(&format!("`{cmd}` failed: {}", reply.output)),
        }
    }

    /// See [`transcript!`].
    #[track_caller]
    pub fn transcript(&mut self, script: &str) -> Reply {
        let mut steps: Vec<(&str, Vec<&str>)> = vec![];
        for line in script.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if line.starts_with("> ") || line.starts_with("!> ") {
                steps.push((line, vec![]));
            } else if let Some((_, checks)) = steps.last_mut() {
                checks.push(line);
            } else {
                self.fail("transcripts have to start with a command");
            }
        }

        let mut last = None;
        for (cmd, checks) in steps {
            let reply = if let Some(cmd) = cmd.strip_prefix("!> ") {
                // a command with a typo in it fails just as well
                if checks
                    .iter()
                    .all(|s| s.starts_with("@ ") || s.starts_with("!@ "))
                {
                    self.fail(&format!("`!> {cmd}` is missing the expected error"));
                }
                let (ok, reply) = self.request(Request::Cmd(cmd));
                match ok {
                    false => reply,
                    true => self.fail(&format!("`{cmd}` succeeded unexpectedly: {}", reply.output)),
                }
            } else {
                self.run(&cmd["> ".len()..])
            };
            let mut output = reply.output.as_str();
            let mut calls = reply.calls.iter();
            for line in &checks {
                if let Some(method) = line.strip_prefix("!@ ") {
                    reply.never_calls(method);
                } else if let Some(call) = line.strip_prefix("@ ") {
                    if !calls.any(|c| c == call) {
                        reply.fail(&format!("expected a call to `{call}` (in this order)"));
                    }
                } else if let Some(regex) = line.strip_prefix("~ ") {
                    let regex = match Regex::new(regex) {
                        Ok(regex) => regex,
                        Err(e) => self.fail(&format!("invalid regex: {e}")),
                    };
                    match regex.find(output) {
                        Some(found) => output = &output[found.end()..],
                        None => reply.fail(&format!(
                            "expected something matching `{regex}` in output (in this order)"
                        )),
                    }
                } else {
                    match output.split_once(line) {
                        Some((_, rest)) => output = rest,
                        None => reply.fail(&format!("expected {line:?} in output (in this order)")),
                    }
                }
            }
            last = Some(reply);
        }
        match last {
            Some(reply) => reply,
            None => self.fail("transcripts have to contain a command"),
        }
    }

    /// Take control of the debugger, right in the middle of a test.
    ///
    /// This opens a prompt in the terminal that the test was started from.
    /// Ctrl-C interrupts the target as usual, and Ctrl-D resumes the test, with
    /// any changes that were made still in place.
    #[track_caller]
    #[deprecated = "only meant for debugging a test locally, and must not be committed"]
    pub fn interactive_debug(&mut self) {
        self.set_timeout(None);
        let (ok, reply) = self.request(Request::Interact);
        self.set_timeout(Some(TIMEOUT));
        if !ok {
            self.fail(&format!("could not open a prompt: {}", reply.output));
        }
    }

    /// Evaluate an expression that results in an integer. e.g: `$pc`.
    #[track_caller]
    pub fn eval(&mut self, expr: &str) -> u32 {
        let (ok, reply) = self.request(Request::Eval(expr));
        // LLDB sometimes prints things on its own, ahead of the result
        match reply
            .output
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .parse::<i64>()
        {
            Ok(val) if ok => val as u32,
            _ => self.fail(&format!("could not evaluate `{expr}`: {}", reply.output)),
        }
    }

    /// Resume the target, and press Ctrl-C once it's running.
    #[track_caller]
    pub fn resume_and_interrupt(&mut self) -> Reply {
        let start = self.log.position();
        match self.client {
            Client::Gdb => {
                self.log.push(Event::Command("continue".into()));
                self.send(Request::Cmd("continue"));
            }
            Client::Lldb => {
                let (ok, reply) = self.request(Request::Resume);
                if !ok {
                    self.fail(&format!("could not resume: {}", reply.output));
                }
            }
        }

        let deadline = Instant::now() + TIMEOUT;
        while !self
            .log
            .calls_since(start)
            .iter()
            .any(|call| call.starts_with("resume("))
        {
            if Instant::now() > deadline {
                self.fail("the target never got resumed");
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        self.log
            .push(Event::Command(Request::Interrupt.to_string()));
        let (ok, output) = match self.client {
            Client::Gdb => {
                let pid = self.debugger.id().to_string();
                let status = Command::new("kill").args(["-INT", &pid]).status();
                if !status.is_ok_and(|status| status.success()) {
                    self.fail("could not send SIGINT to the debugger");
                }
                self.recv()
            }
            Client::Lldb => {
                self.send(Request::Interrupt);
                self.recv()
            }
        };
        let reply = self.reply("continue + interrupt", start, output);
        match ok {
            true => reply,
            false => self.fail(&format!("could not interrupt: {}", reply.output)),
        }
    }

    #[track_caller]
    fn request(&mut self, request: Request<'_>) -> (bool, Reply) {
        // Important guard rail: deny any attempts to use GDB's `maintenance
        // packet` or LLDB's `process plugin packet send`, including any
        // abbreviations.
        if let Request::Cmd(cmd) = request {
            let words: Vec<_> = cmd.split_whitespace().collect();
            let matches = |full: &[&str]| {
                words.len() > full.len() && full.iter().zip(&words).all(|(f, w)| f.starts_with(w))
            };
            let sends_raw_packet = matches(&["maintenance", "packet"])
                || matches(&["mt", "packet"])
                || matches(&["process", "plugin", "packet", "send"]);

            if sends_raw_packet {
                self.fail(&format!(
                    "`{cmd}` isn't allowed, as it tests what we think the debugger sends, rather than \
                    what it does send. Try to get it to send the packet on its own instead (e.g: \
                    using `set remote <name>-packet off`)."
                ));
            }
        }
        let start = self.log.position();
        self.log.push(Event::Command(request.to_string()));
        self.send(request);
        let (ok, output) = self.recv();
        (ok, self.reply(request, start, output))
    }

    #[track_caller]
    fn reply(&mut self, what: impl Display, start: usize, output: String) -> Reply {
        if let Some(Err(e)) = self.log.end()
            && !self.expect_error
        {
            self.fail(&format!("`{what}` broke the stub: {e}"));
        }
        Reply {
            output,
            calls: self.log.calls_since(start),
            sent: self.log.sent_since(start),
            log: self.log.clone(),
        }
    }

    fn set_timeout(&self, timeout: Option<Duration>) {
        let ctl = self.ctl.get_ref();
        ctl.set_read_timeout(timeout)
            .expect("could not set timeout");
    }

    /// Send a request to the driver. See `driver.py` for a description of the
    /// protocol.
    #[track_caller]
    fn send(&mut self, request: Request<'_>) {
        let (op, arg) = match request {
            Request::Cmd(cmd) => ("CMD", cmd),
            Request::Eval(expr) => ("EVAL", expr),
            Request::Interact => ("INTERACT", ""),
            Request::Resume => ("RESUME", ""),
            Request::Interrupt => ("INTERRUPT", ""),
        };
        assert!(!arg.lines().any(|line| line == END), "can't send {arg:?}");
        let msg = format!("-----BEGIN {op}-----\n{arg}\n{END}\n");
        if let Err(e) = Write::write_all(self.ctl.get_mut(), msg.as_bytes()) {
            self.fail(&format!("could not send command to debugger: {e}"));
        }
    }

    #[track_caller]
    fn recv(&mut self) -> (bool, String) {
        let ok = match self.recv_line().as_str() {
            "-----BEGIN OK-----" => true,
            "-----BEGIN ERROR-----" => false,
            line => self.fail(&format!("bad response from driver: {line:?}")),
        };
        let mut text = vec![];
        loop {
            match self.recv_line() {
                line if line == END => break,
                line => text.push(line),
            }
        }
        (ok, self.printed() + &text.join("\n"))
    }

    #[track_caller]
    fn recv_line(&mut self) -> String {
        let mut line = vec![];
        match self.ctl.read_until(b'\n', &mut line) {
            Ok(_) if line.pop() == Some(b'\n') => String::from_utf8_lossy(&line).into_owned(),
            Ok(_) => self.fail("the debugger crashed"),
            Err(_) => self.fail("timed out waiting for the debugger"),
        }
    }

    /// Everything the debugger printed since the last time this was called.
    fn printed(&mut self) -> String {
        let mut data = vec![];
        let _ = self.output.read_to_end(&mut data);
        String::from_utf8_lossy(&data).into_owned()
    }

    /// Panic, and include everything that may help with figuring out why.
    #[track_caller]
    fn fail(&mut self, why: &str) -> ! {
        let _ = self.debugger.kill();
        // the reason might very well be an error in the stub, so give it a
        // chance to end up in the log
        let deadline = Instant::now() + Duration::from_secs(1);
        while self.stub.as_ref().is_some_and(|stub| !stub.is_finished())
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        let output = std::fs::read_to_string(self.dir.path().join("output")).unwrap_or_default();
        panic!(
            "{why}\n\n---- session ----\n{}\n---- {:?} output ----\n{output}",
            self.log.render(),
            self.client,
        )
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.debugger.kill();
            let _ = self.debugger.wait();
            return;
        }

        // the driver returns once the control socket is closed, after which
        // the debugger exits as well
        let _ = self.ctl.get_ref().shutdown(Shutdown::Both);
        let deadline = Instant::now() + TIMEOUT;
        while !self.debugger.try_wait().is_ok_and(|res| res.is_some()) {
            if Instant::now() > deadline {
                self.fail("the debugger didn't exit");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        while !self.stub.as_ref().is_none_or(|stub| stub.is_finished()) {
            if Instant::now() > deadline {
                self.fail("the stub is still running after the debugger exited");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if let Some(Err(e)) = self.log.end()
            && !self.expect_error
        {
            self.fail(&format!("the stub failed while exiting: {e}"));
        }
    }
}

/// The result of running a command.
pub struct Reply {
    /// What the debugger printed.
    pub output: String,
    /// Which target methods got called.
    pub calls: Vec<String>,
    /// The raw bytes that the stub sent to the debugger. Only needed to check
    /// things that debuggers don't otherwise show, such as the encoding.
    pub sent: Vec<u8>,
    log: Log,
}

impl Reply {
    /// Check that the debugger printed `text`.
    #[track_caller]
    pub fn prints(&self, text: &str) -> &Reply {
        if !self.output.contains(text) {
            self.fail(&format!("expected output to contain {text:?}"));
        }
        self
    }

    /// Check that these target methods got called, in this order. Other calls
    /// are allowed to happen in between.
    ///
    /// Use [`Reply::calls`] directly when an exact match is needed.
    #[track_caller]
    pub fn calls(&self, expected: &[&str]) -> &Reply {
        let mut calls = self.calls.iter();
        for expected in expected {
            if !calls.any(|call| call == expected) {
                self.fail(&format!("expected a call to `{expected}` (in this order)"));
            }
        }
        self
    }

    /// Check that no call to `method` was made.
    #[track_caller]
    pub fn never_calls(&self, method: &str) -> &Reply {
        // or else a typo would pass. `CALLS` tells apart methods that weren't
        // called from ones that don't exist.
        assert!(
            CALLS
                .iter()
                .any(|call| call.split('(').next() == Some(method)),
            "there's no method called `{method}`"
        );
        if let Some(call) = self
            .calls
            .iter()
            .find(|call| call.split('(').next() == Some(method))
        {
            self.fail(&format!("unexpected call to `{call}`"));
        }
        self
    }

    /// Check that the stub sent `text` to the debugger.
    ///
    /// Only meant for things that the debugger doesn't make use of, and that
    /// therefore don't affect what it prints.
    #[track_caller]
    pub fn sends(&self, text: &str) -> &Reply {
        if !self.sent.windows(text.len()).any(|w| w == text.as_bytes()) {
            self.fail(&format!("expected the stub to send {text:?}"));
        }
        self
    }

    #[track_caller]
    fn fail(&self, why: &str) -> ! {
        panic!(
            "{why}\n\n---- output ----\n{}\n---- calls ----\n{}\n\n---- session ----\n{}",
            self.output,
            self.calls.join("\n"),
            self.log.render()
        )
    }
}

/// Connection to the debugger, which logs all traffic.
pub(crate) struct Socket {
    tx: UnixStream,
    /// Written, but not yet flushed.
    pending: Vec<u8>,
    /// Filled by a background thread, which makes it possible to poll.
    rx: mpsc::Receiver<u8>,
    log: Log,
}

impl Socket {
    pub(crate) fn new(tx: UnixStream, log: Log) -> std::io::Result<Socket> {
        let mut socket = tx.try_clone()?;
        let (send, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n @ 1..) = socket.read(&mut buf) {
                for byte in &buf[..n] {
                    if send.send(*byte).is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Socket {
            tx,
            pending: Vec::new(),
            rx,
            log,
        })
    }

    /// Wait for a byte. Returns `None` if the debugger hung up.
    pub(crate) fn recv(&self) -> Option<u8> {
        self.rx.recv().ok().map(|byte| self.received(byte))
    }

    fn received(&self, byte: u8) -> u8 {
        self.log.push(Event::Rx(vec![byte]));
        byte
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // the background thread's handle would otherwise keep the connection
        // open
        let _ = self.tx.shutdown(Shutdown::Both);
    }
}

impl Connection for Socket {
    type Error = std::io::Error;

    fn write(&mut self, byte: u8) -> std::io::Result<()> {
        self.log.push(Event::Tx(vec![byte]));
        self.pending.push(byte);
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Write::write_all(&mut self.tx, &self.pending)?;
        self.pending.clear();
        Ok(())
    }
}

/// Run the stub until the debugger disconnects.
fn run_stub(socket: UnixStream, target: &mut TestTarget, log: Log) -> Result<String, String> {
    let err = |e: GdbError| e.to_string();
    const HUNG_UP: &str = "client hung up";

    let socket = Socket::new(socket, log.clone()).map_err(|e| e.to_string())?;
    let (mut gdb, mut token) = GdbStub::new(socket)
        .run_state_machine(target)
        .map_err(err)?;
    loop {
        token = match gdb.state(token) {
            GdbStubState::Idle(mut gdb) => {
                let conn = gdb.borrow_conn();
                let Ok(byte) = conn.rx.recv() else {
                    return Ok(HUNG_UP.into());
                };
                conn.received(byte);
                gdb.incoming_data(target, byte).map_err(err)?
            }
            GdbStubState::Running(gdb) if std::mem::take(&mut target.interrupted) => gdb
                .report_stop(target)
                .signal(Signal::SIGINT)
                .map_err(err)?,
            GdbStubState::Running(mut gdb) => {
                let conn = gdb.borrow_conn();
                let res = target.run(|| match conn.rx.try_recv() {
                    Ok(byte) => Some(Some(byte)),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => Some(None),
                });
                match res {
                    Err(None) => return Ok(HUNG_UP.into()),
                    Err(Some(byte)) => {
                        conn.received(byte);
                        gdb.incoming_data(target, byte).map_err(err)?
                    }
                    Ok((tid, stop)) => report_stop(gdb, target, tid, stop).map_err(err)?,
                }
            }
            GdbStubState::CtrlCInterrupt(gdb) => {
                log_call!(target, "interrupt()");
                target.interrupted = true;
                gdb.interrupt_handled()
            }
            // in extended mode, the connection outlives whatever was being
            // debugged, and it's up to us to keep serving it
            GdbStubState::Disconnected(gdb) if target.cfg.extended_mode => gdb.return_to_idle(),
            GdbStubState::Disconnected(mut gdb) => {
                // the debugger still acknowledges the final packet, and fails
                // if the connection is already closed by then
                if !target.cfg.no_ack_mode {
                    let conn = gdb.borrow_conn();
                    while let Ok(byte) = conn.rx.recv_timeout(TIMEOUT) {
                        conn.received(byte);
                    }
                }
                return Ok(format!("{:?}", gdb.get_reason()));
            }
        }
    }
}

type GdbRunning<'sm, 'a> = state::Running<'sm, 'a, TestTarget, Socket>;
type GdbError = GdbStubError<&'static str, std::io::Error>;

fn report_stop(
    mut gdb: GdbRunning<'_, '_>,
    target: &mut TestTarget,
    tid: Tid,
    stop: RunStop,
) -> Result<StateToken, GdbError> {
    let is_multi_thread = matches!(target.cfg.threads, Threads::Multi(_));
    let core = target.stop_core(tid);
    let stop = match stop {
        RunStop::Machine(stop) => stop,
        RunStop::Syscall => {
            let child = |pid| Tid::new(pid).expect("zero isn't a valid ID");
            return match target.cfg.syscall.expect("only reported if it is set") {
                Syscall::Print(text) => {
                    gdb.console_writer(target).write_raw(text.as_bytes())?;
                    Ok(gdb.no_transition())
                }
                Syscall::Library => {
                    if let Some(cache) = &mut target.cfg.libraries_cache {
                        cache.invalidate();
                    }
                    gdb.report_stop(target).library(tid)?.done()
                }
                Syscall::Exec(path) => gdb.report_stop(target).exec(path)?.done(),
                Syscall::Fork(pid) => gdb.report_stop(target).fork(tid, child(pid))?.done(),
                Syscall::Vfork(pid) => gdb.report_stop(target).vfork(tid, child(pid))?.done(),
                Syscall::VforkDone => gdb.report_stop(target).vfork_done(tid)?.done(),
                Syscall::Terminated(signal) => gdb.report_stop(target).terminated(signal),
            };
        }
    };
    let report = match stop {
        // `done_step` can't specify which thread it was that stopped
        Stop::Step if is_multi_thread => gdb
            .report_stop(target)
            .signal_with_thread(Signal::SIGTRAP, tid)?,
        Stop::Step => return gdb.report_stop(target).done_step(),
        Stop::SwBreak => gdb.report_stop(target).swbreak(tid)?,
        Stop::HwBreak => gdb.report_stop(target).hwbreak(tid)?,
        Stop::Watch(kind, addr) => {
            let kind = match kind {
                MachineWatchKind::Read => WatchKind::Read,
                MachineWatchKind::Write => WatchKind::Write,
                MachineWatchKind::ReadWrite => WatchKind::ReadWrite,
            };
            gdb.report_stop(target).watch(tid, kind, addr)?
        }
        Stop::SyscallEntry(num) => {
            gdb.report_stop(target)
                .catch_syscall(Some(tid), num, CatchSyscallPosition::Entry)?
        }
        Stop::SyscallReturn(num) => {
            gdb.report_stop(target)
                .catch_syscall(Some(tid), num, CatchSyscallPosition::Return)?
        }
        Stop::HistoryStart => gdb
            .report_stop(target)
            .replay_log(Some(tid), ReplayLogPosition::Begin)?,
        Stop::Exited(code) => return gdb.report_stop(target).exited(code),
    };
    match core {
        Some(core) => report.add_core(core)?.done(),
        None => report.done(),
    }
}
