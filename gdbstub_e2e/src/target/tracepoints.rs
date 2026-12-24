//! Tracepoints. Every frame consists of the registers at the time of the hit.

use super::TestTarget;
use super::base::get_regs;
use super::log_call;
use super::text;
use armv4t_machine::Machine;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::tracepoints::ExperimentExplanation;
use gdbstub::target::ext::tracepoints::ExperimentStatus;
use gdbstub::target::ext::tracepoints::FrameDescription;
use gdbstub::target::ext::tracepoints::FrameRequest;
use gdbstub::target::ext::tracepoints::NewTracepoint;
use gdbstub::target::ext::tracepoints::SourceTracepoint;
use gdbstub::target::ext::tracepoints::TraceBufferConfig;
use gdbstub::target::ext::tracepoints::Tracepoint;
use gdbstub::target::ext::tracepoints::TracepointAction;
use gdbstub::target::ext::tracepoints::TracepointEnumerateState;
use gdbstub::target::ext::tracepoints::TracepointEnumerateStep;
use gdbstub::target::ext::tracepoints::TracepointSource;
use gdbstub::target::ext::tracepoints::TracepointSourceOps;
use gdbstub::target::ext::tracepoints::TracepointStatus;
use gdbstub::target::ext::tracepoints::Tracepoints;
use gdbstub_arch::arm::reg::ArmCoreRegs;

struct Definition {
    new: NewTracepoint<u32>,
    actions: Vec<TracepointAction<'static, u32>>,
    sources: Vec<SourceTracepoint<'static, u32>>,
}

struct Frame {
    tracepoint: Tracepoint,
    regs: ArmCoreRegs,
}

#[derive(Default)]
pub struct Trace {
    defs: Vec<Definition>,
    frames: Vec<Frame>,
    selected: Option<usize>,
    running: bool,
    enumerate_state: TracepointEnumerateState<u32>,
}

impl Trace {
    /// Record a frame, if `cpu` is about to execute a traced instruction.
    pub fn collect(&mut self, machine: &Machine, cpu: usize) {
        if !self.running {
            return;
        }
        let pc = machine.pc(cpu);
        for def in self
            .defs
            .iter()
            .filter(|def| def.new.enabled && def.new.addr == pc)
        {
            self.frames.push(Frame {
                tracepoint: def.new.number,
                regs: get_regs(&machine.cpus[cpu]),
            });
        }
    }

    /// Registers of the currently selected frame (i.e: following a `tfind`).
    pub fn selected_regs(&self) -> Option<&ArmCoreRegs> {
        Some(&self.frames[self.selected?].regs)
    }

    fn def(&mut self, tp: Tracepoint) -> Result<&mut Definition, TargetError<&'static str>> {
        self.defs
            .iter_mut()
            .find(|def| def.new.number == tp)
            .ok_or(TargetError::NonFatal)
    }

    /// Everything about `tp` was reported: move on to whichever one follows it.
    fn next(&self, tp: Tracepoint) -> TracepointEnumerateStep<u32> {
        let mut rest = self.defs.iter().skip_while(|def| def.new.number != tp);
        match rest.nth(1) {
            Some(def) => TracepointEnumerateStep::Next {
                tp: def.new.number,
                addr: def.new.addr,
            },
            None => TracepointEnumerateStep::Done,
        }
    }
}

impl Tracepoints for TestTarget {
    fn tracepoints_init(&mut self) -> TargetResult<(), Self> {
        log_call!(self, "tracepoints_init()");
        self.trace = Default::default();
        Ok(())
    }

    fn tracepoint_create_begin(&mut self, new: NewTracepoint<u32>) -> TargetResult<(), Self> {
        log_call!(
            self,
            "tracepoint_create_begin({}, {:#x}, enabled={}, step={}, pass={})",
            new.number.0,
            new.addr,
            new.enabled,
            new.step_count,
            new.pass_count
        );
        self.trace.defs.push(Definition {
            new,
            actions: vec![],
            sources: vec![],
        });
        Ok(())
    }

    fn tracepoint_create_continue(
        &mut self,
        tp: Tracepoint,
        action: &TracepointAction<'_, u32>,
    ) -> TargetResult<(), Self> {
        let description = match action {
            TracepointAction::Registers { mask } => format!("Registers({mask:02x?})"),
            TracepointAction::Memory {
                basereg,
                offset,
                length,
            } => format!("Memory({basereg:?}, {offset:#x}, {length})"),
            TracepointAction::Expression { expr } => format!("Expression({expr:02x?})"),
        };
        log_call!(
            self,
            "tracepoint_create_continue({}, {})",
            tp.0,
            description
        );
        self.trace.def(tp)?.actions.push(action.get_owned());
        Ok(())
    }

    fn tracepoint_create_complete(&mut self, tp: Tracepoint) -> TargetResult<(), Self> {
        log_call!(self, "tracepoint_create_complete({})", tp.0);
        Ok(())
    }

    fn tracepoint_status(
        &self,
        tp: Tracepoint,
        _addr: u32,
    ) -> TargetResult<TracepointStatus, Self> {
        let hits = self.trace.frames.iter().filter(|f| f.tracepoint == tp);
        Ok(TracepointStatus {
            hit_count: hits.count() as u64,
            bytes_used: 0x20,
        })
    }

