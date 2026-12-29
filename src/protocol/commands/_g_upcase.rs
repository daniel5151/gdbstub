use super::prelude::*;

pub struct G<'a> {
    /// Kept as raw hex because `"xx"` indicates omitted registers.
    pub vals: PacketBuf<'a>,
}

impl<'a> ParseCommand<'a> for G<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        Some(G { vals: buf })
    }
}
