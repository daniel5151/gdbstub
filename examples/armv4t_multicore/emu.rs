use crate::DynResult;
use armv4t_machine::Action;
use armv4t_machine::Machine;
use armv4t_machine::Stop;

#[derive(Debug, Clone, Copy)]
pub enum CpuId {
    Cpu,
    Cop,
}

/// incredibly barebones armv4t-based emulator
pub struct Emu {
    pub(crate) machine: Machine,

    // indexed by `CpuId`. A CPU without an action is "stopped".
    pub(crate) exec_mode: [Option<Action>; 2],
    /// The CPU whose turn it is to execute an instruction.
    next_cpu: CpuId,

    pub(crate) ctrl_c_interrupt: bool,
}

impl Emu {
    pub fn new(program_elf: &[u8]) -> DynResult<Emu> {
        Ok(Emu {
            machine: Machine::new(2, Some(program_elf), 0)?,

            exec_mode: [None; 2],
            next_cpu: CpuId::Cpu,

            ctrl_c_interrupt: false,
        })
    }

    /// Give the next CPU its turn to execute a single instruction, unless it's
    /// stopped.
    ///
    /// Taking turns means that at most one CPU has something to report at any
    /// point in time, so no event gets lost.
    pub fn step(&mut self) -> Option<(Stop, CpuId)> {
        let id = self.next_cpu;
        self.next_cpu = match id {
            CpuId::Cpu => CpuId::Cop,
            CpuId::Cop => CpuId::Cpu,
        };
        let action = self.exec_mode[id as usize]?;
        let stop = self.machine.exec(id as usize, action)?;
        Some((stop, id))
    }

    pub fn run(&mut self, mut poll_incoming_data: impl FnMut() -> bool) -> RunEvent {
        if self.ctrl_c_interrupt {
            self.ctrl_c_interrupt = false;
            return RunEvent::Interrupted;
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

            if let Some((stop, id)) = self.step() {
                break RunEvent::Stop(stop, id);
            };
        }
    }
}

pub enum RunEvent {
    Stop(Stop, CpuId),
    Interrupted,
    IncomingData,
}
