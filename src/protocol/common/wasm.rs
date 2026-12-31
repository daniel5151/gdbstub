use crate::protocol::common::split::SplitExt;
use crate::protocol::packet::WholePacketBuf;

/// Shared parser for `qWasmLocal`, `qWasmGlobal`, and `qWasmStackValue`, which
/// all carry `<frame>;<index>` decimal arguments.
///
/// Returns `(frame, index, raw_packet_buf)`.
// intentionally out-of-line so all three packets share a single copy
#[inline(never)]
pub fn parse_frame_and_index(buf: WholePacketBuf<'_>) -> Option<(usize, usize, &mut [u8])> {
    let (buf, body_range) = buf.into_raw_buf();
    let body = buf.get(body_range.start..body_range.end)?;

    let mut parts = body.split_on(b';');
    let frame = decode_dec(parts.next()?)?;
    let index = decode_dec(parts.next()?)?;
    if parts.next().is_some() {
        // Too many parameters.
        return None;
    }

    Some((frame, index, buf))
}

/// Parse an unsigned ASCII decimal integer.
// Using `str::parse` pulls in UTF-8 validation, which adds more code size than
// this entire module.
//
// TODO: use `usize::from_ascii` once stabilized (rust-lang/rust#134821)
fn decode_dec(buf: &[u8]) -> Option<usize> {
    if buf.is_empty() {
        return None;
    }

    buf.iter().try_fold(0usize, |result, &digit| {
        let digit = digit.checked_sub(b'0').filter(|digit| *digit <= 9)?;
        result.checked_mul(10)?.checked_add(digit.into())
    })
}
