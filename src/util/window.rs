/// Fixed-size sliding window over a byte stream written from start to end.
///
/// Captures only the byte range `[offset..offset + buf.len()]` while tracking
/// total stream length, allowing `qXfer` responses to be generated on the fly
/// without buffering the entire payload in memory.
#[derive(Debug)]
pub struct Window<'a> {
    offset: usize,
    // sliced down to the exact requested window length
    buf: &'a mut [u8],
    // total bytes written to the stream so far (including outside the window)
    total: usize,
}

impl<'a> Window<'a> {
    /// Create a window starting at `offset`, capped to `length.min(buf.len())`.
    pub fn new(offset: usize, length: usize, buf: &'a mut [u8]) -> Self {
        let length = length.min(buf.len());
        Window {
            offset,
            buf: buf.get_mut(..length).unwrap_or_default(),
            total: 0,
        }
    }

    /// Append bytes to the stream, retaining whichever portion falls within the
    /// window.
    // Out-of-line: XML builders call this heavily, and inlining it adds several KB.
    // As there's only a single copy, going byte-by-byte is smaller than working
    // out which part of `data` overlaps the window.
    #[inline(never)]
    pub fn write(&mut self, data: &[u8]) {
        for &b in data {
            // Wraps to an out-of-bounds index ahead of the window. (Offsets
            // close to `usize::MAX` can wrap back in bounds, but `finish`
            // ignores those bytes)
            if let Some(dst) = self.buf.get_mut(self.total.wrapping_sub(self.offset)) {
                *dst = b;
            }
            self.total += 1;
        }
    }

    /// Returns `true` if the window begins at offset 0.
    pub fn is_first(&self) -> bool {
        self.offset == 0
    }

    /// Clamp the window so it ends no later than `end`; any remaining bytes
    /// will be requested in a subsequent `qXfer` chunk.
    pub fn end_at(&mut self, end: usize) {
        let size = end.saturating_sub(self.offset).min(self.buf.len());
        let buf = core::mem::take(&mut self.buf);
        self.buf = buf.get_mut(..size).unwrap_or_default();
    }

    /// Returns `true` if the stream has reached past `offset`.
    pub fn is_reached(&self) -> bool {
        self.total > self.offset
    }

    /// Maximum number of bytes that fit in this window.
    pub fn size(&self) -> usize {
        self.buf.len()
    }

    /// Total number of bytes written to the stream so far.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Reborrow the window buffer alongside a mutable reference to `total` (the
    /// caller is responsible for updating `*total` once done).
    pub fn reborrow(&mut self) -> (Window<'_>, &mut usize) {
        let window = Window {
            offset: self.offset,
            buf: self.buf,
            total: self.total,
        };
        (window, &mut self.total)
    }

    /// Consume the window, returning `(captured_slice, has_more_data)`.
    pub fn finish(self) -> (&'a [u8], bool) {
        match self.buf.get(..self.total.saturating_sub(self.offset)) {
            Some(data) => (data, false),
            None => (self.buf, true),
        }
    }

    /// Equivalent to `write(data)` followed by `finish()`, without copying.
    pub fn slice(self, data: &[u8]) -> (&[u8], bool) {
        let data = data.get(self.offset..).unwrap_or_default();
        match data.get(..self.buf.len()) {
            Some(window) => (window, window.len() != data.len()),
            None => (data, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(offset: usize, length: usize, buf: &mut [u8]) -> (&[u8], bool) {
        let mut window = Window::new(offset, length, buf);
        for data in ["ab", "", "cde", "f"] {
            window.write(data.as_bytes());
        }
        window.finish()
    }

    #[test]
    fn every_window() {
        let data = b"abcdef";
        for start in 0..=data.len() {
            for end in start..=data.len() + 2 {
                let expected = &data[start..end.min(data.len())];
                let more = end < data.len();
                // buffer larger than requested length (typical packet buffer)
                assert_eq!(read(start, end - start, &mut [0; 16]), (expected, more));
                // buffer smaller than requested length (clamped to buffer size)
                let mut buf = [0; 16];
                let buf = &mut buf[..end - start];
                assert_eq!(read(start, usize::MAX, buf), (expected, more));
            }
        }
    }

    #[test]
    fn past_the_end() {
        for offset in [7, usize::MAX] {
            assert_eq!(read(offset, usize::MAX, &mut [0; 16]), (&[][..], false));
        }
    }
}
