use super::prelude::*;

#[derive(Debug)]
pub struct P<'a> {
    pub reg_id: usize,
    pub val: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for P<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let body = buf.into_body();
        let mut body = body.split_on_mut(b'=');
        let reg_id = body.next_hex()?;
        let val = body.next_hex_buf()?;
        Some(P { reg_id, val })
    }
}
