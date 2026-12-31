//! Report information about the loaded shared libraries for targets where there
//! are possibly multiple files to be debugged mapped into the same address
//! space.

use crate::common::xml::XmlRequest;
use crate::common::xml::XmlWriter;
use crate::target::Target;
use crate::target::TargetResult;

/// Target Extension - List an SVR4 (System-V/Unix) target's libraries.
pub trait LibrariesSvr4: Target {
    /// Write the target's SVR4 library list XML document.
    ///
    /// Use [`LibrariesSvr4Xml`] to construct the XML ergonomically:
    ///
    /// ```
    /// # use gdbstub::common::xml::XmlRequest;
    /// use gdbstub::target::ext::libraries::LibrariesSvr4Xml;
    /// use gdbstub::target::ext::libraries::LibrarySvr4;
    ///
    /// # struct MyLibrary { path: String, link_map: u64, base: u64, dynamic: u64 }
    /// # struct MyTarget { libraries: Vec<MyLibrary> }
    /// # impl MyTarget {
    /// fn get_libraries_svr4(&mut self, xml: &mut XmlRequest<'_>) -> /* ... */
    /// # Result<(), ()>
    /// {
    ///     let mut list = LibrariesSvr4Xml::new(xml.without_cache(), None);
    ///     for lib in &self.libraries {
    ///         list = list.library(LibrarySvr4 {
    ///             name: &lib.path,
    ///             lm: lib.link_map,
    ///             l_addr: lib.base,
    ///             l_ld: lib.dynamic,
    ///             lmid: 0,
    ///         });
    ///     }
    ///     list.finish();
    ///     Ok(())
    /// }
    /// # }
    /// ```
    ///
    /// If you already have a pre-built XML document, use
    /// [`XmlRequest::raw_document`] instead (see the [GDB Documentation] for
    /// the XML schema).
    ///
    /// Always write the complete document - `gdbstub` handles chunked `qXfer`
    /// transfers automatically. See [`XmlRequest`] for caching guidance.
    ///
    /// [GDB Documentation]: https://sourceware.org/gdb/current/onlinedocs/gdb.html/Library-List-Format-for-SVR4-Targets.html
    fn get_libraries_svr4(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self>;
}

define_ext!(LibrariesSvr4Ops, LibrariesSvr4);

/// Target Extension - List a target's libraries (Windows/generic format).
///
/// This is used for targets where library offsets are maintained externally
/// (e.g: Windows PE targets). Unlike the SVR4 format, this uses a simpler XML
/// structure with segment or section addresses.
pub trait Libraries: Target {
    /// Write the target's library list XML document.
    ///
    /// Use [`LibrariesXml`] to construct the XML ergonomically:
    ///
    /// ```
    /// # use gdbstub::common::xml::XmlRequest;
    /// use gdbstub::target::ext::libraries::LibrariesXml;
    /// use gdbstub::target::ext::libraries::LibraryAddresses;
    ///
    /// # struct MyTarget;
    /// # impl MyTarget {
    /// fn get_libraries(&mut self, xml: &mut XmlRequest<'_>) -> /* ... */
    /// # Result<(), ()>
    /// {
    ///     LibrariesXml::new(xml.without_cache())
    ///         .library(
    ///             r"C:\Windows\notepad.exe",
    ///             LibraryAddresses::Segments(&[0x0040_1000]),
    ///         )
    ///         .library(
    ///             r"C:\Windows\SYSTEM32\ntdll.dll",
    ///             LibraryAddresses::Segments(&[0x774d_1000]),
    ///         )
    ///         .finish();
    ///     Ok(())
    /// }
    /// # }
    /// ```
    ///
    /// _Note:_ On Windows, the segment address is _not_ the image base, but the
    /// address of the first section (typically `.text`). See the
    /// [GDB Documentation] for details.
    ///
    /// If you already have a pre-built XML document, use
    /// [`XmlRequest::raw_document`] instead.
    ///
    /// Always write the complete document - `gdbstub` handles chunked `qXfer`
    /// transfers automatically. See [`XmlRequest`] for caching guidance.
    ///
    /// [GDB Documentation]: https://sourceware.org/gdb/current/onlinedocs/gdb.html/Library-List-Format.html
    fn get_libraries(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self>;
}

define_ext!(LibrariesOps, Libraries);

/// Metadata for a single loaded shared library in an SVR4 library list.
///
/// Field names match the dynamic linker's `struct link_map`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibrarySvr4<'a> {
    /// Path to the shared library.
    pub name: &'a str,
    /// Address of the library's `struct link_map`.
    pub lm: u64,
    /// Relocation offset (difference between the library's loaded address and
    /// its ELF base address).
    pub l_addr: u64,
    /// Address of the library's `PT_DYNAMIC` segment.
    pub l_ld: u64,
    /// Link-map namespace ID (use `0` if there is only a single namespace).
    // Not an `Option`: recent GDB versions reject the entire library list if
    // any entry omits `lmid` (despite the DTD marking it optional).
    pub lmid: u64,
}

/// Builder for an SVR4 shared library list XML document. Call
/// [`finish`](Self::finish) when done.
#[must_use = "the document is incomplete without calling `finish`"]
pub struct LibrariesSvr4Xml<'a, 'b> {
    xml: &'a mut XmlWriter<'b>,
}

impl<'a, 'b> LibrariesSvr4Xml<'a, 'b> {
    /// Begin writing an SVR4 library list.
    ///
    /// `main_lm` is the optional address of the main executable's
    /// `struct link_map` (the main executable itself should not be included as
    /// a library entry).
    pub fn new(xml: &'a mut impl AsMut<XmlWriter<'b>>, main_lm: Option<u64>) -> Self {
        let xml = xml.as_mut();
        xml.raw("<library-list-svr4 version=\"1.0\"");
        if let Some(main_lm) = main_lm {
            xml.raw(" main-lm=\"").hex(main_lm).raw("\"");
        }
        xml.raw(">");
        LibrariesSvr4Xml { xml }
    }

