//! Implementations for the [RISC-V](https://riscv.org/) architecture.

use core::marker::PhantomData;
use gdbstub::arch::Type;
use gdbstub::arch::typed::OnDemandBlock;
use gdbstub::arch::typed::OnDemandById;
use gdbstub::arch::typed::RegisterId;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::Word;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_le;
use gdbstub::arch::typed::u64_le;

/// Width of floating-point registers (`FLEN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flen {
    /// No floating-point registers.
    None,
    /// 32-bit (`F` extension).
    F,
    /// 64-bit (`D` extension).
    D,
}

/// Implements `Arch` for RISC-V. See [`Riscv32`] and [`Riscv64`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Riscv<W> {
    /// Width of floating-point registers.
    pub flen: Flen,
    /// Control and Status Registers paired with their names. Always accessed
    /// [on demand].
    ///
    /// Debuggers only see the CSRs listed here (plus `fcsr` when an FPU is
    /// enabled). Because implemented CSRs vary by CPU, targets list only the
    /// ones they expose. See [`Csr`] for an example.
    ///
    /// If you only need occasional ad-hoc access to a large number of CSRs,
    /// consider exposing them via a custom [`MonitorCmd`] instead of bloating
    /// this list!
    ///
    /// [on demand]: gdbstub::arch::RegisterTable#on-demand-registers
    /// [`MonitorCmd`]: gdbstub::target::ext::monitor_cmd::MonitorCmd
    pub csrs: &'static [(Csr, &'static str)],
    /// Include the virtual `priv` register (current privilege level), also
    /// accessed [on demand].
    ///
    /// [on demand]: gdbstub::arch::RegisterTable#on-demand-registers
    pub privilege: bool,
    /// Width of integer registers (`XLEN`).
    pub xlen: PhantomData<W>,
}

/// Implements `Arch` for 32-bit RISC-V.
pub type Riscv32 = Riscv<u32_le>;

/// Implements `Arch` for 64-bit RISC-V.
pub type Riscv64 = Riscv<u64_le>;

impl<W> Riscv<W> {
    /// The base integer instruction set.
    pub const BASE: Self = Riscv {
        flen: Flen::None,
        csrs: &[],
        privilege: false,
        xlen: PhantomData,
    };
}

/// Identifies a Control and Status Register by its address.
///
/// ```
/// use gdbstub::arch::typed::u32_le;
/// use gdbstub_arch::riscv::{Csr, Riscv32, RiscvRegister};
///
/// const MSTATUS: Csr = Csr(0x300);
/// const MCAUSE: Csr = Csr(0x342);
/// // specific to your CPU
/// const CUSTOM: Csr = Csr(0x7c0);
///
/// const ARCH: Riscv32 = Riscv32 {
///     csrs: &[(MSTATUS, "mstatus"), (MCAUSE, "mcause"), (CUSTOM, "custom")],
///     ..Riscv32::BASE
/// };
///
/// fn read_register(reg: RiscvRegister<'_, u32_le>) {
///     match reg {
///         RiscvRegister::Csr(MSTATUS, val) => val.set(0x1800),
///         // ...
/// #         _ => {}
///     }
/// }
/// # gdbstub::arch::validate(&ARCH).unwrap();
/// ```
///
/// # Finding registers
///
/// - The RISC-V spec includes a [list of standard CSRs](https://docs.riscv.org/reference/isa/priv/priv-csrs.html)
///   and the address ranges reserved for custom CSRs.
/// - [`csrs.csv`](https://github.com/riscv/riscv-opcodes/blob/master/csrs.csv)
///   lists them in an easy-to-parse CSV format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Csr(pub u16);

impl RegisterId for Csr {
    const FEATURE: &'static str = "org.gnu.gdb.riscv.csr";

    fn num(self) -> u16 {
        self.0.saturating_add(65)
    }
}

/// RISC-V integer registers.
// https://github.com/bminor/binutils-gdb/tree/master/gdb/features/riscv
#[registers(feature = "org.gnu.gdb.riscv.cpu")]
pub struct RiscvCore<W: Word = u32_le> {
    /// General purpose registers.
    #[reg(names = "zero ra sp gp tp t0 t1 t2 fp s1 a0 a1 a2 a3 a4 a5 a6 a7 \
                   s2 s3 s4 s5 s6 s7 s8 s9 s10 s11 t3 t4 t5 t6")]
    pub x: [W; 32],
    /// Program Counter
    #[reg(type = Type::CODE_PTR)]
    pub pc: W,
}

struct Float<F>(PhantomData<F>);

impl<F: Word> Float<F> {
    const TYPE: Type<'static> = match F::BITS {
        32 => Type::F32,
        // may contain a single precision float as well
        _ => Type::union(
            "riscv_double",
            &[("float", &Type::F32), ("double", &Type::F64)],
        ),
    };
}

/// RISC-V floating point registers.
#[registers(feature = "org.gnu.gdb.riscv.fpu")]
pub struct RiscvFpu<F: Word = u32_le> {
    /// Floating point registers.
    #[reg(
        num = 33,
        names = "ft0 ft1 ft2 ft3 ft4 ft5 ft6 ft7 fs0 fs1 fa0 fa1 fa2 fa3 fa4 fa5 fa6 fa7 \
                 fs2 fs3 fs4 fs5 fs6 fs7 fs8 fs9 fs10 fs11 ft8 ft9 ft10 ft11",
        type = Float::<F>::TYPE,
    )]
    pub f: [F; 32],
    /// Floating point control and status register.
    #[reg(num = 68)]
    pub fcsr: u32_le,
}

/// RISC-V virtual (pseudo) registers.
#[registers(feature = "org.gnu.gdb.riscv.virtual")]
pub struct RiscvVirtual {
    /// Current privilege level: 0 (user), 1 (supervisor), or 3 (machine).
    // GDB reserves 65..=4160 for all 12-bit CSR addresses, placing `priv` right
    // after them so adding CSRs never shifts its number.
    #[reg(num = 4161)]
    pub r#priv: u8,
}

/// RISC-V registers.
///
/// CSRs and virtual registers are always on-demand, so they're only accessible
/// via [`RiscvRegister::Csr`] and [`RiscvRegister::Virtual`].
#[derive(Debug, RegisterView)]
#[view(arch = Riscv<W>)]
pub struct RiscvRegisters<'a, W: Word> {
    /// Integer registers.
    pub core: &'a mut RiscvCore<W>,
    /// Single precision floating point registers.
    #[view(include = |cpu| cpu.flen == Flen::F)]
    pub f32: Option<&'a mut RiscvFpu<u32_le>>,
    /// Double precision floating point registers.
    #[view(include = |cpu| cpu.flen == Flen::D)]
    pub f64: Option<&'a mut RiscvFpu<u64_le>>,
    /// Control and Status Registers.
    #[view(regs = |cpu| cpu.csrs)]
    csr: OnDemandById<Csr, W>,
    /// Virtual (pseudo) registers.
    #[view(include = |cpu| cpu.privilege)]
    r#virtual: OnDemandBlock<RiscvVirtual>,
}

impl<W: Word> TypedArch for Riscv<W> {
    type Usize = W::Usize;
    type Registers<'a> = RiscvRegisters<'a, W>;
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        Some(match W::BITS {
            32 => "riscv:rv32",
            _ => "riscv:rv64",
        })
    }
}
