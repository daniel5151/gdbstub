use super::prelude::*;
use crate::target::ext::tracepoints::BufferShape;
use crate::target::ext::tracepoints::TraceBufferConfig;

#[derive(Debug)]
pub struct QTBuffer(pub TraceBufferConfig);

impl ParseCommand<'_> for QTBuffer {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'_>) -> Option<Self> {
        let mut s = buf.into_body().splitn_on_mut(2, b':');
        let opt = s.next()?;
        let arg = s.next()?;
        Some(QTBuffer(match opt as &[u8] {
            b"circular" => TraceBufferConfig::Shape(match arg {
                [b'1'] => BufferShape::Circular,
                [b'0'] => BufferShape::Linear,
                _ => return None,
            }),
            b"size" => TraceBufferConfig::Size(match arg {
                [b'-', b'1'] => None,
                i => Some(decode_hex(i).ok()?),
            }),
            _ => return None,
        }))
    }
}
