//! Support for single-register read/write access.

use crate::arch::Arch;
use crate::target::Target;
use crate::target::TargetResult;

/// Target Extension - Support for single-register access.
///
/// While this is an optional feature, it is **highly recommended** to
/// implement it when possible, as it can significantly improve performance
/// on certain architectures.
///
/// If this extension is not implemented, the GDB client will fall-back to
/// accessing _all_ registers, even in cases where it only requires knowing a
/// single register's value.
///
/// # When to implement this
///
/// This extension is **required** if the target's [`Arch`] includes any
/// [on-demand registers], since those are not accessible via `read_registers`
/// and `write_registers`.
///
/// Implementing it also allows using a smaller packet buffer. See
/// [`GdbStubBuilder::packet_buffer_size`].
///
/// [on-demand registers]: crate::arch::RegisterTable#on-demand-registers
/// [`GdbStubBuilder::packet_buffer_size`]:
///     crate::stub::GdbStubBuilder::packet_buffer_size
pub trait SingleRegisterAccess: Target {
    /// Read the value of a single register.
    ///
    /// `reg` tells you which register to read and gives you a mutable reference
    /// to write its value into.
    ///
    /// The `thread_id` field identifies which thread the value should be read
    /// from. On single threaded targets, `thread_id` is set to `()` and can
    /// be ignored.
    ///
    /// If the register currently has no value, return
    /// [`Availability::Unavailable`]. Targets with conditionally unavailable
    /// registers should also implement [`UnavailableRegisters`] so bulk reads
    /// report them consistently rather than showing zero.
    ///
    /// If the requested register could not be accessed, an appropriate
    /// non-fatal error should be returned.
    ///
    /// [`UnavailableRegisters`]:
    ///     super::unavailable_registers::UnavailableRegisters
    fn read_register(
        &mut self,
        thread_id: Self::Tid,
        reg: <Self::Arch as Arch>::Register<'_>,
    ) -> TargetResult<Availability, Self>;

    /// Write to a single register on the target.
    ///
    /// `reg` tells you which register to write to and carries its new value.
    ///
    /// The `thread_id` field identifies which thread the value should be
    /// written to. On single threaded targets, `thread_id` is set to `()`
    /// and can be ignored.
    ///
    /// If the requested register could not be accessed (e.g: because it's
    /// currently unavailable), an appropriate non-fatal error should be
    /// returned.
    fn write_register(
        &mut self,
        thread_id: Self::Tid,
        reg: <Self::Arch as Arch>::Register<'_>,
    ) -> TargetResult<(), Self>;
}

define_ext!(SingleRegisterAccessOps, SingleRegisterAccess);

/// Whether a register currently has a value. See
/// [`SingleRegisterAccess::read_register`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Availability {
    /// The register's value has been written into `reg`.
    Available,
    /// The register currently has no known value. Any value written to `reg` is
    /// ignored.
    Unavailable,
}
