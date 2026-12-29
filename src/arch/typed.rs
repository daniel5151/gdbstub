//! Macros that implement [`Arch`] for you!
//!
//! All you need to do is write a struct listing your architecture's registers,
//! and `gdbstub` takes care of the rest.
//!
//! _Note:_ This module requires the `macros` feature (enabled by default, so
//! there's nothing to do unless you're using `default-features = false`).
//!
//! # Getting Started
//!
//! ```
//! use gdbstub::arch::{Role, Type};
//! use gdbstub::arch::typed::{TypedArch, registers, u32_le};
//!
//! /// Registers in ascending register-number order.
//! #[registers(feature = "my-arch.core")]
//! pub struct Core {
//!     // `r0`..`r7`, numbered 0..=7
//!     pub r: [u32_le; 8],
//!     #[reg(type = Type::CODE_PTR, role = Role::PC)]
//!     pub pc: u32_le,
//! }
//!
//! pub struct MyArch;
//!
//! // Blanket impl automatically implements `Arch` for any `TypedArch`
//! impl TypedArch for MyArch {
//!     type Usize = u32;
//!     type BreakpointKind = usize;
//!     type Registers<'a> = &'a mut Core;
//!
//!     fn architecture(&self) -> Option<&str> {
//!         Some("my-arch")
//!     }
//! }
//!
//! // Validate the definition in a unit test
//! gdbstub::arch::validate(&MyArch).unwrap();
//! ```
//!
//! Targets access all registers at once through the struct, and individual
//! registers through the generated enum:
//!
//! ```
//! # use gdbstub::arch::typed::{registers, u32_le};
//! # #[registers(feature = "my-arch.core")]
//! # pub struct Core { pub r: [u32_le; 8], pub pc: u32_le }
//! # struct Cpu { r: [u32; 8], pc: u32 }
//! # impl Cpu {
//! fn read_registers(&self, regs: &mut Core) {
//!     for (reg, val) in regs.r.iter_mut().zip(self.r) {
//!         reg.set(val);
//!     }
//!     regs.pc.set(self.pc);
//! }
//!
//! fn read_register(&self, reg: CoreRegister<'_>) {
//!     match reg {
//!         CoreRegister::R(i, val) => val.set(self.r[usize::from(i)]),
//!         CoreRegister::Pc(val) => val.set(self.pc),
//!     }
//! }
//! # }
//! ```
//!
//! # Going further
//!
//! Real-world architectures tend to be a bit more involved than that! Here's
//! where to look for...
//!
//! - **Custom names, numbers, types, etc...** - Fields can have a `#[reg(...)]`
//!   attribute. See [`macro@registers`] for everything it supports.
//! - **Optional extensions** (e.g: an FPU that not all CPUs have) - Put those
//!   registers in their own struct and combine them with
//!   [`derive(RegisterView)`](derive@RegisterView).
//! - **Adding custom registers to an existing architecture** - Also a job for
//!   `derive(RegisterView)`, since it can reuse existing register structs!
//!   Check out the `custom_arch` module in the in-tree
//!   [`armv4t`](https://github.com/daniel5151/gdbstub/blob/master/examples/armv4t/gdb/mod.rs)
//!   example.
//! - **Registers that are slow to access or take up lots of space** - Make them
//!   [on-demand](OnDemandBlock).
//! - **Hundreds of registers where each CPU only has a subset** (e.g: CSRs /
//!   system registers) - Let the target [pick the ones it needs](RegisterId).
//!
//! If you're looking for real-world examples: all of the architectures in
//! `gdbstub_arch` are built with these macros, so check out
//! [its source code](https://github.com/daniel5151/gdbstub/tree/master/gdbstub_arch/src)!
//! `msp430.rs` is about as simple as it gets, whereas `riscv.rs` makes use of
//! pretty much everything in here.
//!
//! # Under the hood
//!
//! The macros don't do anything you couldn't write yourself. If you're curious
//! about what they expand to, clone the `gdbstub` repo and run
//! [`cargo expand -p gdbstub_arch`](https://github.com/dtolnay/cargo-expand).
//!
//! In a nutshell: [`macro@registers`] implements [`RegisterBlock`],
//! [`derive(RegisterView)`](derive@RegisterView) implements
//! [`RegisterView`](trait@RegisterView), and anything implementing
//! [`TypedArch`] automatically gets an [`Arch`] impl forwarding to those.

