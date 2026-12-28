//! Helpers for generating and caching XML documents requested by the debugger.

use crate::util::window::Window;

/// A debugger request for an XML document.
///
/// Passed to XML-producing [`Target`](crate::target::Target) extensions such as
/// [`MemoryMap`], [`Libraries`], [`LibrariesSvr4`], and
/// [`TargetDescriptionXmlOverride`].
///
/// Always write the _entire_ document — `gdbstub` automatically handles chunked
/// `qXfer` transfers behind the scenes.
///
/// There are three ways to respond to an `XmlRequest`:
///
/// - [`raw_document`](Self::raw_document) — send a static or pre-built XML
///   document as-is (e.g: an `include_str!`-ed constant, or a target
///   description).
/// - [`without_cache`](Self::without_cache) — stream a dynamically generated
///   document with zero extra RAM or heap allocation.
/// - [`with_cache`](Self::with_cache) — generate a document once and cache it
///   in an [`XmlCache`] until invalidated.
///
/// ## Choosing between `without_cache` and `with_cache`
///
/// Because debuggers read large XML documents across multiple `qXfer` packets,
/// your handler is invoked once per chunk until the entire document has been
/// transferred (and again if the debugger re-queries the document later).
///
/// `without_cache` trades extra work for zero memory overhead, while
/// `with_cache` trades memory for single-pass generation and snapshot
/// stability. For example, for a 12 KB memory map (~200 regions) transferred in
/// 3 chunks over a 4 KB packet buffer:
///
/// |                                     | `without_cache` | `with_cache`                 |
/// | ----------------------------------- | --------------- | ---------------------------- |
/// | Extra memory                        | None            | 12 KB (retained while idle)  |
/// | Generations per transfer            | 3               | Once                         |
/// | Subsequent debugger queries         | Regenerated     | Cached until invalidated     |
/// | Requires manual invalidation        | No              | Yes                          |
/// | Safe if source data mutates mid-read | **No**          | Yes                          |
///
/// As a rule of thumb: use [`without_cache`](Self::without_cache) when the
/// underlying data is already cheap to iterate in memory (formatting XML is
/// fast). Reach for [`with_cache`](Self::with_cache) if collecting the data is
/// expensive (e.g: walking guest memory) or if it could change while a transfer
/// is in progress.
///
/// Both [`without_cache`](Self::without_cache) and
/// [`with_cache`](Self::with_cache) return a writer handle meant to be passed
/// to a format-specific XML builder:
///
/// - [`MemoryMapXml`](crate::target::ext::memory_map::MemoryMapXml)
/// - [`LibrariesXml`](crate::target::ext::libraries::LibrariesXml)
/// - [`LibrariesSvr4Xml`](crate::target::ext::libraries::LibrariesSvr4Xml)
///
/// [`MemoryMap`]: crate::target::ext::memory_map::MemoryMap
/// [`Libraries`]: crate::target::ext::libraries::Libraries
/// [`LibrariesSvr4`]: crate::target::ext::libraries::LibrariesSvr4
/// [`TargetDescriptionXmlOverride`]: crate::target::ext::target_description_xml_override::TargetDescriptionXmlOverride
pub struct XmlRequest<'a> {
    writer: XmlWriter<'a>,
}

impl<'a> XmlRequest<'a> {
    pub(crate) fn new(window: Window<'a>) -> Self {
        XmlRequest {
            writer: XmlWriter { window },
        }
    }

