//! `monitor`, `info`, and the various bits of information a target can offer.

use gdbstub::target::ext::section_offsets::Offsets;
use gdbstub_e2e::*;

/// What `gdbstub` says it supports, according to GDB.
#[test]
fn supported_features() {
    let mut s = Session::gdb(Config::default());
    for feature in [
        "swbreak",
        "hwbreak",
        "fork-event",
        "vfork-event",
        "exec-event",
    ] {
        cmd!(s, "show remote {feature}-feature-packet").prints("currently enabled");
    }
}

#[test]
fn monitor() {
    let mut s = Session::gdb(Config::default());
    transcript!(
        s,
        "
        > monitor foo  bar
        you said: foo  bar
        @ handle_monitor_cmd(foo  bar)
        > monitor
        you said:
        @ handle_monitor_cmd()
        "
    );
}

#[test]
fn monitor_unsupported() {
    let mut s = Session::gdb(Config {
        monitor_cmd: false,
        ..Default::default()
    });
    transcript!(
        s,
        "
        !> monitor foo
        Target does not support this command
        !@ handle_monitor_cmd
        "
    );
}

#[test]
fn memory_map() {
    let mut s = Session::gdb(Config {
        memory_map: Some(
            r#"<memory-map>
                <memory type="ram" start="0x0" length="0x4000"/>
                <memory type="rom" start="0x8000" length="0x1000"/>
            </memory-map>"#,
        ),
        ..Default::default()
    });
    transcript!(
        s,
        "
        > info mem
        0x00000000 0x00004000 rw
        0x00008000 0x00009000 ro
        "
    );
}

#[test]
fn auxv() {
    // AT_PAGESZ, AT_ENTRY, AT_NULL
    let auxv = [6u32, 0x1000, 9, 0x1234_5678, 0, 0];
    let mut s = Session::gdb(Config {
        auxv: Some(auxv.iter().flat_map(|v| v.to_le_bytes()).collect()),
        ..Default::default()
    });
    transcript!(
        s,
        "
        > info auxv
        AT_PAGESZ
        4096
        AT_ENTRY
        0x12345678
        AT_NULL
        "
    );
}

/// How GDB finds libraries depends on the OS, which defaults to that of the
/// host.
fn shared_libraries(osabi: &str, cfg: Config) {
    let mut s = Session::launch(Client::Gdb, cfg);
    cmd!(s, "set osabi {osabi}");
    s.connect();
    transcript!(
        s,
        "
        > info sharedlibrary
        /lib/libfoo.so
        /lib/libbar.so
        "
    );
}

#[test]
fn libraries() {
    shared_libraries(
        "none",
        Config {
            guest: true,
            libraries: Some(
                r#"<library-list>
                    <library name="/lib/libfoo.so"><segment address="0x40000"/></library>
                    <library name="/lib/libbar.so"><segment address="0x50000"/></library>
                </library-list>"#,
            ),
            ..Default::default()
        },
    );
}

#[test]
fn libraries_svr4() {
    shared_libraries(
        "GNU/Linux",
        Config {
            libraries_svr4: Some(
                r#"<library-list-svr4 version="1.0">
                    <library name="/lib/libfoo.so" lm="0x100" l_addr="0x40000" l_ld="0x200" lmid="0x0"/>
                    <library name="/lib/libbar.so" lm="0x300" l_addr="0x50000" l_ld="0x400" lmid="0x0"/>
                </library-list-svr4>"#,
            ),
            ..Default::default()
        },
    );
}

/// Connect to a target that relocates the guest, and check where its symbols
/// end up.
fn section_offsets(offsets: fn() -> Offsets<u32>, text: u32, data: u32) {
    let mut s = Session::launch(
        Client::Gdb,
        Config {
            guest: true,
            section_offsets: Some(offsets),
            ..Default::default()
        },
    );
    let (main, source) = (s.eval("(int)&main"), s.eval("(int)&source"));
    s.connect();
    assert_eq!(s.eval("(int)&main"), main + text);
    assert_eq!(s.eval("(int)&source"), source + data);
}

#[test]
fn offsets_sections() {
    section_offsets(
        || Offsets::Sections {
            text: 0x1000,
            data: 0x2000,
            bss: Some(0x2000),
        },
        0x1000,
        0x2000,
    );
}

/// Unlike with sections, these are the new addresses of the segments.
#[test]
fn offsets_segments() {
    section_offsets(
        || Offsets::Segments {
            text_seg: 0x18000,
            data_seg: Some(0x30000),
        },
        0x18000 - 0x8000,
        0x30000 - 0x10000,
    );
}

const TARGET_XML: &str = r#"<?xml version="1.0"?>
<!DOCTYPE target SYSTEM "gdb-target.dtd">
<target xmlns:xi="http://www.w3.org/2001/XInclude">
    <architecture>armv4t</architecture>
    <xi:include href="core.xml"/>
    <xi:include href="custom.xml"/>
</target>"#;

const CORE_XML: &str = r#"<feature name="org.gnu.gdb.arm.core">
    <reg name="r0" bitsize="32"/><reg name="r1" bitsize="32"/>
    <reg name="r2" bitsize="32"/><reg name="r3" bitsize="32"/>
    <reg name="r4" bitsize="32"/><reg name="r5" bitsize="32"/>
    <reg name="r6" bitsize="32"/><reg name="r7" bitsize="32"/>
    <reg name="r8" bitsize="32"/><reg name="r9" bitsize="32"/>
    <reg name="r10" bitsize="32"/><reg name="r11" bitsize="32"/>
    <reg name="r12" bitsize="32"/><reg name="sp" bitsize="32"/>
    <reg name="lr" bitsize="32"/><reg name="pc" bitsize="32"/>
    <reg name="cpsr" bitsize="32" regnum="25"/>
</feature>"#;

/// Takes the place of the FPA registers in the `g` packet.
const CUSTOM_XML: &str = r#"<feature name="custom">
    <reg name="pad0" bitsize="96" type="arm_fpa_ext" regnum="16"/><reg name="pad1" bitsize="96" type="arm_fpa_ext"/>
    <reg name="pad2" bitsize="96" type="arm_fpa_ext"/><reg name="pad3" bitsize="96" type="arm_fpa_ext"/>
    <reg name="pad4" bitsize="96" type="arm_fpa_ext"/><reg name="pad5" bitsize="96" type="arm_fpa_ext"/>
    <reg name="pad6" bitsize="96" type="arm_fpa_ext"/><reg name="pad7" bitsize="96" type="arm_fpa_ext"/>
    <reg name="my_custom_reg" bitsize="32"/>
</feature>"#;

fn custom_register(annexes: Vec<(&'static str, &'static str)>) {
    let mut s = Session::gdb(Config {
        guest: true,
        target_xml: Some(annexes),
        ..Default::default()
    });
    transcript!(
        s,
        "
        > info registers my_custom_reg
        my_custom_reg
        <unavailable>
        "
    );
    assert_eq!(s.eval("$cpsr"), 0x10);
}

#[test]
fn target_xml_include() {
    custom_register(vec![
        ("target.xml", TARGET_XML),
        ("core.xml", CORE_XML),
        ("custom.xml", CUSTOM_XML),
    ]);
}

#[test]
fn target_xml_larger_than_a_packet() {
    let padding = format!("<!-- {} -->", "padding ".repeat(2000));
    let custom = format!("{padding}{CUSTOM_XML}").leak();
    custom_register(vec![
        ("target.xml", TARGET_XML),
        ("core.xml", CORE_XML),
        ("custom.xml", custom),
    ]);
}
