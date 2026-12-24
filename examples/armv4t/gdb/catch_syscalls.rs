use crate::gdb::Emu;
use armv4t_machine::CatchSyscalls;
use gdbstub::target;
use gdbstub::target::ext::catch_syscalls::SyscallNumbers;

// This implementation is for illustrative purposes only. If the target doesn't
// support syscalls then there is no need to implement this extension

impl target::ext::catch_syscalls::CatchSyscalls for Emu {
    fn enable_catch_syscalls(
        &mut self,
        filter: Option<SyscallNumbers<'_, u32>>,
    ) -> target::TargetResult<(), Self> {
        self.machine.catch_syscalls = match filter {
            Some(numbers) => CatchSyscalls::Only(numbers.collect()),
            None => CatchSyscalls::All,
        };
        Ok(())
    }

    fn disable_catch_syscalls(&mut self) -> target::TargetResult<(), Self> {
        self.machine.catch_syscalls = CatchSyscalls::None;
        Ok(())
    }
}