use super::Arch;
use super::BreakpointKind;
use super::Feature;
use super::Register;
use super::RegisterTable;
use super::Regs;
use super::Type;
use crate::internal::BeBytes;
use crate::internal::LeBytes;
use core::fmt::Debug;
use core::marker::PhantomData;
use core::ops::RangeInclusive;
use num_traits::FromPrimitive;
use num_traits::PrimInt;
use num_traits::Unsigned;
use zerocopy::FromBytes;
use zerocopy::Immutable;
use zerocopy::IntoBytes;
use zerocopy::KnownLayout;
use zerocopy::Unaligned;
use zerocopy::byteorder::ByteOrder;
use zerocopy::byteorder::U16;
use zerocopy::byteorder::U32;
use zerocopy::byteorder::U64;
use zerocopy::byteorder::U128;

pub use self::packed_nums::*;

/// Used by macros.
#[doc(hidden)]
pub mod __private {
    pub use zerocopy;
}

/// Unaligned integers with explicit byte order.
#[expect(non_camel_case_types)]
mod packed_nums {
    use zerocopy::byteorder::BE;
    use zerocopy::byteorder::LE;

    /// Little-endian [`u16`].
    pub type u16_le = zerocopy::U16<LE>;
    /// Little-endian [`u32`].
    pub type u32_le = zerocopy::U32<LE>;
    /// Little-endian [`u64`].
    pub type u64_le = zerocopy::U64<LE>;
    /// Little-endian [`u128`].
    pub type u128_le = zerocopy::U128<LE>;

    /// Big-endian [`u16`].
    pub type u16_be = zerocopy::U16<BE>;
    /// Big-endian [`u32`].
    pub type u32_be = zerocopy::U32<BE>;
    /// Big-endian [`u64`].
    pub type u64_be = zerocopy::U64<BE>;
    /// Big-endian [`u128`].
    pub type u128_be = zerocopy::U128<BE>;
}

/// Declare a block of registers by writing a struct.
///
/// See the [module-level documentation](self) for how this fits together with
/// everything else.
///
/// ```
/// use gdbstub::arch::{Role, Type};
/// use gdbstub::arch::typed::{registers, u32_le, u128_le};
///
/// #[registers(feature = "my-arch.core")]
/// pub struct Core {
///     pub r: [u32_le; 8],
///     #[reg(type = Type::CODE_PTR, role = Role::PC)]
///     pub pc: u32_le,
///     #[reg(num = 16, names = "vec{}", type = Type::U128, group = "vector")]
///     pub vectors: [u128_le; 4],
/// }
/// # fn check(reg: CoreRegister<'_>) {
/// #     match reg {
/// #         CoreRegister::R(i, val) => val.set(i.get().into()),
/// #         CoreRegister::Pc(val) => val.set(0x1000),
/// #         CoreRegister::Vectors(_, val) => val.set(0),
/// #     }
/// # }
/// ```
///
/// - `feature` sets the default [`Feature`] name for the struct's registers.
///
/// This also generates a `CoreRegister` enum (named `<Struct>Register`)
/// implementing [`Register`](trait@super::Register). Each variant pairs a
/// register with a mutable reference to its value (e.g:
/// `CoreRegister::Vectors(i, val)`), with array fields also carrying a
/// [`RegIndex`] that can safely index an array of the same length.
///
/// The struct gets `Default` (zero-initialized), `Debug`, `Clone`, `Copy`,
/// `PartialEq`, and `Eq` implementations automatically.
///
/// # Fields
///
/// Each field is either a single register or an array of registers. See
/// [`RegisterType`] for allowed field types.
///
/// Fields accept an optional `#[reg(...)]` attribute with the following
/// arguments:
///
/// - `num = 16`: Register number (or starting number for an array). Defaults to
///   continuing right after the previous field.
/// - `names = "..."`: Debugger-visible register name(s). Defaults to the field
///   name (with a `0`-based suffix for arrays). Accepts either a pattern (e.g:
///   `"ymm{}h"`, or `"xmm{16..}"` to start at 16) or a space-separated list
///   (e.g: `"zero ra sp"`).
/// - `type = Type::U32`: See [`Regs::with_type`].
/// - `group = "float"`: See [`Regs::with_group`].
/// - `save_restore = false`: See [`Regs::with_save_restore`].
/// - `role = Role::PC`: See [`Regs::with_role`].
/// - `feature = "..."`: Overrides the struct's `feature`.
///
/// Fields must appear in ascending register-number order:
///
/// ```compile_fail
/// # use gdbstub::arch::typed::{registers, u32_le};
/// #[registers(feature = "my-arch.core")]
/// pub struct Core {
///     #[reg(num = 8)]
///     pub pc: u32_le,
///     #[reg(num = 0)] // error!
///     pub r: [u32_le; 8],
/// }
/// ```
pub use gdbstub_macros::registers;

