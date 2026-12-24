//! Reading and writing registers.

use gdbstub_e2e::*;

fn config() -> Config {
    Config {
        guest: true,
        ..Default::default()
    }
}

#[test]
fn initial_values() {
    let mut s = Session::gdb(config());
    for r in 0..13 {
        assert_eq!(s.eval(&format!("$r{r}")), 0x10100 | r);
    }
    assert_eq!(s.eval("$sp"), 0x10_0000);
    assert_eq!(s.eval("$lr"), 0x1234_5678);
    assert_eq!(s.eval("$pc"), s.eval("&main"));
    assert_eq!(s.eval("$cpsr"), 0x10);
    cmd!(s, "info registers f0").prints("<unavailable>");
}

#[test]
fn write_single() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set $r3 = 0x12345678
        @ write_register(tid=1, Gpr(3), 0x12345678)
        !@ write_registers
        > set $sp = 0x8000
        @ write_register(tid=1, Sp, 0x8000)
        > set $lr = 0x44
        @ write_register(tid=1, Lr, 0x44)
        > set $cpsr = 0x20000010
        @ write_register(tid=1, Cpsr, 0x20000010)
        > flushregs
        "
    );
    assert_eq!(s.eval("$r2"), 0x10102);
    assert_eq!(s.eval("$r3"), 0x12345678);
    assert_eq!(s.eval("$r4"), 0x10104);
    assert_eq!(s.eval("$sp"), 0x8000);
    assert_eq!(s.eval("$lr"), 0x44);
    assert_eq!(s.eval("$cpsr"), 0x20000010);
}

/// Without single register access, GDB has to write all of them at once.
#[test]
fn write_all() {
    let mut s = Session::gdb(Config {
        single_register_access: false,
        ..config()
    });
    let pc = s.eval("$pc");
    transcript!(
        s,
        "
        > set $r3 = 0x12345678
        @ write_registers(tid=1, r0=0x10100, pc={pc:#x})
        !@ write_register
        > flushregs
        "
    );
    assert_eq!(s.eval("$r2"), 0x10102);
    assert_eq!(s.eval("$r3"), 0x12345678);
    assert_eq!(s.eval("$r12"), 0x1010c);
    assert_eq!(s.eval("$sp"), 0x10_0000);
    assert_eq!(s.eval("$lr"), 0x1234_5678);
    assert_eq!(s.eval("$cpsr"), 0x10);
}

#[test]
fn write_pc() {
    let mut s = Session::gdb(config());
    let bump = s.eval("&bump");
    transcript!(
        s,
        "
        > set $pc = &bump
        @ write_register(tid=1, Pc, {bump:#x})
        > stepi
        "
    );
    assert_eq!(s.eval("$pc"), bump + 4);
}

/// The target doesn't have this register.
#[test]
fn write_refused() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        r#"
        !> set $fps = 1
        Could not write register "fps"; remote failure reply '79'
        @ write_register(tid=1, Fps, 0x1)
        "#
    );
}
