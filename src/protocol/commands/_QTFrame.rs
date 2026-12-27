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
                let addr = s.next_hex_buf()?;
                FrameRequest::AtPC(addr)
            }
            b"tdp" => {
                let tp = Tracepoint(s.next_hex()?);
                FrameRequest::Hit(tp)
            }
            b"range" => {
                let start = s.next_hex_buf()?;
                let end = s.next_hex_buf()?;
                FrameRequest::Between(start, end)
            }
            b"outside" => {
                let start = s.next_hex_buf()?;
                let end = s.next_hex_buf()?;
                FrameRequest::Outside(start, end)
            }
            n => FrameRequest::Select(decode_hex(n).ok()?),
        }))
    }
}