    pub(crate) fn into_window(self) -> Window<'a> {
        self.writer.window
    }

    /// Send a pre-built XML document as-is.
    ///
    /// Intended for static XML constants (e.g: via `include_str!`) and document
    /// types without a dedicated builder (such as target descriptions). **When
    /// a typed builder exists (see [`XmlRequest`]), prefer using it instead**
    /// so XML formatting and escaping are handled for you.
    ///
    /// _Note:_ `raw_document` performs no validation or XML escaping. You are
    /// responsible for supplying well-formed XML (including escaping characters
    /// like `&` or `<` in dynamic strings such as library paths) — debuggers
    /// typically reject the entire document on any syntax error.
    ///
    /// If the document is built dynamically, store it rather than rebuilding it
    /// on every chunk; its contents must remain identical across all chunks of
    /// a read.
    ///
    /// ```
    /// use gdbstub::common::xml::XmlRequest;
    ///
    /// const MEMORY_MAP: &str = r#"
    /// <memory-map>
    ///     <memory type="ram" start="0x0" length="0x4000"/>
    /// </memory-map>
    /// "#;
    ///
    /// fn memory_map_xml(xml: &mut XmlRequest<'_>) -> Result<(), ()> {
    ///     xml.raw_document(MEMORY_MAP);
    ///     Ok(())
    /// }
    /// ```
    pub fn raw_document(&mut self, xml: impl AsRef<[u8]>) {
        self.writer.window.write(xml.as_ref());
    }

    /// Stream an XML document directly into the response without caching.
    ///
    /// This uses zero heap allocation and never buffers the full document in
    /// memory, making it the best default when the underlying data is already
    /// readily available in memory.
    ///
    /// Keep in mind:
    ///
    /// - Because debuggers fetch large documents in chunks, your handler will
    ///   be invoked once per chunk (and again whenever the debugger re-queries
    ///   the document).
    /// - The generated output must remain consistent across chunks of a single
    ///   transfer; if the underlying data might mutate concurrently (e.g: from
    ///   another thread while stopped) or is expensive to read, use
    ///   [`with_cache`](Self::with_cache) instead.
    ///
    /// ```
    /// use gdbstub::common::xml::XmlRequest;
    /// use gdbstub::target::ext::memory_map::{MemoryKind, MemoryMapXml, MemoryRegion};
    ///
    /// fn memory_map_xml(xml: &mut XmlRequest<'_>) -> Result<(), ()> {
    ///     MemoryMapXml::new(xml.without_cache())
    ///         .region(MemoryRegion { start: 0, length: 0x4000, kind: MemoryKind::Ram })
    ///         .finish();
    ///     Ok(())
    /// }
    /// ```
    pub fn without_cache(&mut self) -> &mut XmlWriter<'a> {
        &mut self.writer
    }

    /// Serve an XML document from an [`XmlCache`], generating it only on a
    /// cache miss or after [`XmlCache::invalidate`].
    ///
    /// - Returns `Ok(None)` on a cache hit (the requested chunk has already
    ///   been written, so your handler can immediately return `Ok(())`).
    /// - Returns `Ok(Some(writer))` on a cache miss: write the complete
    ///   document to `writer` using a typed XML builder, then call
    ///   [`CachedXmlWriter::finish`] to commit it to the cache.
    ///
    /// Keep in mind:
    ///
    /// - **Buffer sizing:** fixed-size buffers (`[u8; N]`, `&mut [u8]`) must be
    ///   large enough to hold the entire document — leave headroom if the
    ///   document can grow (e.g: as additional shared libraries are loaded).
    ///   Growable storage like `Vec<u8>` resizes automatically.
    /// - **Invalidation:** call [`XmlCache::invalidate`] whenever the
    ///   underlying state changes, even when no debugger is connected.
    ///
    /// # Errors
    ///
    /// The error type depends on the cache's [`XmlStorage`]:
    ///
    /// - Growable storage (`Vec<u8>`) uses [`core::convert::Infallible`], which
    ///   converts into [`TargetError`](crate::target::TargetError) via `?`
    ///   automatically.
    /// - Fixed-size storage (`[u8; N]`, `&mut [u8]`) returns
    ///   [`XmlCacheTooSmall`] if the rendered document overflows the buffer.
    ///   Propagating it with `?` turns it into a [fatal `TargetError`], ending
    ///   the session (requiring `Target::Error: From<XmlCacheTooSmall>`, which
    ///   is already implemented for `&'static str` and wrappers like `Box<dyn
    ///   Error>`).
    ///
    /// [fatal `TargetError`]: crate::target::TargetError::Fatal
    ///
    /// # Example
    ///
    /// ```
    /// use gdbstub::common::xml::{XmlCache, XmlRequest};
    /// use gdbstub::target::TargetError;
    /// use gdbstub::target::ext::memory_map::{MemoryKind, MemoryMapXml, MemoryRegion};
    ///
    /// type Error = &'static str;
    ///
    /// struct MyTarget {
    ///     ram: Vec<(u64, u64)>,
    ///     memory_map: XmlCache<[u8; 1024]>, // initialized via `XmlCache::new([0; 1024])`
    /// }
    ///
    /// impl MyTarget {
    ///     fn memory_map_xml(&mut self, xml: &mut XmlRequest<'_>) -> Result<(), TargetError<Error>> {
    ///         let Some(mut xml) = xml.with_cache(&mut self.memory_map)? else {
    ///             return Ok(());
    ///         };
    ///         let mut map = MemoryMapXml::new(&mut xml);
    ///         for &(start, length) in &self.ram {
    ///             map = map.region(MemoryRegion { start, length, kind: MemoryKind::Ram });
    ///         }
    ///         map.finish();
    ///         xml.finish();
    ///         Ok(())
    ///     }
    ///
    ///     fn add_ram(&mut self, start: u64, length: u64) {
    ///         self.ram.push((start, length));
    ///         self.memory_map.invalidate();
    ///     }
    /// }
    /// ```
    pub fn with_cache<'b, S: XmlStorage>(
        &'b mut self,
        cache: &'b mut XmlCache<S>,
    ) -> Result<Option<CachedXmlWriter<'b>>, S::Error> {
        let window = &mut self.writer.window;
        let XmlCache { storage, state } = cache;
        let is_first = window.is_first();
        // Only regenerate at offset 0 so an in-progress multi-chunk read
        // finishes from the previous snapshot instead of splicing two versions.
        if state.stored
            && (state.valid || !is_first)
            && let Some(data) = storage.buf().get(..state.len)
        {
            window.write(data);
            return Ok(None);
        }
        state.stored = false;
        state.valid = false;

        if !is_first {
            storage.grow(state.len)?;
        } else if storage.grow(window.size().max(state.len)).is_err() {
            // The previous length is only a hint (the new document may be
            // shorter); we only need at least 1 byte to start measuring.
            storage.grow(1)?;
        }
        let space = storage.buf();

        // Fall back to uncached streaming if the storage can't fit the document
        // despite `grow` returning `Ok` (e.g: `Vec` on OOM), or if a debugger
        // started reading at a non-zero offset with an unpopulated cache.
        let use_storage = if is_first {
            !space.is_empty()
        } else {
            state.len != 0 && state.len <= space.len()
        };
        if use_storage {
            // Cap the packet window to what fits in `space`. If the document
            // overflows `space`, the debugger will request the next chunk and
            // we'll know the exact size needed to grow/error then.
            window.end_at(window.total() + space.len());
        }

        let (packet, total) = window.reborrow();
        let (window, packet) = if use_storage {
            (Window::new(0, space.len(), space), Some(packet))
        } else {
            (packet, None)
        };
        Ok(Some(CachedXmlWriter {
            xml: XmlWriter { window },
            packet,
            total,
            state,
        }))
    }
}

