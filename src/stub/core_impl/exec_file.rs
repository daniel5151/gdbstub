use super::prelude::*;
use crate::protocol::commands::ext::ExecFile;
use crate::target::ext::exec_file::ExecFileWriter;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_exec_file(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: ExecFile<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let ops = match target.support_exec_file() {
            Some(ops) => ops,
            None => return Ok(HandlerStatus::Handled),
        };

        crate::__dead_code_marker!("exec_file", "impl");

        let handler_status = match command {
            ExecFile::qXferExecFileRead(cmd) => {
                let mut path = ExecFileWriter { window: cmd.window };
                ops.get_exec_file(cmd.annex.pid, &mut path).handle_error()?;
                res.write_window(path.window);
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
