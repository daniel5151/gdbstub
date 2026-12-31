use super::prelude::*;
use crate::protocol::common::wasm::parse_frame_and_index;

#[derive(Debug)]
pub struct qWasmLocal<'a> {
    pub frame: usize,
    pub local: usize,
    pub buf: &'a mut [u8],
}

impl<'a> ParseWholeBufCommand<'a> for qWasmLocal<'a> {
    #[inline(always)]
    fn from_packet(buf: WholePacketBuf<'a>) -> Option<Self> {
        let (frame, local, buf) = parse_frame_and_index(buf)?;
        Some(qWasmLocal { frame, local, buf })
    }
}