/// Combine several groups of registers into a single [`TypedArch::Registers`]
/// view.
///
/// If your architecture only has a single [`macro@registers`] struct (and won't
/// need optional extensions), you don't need this - just use `&'a mut Core`
/// directly!
///
/// This example has one of everything, though most architectures only need the
/// first two or three fields:
///
/// ```
/// use gdbstub::arch::typed::{Include, MaybeOnDemand, OnDemandBlock, OnDemandById, RegisterView};
/// # use gdbstub::arch::typed::{RegisterId, TypedArch, registers, u32_le};
/// # #[registers(feature = "core")]
/// # pub struct Core { pc: u32_le }
/// # #[registers(feature = "fpu")]
/// # pub struct Fpu { #[reg(num = 1)] f: [u32_le; 4] }
/// # #[registers(feature = "simd")]
/// # pub struct Simd { #[reg(num = 5)] v: [u32_le; 4] }
/// # #[registers(feature = "timer")]
/// # pub struct Timer { #[reg(num = 100)] count: u32_le }
/// # #[derive(Debug, Clone, Copy)]
/// # pub struct Csr(u16);
/// # impl RegisterId for Csr {
/// #     const FEATURE: &'static str = "csr";
/// #     fn num(self) -> u16 { 0x1000 + self.0 }
/// # }
/// # impl TypedArch for MyArch {
/// #     type Usize = u32;
/// #     type BreakpointKind = usize;
/// #     type Registers<'a> = MyRegisters<'a>;
/// #     fn architecture(&self) -> Option<&str> { None }
/// # }
///
/// pub struct MyArch {
///     pub has_fpu: bool,
///     pub simd: Include,
///     pub csrs: &'static [(Csr, &'static str)],
/// }
///
/// #[derive(Debug, RegisterView)]
/// #[view(arch = MyArch)]
/// pub struct MyRegisters<'a> {
///     pub core: &'a mut Core,
///     #[view(include = |arch| arch.has_fpu)]
///     pub fpu: Option<&'a mut Fpu>,
///     #[view(include = |arch| arch.simd)]
///     pub simd: MaybeOnDemand<&'a mut Simd>,
///     timer: OnDemandBlock<Timer>,
///     #[view(regs = |arch| arch.csrs)]
///     csr: OnDemandById<Csr, u32_le>,
/// }
/// # for simd in [Include::No, Include::OnDemand, Include::Yes] {
/// #     let csrs = &[(Csr(3), "status"), (Csr(1), "cause")];
/// #     gdbstub::arch::validate(&MyArch { has_fpu: true, simd, csrs }).unwrap();
/// # }
/// ```
///
/// A field's type controls when its registers are included:
///
/// | Type                          | Registers                                | Attribute                         |
/// | ----------------------------- | ---------------------------------------- | --------------------------------- |
/// | `&'a mut Core`                | Always present                           |                                   |
/// | `Option<&'a mut Fpu>`         | Controlled by `include`                  | `#[view(include = \|arch\| ...)]` |
/// | `MaybeOnDemand<&'a mut Simd>` | Same as above, but may be on-demand      | Same as above                     |
/// | `OnDemandBlock<Timer>`        | Always [on-demand](OnDemandBlock)        | Same as above, optional           |
/// | `OnDemandById<Csr, V>`        | On-demand, [target-selected](RegisterId) | `#[view(regs = \|arch\| ...)]`    |
///
/// - `include` returns an [`Include`] for [`MaybeOnDemand`] fields, and a
///   `bool` for everything else.
/// - `regs` returns a `&[(Csr, &str)]` slice pairing register IDs with names.
/// - `#[view(arch = ...)]` specifies the architecture type passed to those
///   closures (omit it if no field uses `include` or `regs`).
///
/// Fields must be ordered by ascending register number, with on-demand
/// registers numbered after all regular registers.
///
/// `OnDemandBlock` and `OnDemandById` fields never hold anything, so it's a
/// good idea to keep them private. Targets access those registers through the
/// generated enum instead.
///
/// # Generated Enum
///
/// The struct name must end with `Registers`. For `MyRegisters`, this derive
/// generates `MyRegister` for use as [`Arch::Register`].
///
/// Each field produces a variant wrapping the enum generated by
/// [`macro@registers`] (e.g: `MyRegister::Fpu(FpuRegister::F(i, val))`). That
/// enum must be in scope too: if you import `Fpu`, import `FpuRegister` as
/// well. An `OnDemandById<Csr, V>` field produces a tuple variant holding the
/// ID and value reference (e.g: `MyRegister::Csr(csr, val)`).
///
/// If the struct has only a single `&'a mut Core` field, no wrapper enum is
/// generated - `MyRegister` is a type alias for `CoreRegister`.
pub use gdbstub_macros::RegisterView;

