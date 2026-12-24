//! Execution control.

use super::Config;
use super::Mode;
use super::TestTarget;
use super::cpu_to_tid;
use super::log_call;
use super::support;
use super::tid_to_cpu;
use armv4t_machine::Action;
use armv4t_machine::Stop;
use gdbstub::common::Signal;
use gdbstub::common::Tid;
use gdbstub::target::ext::base::multithread::MultiThreadRangeStepping;
use gdbstub::target::ext::base::multithread::MultiThreadRangeSteppingOps;
use gdbstub::target::ext::base::multithread::MultiThreadResume;
use gdbstub::target::ext::base::multithread::MultiThreadSingleStep;
use gdbstub::target::ext::base::multithread::MultiThreadSingleStepOps;
use gdbstub::target::ext::base::reverse_exec::ReverseCont;
use gdbstub::target::ext::base::reverse_exec::ReverseContOps;
use gdbstub::target::ext::base::reverse_exec::ReverseStep;
use gdbstub::target::ext::base::reverse_exec::ReverseStepOps;
use gdbstub::target::ext::base::singlethread::SingleThreadRangeStepping;
use gdbstub::target::ext::base::singlethread::SingleThreadRangeSteppingOps;
use gdbstub::target::ext::base::singlethread::SingleThreadResume;
use gdbstub::target::ext::base::singlethread::SingleThreadSingleStep;
use gdbstub::target::ext::base::singlethread::SingleThreadSingleStepOps;

/// How many instructions to execute in between checking for incoming data.
const POLL_INTERVAL: usize = 256;

/// Why execution stopped.
pub enum RunStop {
    Machine(Stop),
    /// Executed the syscall that's set up to do [`Config::syscall`].
    Syscall,
}

impl TestTarget {
    /// Run until something happens, or `poll` returns something.
    pub fn run<T>(&mut self, mut poll: impl FnMut() -> Option<T>) -> Result<(Tid, RunStop), T> {
        loop {
            if let Some(incoming) = poll() {
                return Err(incoming);
            }
            for _ in 0..POLL_INTERVAL {
                // execute a single instruction. Going forwards, CPUs take
                // turns, so that only one of them has something to report at
                // any point in time.
                let report = match &self.mode {
                    Mode::Reverse(action) => {
                        let (cpu, stop) = self.machine.exec_reverse(*action);
                        stop.map(|stop| (cpu, RunStop::Machine(stop)))
                    }
                    Mode::Forward(actions) => {
                        let cpu = self.next_cpu;
                        self.next_cpu = (cpu + 1) % actions.len();
                        // this CPU stays stopped
                        let Some(action) = actions[cpu] else {
                            continue;
                        };

                        self.trace.collect(&self.machine, cpu);
                        let pc = self.machine.pc(cpu);
                        let special =
                            self.cfg.syscall.is_some() && self.machine.syscall_at(pc) == Some(4);
                        let stop = self.machine.exec(cpu, action);
                        // stopping on entry to the syscall leaves the PC as it
                        // was
                        match special && self.machine.pc(cpu) != pc {
                            true => Some((cpu, RunStop::Syscall)),
                            false => stop.map(|stop| (cpu, RunStop::Machine(stop))),
                        }
                    }
                };
                if let Some((cpu, stop)) = report {
                    return Ok((cpu_to_tid(cpu), stop));
                }
            }
        }
    }

    fn set_action(&mut self, cpu: usize, action: Action) {
        if !matches!(self.mode, Mode::Forward(_)) {
            self.mode = Mode::Forward(vec![None; self.machine.cpus.len()]);
        }
        if let Mode::Forward(actions) = &mut self.mode {
            actions[cpu] = Some(action);
        }
    }
}

/// Format an optional signal for the log.
fn sig(signal: Option<Signal>) -> String {
    signal.map_or(String::new(), |sig| format!("signal={}", sig.0))
}

/// Like [`sig`], for when it isn't the first argument.
fn and_sig(signal: Option<Signal>) -> String {
    signal.map_or(String::new(), |sig| format!(", signal={}", sig.0))
}

impl SingleThreadResume for TestTarget {
    fn resume(&mut self, signal: Option<Signal>) -> Result<(), Self::Error> {
        log_call!(self, "resume({})", sig(signal));
        self.set_action(0, Action::Continue);
        Ok(())
    }

