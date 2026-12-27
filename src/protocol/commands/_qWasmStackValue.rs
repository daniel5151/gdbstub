use super::prelude::*;
use crate::protocol::common::wasm::parse_frame_and_index;

#[derive(Debug)]
pub struct qWasmStackValue<'a> {
    pub frame: usize,
    pub index: usize,
    pub buf: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for qWasmStackValue<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let (frame, index, buf) = parse_frame_and_index(buf)?;
        Some(qWasmStackValue {
            frame,
            index,
            buf,
        })
    }
}
