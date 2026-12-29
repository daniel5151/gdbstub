//! Reading and writing registers.

use gdbstub::arch::Arch;
use gdbstub_e2e::registers::Access;
use gdbstub_e2e::registers::Registers;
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
}

#[test]
fn write_single() {
    let mut s = Session::gdb(config());
    transcript!(
        s,
        "
        > set $r3 = 0x12345678
        @ write_register(tid=1, r3, 0x12345678)
        !@ write_registers
        > set $sp = 0x8000
        @ write_register(tid=1, sp, 0x8000)
        > set $lr = 0x44
        @ write_register(tid=1, lr, 0x44)
        > set $cpsr = 0x20000010
        @ write_register(tid=1, cpsr, 0x20000010)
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
        @ write_register(tid=1, pc, {bump:#x})
        > stepi
        "
    );
    assert_eq!(s.eval("$pc"), bump + 4);
}

/// Sample of FPU registers (simulating a disabled FPU) + an on-demand CSR.
const UNAVAILABLE: &[&str] = &["ft0", "fs1", "fcsr", "mepc"];

fn unavailable(client: Client) -> Session {
    use gdbstub_arch::riscv::*;
    let arch = Riscv32 {
        flen: Flen::F,
        csrs: &[(Csr(0x341), "mepc"), (Csr(0x342), "mcause")],
        ..Riscv32::BASE
    };
    let target = Registers::new(arch, Access::Both).unavailable(UNAVAILABLE);
    let mut s = Session::registers(client, target);
    if client == Client::Lldb {
        s.run("settings set target.default-arch riscv32");
    }
    s.connect();
    s
}

#[test]
fn unavailable_gdb() {
    let mut s = unavailable(Client::Gdb);
    for reg in UNAVAILABLE {
        cmd!(s, "print ${reg}").prints("<unavailable>");
    }
    // the ones in between are fine
    assert_eq!(s.eval("$ft1 != 0"), 1);
    assert_eq!(s.eval("$mcause != 0"), 1);

    transcript!(
        s,
        r#"
        > set $a0 = 0x123
        @ write_register(a0, [23, 01, 00, 00])
        !> set $mepc = 1
        Could not write register "mepc"
        @ write_register(mepc, unavailable)
        "#
    );
}

/// When forced to write all registers in bulk, GDB fills unavailable ones with
/// zeros.
#[test]
fn unavailable_gdb_bulk() {
    use gdbstub_arch::riscv::*;
    let arch = Riscv32 {
        flen: Flen::F,
        ..Riscv32::BASE
    };
    let target = Registers::new(arch, Access::Bulk)
        .unavailable(&["ft0"])
        .inspect(|regs| format!("ft0={:?}", regs.f32.unwrap().f[0].get()));
    let mut s = Session::registers(Client::Gdb, target);
    s.connect();
    let ft1 = s.eval("$ft1");
    transcript!(
        s,
        "
        > set $a0 = 0x123
        @ write_registers(ft0=0)
        > flushregs
        > print/x $a0
        0x123
        > print $ft0
        <unavailable>
        "
    );
    assert_eq!(s.eval("$ft1"), ft1);
}

/// LLDB doesn't support unavailable registers and substitutes `0xcc` bytes for
/// them, leaving all other registers unaffected.
#[test]
fn unavailable_lldb() {
    let mut s = unavailable(Client::Lldb);
    let ft1 = s.eval("$ft1");
    for reg in UNAVAILABLE {
        assert_eq!(s.eval(&format!("${reg}")), 0xcccc_cccc);
    }
    cmd!(s, "register write a0 0x123").calls(&["write_register(a0, [23, 01, 00, 00])"]);
    assert_eq!(s.eval("$a0"), 0x123);
    assert_eq!(s.eval("$ft1"), ft1);
}

/// When forced to write all registers in bulk, LLDB sends back the `0xcc`
/// placeholder bytes it made up.
#[test]
fn unavailable_lldb_bulk() {
    use gdbstub_arch::riscv::*;
    let arch = Riscv32 {
        flen: Flen::F,
        ..Riscv32::BASE
    };
    let target = Registers::new(arch, Access::Bulk)
        .unavailable(&["ft0"])
        .inspect(|regs| format!("ft0={:#x}", regs.f32.unwrap().f[0].get()));
    let mut s = Session::registers(Client::Lldb, target);
    s.run("settings set target.default-arch riscv32");
    s.connect();
    cmd!(s, "register write a0 0x123").calls(&["write_registers(ft0=0xcccccccc)"]);
    assert_eq!(s.eval("$a0"), 0x123);
}

/// The packet buffer doesn't have to be much larger than the registers. See
/// `GdbStubBuilder::packet_buffer_size`.
#[test]
fn small_packet_buffer() {
    use gdbstub_arch::riscv::*;
    #[track_caller]
    fn check(client: Client, access: Access, size: usize, write: &str) {
        let target = Registers::new(Riscv32::BASE, access).packet_buffer(size);
        let expected = target.list();
        let mut s = Session::registers(client, target);
        if client == Client::Lldb {
            s.run("settings set target.default-arch riscv32");
        }
        s.connect();
        for reg in expected {
            let val = u32::from_le_bytes(reg.value.try_into().unwrap());
            assert_eq!(s.eval(&format!("${}", reg.name)), val, "{}", reg.name);
        }
        match client {
            Client::Gdb => cmd!(s, "set $a0 = 0x123"),
            Client::Lldb => cmd!(s, "register write a0 0x123"),
        }
        .calls(&[write]);
    }
    let all = Riscv32::BASE.view_size() * 2 + 5;
    for client in [Client::Gdb, Client::Lldb] {
        check(client, Access::Bulk, all, "write_registers()");
        let write = "write_register(a0, [23, 01, 00, 00])";
        check(client, Access::Both, 512, write);
    }
}
