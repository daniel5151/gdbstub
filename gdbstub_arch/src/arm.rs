//! Implementations for various ARM architectures.

use gdbstub::arch::Type;
use gdbstub::arch::typed::Bytes;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_le;

/// 32-bit ARM core registers.
// https://github.com/bminor/binutils-gdb/blob/master/gdb/features/arm/arm-core.xml
#[registers(feature = "org.gnu.gdb.arm.core")]
pub struct ArmCore {
    /// General purpose registers.
    #[reg(type = Type::U32)]
    pub r: [u32_le; 13],
    /// Stack Pointer (R13)
    #[reg(type = Type::DATA_PTR)]
    pub sp: u32_le,
    /// Link Register (R14)
    pub lr: u32_le,
    /// Program Counter (R15)
    #[reg(type = Type::CODE_PTR)]
    pub pc: u32_le,
    /// Current Program Status Register
    // 16-24 used to be the FPA registers
    #[reg(num = 25)]
    pub cpsr: u32_le,
}

/// 32-bit ARM registers.
#[derive(Debug, RegisterView)]
pub struct ArmRegisters<'a> {
    /// Core registers.
    pub core: &'a mut ArmCore,
}

/// Implements `Arch` for ARMv4T
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Armv4t;

/// ARM-specific breakpoint kinds.
///
/// [E.5.1.1 ARM Breakpoint Kinds](https://sourceware.org/gdb/current/onlinedocs/gdb/ARM-Breakpoint-Kinds.html#ARM-Breakpoint-Kinds)
#[derive(Debug)]
pub enum ArmBreakpointKind {
    /// 16-bit Thumb mode breakpoint.
    Thumb16,
    /// 32-bit Thumb mode (Thumb-2) breakpoint.
    Thumb32,
    /// 32-bit ARM mode breakpoint.
    Arm32,
}

impl gdbstub::arch::BreakpointKind for ArmBreakpointKind {
    fn from_usize(kind: usize) -> Option<Self> {
        let kind = match kind {
            2 => ArmBreakpointKind::Thumb16,
            3 => ArmBreakpointKind::Thumb32,
            4 => ArmBreakpointKind::Arm32,
            _ => return None,
        };
        Some(kind)
    }
}

impl TypedArch for Armv4t {
    type Usize = u32;
    type Registers<'a> = ArmRegisters<'a>;
    type BreakpointKind = ArmBreakpointKind;

    fn architecture(&self) -> Option<&str> {
        Some("armv4t")
    }
}

/// Implements `Arch` for ARMv4T, including the FPA coprocessor registers.
///
/// Unless the target sends a full register description, GDB assumes `armv4t`
/// always has FPA registers regardless of whether the hardware actually does.
/// If your target omits register descriptions (see [`TargetDescriptionXml`]),
/// use this instead of [`Armv4t`] (you can leave the FPA fields unset).
///
/// [`TargetDescriptionXml`]: gdbstub::target::TargetDescriptionXml
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Armv4tFpa;

/// 32-bit ARM core registers + the FPA coprocessor.
#[registers(feature = "org.gnu.gdb.arm.core")]
pub struct ArmFpaCore {
    /// General purpose registers.
    #[reg(type = Type::U32)]
    pub r: [u32_le; 13],
    /// Stack Pointer (R13)
    #[reg(type = Type::DATA_PTR)]
    pub sp: u32_le,
    /// Link Register (R14)
    pub lr: u32_le,
    /// Program Counter (R15)
    #[reg(type = Type::CODE_PTR)]
    pub pc: u32_le,
    /// FPA registers.
    #[reg(type = Type::F96, feature = "org.gnu.gdb.arm.fpa")]
    pub f: [Bytes<12>; 8],
    /// FPA status register.
    #[reg(feature = "org.gnu.gdb.arm.fpa")]
    pub fps: u32_le,
    /// Current Program Status Register
    pub cpsr: u32_le,
}

/// 32-bit ARM registers + the FPA coprocessor.
#[derive(Debug, RegisterView)]
pub struct ArmFpaRegisters<'a> {
    /// Core registers.
    pub core: &'a mut ArmFpaCore,
}

impl TypedArch for Armv4tFpa {
    type Usize = u32;
    type Registers<'a> = ArmFpaRegisters<'a>;
    type BreakpointKind = ArmBreakpointKind;

    fn architecture(&self) -> Option<&str> {
        Some("armv4t")
    }
}
