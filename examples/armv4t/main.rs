//! An incredibly simple emulator to run elf binaries compiled with
//! `arm-none-eabi-cc -march=armv4t`. It's not modeled after any real-world
//! system.

use armv4t_machine::Action;
use armv4t_machine::Stop;
use armv4t_machine::WatchKind as MachineWatchKind;
use gdbstub::common::Signal;
use gdbstub::conn::Connection;
use gdbstub::conn::ConnectionExt;
use gdbstub::stub::DisconnectReason;
use gdbstub::stub::GdbStub;
use gdbstub::stub::run_blocking;
use gdbstub::target::Target;
use std::net::TcpListener;
use std::net::TcpStream;
#[cfg(unix)]
use std::os::unix::net::UnixListener;
#[cfg(unix)]
use std::os::unix::net::UnixStream;

type DynResult<T> = Result<T, Box<dyn std::error::Error>>;

const TEST_PROGRAM_ELF: &[u8] = include_bytes!("test_bin/test.elf");

mod emu;
mod gdb;

fn wait_for_tcp(port: u16) -> DynResult<TcpStream> {
    let sockaddr = format!("127.0.0.1:{}", port);
    eprintln!("Waiting for a GDB connection on {:?}...", sockaddr);

    let sock = TcpListener::bind(sockaddr)?;
    let (stream, addr) = sock.accept()?;
    eprintln!("Debugger connected from {}", addr);

    Ok(stream)
}

#[cfg(unix)]
fn wait_for_uds(path: &str) -> DynResult<UnixStream> {
    match std::fs::remove_file(path) {
        Ok(_) => {}
        Err(e) => match e.kind() {
            std::io::ErrorKind::NotFound => {}
            _ => return Err(e.into()),
        },
    }

    eprintln!("Waiting for a GDB connection on {}...", path);

    let sock = UnixListener::bind(path)?;
    let (stream, addr) = sock.accept()?;
    eprintln!("Debugger connected from {:?}", addr);

    Ok(stream)
}

enum EmuGdbEventLoop {}

impl run_blocking::BlockingEventLoop for EmuGdbEventLoop {
    type Target = emu::Emu;
    type Connection = Box<dyn ConnectionExt<Error = std::io::Error>>;

