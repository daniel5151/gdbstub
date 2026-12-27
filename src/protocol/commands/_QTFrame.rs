use super::prelude::*;
use crate::target::ext::tracepoints::FrameRequest;
use crate::target::ext::tracepoints::Tracepoint;

#[derive(Debug)]
pub struct QTFrame<'a>(pub FrameRequest<&'a mut [u8]>);

impl<'a> ParseCommand<'a> for QTFrame<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let mut s = buf.into_body().split_on_mut(b':');
        let selector = s.next()?;
        Some(QTFrame(match selector as &[u8] {
            b"pc" => {
                let addr = decode_hex_buf(s.next()?).ok()?;
                FrameRequest::AtPC(addr)
            }
            b"tdp" => {
                let tp = Tracepoint(decode_hex(s.next()?).ok()?);
                FrameRequest::Hit(tp)
            }
            b"range" => {
                let start = decode_hex_buf(s.next()?).ok()?;
                let end = decode_hex_buf(s.next()?).ok()?;
                FrameRequest::Between(start, end)
            }
            b"outside" => {
                let start = decode_hex_buf(s.next()?).ok()?;
                let end = decode_hex_buf(s.next()?).ok()?;
                FrameRequest::Outside(start, end)
            }
            n => FrameRequest::Select(decode_hex(n).ok()?),
        }))
    }
}
