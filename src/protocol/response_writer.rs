use crate::conn::Connection;
use crate::internal::BeBytes;
use crate::protocol::SpecificIdKind;
use crate::protocol::SpecificThreadId;
use crate::util::window::Window;
#[cfg(feature = "trace-pkt")]
use alloc::string::String;
#[cfg(feature = "trace-pkt")]
use alloc::vec::Vec;
use num_traits::CheckedRem;
use num_traits::PrimInt;
use num_traits::identities::one;

/// Newtype around a Connection error. Having a newtype allows implementing a
/// `From<ResponseWriterError<C>> for crate::Error<T, C>`, which greatly
/// simplifies some of the error handling in the main gdbstub.
#[derive(Debug, Clone)]
pub struct Error<C>(pub C);

#[derive(Copy, Clone, Default)]
#[repr(transparent)]
struct ResponseWriterStatus(u8);

bitflags::bitflags! {
    impl ResponseWriterStatus: u8 {
        const STARTED = 1 << 0;
        const USE_RLE = 1 << 1;
    }
}

impl<E> ResponseWriterState<E> {
    fn enable_rle(&mut self) {
        self.status.insert(ResponseWriterStatus::USE_RLE);
    }

    fn start(&mut self) {
        self.status.insert(ResponseWriterStatus::STARTED);
    }

    fn rle_enabled(&self) -> bool {
        self.status.contains(ResponseWriterStatus::USE_RLE)
    }

    fn started(&self) -> bool {
        self.status.contains(ResponseWriterStatus::STARTED)
    }
}

struct ResponseWriterState<E> {
    // first connection write error encountered, if any
    error: Option<E>,

    status: ResponseWriterStatus,
    checksum: u8,

    rle_char: u8,
    rle_repeat: u8,

    // buffer to log outgoing packets. only allocates if logging is enabled.
    #[cfg(feature = "trace-pkt")]
    msg: Vec<u8>,
}

// manual impl to avoid an unnecessary `E: Default` bound
impl<E> Default for ResponseWriterState<E> {
    fn default() -> Self {
        ResponseWriterState {
            error: None,
            status: ResponseWriterStatus::default(),
            checksum: 0,
            rle_char: 0,
            rle_repeat: 0,
            #[cfg(feature = "trace-pkt")]
            msg: Vec::new(),
        }
    }
}

/// A wrapper around [`Connection`] that computes the single-byte checksum of
/// outgoing packets (and optionally applies RLE compression).
///
/// Write methods are infallible and latch the first connection error
/// internally, ignoring subsequent writes until [`flush`](Self::flush) returns
/// it. Deferring error reporting avoids emitting early-return branches after
/// every individual write call across all packet handlers, saving significant
/// code size.
pub struct ResponseWriter<'a, C: Connection> {
    state: ResponseWriterState<C::Error>,
    inner: &'a mut C,
}

