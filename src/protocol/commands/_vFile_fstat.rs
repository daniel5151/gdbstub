use super::prelude::*;

#[derive(Debug)]
pub struct vFileFstat {
    pub fd: u32,
}

impl<'a> ParseCommand<'a> for vFileFstat {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let fd = decode_hex(buf.into_body()).ok()?;
        Some(vFileFstat { fd })
    }
}
