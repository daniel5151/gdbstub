//! Support for registers that are sometimes unavailable.

use crate::arch::Arch;
use crate::target::Target;
use crate::target::TargetError;
use crate::target::TargetResult;
use core::cell::Cell;
use core::ops::Range;

/// Target Extension - Report that some registers are currently unavailable.
///
/// Some targets have registers that come and go (e.g: because the CPU has to be
/// in a certain mode, or because they were never saved in a core dump).
///
/// Without this extension, debuggers simply show whatever `read_registers`
/// wrote (or zero if left unset). Implementing it lets debuggers tell the
/// difference between "this register is zero" and "this register is
/// unavailable".
///
/// Registers that a target _never_ has shouldn't be part of [`Target::arch`] in
/// the first place!
///
/// ```
/// # use gdbstub::target::{Target, TargetResult};
/// # use gdbstub::target::ext::base::BaseOps;
/// use gdbstub::target::ext::base::unavailable_registers::{RegisterSet, UnavailableRegisters};
/// use gdbstub_arch::riscv::{Riscv32, RiscvRegisters}; // as an example
/// use gdbstub::arch::typed::u32_le;
/// # struct Emu { fpu_enabled: bool }
/// # impl Target for Emu {
/// #     type Arch = Riscv32;
/// #     type Error = ();
/// #     type Tid = ();
/// #     fn arch(&self) -> &Riscv32 { &Riscv32::BASE }
/// #     fn base_ops(&mut self) -> BaseOps<'_, Riscv32, (), ()> { todo!() }
/// # }
/// # impl Emu {
/// #     fn read_registers(&mut self, _: RiscvRegisters<'_, u32_le>) -> TargetResult<(), Self> { Ok(()) }
/// # }
///
/// impl UnavailableRegisters for Emu {
///     fn read_some_registers(
///         &mut self,
///         regs: RiscvRegisters<'_, u32_le>,
///         unavailable: &mut RegisterSet<'_>,
///         _tid: (),
///     ) -> TargetResult<(), Self> {
///         if let Some(fpu) = regs.f32.as_deref()
///             && !self.fpu_enabled
///         {
///             // everything except for `fcsr`
///             unavailable.insert(&fpu.f);
///         }
///         // the values of unavailable registers are ignored
///         self.read_registers(regs)
///     }
/// }
/// ```
///
/// # Debuggers may write to unavailable registers
///
/// Debuggers sometimes write _all_ registers in bulk even when you only change
/// one. Since they don't know what to write for unavailable registers, they
/// just make something up: GDB writes zeros, while LLDB writes `0xcc`.
///
/// `gdbstub` can't tell these made-up values apart from real writes. **It's up
/// to your `write_registers` implementation to ignore incoming values for
/// registers that are currently unavailable.**
///
/// # LLDB
///
/// LLDB (as of version 18) has no concept of unavailable registers and displays
/// them as repeated `0xcc` bytes. All other registers are unaffected.
pub trait UnavailableRegisters: Target {
    /// Read all currently available registers and add unavailable ones to
    /// `unavailable` (which starts empty).
    ///
    /// Called instead of `read_registers` - delegating to `read_registers` from
    /// here is usually the cleanest approach.
    ///
    /// [On-demand registers] are excluded from this method and reported via
    /// [`SingleRegisterAccess::read_register`] instead.
    ///
    /// On single threaded targets, `tid` is set to `()` and can be ignored.
    ///
    /// [On-demand registers]: crate::arch::RegisterTable#on-demand-registers
    /// [`SingleRegisterAccess::read_register`]:
    ///     super::single_register_access::SingleRegisterAccess::read_register
    fn read_some_registers(
        &mut self,
        regs: <Self::Arch as Arch>::Registers<'_>,
        unavailable: &mut RegisterSet<'_>,
        tid: Self::Tid,
    ) -> TargetResult<(), Self>;

    /// (Optional) Write all registers except those marked in `left_out`.
    ///
    /// Called instead of `write_registers` when the client explicitly omits
    /// some registers (via `xx` in a `G` packet). Omitted registers are zeroed
    /// in `regs` and must keep their existing values on the target.
    ///
    /// Neither GDB nor LLDB sends partial `G` packets, so this only matters for
    /// custom clients (e.g: clients saving and restoring register snapshots).
    ///
    /// By default, partial writes are rejected with a non-fatal error and no
    /// registers are modified.
    ///
    /// On single threaded targets, `tid` is set to `()` and can be ignored.
    fn write_some_registers(
        &mut self,
        regs: <Self::Arch as Arch>::Registers<'_>,
        left_out: &RegisterSet<'_>,
        tid: Self::Tid,
    ) -> TargetResult<(), Self> {
        let _ = (regs, left_out, tid);
        Err(TargetError::NonFatal)
    }
}

define_ext!(UnavailableRegistersOps, UnavailableRegisters);

