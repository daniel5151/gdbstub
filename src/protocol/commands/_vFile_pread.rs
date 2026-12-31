use super::prelude::*;

#[derive(Debug)]
pub struct vFilePread<'a> {
    pub fd: u32,
    pub count: usize,
    pub offset: u64,

    pub buf: &'a mut [u8],
}

impl<'a> ParseWholeBufCommand<'a> for vFilePread<'a> {
    #[inline(always)]
    fn from_packet(buf: WholePacketBuf<'a>) -> Option<Self> {
        let (buf, body_range) = buf.into_raw_buf();
        let body = buf.get_mut(body_range.start..body_range.end)?;

        let mut body = body.splitn_on_mut(3, b',');
        let fd = body.next_hex()?;
        let count = body.next_hex()?;
        let offset = body.next_hex()?;

        Some(vFilePread {
            fd,
            count,
            offset,
            buf,
        })
    }
}
