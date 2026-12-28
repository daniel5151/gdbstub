use crate::emu::Emu;
use gdbstub::common::xml::XmlRequest;
use gdbstub::target;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::memory_map::MemoryKind;
use gdbstub::target::ext::memory_map::MemoryMapXml;
use gdbstub::target::ext::memory_map::MemoryRegion;

impl target::ext::memory_map::MemoryMap for Emu {
    fn memory_map_xml(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
        MemoryMapXml::new(xml.without_cache())
            .region(MemoryRegion {
                start: 0x0000_0000,
                length: 0x1000_0000,
                kind: MemoryKind::Ram,
            })
            .region(MemoryRegion {
                start: 0x1234_0000,
                length: 0x1_0000,
                kind: MemoryKind::Ram,
            })
            .region(MemoryRegion {
                start: 0x5555_0000,
                length: 0x1000_0000,
                kind: MemoryKind::Flash { blocksize: 0x1000 },
            })
            .finish();
        Ok(())
    }
}
