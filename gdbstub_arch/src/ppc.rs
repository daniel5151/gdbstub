//! Implementations for various PowerPC architectures.

use crate::Include;
use gdbstub::arch::Type;
use gdbstub::arch::typed::MaybeOnDemand;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_be;
use gdbstub::arch::typed::u64_be;
use gdbstub::arch::typed::u128_be;

/// Implements `Arch` for 32-bit PowerPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerPc32 {
    /// AltiVec SIMD registers (512+ bytes in total - consider marking them
    /// [`Include::OnDemand`] on memory-constrained targets).
    pub altivec: Include,
}

impl PowerPc32 {
    /// Core and FPU registers only.
    pub const BASE: PowerPc32 = PowerPc32 {
        altivec: Include::No,
    };
}

/// 32-bit PowerPC core and FPU registers.
// https://github.com/bminor/binutils-gdb/tree/master/gdb/features/rs6000
#[registers(feature = "org.gnu.gdb.power.core")]
pub struct PowerPcCore {
    /// General purpose registers
    #[reg(type = Type::U32)]
    pub r: [u32_be; 32],
    /// Floating Point registers
    #[reg(type = Type::F64, feature = "org.gnu.gdb.power.fpu")]
    pub f: [u64_be; 32],
    /// Program counter
    #[reg(type = Type::CODE_PTR)]
    pub pc: u32_be,
    /// Machine state
    #[reg(type = Type::U32)]
    pub msr: u32_be,
    /// Condition register
    #[reg(type = Type::U32)]
    pub cr: u32_be,
    /// Link register
    #[reg(type = Type::CODE_PTR)]
    pub lr: u32_be,
    /// Count register
    #[reg(type = Type::U32)]
    pub ctr: u32_be,
    /// Integer exception register
    #[reg(type = Type::U32)]
    pub xer: u32_be,
    /// Floating-point status and control register
    #[reg(group = "float", feature = "org.gnu.gdb.power.fpu")]
    pub fpscr: u32_be,
}

/// PowerPC AltiVec registers.
#[registers(feature = "org.gnu.gdb.power.altivec")]
pub struct PowerPcAltivec {
    /// Vector registers
    #[reg(num = 71, type = VECTOR)]
    pub vr: [u128_be; 32],
    /// Vector status and control register
    #[reg(group = "vector")]
    pub vscr: u32_be,
    /// Vector context save register
    #[reg(group = "vector")]
    pub vrsave: u32_be,
}

static VECTOR: Type<'_> = Type::union(
    "vec128",
    &[
        ("uint128", &Type::U128),
        ("v4_float", &Type::vector("v4f", &Type::F32, 4)),
        ("v4_int32", &Type::vector("v4i32", &Type::I32, 4)),
        ("v8_int16", &Type::vector("v8i16", &Type::I16, 8)),
        ("v16_int8", &Type::vector("v16i8", &Type::I8, 16)),
    ],
);

/// 32-bit PowerPC registers.
#[derive(Debug, RegisterView)]
#[view(arch = PowerPc32)]
pub struct PowerPcRegisters<'a> {
    /// Core and FPU registers.
    pub core: &'a mut PowerPcCore,
    /// AltiVec registers.
    #[view(include = |cpu| cpu.altivec)]
    pub altivec: MaybeOnDemand<&'a mut PowerPcAltivec>,
}

impl TypedArch for PowerPc32 {
    type Usize = u32;
    type Registers<'a> = PowerPcRegisters<'a>;
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        Some("powerpc:common")
    }
}
