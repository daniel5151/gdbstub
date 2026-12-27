use super::prelude::*;
use crate::common::Pid;

#[derive(Debug)]
pub struct vAttach {
    pub pid: Pid,
}

impl<'a> ParseCommand<'a> for vAttach {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        crate::__dead_code_marker!("vAttach;", "from_packet");

        let pid = Pid::new(decode_hex(buf.into_body()).ok()?)?;
        Some(vAttach { pid })
    }
}
