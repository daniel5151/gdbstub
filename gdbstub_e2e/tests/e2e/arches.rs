//! Checks that GDB/LLDB and `gdbstub` agree on register layouts across
//! architectures.
//!
//! Because there is no guest executable here, debuggers only know what's in the
//! target description + any explicit setup commands in [`Test`].

use gdbstub::arch::Arch;
use gdbstub::arch::Bits;
use gdbstub::arch::Feature;
use gdbstub::arch::GenericArch;
use gdbstub::arch::GenericRegister;
use gdbstub::arch::RegisterTable;
use gdbstub::arch::Regs;
use gdbstub::arch::Type;
use gdbstub::arch::typed::OnDemandBlock;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_le;
use gdbstub::arch::typed::u64_le;
use gdbstub::target::TargetDescriptionXml;
use gdbstub_arch::Include;
use gdbstub_arch::aarch64::*;
use gdbstub_arch::arm::*;
use gdbstub_arch::mips::*;
use gdbstub_arch::msp430::*;
use gdbstub_arch::ppc::*;
use gdbstub_arch::riscv::*;
use gdbstub_arch::x86::*;
use gdbstub_e2e::registers::*;
use gdbstub_e2e::*;
use std::collections::HashMap;
use std::io::Write;

#[derive(Clone, Copy, PartialEq)]
enum Endian {
    Little,
    Big,
}

/// Parse all register values printed by the debugger.
fn read_all(
    s: &mut Session,
    client: Client,
    endian: Endian,
    raw: bool,
) -> HashMap<String, Vec<u8>> {
    let hex = |s: &str| {
        let s = s.strip_prefix("0x")?;
        let digits = s.len().div_ceil(2) * 2;
        let s = format!("{s:0>digits$}");
        let byte = |i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
        (0..digits).step_by(2).map(byte).collect::<Option<Vec<_>>>()
    };
    let number = |s: &str| {
        let mut bytes = hex(s)?;
        if endian == Endian::Little {
            bytes.reverse();
        }
        Some(bytes)
    };
    // vectors are printed one element at a time
    let vector = |s: &str| {
        let elements = s.strip_suffix('}')?.split(' ').map(number);
        Some(elements.collect::<Option<Vec<_>>>()?.concat())
    };
    let mut regs = HashMap::new();
    match client {
        Client::Gdb => {
            //  Name         Nr  Rel Offset    Size  Type            Raw value
            //  rax           0    0      0       8 int64_t
            // 0x4d43372d21170b01
            let kind = if raw { "raw" } else { "cooked" };
            let out = s.run(&format!("maint print {kind}-registers")).output;
            for line in out.lines() {
                let words: Vec<_> = line.split_whitespace().collect();
                if let [name, .., value] = words[..]
                    && let Some(value) = number(value)
                {
                    regs.insert(name.into(), value);
                }
            }
        }
        Client::Lldb => {
            //       rax = 0x4d43372d21170b01
            //       st0 = {0x79 0x83 0x8f 0x99 0xa5 0xaf 0xbb 0xc5 0xd1 0xdb}
            let out = s.run("register read --all --format hex").output;
            for line in out.lines() {
                let Some((name, value)) = line.split_once(" = ") else {
                    continue;
                };
                let value = match value.strip_prefix('{') {
                    Some(value) => vector(value),
                    // may be followed by e.g. the name of a function
                    None => value.split(' ').next().and_then(number),
                };
                if let Some(value) = value {
                    regs.insert(name.trim().into(), value);
                }
            }
        }
    }
    regs
}

/// Whether GDB was built with support for an architecture.
#[track_caller]
fn gdb_supports(s: &mut Session, arch: &str) -> bool {
    let names = cmd!(s, "python print(*gdb.architecture_names())").output;
    // target descriptions aren't case-sensitive either
    names
        .split_whitespace()
        .any(|name| name.eq_ignore_ascii_case(arch))
}

struct Test<A> {
    arch: A,
    /// A general purpose register.
    gpr: &'static str,
    endian: Endian,
    /// Extra GDB setup commands to run before connecting.
    gdb_setup: &'static [&'static str],
    /// Architecture name LLDB expects in `target.default-arch`.
    lldb_arch: &'static str,
    /// Set if LLDB doesn't recognize [`Arch::architecture`].
    lldb_needs_arch: bool,
    /// Maps XML register names to GDB's backend-specific aliases where they
    /// differ.
    gdb_name: Option<fn(&str) -> Option<&'static str>>,
}

