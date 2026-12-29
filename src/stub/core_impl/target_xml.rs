use super::prelude::*;
use crate::arch::table;
use crate::common::xml::XmlRequest;
use crate::protocol::commands::ext::TargetXml;
use crate::target::TargetDescriptionXml;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_target_xml(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: TargetXml<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        let arch_only = match target.use_target_description_xml() {
            TargetDescriptionXml::Full => false,
            TargetDescriptionXml::ArchOnly => true,
            TargetDescriptionXml::Disabled => return Ok(HandlerStatus::Handled),
        };

        let handler_status = match command {
            TargetXml::qXferFeaturesRead(cmd) => {
                // generated `target.xml` never uses `<xi:include>`
                if cmd.annex.name != b"target.xml" {
                    return Err(Error::PacketUnexpected);
                }

                let mut xml = XmlRequest::new(cmd.window);
                let on_demand = table::write_xml(target.arch(), arch_only, xml.without_cache());
                self.check_on_demand(target, on_demand)?;
                res.write_window(xml.into_window());
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
