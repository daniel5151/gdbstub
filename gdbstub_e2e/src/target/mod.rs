//! A target that supports (almost) everything `gdbstub` does, and logs every
//! call that it gets.
//!
//! `Target` implementations are allowed to enable and disable extensions at
//! runtime, which means that a single type is enough to test all of them.
//!
//! Calls that only read state aren't logged, as the debugger issues plenty of
//! those on its own accord.

mod base;
mod breakpoints;
mod extended_mode;
mod host_io;
mod info;
mod resume;
mod tracepoints;

pub use resume::RunStop;

use crate::log::Log;
use armv4t_emu::Mode as CpuMode;
use armv4t_emu::reg;
use armv4t_machine::Action;
use armv4t_machine::Machine;
use gdbstub::common::Signal;
use gdbstub::common::Tid;
use gdbstub::common::xml::XmlCache;
use gdbstub::common::xml::XmlWriter;
use gdbstub::target::Target;
use gdbstub::target::TargetDescriptionXml;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext;
use gdbstub::target::ext::base::BaseOps;
use gdbstub::target::ext::error_messages::ErrorMessageWriter;
use gdbstub::target::ext::error_messages::ErrorMessages;
use gdbstub::target::ext::section_offsets::Offsets;
use gdbstub_arch::arm::Armv4t;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::ops::Range;

use crate::log::log_call;

const EFAULT: u8 = 14;

/// Format bytes for the log.
fn text(bytes: &[u8]) -> String {
    bytes.escape_ascii().to_string()
}

/// Which of the `BaseOps` to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threads {
    /// `BaseOps::SingleThread`
    Single,
    /// `BaseOps::MultiThread`, with the given number of threads.
    Multi(usize),
}