    /// Append a library entry to the list.
    pub fn library(self, library: LibrarySvr4<'_>) -> Self {
        let LibrarySvr4 {
            name,
            lm,
            l_addr,
            l_ld,
            lmid,
        } = library;
        self.xml.raw("<library name=\"").text(name);
        for (attribute, value) in [
            ("\" lm=\"", lm),
            ("\" l_addr=\"", l_addr),
            ("\" l_ld=\"", l_ld),
            ("\" lmid=\"", lmid),
        ] {
            self.xml.raw(attribute).hex(value);
        }
        self.xml.raw("\"/>");
        self
    }

    /// Finish writing the library list XML document.
    pub fn finish(self) {
        self.xml.raw("</library-list-svr4>");
    }
}

/// Load addresses for a library in a generic (non-SVR4) library list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryAddresses<'a> {
    /// Load addresses of the library's segments (must be non-empty).
    Segments(&'a [u64]),
    /// Load addresses of the library's allocated sections (must be non-empty).
    Sections(&'a [u64]),
}

/// Builder for a generic (e.g: Windows/PE) shared library list XML document.
/// Call [`finish`](Self::finish) when done.
#[must_use = "the document is incomplete without calling `finish`"]
pub struct LibrariesXml<'a, 'b> {
    xml: &'a mut XmlWriter<'b>,
}

impl<'a, 'b> LibrariesXml<'a, 'b> {
    /// Begin writing a generic library list.
    pub fn new(xml: &'a mut impl AsMut<XmlWriter<'b>>) -> Self {
        let xml = xml.as_mut();
        xml.raw("<library-list version=\"1.0\">");
        LibrariesXml { xml }
    }

    /// Append a library entry to the list.
    pub fn library(self, name: &str, addresses: LibraryAddresses<'_>) -> Self {
        self.xml.raw("<library name=\"").text(name).raw("\">");
        let (element, addresses) = match addresses {
            LibraryAddresses::Segments(addresses) => ("<segment address=\"", addresses),
            LibraryAddresses::Sections(addresses) => ("<section address=\"", addresses),
        };
        for &address in addresses {
            self.xml.raw(element).hex(address).raw("\"/>");
        }
        self.xml.raw("</library>");
        self
    }

    /// Finish writing the library list XML document.
    pub fn finish(self) {
        self.xml.raw("</library-list>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::xml::tests::check;

    #[test]
    fn svr4() {
        check(
            |xml| {
                LibrariesSvr4Xml::new(xml, Some(0x4))
                    .library(LibrarySvr4 {
                        name: "/lib/a&b.so",
                        lm: 0x8,
                        l_addr: 0x40000,
                        l_ld: 0x200,
                        lmid: 0,
                    })
                    .finish();
            },
            "<library-list-svr4 version=\"1.0\" main-lm=\"0x4\">\
             <library name=\"/lib/a&amp;b.so\" lm=\"0x8\" l_addr=\"0x40000\" \
             l_ld=\"0x200\" lmid=\"0x0\"/>\
             </library-list-svr4>",
        );
        check(
            |xml| LibrariesSvr4Xml::new(xml, None).finish(),
            "<library-list-svr4 version=\"1.0\"></library-list-svr4>",
        );
    }

    #[test]
    fn generic() {
        check(
            |xml| {
                LibrariesXml::new(xml)
                    .library("a.dll", LibraryAddresses::Segments(&[0x1000]))
                    .library("b.dll", LibraryAddresses::Sections(&[0x2000, 0x3000]))
                    .finish();
            },
            "<library-list version=\"1.0\">\
             <library name=\"a.dll\"><segment address=\"0x1000\"/></library>\
             <library name=\"b.dll\"><section address=\"0x2000\"/>\
             <section address=\"0x3000\"/></library>\
             </library-list>",
        );
    }
}