/// Opaque handle for streaming an XML document without heap allocation.
///
/// Obtain one via [`XmlRequest::without_cache`] and pass it to a
/// format-specific XML builder (such as [`MemoryMapXml`], [`LibrariesXml`], or
/// [`LibrariesSvr4Xml`]).
///
/// [`MemoryMapXml`]: crate::target::ext::memory_map::MemoryMapXml
/// [`LibrariesXml`]: crate::target::ext::libraries::LibrariesXml
/// [`LibrariesSvr4Xml`]: crate::target::ext::libraries::LibrariesSvr4Xml
pub struct XmlWriter<'a> {
    window: Window<'a>,
}

impl XmlWriter<'_> {
    /// Write raw XML markup directly.
    pub(crate) fn raw(&mut self, xml: &str) -> &mut Self {
        self.window.write(xml.as_bytes());
        self
    }

    /// Write XML-escaped text (safe inside elements and quoted attributes).
    pub(crate) fn text(&mut self, text: &str) -> &mut Self {
        for &b in text.as_bytes() {
            match b {
                b'&' => self.raw("&amp;"),
                b'<' => self.raw("&lt;"),
                b'>' => self.raw("&gt;"),
                b'"' => self.raw("&quot;"),
                b'\'' => self.raw("&apos;"),
                _ => {
                    self.window.write(&[b]);
                    continue;
                }
            };
        }
        self
    }

    /// Write a `0x`-prefixed lowercase hexadecimal number.
    pub(crate) fn hex(&mut self, mut num: u64) -> &mut Self {
        self.raw("0x");
        let mut started = false;
        for i in 0..16 {
            // rotate the next nibble into the low 4 bits
            num = num.rotate_left(4);
            let digit = num as u8 & 0xf;
            started |= digit != 0 || i == 15;
            if started {
                self.window.write(&[match digit {
                    0..=9 => b'0' + digit,
                    _ => b'a' + digit - 10,
                }]);
            }
        }
        self
    }
}

