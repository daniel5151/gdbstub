use super::prelude::*;
use crate::protocol::ConcreteThreadId;
use crate::protocol::common::thread_id::ThreadId;

#[derive(Debug)]
pub struct qThreadExtraInfo {
    pub id: ConcreteThreadId,
}

impl<'a> ParseCommand<'a> for qThreadExtraInfo {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let id = ConcreteThreadId::try_from(ThreadId::try_from(buf.into_body()).ok()?).ok()?;
        Some(qThreadExtraInfo { id })
    }
}
