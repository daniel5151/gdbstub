use crate::emu::Emu;
use crate::emu::ExecMode;
use armv4t_emu::Memory;
use armv4t_emu::reg;
use armv4t_machine::Action;
use gdbstub::arch::typed::u32_le;
use gdbstub::common::Signal;
use gdbstub::target;
use gdbstub::target::Target;
use gdbstub::target::TargetError;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::base::single_register_access::Availability;
use gdbstub::target::ext::base::single_register_access::SingleRegisterAccess;
use gdbstub::target::ext::base::singlethread::SingleThreadBase;
use gdbstub::target::ext::base::singlethread::SingleThreadResume;
use gdbstub::target::ext::base::unavailable_registers::RegisterSet;
use gdbstub::target::ext::base::unavailable_registers::UnavailableRegisters;
use gdbstub_arch::arm::ArmRegister;

use self::custom_arch::CustomRegister;
use self::custom_arch::CustomRegisters;
use self::custom_arch::ExtensionRegister;
use self::custom_arch::PseudoRegister;

// Additional GDB extensions

mod auxv;
mod breakpoints;
mod catch_syscalls;
mod exec_file;
mod extended_mode;
mod flash;
mod host_io;
mod libraries;
mod memory_map;
mod monitor_cmd;
mod section_offsets;
pub(crate) mod tracepoints;

/// Map an `ArmRegister` to an internal `armv4t_emu` register index and its
/// value reference.
fn cpu_reg(reg: ArmRegister<'_>) -> (u8, &mut u32_le) {
    match reg {
        ArmRegister::R(i, val) => (i.get(), val),
        ArmRegister::Sp(val) => (reg::SP, val),
        ArmRegister::Lr(val) => (reg::LR, val),
        ArmRegister::Pc(val) => (reg::PC, val),
        ArmRegister::Cpsr(val) => (reg::CPSR, val),
    }
}

impl Target for Emu {
    // As an example, I've defined a custom architecture based off
    // `gdbstub_arch::arm::Armv4t`. The implementation is in the `custom_arch`
    // module at the bottom of this file.
    //
    // unless you're working with a particularly funky architecture that uses
    // custom registers, you should probably stick to using one of the
    // implementations from `gdbstub_arch`.
    type Arch = custom_arch::Armv4tCustom;
    type Error = &'static str;
    type Tid = ();

    // --------------- IMPORTANT NOTE ---------------
    // Always remember to annotate IDET enable methods with `inline(always)`!
    // Without this annotation, LLVM might fail to dead-code-eliminate nested
    // IDET implementations, resulting in unnecessary binary bloat.

    #[inline(always)]
    fn arch(&self) -> &custom_arch::Armv4tCustom {
        &custom_arch::Armv4tCustom
    }

    #[inline(always)]
    fn base_ops(&mut self) -> target::ext::base::BaseOps<'_, Self::Arch, Self::Error, Self::Tid> {
        target::ext::base::BaseOps::SingleThread(self)
    }

    #[inline(always)]
    fn support_breakpoints(
        &mut self,
    ) -> Option<target::ext::breakpoints::BreakpointsOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_extended_mode(
        &mut self,
    ) -> Option<target::ext::extended_mode::ExtendedModeOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_monitor_cmd(&mut self) -> Option<target::ext::monitor_cmd::MonitorCmdOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_section_offsets(
        &mut self,
    ) -> Option<target::ext::section_offsets::SectionOffsetsOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_memory_map(&mut self) -> Option<target::ext::memory_map::MemoryMapOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_catch_syscalls(
        &mut self,
    ) -> Option<target::ext::catch_syscalls::CatchSyscallsOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_host_io(&mut self) -> Option<target::ext::host_io::HostIoOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_exec_file(&mut self) -> Option<target::ext::exec_file::ExecFileOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_auxv(&mut self) -> Option<target::ext::auxv::AuxvOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_libraries_svr4(
        &mut self,
    ) -> Option<target::ext::libraries::LibrariesSvr4Ops<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_libraries(&mut self) -> Option<target::ext::libraries::LibrariesOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_tracepoints(
        &mut self,
    ) -> Option<target::ext::tracepoints::TracepointsOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_flash_operations(&mut self) -> Option<target::ext::flash::FlashOps<'_, Self>> {
        Some(self)
    }
}

impl SingleThreadBase for Emu {
    fn read_registers(&mut self, regs: custom_arch::CustomRegisters<'_>) -> TargetResult<(), Self> {
        // if we selected a frame from a tracepoint, return registers from that
        // snapshot
        let cpu = self
            .selected_frame
            .and_then(|selected| self.traceframes.get(selected))
            .map(|frame| frame.snapshot)
            .unwrap_or_else(|| self.machine.cpus[0]);
        let mode = cpu.mode();

        for (i, reg) in regs.core.r.iter_mut().enumerate() {
            reg.set(cpu.reg_get(mode, i as u8));
        }
        regs.core.sp.set(cpu.reg_get(mode, reg::SP));
        regs.core.lr.set(cpu.reg_get(mode, reg::LR));
        regs.core.pc.set(cpu.reg_get(mode, reg::PC));
        regs.core.cpsr.set(cpu.reg_get(mode, reg::CPSR));

        regs.extension.custom.set(self.custom_reg);

        Ok(())
    }