/// Opaque handle for populating an [`XmlCache`], returned by
/// [`XmlRequest::with_cache`].
///
/// Pass this to a format-specific XML builder (just like [`XmlWriter`]), then
/// call [`finish`](Self::finish) once the document is complete — nothing is
/// cached or sent until `finish` is called.
pub struct CachedXmlWriter<'a> {
    // writes into cache storage, or directly to the packet window on fallback
    xml: XmlWriter<'a>,
    // present only when `xml` is writing into cache storage
    packet: Option<Window<'a>>,
    // original `XmlWriter`'s total byte count
    total: &'a mut usize,
    state: &'a mut XmlCacheState,
}

impl CachedXmlWriter<'_> {
    /// Commit the completed document to the cache and send the requested chunk
    /// to the debugger.
    ///
    /// If your handler returns early with an error before calling `finish`, the
    /// incomplete output is discarded rather than cached.
    pub fn finish(self) {
        let CachedXmlWriter {
            xml,
            packet,
            total,
            state,
        } = self;
        let len = xml.window.total();
        state.len = len;
        state.valid = true;

        let Some(mut packet) = packet else {
            *total = len;
            return;
        };
        let (data, more) = xml.window.finish();
        state.stored = !more;
        packet.write(data);
        *total = packet.total();
        if packet.is_reached() {
            // account for trailing bytes that overflowed cache storage
            *total += len - data.len();
        }
    }
}

impl<'a> AsMut<XmlWriter<'a>> for XmlWriter<'a> {
    fn as_mut(&mut self) -> &mut XmlWriter<'a> {
        self
    }
}

impl<'a> AsMut<XmlWriter<'a>> for CachedXmlWriter<'a> {
    fn as_mut(&mut self) -> &mut XmlWriter<'a> {
        &mut self.xml
    }
}

/// Cache storing a rendered XML document across debugger requests. See
/// [`XmlRequest::with_cache`].
///
/// Backed by any [`XmlStorage`] implementation: fixed-size buffers (`[u8; N]`,
/// `&mut [u8]`), growable `Vec<u8>` (with the `alloc` feature), or a custom
/// buffer type.
///
/// Each cached XML document requires its own `XmlCache` instance.
#[derive(Debug, Clone, Default)]
pub struct XmlCache<S> {
    storage: S,
    state: XmlCacheState,
}

#[derive(Debug, Clone, Default)]
struct XmlCacheState {
    // whether `storage` holds the complete document
    stored: bool,
    // whether the cached document can be reused on the next offset-0 request
    valid: bool,
    // byte length of the last generated document (0 if unknown)
    len: usize,
}

impl<S: XmlStorage> XmlCache<S> {
    /// Create a new, empty cache backed by `storage`.
    pub const fn new(storage: S) -> Self {
        let state = XmlCacheState {
            stored: false,
            valid: false,
            len: 0,
        };
        XmlCache { storage, state }
    }

