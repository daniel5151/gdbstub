//! Describe non-fatal errors using text, without having to allocate.
use crate::target::Target;

/// Target Extension - Describe non-fatal errors using text, without having to
/// allocate.
///
/// If the `alloc` feature is enabled, consider using
/// [`TargetError::errno_with_msg`](crate::target::TargetError::errno_with_msg)
/// instead, which is a lot less of a hassle.
pub trait ErrorMessages: Target {
    /// Describe the non-fatal error that just occurred.
    ///
    /// This is called right after a method of the target returned a non-fatal
    /// error without a message. It's up to the target to keep track of whatever
    /// it needs to describe the error. If there's nothing to say about it,
    /// don't write anything to `msg`, and only the error code gets sent.
    ///
    /// `gdbstub` also comes up with a couple of errors by itself (e.g: if GDB
    /// asks about a thread that doesn't exist), and there's no way to tell them
    /// apart from the target's own. Make sure to _take_ the stored error, or
    /// else they'll end up with the message of some earlier error:
    ///
    /// ```rust,ignore
    /// fn error_message(&mut self, _code: u8, msg: &mut ErrorMessageWriter<'_>) {
    ///     if let Some(Unmapped { addr }) = self.last_error.take() {
    ///         let _ = write!(msg, "{addr:#x} is not mapped");
    ///     }
    /// }
    /// ```
    fn error_message(&mut self, code: u8, msg: &mut ErrorMessageWriter<'_>);
}

define_ext!(ErrorMessagesOps, ErrorMessages);

/// Used to describe an error. Implements [`core::fmt::Write`].
///
/// GDB has no way of representing `#`, `$`, and `*` in a message. They're
/// replaced with a `?`.
pub struct ErrorMessageWriter<'a> {
    write: &'a mut dyn FnMut(&[u8]),
}

impl<'a> ErrorMessageWriter<'a> {
    pub(crate) fn new(write: &'a mut dyn FnMut(&[u8])) -> Self {
        Self { write }
    }

    /// Write (part of) the message, without going through Rust's
    /// [fairly "heavy" formatting machinery](https://jamesmunns.com/blog/fmt-unreasonably-expensive/).
    pub fn write_raw(&mut self, msg: &[u8]) {
        (self.write)(msg)
    }
}

impl core::fmt::Write for ErrorMessageWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.write_raw(s.as_bytes());
        Ok(())
    }
}
