use super::prelude::*;
use crate::target::ext::tracepoints::Tracepoint;

#[derive(Debug)]
pub struct qTP<'a> {
    pub tracepoint: Tracepoint,
    pub addr: &'a [u8],
}

impl<'a> ParseCommand<'a> for qTP<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let mut s = buf.into_body().split_on_mut(b':');
        let tracepoint = Tracepoint(s.next_hex()?);
        let addr = s.next_hex_buf()?;
        Some(qTP { tracepoint, addr })
    }
}
