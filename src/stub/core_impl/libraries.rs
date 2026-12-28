use super::prelude::*;
use crate::common::xml::XmlRequest;
use crate::protocol::commands::ext::Libraries;
use crate::protocol::commands::ext::LibrariesSvr4;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_libraries_svr4(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: LibrariesSvr4<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let ops = match target.support_libraries_svr4() {
            Some(ops) => ops,
            None => return Ok(HandlerStatus::Handled),
        };

        crate::__dead_code_marker!("libraries-svr4", "impl");

        let handler_status = match command {
            LibrariesSvr4::qXferLibrariesSvr4Read(cmd) => {
                let mut xml = XmlRequest::new(cmd.window);
                ops.get_libraries_svr4(&mut xml).handle_error()?;
                res.write_window(xml.into_window());
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }

    pub(crate) fn handle_libraries(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: Libraries<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let ops = match target.support_libraries() {
            Some(ops) => ops,
            None => return Ok(HandlerStatus::Handled),
        };

        crate::__dead_code_marker!("libraries", "impl");

        let handler_status = match command {
            Libraries::qXferLibrariesRead(cmd) => {
                let mut xml = XmlRequest::new(cmd.window);
                ops.get_libraries(&mut xml).handle_error()?;
                res.write_window(xml.into_window());
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
