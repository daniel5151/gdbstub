//! Implementations for various x86 architectures.

use gdbstub::arch::Bits;
use gdbstub::arch::Type;
use gdbstub::arch::typed::Bytes;
use gdbstub::arch::typed::Include;
use gdbstub::arch::typed::MaybeOnDemand;
use gdbstub::arch::typed::RegisterView;
use gdbstub::arch::typed::TypedArch;
use gdbstub::arch::typed::registers;
use gdbstub::arch::typed::u32_le;
use gdbstub::arch::typed::u64_le;
use gdbstub::arch::typed::u128_le;

/// An 80-bit extended precision float.
pub type F80 = Bytes<10>;

/// Supported SIMD extensions (each level implies all earlier ones).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Simd {
    /// No SIMD extensions (x87 FPU only).
    X87,
    /// `xmm` registers.
    Sse,
    /// `ymm` registers.
    Avx,
    /// `zmm` and `k` registers.
    Avx512,
}

impl Simd {
    /// Whether to include registers introduced by `min`.
    fn include(self, min: Simd, on_demand: bool) -> Include {
        match on_demand {
            _ if self < min => Include::No,
            true => Include::OnDemand,
            false => Include::Yes,
        }
    }
}

/// Implements `Arch` for 64-bit x86.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct X86_64 {
    /// Supported SIMD extensions.
    pub simd: Simd,
    /// Expose AVX (and AVX-512) registers [on demand] only (saves up to 2 KB of
    /// packet buffer space).
    ///
    /// [on demand]: gdbstub::arch::RegisterTable#on-demand-registers
    pub avx_on_demand: bool,
    /// Include `fs_base` and `gs_base` (needed by debuggers for thread-local
    /// variables).
    pub segment_bases: bool,
    /// Include Linux's `orig_rax` (current syscall number).
    pub orig_rax: bool,
}

impl X86_64 {
    /// Baseline configuration supported by all 64-bit x86 CPUs.
    pub const BASE: X86_64 = X86_64 {
        simd: Simd::Sse,
        avx_on_demand: false,
        segment_bases: false,
        orig_rax: false,
    };
}

// Register numbers stay fixed regardless of enabled extensions (matching GDB on
// Linux), so gaps in numbering are expected.
//
// https://github.com/bminor/binutils-gdb/tree/master/gdb/features/i386

/// 64-bit x86 core and x87 FPU registers.
#[registers(feature = "org.gnu.gdb.i386.core")]
pub struct X86_64Core {
    pub rax: u64_le,
    pub rbx: u64_le,
    pub rcx: u64_le,
    pub rdx: u64_le,
    pub rsi: u64_le,
    pub rdi: u64_le,
    #[reg(type = Type::DATA_PTR)]
    pub rbp: u64_le,
    #[reg(type = Type::DATA_PTR)]
    pub rsp: u64_le,
    pub r8: u64_le,
    pub r9: u64_le,
    pub r10: u64_le,
    pub r11: u64_le,
    pub r12: u64_le,
    pub r13: u64_le,
    pub r14: u64_le,
    pub r15: u64_le,
    #[reg(type = Type::CODE_PTR)]
    pub rip: u64_le,
    #[reg(type = EFLAGS)]
    pub eflags: u32_le,
    pub cs: u32_le,
    pub ss: u32_le,
    pub ds: u32_le,
    pub es: u32_le,
    pub fs: u32_le,
    pub gs: u32_le,
    /// x87 FPU stack.
    #[reg(type = Type::F80)]
    pub st: [F80; 8],
    #[reg(group = "float")]
    pub fctrl: u32_le,
    #[reg(group = "float")]
    pub fstat: u32_le,
    #[reg(group = "float")]
    pub ftag: u32_le,
    #[reg(group = "float")]
    pub fiseg: u32_le,
    #[reg(group = "float")]
    pub fioff: u32_le,
    #[reg(group = "float")]
    pub foseg: u32_le,
    #[reg(group = "float")]
    pub fooff: u32_le,
    #[reg(group = "float")]
    pub fop: u32_le,
}

/// 64-bit x86 SSE registers.
#[registers(feature = "org.gnu.gdb.i386.sse")]
pub struct X86_64Sse {
    /// Lower 128 bits of the vector registers.
    #[reg(num = 40, type = VEC128)]
    pub xmm: [u128_le; 16],
    /// Control and status register.
    #[reg(type = MXCSR, group = "vector")]
    pub mxcsr: u32_le,
}