/// Something that a target reports of its own accord.
#[allow(missing_docs)] // 1:1 with the methods of `StopReasonReporter`
#[derive(Clone, Copy, Debug)]
pub enum Syscall {
    /// Print to the debugger's console. Unlike the others, this doesn't stop.
    Print(&'static str),
    Library,
    Exec(&'static str),
    Fork(usize),
    Vfork(usize),
    VforkDone,
    Terminated(Signal),
}

/// What the target looks like, and what it supports.
///
/// By default, only the basics are enabled. Anything that changes how debuggers
/// behave in general (e.g: a memory map) is something tests have to opt into.
#[allow(missing_docs)] // mostly 1:1 with the corresponding `Target` methods
pub struct Config {
    /// Load the guest program (see [`guest`](crate::guest)) into memory. If
    /// unset, memory starts out zeroed, and thread `N` starts at address
    /// `0xN000`.
    pub guest: bool,
    /// Whether to load the guest's ELF into the debugger as well.
    pub symbols: bool,
    pub threads: Threads,
    /// Accessing these addresses results in a (non-fatal) error.
    pub unmapped: Range<u32>,
    /// Have anything that's likely to fail on real hardware (e.g: setting
    /// breakpoints) fail with this message. Includes `unmapped`.
    pub fail: Option<&'static str>,
    /// Report the message via `ErrorMessages`, instead of `TargetError`.
    pub error_messages_ext: bool,

    // ---- on by default ---- //
    pub no_ack_mode: bool,
    pub rle: bool,
    pub error_messages: bool,
    pub x_upcase_packet: bool,
    pub single_register_access: bool,
    pub resume: bool,
    pub single_step: bool,
    pub range_step: bool,
    pub sw_breakpoint: bool,
    pub hw_breakpoint: bool,
    pub hw_watchpoint: bool,
    pub monitor_cmd: bool,
    pub catch_syscalls: bool,

    // ---- off by default ---- //
    pub x_lowcase_packet: bool,
    pub reverse_exec: bool,
    pub extended_mode: bool,
    pub tracepoints: bool,
    pub flash: bool,
    /// Describe registers via `qRegisterInfo`, _instead_ of a target XML.
    pub lldb_register_info: bool,
    pub host_info: bool,
    pub process_info: bool,
    pub section_offsets: Option<fn() -> Offsets<u32>>,
    /// Enables `HostIo`, with these files.
    pub files: Option<Vec<(&'static str, Vec<u8>)>>,
    pub memory_map: Option<fn(&mut XmlWriter<'_>)>,
    pub memory_map_cache: Option<XmlCache<Vec<u8>>>,
    pub exec_file: Option<&'static str>,
    pub auxv: Option<&'static [(u32, u32)]>,
    pub libraries: Option<fn(&mut XmlWriter<'_>)>,
    /// Invalidated by [`Syscall::Library`].
    pub libraries_cache: Option<XmlCache<[u8; 1024]>>,
    pub libraries_svr4: Option<fn(&mut XmlWriter<'_>)>,
    /// Raw trace buffer contents.
    pub trace_buffer: Vec<u8>,
    /// Have the first syscall do something, instead of nothing at all.
    pub syscall: Option<Syscall>,
    /// Whether to report which core a thread stopped on.
    pub stop_core: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            guest: false,
            symbols: true,
            threads: Threads::Single,
            unmapped: 0..0,
            fail: None,
            error_messages_ext: false,

            no_ack_mode: true,
            rle: true,
            error_messages: true,
            x_upcase_packet: true,
            single_register_access: true,
            resume: true,
            single_step: true,
            range_step: true,
            sw_breakpoint: true,
            hw_breakpoint: true,
            hw_watchpoint: true,
            monitor_cmd: true,
            catch_syscalls: true,

            x_lowcase_packet: false,
            reverse_exec: false,
            extended_mode: false,
            tracepoints: false,
            flash: false,
            lldb_register_info: false,
            host_info: false,
            process_info: false,
            section_offsets: None,
            files: None,
            memory_map: None,
            memory_map_cache: None,
            exec_file: None,
            auxv: None,
            libraries: None,
            libraries_cache: None,
            libraries_svr4: None,
            trace_buffer: vec![],
            syscall: None,
            stop_core: false,
        }
    }
}

/// How the target should run, the next time it's resumed.
enum Mode {
    /// The action to perform for each CPU. `None` for ones that stay stopped.
    Forward(Vec<Option<Action>>),
    Reverse(Action),
}

pub struct TestTarget {
    pub(crate) cfg: Config,
    pub log: Log,
    pub machine: Machine,
    mode: Mode,
    /// The CPU whose turn it is to execute an instruction.
    next_cpu: usize,
    /// Set in response to a Ctrl-C.
    pub interrupted: bool,
    files: BTreeMap<String, Vec<u8>>,
    /// Paths of open files. The fd is the index.
    fds: Vec<Option<String>>,
    trace: tracepoints::Trace,
    /// See [`Config::error_messages_ext`].
    last_error: Option<&'static str>,
}

impl TestTarget {
    pub fn new(cfg: Config, log: Log) -> TestTarget {
        let cpus = match cfg.threads {
            Threads::Single => 1,
            Threads::Multi(n) => n,
        };
        let guest = cfg.guest.then(|| {
            let path = crate::guest();
            std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        });
        let max_history = if cfg.reverse_exec { usize::MAX } else { 0 };
        let machine = Machine::new(cpus, guest.as_deref(), max_history)
            .unwrap_or_else(|e| panic!("bad guest: {e}"));
        let mut target = TestTarget {
            log,
            machine,
            mode: Mode::Forward(vec![None; cpus]),
            next_cpu: 0,
            interrupted: false,
            files: cfg
                .files
                .iter()
                .flatten()
                .map(|(path, data)| (path.to_string(), data.clone()))
                .collect(),
            fds: vec![],
            trace: Default::default(),
            last_error: None,
            cfg,
        };
        target.reset();
        target
    }

    /// Reset the machine.
    ///
    /// Every register of every CPU gets a distinct value, which makes it
    /// obvious if gdbstub or the debugger mix any of them up.
    pub fn reset(&mut self) {
        self.machine.reset();
        self.next_cpu = 0;
        for (i, cpu) in self.machine.cpus.iter_mut().enumerate() {
            let tid = i as u32 + 1;
            for r in 0..13 {
                cpu.reg_set(CpuMode::User, r, tid << 16 | 0x100 | u32::from(r));
            }
            cpu.reg_set(CpuMode::User, reg::SP, 0x10_0000 * tid);
            // without a guest, execution runs through zeroed-out memory, which
            // decodes as a series of `andeq r0, r0, r0` (i.e: a nop)
            if !self.cfg.guest {
                cpu.reg_set(CpuMode::User, reg::PC, 0x1000 * tid);
            }
        }
    }

    /// See [`Config::fail`].
    fn check_fail(&mut self) -> TargetResult<(), Self> {
        match self.cfg.fail {
            Some(msg) if self.cfg.error_messages_ext => {
                self.last_error = Some(msg);
                Err(TargetError::Errno(EFAULT))
            }
            Some(msg) => Err(TargetError::errno_with_msg(EFAULT, msg)),
            None => Ok(()),
        }
    }

    /// The core to include when reporting that `tid` stopped.
    pub fn stop_core(&self, tid: Tid) -> Option<usize> {
        self.cfg.stop_core.then(|| tid_to_cpu(tid))
    }
}

fn cpu_to_tid(cpu: usize) -> Tid {
    Tid::MIN.saturating_add(cpu)
}

fn tid_to_cpu(tid: Tid) -> usize {
    tid.get() - 1
}

/// Implement `support_*` methods. An entry's `#[...]` condition decides whether
/// the extension is enabled. Entries without one always are.
macro_rules! support {
    ($($(#[$cond:expr])? fn $method:ident -> $ops:ty;)*) => {
        $(fn $method(&mut self) -> Option<$ops> {
            $(
                #[allow(clippy::redundant_closure_call)]
                let enabled: bool = ($cond)(&self.cfg);
                if !enabled {
                    return None;
                }
            )?
            Some(self)
        })*
    };
}
use support;

impl ErrorMessages for TestTarget {
    fn error_message(&mut self, code: u8, msg: &mut ErrorMessageWriter<'_>) {
        if let Some(err) = self.last_error.take() {
            // in multiple parts, on purpose
            let _ = write!(msg, "{err} ({code})");
        }
    }
}

impl Target for TestTarget {
    type Arch = Armv4t;
    type Error = &'static str;
    type Tid = Tid;

    fn base_ops(&mut self) -> BaseOps<'_, Armv4t, Self::Error, Tid> {
        match self.cfg.threads {
            Threads::Single => BaseOps::SingleThread(self),
            Threads::Multi(_) => BaseOps::MultiThread(self),
        }
    }

    fn arch(&self) -> &Armv4t {
        &Armv4t
    }

    // some tests deliberately omit breakpoint support
    fn guard_rail_implicit_sw_breakpoints(&self) -> bool {
        true
    }

    fn use_no_ack_mode(&self) -> bool {
        self.cfg.no_ack_mode
    }

    fn use_rle(&self) -> bool {
        self.cfg.rle
    }

    fn use_target_description_xml(&self) -> TargetDescriptionXml {
        match self.cfg.lldb_register_info {
            true => TargetDescriptionXml::Disabled,
            false => TargetDescriptionXml::Full,
        }
    }

    fn use_error_messages(&self) -> bool {
        self.cfg.error_messages
    }

    fn use_x_upcase_packet(&self) -> bool {
        self.cfg.x_upcase_packet
    }

    fn use_x_lowcase_packet(&self) -> bool {
        self.cfg.x_lowcase_packet
    }

    support! {
        #[|cfg: &Config| cfg.sw_breakpoint || cfg.hw_breakpoint || cfg.hw_watchpoint]
        fn support_breakpoints -> ext::breakpoints::BreakpointsOps<'_, Self>;

        #[|cfg: &Config| cfg.monitor_cmd]
        fn support_monitor_cmd -> ext::monitor_cmd::MonitorCmdOps<'_, Self>;

        #[|cfg: &Config| cfg.extended_mode]
        fn support_extended_mode -> ext::extended_mode::ExtendedModeOps<'_, Self>;

        #[|cfg: &Config| cfg.section_offsets.is_some()]
        fn support_section_offsets -> ext::section_offsets::SectionOffsetsOps<'_, Self>;

        #[|cfg: &Config| cfg.tracepoints]
        fn support_tracepoints -> ext::tracepoints::TracepointsOps<'_, Self>;

        #[|cfg: &Config| cfg.memory_map.is_some()]
        fn support_memory_map -> ext::memory_map::MemoryMapOps<'_, Self>;

        #[|cfg: &Config| cfg.flash]
        fn support_flash_operations -> ext::flash::FlashOps<'_, Self>;

        #[|cfg: &Config| cfg.catch_syscalls]
        fn support_catch_syscalls -> ext::catch_syscalls::CatchSyscallsOps<'_, Self>;

        #[|cfg: &Config| cfg.files.is_some()]
        fn support_host_io -> ext::host_io::HostIoOps<'_, Self>;

        #[|cfg: &Config| cfg.error_messages_ext]
        fn support_error_messages -> ext::error_messages::ErrorMessagesOps<'_, Self>;

        #[|cfg: &Config| cfg.exec_file.is_some()]
        fn support_exec_file -> ext::exec_file::ExecFileOps<'_, Self>;

        #[|cfg: &Config| cfg.auxv.is_some()]
        fn support_auxv -> ext::auxv::AuxvOps<'_, Self>;

        #[|cfg: &Config| cfg.libraries.is_some()]
        fn support_libraries -> ext::libraries::LibrariesOps<'_, Self>;

        #[|cfg: &Config| cfg.libraries_svr4.is_some()]
        fn support_libraries_svr4 -> ext::libraries::LibrariesSvr4Ops<'_, Self>;

        #[|cfg: &Config| cfg.host_info]
        fn support_host_info -> ext::host_info::HostInfoOps<'_, Self>;

        #[|cfg: &Config| cfg.process_info]
        fn support_process_info -> ext::process_info::ProcessInfoOps<'_, Self>;
    }
}