impl<A: Arch + Copy + Send + 'static> Test<A> {
    fn new(arch: A, lldb_arch: &'static str, gpr: &'static str) -> Test<A> {
        Test {
            arch,
            gpr,
            endian: Endian::Little,
            gdb_setup: &[],
            lldb_arch,
            lldb_needs_arch: false,
            gdb_name: None,
        }
    }

    fn name<'a>(&self, client: Client, name: &'a str) -> &'a str {
        match client {
            Client::Gdb => self.gdb_name.and_then(|f| f(name)).unwrap_or(name),
            Client::Lldb => name,
        }
    }

    #[track_caller]
    fn check(&self, s: &mut Session, client: Client, expected: &[Register]) {
        let raw = client == Client::Lldb || self.gdb_name.is_none();
        let actual = read_all(s, client, self.endian, raw);
        let wrong: Vec<_> = expected
            .iter()
            .filter_map(|reg| {
                let name = self.name(client, &reg.name);
                let val = actual.get(name).map(Vec::as_slice);
                let expected = match name {
                    // GDB only prints the lower half of these on MIPS64
                    "fcsr" | "fir" if !raw && reg.value.len() == 8 => &reg.value[4..],
                    _ => &reg.value,
                };
                (val != Some(expected))
                    .then(|| format!("{name}: {val:02x?} instead of {expected:02x?}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[track_caller]
    fn connect(&self, client: Client, target: Registers<A>, xml: bool) -> Session {
        let mut s = Session::registers(client, target);
        match client {
            Client::Gdb => {
                if self.endian == Endian::Big {
                    s.run("set endian big");
                }
                for cmd in self.gdb_setup {
                    s.run(cmd);
                }
            }
            Client::Lldb => {
                if self.lldb_needs_arch || !xml {
                    let arch = self.lldb_arch;
                    s.run(&format!("settings set target.default-arch {arch}"));
                }
            }
        }
        s.connect();
        s
    }

    /// Not all builds of LLDB support XML.
    #[track_caller]
    fn run_without_xml(&self) {
        let target = Registers::new(self.arch, Access::Both).xml(TargetDescriptionXml::Disabled);
        let mut expected = target.list();
        // may have numbers that LLDB can't deal with
        expected.retain(|reg| !reg.on_demand);
        let mut s = self.connect(Client::Lldb, target, false);
        self.check(&mut s, Client::Lldb, &expected);
    }

    #[track_caller]
    fn run(&self, client: Client, access: Access) {
        let target = Registers::new(self.arch, access);
        let mut expected = target.list();
        let mut s = self.connect(client, target, true);
        self.check(&mut s, client, &expected);

        // Other registers must stay unchanged even when the debugger writes all
        // registers in bulk.
        let gpr = self.gpr;
        let reg = expected.iter_mut().find(|reg| reg.name == gpr).unwrap();
        reg.value.fill(0);
        match self.endian {
            Endian::Little => reg.value[..4].copy_from_slice(&0x1234_5678_u32.to_le_bytes()),
            Endian::Big => {
                let at = reg.value.len() - 4;
                reg.value[at..].copy_from_slice(&0x1234_5678_u32.to_be_bytes());
            }
        }
        let name = self.name(client, gpr);
        let reply = match client {
            Client::Gdb => {
                let reply = cmd!(s, "set ${name} = 0x12345678");
                s.run("flushregs");
                reply
            }
            Client::Lldb => cmd!(s, "register write {name} 0x12345678"),
        };
        match access {
            Access::Bulk => reply.calls(&["write_registers()"]),
            Access::Both => reply.calls(&[&format!("write_register({gpr}, {:02x?})", reg.value)]),
        };
        self.check(&mut s, client, &expected);
    }
}

fn mips64_names(name: &str) -> Option<&'static str> {
    match name {
        "r8" => Some("a4"),
        "r9" => Some("a5"),
        "r10" => Some("a6"),
        "r11" => Some("a7"),
        "r12" => Some("t0"),
        "r13" => Some("t1"),
        "r14" => Some("t2"),
        "r15" => Some("t3"),
        _ => mips_names(name),
    }
}

fn mips_names(name: &str) -> Option<&'static str> {
    const GPRS: [&str; 32] = [
        "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6",
        "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp",
        "s8", "ra",
    ];
    let num: usize = name.strip_prefix('r')?.parse().ok()?;
    GPRS.get(num).copied()
}

/// Verify GDB's fallback register layouts when the target omits register
/// descriptions.
#[test]
fn without_description() {
    #[track_caller]
    fn check<A: Arch + Copy + Send + 'static>(test: Test<A>, unknown: &[&str]) {
        let name = test.arch.architecture().unwrap().to_owned();
        for xml in [
            TargetDescriptionXml::ArchOnly,
            TargetDescriptionXml::Disabled,
        ] {
            let target = Registers::new(test.arch, Access::Both).xml(xml);
            let mut expected = target.list();
            let mut s = Session::registers(Client::Gdb, target);
            if test.endian == Endian::Big {
                s.run("set endian big");
            }
            for cmd in test.gdb_setup {
                s.run(cmd);
            }
            if xml == TargetDescriptionXml::Disabled {
                s.run(&format!("set architecture {name}"));
            }
            s.connect();
            expected.retain(|reg| !unknown.contains(&reg.name.as_str()));
            test.check(&mut s, Client::Gdb, &expected);
        }
    }
    check(Test::new(Armv4tFpa, "armv4t", "r3"), &[]);
    check(Test::new(X86_64::BASE, "x86_64", "rbx"), &[]);
    check(Test::new(X86::BASE, "i386", "ebx"), &[]);
    check(Test::new(AArch64::BASE, "aarch64", "x7"), &[]);
    // GDB detects on-demand registers from the length of `g`
    let fpu = Include::OnDemand;
    check(
        Test::new(
            AArch64 {
                fpu,
                ..AArch64::BASE
            },
            "aarch64",
            "x7",
        ),
        &[],
    );
    check(Test::new(Riscv32::BASE, "riscv32", "a3"), &[]);
    check(Test::new(Riscv64::BASE, "riscv64", "a3"), &[]);
    let ppc = Test::new(PowerPc32::BASE, "powerpc", "r9");
    check(
        Test {
            endian: Endian::Big,
            ..ppc
        },
        &[],
    );
    let mips = Test {
        endian: Endian::Big,
        gdb_name: Some(mips_names),
        ..Test::new(Mips32::BASE, "mips", "r9")
    };
    // goes by `sr`, `bad`, and `fsr`
    let unknown = ["status", "badvaddr", "fcsr"];
    check(mips, &unknown);
    let mips64 = Test {
        endian: Endian::Big,
        gdb_setup: &["set mips abi n64"],
        gdb_name: Some(mips64_names),
        ..Test::new(Mips64::BASE, "mips64", "r9")
    };
    check(mips64, &unknown);
}

/// GDB doesn't support target descriptions for MSP430 and expects 32-bit wire
/// registers even though it only displays 16 bits.
///
/// Skipped when GDB was built without MSP430 support (e.g: Ubuntu 24.04).
#[test]
fn msp430() {
    #[track_caller]
    fn check<A: Arch + Send + 'static>(arch: A) {
        let target = Registers::new(arch, Access::Bulk);
        let expected = target.list();
        let mut s = Session::registers(Client::Gdb, target);
        s.connect();
        for reg in expected {
            let val = u32::from_le_bytes(reg.value.try_into().unwrap());
            assert_eq!(
                s.eval(&format!("${}", reg.name)),
                val & 0xffff,
                "{}",
                reg.name
            );
        }
    }
    let mut s = Session::registers(Client::Gdb, Registers::new(Msp430, Access::Bulk));
    if !gdb_supports(&mut s, "msp430") {
        // unlike `eprintln!`, this shows up even if the test passes
        let _ = writeln!(
            std::io::stderr(),
            "warning: skipping `arches::msp430`, as this build of GDB doesn't support the MSP430"
        );
        return;
    }
    check(Msp430);
    check(Msp430X);
}

