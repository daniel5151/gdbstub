//! Traits to encode architecture-specific target information.
//!
//! # Picking an `Arch`
//!
//! Every [`Target`](crate::target::Target) has an [`Arch`], which is how
//! `gdbstub` (and in turn, the debugger) finds out about the target's
//! registers, pointer size, etc...
//!
//! Thankfully, you almost certainly _won't_ have to write one from scratch!
//! Pick the first option that fits your target:
//!
//! 1. **Use an existing implementation.** Before getting your hands dirty, make
//!    sure to check out [`gdbstub_arch`](https://docs.rs/gdbstub_arch), a
//!    companion crate to `gdbstub` which aggregates community-created `Arch`
//!    implementations for most common architectures!
//! 2. **Use the macros in [`typed`].** If your architecture isn't in
//!    `gdbstub_arch`, or adds custom registers on top of an existing one, all
//!    you need to do is define a struct listing the registers.
//! 3. **Use [`GenericArch`]** if you don't know your target's registers until
//!    runtime (see [When to use
//!    `GenericArch`](GenericArch#when-to-use-genericarch) for examples of this
//!    niche use-case).
//! 4. **[Implement `Arch` by hand](Arch#implementing-arch-by-hand).** You'll
//!    almost certainly never need to do this! If you do, please file an issue -
//!    I'd love to hear what was missing from the other options.
//!
//! > _Note:_ Prior to `gdbstub 0.5`, `Arch` implementations were distributed as
//! > a part of the main `gdbstub` crate (under the `gdbstub::arch` module).
//! >
//! > This wasn't ideal, any `gdbstub::arch`-level breaking-changes forced the
//! > _entire_ `gdbstub` crate to release a new (potentially breaking!) version.
//! >
//! > Having community-created `Arch` implementations distributed in a separate
//! > crate helps minimize any unnecessary "version churn" in `gdbstub` core.
//!
//! # Big-endian and bi-endian targets
//!
//! `gdbstub` itself is endian-agnostic: register values go over the wire in the
//! target's byte order, memory reads/writes are raw address-order byte slices,
//! and protocol metadata (addresses, lengths, register numbers, etc...) is
//! always big-endian hex.
//!
//! - **Fixed big-endian targets:** Use the big-endian integer types in
//!   [`typed`] (`u16_be`, `u32_be`, `u64_be`, `u128_be`) or a big-endian
//!   configuration from `gdbstub_arch` (e.g: `PowerPc32`, `Mips<u32_be>` vs.
//!   `Mips<u32_le>`). Bulk register reads/writes,
//!   [`SingleRegisterAccess`](crate::target::ext::base::single_register_access::SingleRegisterAccess),
//!   and [`StopReasonReporter::add_reg`](crate::stub::state_machine::StopReasonReporter::add_reg)
//!   will all use target byte order automatically.
//! - **Memory and auxiliary data:** `read_addrs` and `write_addrs` always deal
//!   in raw address-order bytes - the debugger handles byte-swapping multi-byte
//!   words on its side. Extensions that carry target-formatted values (such as
//!   [`Auxv`](crate::target::ext::auxv::Auxv)) expect values encoded in the
//!   target's byte order.
//! - **Debugger setup without an executable:** Target description XML does
//!   _not_ encode endianness. When connecting without an ELF, GDB defaults to
//!   little-endian even for big-endian architectures (like MIPS and PowerPC),
//!   so users must either load an executable or run `set endian big`. For LLDB,
//!   implementing [`HostInfo`](crate::target::ext::host_info::HostInfo) and
//!   [`ProcessInfo`](crate::target::ext::process_info::ProcessInfo) (reporting
//!   [`Endianness::Big`](crate::common::Endianness::Big) alongside a triple and
//!   pointer size) lets LLDB auto-detect endianness without an executable.
//! - **Runtime bi-endian targets:** The GDB Remote Serial Protocol has no
//!   mechanism for client and stub to synchronize endianness changes
//!   mid-session - running `set endian` in GDB is purely client-side (it
//!   flushes its register cache and re-fetches registers without notifying the
//!   stub). Targets that switch endianness at runtime should use raw byte
//!   register views ([`GenericArch`], or `typed::Bytes` fields in a
//!   `#[registers]` struct) to serialize registers in the CPU's current byte
//!   order, and users will need to run `set endian big` / `set endian little`
//!   in GDB to match.
//!
//! # Under the hood
//!
//! There's nothing magical about the macros or `GenericArch`: they just
//! implement the [`Arch`] trait, the exact same way you could by hand.
//!
//! ..._that being said_, you almost certainly don't want to write an `Arch`
//! impl by hand! `Arch` is deliberately shaped to give the compiler as much
//! room as possible for _machine-level_ codegen optimizations and dead-code
//! elimination. While implementing it manually isn't _impossible_, it involves
//! a lot of rote, repetitive boilerplate that isn't particularly fun to read or
//! write.
//!
//! At its core, an `Arch` is just a list of registers. Everything debuggers get
//! to know about a target's registers is generated from that one list, whether
//! via the [target description XML](crate::target::TargetDescriptionXml) or
//! LLDB's `qRegisterInfo`.
//!
//! If you're interested in the low-level technical details (and how `Arch`
//! ended up looking the way it does), check out the writeup in
//! [`docs/register_table_exploration.md`](https://github.com/daniel5151/gdbstub/blob/master/docs/register_table_exploration.md).