    fn write_registers(
        &mut self,
        regs: custom_arch::CustomRegisters<'_>,
    ) -> TargetResult<(), Self> {
        if self.selected_frame.is_some() {
            // we can't modify registers in a tracepoint frame
            return Err(TargetError::NonFatal);
        }
        let cpu = &mut self.machine.cpus[0];
        let mode = cpu.mode();

        for (i, reg) in regs.core.r.iter().enumerate() {
            cpu.reg_set(mode, i as u8, reg.get());
        }
        cpu.reg_set(mode, reg::SP, regs.core.sp.get());
        cpu.reg_set(mode, reg::LR, regs.core.lr.get());
        cpu.reg_set(mode, reg::PC, regs.core.pc.get());
        cpu.reg_set(mode, reg::CPSR, regs.core.cpsr.get());

        self.custom_reg = regs.extension.custom.get();

        Ok(())
    }

    #[inline(always)]
    fn support_single_register_access(
        &mut self,
    ) -> Option<target::ext::base::single_register_access::SingleRegisterAccessOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_unavailable_registers(
        &mut self,
    ) -> Option<target::ext::base::unavailable_registers::UnavailableRegistersOps<'_, Self>> {
        Some(self)
    }

    fn read_addrs(&mut self, start_addr: u32, data: &mut [u8]) -> TargetResult<usize, Self> {
        if self.selected_frame.is_some() {
            // we only support register collection actions for our tracepoint
            // frames. if we have a selected frame, then we don't have any
            // memory we can return from the frame snapshot.
            return Ok(0);
        }
        // this is a simple emulator, with RAM covering the entire 32 bit
        // address space
        for (addr, val) in (start_addr..).zip(data.iter_mut()) {
            *val = self.machine.mem.r8(addr)
        }
        Ok(data.len())
    }

    fn write_addrs(&mut self, start_addr: u32, data: &[u8]) -> TargetResult<(), Self> {
        if self.selected_frame.is_some() {
            // we can't modify memory in a tracepoint frame
            return Err(TargetError::NonFatal);
        }

        // this is a simple emulator, with RAM covering the entire 32 bit
        // address space
        for (addr, val) in (start_addr..).zip(data.iter().copied()) {
            self.machine.mem.w8(addr, val)
        }
        Ok(())
    }

    #[inline(always)]
    fn support_resume(
        &mut self,
    ) -> Option<target::ext::base::singlethread::SingleThreadResumeOps<'_, Self>> {
        Some(self)
    }
}

impl SingleThreadResume for Emu {
    fn resume(&mut self, signal: Option<Signal>) -> Result<(), Self::Error> {
        // Upon returning from the `resume` method, the target being debugged
        // should be configured to run according to whatever resume actions the
        // GDB client has specified (as specified by `set_resume_action`,
        // `resume_range_step`, `reverse_{step, continue}`, etc...)
        //
        // In this basic `armv4t` example, the `resume` method simply sets the
        // exec mode of the emulator's interpreter loop and returns.
        //
        // In more complex implementations, it's likely that the target being
        // debugged will be running in another thread / process, and will
        // require some kind of external "orchestration" to set it's execution
        // mode (e.g: modifying the target's process state via platform specific
        // debugging syscalls).

        if signal.is_some() {
            return Err("no support for continuing with signal");
        }

        self.exec_mode = ExecMode::Forward(Action::Continue);

        Ok(())
    }

    #[inline(always)]
    fn support_reverse_cont(
        &mut self,
    ) -> Option<target::ext::base::reverse_exec::ReverseContOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_reverse_step(
        &mut self,
    ) -> Option<target::ext::base::reverse_exec::ReverseStepOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_single_step(
        &mut self,
    ) -> Option<target::ext::base::singlethread::SingleThreadSingleStepOps<'_, Self>> {
        Some(self)
    }

    #[inline(always)]
    fn support_range_step(
        &mut self,
    ) -> Option<target::ext::base::singlethread::SingleThreadRangeSteppingOps<'_, Self>> {
        Some(self)
    }
}

impl target::ext::base::singlethread::SingleThreadSingleStep for Emu {
    fn step(&mut self, signal: Option<Signal>) -> Result<(), Self::Error> {
        if signal.is_some() {
            return Err("no support for stepping with signal");
        }

        self.exec_mode = ExecMode::Forward(Action::Step);

        Ok(())
    }
}