/// On-demand registers require `SingleRegisterAccess`.
#[test]
fn missing_single_register_access() {
    let arch = AArch64 {
        fpu: Include::OnDemand,
        ..AArch64::BASE
    };
    for client in [Client::Gdb, Client::Lldb] {
        let mut s = Session::registers(client, Registers::new(arch, Access::Bulk));
        let e = s.connect_error();
        assert!(e.contains("`SingleRegisterAccess`"), "{e}");
    }
}

macro_rules! arches {
    ($($(#[$attr:meta])* $name:ident $(($access:ident))?: $test:expr;)*) => {$(
        $(#[$attr])*
        mod $name {
            use super::*;

            arches! { @$($access)? $test }
        }
    )*};
    (@ $test:expr) => {
        arches! { @on_demand $test }
        arches! { @test $test,
            gdb_bulk(Gdb, Bulk)
            lldb_bulk(Lldb, Bulk)
        }
    };
    // some of the registers are only accessible one at a time
    (@on_demand $test:expr) => {
        arches! { @test $test,
            gdb(Gdb, Both)
            lldb(Lldb, Both)
        }

        #[test]
        fn lldb_without_xml() {
            $test.run_without_xml();
        }
    };
    (@test $test:expr, $($name:ident($client:ident, $access:ident))*) => {$(
        #[test]
        fn $name() {
            $test.run(Client::$client, Access::$access);
        }
    )*};
}

/// Unsorted list mixing standard and custom CSRs.
const CSRS: &[(Csr, &str)] = &[
    (Csr(0x7c0), "custom"),
    (Csr(0x300), "mstatus"),
    (Csr(0x342), "mcause"),
];

/// Roughly the number of system registers present on real AArch64 cores.
fn system_registers() -> &'static [(SystemReg, &'static str)] {
    let regs = (0..800).map(|i| {
        let reg = SystemReg::new(3, (i / 128) as u8, (i / 8 % 16) as u8, 7, (i % 8) as u8);
        (reg, &*format!("SYSTEM_REGISTER_{i}").leak())
    });
    regs.collect::<Vec<_>>().leak()
}

