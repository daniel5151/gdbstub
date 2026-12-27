use super::prelude::*;

#[derive(Debug)]
pub struct QEnvironmentHexEncoded<'a> {
    pub key: &'a [u8],
    pub value: Option<&'a [u8]>,
}

impl<'a> ParseCommand<'a> for QEnvironmentHexEncoded<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let keyval = decode_hex_buf(buf.into_body()).ok()?;
        let mut keyval = keyval.splitn_on(2, b'=');
        let key = keyval.next()?;
        let value = match keyval.next()? {
            [] => None,
            s => Some(s),
        };

        Some(QEnvironmentHexEncoded { key, value })
    }
}
