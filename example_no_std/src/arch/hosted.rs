use gdbstub::conn::Connection;

/// A TCP connection to the GDB client.
///
/// Never gets closed explicitly, as the process exits once it's done with it.
pub struct Conn {
    fd: i32,
}

/// Wait for a GDB client to connect to `localhost:9001`.
pub fn connect() -> Result<Conn, &'static str> {
    unsafe {
        let sock = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        if sock < 0 {
            return Err("could not create listen socket");
        }

        let on = 1i32;
        if libc::setsockopt(
            sock,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            (&raw const on).cast(),
            size_of_val(&on) as _,
        ) < 0
        {
            libc::close(sock);
            return Err("could not set SO_REUSEADDR");
        }

        let mut addr: libc::sockaddr_in = core::mem::zeroed();
        addr.sin_family = libc::AF_INET as _;
        addr.sin_port = 9001u16.to_be();
        addr.sin_addr.s_addr = libc::INADDR_LOOPBACK.to_be();
        if libc::bind(sock, (&raw const addr).cast(), size_of_val(&addr) as _) < 0 {
            libc::close(sock);
            return Err("could not bind socket");
        }

        if libc::listen(sock, 1) < 0 {
            libc::close(sock);
            return Err("could not open socket for listening");
        }

        let fd = libc::accept(sock, core::ptr::null_mut(), core::ptr::null_mut());
        // The listener is no longer needed once a client has connected.
        libc::close(sock);
        if fd < 0 {
            return Err("could not accept socket connection");
        }

        // responses are sent byte by byte, which is painfully slow otherwise
        if libc::setsockopt(
            fd,
            libc::IPPROTO_TCP,
            libc::TCP_NODELAY,
            (&raw const on).cast(),
            size_of_val(&on) as _,
        ) < 0
        {
            libc::close(fd);
            return Err("could not set TCP_NODELAY");
        }

        Ok(Conn { fd })
    }
}

impl Conn {
    pub fn read(&mut self) -> Result<u8, &'static str> {
        let mut b = 0u8;
        match unsafe { libc::read(self.fd, (&raw mut b).cast(), 1) } {
            1 => Ok(b),
            _ => Err("socket read failed"),
        }
    }
}

impl Connection for Conn {
    type Error = &'static str;

    fn write(&mut self, b: u8) -> Result<(), &'static str> {
        match unsafe { libc::write(self.fd, (&raw const b).cast(), 1) } {
            1 => Ok(()),
            _ => Err("socket write failed"),
        }
    }

    fn flush(&mut self) -> Result<(), &'static str> {
        Ok(())
    }
}

pub fn print_str(s: &str) {
    unsafe {
        libc::write(1, s.as_ptr().cast(), s.len() as _);
        libc::write(1, "\n".as_ptr().cast(), 1);
    }
}

#[unsafe(no_mangle)]
extern "C" fn main(_argc: core::ffi::c_int, _argv: *const *const u8) -> core::ffi::c_int {
    crate::rust_main().map_or_else(|e| e as core::ffi::c_int, |()| 0)
}
