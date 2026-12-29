use crate::emu::CpuId;
use crate::emu::Emu;
use armv4t_emu::Memory;
use armv4t_emu::reg;
use armv4t_machine::Action;
use armv4t_machine::Watchpoint;
use gdbstub::common::Signal;
use gdbstub::common::Tid;
use gdbstub::target;
use gdbstub::target::Target;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::base::multithread::MultiThreadBase;
use gdbstub::target::ext::base::multithread::MultiThreadResume;
use gdbstub::target::ext::breakpoints::WatchKind;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfoWriter;
use gdbstub_arch::arm::ArmRegisters;
use gdbstub_arch::arm::Armv4t;
use std::fmt::Write;

pub fn cpuid_to_tid(id: CpuId) -> Tid {
    match id {
        CpuId::Cpu => Tid::new(1).unwrap(),
        CpuId::Cop => Tid::new(2).unwrap(),
    }
}

fn tid_to_cpuid(tid: Tid) -> Result<CpuId, &'static str> {
    match tid.get() {
        1 => Ok(CpuId::Cpu),
        2 => Ok(CpuId::Cop),
        _ => Err("specified invalid core"),
    }
}

impl Target for Emu {
    type Arch = Armv4t;
    type Error = &'static str;
    type Tid = gdbstub::common::Tid;

    #[inline(always)]
    fn arch(&self) -> &Armv4t {
        &Armv4t
    }

    #[inline(always)]
    fn base_ops(&mut self) -> target::ext::base::BaseOps<'_, Self::Arch, Self::Error, Self::Tid> {
        target::ext::base::BaseOps::MultiThread(self)
    }

    #[inline(always)]
    fn support_breakpoints(
        &mut self,
    ) -> Option<target::ext::breakpoints::BreakpointsOps<'_, Self>> {
        Some(self)
    }
}

impl MultiThreadBase for Emu {
    fn read_registers(&mut self, regs: ArmRegisters<'_>, tid: Tid) -> TargetResult<(), Self> {
        let id = tid_to_cpuid(tid).map_err(TargetError::Fatal)?;
        let cpu = &mut self.machine.cpus[id as usize];

        let mode = cpu.mode();

        for (i, reg) in regs.core.r.iter_mut().enumerate() {
            reg.set(cpu.reg_get(mode, i as u8));
        }
        regs.core.sp.set(cpu.reg_get(mode, reg::SP));
        regs.core.lr.set(cpu.reg_get(mode, reg::LR));
        regs.core.pc.set(cpu.reg_get(mode, reg::PC));
        regs.core.cpsr.set(cpu.reg_get(mode, reg::CPSR));

        Ok(())
    }

    fn write_registers(&mut self, regs: ArmRegisters<'_>, tid: Tid) -> TargetResult<(), Self> {
        let id = tid_to_cpuid(tid).map_err(TargetError::Fatal)?;
        let cpu = &mut self.machine.cpus[id as usize];

        let mode = cpu.mode();

        for (i, reg) in regs.core.r.iter().enumerate() {
            cpu.reg_set(mode, i as u8, reg.get());
        }
        cpu.reg_set(mode, reg::SP, regs.core.sp.get());
        cpu.reg_set(mode, reg::LR, regs.core.lr.get());
        cpu.reg_set(mode, reg::PC, regs.core.pc.get());
        cpu.reg_set(mode, reg::CPSR, regs.core.cpsr.get());

        Ok(())
    }

    fn read_addrs(
        &mut self,
        start_addr: u32,
        data: &mut [u8],
        _tid: Tid, // same address space for each core
    ) -> TargetResult<usize, Self> {
        for (addr, val) in (start_addr..).zip(data.iter_mut()) {
            *val = self.machine.mem.r8(addr)
        }
        Ok(data.len())
    }

    fn write_addrs(
        &mut self,
        start_addr: u32,
        data: &[u8],
        _tid: Tid, // same address space for each core
    ) -> TargetResult<(), Self> {
        for (addr, val) in (start_addr..).zip(data.iter().copied()) {
            self.machine.mem.w8(addr, val)
        }
        Ok(())
    }

    fn list_active_threads(
        &mut self,
        register_thread: &mut dyn FnMut(Tid),
    ) -> Result<(), Self::Error> {
        register_thread(cpuid_to_tid(CpuId::Cpu));
        register_thread(cpuid_to_tid(CpuId::Cop));
        Ok(())
    }

    #[inline(always)]
    fn support_resume(
        &mut self,
    ) -> Option<target::ext::base::multithread::MultiThreadResumeOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_thread_extra_info(
        &mut self,
    ) -> Option<gdbstub::target::ext::thread_extra_info::ThreadExtraInfoOps<'_, Self>> {
        Some(self)
    }
}