    #[allow(clippy::type_complexity)]
    fn wait_for_stop_reason<'a>(
        target: &mut emu::Emu,
        mut simple_stub: run_blocking::SimpleStub<'a, Self::Target, Self::Connection>,
    ) -> Result<
        run_blocking::Event<'a, Self::Target, Self::Connection>,
        run_blocking::WaitForStopReasonError<
            <Self::Target as Target>::Error,
            <Self::Connection as Connection>::Error,
        >,
    > {
        // The `armv4t` example runs the emulator in the same thread as the GDB
        // state machine loop. As such, it uses a simple poll-based model to
        // check for interrupt events, whereby the emulator will check if there
        // is any incoming data over the connection, and pause execution with a
        // synthetic `RunEvent::IncomingData` event.
        //
        // In more complex integrations, the target will probably be running in
        // a separate thread, and instead of using a poll-based model to check
        // for incoming data, you'll want to use some kind of "select" based
        // model to simultaneously wait for incoming GDB data coming over the
        // connection, along with any target-reported stop events.
        //
        // The specifics of how this "select" mechanism work + how the target
        // reports stop events will entirely depend on your project's
        // architecture.
        //
        // Some ideas on how to implement this `select` mechanism:
        //
        // - A mpsc channel
        // - epoll/kqueue
        // - Running the target + stopping every so often to peek the connection
        // - Driving `GdbStub` from various interrupt handlers

        let poll_incoming_data = || {
            // gdbstub takes ownership of the underlying connection, so the
            // `borrow_conn` method is used to borrow the underlying connection
            // back from the stub to check for incoming data.
            simple_stub
                .borrow_conn()
                .peek()
                .map(|b| b.is_some())
                .unwrap_or(true)
        };

        match target.run(poll_incoming_data) {
            emu::RunEvent::IncomingData => {
                let byte = simple_stub
                    .borrow_conn()
                    .read()
                    .map_err(run_blocking::WaitForStopReasonError::Connection)?;
                Ok(simple_stub.incoming_data(target, byte))
            }
            emu::RunEvent::Event(event) => {
                // example of using the console writer to print a message to the
                // GDB console when the target finishes running.
                if matches!(event, emu::Event::Stop(Stop::Exited(_))) {
                    let mut out = simple_stub.console_writer(target);
                    let ret = target.machine.cpus[0].reg_get(armv4t_emu::Mode::User, 0);
                    gdbstub::outputln!(out, "Program completed. Return value: {}", ret);
                }

                // translate emulator stop reason into GDB stop reason
                Ok(simple_stub.report_stop(target, |report_stop| {
                    use gdbstub::target::ext::base::reverse_exec::ReplayLogPosition;
                    use gdbstub::target::ext::breakpoints::WatchKind;
                    use gdbstub::target::ext::catch_syscalls::CatchSyscallPosition;

                    let stop = match event {
                        emu::Event::Stop(stop) => stop,
                        emu::Event::Interrupted => return report_stop.signal(Signal::SIGINT),
                        emu::Event::Exec(path) => return report_stop.exec(path)?.done(),
                    };
                    match stop {
                        Stop::Step => report_stop.done_step(),
                        Stop::Exited(code) => report_stop.exited(code),
                        Stop::SwBreak => report_stop.swbreak(())?.done(),
                        Stop::HwBreak => report_stop.hwbreak(())?.done(),
                        Stop::Watch(kind, addr) => {
                            let kind = match kind {
                                MachineWatchKind::Read => WatchKind::Read,
                                MachineWatchKind::Write => WatchKind::Write,
                                MachineWatchKind::ReadWrite => WatchKind::ReadWrite,
                            };
                            report_stop.watch((), kind, addr)?.done()
                        }
                        Stop::SyscallEntry(num) => report_stop
                            .catch_syscall(None, num, CatchSyscallPosition::Entry)?
                            .done(),
                        Stop::SyscallReturn(num) => report_stop
                            .catch_syscall(None, num, CatchSyscallPosition::Return)?
                            .done(),
                        Stop::HistoryStart => report_stop
                            .replay_log(Some(()), ReplayLogPosition::Begin)?
                            .done(),
                    }
                }))
            }
        }
    }

    fn on_interrupt(target: &mut emu::Emu) -> Result<(), <emu::Emu as Target>::Error> {
        // Because this emulator runs as part of the GDB stub loop, there isn't
        // any special action that needs to be taken to interrupt the
        // underlying target. It is implicitly paused whenever the stub
        // isn't within the `wait_for_stop_reason` callback.
        //
        // as such, we can just set a "flag" bool and use that to immediately
        // report a stop reason the next time we try to resume
        target.ctrl_c_interrupt = true;
        Ok(())
    }
}

fn main() -> DynResult<()> {
    pretty_env_logger::init();

    let mut emu = emu::Emu::new(TEST_PROGRAM_ELF)?;

    let args: Vec<String> = std::env::args().collect();

    let connection: Box<dyn ConnectionExt<Error = std::io::Error>> = {
        if args.get(1).map(|s| s.as_str()) == Some("--uds") {
            #[cfg(not(unix))]
            {
                return Err("Unix Domain Sockets can only be used on Unix".into());
            }
            #[cfg(unix)]
            {
                let path = args.get(2).map(|s| s.as_str()).unwrap_or("/tmp/armv4t_gdb");
                Box::new(wait_for_uds(path)?)
            }
        } else {
            Box::new(wait_for_tcp(9001)?)
        }
    };

    let gdb = GdbStub::new(connection);

    match gdb.run_blocking::<EmuGdbEventLoop>(&mut emu) {
        Ok(disconnect_reason) => match disconnect_reason {
            DisconnectReason::Disconnect => {
                println!("GDB client has disconnected. Running to completion...");
                // nobody's left to handle them. Watchpoints in particular would
                // keep the guest from making progress, as they trigger before
                // the access happens
                emu.machine.clear_breakpoints();
                while !matches!(emu.machine.exec(0, Action::Continue), Some(Stop::Exited(_))) {}
            }
            DisconnectReason::TargetExited(code) => {
                println!("Target exited with code {}!", code)
            }
            DisconnectReason::TargetTerminated(sig) => {
                println!("Target terminated with signal {}!", sig)
            }
            DisconnectReason::Kill => println!("GDB sent a kill command!"),
        },
        Err(e) => {
            if e.is_target_error() {
                println!(
                    "target encountered a fatal error: {}",
                    e.into_target_error().unwrap()
                )
            } else if e.is_connection_error() {
                let (e, kind) = e.into_connection_error().unwrap();
                println!("connection error: {:?} - {}", kind, e,)
            } else {
                println!("gdbstub encountered a fatal error: {}", e)
            }
        }
    }

    let ret = emu.machine.cpus[0].reg_get(armv4t_emu::Mode::User, 0);
    println!("Program completed. Return value: {}", ret);

    Ok(())
}