/// An [`Arch`] defined via typed register structs.
///
/// Any type implementing `TypedArch` automatically implements [`Arch`]. See the
/// [module-level docs](self) for an example.
///
/// _Note:_ Avoid importing both `TypedArch` and [`Arch`] in the same scope, as
/// both define an `architecture` method.
pub trait TypedArch {
    /// See [`Arch::Usize`].
    type Usize: Debug + FromPrimitive + PrimInt + Unsigned + BeBytes + LeBytes;

    /// See [`Arch::BreakpointKind`].
    type BreakpointKind: BreakpointKind;

    /// See [`Arch::Registers`]. Either:
    ///
    /// - `&'a mut T` for a [`macro@registers`] struct `T`
    /// - A struct deriving [`RegisterView`](derive@RegisterView)
    ///
    /// [`Arch::Register`] is derived from this type.
    type Registers<'a>: RegisterView<'a, Self>;

    /// See [`Arch::architecture`].
    fn architecture(&self) -> Option<&str>;
}

impl<A: TypedArch> Arch for A {
    type Usize = A::Usize;
    type BreakpointKind = A::BreakpointKind;
    type Registers<'a> = A::Registers<'a>;
    type Register<'a> = <A::Registers<'a> as RegisterView<'a, A>>::Register;

    fn architecture(&self) -> Option<&str> {
        TypedArch::architecture(self)
    }

    fn describe_registers(&self, table: &mut RegisterTable<'_>) {
        A::Registers::describe_registers(self, table)
    }

    fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<Self::Registers<'a>> {
        A::Registers::view_registers(self, buf)
    }

    fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<Self::Register<'a>> {
        A::Registers::view_register(self, num, buf)
    }

    #[inline(always)]
    fn view_size(&self) -> usize {
        A::Registers::view_size(self)
    }

    fn register_size(&self, num: u16) -> Option<usize> {
        A::Registers::register_size(self, num)
    }
}