use crate::internal::BeBytes;
use crate::internal::LeBytes;
use core::fmt::Debug;
use num_traits::FromPrimitive;
use num_traits::PrimInt;
use num_traits::Unsigned;

#[cfg(feature = "alloc")]
mod generic;
pub(crate) mod table;
#[cfg(feature = "macros")]
pub mod typed;
mod types;

#[cfg(feature = "alloc")]
pub use self::generic::GenericArch;
#[cfg(feature = "alloc")]
pub use self::generic::GenericRegister;
pub use self::table::Feature;
pub use self::table::RegisterInfo;
pub use self::table::RegisterTable;
pub use self::table::Regs;
pub use self::table::Role;
pub use self::table::for_each_register;
#[cfg(feature = "alloc")]
pub use self::table::validate;
pub use self::types::Bits;
pub use self::types::Type;

/// A single register, paired with a reference to its value.
///
/// Usually an enum so targets can `match` on which register it is. The methods
/// here are for generic code that doesn't care.
///
/// It's fine if this type includes registers that not all targets have -
/// `gdbstub` only ever constructs variants that [`Target::arch`] says exist.
///
/// [`Target::arch`]: crate::target::Target::arch
pub trait Register {
    /// The register number debuggers use to refer to this register.
    fn num(&self) -> u16;

    /// The register's value in the target's byte order.
    fn as_bytes(&self) -> &[u8];
}

/// Use raw `(register_number, value_bytes)` pairs as-is.
impl Register for (u16, &mut [u8]) {
    fn num(&self) -> u16 {
        self.0
    }

    fn as_bytes(&self) -> &[u8] {
        self.1
    }
}

/// Breakpoint kind for specific architectures.
///
/// This trait corresponds to the _kind_ field of the "z" and "Z" breakpoint
/// packets, as documented [here](https://sourceware.org/gdb/onlinedocs/gdb/Packets.html#insert-breakpoint-or-watchpoint-packet).
///
/// A breakpoint "kind" is architecture-specific and typically indicates the
/// size of the breakpoint in bytes that should be inserted. As such, most
/// architectures will set `BreakpointKind = usize`.
///
/// Some architectures, such as ARM and MIPS, have additional meanings for
/// _kind_. See the [Architecture-Specific Protocol Details](https://sourceware.org/gdb/current/onlinedocs/gdb/Architecture_002dSpecific-Protocol-Details.html#Architecture_002dSpecific-Protocol-Details)
/// section of the GBD documentation for more details.
///
/// If no architecture-specific value is being used, _kind_ should be set to
/// '0', and the `BreakpointKind` associated type should be `()`.
pub trait BreakpointKind: Sized + Debug {
    /// Parse `Self` from a raw usize.
    fn from_usize(kind: usize) -> Option<Self>;
}

impl BreakpointKind for () {
    fn from_usize(kind: usize) -> Option<Self> {
        if kind != 0 { None } else { Some(()) }
    }
}

impl BreakpointKind for usize {
    #[allow(clippy::wrong_self_convention)]
    fn from_usize(kind: usize) -> Option<Self> {
        Some(kind)
    }
}

/// Encodes architecture-specific information, such as pointer size, register
/// layout, etc...
///
/// **You probably don't need to implement this trait yourself!** Check out
/// [Picking an `Arch`](self#picking-an-arch) for much easier ways to get one.
///
/// An `Arch` can carry configuration fields (e.g: which CPU extensions are
/// enabled), letting a single type cover an entire family of architectures.
/// Targets tell `gdbstub` which configuration they use via [`Target::arch`].
///
/// # Implementing `Arch` by hand
///
/// > _Disclaimer:_ You almost certainly shouldn't need to do this! See
/// > [Picking an `Arch`](self#picking-an-arch) and
/// > [Under the hood](self#under-the-hood) first.
///
/// Still here? At a high level, there are two things to do: list the
/// architecture's registers (see
/// [`describe_registers`](Self::describe_registers)) and decide on the types
/// targets use to access them. `gdbstub` doesn't care what these look like, so
/// go with whatever works best for you!
///
/// The best place to start is the
/// [source code of `GenericArch`](https://github.com/daniel5151/gdbstub/blob/master/src/arch/generic.rs),
/// which uses the simplest types possible: raw register numbers and byte
/// slices.
///
/// Structs and enums are a lot nicer to work with, though you'll have to write
/// the code that turns a buffer into one of them. To get an idea of what that
/// looks like, take a peek at [what the macros generate](typed#under-the-hood).
///
/// Whichever types you end up with, make sure to call [`validate`] in a test!
///
/// [`Target::arch`]: crate::target::Target::arch
pub trait Arch {
    /// The architecture's pointer size (e.g: `u32` on a 32-bit system).
    type Usize: Debug + FromPrimitive + PrimInt + Unsigned + BeBytes + LeBytes;

