use crate::conn::Connection;
use crate::conn::ConnectionExt;
use std::io;
use std::os::unix::net::UnixStream;

// TODO: Remove PeekExt once rust-lang/rust#76923 is stabilized
trait PeekExt {
    fn peek(&self, buf: &mut [u8]) -> io::Result<usize>;
}

impl PeekExt for UnixStream {
    fn peek(&self, buf: &mut [u8]) -> io::Result<usize> {
        use std::net::TcpStream;
        use std::os::fd::AsFd;

        // HACK: unlike `UnixStream::peek`, `TcpStream::peek` is stable and
        // simply calls `recv(.., MSG_PEEK)`, which works on any socket.
        //
        // Duplicate the fd first because `TcpStream` closes it on drop.
        TcpStream::from(self.as_fd().try_clone_to_owned()?).peek(buf)
    }
}

impl Connection for UnixStream {
    type Error = std::io::Error;

    fn write(&mut self, byte: u8) -> Result<(), Self::Error> {
        use std::io::Write;

        Write::write_all(self, &[byte])
    }

    fn write_all(&mut self, buf: &[u8]) -> Result<(), Self::Error> {
        use std::io::Write;

        Write::write_all(self, buf)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        use std::io::Write;

        Write::flush(self)
    }
}

impl ConnectionExt for UnixStream {
    fn read(&mut self) -> Result<u8, Self::Error> {
        use std::io::Read;

        self.set_nonblocking(false)?;

        let mut buf = [0u8];
        match Read::read_exact(self, &mut buf) {
            Ok(_) => Ok(buf[0]),
            Err(e) => Err(e),
        }
    }

    fn peek(&mut self) -> Result<Option<u8>, Self::Error> {
        self.set_nonblocking(true)?;

        let mut buf = [0u8];
        match PeekExt::peek(self, &mut buf) {
            Ok(_) => Ok(Some(buf[0])),
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}