    /// Mark the cached document as stale so it will be regenerated on the next
    /// debugger query.
    ///
    /// If the debugger is partway through reading the previous snapshot, that
    /// transfer will still finish cleanly from the old buffer before
    /// regenerating. This makes it safe to call `invalidate` at any time —
    /// including conditionally right before [`XmlRequest::with_cache`]:
    ///
    /// ```
    /// # use gdbstub::common::xml::{XmlCache, XmlRequest};
    /// # struct MyTarget { version: u32, cached_version: u32, cache: XmlCache<[u8; 1024]> }
    /// # impl MyTarget {
    /// # fn read_version(&self) -> u32 { self.version }
    /// # fn example(&mut self, xml: &mut XmlRequest<'_>) -> Result<(), &'static str> {
    /// let version = self.read_version();
    /// if version != self.cached_version {
    ///     self.cached_version = version;
    ///     self.cache.invalidate();
    /// }
    /// let Some(mut xml) = xml.with_cache(&mut self.cache)? else {
    ///     return Ok(());
    /// };
    /// # xml.finish();
    /// # Ok(())
    /// # }
    /// # }
    /// ```
    ///
    /// Calling `invalidate` unconditionally before `with_cache` regenerates the
    /// document once per full debugger query (rather than once per packet
    /// chunk).
    ///
    /// _Note:_ Invalidation does not notify the debugger to re-fetch the
    /// document (e.g: GDB only reads the memory map once on connect).
    pub fn invalidate(&mut self) {
        self.state.valid = false;
    }
}

/// Error returned by [`XmlRequest::with_cache`] when a rendered XML document
/// exceeds fixed-size [`XmlCache`] storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlCacheTooSmall {
    needed: usize,
}

impl XmlCacheTooSmall {
    /// Create an error reporting that `needed` bytes of storage are required.
    ///
    /// Primarily useful when implementing custom [`XmlStorage`] types.
    pub const fn new(needed: usize) -> Self {
        XmlCacheTooSmall { needed }
    }

    /// Minimum buffer size required to cache the document, in bytes.
    ///
    /// Returns `1` if the storage buffer was zero-length (since the full
    /// document size could not be measured).
    pub fn needed(&self) -> usize {
        self.needed
    }
}

impl core::fmt::Display for XmlCacheTooSmall {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "`XmlCache` is too small for its document (needs at least {} bytes); use a larger buffer, a growable buffer like `Vec<u8>`, or `XmlRequest::without_cache`",
            self.needed
        )
    }
}

impl core::error::Error for XmlCacheTooSmall {}

/// Convenience conversion for targets using `&'static str` as `Target::Error`
/// (omits the exact [`needed`](XmlCacheTooSmall::needed) byte count).
impl From<XmlCacheTooSmall> for &'static str {
    fn from(_: XmlCacheTooSmall) -> Self {
        "`XmlCache` is too small for its document; use a larger buffer, a growable buffer like `Vec<u8>`, or `XmlRequest::without_cache`"
    }
}

/// Backing buffer trait for [`XmlCache`].
///
/// Built-in implementations exist for `[u8]`, `[u8; N]`, `&mut S`, and
/// `Vec<u8>` (with the `alloc` feature). Implement this trait to back an
/// `XmlCache` with a custom buffer type:
///
/// ```
/// use gdbstub::common::xml::{XmlCache, XmlCacheTooSmall, XmlStorage};
///
/// struct Page(Box<[u8; 4096]>);
///
/// impl XmlStorage for Page {
///     type Error = XmlCacheTooSmall;
///
///     fn buf(&mut self) -> &mut [u8] {
///         &mut self.0[..]
///     }
///
///     fn grow(&mut self, len: usize) -> Result<(), XmlCacheTooSmall> {
///         // fixed-size page: delegate to `[u8; 4096]`'s size check
///         self.0.grow(len)
///     }
/// }
///
/// let cache = XmlCache::new(Page(Box::new([0; 4096])));
/// ```
pub trait XmlStorage {
    /// Error returned by [`XmlRequest::with_cache`] if the storage cannot fit
    /// the document.
    ///
    /// Typically [`XmlCacheTooSmall`] for fixed-size storage, or [`Infallible`]
    /// for growable storage — both convert into
    /// [`TargetError`](crate::target::TargetError) via `?`.
    ///
    /// [`Infallible`]: core::convert::Infallible
    type Error;

