use super::prelude::*;

#[derive(Debug)]
pub struct QEnvironmentUnset<'a> {
    pub key: &'a [u8],
}

impl<'a> ParseCommand<'a> for QEnvironmentUnset<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let key = decode_hex_buf(buf.into_body()).ok()?;

        Some(QEnvironmentUnset { key })
    }
}
