use super::prelude::*;
use crate::arch::Arch;
use crate::protocol::commands::ext::SingleRegisterAccess;
use crate::stub::core_impl::registers::BAD_REG;
use crate::target::TargetResult;
use crate::target::ext::base::single_register_access::Availability;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    /// Check that `SingleRegisterAccess` is implemented whenever the target
    /// description exposes on-demand registers.
    ///
    /// Without this check, on-demand registers would be unreadable and LLDB
    /// would send oversized `G` packets.
    pub(super) fn check_on_demand(
        &self,
        target: &mut T,
        on_demand: bool,
    ) -> Result<(), Error<T::Error, C::Error>> {
        match on_demand && target.base_ops().single_register_access().is_none() {
            true => Err(Error::MissingSingleRegisterAccess),
            false => Ok(()),
        }
    }

    pub(crate) fn handle_single_register_access(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: SingleRegisterAccess<'_>,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        if target.base_ops().single_register_access().is_none() {
            return Ok(HandlerStatus::Handled);
        }

        let num = match &command {
            SingleRegisterAccess::p(p) => p.reg_id,
            SingleRegisterAccess::P(p) => p.reg_id,
        };
        let num = u16::try_from(num).unwrap_or(u16::MAX);
        let Some(size) = target.arch().register_size(num) else {
            return match command {
                // Without a target description, GDB may query registers it
                // assumes exist. Returning an error aborts `info registers`,
                // while an empty reply makes GDB think `p` is unsupported.
                SingleRegisterAccess::p(_) => {
                    res.write_str("xx");
                    Ok(HandlerStatus::Handled)
                }
                SingleRegisterAccess::P(_) => Err(Error::NonFatalError(BAD_REG)),
            };
        };

        let (is_write, buf) = match command {
            SingleRegisterAccess::p(p) => {
                let buf = p.buf.get_mut(..size).ok_or(Error::PacketBufferOverflow)?;
                (false, buf)
            }
            SingleRegisterAccess::P(p) if p.val.len() == size => (true, p.val),
            SingleRegisterAccess::P(_) => return Err(Error::UnexpectedReg),
        };
        let availability = access_register(target, self.current_mem_tid, num, buf, is_write)
            .ok_or(Error::InvalidArch)?
            .handle_error()?;

        if is_write {
            return Ok(HandlerStatus::NeedsOk);
        }

        match availability {
            Availability::Available => res.write_hex_buf(buf),
            Availability::Unavailable => buf.iter().for_each(|_| res.write_str("xx")),
        }
        Ok(HandlerStatus::Handled)
    }
}

/// Read or write a single register depending on `is_write`. Returns `None` if
/// the architecture rejects `num` or `buf`.
// DEVNOTE: keeping this out-of-line lets LLVM merge the `view_register` match
// with the target's own register match without pulling in the rest of the
// packet handler, saving a few hundred bytes on register-heavy architectures.
#[inline(never)]
fn access_register<T: Target>(
    target: &mut T,
    tid: T::Tid,
    num: u16,
    buf: &mut [u8],
    is_write: bool,
) -> Option<TargetResult<Availability, T>> {
    let reg = target.arch().view_register(num, buf)?;
    // the caller has already checked that this is supported
    let ops = target.base_ops().single_register_access()?;
    Some(match is_write {
        true => (ops.write_register(tid, reg)).map(|()| Availability::Available),
        false => ops.read_register(tid, reg),
    })
}