/// Controls whether (and how) an optional register group is included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Include {
    /// Exclude these registers.
    No,
    /// Include these registers as [on-demand registers]: they're not part of
    /// `read_registers` and `write_registers` ([`MaybeOnDemand::bulk`] will
    /// return `None`), and are accessed one at a time via
    /// `SingleRegisterAccess` instead.
    ///
    /// [on-demand registers]: RegisterTable#on-demand-registers
    OnDemand,
    /// Include these registers in bulk register access.
    Yes,
}

impl Include {
    #[doc(hidden)]
    #[inline(always)]
    pub fn yes_if(include: bool) -> Include {
        match include {
            true => Include::Yes,
            false => Include::No,
        }
    }

    #[doc(hidden)]
    #[inline(always)]
    pub fn on_demand_if(include: bool) -> Include {
        match include {
            true => Include::OnDemand,
            false => Include::No,
        }
    }
}

/// Like an `Option`, but for register groups that can also be [on-demand].
///
/// Call [`bulk`](Self::bulk) to get at the registers in `read_registers` and
/// `write_registers`. Unlike with a plain `Option`, getting `None` doesn't
/// necessarily mean that the target doesn't have those registers - they might
/// just be on-demand!
///
/// [on-demand]: RegisterTable#on-demand-registers
// DEVNOTE: intentionally doesn't say _why_ there are no registers. There's
// nothing to do in bulk accesses either way, and an enum with a variant for each
// reason doesn't fit into the niche of `&mut T`, costing up to ~300 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaybeOnDemand<T>(Option<T>);

impl<T> MaybeOnDemand<T> {
    #[doc(hidden)]
    #[inline(always)]
    pub const fn new(regs: Option<T>) -> Self {
        MaybeOnDemand(regs)
    }

    /// Get the registers, if they're accessed in bulk ([`Include::Yes`]).
    ///
    /// If this returns `None`, there's nothing to do! Either the registers
    /// don't exist ([`Include::No`]), or they're only accessed via
    /// `SingleRegisterAccess` ([`Include::OnDemand`]).
    #[inline(always)]
    pub fn bulk(self) -> Option<T> {
        self.0
    }
}

/// Marker field for [on-demand registers] in a
/// [`derive(RegisterView)`](derive@RegisterView) struct.
///
/// Because on-demand registers are only accessed individually, this type is a
/// zero-sized placeholder that registers them with the architecture and adds a
/// variant to the generated register enum.
///
/// `T` is a [`macro@registers`] struct. If only some targets need its registers
/// to be on-demand, use [`MaybeOnDemand`] instead. If targets should be able to
/// pick individual registers, use [`OnDemandById`].
///
/// [on-demand registers]: RegisterTable#on-demand-registers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnDemandBlock<T>(PhantomData<T>);

impl<T> OnDemandBlock<T> {
    #[doc(hidden)]
    pub const fn placeholder() -> Self {
        OnDemandBlock(PhantomData)
    }
}

/// Same as [`OnDemandBlock`], but the target picks which registers it needs,
/// and each one is identified by an `Id`.
///
/// For example: `OnDemandById<Csr, u32_le>`, where `Csr` implements
/// [`RegisterId`] and [`u32_le`] is the register value type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnDemandById<Id, V>(PhantomData<(Id, V)>);

impl<Id, V> OnDemandById<Id, V> {
    #[doc(hidden)]
    pub const fn placeholder() -> Self {
        OnDemandById(PhantomData)
    }
}

/// Identifies target-selected on-demand registers (e.g: RISC-V CSRs or AArch64
/// system registers).
///
/// When an architecture defines hundreds of registers and each CPU only
/// implements a subset, putting them all in a struct isn't practical. Instead,
/// implement `RegisterId` for an ID type and pair it with
/// [`OnDemandById<Id, V>`](OnDemandById) so targets can supply just the list
/// they need. See `Csr` in [`gdbstub_arch/src/riscv.rs`](https://github.com/daniel5151/gdbstub/blob/master/gdbstub_arch/src/riscv.rs)
/// for an example.
///
/// Register names must not be empty or contain spaces (both are checked by
/// [`validate`](super::validate)).
///
/// Because these are usually system-control registers, `save-restore` is
/// disabled automatically (see [`Regs::with_save_restore`]). If a target only
/// needs occasional ad-hoc inspection of a large set of system registers, a
/// custom [`MonitorCmd`] can be an even cleaner alternative to listing all of
/// them here.
///
/// [`MonitorCmd`]: crate::target::ext::monitor_cmd::MonitorCmd
pub trait RegisterId: Copy + Debug {
    /// Name of the [`Feature`] containing these registers.
    const FEATURE: &'static str;

