use super::prelude::*;
use crate::target::ext::host_io::FsKind;

#[derive(Debug)]
pub struct vFileSetfs {
    pub fs: FsKind,
}

impl<'a> ParseCommand<'a> for vFileSetfs {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let fs = match crate::common::Pid::new(decode_hex(buf.into_body()).ok()?) {
            None => FsKind::Stub,
            Some(pid) => FsKind::Pid(pid),
        };
        Some(vFileSetfs { fs })
    }
}
