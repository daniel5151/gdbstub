use super::prelude::*;
use crate::arch::Arch;
use crate::common::xml::XmlRequest;
use crate::protocol::commands::ext::TargetXml;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_target_xml(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: TargetXml<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        if !target.use_target_description_xml() {
            return Ok(HandlerStatus::Handled);
        }

        let handler_status = match command {
            TargetXml::qXferFeaturesRead(cmd) => {
                if let Some(ops) = target.support_target_description_xml_override() {
                    let mut xml = XmlRequest::new(cmd.window);
                    ops.target_description_xml(cmd.annex.name, &mut xml)
                        .handle_error()?;
                    res.write_window(xml.into_window());
                } else if let Some(arch_xml) = T::Arch::target_description_xml() {
                    if cmd.annex.name != b"target.xml" {
                        // TODO: not the best error... should probably report to
                        // the user the <xi:include> isn't supported at the Arch
                        // level (yet)
                        return Err(Error::PacketUnexpected);
                    }

                    res.write_qxfer(cmd.window.slice(arch_xml.trim().as_bytes()));
                } else {
                    // If the target hasn't provided their own XML, then the
                    // initial response to "qSupported" wouldn't have included
                    // "qXfer:features:read", and gdb wouldn't send this packet
                    // unless it was explicitly marked as supported.
                    return Err(Error::PacketUnexpected);
                }
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
