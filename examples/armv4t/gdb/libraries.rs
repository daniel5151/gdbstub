use crate::emu::Emu;
use gdbstub::common::xml::XmlRequest;
use gdbstub::target;
use gdbstub::target::TargetResult;
use gdbstub::target::ext::libraries::LibrariesSvr4Xml;
use gdbstub::target::ext::libraries::LibrariesXml;
use gdbstub::target::ext::libraries::LibraryAddresses;
use gdbstub::target::ext::libraries::LibrarySvr4;

impl target::ext::libraries::LibrariesSvr4 for Emu {
    fn get_libraries_svr4(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
        // Real SVR4 targets typically have to walk guest memory to build the
        // library list, and GDB re-queries it frequently (potentially across
        // multiple chunks), so using `with_cache` avoids doing that work
        // repeatedly. A real target would also call
        // `self.libraries_xml.invalidate()` whenever a shared library is loaded
        // or unloaded.
        //
        // (For this tiny static example `without_cache()` would work just as
        // well; we use `with_cache()` here to demonstrate the caching API.)
        let Some(mut xml) = xml.with_cache(&mut self.libraries_xml)? else {
            return Ok(());
        };

        // `l_ld` is the address of the `PT_DYNAMIC` ELF segment, so fake an
        // address here.
        //
        // The `main_lm`, `lm`, and `lmid` seem to refer to in-memory structures
        // which gdb may read, but gdb also seems to work well enough if they're
        // null-ish or otherwise pointing to non-present things.
        LibrariesSvr4Xml::new(&mut xml, Some(0x4))
            .library(LibrarySvr4 {
                name: "/test.elf",
                lm: 0x8,
                l_addr: 0,
                l_ld: 0,
                lmid: 0x14,
            })
            .finish();
        xml.finish();
        Ok(())
    }
}

impl target::ext::libraries::Libraries for Emu {
    fn get_libraries(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
        // Note: on Windows, the address is not the image base, but the address
        // of the first section (typically .text).
        LibrariesXml::new(xml.without_cache())
            .library("/test.elf", LibraryAddresses::Segments(&[0x5555_0000]))
            .finish();
        Ok(())
    }
}
