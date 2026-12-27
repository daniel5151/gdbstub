use super::prelude::*;
use crate::protocol::common::wasm::parse_frame_and_index;

#[derive(Debug)]
pub struct qWasmGlobal<'a> {
    pub frame: usize,
    pub global: usize,
    pub buf: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for qWasmGlobal<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let (frame, global, buf) = parse_frame_and_index(buf)?;
        Some(qWasmGlobal {
            frame,
            global,
            buf,
        })
    }
}
