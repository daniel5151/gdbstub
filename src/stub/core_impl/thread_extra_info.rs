use super::prelude::*;
use crate::protocol::commands::ext::ThreadExtraInfo;
use crate::target::ext::base::BaseOps;
use crate::target::ext::thread_extra_info::ThreadExtraInfoWriter;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_thread_extra_info(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: ThreadExtraInfo,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let ops = match target.base_ops() {
            BaseOps::SingleThread(_) => return Ok(HandlerStatus::Handled),
            BaseOps::MultiThread(ops) => match ops.support_thread_extra_info() {
                Some(ops) => ops,
                None => return Ok(HandlerStatus::Handled),
            },
        };

        crate::__dead_code_marker!("thread_extra_info", "impl");

        let handler_status = match command {
            ThreadExtraInfo::qThreadExtraInfo(info) => {
                // TODO: plumb through PID when true multi-process support is
                // added
                let _pid = info.id.pid;
                let thread_id = T::Tid::from_fully_qualified_tid(info.id.tid)
                    .ok_or(Error::UnexpectedThreadId)?;

                let mut write = |info: &[u8]| res.write_hex_buf(info);
                ops.thread_extra_info(thread_id, &mut ThreadExtraInfoWriter::new(&mut write))
                    .map_err(Error::TargetError)?;

                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