impl SingleRegisterAccess for Emu {
    fn read_register(
        &mut self,
        _tid: (),
        reg: CustomRegister<'_>,
    ) -> TargetResult<Availability, Self> {
        match reg {
            CustomRegister::Core(reg) => {
                let cpu = &self.machine.cpus[0];
                let (id, val) = cpu_reg(reg);
                val.set(cpu.reg_get(cpu.mode(), id));
            }
            CustomRegister::Extension(ExtensionRegister::Custom(val)) => val.set(self.custom_reg),
            CustomRegister::Pseudo(PseudoRegister::Time(val)) => val.set(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as u32,
            ),
            CustomRegister::Pseudo(PseudoRegister::Unavailable(_)) => {
                return Ok(Availability::Unavailable);
            }
        }
        Ok(Availability::Available)
    }

    fn write_register(&mut self, _tid: (), reg: CustomRegister<'_>) -> TargetResult<(), Self> {
        match reg {
            CustomRegister::Core(reg) => {
                let cpu = &mut self.machine.cpus[0];
                let (id, val) = cpu_reg(reg);
                cpu.reg_set(cpu.mode(), id, val.get());
            }
            CustomRegister::Extension(ExtensionRegister::Custom(val)) => {
                self.custom_reg = val.get()
            }
            // ignore writes
            CustomRegister::Pseudo(PseudoRegister::Time(_)) => {}
            CustomRegister::Pseudo(PseudoRegister::Unavailable(_)) => {
                return Err(TargetError::NonFatal);
            }
        }
        Ok(())
    }
}

impl UnavailableRegisters for Emu {
    fn read_some_registers(
        &mut self,
        regs: CustomRegisters<'_>,
        unavailable: &mut RegisterSet<'_>,
        _tid: (),
    ) -> TargetResult<(), Self> {
        // snapshots taken by tracepoints don't include this one
        if self.selected_frame.is_some() {
            unavailable.insert(&regs.extension.custom);
        }
        self.read_registers(regs)
    }
}

impl target::ext::base::reverse_exec::ReverseCont for Emu {
    fn reverse_cont(&mut self) -> Result<(), Self::Error> {
        self.exec_mode = ExecMode::Reverse(Action::Continue);
        Ok(())
    }
}

impl target::ext::base::reverse_exec::ReverseStep for Emu {
    fn reverse_step(&mut self, _tid: ()) -> Result<(), Self::Error> {
        self.exec_mode = ExecMode::Reverse(Action::Step);
        Ok(())
    }
}

impl target::ext::base::singlethread::SingleThreadRangeStepping for Emu {
    fn resume_range_step(&mut self, start: u32, end: u32) -> Result<(), Self::Error> {
        self.exec_mode = ExecMode::Forward(Action::RangeStep(start, end));
        Ok(())
    }
}

mod custom_arch {
    use gdbstub::arch::Type;
    use gdbstub::arch::typed::OnDemandBlock;
    use gdbstub::arch::typed::RegisterView;
    use gdbstub::arch::typed::TypedArch;
    use gdbstub::arch::typed::registers;
    use gdbstub::arch::typed::u32_le;
    use gdbstub_arch::arm::ArmBreakpointKind;
    use gdbstub_arch::arm::ArmCore;
    use gdbstub_arch::arm::ArmCoreRegister;
    use gdbstub_arch::arm::Armv4t;

    /// ARMv4T + a few custom pseudo-registers for demonstration.
    pub struct Armv4tCustom;

    #[registers(feature = "custom-armv4t-extension")]
    pub struct Extension {
        /// maps to a simple scratch register within the emulator. the GDB
        /// client can read the register using `p $custom` and set it using
        /// `set $custom=1337`
        #[reg(num = 26, type = Type::U32)]
        pub custom: u32_le,
    }

    /// On-demand pseudo-registers (accessed one at a time via
    /// `SingleRegisterAccess`, rather than being part of `read_registers`)
    #[registers(feature = "custom-armv4t-pseudo")]
    pub struct Pseudo {
        /// pseudo-register that returns the current time when read.
        #[reg(num = 27, type = Type::U32)]
        time: u32_le,
        /// pseudo-register that is always unavailable.
        ///
        /// it is supposed to be shown by the GDB client as "<unavailable>".
        #[reg(type = Type::U32)]
        unavailable: u32_le,
    }

    #[derive(RegisterView)]
    pub struct CustomRegisters<'a> {
        pub core: &'a mut ArmCore,
        pub extension: &'a mut Extension,
        pseudo: OnDemandBlock<Pseudo>,
    }

    impl TypedArch for Armv4tCustom {
        type Usize = u32;
        type Registers<'a> = CustomRegisters<'a>;
        type BreakpointKind = ArmBreakpointKind;

        fn architecture(&self) -> Option<&str> {
            Armv4t.architecture()
        }
    }

    #[test]
    fn is_valid() {
        gdbstub::arch::validate(&Armv4tCustom).unwrap();
    }
}