    fn tracepoint_enumerate_state(&mut self) -> &mut TracepointEnumerateState<u32> {
        &mut self.trace.enumerate_state
    }

    fn tracepoint_enumerate_start(
        &mut self,
        tp: Option<Tracepoint>,
        f: &mut dyn FnMut(&NewTracepoint<u32>),
    ) -> TargetResult<TracepointEnumerateStep<u32>, Self> {
        let Some(tp) = tp.or(self.trace.defs.first().map(|def| def.new.number)) else {
            return Ok(TracepointEnumerateStep::Done);
        };
        let def = self.trace.def(tp)?;
        f(&def.new);
        Ok(if !def.actions.is_empty() {
            TracepointEnumerateStep::Action
        } else if !def.sources.is_empty() {
            TracepointEnumerateStep::Source
        } else {
            self.trace.next(tp)
        })
    }

    fn tracepoint_enumerate_action(
        &mut self,
        tp: Tracepoint,
        step: u64,
        f: &mut dyn FnMut(&TracepointAction<'_, u32>),
    ) -> TargetResult<TracepointEnumerateStep<u32>, Self> {
        let def = self.trace.def(tp)?;
        f(&def.actions[step as usize]);
        Ok(if step as usize + 1 < def.actions.len() {
            TracepointEnumerateStep::Action
        } else if !def.sources.is_empty() {
            TracepointEnumerateStep::Source
        } else {
            self.trace.next(tp)
        })
    }

    fn trace_buffer_configure(&mut self, config: TraceBufferConfig) -> TargetResult<(), Self> {
        log_call!(self, "trace_buffer_configure({config:?})");
        Ok(())
    }

    fn trace_buffer_request(
        &mut self,
        offset: u64,
        len: usize,
        f: &mut dyn FnMut(&mut [u8]),
    ) -> TargetResult<(), Self> {
        let data = self.cfg.trace_buffer.get_mut(offset as usize..);
        let data = data.unwrap_or(&mut []);
        let len = data.len().min(len);
        if len != 0 {
            f(&mut data[..len]);
        }
        Ok(())
    }

    fn trace_experiment_status(
        &self,
        report: &mut dyn FnMut(ExperimentStatus<'_>),
    ) -> TargetResult<(), Self> {
        report(match self.trace.running {
            true => ExperimentStatus::Running,
            false => ExperimentStatus::NotRunning,
        });
        Ok(())
    }

    fn trace_experiment_info(
        &self,
        report: &mut dyn FnMut(ExperimentExplanation<'_>),
    ) -> TargetResult<(), Self> {
        report(ExperimentExplanation::Frames(self.trace.frames.len()));
        Ok(())
    }

    fn trace_experiment_start(&mut self) -> TargetResult<(), Self> {
        log_call!(self, "trace_experiment_start()");
        self.trace.running = true;
        Ok(())
    }

    fn trace_experiment_stop(&mut self) -> TargetResult<(), Self> {
        log_call!(self, "trace_experiment_stop()");
        self.trace.running = false;
        Ok(())
    }

    fn select_frame(
        &mut self,
        frame: FrameRequest<u32>,
        report: &mut dyn FnMut(FrameDescription),
    ) -> TargetResult<(), Self> {
        log_call!(self, "select_frame({frame:x?})");
        let matches = |f: &Frame| match frame {
            FrameRequest::Select(_) => true,
            FrameRequest::AtPC(pc) => f.regs.pc == pc,
            FrameRequest::Hit(tp) => f.tracepoint == tp,
            FrameRequest::Between(start, end) => (start..=end).contains(&f.regs.pc),
            FrameRequest::Outside(start, end) => !(start..=end).contains(&f.regs.pc),
        };
        // aside from when selecting a specific one, the search starts at the
        // frame following the current one
        let start = match frame {
            FrameRequest::Select(n) => n as usize,
            _ => self.trace.selected.map_or(0, |n| n + 1),
        };

        let mut frames = self.trace.frames.iter().enumerate().skip(start);
        let found = frames.find(|(_, f)| matches(f));
        if let Some((n, f)) = found {
            report(FrameDescription::FrameNumber(n as u64));
            report(FrameDescription::Hit(f.tracepoint));
        }
        self.trace.selected = found.map(|(n, _)| n);
        Ok(())
    }

    fn support_tracepoint_source(&mut self) -> Option<TracepointSourceOps<'_, Self>> {
        Some(self)
    }
}

impl TracepointSource for TestTarget {
    fn tracepoint_attach_source(
        &mut self,
        src: SourceTracepoint<'_, u32>,
    ) -> TargetResult<(), Self> {
        log_call!(
            self,
            "tracepoint_attach_source({}, {:?}, \"{}\")",
            src.number.0,
            src.kind,
            text(&src.bytes)
        );
        self.trace.def(src.number)?.sources.push(src.get_owned());
        Ok(())
    }

    fn tracepoint_enumerate_source(
        &mut self,
        tp: Tracepoint,
        step: u64,
        f: &mut dyn FnMut(&SourceTracepoint<'_, u32>),
    ) -> TargetResult<TracepointEnumerateStep<u32>, Self> {
        let def = self.trace.def(tp)?;
        f(&def.sources[step as usize]);
        Ok(if step as usize + 1 < def.sources.len() {
            TracepointEnumerateStep::Source
        } else {
            self.trace.next(tp)
        })
    }
}
