use crate::protocol::commands::ParseCommand;
use crate::protocol::common::split::SplitExt;
use crate::protocol::packet::PacketBuf;
use crate::util::window::Window;

/// Parse the `annex` field of a qXfer packet. Used in conjunction with
/// `QXferBase` to cut keep qXfer packet parsing DRY.
pub trait ParseAnnex<'a>: Sized {
    fn from_buf(buf: &'a [u8]) -> Option<Self>;
}

#[derive(Debug)]
pub struct QXferReadBase<'a, T: ParseAnnex<'a>> {
    pub annex: T,
    /// Window capturing the requested `(offset, length)` slice of the response.
    pub window: Window<'a>,
}

impl<'a, T: ParseAnnex<'a>> ParseCommand<'a> for QXferReadBase<'a, T> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let (buf, body_range) = buf.into_raw_buf();

        let (body, buf) = buf
            .get_mut(body_range.start..)?
            .split_at_mut_checked(body_range.end - body_range.start)?;

        let mut body = body.split_on(b':');
        let annex = T::from_buf(body.next()?)?;

        let mut body = body.next()?.split_on(b',');
        let offset = body.next_hex()?;
        let length = body.next_hex()?;

        Some(QXferReadBase {
            annex,
            window: Window::new(offset, length, buf),
        })
    }
}
