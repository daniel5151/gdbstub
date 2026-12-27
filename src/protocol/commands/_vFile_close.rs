use super::prelude::*;

#[derive(Debug)]
pub struct vFileClose {
    pub fd: u32,
}

impl<'a> ParseCommand<'a> for vFileClose {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let fd = decode_hex(buf.into_body()).ok()?;
        Some(vFileClose { fd })
    }
}