/// A set of registers. See [`UnavailableRegisters`].
///
/// Registers are identified by references pointing directly into the `regs`
/// view passed alongside the set. You can pass a single register, a slice of
/// consecutive registers, or an entire register block:
///
/// ```
/// # use gdbstub::target::ext::base::unavailable_registers::RegisterSet;
/// # use gdbstub_arch::arm::ArmRegisters;
/// # fn example(regs: ArmRegisters<'_>, set: &mut RegisterSet<'_>) {
/// // using `gdbstub_arch::arm::ArmRegisters` as an example
/// set.insert(&regs.core.pc);
/// set.insert(&regs.core.r[8..]);
/// set.insert(regs.core);
/// # }
/// ```
///
/// Be careful not to pass a reference-to-a-reference from `regs`. This fails at
/// compile time:
///
/// ```compile_fail,E0080
/// # use gdbstub::target::ext::base::unavailable_registers::RegisterSet;
/// # use gdbstub_arch::arm::ArmRegisters;
/// # fn example(regs: ArmRegisters<'_>, set: &mut RegisterSet<'_>) {
/// set.insert(&regs.core);
/// # }
/// # // only functions that are in use are checked
/// # let _: fn(ArmRegisters<'_>, &mut RegisterSet<'_>) = example;
/// ```
///
/// Passing a local copy of a register results in a fatal error at runtime.
// DEVNOTE: `regs` views a contiguous byte buffer holding all bulk registers, so
// pointer addresses alone map each reference back to its byte range. The set is
// a 1-bit-per-byte bitmap stored in the unused tail of the packet buffer to
// avoid extra memory overhead.
pub struct RegisterSet<'a> {
    bits: &'a mut [u8],
    /// Address range of the register buffer.
    regs: Range<usize>,
    /// Set if a reference fell outside `regs`.
    misused: Cell<bool>,
}

impl<'a> RegisterSet<'a> {
    /// Bitmap size in bytes for a register buffer of `size` bytes.
    pub(crate) const fn required_space(size: usize) -> usize {
        size.div_ceil(8)
    }

    /// Create an empty set backed by `bits` for registers stored at `regs`.
    /// Returns `None` if `bits` is too small.
    pub(crate) fn new(regs: Range<*const u8>, bits: &'a mut [u8]) -> Option<Self> {
        let regs = regs.start.addr()..regs.end.addr();
        let bits = bits.get_mut(..Self::required_space(regs.len()))?;
        bits.fill(0);
        let misused = Cell::new(false);
        Some(RegisterSet {
            bits,
            regs,
            misused,
        })
    }

    /// Create a set of all bytes in `regs` whose counterpart in `marks` has any
    /// of the bits in `mask` set. `marks` is reused as storage.
    pub(crate) fn from_marks(
        regs: Range<*const u8>,
        marks: &'a mut [u8],
        mask: u8,
    ) -> Option<Self> {
        let regs = regs.start.addr()..regs.end.addr();
        let marks = marks.get_mut(..regs.len())?;
        for i in 0..marks.len() {
            // always comes before the marks that haven't been looked at yet
            let bit = u8::from(marks.get(i)? & mask != 0) << (i % 8);
            let bits = marks.get_mut(i / 8)?;
            *bits = if i % 8 == 0 { bit } else { *bits | bit };
        }
        let misused = Cell::new(false);
        Some(RegisterSet {
            bits: marks,
            regs,
            misused,
        })
    }

    /// Add one or more registers to the set.
    pub fn insert<T: PartOfRegisters + ?Sized>(&mut self, reg: &T) {
        const { T::CHECK };
        for i in self.find(core::ptr::from_ref(reg).addr(), size_of_val(reg)) {
            if let Some(bits) = self.bits.get_mut(i / 8) {
                *bits |= 1 << (i % 8);
            }
        }
    }

    /// Return `true` if `reg` (or every register in a slice/block) is in the
    /// set.
    pub fn contains<T: PartOfRegisters + ?Sized>(&self, reg: &T) -> bool {
        const { T::CHECK };
        self.find(core::ptr::from_ref(reg).addr(), size_of_val(reg))
            .all(|i| self.contains_byte(i))
    }

    pub(crate) fn contains_byte(&self, i: usize) -> bool {
        let bits = self.bits.get(i / 8);
        bits.is_some_and(|bits| bits & (1 << (i % 8)) != 0)
    }

    /// Map a pointer address and length to a byte range within `self.regs`.
    fn find(&self, addr: usize, len: usize) -> Range<usize> {
        match addr.checked_sub(self.regs.start) {
            Some(start) if start + len <= self.regs.len() => start..start + len,
            _ => {
                self.misused.set(true);
                0..0
            }
        }
    }

    /// Whether a reference outside the register buffer was passed to the set.
    pub(crate) fn is_misused(&self) -> bool {
        self.misused.get()
    }
}

/// Marker trait for types that can live inside [`Arch::Registers`].
///
/// Implemented for all types, with a compile-time assertion rejecting types
/// whose alignment is greater than 1 (such as references).
// DEVNOTE: the packet buffer has no alignment guarantees, so register types
// must have alignment 1. References have pointer alignment, which turns
// accidental `&regs.core` double-references into a compile-time error.
//
// Slices need a separate impl because they are unsized.
pub trait PartOfRegisters {
    #[doc(hidden)]
    const CHECK: ();
}

impl<T> PartOfRegisters for T {
    const CHECK: () = assert!(
        align_of::<T>() == 1,
        "expected a reference to a register. If this is a reference to a reference, remove the `&`"
    );
}

impl<T> PartOfRegisters for [T] {
    const CHECK: () = <T as PartOfRegisters>::CHECK;
}
