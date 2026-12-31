use crate::protocol::common::hex::decode_hex;
use crate::protocol::recv_packet::RecvPacket;
use core::ops::Range;

/// Packet parse error.
#[derive(Debug)]
pub enum PacketParseError {
    #[allow(dead_code)] // used as part of Debug impl
    ChecksumMismatched {
        checksum: u8,
        calculated: u8,
    },
    EmptyBuf,
    MissingChecksum,
    MalformedChecksum,
    MalformedCommand,
    #[allow(dead_code)] // used as part of Debug impl
    UnexpectedHeader(u8),
}

/// Top-Level GDB packet
pub enum Packet<'a> {
    Ack,
    Nack,
    Interrupt,
    Command(WholePacketBuf<'a>),
}

/// Wrapper around a byte buffer containing a GDB packet.
///
/// Some commands reuse the _entire_ buffer as "scratch" space, including the
/// bytes occupied by the incoming packet itself. One notable example is the
/// `m` packet, which recycles the buffer for the target's `read_memory` method.
///
/// All other commands should call [`split`] to avoid further bounds checks.
///
/// [`split`]: Self::split
pub struct WholePacketBuf<'a> {
    buf: &'a mut [u8],
    /// Length of the packet, including framing (`$...#xx`).
    len: usize,
    /// Number of bytes stripped from the start of the body so far.
    prefix_len: usize,
}

impl<'a> WholePacketBuf<'a> {
    /// Validate the packet's framing and checksum.
    pub fn new(packet: RecvPacket<'a>) -> Result<WholePacketBuf<'a>, PacketParseError> {
        let RecvPacket { buf, len } = packet;

        // `RecvPacketStateMachine` already located `#` and the two checksum
        // bytes, so slice directly by `len` instead of rescanning.
        let Some([_, body @ .., _, hi, lo]) = buf.get(..len) else {
            return Err(PacketParseError::MissingChecksum);
        };

        // validate the checksum
        let checksum = decode_hex(&[*hi, *lo]).map_err(|_| PacketParseError::MalformedChecksum)?;
        let calculated = body.iter().fold(0u8, |a, x| a.wrapping_add(*x));
        if calculated != checksum {
            return Err(PacketParseError::ChecksumMismatched {
                checksum,
                calculated,
            });
        }

        Ok(WholePacketBuf {
            buf,
            len,
            prefix_len: 0,
        })
    }

    /// Return the current body.
    #[inline(always)]
    pub fn body(&self) -> Option<&[u8]> {
        // the same bounds checks as in `new`, so they get optimized out
        match self.buf.get(..self.len)? {
            [_, body @ .., _, _, _] => Some(body),
            _ => None,
        }
    }

    /// Strip `prefix_len` bytes from the start of the body.
    #[inline(always)]
    pub fn strip(mut self, prefix_len: usize) -> Self {
        self.prefix_len = prefix_len;
        self
    }

    /// Return a mutable reference to the _entire_ underlying packet buffer, and
    /// the current body's range.
    #[inline(always)]
    pub fn into_raw_buf(self) -> (&'a mut [u8], Range<usize>) {
        let start = "$".len() + self.prefix_len;
        let end = self.len.saturating_sub("#00".len());
        (self.buf, start..end)
    }

    /// Split into a [`PacketBuf`], giving up reuse of the packet's own bytes
    /// in exchange for bounds-check-free slicing.
    #[inline(always)]
    pub fn split(self) -> Option<PacketBuf<'a>> {
        let full_len = self.buf.len();
        let ([_, body @ .., _, _, _], scratch) = self.buf.split_at_mut_checked(self.len)? else {
            return None;
        };
        Some(PacketBuf {
            body,
            scratch,
            full_len,
        })
    }
}

/// A GDB packet split into its "body" and the remaining unused scratch space
/// after the packet.
pub struct PacketBuf<'a> {
    body: &'a mut [u8],
    scratch: &'a mut [u8],
    full_len: usize,
}

impl<'a> PacketBuf<'a> {
    /// (used for tests) Create a packet buffer from a raw body buffer, skipping
    /// the header/checksum trimming stage.
    #[cfg(test)]
    pub fn new_with_raw_body(body: &'a mut [u8]) -> Result<PacketBuf<'a>, PacketParseError> {
        Ok(PacketBuf {
            full_len: body.len(),
            body,
            scratch: &mut [],
        })
    }

    /// Strip the specified prefix from the body, returning `true` if there was
    /// a prefix match.
    pub fn strip_prefix(&mut self, prefix: &[u8]) -> bool {
        self.body.starts_with(prefix) && self.body.split_off_mut(..prefix.len()).is_some()
    }

    /// Return the current body.
    pub fn into_body(self) -> &'a mut [u8] {
        self.body
    }

    /// Return the current body along with the unused scratch space after the
    /// packet.
    pub fn into_body_and_scratch(self) -> (&'a mut [u8], &'a mut [u8]) {
        (self.body, self.scratch)
    }

    /// Returns the length of the _entire_ underlying packet buffer - not just
    /// the length of the current body.
    ///
    /// This method is used when handing the `qSupported` packet in order to
    /// obtain the maximum packet size the stub supports.
    pub fn full_len(&self) -> usize {
        self.full_len
    }
}

impl<'a> Packet<'a> {
    pub fn new(packet: RecvPacket<'a>) -> Result<Packet<'a>, PacketParseError> {
        // cannot have empty packet
        let Some(&header) = packet.buf.first() else {
            return Err(PacketParseError::EmptyBuf);
        };

        match header {
            b'$' => Ok(Packet::Command(WholePacketBuf::new(packet)?)),
            b'+' => Ok(Packet::Ack),
            b'-' => Ok(Packet::Nack),
            0x03 => Ok(Packet::Interrupt),
            _ => Err(PacketParseError::UnexpectedHeader(header)),
        }
    }
}
