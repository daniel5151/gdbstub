use crate::emu::Emu;
use gdbstub::common::Pid;
use gdbstub::target;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::exec_file::ExecFileWriter;

impl target::ext::exec_file::ExecFile for Emu {
    fn get_exec_file(
        &mut self,
        _pid: Option<Pid>,
        path: &mut ExecFileWriter<'_>,
    ) -> TargetResult<(), Self> {
        path.write(b"/test.elf");
        Ok(())
    }
}