    support! {
        #[|cfg: &Config| cfg.single_step]
        fn support_single_step -> SingleThreadSingleStepOps<'_, Self>;

        #[|cfg: &Config| cfg.range_step]
        fn support_range_step -> SingleThreadRangeSteppingOps<'_, Self>;

        #[|cfg: &Config| cfg.reverse_exec]
        fn support_reverse_step -> ReverseStepOps<'_, Self>;

        #[|cfg: &Config| cfg.reverse_exec]
        fn support_reverse_cont -> ReverseContOps<'_, Self>;
    }
}

impl SingleThreadSingleStep for TestTarget {
    fn step(&mut self, signal: Option<Signal>) -> Result<(), Self::Error> {
        log_call!(self, "step({})", sig(signal));
        self.set_action(0, Action::Step);
        Ok(())
    }
}

impl SingleThreadRangeStepping for TestTarget {
    fn resume_range_step(&mut self, start: u32, end: u32) -> Result<(), Self::Error> {
        log_call!(self, "resume_range_step({start:#x}, {end:#x})");
        self.set_action(0, Action::RangeStep(start, end));
        Ok(())
    }
}

impl MultiThreadResume for TestTarget {
    fn resume(&mut self) -> Result<(), Self::Error> {
        log_call!(self, "resume()");
        Ok(())
    }

    fn clear_resume_actions(&mut self) -> Result<(), Self::Error> {
        self.mode = Mode::Forward(vec![None; self.machine.cpus.len()]);
        Ok(())
    }

    fn set_resume_action_continue(
        &mut self,
        tid: Option<Tid>,
        signal: Option<Signal>,
    ) -> Result<(), Self::Error> {
        match tid {
            Some(tid) => {
                log_call!(
                    self,
                    "set_resume_action_continue(tid={tid}{})",
                    and_sig(signal)
                );
                self.set_action(tid_to_cpu(tid), Action::Continue);
            }
            None => {
                log_call!(self, "set_resume_action_continue(all{})", and_sig(signal));
                for cpu in 0..self.machine.cpus.len() {
                    self.set_action(cpu, Action::Continue);
                }
            }
        }
        Ok(())
    }

    support! {
        #[|cfg: &Config| cfg.single_step]
        fn support_single_step -> MultiThreadSingleStepOps<'_, Self>;

        #[|cfg: &Config| cfg.range_step]
        fn support_range_step -> MultiThreadRangeSteppingOps<'_, Self>;

        #[|cfg: &Config| cfg.reverse_exec]
        fn support_reverse_step -> ReverseStepOps<'_, Self>;

        #[|cfg: &Config| cfg.reverse_exec]
        fn support_reverse_cont -> ReverseContOps<'_, Self>;
    }
}

impl MultiThreadSingleStep for TestTarget {
    fn set_resume_action_step(
        &mut self,
        tid: Tid,
        signal: Option<Signal>,
    ) -> Result<(), Self::Error> {
        log_call!(self, "set_resume_action_step(tid={tid}{})", and_sig(signal));
        self.set_action(tid_to_cpu(tid), Action::Step);
        Ok(())
    }
}

impl MultiThreadRangeStepping for TestTarget {
    fn set_resume_action_range_step(
        &mut self,
        tid: Tid,
        start: u32,
        end: u32,
    ) -> Result<(), Self::Error> {
        log_call!(
            self,
            "set_resume_action_range_step(tid={tid}, {start:#x}, {end:#x})"
        );
        self.set_action(tid_to_cpu(tid), Action::RangeStep(start, end));
        Ok(())
    }
}

impl ReverseStep for TestTarget {
    fn reverse_step(&mut self, tid: Tid) -> Result<(), Self::Error> {
        log_call!(self, "reverse_step(tid={tid})");
        self.mode = Mode::Reverse(Action::Step);
        Ok(())
    }
}

impl ReverseCont for TestTarget {
    fn reverse_cont(&mut self) -> Result<(), Self::Error> {
        log_call!(self, "reverse_cont()");
        self.mode = Mode::Reverse(Action::Continue);
        Ok(())
    }
}