    /// See [`Regs::with_group`]. Empty by default.
    const GROUP: &'static str = "";

    /// GDB register number for this register.
    ///
    /// Must be higher than any non-[on-demand] register number.
    ///
    /// [on-demand]: RegisterTable#on-demand-registers
    fn num(self) -> u16;
}

/// A register with an unusual size, or whose value isn't worth interpreting.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, FromBytes, IntoBytes, KnownLayout, Immutable, Unaligned,
)]
#[repr(transparent)]
pub struct Bytes<const N: usize>(pub [u8; N]);

/// What a register looks like in memory: an endian-explicit integer (e.g:
/// [`u32_le`]), [`u8`], or [`Bytes`].
pub trait RegisterType:
    FromBytes + IntoBytes + KnownLayout + Immutable + Unaligned + Debug + Copy + Eq
{
    /// Width in bits.
    const BITS: u16 = size_of::<Self>() as u16 * 8;
}

impl RegisterType for u8 {}
impl<E: ByteOrder> RegisterType for U16<E> {}
impl<E: ByteOrder> RegisterType for U32<E> {}
impl<E: ByteOrder> RegisterType for U64<E> {}
impl<E: ByteOrder> RegisterType for U128<E> {}
impl<const N: usize> RegisterType for Bytes<N> {}

/// Pointer-sized register type for architectures available in both 32-bit and
/// 64-bit variants.
pub trait Word: RegisterType + 'static {
    /// Corresponding [`Arch::Usize`].
    type Usize: Debug + FromPrimitive + PrimInt + Unsigned + BeBytes + LeBytes;

    /// 32-bit register type with matching byte order.
    type U32: RegisterType;

    /// Floating-point [`Type`] of matching width.
    const FLOAT: Type<'static>;
}

impl<E: ByteOrder + 'static> Word for U32<E> {
    type Usize = u32;
    type U32 = U32<E>;
    const FLOAT: Type<'static> = Type::F32;
}

impl<E: ByteOrder + 'static> Word for U64<E> {
    type Usize = u64;
    type U32 = U32<E>;
    const FLOAT: Type<'static> = Type::F64;
}

/// Index into an `N`-element register array (e.g: `3` for `r3`).
///
/// Guaranteed to be `< N`, and structured so the compiler can prove it:
/// `self.r[usize::from(i)]` compiles without bounds checks or panics whenever
/// `self.r` has length `N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegIndex<const N: usize>(u8);

impl<const N: usize> RegIndex<N> {
    /// Create a new index, returning `None` if `i >= N`.
    pub const fn new(i: u8) -> Option<Self> {
        match (i as usize) < N {
            true => Some(RegIndex(i)),
            false => None,
        }
    }

    /// Construct without a runtime check when `i < N` is already guaranteed.
    #[doc(hidden)]
    pub const fn from_raw(i: u8) -> Self {
        debug_assert!((i as usize) < N);
        RegIndex(i)
    }

    /// Return the underlying `u8` index.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl<const N: usize> From<RegIndex<N>> for u8 {
    fn from(i: RegIndex<N>) -> u8 {
        i.0
    }
}

impl<const N: usize> From<RegIndex<N>> for usize {
    // DEVNOTE: leaves the value unchanged, but makes `< N` obvious to LLVM even
    // across call boundaries. Bitmasking is cheaper for powers of two.
    #[inline]
    fn from(i: RegIndex<N>) -> usize {
        let i = usize::from(i.0);
        if N.is_power_of_two() {
            i & (N - 1)
        } else if i < N {
            i
        } else {
            0
        }
    }
}