/// Linux-specific 64-bit x86 registers.
#[registers(feature = "org.gnu.gdb.i386.linux")]
pub struct X86_64Linux {
    /// Number of the current syscall.
    #[reg(num = 57)]
    pub orig_rax: u64_le,
}

/// Base addresses of the 64-bit x86 `fs` and `gs` segments.
#[registers(feature = "org.gnu.gdb.i386.segments")]
pub struct X86_64Segments {
    /// Base address of `fs`.
    #[reg(num = 58)]
    pub fs_base: u64_le,
    /// Base address of `gs`.
    pub gs_base: u64_le,
}

/// 64-bit x86 AVX registers.
#[registers(feature = "org.gnu.gdb.i386.avx")]
pub struct X86_64Avx {
    /// Upper halves of `ymm0` - `ymm15`. The lower halves are part of
    /// [`X86_64Sse::xmm`].
    #[reg(num = 60, names = "ymm{}h", type = Type::U128)]
    pub ymmh: [u128_le; 16],
}

/// 64-bit x86 AVX-512 registers.
#[registers(feature = "org.gnu.gdb.i386.avx512")]
pub struct X86_64Avx512 {
    /// Lower 128 bits of `zmm16` - `zmm31`.
    #[reg(num = 76, names = "xmm{16..}", type = VEC128)]
    pub xmm_high: [u128_le; 16],
    /// Upper halves of `ymm16` - `ymm31`.
    #[reg(names = "ymm{16..}h", type = Type::U128)]
    pub ymmh_high: [u128_le; 16],
    /// Mask registers.
    pub k: [u64_le; 8],
    /// Upper halves of `zmm0` - `zmm31`.
    #[reg(names = "zmm{}h", type = V2U128)]
    pub zmmh: [Bytes<32>; 32],
}

/// 64-bit x86 registers.
#[derive(Debug, RegisterView)]
#[view(arch = X86_64)]
pub struct X86_64Registers<'a> {
    /// Core and x87 FPU registers.
    pub core: &'a mut X86_64Core,
    /// SSE registers.
    #[view(include = |cpu| cpu.simd >= Simd::Sse)]
    pub sse: Option<&'a mut X86_64Sse>,
    /// Linux-specific registers.
    #[view(include = |cpu| cpu.orig_rax)]
    pub linux: Option<&'a mut X86_64Linux>,
    /// Base addresses of segments.
    #[view(include = |cpu| cpu.segment_bases)]
    pub segments: Option<&'a mut X86_64Segments>,
    /// AVX registers.
    #[view(include = |cpu| cpu.simd.include(Simd::Avx, cpu.avx_on_demand))]
    pub avx: MaybeOnDemand<&'a mut X86_64Avx>,
    /// AVX-512 registers.
    #[view(include = |cpu| cpu.simd.include(Simd::Avx512, cpu.avx_on_demand))]
    pub avx512: MaybeOnDemand<&'a mut X86_64Avx512>,
}

impl TypedArch for X86_64 {
    type Usize = u64;
    type Registers<'a> = X86_64Registers<'a>;
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        Some("i386:x86-64")
    }
}

/// Implements `Arch` for 32-bit x86.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct X86 {
    /// Supported SIMD extensions.
    ///
    /// _Note:_ AVX-512 is not yet implemented for 32-bit x86 and is treated
    /// as AVX.
    pub simd: Simd,
    /// Expose AVX registers [on demand] only (128 bytes).
    ///
    /// [on demand]: gdbstub::arch::RegisterTable#on-demand-registers
    pub avx_on_demand: bool,
}

impl X86 {
    /// Baseline configuration supported by all 32-bit x86 CPUs.
    pub const BASE: X86 = X86 {
        simd: Simd::X87,
        avx_on_demand: false,
    };
}

/// 32-bit x86 core and x87 FPU registers.
#[registers(feature = "org.gnu.gdb.i386.core")]
pub struct X86Core {
    pub eax: u32_le,
    pub ecx: u32_le,
    pub edx: u32_le,
    pub ebx: u32_le,
    #[reg(type = Type::DATA_PTR)]
    pub esp: u32_le,
    #[reg(type = Type::DATA_PTR)]
    pub ebp: u32_le,
    pub esi: u32_le,
    pub edi: u32_le,
    #[reg(type = Type::CODE_PTR)]
    pub eip: u32_le,
    #[reg(type = EFLAGS)]
    pub eflags: u32_le,
    pub cs: u32_le,
    pub ss: u32_le,
    pub ds: u32_le,
    pub es: u32_le,
    pub fs: u32_le,
    pub gs: u32_le,
    /// x87 FPU stack.
    #[reg(type = Type::F80)]
    pub st: [F80; 8],
    #[reg(group = "float")]
    pub fctrl: u32_le,
    #[reg(group = "float")]
    pub fstat: u32_le,
    #[reg(group = "float")]
    pub ftag: u32_le,
    #[reg(group = "float")]
    pub fiseg: u32_le,
    #[reg(group = "float")]
    pub fioff: u32_le,
    #[reg(group = "float")]
    pub foseg: u32_le,
    #[reg(group = "float")]
    pub fooff: u32_le,
    #[reg(group = "float")]
    pub fop: u32_le,
}

