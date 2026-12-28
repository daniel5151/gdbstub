use crate::emu::Emu;
use gdbstub::target;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::auxv::AuxvWriter;

impl target::ext::auxv::Auxv for Emu {
    fn get_auxv(&mut self, auxv: &mut AuxvWriter<'_>) -> TargetResult<(), Self> {
        const AT_NULL: u32 = 0;
        auxv.entry(AT_NULL.to_le_bytes(), 0_u32.to_le_bytes());
        Ok(())
    }
}
