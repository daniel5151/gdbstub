//! Register + memory access, and thread enumeration.

use super::Config;
use super::TestTarget;
use super::cpu_to_tid;
use super::log_call;
use super::support;
use super::text;
use super::tid_to_cpu;
use armv4t_emu::Cpu;
use armv4t_emu::Memory;
use armv4t_emu::Mode;
use armv4t_emu::reg;
use gdbstub::arch::Register;
use gdbstub::arch::for_each_register;
use gdbstub::arch::typed::u32_le;
use gdbstub::common::Tid;
use gdbstub::target::Target;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::base::multithread::MultiThreadBase;
use gdbstub::target::ext::base::multithread::MultiThreadResumeOps;
use gdbstub::target::ext::base::single_register_access::Availability;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccess;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccessOps;
use gdbstub::target::ext::base::singlethread::SingleThreadBase;
use gdbstub::target::ext::base::singlethread::SingleThreadResumeOps;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfo;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfoOps;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfoWriter;
use gdbstub_arch::arm::ArmCore;
use gdbstub_arch::arm::ArmRegister;
use gdbstub_arch::arm::ArmRegisters;
use std::fmt::Write;

pub(super) fn get_regs(cpu: &Cpu) -> ArmCore {
    let get = |r| cpu.reg_get(Mode::User, r).into();
    ArmCore {
        r: std::array::from_fn(|r| get(r as u8)),
        sp: get(reg::SP),
        lr: get(reg::LR),
        pc: get(reg::PC),
        cpsr: get(reg::CPSR),
    }
}

impl TestTarget {
    fn check_mapped(&mut self, start: u32, len: usize) -> TargetResult<(), Self> {
        let unmapped = &self.cfg.unmapped;
        if u64::from(start) < u64::from(unmapped.end)
            && u64::from(unmapped.start) < u64::from(start) + len as u64
        {
            self.check_fail()?;
            return Err(TargetError::NonFatal);
        }
        Ok(())
    }
}

impl SingleThreadBase for TestTarget {
    fn read_registers(&mut self, regs: ArmRegisters<'_>) -> TargetResult<(), Self> {
        MultiThreadBase::read_registers(self, regs, cpu_to_tid(0))
    }

    fn write_registers(&mut self, regs: ArmRegisters<'_>) -> TargetResult<(), Self> {
        MultiThreadBase::write_registers(self, regs, cpu_to_tid(0))
    }

    fn read_addrs(&mut self, start: u32, data: &mut [u8]) -> TargetResult<usize, Self> {
        MultiThreadBase::read_addrs(self, start, data, cpu_to_tid(0))
    }

    fn write_addrs(&mut self, start: u32, data: &[u8]) -> TargetResult<(), Self> {
        MultiThreadBase::write_addrs(self, start, data, cpu_to_tid(0))
    }

    support! {
        #[|cfg: &Config| cfg.single_register_access]
        fn support_single_register_access -> SingleRegisterAccessOps<'_, Self>;

        #[|cfg: &Config| cfg.resume]
        fn support_resume -> SingleThreadResumeOps<'_, Self>;
    }
}

impl MultiThreadBase for TestTarget {
    fn read_registers(&mut self, regs: ArmRegisters<'_>, tid: Tid) -> TargetResult<(), Self> {
        *regs.core = match self.trace.selected_regs() {
            Some(regs) => *regs,
            None => get_regs(&self.machine.cpus[tid_to_cpu(tid)]),
        };
        Ok(())
    }

    fn write_registers(&mut self, regs: ArmRegisters<'_>, tid: Tid) -> TargetResult<(), Self> {
        let regs = regs.core;
        log_call!(
            self,
            "write_registers(tid={tid}, r0={:#x}, pc={:#x})",
            regs.r[0].get(),
            regs.pc.get()
        );
        let cpu = &mut self.machine.cpus[tid_to_cpu(tid)];
        let mut set = |r, val: u32_le| cpu.reg_set(Mode::User, r, val.get());
        for (r, val) in regs.r.iter().enumerate() {
            set(r as u8, *val);
        }
        set(reg::SP, regs.sp);
        set(reg::LR, regs.lr);
        set(reg::PC, regs.pc);
        set(reg::CPSR, regs.cpsr);
        Ok(())
    }

    fn read_addrs(&mut self, start: u32, data: &mut [u8], _tid: Tid) -> TargetResult<usize, Self> {
        self.check_mapped(start, data.len())?;
        for (addr, byte) in (start..=u32::MAX).zip(data.iter_mut()) {
            *byte = self.machine.mem.r8(addr);
        }
        Ok(data.len())
    }

    fn write_addrs(&mut self, start: u32, data: &[u8], tid: Tid) -> TargetResult<(), Self> {
        log_call!(
            self,
            "write_addrs({start:#x}, \"{}\", tid={tid})",
            text(data)
        );
        self.check_mapped(start, data.len())?;
        for (addr, byte) in (start..=u32::MAX).zip(data) {
            self.machine.mem.w8(addr, *byte);
        }
        Ok(())
    }

    fn list_active_threads(&mut self, f: &mut dyn FnMut(Tid)) -> Result<(), Self::Error> {
        (0..self.machine.cpus.len()).map(cpu_to_tid).for_each(f);
        Ok(())
    }

    support! {
        #[|cfg: &Config| cfg.single_register_access]
        fn support_single_register_access -> SingleRegisterAccessOps<'_, Self>;

        #[|cfg: &Config| cfg.resume]
        fn support_resume -> MultiThreadResumeOps<'_, Self>;

        fn support_thread_extra_info -> ThreadExtraInfoOps<'_, Self>;
    }
}

impl ThreadExtraInfo for TestTarget {
    fn thread_extra_info(
        &mut self,
        tid: Tid,
        info: &mut ThreadExtraInfoWriter<'_>,
    ) -> Result<(), Self::Error> {
        let _ = write!(info, "core-{tid}");
        Ok(())
    }
}

/// Turn a register into the number that `armv4t_emu` uses for it, and its
/// value.
fn reg_num(reg: ArmRegister<'_>) -> (u8, &mut u32_le) {
    match reg {
        ArmRegister::R(r, val) => (r.get(), val),
        ArmRegister::Sp(val) => (reg::SP, val),
        ArmRegister::Lr(val) => (reg::LR, val),
        ArmRegister::Pc(val) => (reg::PC, val),
        ArmRegister::Cpsr(val) => (reg::CPSR, val),
    }
}

impl SingleRegisterAccess for TestTarget {
    fn read_register(
        &mut self,
        tid: Tid,
        reg: ArmRegister<'_>,
    ) -> TargetResult<Availability, Self> {
        let (num, val) = reg_num(reg);
        val.set(self.machine.cpus[tid_to_cpu(tid)].reg_get(Mode::User, num));
        Ok(Availability::Available)
    }

    fn write_register(&mut self, tid: Tid, reg: ArmRegister<'_>) -> TargetResult<(), Self> {
        let mut name = String::new();
        for_each_register(self.arch(), |info| {
            if info.num == reg.num() {
                name = info.name.into();
            }
        });
        let (num, val) = reg_num(reg);
        log_call!(self, "write_register(tid={tid}, {name}, {val:#x})");
        self.check_fail()?;
        self.machine.cpus[tid_to_cpu(tid)].reg_set(Mode::User, num, val.get());
        Ok(())
    }
}
