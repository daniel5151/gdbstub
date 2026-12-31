use super::prelude::*;

#[derive(Debug)]
pub struct g<'a> {
    pub buf: &'a mut [u8],
}

impl<'a> ParseWholeBufCommand<'a> for g<'a> {
    #[inline(always)]
    fn from_packet(buf: WholePacketBuf<'a>) -> Option<Self> {
        let (buf, body_range) = buf.into_raw_buf();
        if !body_range.is_empty() {
            return None;
        }
        Some(g { buf })
    }
}
