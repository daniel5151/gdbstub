use super::prelude::*;

pub struct G<'a> {
    /// Kept as raw hex because `"xx"` indicates omitted registers.
    pub vals: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for G<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        Some(G {
            vals: buf.into_body(),
        })
    }
}
