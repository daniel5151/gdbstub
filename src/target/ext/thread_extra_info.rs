//! Provide extra information for a thread
use crate::target::Target;
use core::fmt;

/// Target Extension - Provide extra information for a thread
pub trait ThreadExtraInfo: Target {
    /// Provide extra information about a thread.
    ///
    /// GDB queries extra thread information during `info threads`, calling this
    /// method once for each active thread.
    ///
    /// Anything written to `info` is displayed to the client in parentheses,
    /// e.g:
    ///
    /// `Thread 1.1 (value)`
    ///
    /// _Note:_ Always write at least one byte to `info`. GDB interprets an
    /// empty response as `qThreadExtraInfo` being unsupported and will stop
    /// querying remaining threads.
    fn thread_extra_info(
        &mut self,
        thread_id: Self::Tid,
        info: &mut ThreadExtraInfoWriter<'_>,
    ) -> Result<(), Self::Error>;
}

define_ext!(ThreadExtraInfoOps, ThreadExtraInfo);

/// Helper struct to write extra thread information to the GDB client.
///
/// Implements [`core::fmt::Write`] (infallibly) for convenient use with
/// [`write!`]:
///
/// ```
/// # use gdbstub::target::ext::thread_extra_info::ThreadExtraInfoWriter;
/// # fn example(info: &mut ThreadExtraInfoWriter<'_>, cpu: usize) {
/// use core::fmt::Write;
///
/// let _ = write!(info, "CPU {cpu}");
/// # }
/// ```
///
/// On resource-constrained systems looking to avoid pulling in Rust's
/// `core::fmt` formatting machinery, use [`write`](Self::write) directly
/// instead.
pub struct ThreadExtraInfoWriter<'a> {
    write: &'a mut dyn FnMut(&[u8]),
}

impl<'a> ThreadExtraInfoWriter<'a> {
    pub(crate) fn new(write: &'a mut dyn FnMut(&[u8])) -> ThreadExtraInfoWriter<'a> {
        ThreadExtraInfoWriter { write }
    }

    /// Write raw bytes to the thread info response.
    pub fn write(&mut self, info: &[u8]) -> &mut Self {
        (self.write)(info);
        self
    }
}

impl fmt::Write for ThreadExtraInfoWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.write(s.as_bytes());
        Ok(())
    }
}