impl MultiThreadResume for Emu {
    fn resume(&mut self) -> Result<(), Self::Error> {
        // Upon returning from the `resume` method, the target being debugged
        // should be configured to run according to whatever resume actions the
        // GDB client has specified (as specified by `set_resume_action`,
        // `set_resume_range_step`, `set_reverse_{step, continue}`, etc...)
        //
        // In this basic `armv4t_multicore` example, the `resume` method is
        // actually a no-op, as the execution mode of the emulator's interpreter
        // loop has already been modified via the various `set_X` methods.
        //
        // In more complex implementations, it's likely that the target being
        // debugged will be running in another thread / process, and will
        // require some kind of external "orchestration" to set it's execution
        // mode (e.g: modifying the target's process state via platform specific
        // debugging syscalls).

        Ok(())
    }

    fn clear_resume_actions(&mut self) -> Result<(), Self::Error> {
        // We're in all-stop mode (since `gdbstub` doesn't support non-stop
        // yet), so the fact that we're processing commands from the GDB client
        // means that all threads have already stopped, which is represented by
        // the thread being absent from `exec_mode`.
        self.exec_mode = [None; 2];
        Ok(())
    }

    #[inline(always)]
    fn support_single_step(
        &mut self,
    ) -> Option<target::ext::base::multithread::MultiThreadSingleStepOps<'_, Self>> {
        Some(self)
    }

    fn set_resume_action_continue(
        &mut self,
        tid: Option<Tid>,
        signal: Option<Signal>,
    ) -> Result<(), Self::Error> {
        if signal.is_some() {
            return Err("no support for continuing with signal");
        }

        match tid {
            None => {
                for mode in &mut self.exec_mode {
                    mode.get_or_insert(Action::Continue);
                }
            }
            Some(tid) => {
                self.exec_mode[tid_to_cpuid(tid)? as usize] = Some(Action::Continue);
            }
        }

        Ok(())
    }
}

impl target::ext::base::multithread::MultiThreadSingleStep for Emu {
    fn set_resume_action_step(
        &mut self,
        tid: Tid,
        signal: Option<Signal>,
    ) -> Result<(), Self::Error> {
        if signal.is_some() {
            return Err("no support for stepping with signal");
        }

        self.exec_mode[tid_to_cpuid(tid)? as usize] = Some(Action::Step);

        Ok(())
    }
}

impl target::ext::breakpoints::Breakpoints for Emu {
    #[inline(always)]
    fn support_sw_breakpoint(
        &mut self,
    ) -> Option<target::ext::breakpoints::SwBreakpointOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_hw_watchpoint(
        &mut self,
    ) -> Option<target::ext::breakpoints::HwWatchpointOps<'_, Self>> {
        Some(self)
    }
}

impl target::ext::breakpoints::SwBreakpoint for Emu {
    fn add_sw_breakpoint(
        &mut self,
        addr: u32,
        _kind: gdbstub_arch::arm::ArmBreakpointKind,
    ) -> TargetResult<bool, Self> {
        self.machine.add_sw_breakpoint(addr);
        Ok(true)
    }

    fn remove_sw_breakpoint(
        &mut self,
        addr: u32,
        _kind: gdbstub_arch::arm::ArmBreakpointKind,
    ) -> TargetResult<bool, Self> {
        Ok(self.machine.remove_sw_breakpoint(addr))
    }
}

impl target::ext::breakpoints::HwWatchpoint for Emu {
    fn add_hw_watchpoint(
        &mut self,
        addr: u32,
        len: u32,
        kind: WatchKind,
    ) -> TargetResult<bool, Self> {
        self.machine.add_watchpoint(watchpoint(addr, len, kind));
        Ok(true)
    }

    fn remove_hw_watchpoint(
        &mut self,
        addr: u32,
        len: u32,
        kind: WatchKind,
    ) -> TargetResult<bool, Self> {
        let watchpoint = watchpoint(addr, len, kind);
        Ok(self.machine.remove_watchpoint(watchpoint))
    }
}

fn watchpoint(addr: u32, len: u32, kind: WatchKind) -> Watchpoint {
    let kind = match kind {
        WatchKind::Read => armv4t_machine::WatchKind::Read,
        WatchKind::Write => armv4t_machine::WatchKind::Write,
        WatchKind::ReadWrite => armv4t_machine::WatchKind::ReadWrite,
    };
    Watchpoint { addr, len, kind }
}

impl target::ext::thread_extra_info::ThreadExtraInfo for Emu {
    fn thread_extra_info(
        &mut self,
        tid: Tid,
        info: &mut ThreadExtraInfoWriter<'_>,
    ) -> Result<(), Self::Error> {
        let cpu_id = tid_to_cpuid(tid)?;
        let _ = write!(info, "CPU {:?}", cpu_id);
        Ok(())
    }
}