    /// Return the full backing byte slice.
    ///
    /// Previously written bytes must be preserved across calls until
    /// [`grow`](Self::grow) is called.
    fn buf(&mut self) -> &mut [u8];

    /// Ensure the backing buffer can hold at least `len` bytes.
    ///
    /// Returning `Ok(())` without actually providing `len` bytes causes
    /// `gdbstub` to fall back to uncached streaming (used e.g. by `Vec<u8>` if
    /// allocation fails).
    fn grow(&mut self, len: usize) -> Result<(), Self::Error>;
}

impl XmlStorage for [u8] {
    type Error = XmlCacheTooSmall;

    fn buf(&mut self) -> &mut [u8] {
        self
    }

    fn grow(&mut self, len: usize) -> Result<(), XmlCacheTooSmall> {
        if len <= self.len() {
            Ok(())
        } else {
            Err(XmlCacheTooSmall::new(len))
        }
    }
}

impl<const N: usize> XmlStorage for [u8; N] {
    type Error = XmlCacheTooSmall;

    fn buf(&mut self) -> &mut [u8] {
        self
    }

    fn grow(&mut self, len: usize) -> Result<(), XmlCacheTooSmall> {
        self.as_mut_slice().grow(len)
    }
}

impl<S: XmlStorage + ?Sized> XmlStorage for &mut S {
    type Error = S::Error;

    fn buf(&mut self) -> &mut [u8] {
        (**self).buf()
    }

    fn grow(&mut self, len: usize) -> Result<(), S::Error> {
        (**self).grow(len)
    }
}

#[cfg(feature = "alloc")]
impl XmlStorage for alloc::vec::Vec<u8> {
    type Error = core::convert::Infallible;

    fn buf(&mut self) -> &mut [u8] {
        self
    }

