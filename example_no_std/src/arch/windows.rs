use gdbstub::conn::Connection;
use windows_sys::Win32::Networking::WinSock as ws;

/// A TCP connection to the GDB client.
///
/// Closing it also tears down the Winsock session started by [`connect`].
pub struct Conn {
    socket: ws::SOCKET,
}

impl Drop for Conn {
    fn drop(&mut self) {
        unsafe {
            ws::closesocket(self.socket);
            ws::WSACleanup();
        }
    }
}

/// Wait for a GDB client to connect to `localhost:9001`.
pub fn connect() -> Result<Conn, &'static str> {
    let mut data: ws::WSADATA = unsafe { core::mem::zeroed() };
    // Winsock 2.2. Unlike Unix sockets, Winsock has to be initialized before
    // any of its other functions may be called.
    if unsafe { ws::WSAStartup(0x0202, &mut data) } != 0 {
        return Err("could not initialize Winsock");
    }

    match listen() {
        Ok(socket) => Ok(Conn { socket }),
        Err(e) => {
            // The session was initialized, but there is no connection left to
            // keep it alive for.
            unsafe { ws::WSACleanup() };
            Err(e)
        }
    }
}

fn listen() -> Result<ws::SOCKET, &'static str> {
    unsafe {
        let listener = ws::socket(ws::AF_INET as i32, ws::SOCK_STREAM, 0);
        if listener == ws::INVALID_SOCKET {
            return Err("could not create listen socket");
        }

        // On Windows, SO_REUSEADDR allows other sockets to bind to the same
        // address. Exclusively claim the address instead.
        let on = 1i32;
        if ws::setsockopt(
            listener,
            ws::SOL_SOCKET,
            ws::SO_EXCLUSIVEADDRUSE,
            (&raw const on).cast(),
            size_of_val(&on) as i32,
        ) == ws::SOCKET_ERROR
        {
            ws::closesocket(listener);
            return Err("could not set SO_EXCLUSIVEADDRUSE");
        }

        let mut addr: ws::SOCKADDR_IN = core::mem::zeroed();
        addr.sin_family = ws::AF_INET;
        addr.sin_port = 9001u16.to_be();
        addr.sin_addr.S_un.S_addr = ws::INADDR_LOOPBACK.to_be();
        if ws::bind(
            listener,
            (&raw const addr).cast(),
            size_of_val(&addr) as i32,
        ) == ws::SOCKET_ERROR
        {
            ws::closesocket(listener);
            return Err("could not bind socket");
        }

        if ws::listen(listener, 1) == ws::SOCKET_ERROR {
            ws::closesocket(listener);
            return Err("could not open socket for listening");
        }

        let socket = ws::accept(listener, core::ptr::null_mut(), core::ptr::null_mut());
        // The listener is no longer needed once a client has connected.
        ws::closesocket(listener);
        if socket == ws::INVALID_SOCKET {
            return Err("could not accept socket connection");
        }

        // responses are sent byte by byte, which is painfully slow otherwise
        if ws::setsockopt(
            socket,
            ws::IPPROTO_TCP,
            ws::TCP_NODELAY,
            (&raw const on).cast(),
            size_of_val(&on) as i32,
        ) == ws::SOCKET_ERROR
        {
            ws::closesocket(socket);
            return Err("could not set TCP_NODELAY");
        }

        Ok(socket)
    }
}

impl Conn {
    pub fn read(&mut self) -> Result<u8, &'static str> {
        let mut b = 0u8;
        match unsafe { ws::recv(self.socket, (&raw mut b).cast(), 1, 0) } {
            1 => Ok(b),
            _ => Err("socket read failed"),
        }
    }
}

impl Connection for Conn {
    type Error = &'static str;

    fn write(&mut self, b: u8) -> Result<(), &'static str> {
        match unsafe { ws::send(self.socket, (&raw const b).cast(), 1, 0) } {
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
