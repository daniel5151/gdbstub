//! Provide a memory map for the target.
use crate::common::xml::XmlRequest;
use crate::common::xml::XmlWriter;
use crate::target::Target;
use crate::target::TargetResult;

/// Target Extension - Read the target's memory map.
pub trait MemoryMap: Target {
    /// Write the target's memory map XML document.
    ///
    /// Use [`MemoryMapXml`] to construct the XML ergonomically:
    ///
    /// ```
    /// # use gdbstub::common::xml::XmlRequest;
    /// use gdbstub::target::ext::memory_map::MemoryKind;
    /// use gdbstub::target::ext::memory_map::MemoryMapXml;
    /// use gdbstub::target::ext::memory_map::MemoryRegion;
    ///
    /// # struct MyTarget;
    /// # impl MyTarget {
    /// fn memory_map_xml(&mut self, xml: &mut XmlRequest<'_>) -> /* ... */
    /// # Result<(), ()>
    /// {
    ///     MemoryMapXml::new(xml.without_cache())
    ///         .region(MemoryRegion {
    ///             start: 0x0800_0000,
    ///             length: 0x2_0000,
    ///             kind: MemoryKind::Flash { blocksize: 0x400 },
    ///         })
    ///         .region(MemoryRegion {
    ///             start: 0x2000_0000,
    ///             length: 0x5000,
    ///             kind: MemoryKind::Ram,
    ///         })
    ///         .finish();
    ///     Ok(())
    /// }
    /// # }
    /// ```
    ///
    /// If you already have a static or pre-built XML document, use
    /// [`XmlRequest::raw_document`] instead (see the [GDB Documentation] for
    /// the XML schema).
    ///
    /// Always write the complete document - `gdbstub` handles chunked `qXfer`
    /// transfers automatically. See [`XmlRequest`] for caching guidance.
    ///
    /// [GDB Documentation]: https://sourceware.org/gdb/onlinedocs/gdb/Memory-Map-Format.html
    fn memory_map_xml(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self>;
}

define_ext!(MemoryMapOps, MemoryMap);

/// Kind of memory represented by a [`MemoryRegion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryKind {
    /// Writable RAM.
    Ram,
    /// Read-only memory (ROM). GDB will only use hardware breakpoints in ROM
    /// regions.
    Rom,
    /// Writable flash memory. GDB can program flash regions if the target also
    /// implements the [`Flash`](crate::target::ext::flash::Flash) extension.
    Flash {
        /// Erase block size, in bytes.
        blocksize: u64,
    },
}

/// A contiguous memory region in a target's memory map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRegion {
    /// Starting address of the region.
    pub start: u64,
    /// Length of the region, in bytes.
    // `u64` instead of `Arch::Usize` so a region spanning the entire 32-bit
    // address space (4 GiB) can still be represented.
    pub length: u64,
    /// Kind of memory in this region.
    pub kind: MemoryKind,
}

/// Builder for a target memory map XML document. Call [`finish`](Self::finish)
/// when done.
#[must_use = "the document is incomplete without calling `finish`"]
pub struct MemoryMapXml<'a, 'b> {
    xml: &'a mut XmlWriter<'b>,
}

impl<'a, 'b> MemoryMapXml<'a, 'b> {
    /// Begin writing a memory map XML document.
    pub fn new(xml: &'a mut impl AsMut<XmlWriter<'b>>) -> Self {
        let xml = xml.as_mut();
        xml.raw("<memory-map>");
        MemoryMapXml { xml }
    }

    /// Append a [`MemoryRegion`] to the memory map.
    ///
    /// Regions must not overlap; GDB treats addresses outside the declared
    /// regions as inaccessible.
    pub fn region(self, region: MemoryRegion) -> Self {
        let MemoryRegion {
            start,
            length,
            kind,
        } = region;
        self.xml
            .raw("<memory type=\"")
            .raw(match kind {
                MemoryKind::Ram => "ram",
                MemoryKind::Rom => "rom",
                MemoryKind::Flash { .. } => "flash",
            })
            .raw("\" start=\"")
            .hex(start)
            .raw("\" length=\"")
            .hex(length)
            .raw("\">");
        if let MemoryKind::Flash { blocksize } = kind {
            self.xml
                .raw("<property name=\"blocksize\">")
                .hex(blocksize)
                .raw("</property>");
        }
        self.xml.raw("</memory>");
        self
    }

    /// Finish writing the memory map XML document.
    pub fn finish(self) {
        self.xml.raw("</memory-map>");
    }
}
