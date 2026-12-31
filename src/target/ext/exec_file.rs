//! Provide exec-file path for the target.
use crate::common::Pid;
use crate::target::Target;
use crate::target::TargetResult;
use crate::util::window::Window;

/// Target Extension - Provide current exec-file.
///
/// NOTE: this extension is primarily intended to be used alongside the [`Host
/// I/O Extensions`](crate::target::ext::host_io), which enables the GDB client
/// to read the executable file directly from the target
pub trait ExecFile: Target {
    /// Write the full absolute path of the file that was executed to create
    /// process `pid` running on the remote system.
    ///
    /// If `pid` is `None`, write the filename corresponding to the currently
    /// executing process.
    ///
    /// Always write the complete path - `gdbstub` handles chunked `qXfer`
    /// transfers automatically.
    fn get_exec_file(
        &mut self,
        pid: Option<Pid>,
        path: &mut ExecFileWriter<'_>,
    ) -> TargetResult<(), Self>;
}

define_ext!(ExecFileOps, ExecFile);

/// Writer for a target's executable file path.
pub struct ExecFileWriter<'a> {
    pub(crate) window: Window<'a>,
}

impl ExecFileWriter<'_> {
    /// Write (all or part of) the executable path. Paths are not required to be
    /// valid UTF-8.
    pub fn write(&mut self, path: &[u8]) -> &mut Self {
        self.window.write(path);
        self
    }
}
