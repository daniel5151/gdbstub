use super::prelude::*;
use crate::arch::table;
use crate::protocol::commands::ext::LldbRegisterInfo;
use crate::target::has_lldb_register_info;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_lldb_register_info(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: LldbRegisterInfo,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        if !has_lldb_register_info(target) {
            return Ok(HandlerStatus::Handled);
        }

        let handler_status = match command {
            LldbRegisterInfo::qRegisterInfo(cmd) => {
                let mut write = |data: &[u8]| res.write_bytes(data);
                let on_demand = table::write_lldb_info(target.arch(), cmd.reg_id, &mut write)
                    // LLDB polls consecutive register numbers until it gets an
                    // error (`lldb-server` always returns E45).
                    .ok_or(Error::NonFatalError(0x45))?;
                self.check_on_demand(target, on_demand)?;
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
