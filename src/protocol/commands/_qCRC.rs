use super::prelude::*;

/// `qCRC` isn't actually implemented. The only reason that it's listed is to
/// keep it from being mistaken for a `qC`.
///
/// Unimplemented packets usually don't need to be listed: if nothing matches,
/// the packet ends up as a `Command::Unknown`, which gets an empty response.
/// This tells the client that the packet isn't supported, and that it'll have
/// to make do without.
///
/// This one never makes it that far. Packets are matched by prefix, and
/// `qCRC:addr,length` starts with `qC`, which is listed if the target supports
/// extended mode. The first match is final, so when `qC` then fails to parse
/// the remaining `RC:addr,length`, the packet is considered to be malformed (as
/// opposed to unknown), which ends the debugging session.
///
/// To avoid this, `qCRC` is listed ahead of `qC`, and is given the same empty
/// response that it would've gotten as an unknown packet.
#[derive(Debug)]
pub struct qCRC;

impl<'a> ParseCommand<'a> for qCRC {
    #[inline(always)]
    fn from_packet(_buf: PacketBuf<'a>) -> Option<Self> {
        // TODO: parse the address and length once something makes use of them
        Some(qCRC)
    }
}
