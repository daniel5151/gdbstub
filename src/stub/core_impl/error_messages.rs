use super::prelude::*;
use crate::protocol::commands::ext::ErrorMessages;
#[cfg(feature = "alloc")]
use crate::stub::core_impl::ProtocolFeatures;
use crate::target::has_error_messages;

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub(crate) fn handle_error_messages(
        &mut self,
        _res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        command: ErrorMessages,
    ) -> Result<HandlerStatus, Error<T::Error, C::Error>> {
        if !has_error_messages(target) {
            return Ok(HandlerStatus::Handled);
        }

        crate::__dead_code_marker!("error_messages", "impl");

        let handler_status = match command {
            // GDB's equivalent is part of `qSupported`
            ErrorMessages::QEnableErrorStrings(_) => {
                self.features.set_lldb_error_strings(true);
                HandlerStatus::NeedsOk
            }
        };
        Ok(handler_status)
    }
}

// There are two different formats for errors that include a message:
//
// - GDB: `E.message`. The message is sent as-is, and there's no error code.
// - LLDB: `EXX;message`. The message is hex encoded.
//
// No client asks for both of them.
//
// See docs/error_messages_exploration.md
#[cfg(feature = "alloc")]
impl ProtocolFeatures {
    /// Write everything that comes before the message. If the client doesn't
    /// support messages, this is all there is to an error.
    pub(super) fn write_error_start<C: Connection>(
        self,
        res: &mut ResponseWriter<'_, C>,
        code: u8,
    ) {
        if self.gdb_error_message() {
            res.write_str("E.");
            return;
        }
        res.write_str("E");
        res.write_num(code);
        if self.lldb_error_strings() {
            res.write_str(";");
        }
    }

    /// Write (part of) the message.
    pub(super) fn write_error_msg<C: Connection>(
        self,
        res: &mut ResponseWriter<'_, C>,
        msg: &[u8],
    ) {
        if self.gdb_error_message() {
            for &b in msg {
                res.write_bytes(&[match b {
                    // these have a special meaning, and there's no way to
                    // escape them
                    b'#' | b'$' | b'*' => b'?',
                    _ => b,
                }]);
            }
        } else if self.lldb_error_strings() {
            res.write_hex_buf(msg);
        }
    }
}