arches! {
    armv4t: Test::new(Armv4t, "armv4t", "r3");
    armv4t_fpa: Test::new(Armv4tFpa, "armv4t", "r3");

    x86_64_sse: Test::new(X86_64::BASE, "x86_64", "rbx");
    /// There's a gap where `orig_rax`, `fs_base`, and `gs_base` would be.
    x86_64_avx: Test::new(X86_64 { simd: Simd::Avx, ..X86_64::BASE }, "x86_64", "r12");
    x86_64_avx512: Test::new(
        X86_64 { simd: Simd::Avx512, segment_bases: true, orig_rax: true, ..X86_64::BASE },
        "x86_64", "rcx",
    );
    x86_64_avx_on_demand(on_demand): Test::new(
        X86_64 { simd: Simd::Avx512, avx_on_demand: true, ..X86_64::BASE },
        "x86_64", "rcx",
    );
    x86_x87: Test::new(X86::BASE, "i386", "ebx");
    x86_avx: Test::new(X86 { simd: Simd::Avx, ..X86::BASE }, "i386", "ebx");

    aarch64: Test::new(AArch64::BASE, "aarch64", "x7");
    aarch64_fpu: Test::new(AArch64 { fpu: Include::Yes, ..AArch64::BASE }, "aarch64", "x7");
    /// Target description spans multiple packets and most registers are
    /// on-demand.
    aarch64_everything(on_demand): Test::new(
        AArch64 { fpu: Include::OnDemand, system_registers: system_registers() },
        "aarch64", "x7",
    );

    riscv32: Test { lldb_needs_arch: true, ..Test::new(Riscv32::BASE, "riscv32", "a3") };
    riscv32_f(on_demand): Test {
        lldb_needs_arch: true,
        ..Test::new(
            Riscv32 { flen: Flen::F, csrs: CSRS, privilege: true, ..Riscv32::BASE },
            "riscv32", "a3",
        )
    };
    riscv64_d: Test {
        lldb_needs_arch: true,
        ..Test::new(Riscv64 { flen: Flen::D, ..Riscv64::BASE }, "riscv64", "a3")
    };

    mips: Test {
        endian: Endian::Big,
        gdb_name: Some(mips_names),
        ..Test::new(Mips32::BASE, "mips", "r9")
    };
    mips_dsp: Test {
        endian: Endian::Big,
        gdb_name: Some(mips_names),
        ..Test::new(Mips32 { dsp: true, ..Mips32::BASE }, "mips", "r9")
    };
    mipsel_dsp: Test {
        lldb_needs_arch: true,
        gdb_name: Some(mips_names),
        ..Test::new(Mips::<u32_le> { dsp: true, ..Mips::BASE }, "mipsel", "r9")
    };
    mips64: Test {
        endian: Endian::Big,
        // GDB defaults to 32-bit ABI without an executable
        gdb_setup: &["set mips abi n64"],
        lldb_needs_arch: true,
        gdb_name: Some(mips64_names),
        ..Test::new(Mips64::BASE, "mips64", "r9")
    };

    powerpc: Test {
        endian: Endian::Big,
        lldb_needs_arch: true,
        ..Test::new(PowerPc32::BASE, "powerpc", "r9")
    };
    powerpc_altivec: Test {
        endian: Endian::Big,
        lldb_needs_arch: true,
        ..Test::new(PowerPc32 { altivec: Include::Yes }, "powerpc", "r9")
    };
    powerpc_altivec_on_demand(on_demand): Test {
        endian: Endian::Big,
        lldb_needs_arch: true,
        ..Test::new(PowerPc32 { altivec: Include::OnDemand }, "powerpc", "r9")
    };
}

