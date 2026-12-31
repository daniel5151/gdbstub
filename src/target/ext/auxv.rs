//! Access the target’s auxiliary vector.
use crate::target::Target;
use crate::target::TargetResult;
use crate::util::window::Window;

/// Target Extension - Access the target’s auxiliary vector.
pub trait Auxv: Target {
    /// Write the target's auxiliary vector.
    ///
    /// Always write the complete vector - `gdbstub` handles chunked `qXfer`
    /// transfers automatically.
    fn get_auxv(&mut self, auxv: &mut AuxvWriter<'_>) -> TargetResult<(), Self>;
}

define_ext!(AuxvOps, Auxv);

/// Writer for a target's auxiliary vector (auxv).
pub struct AuxvWriter<'a> {
    pub(crate) window: Window<'a>,
}

impl AuxvWriter<'_> {
    /// Write a single `(kind, value)` auxiliary vector entry.
    ///
    /// Both `kind` (e.g: `AT_ENTRY = 9`) and `value` must be encoded using the
    /// target's pointer width and endianness:
    ///
    /// ```
    /// # fn example(auxv: &mut gdbstub::target::ext::auxv::AuxvWriter<'_>) {
    /// auxv.entry(9_u32.to_le_bytes(), 0x8000_u32.to_le_bytes());
    /// # }
    /// ```
    pub fn entry<const N: usize>(&mut self, kind: [u8; N], value: [u8; N]) -> &mut Self {
        self.raw(&kind).raw(&value)
    }

    /// Write raw auxiliary vector bytes directly.
    pub fn raw(&mut self, data: &[u8]) -> &mut Self {
        self.window.write(data);
        self
    }
}
