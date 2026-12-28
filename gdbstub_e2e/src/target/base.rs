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
use gdbstub::common::Tid;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::base::multithread::MultiThreadBase;
use gdbstub::target::ext::base::multithread::MultiThreadResumeOps;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccess;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccessOps;
use gdbstub::target::ext::base::singlethread::SingleThreadBase;
use gdbstub::target::ext::base::singlethread::SingleThreadResumeOps;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfo;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfoOps;
use gdbstub::target::ext::thread_extra_info::ThreadExtraInfoWriter;
use gdbstub_arch::arm::reg::ArmCoreRegs;
use gdbstub_arch::arm::reg::id::ArmCoreRegId;
use std::fmt::Write;

pub(super) fn get_regs(cpu: &Cpu) -> ArmCoreRegs {
    let get = |r| cpu.reg_get(Mode::User, r);
    let mut regs = ArmCoreRegs {
        sp: get(reg::SP),
        lr: get(reg::LR),
        pc: get(reg::PC),
        cpsr: get(reg::CPSR),
        ..Default::default()
    };
    for (r, val) in regs.r.iter_mut().enumerate() {
        *val = get(r as u8);
    }
    regs
}

impl TestTarget {
    fn check_mapped(&self, start: u32, len: usize) -> TargetResult<(), Self> {
        let unmapped = &self.cfg.unmapped;
        if u64::from(start) < u64::from(unmapped.end)
            && u64::from(unmapped.start) < u64::from(start) + len as u64
        {
            return Err(TargetError::NonFatal);
        }
        Ok(())
    }
}

impl SingleThreadBase for TestTarget {
    fn read_registers(&mut self, regs: &mut ArmCoreRegs) -> TargetResult<(), Self> {
        MultiThreadBase::read_registers(self, regs, cpu_to_tid(0))
    }

    fn write_registers(&mut self, regs: &ArmCoreRegs) -> TargetResult<(), Self> {
        MultiThreadBase::write_registers(self, regs, cpu_to_tid(0))
    }

    fn read_addrs(&mut self, start: u32, data: &mut [u8]) -> TargetResult<usize, Self> {
        MultiThreadBase::read_addrs(self, start, data, cpu_to_tid(0))
    }

    fn write_addrs(&mut self, start: u32, data: &[u8]) -> TargetResult<(), Self> {
        MultiThreadBase::write_addrs(self, start, data, cpu_to_tid(0))
    }

    support! {
        #[|cfg: &Config| cfg.resume]
        fn support_resume -> SingleThreadResumeOps<'_, Self>;

        #[|cfg: &Config| cfg.single_register_access]
        fn support_single_register_access -> SingleRegisterAccessOps<'_, Self>;
    }
}

impl MultiThreadBase for TestTarget {
    fn read_registers(&mut self, regs: &mut ArmCoreRegs, tid: Tid) -> TargetResult<(), Self> {
        *regs = match self.trace.selected_regs() {
            Some(regs) => regs.clone(),
            None => get_regs(&self.machine.cpus[tid_to_cpu(tid)]),
        };
        Ok(())
    }

    fn write_registers(&mut self, regs: &ArmCoreRegs, tid: Tid) -> TargetResult<(), Self> {
        log_call!(
            self,
            "write_registers(tid={tid}, r0={:#x}, pc={:#x})",
            regs.r[0],
            regs.pc
        );
        let cpu = &mut self.machine.cpus[tid_to_cpu(tid)];
        let mut set = |r, val| cpu.reg_set(Mode::User, r, val);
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
        #[|cfg: &Config| cfg.resume]
        fn support_resume -> MultiThreadResumeOps<'_, Self>;

        #[|cfg: &Config| cfg.single_register_access]
        fn support_single_register_access -> SingleRegisterAccessOps<'_, Self>;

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

fn reg_num(id: ArmCoreRegId) -> Option<u8> {
    match id {
        ArmCoreRegId::Gpr(r) => Some(r),
        ArmCoreRegId::Sp => Some(reg::SP),
        ArmCoreRegId::Lr => Some(reg::LR),
        ArmCoreRegId::Pc => Some(reg::PC),
        ArmCoreRegId::Cpsr => Some(reg::CPSR),
        _ => None,
    }
}

impl SingleRegisterAccess for TestTarget {
    fn read_register(
        &mut self,
        tid: Tid,
        id: ArmCoreRegId,
        buf: &mut [u8],
    ) -> TargetResult<usize, Self> {
        // reporting zero bytes marks the register as unavailable
        let Some(r) = reg_num(id) else { return Ok(0) };
        let val = self.machine.cpus[tid_to_cpu(tid)].reg_get(Mode::User, r);
        buf.copy_from_slice(&val.to_le_bytes());
        Ok(buf.len())
    }

    fn write_register(&mut self, tid: Tid, id: ArmCoreRegId, val: &[u8]) -> TargetResult<(), Self> {
        let val: [u8; 4] = val.try_into().map_err(|_| TargetError::NonFatal)?;
        let val = u32::from_le_bytes(val);
        log_call!(self, "write_register(tid={tid}, {id:?}, {val:#x})");
        let r = reg_num(id).ok_or(TargetError::NonFatal)?;
        self.machine.cpus[tid_to_cpu(tid)].reg_set(Mode::User, r, val);
        Ok(())
    }
}
