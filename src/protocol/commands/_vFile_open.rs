use super::prelude::*;
use crate::target::ext::host_io::HostIoOpenFlags;
use crate::target::ext::host_io::HostIoOpenMode;

#[derive(Debug)]
pub struct vFileOpen<'a> {
    pub filename: &'a [u8],
    pub flags: HostIoOpenFlags,
    pub mode: HostIoOpenMode,
}

impl<'a> ParseCommand<'a> for vFileOpen<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let mut body = buf.into_body().splitn_on_mut(3, b',');
        let filename = body.next_hex_buf()?;
        let flags = HostIoOpenFlags::from_bits(body.next_hex()?)?;
        let mode = HostIoOpenMode::from_bits(body.next_hex()?)?;
        Some(vFileOpen {
            filename,
            flags,
            mode,
        })
    }
}
