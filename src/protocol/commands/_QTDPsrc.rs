use super::prelude::*;
use crate::target::ext::tracepoints::Tracepoint;
use crate::target::ext::tracepoints::TracepointSourceType;

pub struct QTDPsrc<'a> {
    pub number: Tracepoint,
    pub addr: &'a [u8],
    pub kind: TracepointSourceType,
    pub start: u32,
    pub slen: u32,
    pub bytes: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for QTDPsrc<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let mut params = buf.into_body().splitn_on_mut(7, b':');
        let number = Tracepoint(params.next_hex()?);
        let addr = params.next_hex_buf()?;
        let kind = match params.next()? as &[u8] {
            b"at" => TracepointSourceType::At,
            b"cond" => TracepointSourceType::Cond,
            b"cmd" => TracepointSourceType::Cmd,
            _ => return None,
        };
        let start = params.next_hex()?;
        let slen = params.next_hex()?;
        let bytes = params.next_hex_buf()?;
        Some(QTDPsrc {
            number,
            addr,
            kind,
            start,
            slen,
            bytes,
        })
    }
}
