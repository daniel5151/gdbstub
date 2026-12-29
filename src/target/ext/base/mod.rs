//! Base operations required to debug most targets (e.g: read/write
//! memory/registers, step/resume, etc...)
//!
//! It is **highly recommended** that single threaded targets implement the
//! simplified `singlethread` API, as `gdbstub` includes optimized
//! implementations of certain internal routines when operating in single
//! threaded mode.

use self::single_register_access::SingleRegisterAccess;
use self::unavailable_registers::UnavailableRegisters;
use crate::arch::Arch;
use crate::common::IsValidTid;

pub mod multithread;
pub mod reverse_exec;
pub mod single_register_access;
pub mod singlethread;
pub mod unavailable_registers;

/// Base required operations for single/multi threaded targets.
pub enum BaseOps<'a, A, E, Tid> {
    /// Single-threaded target
    SingleThread(&'a mut dyn singlethread::SingleThreadBase<Arch = A, Error = E, Tid = Tid>),
    /// Multi-threaded target
    MultiThread(&'a mut dyn multithread::MultiThreadBase<Arch = A, Error = E, Tid = Tid>),
}

pub(crate) enum ResumeOps<'a, A, E, Tid> {
    /// Single-threaded target
    SingleThread(&'a mut dyn singlethread::SingleThreadResume<Arch = A, Error = E, Tid = Tid>),
    /// Multi-threaded target
    MultiThread(&'a mut dyn multithread::MultiThreadResume<Arch = A, Error = E, Tid = Tid>),
}

impl<'a, A: Arch, E, Tid: IsValidTid> BaseOps<'a, A, E, Tid> {
    #[inline(always)]
    pub(crate) fn resume_ops(self) -> Option<ResumeOps<'a, A, E, Tid>> {
        let ret = match self {
            BaseOps::SingleThread(ops) => ResumeOps::SingleThread(ops.support_resume()?),
            BaseOps::MultiThread(ops) => ResumeOps::MultiThread(ops.support_resume()?),
        };
        Some(ret)
    }

    #[inline(always)]
    pub(crate) fn single_register_access(
        self,
    ) -> Option<&'a mut dyn SingleRegisterAccess<Arch = A, Error = E, Tid = Tid>> {
        match self {
            BaseOps::SingleThread(ops) => ops.support_single_register_access(),
            BaseOps::MultiThread(ops) => ops.support_single_register_access(),
        }
    }

    #[inline(always)]
    pub(crate) fn unavailable_registers(
        self,
    ) -> Option<&'a mut dyn UnavailableRegisters<Arch = A, Error = E, Tid = Tid>> {
        match self {
            BaseOps::SingleThread(ops) => ops.support_unavailable_registers(),
            BaseOps::MultiThread(ops) => ops.support_unavailable_registers(),
        }
    }
}
