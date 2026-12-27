use gdbstub::conn::Connection;

// not the addresses of any device in particular
const GDB_DATA: *mut u8 = 0x4000_0000 as *mut u8;
const GDB_ERROR: *const u8 = 0x4000_0004 as *const u8;
const LOG_DATA: *mut u8 = 0x4000_1000 as *mut u8;

/// A UART, as found on pretty much any microcontroller.
pub struct Conn {}

pub fn connect() -> Result<Conn, &'static str> {
    Ok(Conn {})
}

impl Conn {
    pub fn read(&mut self) -> Result<u8, &'static str> {
        Ok(unsafe { GDB_DATA.read_volatile() })
    }
}

impl Connection for Conn {
    type Error = &'static str;

    fn write(&mut self, b: u8) -> Result<(), &'static str> {
        // NOTE: make sure writes can actually fail, like a real `Connection`.
        // Otherwise the optimizer will DCE all of `gdbstub`'s write error
        // handling paths, skewing binary size measurements.
        if unsafe { GDB_ERROR.read_volatile() } != 0 {
            return Err("UART write failed");
        }
        unsafe { GDB_DATA.write_volatile(b) };
        Ok(())
    }

    fn flush(&mut self) -> Result<(), &'static str> {
        Ok(())
    }
}

#[inline(never)]
pub fn print_str(s: &str) {
    for b in s.bytes() {
        unsafe { LOG_DATA.write_volatile(b) };
    }
}

#[unsafe(no_mangle)]
extern "C" fn _start() -> ! {
    let _ = crate::rust_main();
    loop {
        core::hint::spin_loop();
    }
}
