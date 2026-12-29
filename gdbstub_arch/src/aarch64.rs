//! Implementation for the [AArch64](https://developer.arm.com/documentation/102374)
//! ARM architecture.
//!
//! See PR [#109](https://github.com/daniel5151/gdbstub/pull/109) for more info.
//!
//! *Note*: doesn't support the AArch32 execution mode.

use crate::Include;
use gdbstub::arch::Bits;
use gdbstub::arch::Type;
use gdbstub::arch::typed::MaybeOnDemand;
use gdbstub::arch::typed::OnDemandById;
use gdbstub::arch::typed::RegisterId;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_le;
use gdbstub::arch::typed::u64_le;
use gdbstub::arch::typed::u128_le;

/// Implements `Arch` for ARM AArch64.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AArch64 {
    /// Floating-point and SIMD registers (512+ bytes in total - consider
    /// marking them [`Include::OnDemand`] on memory-constrained targets).
    pub fpu: Include,
    /// System registers paired with their names. Always accessed [on demand].
    ///
    /// Debuggers only see the registers listed here. Because there are hundreds
    /// of system registers and implementations vary by CPU, targets list only
    /// the ones they expose. See [`SystemReg`] for an example.
    ///
    /// Keep in mind that GDB's `info registers` reads _every_ listed system
    /// register _one by one_, so very large lists will slow it down. If you
    /// only need occasional ad-hoc access to a large number of system
    /// registers, consider exposing them via a custom [`MonitorCmd`]
    /// instead of bloating this list!
    ///
    /// [on demand]: gdbstub::arch::RegisterTable#on-demand-registers
    /// [`MonitorCmd`]: gdbstub::target::ext::monitor_cmd::MonitorCmd
    pub system_registers: &'static [(SystemReg, &'static str)],
}

impl AArch64 {
    /// Core registers only.
    pub const BASE: AArch64 = AArch64 {
        fpu: Include::No,
        system_registers: &[],
    };
}

/// Identifies an AArch64 system register (accessed via `MRS`/`MSR`).
///
/// ```
/// use gdbstub_arch::aarch64::{AArch64, AArch64Register, SystemReg};
///
/// const SCTLR_EL1: SystemReg = SystemReg::new(3, 0, 1, 0, 0);
/// // specific to certain CPUs, such as the Cortex-A76
/// const CPUACTLR_EL1: SystemReg = SystemReg::new(3, 0, 15, 1, 0);
///
/// const ARCH: AArch64 = AArch64 {
///     system_registers: &[
///         (SCTLR_EL1, "SCTLR_EL1"),
///         (CPUACTLR_EL1, "CPUACTLR_EL1"),
///     ],
///     ..AArch64::BASE
/// };
///
/// fn read_register(reg: AArch64Register<'_>) {
///     match reg {
///         AArch64Register::System(SCTLR_EL1, val) => val.set(0x30d0_0980),
///         // ...
/// #         _ => {}
///     }
/// }
/// # gdbstub::arch::validate(&ARCH).unwrap();
/// ```
///
/// # Finding registers
///
/// - [Arm Architecture Registers](https://support.arm.com/documentation/ddi0601/latest/)
///   documents all architectural system registers.
/// - [`arch/arm64/tools/sysreg`](https://github.com/torvalds/linux/blob/master/arch/arm64/tools/sysreg)
///   in the Linux kernel lists them in an easy-to-parse format, with fields in
///   the same order as [`SystemReg::new`].
/// - Implementation-defined registers are documented in each CPU's Technical
///   Reference Manual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemReg(
    /// Encoded register ID: `op0:2, op1:3, CRn:4, CRm:4, op2:3` (MSB first),
    /// matching KVM's encoding.
    pub u16,
);

impl SystemReg {
    /// Construct from `S<op0>_<op1>_C<crn>_C<crm>_<op2>`.
    ///
    /// Intended for use in `const` items so slices of system registers can be
    /// `'static`.
    ///
    /// # Panics
    ///
    /// Panics if any field is out of range or `op0` isn't 2 or 3 (which becomes
    /// a compile-time error in `const` context).
    pub const fn new(op0: u8, op1: u8, crn: u8, crm: u8, op2: u8) -> SystemReg {
        assert!(op0 == 2 || op0 == 3, "`op0` is either 2 or 3");
        assert!(op1 < 8, "`op1` is less than 8");
        assert!(crn < 16, "`crn` is less than 16");
        assert!(crm < 16, "`crm` is less than 16");
        assert!(op2 < 8, "`op2` is less than 8");
        SystemReg(
            (op0 as u16) << 14
                | (op1 as u16) << 11
                | (crn as u16) << 7
                | (crm as u16) << 3
                | op2 as u16,
        )
    }
}

impl RegisterId for SystemReg {
    const FEATURE: &'static str = "org.rust.gdb.arm.sys.regs";
    const GROUP: &'static str = "system";

    // `op0` is at least 2, so this can't clash with any of the other registers
    fn num(self) -> u16 {
        self.0
    }
}

/// AArch64 core registers.
// https://github.com/bminor/binutils-gdb/blob/master/gdb/features/aarch64-core.xml
#[registers(feature = "org.gnu.gdb.aarch64.core")]
pub struct AArch64Core {
    /// General purpose registers.
    pub x: [u64_le; 31],
    /// Stack Pointer
    #[reg(type = Type::DATA_PTR)]
    pub sp: u64_le,
    /// Program Counter
    #[reg(type = Type::CODE_PTR)]
    pub pc: u64_le,
    /// Process State (Pseudo-Register)
    #[reg(type = CPSR)]
    pub cpsr: u32_le,
}

