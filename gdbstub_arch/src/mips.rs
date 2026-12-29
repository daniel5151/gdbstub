//! Implementations for the MIPS architecture.

use core::marker::PhantomData;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::Word;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_be;
use gdbstub::arch::typed::u64_be;

/// MIPS-specific breakpoint kinds.
///
/// Extracted from the GDB documentation at
/// [E.5.1.1 MIPS Breakpoint Kinds](https://sourceware.org/gdb/current/onlinedocs/gdb/MIPS-Breakpoint-Kinds.html#MIPS-Breakpoint-Kinds)
#[derive(Debug)]
pub enum MipsBreakpointKind {
    /// 16-bit MIPS16 mode breakpoint.
    Mips16,

    /// 16-bit microMIPS mode breakpoint.
    MicroMips16,

    /// 32-bit standard MIPS mode breakpoint.
    Mips32,

    /// 32-bit microMIPS mode breakpoint.
    MicroMips32,
}

impl gdbstub::arch::BreakpointKind for MipsBreakpointKind {
    fn from_usize(kind: usize) -> Option<Self> {
        let kind = match kind {
            2 => MipsBreakpointKind::Mips16,
            3 => MipsBreakpointKind::MicroMips16,
            4 => MipsBreakpointKind::Mips32,
            5 => MipsBreakpointKind::MicroMips32,
            _ => return None,
        };
        Some(kind)
    }
}

/// Implements `Arch` for MIPS. See [`Mips32`] and [`Mips64`].
///
/// Endianness is determined by `W` (e.g: use `Mips<u32_le>` for `mipsel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mips<W> {
    /// Include DSP module registers.
    pub dsp: bool,
    /// Register width and byte order.
    pub word: PhantomData<W>,
}

/// Implements `Arch` for big-endian 32-bit MIPS.
pub type Mips32 = Mips<u32_be>;

/// Implements `Arch` for big-endian 64-bit MIPS.
///
/// _Note:_ GDB only accepts this if it already knows the target uses a 64-bit
/// ABI (e.g: via `set mips abi n64` or from the binary being debugged). See
/// [daniel5151/gdbstub#97](https://github.com/daniel5151/gdbstub/issues/97).
pub type Mips64 = Mips<u64_be>;

impl<W> Mips<W> {
    /// Core and FPU registers only.
    pub const BASE: Self = Mips {
        dsp: false,
        word: PhantomData,
    };
}

/// MIPS core and FPU registers.
// https://github.com/bminor/binutils-gdb/tree/master/gdb/features
#[registers(feature = "org.gnu.gdb.mips.cpu")]
pub struct MipsCore<W: Word = u32_be> {
    /// General purpose registers.
    pub r: [W; 32],
    /// Status register (CP0 register 12)
    #[reg(feature = "org.gnu.gdb.mips.cp0")]
    pub status: W,
    /// Low half of a multiplication.
    pub lo: W,
    /// High half of a multiplication.
    pub hi: W,
    /// Bad Virtual Address register (CP0 register 8)
    #[reg(feature = "org.gnu.gdb.mips.cp0")]
    pub badvaddr: W,
    /// Exception Cause register (CP0 register 13)
    #[reg(feature = "org.gnu.gdb.mips.cp0")]
    pub cause: W,
    /// Program Counter
    pub pc: W,
    /// FPU registers.
    #[reg(type = W::FLOAT, feature = "org.gnu.gdb.mips.fpu")]
    pub f: [W; 32],
    /// Floating-point Control and Status register
    #[reg(group = "float", feature = "org.gnu.gdb.mips.fpu")]
    pub fcsr: W,
    /// Floating-point Implementation Register
    #[reg(group = "float", feature = "org.gnu.gdb.mips.fpu")]
    pub fir: W,
}

/// MIPS DSP registers.
#[registers(feature = "org.gnu.gdb.mips.dsp")]
pub struct MipsDsp<W: Word = u32_be> {
    /// High half of accumulator 1.
    #[reg(num = 72)]
    pub hi1: W,
    /// Low half of accumulator 1.
    pub lo1: W,
    /// High half of accumulator 2.
    pub hi2: W,
    /// Low half of accumulator 2.
    pub lo2: W,
    /// High half of accumulator 3.
    pub hi3: W,
    /// Low half of accumulator 3.
    pub lo3: W,
    /// DSP Control register.
    pub dspctl: W::U32,
}

/// MIPS registers.
#[derive(Debug, RegisterView)]
#[view(arch = Mips<W>)]
pub struct MipsRegisters<'a, W: Word> {
    /// Core and FPU registers.
    pub core: &'a mut MipsCore<W>,
    /// DSP registers.
    #[view(include = |cpu| cpu.dsp)]
    pub dsp: Option<&'a mut MipsDsp<W>>,
}

impl<W: Word> TypedArch for Mips<W> {
    type Usize = W::Usize;
    type Registers<'a> = MipsRegisters<'a, W>;
    type BreakpointKind = MipsBreakpointKind;

    fn architecture(&self) -> Option<&str> {
        Some(match W::BITS {
            32 => "mips",
            _ => "mips:isa64",
        })
    }
}