/// Check that `Arch::Registers` fields match what GDB thinks each register is.
#[track_caller]
fn view<A: Arch + Send + 'static>(
    arch: A,
    gdb_setup: &[&str],
    set: &[&str],
    inspect: fn(A::Registers<'_>) -> String,
    expected: &str,
) {
    let target = Registers::new(arch, Access::Bulk).inspect(inspect);
    let mut s = Session::registers(Client::Gdb, target);
    for cmd in gdb_setup {
        s.run(cmd);
    }
    s.connect();
    let (last, rest) = set.split_last().unwrap();
    for expr in rest {
        s.run(&format!("set {expr}"));
    }
    s.run(&format!("set {last}"))
        .calls(&[&format!("write_registers({expected})")]);
}

#[test]
fn view_x86_64() {
    view(
        X86_64 {
            simd: Simd::Avx512,
            segment_bases: true,
            ..X86_64::BASE
        },
        &[],
        &[
            "$rbx = 1",
            "$rip = 0x123456789a",
            "$st1 = 1.5",
            "$xmm3.uint128 = 2",
            "$gs_base = 3",
            "$ymm3h = 4",
            "$k7 = 5",
        ],
        |regs| {
            assert!(regs.linux.is_none());
            format!(
                "{:#x}, {:#x}, {:02x?}, {:#x}, {:#x}, {:#x}, {:#x}",
                regs.core.rbx,
                regs.core.rip,
                regs.core.st[1],
                regs.sse.unwrap().xmm[3],
                regs.segments.unwrap().gs_base,
                regs.avx.bulk().unwrap().ymmh[3],
                regs.avx512.bulk().unwrap().k[7],
            )
        },
        "0x1, 0x123456789a, Bytes([00, 00, 00, 00, 00, 00, 00, c0, ff, 3f]), 0x2, 0x3, 0x4, 0x5",
    );
}

#[test]
fn view_aarch64() {
    view(
        AArch64 {
            fpu: Include::Yes,
            ..AArch64::BASE
        },
        &[],
        &[
            "$x30 = 1",
            "$sp = 0x1000",
            "$pc = 0x2000",
            "$cpsr = 0x3c5",
            "$v31.q.u[0] = 2",
            "$fpcr = 3",
        ],
        |regs| {
            let (core, fpu) = (regs.core, regs.fpu.bulk().unwrap());
            format!(
                "{:#x}, {:#x}, {:#x}, {:#x}, {:#x}, {:#x}",
                core.x[30], core.sp, core.pc, core.cpsr, fpu.v[31], fpu.fpcr
            )
        },
        "0x1, 0x1000, 0x2000, 0x3c5, 0x2, 0x3",
    );
}

#[test]
fn view_riscv64() {
    view(
        Riscv64 {
            flen: Flen::D,
            ..Riscv64::BASE
        },
        &[],
        &["$sp = 0x1000", "$fa0 = 1.0", "$pc = 0x2000"],
        |regs| {
            assert!(regs.f32.is_none());
            let (core, fpu) = (regs.core, regs.f64.unwrap());
            format!("{:#x}, {:#x}, {:#x}", core.x[2], fpu.f[10], core.pc)
        },
        "0x1000, 0x3ff0000000000000, 0x2000",
    );
}

