use super::prelude::*;

#[derive(Debug)]
pub struct vFileUnlink<'a> {
    pub filename: &'a [u8],
}

impl<'a> ParseCommand<'a> for vFileUnlink<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let filename = decode_hex_buf(buf.into_body()).ok()?;
        Some(vFileUnlink { filename })
    }
}