/// Implemented by [`macro@registers`].
pub trait RegisterBlock: FromBytes + IntoBytes + KnownLayout + Unaligned + Sized + 'static {
    /// Feature descriptions for this block's registers.
    const FEATURES: &'static [Feature<'static>];

    /// Inclusive range from the first to the last register number.
    const NUMBERS: RangeInclusive<u16>;

    /// Single-register enum pairing a register with its value reference.
    type Register<'a>: Register;

    /// Byte size of register `num`, or `None` if not in this block.
    fn register_size(num: u16) -> Option<usize>;

    /// View `buf` as register `num`. Returns `Err(buf)` if `num` isn't in this
    /// block or `buf` has the wrong length.
    fn view_register(num: u16, buf: &mut [u8]) -> Result<Self::Register<'_>, &mut [u8]>;
}

/// Typed view of all registers belonging to `A`.
///
/// Implemented by [`derive(RegisterView)`](derive@RegisterView) and for `&mut`
/// references to [`macro@registers`] structs. Each method mirrors the
/// corresponding method on [`Arch`].
pub trait RegisterView<'a, A: ?Sized>: Sized {
    /// See [`Arch::Register`].
    type Register: Register;

    /// See [`Arch::describe_registers`].
    fn describe_registers(arch: &A, table: &mut RegisterTable<'_>);

    /// See [`Arch::view_size`].
    fn view_size(arch: &A) -> usize;

    /// See [`Arch::view_registers`].
    fn view_registers(arch: &A, buf: &'a mut [u8]) -> Option<Self>;

    /// See [`Arch::register_size`].
    fn register_size(arch: &A, num: u16) -> Option<usize>;

    /// See [`Arch::view_register`].
    fn view_register(arch: &A, num: u16, buf: &'a mut [u8]) -> Option<Self::Register>;
}

impl<'a, A: ?Sized, T: RegisterBlock> RegisterView<'a, A> for &'a mut T {
    type Register = T::Register<'a>;

    fn describe_registers(_arch: &A, table: &mut RegisterTable<'_>) {
        describe::<T>(Include::Yes, table)
    }

    #[inline(always)]
    fn view_size(_arch: &A) -> usize {
        size_of::<T>()
    }

    fn view_registers(_arch: &A, buf: &'a mut [u8]) -> Option<Self> {
        T::mut_from_bytes(buf).ok()
    }

    fn register_size(_arch: &A, num: u16) -> Option<usize> {
        T::register_size(num)
    }

    fn view_register(_arch: &A, num: u16, buf: &'a mut [u8]) -> Option<Self::Register> {
        T::view_register(num, buf).ok()
    }
}

/// Describe all registers in `T`.
#[doc(hidden)]
#[inline(always)]
pub fn describe<T: RegisterBlock>(include: Include, table: &mut RegisterTable<'_>) {
    for feature in T::FEATURES {
        match include {
            Include::No => {}
            Include::OnDemand => table.on_demand_feature(feature),
            Include::Yes => table.feature(feature),
        }
    }
}

/// Describe target-selected registers.
#[doc(hidden)]
pub fn describe_list<Id: RegisterId, V: RegisterType>(
    regs: &[(Id, &str)],
    table: &mut RegisterTable<'_>,
) {
    if regs.is_empty() {
        return;
    }
    table.on_demand_feature(&Feature {
        name: Id::FEATURE,
        regs: &[],
    });
    for (id, name) in regs {
        table.regs(
            &Regs::new(id.num(), name, V::BITS)
                .with_group(Id::GROUP)
                .with_save_restore(false),
        );
    }
}

#[doc(hidden)]
pub fn find_in_list<Id: RegisterId>(regs: &[(Id, &str)], num: u16) -> Option<Id> {
    let (id, _) = regs.iter().find(|(id, _)| id.num() == num)?;
    Some(*id)
}

/// Check that register blocks are ordered by ascending register number.
/// Adjacent blocks may start at the same number when they're mutually
/// exclusive.
#[doc(hidden)]
pub const fn check_order(blocks: &[RangeInclusive<u16>]) {
    let mut i = 1;
    while i < blocks.len() {
        assert!(
            *blocks[i - 1].start() == *blocks[i].start()
                || *blocks[i - 1].end() < *blocks[i].start(),
            "fields have to be in the order that their registers are numbered in"
        );
        i += 1;
    }
}

#[doc(hidden)]
pub fn take<'a, T: RegisterBlock>(buf: &mut &'a mut [u8]) -> Option<&'a mut T> {
    let (block, rest) = T::mut_from_prefix(core::mem::take(buf)).ok()?;
    *buf = rest;
    Some(block)
}