#[test]
fn view_mips() {
    view(
        Mips32 {
            dsp: true,
            ..Mips32::BASE
        },
        &["set endian big"],
        &["$sp = 0x1000", "$hi1 = 0x1234", "$pc = 0x2000"],
        |regs| {
            let (core, dsp) = (regs.core, regs.dsp.unwrap());
            format!("{:#x}, {:#x}, {:#x}", core.r[29], dsp.hi1, core.pc)
        },
        "0x1000, 0x1234, 0x2000",
    );
}

/// GDB recognizes standard CSRs and `priv`, and accepts custom CSRs.
#[test]
fn riscv_system_registers() {
    let arch = Riscv32 {
        csrs: CSRS,
        privilege: true,
        ..Riscv32::BASE
    };
    let mut s = Session::registers(Client::Gdb, Registers::new(arch, Access::Both));
    s.connect();
    let names = |s: &mut Session, cmd| {
        let out = s.run(cmd).output;
        let names = out.lines().filter_map(|line| line.split(' ').next());
        names.map(Into::into).collect::<Vec<String>>()
    };
    let system = names(&mut s, "info registers system");
    assert_eq!(system, ["mstatus", "mcause", "priv", "custom"]);
    // not fetched here since they are on-demand
    let general = names(&mut s, "info registers");
    assert!(general.contains(&"pc".into()));
    assert!(!general.iter().any(|name| system.contains(name)));

    s.run("set $priv = 3")
        .calls(&["write_register(priv, [03])"]);
    cmd!(s, "info registers priv").prints("prv:3 [Machine]");
}

/// On AArch64, GDB has no special handling for system registers: `info
/// registers` includes them all.
#[test]
fn aarch64_system_registers() {
    const SCTLR_EL1: SystemReg = SystemReg::new(3, 0, 1, 0, 0);
    let arch = AArch64 {
        system_registers: &[(SCTLR_EL1, "SCTLR_EL1")],
        ..AArch64::BASE
    };
    let mut s = Session::registers(Client::Gdb, Registers::new(arch, Access::Both));
    s.connect();
    for cmd in ["info registers", "info registers system"] {
        let out = s.run(cmd).output;
        assert!(out.contains("SCTLR_EL1 "), "{out}");
    }

    assert!(is_saved(&mut s, "x0"));
    assert!(!is_saved(&mut s, "SCTLR_EL1"));
}

/// Check whether GDB saves/restores `name` around inferior function calls
/// (members of the `save` and `restore` register groups).
#[track_caller]
fn is_saved(s: &mut Session, name: &str) -> bool {
    let out = s.run("maint print register-groups").output;
    let line = (out.lines())
        .find(|line| line.split_whitespace().next() == Some(name))
        .unwrap_or_else(|| panic!("`{name}` isn't in here: {out}"));
    let groups: Vec<_> = line.split([' ', ',']).collect();
    let (save, restore) = (groups.contains(&"save"), groups.contains(&"restore"));
    assert_eq!(save, restore, "{line}");
    save
}

/// `save_restore = false` applies per field even between same-typed neighbors.
#[test]
fn save_restore() {
    #[registers(feature = "vendor.timer")]
    struct Timer {
        #[reg(num = 100)]
        limit: u64_le,
        #[reg(save_restore = false)]
        count: u64_le,
        control: u64_le,
    }

    #[derive(Debug, RegisterView)]
    struct CustomRegisters<'a> {
        #[expect(dead_code)] // only GDB cares about these
        core: &'a mut AArch64Core,
        timer: OnDemandBlock<Timer>,
    }

    struct Custom;

    impl TypedArch for Custom {
        type Usize = u64;
        type BreakpointKind = usize;
        type Registers<'a> = CustomRegisters<'a>;

        fn architecture(&self) -> Option<&str> {
            Some("aarch64")
        }
    }

    gdbstub::arch::validate(&Custom).unwrap();
    let mut s = Session::registers(Client::Gdb, Registers::new(Custom, Access::Both));
    s.connect();
    let saved = ["limit", "count", "control"].map(|name| is_saved(&mut s, name));
    assert_eq!(saved, [true, false, true]);
}

