use super::prelude::*;
use crate::common::Pid;

#[derive(Debug)]
pub struct vKill {
    pub pid: Pid,
}

impl<'a> ParseCommand<'a> for vKill {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let pid = Pid::new(decode_hex(buf.into_body()).ok()?)?;
        Some(vKill { pid })
    }
}