/// AArch64 floating point and SIMD registers.
// https://github.com/bminor/binutils-gdb/blob/master/gdb/features/aarch64-fpu.xml
#[registers(feature = "org.gnu.gdb.aarch64.fpu")]
pub struct AArch64Fpu {
    /// SIMD & FP registers.
    #[reg(num = 34, type = VECTOR)]
    pub v: [u128_le; 32],
    /// Floating-point Status Register
    #[reg(type = FPSR)]
    pub fpsr: u32_le,
    /// Floating-point Control Register
    #[reg(type = FPCR)]
    pub fpcr: u32_le,
}

/// AArch64 registers.
///
/// System registers are always on-demand, so they're only accessible via
/// [`AArch64Register::System`].
#[derive(Debug, RegisterView)]
#[view(arch = AArch64)]
pub struct AArch64Registers<'a> {
    /// Core registers.
    pub core: &'a mut AArch64Core,
    /// Floating point and SIMD registers.
    #[view(include = |cpu| cpu.fpu)]
    pub fpu: MaybeOnDemand<&'a mut AArch64Fpu>,
    /// System registers.
    #[view(regs = |cpu| cpu.system_registers)]
    system: OnDemandById<SystemReg, u64_le>,
}

impl TypedArch for AArch64 {
    type Usize = u64;
    type Registers<'a> = AArch64Registers<'a>;
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        Some("aarch64")
    }
}

static CPSR: Type<'_> = Type::flags(
    "cpsr_flags",
    4,
    &[
        Bits::flag("SP", 0),
        Bits::range("EL", 2, 3),
        Bits::flag("nRW", 4),
        Bits::flag("F", 6),
        Bits::flag("I", 7),
        Bits::flag("A", 8),
        Bits::flag("D", 9),
        Bits::range("BTYPE", 10, 11),
        Bits::flag("SSBS", 12),
        Bits::flag("IL", 20),
        Bits::flag("SS", 21),
        Bits::flag("PAN", 22),
        Bits::flag("UAO", 23),
        Bits::flag("DIT", 24),
        Bits::flag("TCO", 25),
        Bits::flag("V", 28),
        Bits::flag("C", 29),
        Bits::flag("Z", 30),
        Bits::flag("N", 31),
    ],
);

static FPSR: Type<'_> = Type::flags(
    "fpsr_flags",
    4,
    &[
        Bits::flag("IOC", 0),
        Bits::flag("DZC", 1),
        Bits::flag("OFC", 2),
        Bits::flag("UFC", 3),
        Bits::flag("IXC", 4),
        Bits::flag("IDC", 7),
        Bits::flag("QC", 27),
        Bits::flag("V", 28),
        Bits::flag("C", 29),
        Bits::flag("Z", 30),
        Bits::flag("N", 31),
    ],
);

static FPCR: Type<'_> = Type::flags(
    "fpcr_flags",
    4,
    &[
        Bits::flag("FIZ", 0),
        Bits::flag("AH", 1),
        Bits::flag("NEP", 2),
        Bits::flag("IOE", 8),
        Bits::flag("DZE", 9),
        Bits::flag("OFE", 10),
        Bits::flag("UFE", 11),
        Bits::flag("IXE", 12),
        Bits::flag("IDE", 15),
        Bits::flag("FZ16", 19),
        Bits::range("RMode", 22, 23),
        Bits::flag("FZ", 24),
        Bits::flag("DN", 25),
        Bits::flag("AHP", 26),
    ],
);

static VECTOR: Type<'_> = Type::union(
    "aarch64v",
    &[
        ("d", &VECTOR_D),
        ("s", &VECTOR_S),
        ("h", &VECTOR_H),
        ("b", &VECTOR_B),
        ("q", &VECTOR_Q),
    ],
);

static VECTOR_D: Type<'_> = Type::union(
    "vnd",
    &[
        ("f", &Type::vector("v2d", &Type::F64, 2)),
        ("u", &Type::vector("v2u", &Type::U64, 2)),
        ("s", &Type::vector("v2i", &Type::I64, 2)),
    ],
);

static VECTOR_S: Type<'_> = Type::union(
    "vns",
    &[
        ("f", &Type::vector("v4f", &Type::F32, 4)),
        ("u", &Type::vector("v4u", &Type::U32, 4)),
        ("s", &Type::vector("v4i", &Type::I32, 4)),
    ],
);

static VECTOR_H: Type<'_> = Type::union(
    "vnh",
    &[
        ("bf", &Type::vector("v8bf16", &Type::BF16, 8)),
        ("f", &Type::vector("v8f", &Type::F16, 8)),
        ("u", &Type::vector("v8u", &Type::U16, 8)),
        ("s", &Type::vector("v8i", &Type::I16, 8)),
    ],
);

static VECTOR_B: Type<'_> = Type::union(
    "vnb",
    &[
        ("u", &Type::vector("v16u", &Type::U8, 16)),
        ("s", &Type::vector("v16i", &Type::I8, 16)),
    ],
);

static VECTOR_Q: Type<'_> = Type::union(
    "vnq",
    &[
        ("u", &Type::vector("v1u", &Type::U128, 1)),
        ("s", &Type::vector("v1i", &Type::I128, 1)),
    ],
);
