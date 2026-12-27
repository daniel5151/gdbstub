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
        let number = Tracepoint(decode_hex(params.next()?).ok()?);
        let addr = decode_hex_buf(params.next()?).ok()?;
        let kind = match params.next()? as &[u8] {
            b"at" => TracepointSourceType::At,
            b"cond" => TracepointSourceType::Cond,
            b"cmd" => TracepointSourceType::Cmd,
            _ => return None,
        };
        let start = decode_hex(params.next()?).ok()?;
        let slen = decode_hex(params.next()?).ok()?;
        let bytes = decode_hex_buf(params.next()?).ok()?;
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
