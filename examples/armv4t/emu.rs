use crate::DynResult;
use armv4t_emu::Cpu;
use armv4t_machine::Action;
use armv4t_machine::Machine;
use armv4t_machine::Stop;
use gdbstub::common::Pid;
use gdbstub::common::xml::XmlCache;
use gdbstub::target::ext::tracepoints::NewTracepoint;
use gdbstub::target::ext::tracepoints::SourceTracepoint;
use gdbstub::target::ext::tracepoints::Tracepoint;
use gdbstub::target::ext::tracepoints::TracepointAction;
use gdbstub::target::ext::tracepoints::TracepointEnumerateState;
use std::collections::BTreeMap;

/// How many instructions can be executed in reverse.
const MAX_HISTORY: usize = 100_000;

#[derive(Debug)]
pub enum Event {
    Stop(Stop),
    Interrupted,
    Exec(String),
}

#[derive(Clone, Copy)]
pub enum ExecMode {
    Forward(Action),
    Reverse(Action),
}

#[derive(Debug)]
pub struct TraceFrame {
    pub number: Tracepoint,
    pub snapshot: Cpu,
}

/// incredibly barebones armv4t-based emulator
pub struct Emu {
    // example custom register. only read/written to from the GDB client
    pub(crate) custom_reg: u32,

    pub(crate) exec_mode: ExecMode,

    pub(crate) machine: Machine,

    pub(crate) ctrl_c_interrupt: bool,
    pub(crate) fake_exec: Option<String>,

    pub(crate) files: Vec<Option<std::fs::File>>,

    pub(crate) libraries_xml: XmlCache<Vec<u8>>,

    pub(crate) tracepoints: BTreeMap<
        Tracepoint,
        (
            NewTracepoint<u32>,
            Vec<SourceTracepoint<'static, u32>>,
            Vec<TracepointAction<'static, u32>>,
        ),
    >,
    pub(crate) traceframes: Vec<TraceFrame>,
    pub(crate) tracepoint_enumerate_state: TracepointEnumerateState<u32>,
    pub(crate) tracing: bool,
    pub(crate) selected_frame: Option<usize>,

    pub(crate) reported_pid: Pid,
}

impl Emu {
    pub fn new(program_elf: &[u8]) -> DynResult<Emu> {
        Ok(Emu {
            custom_reg: 0x12345678,

            exec_mode: ExecMode::Forward(Action::Continue),

            machine: Machine::new(1, Some(program_elf), MAX_HISTORY)?,

            ctrl_c_interrupt: false,
            fake_exec: None,
            files: Vec::new(),

            libraries_xml: XmlCache::new(Vec::new()),

            tracepoints: BTreeMap::new(),
            traceframes: Vec::new(),
            tracepoint_enumerate_state: Default::default(),
            tracing: false,
            selected_frame: None,

            reported_pid: Pid::new(1).unwrap(),
        })
    }

    /// execute a single instruction, either forwards or backwards
    fn step(&mut self) -> Option<Stop> {
        match self.exec_mode {
            ExecMode::Forward(action) => {
                if self.tracing {
                    let pc = self.machine.pc(0);
                    let snapshot = self.machine.cpus[0];
                    let frames = self
                        .tracepoints
                        .iter()
                        .filter(|(_tracepoint, (ctp, _source, _actions))| {
                            ctp.enabled && ctp.addr == pc
                        })
                        .map(|(tracepoint, _definition)| {
                            // our `tracepoint_define` restricts our loaded
                            // tracepoints to only contain register collect
                            // actions. instead of only collecting the registers
                            // requested in the register mask and recording a
                            // minimal trace frame, we just collect all of them
                            // by cloning the cpu itself.
                            TraceFrame {
                                number: *tracepoint,
                                snapshot,
                            }
                        });
                    self.traceframes.extend(frames);
                }
                self.machine.exec(0, action)
            }
            ExecMode::Reverse(action) => self.machine.exec_reverse(action).1,
        }
    }

    /// run the emulator in accordance with the currently set `ExecutionMode`.
    ///
    /// since the emulator runs in the same thread as the GDB loop, the emulator
    /// will use the provided callback to poll the connection for incoming data
    /// every 1024 steps.
    pub fn run(&mut self, mut poll_incoming_data: impl FnMut() -> bool) -> RunEvent {
        if self.ctrl_c_interrupt {
            self.ctrl_c_interrupt = false;
            return RunEvent::Event(Event::Interrupted);
        }

        if let Some(path) = self.fake_exec.take() {
            return RunEvent::Event(Event::Exec(path));
        }

        let mut cycles = 0;
        loop {
            if cycles % 1024 == 0 {
                // poll for incoming data
                if poll_incoming_data() {
                    break RunEvent::IncomingData;
                }
            }
            cycles += 1;

            if let Some(stop) = self.step() {
                break RunEvent::Event(Event::Stop(stop));
            };
        }
    }
}

pub enum RunEvent {
    IncomingData,
    Event(Event),
}