/// 32-bit x86 SSE registers.
#[registers(feature = "org.gnu.gdb.i386.sse")]
pub struct X86Sse {
    /// Lower 128 bits of the vector registers.
    #[reg(num = 32, type = VEC128)]
    pub xmm: [u128_le; 8],
    /// Control and status register.
    #[reg(type = MXCSR, group = "vector")]
    pub mxcsr: u32_le,
}

/// 32-bit x86 AVX registers.
#[registers(feature = "org.gnu.gdb.i386.avx")]
pub struct X86Avx {
    /// Upper halves of `ymm0` - `ymm7`. The lower halves are part of
    /// [`X86Sse::xmm`].
    #[reg(num = 42, names = "ymm{}h", type = Type::U128)]
    pub ymmh: [u128_le; 8],
}

/// 32-bit x86 registers.
#[derive(Debug, RegisterView)]
#[view(arch = X86)]
pub struct X86Registers<'a> {
    /// Core and x87 FPU registers.
    pub core: &'a mut X86Core,
    /// SSE registers.
    #[view(include = |cpu| cpu.simd >= Simd::Sse)]
    pub sse: Option<&'a mut X86Sse>,
    /// AVX registers.
    #[view(include = |cpu| cpu.simd.include(Simd::Avx, cpu.avx_on_demand))]
    pub avx: MaybeOnDemand<&'a mut X86Avx>,
}

impl TypedArch for X86 {
    type Usize = u32;
    type Registers<'a> = X86Registers<'a>;
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        Some("i386")
    }
}

static EFLAGS: Type<'_> = Type::flags(
    "i386_eflags",
    4,
    &[
        Bits::flag("CF", 0),
        Bits::flag("", 1),
        Bits::flag("PF", 2),
        Bits::flag("AF", 4),
        Bits::flag("ZF", 6),
        Bits::flag("SF", 7),
        Bits::flag("TF", 8),
        Bits::flag("IF", 9),
        Bits::flag("DF", 10),
        Bits::flag("OF", 11),
        Bits::flag("NT", 14),
        Bits::flag("RF", 16),
        Bits::flag("VM", 17),
        Bits::flag("AC", 18),
        Bits::flag("VIF", 19),
        Bits::flag("VIP", 20),
        Bits::flag("ID", 21),
    ],
);

static MXCSR: Type<'_> = Type::flags(
    "i386_mxcsr",
    4,
    &[
        Bits::flag("IE", 0),
        Bits::flag("DE", 1),
        Bits::flag("ZE", 2),
        Bits::flag("OE", 3),
        Bits::flag("UE", 4),
        Bits::flag("PE", 5),
        Bits::flag("DAZ", 6),
        Bits::flag("IM", 7),
        Bits::flag("DM", 8),
        Bits::flag("ZM", 9),
        Bits::flag("OM", 10),
        Bits::flag("UM", 11),
        Bits::flag("PM", 12),
        Bits::flag("FZ", 15),
    ],
);

static VEC128: Type<'_> = Type::union(
    "vec128",
    &[
        ("v8_bfloat16", &Type::vector("v8bf16", &Type::BF16, 8)),
        ("v8_half", &Type::vector("v8h", &Type::F16, 8)),
        ("v4_float", &Type::vector("v4f", &Type::F32, 4)),
        ("v2_double", &Type::vector("v2d", &Type::F64, 2)),
        ("v16_int8", &Type::vector("v16i8", &Type::I8, 16)),
        ("v8_int16", &Type::vector("v8i16", &Type::I16, 8)),
        ("v4_int32", &Type::vector("v4i32", &Type::I32, 4)),
        ("v2_int64", &Type::vector("v2i64", &Type::I64, 2)),
        ("uint128", &Type::U128),
    ],
);

static V2U128: Type<'_> = Type::vector("v2ui128", &Type::U128, 2);
