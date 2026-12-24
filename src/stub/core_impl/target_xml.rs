use super::prelude::*;
use crate::arch::Arch;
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
                let data = if let Some(ops) = target.support_target_description_xml_override() {
                    let n = ops
                        .target_description_xml(cmd.annex.name, cmd.offset, cmd.length, cmd.buf)
                        .handle_error()?;
                    // TODO: add more specific error variant?
                    cmd.buf.get(..n).ok_or(Error::PacketBufferOverflow)?
                } else if let Some(xml) = T::Arch::target_description_xml() {
                    if cmd.annex.name != b"target.xml" {
                        // TODO: not the best error... should probably report to
                        // the user the <xi:include> isn't supported at the Arch
                        // level (yet)
                        return Err(Error::PacketUnexpected);
                    }

                    let xml = xml.trim().as_bytes();
                    let len = cmd.length.min(cmd.buf.len());
                    let rest = xml.get(cmd.offset as usize..).unwrap_or_default();
                    rest.get(..len).unwrap_or(rest)
                } else {
                    // If the target hasn't provided their own XML, then the
                    // initial response to "qSupported" wouldn't have included
                    // "qXfer:features:read", and gdb wouldn't send this packet
                    // unless it was explicitly marked as supported.
                    return Err(Error::PacketUnexpected);
                };

                if data.is_empty() {
                    res.write_str("l")?;
                } else {
                    res.write_str("m")?;
                    res.write_binary(data)?;
                }
                HandlerStatus::Handled
            }
        };

        Ok(handler_status)
    }
}