/// Runtime-defined architecture via `GenericArch`.
#[test]
fn generic() {
    let arch = || {
        let core = (0..32)
            .map(|i| GenericRegister::new(i, format!("x{i}"), 64))
            .chain([GenericRegister::new(32, "pc", 64)]);
        let bytes = Type::vector("bytes", &Type::U8, 32);
        GenericArch::new(Some("riscv:rv64"))
            .with_feature("org.gnu.gdb.riscv.cpu", core)
            .with_on_demand_feature(
                "vendor.custom",
                [
                    GenericRegister::new(100, "secret", 8),
                    GenericRegister::new(0x7000, "wide", 256).with_type(bytes),
                    GenericRegister::new(0x7001, "counter", 16),
                ],
            )
    };
    gdbstub::arch::validate(&arch()).unwrap();
    for client in [Client::Gdb, Client::Lldb] {
        let target = Registers::new(arch(), Access::Both);
        let expected = target.list();
        let mut s = Session::registers(client, target);
        if client == Client::Lldb {
            s.run("settings set target.default-arch riscv64");
        }
        s.connect();
        let actual = read_all(&mut s, client, Endian::Little, true);
        for reg in expected {
            // GDB prints ABI names for `x0`..`x31`
            if let Some(actual) = actual.get(&reg.name) {
                assert_eq!(*actual, reg.value, "{}", reg.name);
            } else {
                assert!(reg.name.starts_with('x'), "{} is missing", reg.name);
            }
        }
        match client {
            Client::Gdb => cmd!(s, "set $counter = 0x1234"),
            Client::Lldb => cmd!(s, "register write counter 0x1234"),
        }
        .calls(&["write_register(counter, [34, 12])"]);
    }
}

/// Exercises every custom [`Type`] variant (flags, vector, union, struct).
struct Types;

impl Arch for Types {
    type Usize = u64;
    type Registers<'a> = &'a mut [u8];
    type Register<'a> = (u16, &'a mut [u8]);
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        Some("riscv:rv64")
    }

    fn describe_registers(&self, table: &mut RegisterTable<'_>) {
        static FLAGS: Type<'_> = Type::flags(
            "status_flags",
            4,
            &[
                Bits::range("EL", 2, 3),
                Bits::flag("I", 7),
                Bits::flag("Z", 30),
            ],
        );
        static UNION: Type<'_> = Type::union(
            "vector",
            &[
                ("f32", &Type::vector("v4f", &Type::F32, 4)),
                ("u64", &Type::vector("v2u", &Type::U64, 2)),
            ],
        );
        static STRUCT: Type<'_> = Type::structure("pair", &[("a", &Type::U32), ("b", &Type::I32)]);

        let x: Vec<_> = (0..32).map(|i| format!("x{i}")).collect();
        table.feature(&Feature {
            name: "org.gnu.gdb.riscv.cpu",
            regs: &[
                Regs::new(0, &x.join(" "), 64),
                Regs::new(32, "pc", 64).with_type(&Type::CODE_PTR),
            ],
        });
        table.feature(&Feature {
            name: "types",
            regs: &[
                Regs::new(100, "flags", 32).with_type(&FLAGS),
                Regs::new(101, "union", 128).with_type(&UNION),
                Regs::new(102, "struct", 64).with_type(&STRUCT),
            ],
        });
    }

    fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<&'a mut [u8]> {
        Some(buf)
    }

    fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<(u16, &'a mut [u8])> {
        Some((num, buf))
    }
}

#[test]
fn types() {
    gdbstub::arch::validate(&Types).unwrap();
    let mut s = Session::registers(Client::Gdb, Registers::new(Types, Access::Both));
    s.connect();
    transcript!(
        s,
        "
        > set $flags = 0x40000088
        > print $flags
        [ EL=2 I Z ]
        > set $union.u64[1] = 0
        > set $union.f32[0] = 1.0
        > set $union.f32[1] = 0.5
        > print $union
        {{f32 = {{1, 0.5, 0, 0}}, u64 = {{4539628425454813184, 0}}}}
        > set $struct.a = 1
        > set $struct.b = -2
        > print $struct
        {{a = 1, b = -2}}
        "
    );
}