#[doc(hidden)]
pub fn view<T: RegisterType>(buf: &mut [u8]) -> Result<&mut T, &mut [u8]> {
    T::mut_from_bytes(buf).map_err(|e| e.into_src())
}

#[doc(hidden)]
pub fn as_bytes<T: RegisterType>(val: &T) -> &[u8] {
    val.as_bytes()
}

// Check that `include` closures returning the wrong type don't compile. Each of
// them has a passing twin that only differs in what the closure returns, so
// they can't fail for some unrelated reason.
/// ```
/// use gdbstub::arch::typed::{RegisterView, registers, u32_le};
/// # #[registers(feature = "core")]
/// # pub struct Core { pc: u32_le }
/// pub struct MyArch;
/// #[derive(RegisterView)]
/// #[view(arch = MyArch)]
/// pub struct MyRegisters<'a> {
///     #[view(include = |_| true)]
///     pub core: Option<&'a mut Core>,
/// }
/// ```
///
/// ```compile_fail,E0308
/// use gdbstub::arch::typed::{Include, RegisterView, registers, u32_le};
/// # #[registers(feature = "core")]
/// # pub struct Core { pc: u32_le }
/// pub struct MyArch;
/// #[derive(RegisterView)]
/// #[view(arch = MyArch)]
/// pub struct MyRegisters<'a> {
///     #[view(include = |_| Include::Yes)]
///     pub core: Option<&'a mut Core>,
/// }
/// ```
///
/// ```
/// use gdbstub::arch::typed::{Include, MaybeOnDemand, RegisterView, registers, u32_le};
/// # #[registers(feature = "core")]
/// # pub struct Core { pc: u32_le }
/// pub struct MyArch;
/// #[derive(RegisterView)]
/// #[view(arch = MyArch)]
/// pub struct MyRegisters<'a> {
///     #[view(include = |_| Include::Yes)]
///     pub core: MaybeOnDemand<&'a mut Core>,
/// }
/// ```
///
/// ```compile_fail,E0308
/// use gdbstub::arch::typed::{MaybeOnDemand, RegisterView, registers, u32_le};
/// # #[registers(feature = "core")]
/// # pub struct Core { pc: u32_le }
/// pub struct MyArch;
/// #[derive(RegisterView)]
/// #[view(arch = MyArch)]
/// pub struct MyRegisters<'a> {
///     #[view(include = |_| true)]
///     pub core: MaybeOnDemand<&'a mut Core>,
/// }
/// ```
#[cfg(doctest)]
struct IncludeTypeTests;

#[cfg(test)]
mod tests {
    use super::RegIndex;

    /// Index values round-trip unchanged and stay in bounds for any array size.
    #[test]
    fn reg_index() {
        fn check<const N: usize>() {
            for i in 0..=u8::MAX {
                let index = RegIndex::<N>::new(i);
                assert_eq!(index.is_some(), usize::from(i) < N);
                if let Some(index) = index {
                    assert_eq!(usize::from(index), usize::from(i));
                    assert_eq!((index.get(), u8::from(index)), (i, i));
                }
            }
        }
        check::<1>();
        check::<8>();
        check::<13>();
        check::<31>();
        check::<255>();
        check::<256>();
    }
}
