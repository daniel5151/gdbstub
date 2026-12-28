use super::prelude::*;
use crate::protocol::commands::ext::Auxv;
use crate::target::ext::auxv::AuxvWriter;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_auxv(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: Auxv<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let ops = match target.support_auxv() {
            Some(ops) => ops,
            None => return Ok(HandlerStatus::Handled),
        };

        crate::__dead_code_marker!("auxv", "impl");

        let handler_status = match command {
            Auxv::qXferAuxvRead(cmd) => {
                let mut auxv = AuxvWriter { window: cmd.window };
                ops.get_auxv(&mut auxv).handle_error()?;
                res.write_window(auxv.window);
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
