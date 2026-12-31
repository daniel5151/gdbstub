//! Breakpoints, watchpoints, and syscall catchpoints.

use super::Config;
use super::TestTarget;
use super::log_call;
use super::support;
use armv4t_machine::Watchpoint;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::breakpoints::Breakpoints;
use gdbstub::target::ext::breakpoints::HwBreakpoint;
use gdbstub::target::ext::breakpoints::HwBreakpointOps;
use gdbstub::target::ext::breakpoints::HwWatchpoint;
use gdbstub::target::ext::breakpoints::HwWatchpointOps;
use gdbstub::target::ext::breakpoints::SwBreakpoint;
use gdbstub::target::ext::breakpoints::SwBreakpointOps;
use gdbstub::target::ext::breakpoints::WatchKind;
use gdbstub::target::ext::catch_syscalls::CatchSyscalls;
use gdbstub::target::ext::catch_syscalls::SyscallNumbers;
use gdbstub_arch::arm::ArmBreakpointKind;

fn watch_kind(kind: WatchKind) -> armv4t_machine::WatchKind {
    match kind {
        WatchKind::Read => armv4t_machine::WatchKind::Read,
        WatchKind::Write => armv4t_machine::WatchKind::Write,
        WatchKind::ReadWrite => armv4t_machine::WatchKind::ReadWrite,
    }
}

impl Breakpoints for TestTarget {
    support! {
        #[|cfg: &Config| cfg.sw_breakpoint]
        fn support_sw_breakpoint -> SwBreakpointOps<'_, Self>;

        #[|cfg: &Config| cfg.hw_breakpoint]
        fn support_hw_breakpoint -> HwBreakpointOps<'_, Self>;

        #[|cfg: &Config| cfg.hw_watchpoint]
        fn support_hw_watchpoint -> HwWatchpointOps<'_, Self>;
    }
}

impl SwBreakpoint for TestTarget {
    fn add_sw_breakpoint(
        &mut self,
        addr: u32,
        kind: ArmBreakpointKind,
    ) -> TargetResult<bool, Self> {
        log_call!(self, "add_sw_breakpoint({addr:#x}, {kind:?})");
        self.check_fail()?;
        self.machine.add_sw_breakpoint(addr);
        Ok(true)
    }

    fn remove_sw_breakpoint(
        &mut self,
        addr: u32,
        kind: ArmBreakpointKind,
    ) -> TargetResult<bool, Self> {
        log_call!(self, "remove_sw_breakpoint({addr:#x}, {kind:?})");
        Ok(self.machine.remove_sw_breakpoint(addr))
    }
}

impl HwBreakpoint for TestTarget {
    fn add_hw_breakpoint(
        &mut self,
        addr: u32,
        kind: ArmBreakpointKind,
    ) -> TargetResult<bool, Self> {
        log_call!(self, "add_hw_breakpoint({addr:#x}, {kind:?})");
        self.check_fail()?;
        self.machine.add_hw_breakpoint(addr);
        Ok(true)
    }

    fn remove_hw_breakpoint(
        &mut self,
        addr: u32,
        kind: ArmBreakpointKind,
    ) -> TargetResult<bool, Self> {
        log_call!(self, "remove_hw_breakpoint({addr:#x}, {kind:?})");
        Ok(self.machine.remove_hw_breakpoint(addr))
    }
}

impl HwWatchpoint for TestTarget {
    fn add_hw_watchpoint(
        &mut self,
        addr: u32,
        len: u32,
        kind: WatchKind,
    ) -> TargetResult<bool, Self> {
        log_call!(self, "add_hw_watchpoint({addr:#x}, len={len}, {kind:?})");
        self.check_fail()?;
        let kind = watch_kind(kind);
        self.machine.add_watchpoint(Watchpoint { addr, len, kind });
        Ok(true)
    }

    fn remove_hw_watchpoint(
        &mut self,
        addr: u32,
        len: u32,
        kind: WatchKind,
    ) -> TargetResult<bool, Self> {
        log_call!(self, "remove_hw_watchpoint({addr:#x}, len={len}, {kind:?})");
        let kind = watch_kind(kind);
        let watchpoint = Watchpoint { addr, len, kind };
        Ok(self.machine.remove_watchpoint(watchpoint))
    }
}

impl CatchSyscalls for TestTarget {
    fn enable_catch_syscalls(
        &mut self,
        filter: Option<SyscallNumbers<'_, u32>>,
    ) -> TargetResult<(), Self> {
        self.machine.catch_syscalls = match filter {
            Some(nums) => {
                let nums: Vec<u32> = nums.collect();
                log_call!(self, "enable_catch_syscalls({nums:?})");
                armv4t_machine::CatchSyscalls::Only(nums)
            }
            None => {
                log_call!(self, "enable_catch_syscalls(all)");
                armv4t_machine::CatchSyscalls::All
            }
        };
        Ok(())
    }

    fn disable_catch_syscalls(&mut self) -> TargetResult<(), Self> {
        log_call!(self, "disable_catch_syscalls()");
        self.machine.catch_syscalls = armv4t_machine::CatchSyscalls::None;
        Ok(())
    }
}
