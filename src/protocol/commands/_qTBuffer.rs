use super::prelude::*;

#[derive(Debug)]
pub struct qTBuffer {
    pub offset: u64,
    pub length: usize,
}

impl<'a> ParseCommand<'a> for qTBuffer {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let (buf, body_range) = buf.into_raw_buf();
        let body = &buf[body_range];

        let mut req_opts = body.split_on(b',');
        let offset = req_opts.next_hex()?;
        let length = req_opts.next_hex()?;
        Some(qTBuffer { offset, length })
    }
}
