//! `monitor`, `info`, and the various bits of information a target can offer.

use gdbstub::common::xml::XmlCache;
use gdbstub::common::xml::XmlWriter;
use gdbstub::target::ext::libraries::LibrariesSvr4Xml;
use gdbstub::target::ext::libraries::LibrariesXml;
use gdbstub::target::ext::libraries::LibraryAddresses;
use gdbstub::target::ext::libraries::LibrarySvr4;
use gdbstub::target::ext::memory_map::MemoryKind;
use gdbstub::target::ext::memory_map::MemoryMapXml;
use gdbstub::target::ext::memory_map::MemoryRegion;
use gdbstub::target::ext::section_offsets::Offsets;
use gdbstub_e2e::*;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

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
        memory_map: Some(|xml| {
            MemoryMapXml::new(xml)
                .region(MemoryRegion {
                    start: 0,
                    length: 0x4000,
                    kind: MemoryKind::Ram,
                })
                .region(MemoryRegion {
                    start: 0x8000,
                    length: 0x1000,
                    kind: MemoryKind::Rom,
                })
                .region(MemoryRegion {
                    start: 0x1_0000,
                    length: 0x2000,
                    kind: MemoryKind::Flash { blocksize: 0x400 },
                })
                .finish();
        }),
        ..Default::default()
    });
    transcript!(
        s,
        "
        > info mem
        0x00000000 0x00004000 rw
        0x00008000 0x00009000 ro
        0x00010000 0x00012000 flash blocksize 0x400
        "
    );
}

/// Large documents that exceed a single packet are fetched across multiple
/// `qXfer` chunks.
#[test]
fn memory_map_large() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    check_memory_map_large(Config {
        memory_map: Some(|xml| {
            COUNT.fetch_add(1, Ordering::Relaxed);
            large_memory_map(xml);
        }),
        ..Default::default()
    });
    // generated once per chunk
    assert_eq!(COUNT.load(Ordering::Relaxed), 3);
}

/// Same as above, but cached so the document is only generated once.
#[test]
fn memory_map_large_cached() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    check_memory_map_large(Config {
        memory_map: Some(|xml| {
            COUNT.fetch_add(1, Ordering::Relaxed);
            large_memory_map(xml);
        }),
        memory_map_cache: Some(XmlCache::new(Vec::with_capacity(0x10000))),
        ..Default::default()
    });
    assert_eq!(COUNT.load(Ordering::Relaxed), 1);
}

fn large_memory_map(xml: &mut XmlWriter<'_>) {
    let mut map = MemoryMapXml::new(xml);
    for i in 0..200 {
        map = map.region(MemoryRegion {
            start: i * 0x1000,
            length: 0x800,
            kind: MemoryKind::Rom,
        });
    }
    map.finish();
}

fn check_memory_map_large(config: Config) {
    let mut s = Session::gdb(config);
    let regions = cmd!(s, "info mem");
    for i in 0..200 {
        let start = i * 0x1000;
        regions.prints(&format!("{start:#010x} {:#010x} ro", start + 0x800));
    }
}

#[test]
fn auxv() {
    let mut s = Session::gdb(Config {
        // AT_PAGESZ, AT_ENTRY, AT_NULL
        auxv: Some(&[(6, 0x1000), (9, 0x1234_5678), (0, 0)]),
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
        /lib/lib<b&r>.so
        "
    );
}

#[test]
fn libraries() {
    shared_libraries(
        "none",
        Config {
            guest: true,
            libraries: Some(|xml| {
                LibrariesXml::new(xml)
                    .library("/lib/libfoo.so", LibraryAddresses::Segments(&[0x40000]))
                    .library("/lib/lib<b&r>.so", LibraryAddresses::Segments(&[0x50000]))
                    .finish();
            }),
            ..Default::default()
        },
    );
}

/// GDB re-queries the library list on each command, but the cache avoids
/// regenerating it until invalidated.
#[test]
fn libraries_cached() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let mut s = Session::launch(
        Client::Gdb,
        Config {
            guest: true,
            syscall: Some(Syscall::Library),
            libraries: Some(|xml| {
                let count = COUNT.fetch_add(1, Ordering::Relaxed);
                LibrariesXml::new(xml)
                    .library(
                        &format!("/lib/lib{count}.so"),
                        LibraryAddresses::Segments(&[0x40000]),
                    )
                    .finish();
            }),
            libraries_cache: Some(XmlCache::new([0; 1024])),
            ..Default::default()
        },
    );
    cmd!(s, "set osabi none");
    s.connect();
    transcript!(
        s,
        "
        > info sharedlibrary
        /lib/lib0.so
        > stepi
        > info sharedlibrary
        /lib/lib0.so
        > set stop-on-solib-events 1
        > continue
        Stopped due to shared library event
        > info sharedlibrary
        /lib/lib1.so
        > info sharedlibrary
        /lib/lib1.so
        "
    );
    assert_eq!(COUNT.load(Ordering::Relaxed), 2);
}

/// Overflowing a fixed-size `XmlCache` fails the session rather than silently
/// letting GDB continue without the library list.
#[test]
fn libraries_cache_too_small() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let mut s = Session::launch(
        Client::Gdb,
        Config {
            guest: true,
            libraries: Some(|xml| {
                COUNT.fetch_add(1, Ordering::Relaxed);
                let mut list = LibrariesXml::new(xml);
                for i in 0..20 {
                    list = list.library(
                        &format!("/lib/lib{i}.so"),
                        LibraryAddresses::Segments(&[0x40000]),
                    );
                }
                list.finish();
            }),
            libraries_cache: Some(XmlCache::new([0; 1024])),
            ..Default::default()
        },
    );
    cmd!(s, "set osabi none");
    let error = s.connect_error();
    assert!(error.contains("`XmlCache` is too small"), "{error}");
    assert_eq!(COUNT.load(Ordering::Relaxed), 1);
}

#[test]
fn libraries_svr4() {
    shared_libraries(
        "GNU/Linux",
        Config {
            libraries_svr4: Some(|xml| {
                LibrariesSvr4Xml::new(xml, None)
                    .library(LibrarySvr4 {
                        name: "/lib/libfoo.so",
                        lm: 0x100,
                        l_addr: 0x40000,
                        l_ld: 0x200,
                        lmid: 0,
                    })
                    .library(LibrarySvr4 {
                        name: "/lib/lib<b&r>.so",
                        lm: 0x300,
                        l_addr: 0x50000,
                        l_ld: 0x400,
                        lmid: 0,
                    })
                    .finish();
            }),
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
