//! Implementations for the TI-MSP430 family of MCUs.

use gdbstub::arch::Role;
use gdbstub::arch::Type;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_le;

/// Implements `Arch` for standard 16-bit TI-MSP430 MCUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Msp430;

/// Implements `Arch` for 20-bit TI-MSP430 MCUs (CPUX).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Msp430X;

/// TI-MSP430 registers.
///
/// GDB expects 32-bit register slots on the wire even for 16-bit MCUs.
// GDB doesn't support target descriptions for the MSP430. See
// https://github.com/bminor/binutils-gdb/blob/master/gdb/msp430-tdep.c
#[registers(feature = "org.gnu.gdb.msp430.core")]
pub struct Msp430Core {
    /// Program Counter (R0)
    #[reg(type = Type::CODE_PTR, role = Role::PC)]
    pub pc: u32_le,
    /// Stack Pointer (R1)
    #[reg(type = Type::DATA_PTR, role = Role::SP)]
    pub sp: u32_le,
    /// Status Register (R2)
    pub sr: u32_le,
    /// Constant Generator (R3)
    pub cg: u32_le,
    /// General Purpose Registers (R4-R15)
    #[reg(names = "r{4..}")]
    pub r: [u32_le; 12],
}

impl TypedArch for Msp430 {
    type Usize = u16;
    type BreakpointKind = usize;
    type Registers<'a> = &'a mut Msp430Core;

    fn architecture(&self) -> Option<&str> {
        Some("msp430")
    }
}

impl TypedArch for Msp430X {
    type Usize = u32;
    type BreakpointKind = usize;
    type Registers<'a> = &'a mut Msp430Core;

    fn architecture(&self) -> Option<&str> {
        Some("msp430X")
    }
}
