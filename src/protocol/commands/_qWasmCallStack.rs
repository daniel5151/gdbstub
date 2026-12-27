use super::prelude::*;
use crate::protocol::common::thread_id::ThreadId;
use crate::protocol::ConcreteThreadId;

#[derive(Debug)]
pub struct qWasmCallStack {
    pub tid: ConcreteThreadId,
}

impl<'a> ParseCommand<'a> for qWasmCallStack {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let tid = ConcreteThreadId::try_from(ThreadId::try_from(buf.into_body()).ok()?).ok()?;
        Some(qWasmCallStack { tid })
    }
}
