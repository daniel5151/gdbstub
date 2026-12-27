use super::prelude::*;

#[derive(Debug)]
pub struct vFileReadlink<'a> {
    pub filename: &'a [u8],

    pub buf: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for vFileReadlink<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let (buf, body_range) = buf.into_raw_buf();
        let (body, buf) = buf
            .get_mut(body_range.start..)?
            .split_at_mut_checked(body_range.end - body_range.start)?;

        let filename = decode_hex_buf(body).ok()?;
        Some(vFileReadlink { filename, buf })
    }
}
