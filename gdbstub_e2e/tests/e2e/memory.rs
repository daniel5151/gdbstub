//! Accessing memory.

use gdbstub_e2e::*;
use std::path::Path;

const UNMAPPED: u32 = 0x20_0000;

/// Bytes that have a special meaning in the protocol.
const SPECIAL: [u8; 8] = [b'}', b'$', b'#', b'*', 0x00, 0xff, b'}', 0x5d];
const SPECIAL_GDB: &str = "{0x7d, 0x24, 0x23, 0x2a, 0x00, 0xff, 0x7d, 0x5d}";

fn config() -> Config {
    Config {
        guest: true,
        unmapped: UNMAPPED..UNMAPPED + 0x1000,
        ..Default::default()
    }
}

/// GDB asks the target to compute a checksum first, and compares the actual
/// data if it's not able to.
#[test]
fn compare_sections() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > compare-sections .text
        : matched.
        > set var *(int *)main = 0
        > compare-sections .text
        MIS-MATCHED!
        "
    );
}

#[test]
fn read() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > p source
        = 7
        > x/dw &source
        <source>:\t7
        "
    );
}

fn write_special(cfg: Config, x_packet: &str) {
    let mut s = Session::gdb(cfg);
    let addr = s.eval("&buffer");
    let special = SPECIAL.escape_ascii();
    transcript!(
        s,
        "
        > set var {{unsigned char[8]}}&buffer = {SPECIAL_GDB}
        @ write_addrs({addr:#x}, \"{special}\", tid=1)
        > show remote X-packet
        {x_packet}
        > x/8xb &buffer
        0x7d\t0x24\t0x23\t0x2a\t0x00\t0xff\t0x7d\t0x5d
        "
    );
}

#[test]
fn write_binary() {
    write_special(config(), "currently enabled");
}

#[test]
fn write_hex() {
    let cfg = Config {
        x_upcase_packet: false,
        ..config()
    };
    write_special(cfg, "currently disabled");
}

/// Runs of every length, since some of them can't be encoded directly.
fn runs() -> Vec<u8> {
    (1..=120u8)
        .flat_map(|len| std::iter::repeat_n(if len % 2 == 0 { 0 } else { 0x22 }, len.into()))
        .collect()
}

fn round_trip(s: &mut Session, dir: &Path, data: &[u8]) -> Reply {
    let (src, dst) = (dir.join("src"), dir.join("dst"));
    std::fs::write(&src, data).unwrap();
    let reply = transcript!(
        s,
        "
        > restore {src} binary &buffer
        > dump binary memory {out} &buffer (char *)&buffer + {len}
        ",
        src = src.display(),
        out = dst.display(),
        len = data.len()
    );
    assert_eq!(std::fs::read(dst).unwrap(), data);
    reply
}

#[test]
fn run_length_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::gdb(config());
    let reply = round_trip(&mut s, dir.path(), &runs());
    assert!(reply.sent.contains(&b'*'));
}

#[test]
fn no_run_length_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::gdb(Config {
        rle: false,
        ..config()
    });
    let reply = round_trip(&mut s, dir.path(), &runs());
    assert!(!reply.sent.contains(&b'*'));
}

#[test]
fn larger_than_a_packet() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::gdb(config());
    let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7 + i / 256) as u8).collect();
    round_trip(&mut s, dir.path(), &data);
}

#[test]
fn unmapped() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        r#"
        !> x/4xb {UNMAPPED:#x}
        Cannot access memory
        !> set var *(int *){UNMAPPED:#x} = 1
        Cannot access memory
        @ write_addrs({UNMAPPED:#x}, "\x01\x00\x00\x00", tid=1)
        > p source
        = 7
        > stepi
        @ step()
        "#
    );
}
