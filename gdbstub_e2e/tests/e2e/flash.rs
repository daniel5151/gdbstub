//! Writing to flash memory.

use gdbstub_e2e::*;

/// `.text` ends up in flash, `.data` and the stack in RAM.
const MEMORY_MAP: &str = r#"<memory-map>
    <memory type="flash" start="0x0" length="0x10000">
        <property name="blocksize">0x1000</property>
    </memory>
    <memory type="ram" start="0x10000" length="0x100000"/>
</memory-map>"#;

fn config() -> Config {
    Config {
        guest: true,
        flash: true,
        memory_map: Some(MEMORY_MAP),
        ..Default::default()
    }
}

#[test]
fn erase() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > flash-erase
        @ flash_erase(0x0, 0x10000)
        @ flash_done()
        > compare-sections .text
        MIS-MATCHED!
        "
    );
}

#[test]
fn load() {
    let mut s = Session::gdb(config());
    let data = s.eval("&source");
    let reply = transcript!(
        s,
        "
        > flash-erase
        > set var source = 1
        > load
        "
    );
    let position = |prefix: &str| {
        let found = reply.calls.iter().position(|c| c.starts_with(prefix));
        found.unwrap_or_else(|| panic!("no {prefix} in {:?}", reply.calls))
    };
    assert!(position("flash_erase(") < position("flash_write("));
    assert!(position("flash_write(") < position("flash_done()"));
    assert!(position(&format!("write_addrs({data:#x}, ")) < reply.calls.len());

    let reply = cmd!(s, "compare-sections");
    reply.prints("Section .text");
    assert!(!reply.output.contains("MIS-MATCHED"));
    transcript!(
        s,
        "
        > p source
        = 7
        > continue
        exited with code 021
        "
    );
}