    /// All bulk-access registers (excluding
    /// [on-demand registers](RegisterTable#on-demand-registers)), passed to
    /// `read_registers` and `write_registers`.
    ///
    /// Usually a struct of mutable references.
    type Registers<'a>;

    /// A single register paired with a mutable reference to its value. Used by
    /// [`SingleRegisterAccess`] and [`StopReasonReporter::add_reg`].
    ///
    /// Usually an enum of mutable references.
    ///
    /// [`SingleRegisterAccess`]: crate::target::ext::base::single_register_access::SingleRegisterAccess
    /// [`StopReasonReporter::add_reg`]: crate::stub::state_machine::StopReasonReporter::add_reg
    type Register<'a>: Register;

    /// The architecture's breakpoint "kind", used to determine the "size"
    /// of breakpoint to set. See [`BreakpointKind`] for more details.
    type BreakpointKind: BreakpointKind;

    /// The name debuggers know this architecture by (e.g: `armv4t` or
    /// `i386:x86-64`).
    ///
    /// To get a list of names GDB recognizes, run `set architecture` (without
    /// any arguments).
    fn architecture(&self) -> Option<&str>;

    /// List all of the architecture's registers.
    ///
    /// Everything debuggers know about a target's registers comes from here, so
    /// make sure to include all of them!
    ///
    /// ```
    /// # use gdbstub::arch::{Feature, RegisterTable, Regs, Role, Type};
    /// # struct MyArch { has_fpu: bool }
    /// static CORE: Feature<'_> = Feature {
    ///     name: "my-arch.core",
    ///     regs: &[
    ///         Regs::new(0, "r0 r1 r2 r3 r4 r5 r6 r7", 32),
    ///         Regs::new(8, "pc", 32)
    ///             .with_type(&Type::CODE_PTR)
    ///             .with_role(Role::PC),
    ///     ],
    /// };
    ///
    /// static FPU: Feature<'_> = Feature {
    ///     name: "my-arch.fpu",
    ///     regs: &[Regs::new(9, "f0 f1 f2 f3", 64).with_type(&Type::F64)],
    /// };
    ///
    /// # impl MyArch {
    /// fn describe_registers(&self, table: &mut RegisterTable<'_>) {
    ///     table.feature(&CORE);
    ///     if self.has_fpu {
    ///         table.feature(&FPU);
    ///     }
    /// }
    /// # }
    /// ```
    ///
    /// The list must stay the same for as long as a debugger is connected. Use
    /// [`validate`] to check it for mistakes!
    fn describe_registers(&self, table: &mut RegisterTable<'_>);

    /// Turn a raw byte buffer into [`Self::Registers`].
    ///
    /// `buf` holds all non-on-demand registers in ascending register-number
    /// order, with no padding.
    ///
    /// Returns `None` if `buf` has the wrong size.
    fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<Self::Registers<'a>>;

    /// Turn a register number and its raw value buffer into [`Self::Register`].
    ///
    /// Returns `None` if there's no such register or if `buf` has the wrong
    /// size.
    fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<Self::Register<'a>>;

    /// How many bytes [`view_registers`](Self::view_registers) expects.
    ///
    /// Useful for figuring out [how large the packet buffer needs to be].
    ///
    /// # Overriding this
    ///
    /// The default implementation adds up the size of all non-on-demand
    /// registers in [`describe_registers`](Self::describe_registers).
    /// Overriding it saves space on targets that don't
    /// [send register descriptions], since register name strings won't have to
    /// be kept around in the binary.
    ///
    /// [how large the packet buffer needs to be]:
    ///     crate::stub::GdbStubBuilder::packet_buffer_size
    /// [send register descriptions]:
    ///     crate::target::Target::use_target_description_xml
    #[inline(always)]
    fn view_size(&self) -> usize {
        table::view_size(self)
    }

    /// (Optimization) Size of register `num` in bytes, or `None` if there's no
    /// such register.
    ///
    /// See [`view_size`](Self::view_size) for why you might override this.
    #[inline(always)]
    fn register_size(&self, num: u16) -> Option<usize> {
        table::find(self, num.into()).map(|slot| slot.size)
    }
}
