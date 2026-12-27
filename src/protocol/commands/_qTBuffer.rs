use super::prelude::*;

#[derive(Debug)]
pub struct qTBuffer {
    pub offset: u64,
    pub length: usize,
}

impl<'a> ParseCommand<'a> for qTBuffer {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let mut req_opts = buf.into_body().split_on_mut(b',');
        let offset = req_opts.next_hex()?;
        let length = req_opts.next_hex()?;
        Some(qTBuffer { offset, length })
    }
}
