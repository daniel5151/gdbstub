use num_traits::FromPrimitive;

#[derive(Debug)]
pub enum DecodeHexError {
    NotAscii,
    Empty,
    Overflow,
}

/// Decode a GDB hex string into the specified integer.
///
/// _Note:_ values larger than 64 bits are rejected with `Overflow`, even if `I`
/// is wider (neither GDB nor LLDB supports >64-bit addresses).
#[inline]
pub fn decode_hex<I: FromPrimitive>(buf: &[u8]) -> Result<I, DecodeHexError> {
    I::from_u64(decode_hex_u64(buf)?).ok_or(DecodeHexError::Overflow)
}

/// Non-generic core shared across all `decode_hex<I>` instantiations to avoid
/// monomorphizing the hex parsing loop per integer width.
#[inline(never)]
fn decode_hex_u64(buf: &[u8]) -> Result<u64, DecodeHexError> {
    use DecodeHexError::*;

    if buf.is_empty() {
        return Err(Empty);
    }

    let mut result: u64 = 0;

    for &digit in buf {
        let x = ascii2byte(digit).ok_or(NotAscii)?;
        if result >> 60 != 0 {
            return Err(Overflow);
        }
        result = (result << 4) | u64::from(x);
    }

    Ok(result)
}

/// Wrapper around a raw hex string. Enables "late" calls to `decode` from
/// outside the `crate::protocol` module.
#[derive(Debug, Clone, Copy)]
pub struct HexString<'a>(pub &'a [u8]);

impl HexString<'_> {
    pub fn decode<I: FromPrimitive>(&self) -> Result<I, DecodeHexError> {
        decode_hex(self.0)
    }
}

#[derive(Debug)]
pub enum DecodeHexBufError {
    NotAscii,
}

#[inline]
fn ascii2byte(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Check if the byte `c` is a valid GDB hex digit `[0-9a-fA-F]`
#[inline]
pub fn is_hex(c: u8) -> bool {
    #[allow(clippy::match_like_matches_macro)] // mirror ascii2byte
    match c {
        b'0'..=b'9' => true,
        b'a'..=b'f' => true,
        b'A'..=b'F' => true,
        _ => false,
    }
}

/// Decode a GDB hex string into a byte slice _in place_.
///
/// Fails if the string includes "xx" (i.e: "missing" data).
pub fn decode_hex_buf(buf: &mut [u8]) -> Result<&mut [u8], DecodeHexBufError> {
    // DEVNOTE: going digit-by-digit is a bit slower than decoding them in
    // pairs, but only needs a single copy of `ascii2byte`. The use of `get` is
    // there to guarantee that this can't panic, no matter how well it gets
    // optimized.

    // if there's an odd number of digits, the first one is a byte of its own
    let odd = buf.len() % 2;
    let mut val = 0;
    for i in 0..buf.len() {
        // shifts out whatever is left of the previous byte
        let digit = buf.get(i).and_then(|c| ascii2byte(*c));
        val = (val << 4) | digit.ok_or(DecodeHexBufError::NotAscii)?;
        // Written once per digit, with the second digit completing the byte.
        // `(i + odd) / 2` never overtakes `i`, so unread digits are never
        // clobbered.
        if let Some(b) = buf.get_mut((i + odd) / 2) {
            *b = val;
        }
    }

    // rounded up
    let decoded_len = buf.len() - buf.len() / 2;
    Ok(buf.get_mut(..decoded_len).unwrap_or_default())
}

/// Decode GDB escaped binary bytes into origin bytes _in place_.
//
// Thanks reddit!
// https://www.reddit.com/r/rust/comments/110qzq9/any_idea_why_rust_isnt_able_to_elide_this_bounds/
pub fn decode_bin_buf(buf: &mut [u8]) -> Option<&mut [u8]> {
    let mut i = 0;
    let len = buf.len();
    for j in 0..len {
        if i >= len {
            return Some(&mut buf[..j]);
        }

        if buf[i] == b'}' {
            buf[j] = buf.get(i + 1)? ^ 0x20;
            i += 1;
        } else {
            buf[j] = buf[i];
        }
        i += 1;
    }

    Some(buf)
}

/// Unused high bit on ASCII hex digits, repurposed as a scratch flag during
/// in-place decoding.
pub const MARK: u8 = 0x80;

/// Variant of [`decode_hex_buf`] that ignores [`MARK`] bits.
///
/// Overwrites the first `len` bytes of `buf` with the decoded bytes, leaving
/// the rest of `buf` untouched.
pub fn decode_marked_hex_buf(buf: &mut [u8], len: usize) -> Result<(), DecodeHexBufError> {
    let digit = |buf: &[u8], i: usize| {
        let c = buf.get(i).ok_or(DecodeHexBufError::NotAscii)?;
        ascii2byte(*c & !MARK).ok_or(DecodeHexBufError::NotAscii)
    };
    for i in 0..len {
        let val = digit(buf, i * 2)? << 4 | digit(buf, i * 2 + 1)?;
        if let Some(b) = buf.get_mut(i) {
            *b = val;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_hex_buf_odd() {
        let mut payload = b"ffffff4".to_vec();
        let res = decode_hex_buf(&mut payload).unwrap();
        assert_eq!(res, [0xf, 0xff, 0xff, 0xf4]);
    }

    #[test]
    fn decode_hex_buf_even() {
        let mut payload = b"0123456789abcdef".to_vec();
        let res = decode_hex_buf(&mut payload).unwrap();
        assert_eq!(res, [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
    }

    #[test]
    fn decode_hex_buf_odd_alt() {
        let mut payload = b"12345".to_vec();
        let res = decode_hex_buf(&mut payload).unwrap();
        assert_eq!(res, [0x1, 0x23, 0x45]);
    }

    #[test]
    fn decode_hex_buf_short() {
        let mut payload = b"1".to_vec();
        let res = decode_hex_buf(&mut payload).unwrap();
        assert_eq!(res, [0x1]);
    }

    #[test]
    fn decode_hex_buf_empty() {
        let mut payload = b"".to_vec();
        let res = decode_hex_buf(&mut payload).unwrap();
        assert_eq!(res, []);
    }

    #[test]
    fn decode_bin_buf_escaped() {
        let mut payload = b"}\x03}\x04}]}\n".to_vec();
        let res = decode_bin_buf(&mut payload).unwrap();
        assert_eq!(res, [0x23, 0x24, 0x7d, 0x2a]);
    }
}