    fn grow(&mut self, len: usize) -> Result<(), core::convert::Infallible> {
        // Fall back to uncached streaming on OOM instead of aborting.
        if self.try_reserve(len.saturating_sub(self.len())).is_ok() {
            // expose the full allocated capacity to the cache
            self.resize(self.capacity(), 0);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alloc::string::String;
    use alloc::vec;
    use core::convert::Infallible;
    use core::fmt::Debug;

    /// Reassemble a document by requesting `length` bytes per `qXfer` chunk,
    /// mirroring a real debugger.
    fn try_read<E>(
        length: usize,
        mut doc: impl FnMut(&mut XmlRequest<'_>) -> Result<(), E>,
    ) -> Result<String, E> {
        let mut out = vec![];
        loop {
            // oversize buffer to mimic a real packet buffer
            let mut buf = vec![0xff; length + 10];
            let window = Window::new(out.len(), length, &mut buf);
            let mut xml = XmlRequest::new(window);
            doc(&mut xml)?;
            let (data, more) = xml.into_window().finish();
            assert!(data.len() <= length);
            // ensure forward progress
            assert!(!data.is_empty() || !more);
            out.extend_from_slice(data);
            if !more {
                return Ok(String::from_utf8(out).unwrap());
            }
        }
    }

    fn read(length: usize, mut doc: impl FnMut(&mut XmlRequest<'_>)) -> String {
        let doc = |xml: &mut XmlRequest<'_>| {
            doc(xml);
            Ok(())
        };
        let Ok(out) = try_read::<Infallible>(length, doc);
        out
    }

    /// Assert that `doc` renders to `expected` across every chunk size.
    pub(crate) fn check(doc: impl Fn(&mut XmlWriter<'_>), expected: &str) {
        for length in 1..expected.len() + 2 {
            let out = read(length, |xml| doc(xml.without_cache()));
            assert_eq!(out, expected, "{length} bytes at a time");
        }
    }

    #[test]
    fn text() {
        check(
            |xml| _ = xml.text(r#"<"R&D"> 'n' é"#),
            "&lt;&quot;R&amp;D&quot;&gt; &apos;n&apos; é",
        );
    }

    #[test]
    fn hex() {
        for num in [0, 1, 0xf, 0x10, 0xa0b0, u32::MAX.into(), 1 << 32, u64::MAX] {
            check(|xml| _ = xml.hex(num), &alloc::format!("{num:#x}"));
        }
    }

    /// Read a 10-byte document twice in `length`-byte chunks, returning how
    /// many times the generator ran for each pass.
    fn read_cached(
        length: usize,
        storage: impl XmlStorage<Error: Debug>,
        invalidate: bool,
    ) -> [usize; 2] {
        let mut cache = XmlCache::new(storage);
        [(); 2].map(|_| {
            let mut count = 0;
            let out = read(length, |xml| {
                if invalidate {
                    cache.invalidate();
                }
                if let Some(mut xml) = xml.with_cache(&mut cache).unwrap() {
                    count += 1;
                    xml.as_mut().raw("012").raw("3456789");
                    xml.finish();
                }
            });
            assert_eq!(out, "0123456789");
            count
        })
    }

    #[test]
    fn cache() {
        // includes chunk sizes larger than the backing storage
        for length in [1, 2, 3, 4, 5, 9, 10, 11, 100] {
            for (invalidate, count) in [(false, [1, 0]), (true, [1, 1])] {
                assert_eq!(read_cached(length, [0; 20], invalidate), count);
                assert_eq!(read_cached(length, [0; 10], invalidate), count);
                assert_eq!(read_cached(length, &mut [0; 10][..], invalidate), count);
            }
        }
    }

    #[test]
    fn cache_too_small() {
        for length in [1, 2, 3, 4, 5, 9, 10, 11, 100] {
            for size in 0..10 {
                let mut storage = [0; 10];
                let mut cache = XmlCache::new(&mut storage[..size]);
                let mut read = |doc| {
                    try_read(length, |xml| {
                        if let Some(mut xml) = xml.with_cache(&mut cache)? {
                            xml.as_mut().raw(doc);
                            xml.finish();
                        }
                        Ok(())
                    })
                };
                // must fail for every chunk size instead of truncating the doc
                let needed = if size == 0 { 1 } else { 10 };
                let error = Err(XmlCacheTooSmall { needed });
                assert_eq!(read("0123456789"), error);
                assert_eq!(read("0123456789"), error);
                // a shorter document on a later request should still succeed
                if size != 0 {
                    let doc = &"abcdefghi"[..size];
                    assert_eq!(read(doc).as_deref(), Ok(doc));
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "alloc")]
    fn cache_vec() {
        for length in [1, 2, 3, 4, 5, 9, 10, 11, 100] {
            for (invalidate, second) in [(false, 0), (true, 1)] {
                let vec = Vec::with_capacity(10);
                assert_eq!(read_cached(length, vec, invalidate), [1, second]);
                // empty Vec needs an initial pass to discover the document size
                let count = read_cached(length, vec![], invalidate);
                assert!(count[0] <= 2);
                assert_eq!(count[1], second);
            }
        }
        assert_eq!(read_cached(1, vec![], false), [2, 0]);
        assert_eq!(read_cached(10, vec![], false), [1, 0]);
    }

    /// Storage may return `Ok(())` from `grow` without actually growing (e.g:
    /// `Vec<u8>` on OOM), in which case caching gracefully falls back to
    /// uncached streaming.
    #[test]
    fn cache_storage_does_not_grow() {
        struct Stuck<const N: usize>([u8; N]);
        impl<const N: usize> XmlStorage for Stuck<N> {
            type Error = Infallible;

            fn buf(&mut self) -> &mut [u8] {
                &mut self.0
            }

            fn grow(&mut self, _len: usize) -> Result<(), Infallible> {
                Ok(())
            }
        }
        assert_eq!(read_cached(5, Stuck([0; 5]), false), [2, 2]);
        assert_eq!(read_cached(4, Stuck([0; 5]), false), [3, 3]);
        assert_eq!(read_cached(100, Stuck([0; 5]), false), [2, 2]);
        assert_eq!(read_cached(5, Stuck([0; 0]), false), [2, 2]);
    }
}