impl<'a, C: Connection + 'a> ResponseWriter<'a, C> {
    /// Creates a new ResponseWriter
    pub fn new(inner: &'a mut C, rle_enabled: bool) -> Self {
        let mut state = ResponseWriterState::default();
        if rle_enabled {
            state.enable_rle();
        }
        Self { inner, state }
    }

    /// Consumes self, writing out the trailing `#` and checksum, and flushes
    /// the underlying connection.
    ///
    /// Returns the first connection error encountered during writing (or
    /// flushing), if any.
    pub fn flush(mut self) -> Result<(), Error<C::Error>> {
        // don't include the '#' in checksum calculation
        let checksum = if self.state.rle_enabled() {
            self.write(b'#');
            // (note: even though `self.write` was called, the the '#' char
            // hasn't been added to the checksum, and is just sitting in the RLE
            // buffer)
            self.state.checksum
        } else {
            let checksum = self.state.checksum;
            self.write(b'#');
            checksum
        };

        self.write_hex(checksum);

        // HACK: "write" a dummy char to force an RLE flush
        if self.state.rle_enabled() {
            self.write(0);
        }

        #[cfg(feature = "trace-pkt")]
        trace!("--> ${}", String::from_utf8_lossy(&self.state.msg));

        match self.state.error {
            Some(e) => Err(Error(e)),
            None => self.inner.flush().map_err(Error),
        }
    }

    /// Get a mutable reference to the underlying connection.
    pub fn as_conn(&mut self) -> &mut C {
        self.inner
    }

    fn inner_write(&mut self, byte: u8) {
        if self.state.error.is_some() {
            return;
        }

        #[cfg(feature = "trace-pkt")]
        if log_enabled!(log::Level::Trace) {
            if self.state.rle_enabled() {
                match self.state.msg.as_slice() {
                    [.., c, b'*'] => {
                        let c = *c;
                        self.state.msg.pop();
                        for _ in 0..(byte - 29) {
                            self.state.msg.push(c);
                        }
                    }
                    _ => self.state.msg.push(byte),
                }
            } else {
                self.state.msg.push(byte)
            }
        }

        if !self.state.started() {
            self.state.start();
            if let Err(e) = self.inner.write(b'$') {
                self.state.error = Some(e);
                return;
            }
        }

        self.state.checksum = self.state.checksum.wrapping_add(byte);
        if let Err(e) = self.inner.write(byte) {
            self.state.error = Some(e);
        }
    }

    fn write(&mut self, byte: u8) {
        if !self.state.rle_enabled() {
            return self.inner_write(byte);
        }

        const ASCII_FIRST_PRINT: u8 = b' ';
        const ASCII_LAST_PRINT: u8 = b'~';

        // handle RLE
        let rle_printable =
            (ASCII_FIRST_PRINT - 4 + (self.state.rle_repeat + 1)) <= ASCII_LAST_PRINT;
        if byte == self.state.rle_char && rle_printable {
            self.state.rle_repeat += 1;
            return;
        }

        loop {
            match self.state.rle_repeat {
                0 => {} // happens once, after the first char is written
                // RLE doesn't win, just output the byte
                1 | 2 | 3 => {
                    for _ in 0..self.state.rle_repeat {
                        self.inner_write(self.state.rle_char)
                    }
                }
                // RLE would output an invalid char ('#' or '$')
                7 | 8 => {
                    self.inner_write(self.state.rle_char);
                    self.state.rle_repeat -= 1;
                    continue;
                }
                // RLE wins for repetitions >4
                _ => {
                    self.inner_write(self.state.rle_char);
                    self.inner_write(b'*');
                    self.inner_write(ASCII_FIRST_PRINT - 4 + self.state.rle_repeat);
                }
            }

            self.state.rle_char = byte;
            self.state.rle_repeat = 1;

            break;
        }
    }

    /// Write an entire string over the connection.
    pub fn write_str(&mut self, s: &str) {
        self.write_bytes(s.as_bytes());
    }

    /// Write raw bytes without escaping (caller must ensure they contain no
    /// protocol-reserved characters).
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for b in bytes.iter() {
            self.write(*b);
        }
    }

    /// Write a single byte as a hex string (two ascii chars)
    pub fn write_hex(&mut self, byte: u8) {
        for &digit in [(byte & 0xf0) >> 4, byte & 0x0f].iter() {
            let c = match digit {
                0..=9 => b'0' + digit,
                10..=15 => b'a' + digit - 10,
                // This match arm is unreachable, but the compiler isn't smart
                // enough to optimize out the branch. As such, using
                // `unreachable!` here would introduce panicking code to
                // `gdbstub`.
                //
                // In this case, it'd be totally reasonable to use
                // `unsafe { core::hint::unreachable_unchecked() }`, but i'll be
                // honest, using some spooky unsafe compiler hints just to eek
                // out a smidge more performance here just isn't worth the
                // cognitive overhead.
                //
                // Moreover, I've played around with this code in godbolt.org,
                // and it turns out that leaving this match arm as `=> digit`
                // ends up generating the _exact same code_ as using
                // `unreachable_unchecked` (at least on x86_64 targets compiled
                // using the latest Rust compiler). YMMV on other platforms.
                _ => digit,
            };
            self.write(c);
        }
    }

    /// Write a byte-buffer as a hex string (i.e: two ascii chars / byte).
    pub fn write_hex_buf(&mut self, data: &[u8]) {
        for b in data.iter() {
            self.write_hex(*b);
        }
    }

    /// Write data using the binary protocol.
    pub fn write_binary(&mut self, data: &[u8]) {
        for &b in data.iter() {
            match b {
                b'#' | b'$' | b'}' | b'*' => {
                    self.write(b'}');
                    self.write(b ^ 0x20)
                }
                _ => self.write(b),
            }
        }
    }

    /// Write a `qXfer` response from a completed [`Window`]. i.e: `m<data>` if
    /// more data remains, `l<data>` for the final chunk.
    // Out-of-line to avoid duplicating response framing across every `qXfer` handler.
    #[inline(never)]
    pub fn write_window(&mut self, window: Window<'_>) {
        let (data, more) = window.finish();
        // Send `l` directly on the final chunk so GDB doesn't have to issue an
        // extra trailing `qXfer` request just to discover EOF.
        // (picking between two `&str`s would keep `write_str`'s loop around)
        self.write(if more { b'm' } else { b'l' });
        self.write_binary(data);
    }

    /// Write a `vFile` data reply (`F<len>;<binary-data>`).
    pub fn write_host_io_data(&mut self, data: &[u8]) {
        self.write_str("F");
        self.write_num(data.len());
        self.write_str(";");
        self.write_binary(data);
    }

    /// Write a number as a big-endian hex string using the most compact
    /// representation possible (i.e: trimming leading zeros).
    pub fn write_num<D: BeBytes + PrimInt>(&mut self, digit: D) {
        // fast-path single-byte values (e.g: signals, errno codes) straight to
        // `write_hex` to avoid monomorphizing the zero-trimming loop for `u8`.
        if let (1, Some(byte)) = (size_of::<D>(), digit.to_u8()) {
            return self.write_hex(byte);
        }

        if digit.is_zero() {
            return self.write_hex(0);
        }

        let mut buf = [0; 16];
        // infallible (unless digit is a >128 bit number)
        let len = digit.to_be_bytes(&mut buf).unwrap();
        let buf = &buf[..len];
        for b in buf.iter().copied().skip_while(|&b| b == 0) {
            self.write_hex(b)
        }
    }

    /// Write a number as a decimal string, converting every digit to an ascii
    /// char.
    pub fn write_dec<D: PrimInt + CheckedRem>(&mut self, mut digit: D) {
        if digit.is_zero() {
            return self.write(b'0');
        }

        let one: D = one();
        let ten = (one << 3) + (one << 1);
        let mut d = digit;
        let mut pow_10 = one;
        // Get the number of digits in digit
        while d >= ten {
            d = d / ten;
            pow_10 = pow_10 * ten;
        }

        // Write every digit from left to right as an ascii char
        while !pow_10.is_zero() {
            let mut byte = 0;
            // We have a single digit here which uses up to 4 bit
            for i in 0..4 {
                if !((digit / pow_10) & (one << i)).is_zero() {
                    byte += 1 << i;
                }
            }
            self.write(b'0' + byte);
            digit = digit % pow_10;
            pow_10 = pow_10 / ten;
        }
    }

    #[inline]
    fn write_specific_id_kind(&mut self, tid: SpecificIdKind) {
        match tid {
            SpecificIdKind::All => self.write_str("-1"),
            SpecificIdKind::WithId(id) => self.write_num(id.get()),
        };
    }

    pub fn write_specific_thread_id(&mut self, tid: SpecificThreadId) {
        if let Some(pid) = tid.pid {
            self.write_str("p");
            self.write_specific_id_kind(pid);
            self.write_str(".");
        }
        self.write_specific_id_kind(tid.tid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// A mock connection that captures all written bytes
    struct MockConnection {
        data: Vec<u8>,
    }

    impl MockConnection {
        fn new() -> Self {
            Self { data: Vec::new() }
        }
    }

    impl Connection for MockConnection {
        type Error = ();

        fn write(&mut self, byte: u8) -> Result<(), Self::Error> {
            self.data.push(byte);
            Ok(())
        }

        fn write_all(&mut self, buf: &[u8]) -> Result<(), Self::Error> {
            self.data.extend_from_slice(buf);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    /// Check that packet body (between '$' and '#') contains no '$' or '#'.
    fn assert_no_special_chars_in_body(data: &[u8]) {
        let hash_pos = data.iter().rposition(|&b| b == b'#').unwrap();
        for &byte in &data[1..hash_pos] {
            assert!(
                byte != b'$' && byte != b'#',
                "found {:?} in packet body",
                byte as char
            );
        }
    }

    /// RLE must not produce '#' in packet body.
    #[test]
    fn rle_avoids_hash() {
        let mut conn = MockConnection::new();
        let mut writer = ResponseWriter::new(&mut conn, true);
        writer.write_str("0000000");
        writer.flush().unwrap();
        assert_no_special_chars_in_body(&conn.data);
    }

    /// RLE must not produce '$' in packet body.
    #[test]
    fn rle_avoids_dollar() {
        let mut conn = MockConnection::new();
        let mut writer = ResponseWriter::new(&mut conn, true);
        writer.write_str("00000000");
        writer.flush().unwrap();
        assert_no_special_chars_in_body(&conn.data);
    }
}
