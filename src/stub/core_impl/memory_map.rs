use super::prelude::*;
use crate::common::xml::XmlRequest;
use crate::protocol::commands::ext::MemoryMap;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_memory_map(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: MemoryMap<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let ops = match target.support_memory_map() {
            Some(ops) => ops,
            None => return Ok(HandlerStatus::Handled),
        };

        crate::__dead_code_marker!("memory_map", "impl");

        let handler_status = match command {
            MemoryMap::qXferMemoryMapRead(cmd) => {
                let mut xml = XmlRequest::new(cmd.window);
                ops.memory_map_xml(&mut xml).handle_error()?;
                res.write_window(xml.into_window());
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
