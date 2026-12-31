//! Community-created implementations of [`gdbstub::arch::Arch`] for various
//! architectures.
//!
//! _Note:_ If an architecture is missing from this crate, that does _not_ mean
//! that it can't be used with `gdbstub`! So-long as there's support for the
//! target architecture in GDB, it should be fairly straightforward to implement
//! `Arch` yourself using the macros in [`gdbstub::arch::typed`]. The same
//! applies if you want to add custom registers to an existing architecture in
//! this crate.
//!
//! Please consider upstreaming any missing `Arch` implementations you happen to
//! implement yourself! Aside from the altruistic motive of improving `gdbstub`,
//! upstreaming your `Arch` implementation will ensure that it's kept up-to-date
//! with any future breaking API changes.
//!
//! **Disclaimer:** These implementations are all community contributions, and
//! while they are tested (by the PR's author) and code-reviewed, it's not
//! particularly feasible to write detailed tests for each architecture! If you
//! spot a bug in any of the implementations, please file an issue / open a PR!
//!
//! # Selecting extensions
//!
//! Most architectures expose optional extensions as struct fields. Configure
//! the ones your target supports:
//!
//! ```
//! use gdbstub_arch::x86::{Simd, X86_64};
//!
//! /// Supports AVX, with all other optional extensions disabled.
//! const ARCH: X86_64 = X86_64 { simd: Simd::Avx, ..X86_64::BASE };
//! ```
//!
//! # Accessing registers
//!
//! Registers are grouped by extension. Optional extensions appear as `Option`
//! fields, which are `Some` when enabled. Extensions that can also be
//! [on-demand](#on-demand-registers) are a [`MaybeOnDemand`] instead - just call
//! `bulk` to turn it into an `Option`.
//!
//! Read and write integer registers via `get` and `set`, which handle byte
//! order conversion automatically:
//!
//! ```
//! # use gdbstub_arch::x86::X86_64Registers;
//! fn read_registers(regs: X86_64Registers<'_>) {
//!     regs.core.rip.set(0x1000);
//!     if let Some(avx) = regs.avx.bulk() {
//!         avx.ymmh[0].set(0x1234);
//!     }
//! }
//! ```
//!
//! # On-demand registers
//!
//! Some registers aren't worth sending back on every single stop. In
//! `gdbstub_arch`, on-demand registers come in two flavors:
//!
//! - **Large optional register banks** (e.g: AVX / AVX-512 on x86, FPU / SIMD
//!   on AArch64, AltiVec on PowerPC) - architectures with large register files
//!   offer options like [`Include::OnDemand`] or
//!   [`X86_64::avx_on_demand`](x86::X86_64::avx_on_demand) to keep those
//!   registers out of bulk transfers. If you're running into [packet buffer]
//!   size limits, this is a good place to start!
//! - **Large, platform-specific register sets** (e.g: AArch64
//!   [`SystemReg`](aarch64::SystemReg)s, RISC-V [`Csr`](riscv::Csr)s) -
//!   hundreds of system/control registers that vary by CPU and keep growing
//!   with new hardware revisions. Including all of them in bulk transfers would
//!   be wasteful, and maintaining exhaustive definitions in `gdbstub_arch`
//!   isn't practical, so targets pass in just the list they care about. (If you
//!   only need occasional ad-hoc inspection of lots of system registers, a
//!   custom [`MonitorCmd`] can be an even cleaner fit.)
//!
//! > _Important:_ From the perspective of `read_registers` and
//! > `write_registers`, **on-demand registers are absent** - calling
//! > [`bulk`](MaybeOnDemand::bulk) on any optional register group marked
//! > on-demand will return `None`, even though the extension is enabled! They
//! > are accessed exclusively through [`SingleRegisterAccess`], so make sure to
//! > implement that extension when using on-demand registers.
//!
//! [on-demand]: gdbstub::arch::RegisterTable#on-demand-registers
//! [packet buffer]: gdbstub::stub::GdbStubBuilder::packet_buffer_size
//! [`SingleRegisterAccess`]:
//!     gdbstub::target::ext::base::single_register_access::SingleRegisterAccess
//! [`MonitorCmd`]: gdbstub::target::ext::monitor_cmd::MonitorCmd
//!
//! # Targets that don't describe their registers
//!
//! By default, `gdbstub` sends the full list of registers from `Target::arch`
//! in `target.xml`, so debuggers automatically know your target's register
//! layout and optional extensions just work.
//!
//! If you're trying to squeeze `gdbstub` onto a flash-constrained target and
//! opt out of sending register lists (via [`TargetDescriptionXml::ArchOnly`] or
//! [`TargetDescriptionXml::Disabled`]), GDB has to fall back to its own
//! built-in [assumptions] about what registers exist, and most optional
//! extensions won't work. Without an executable to go by, GDB's defaults line
//! up with:
//!
//! - `BASE` for architectures that have one (e.g: [`X86_64::BASE`])
//! - [`Armv4tFpa`] (and _not_ [`Armv4t`]!) on 32-bit ARM
//!
//! Keep in mind that the specific binary being debugged can also change GDB's
//! expectations (e.g: GDB assumes an FPU on RISC-V when the executable uses a
//! hard-float ABI).
//!
//! [`TargetDescriptionXml::ArchOnly`]:
//!     gdbstub::target::TargetDescriptionXml::ArchOnly
//! [`TargetDescriptionXml::Disabled`]:
//!     gdbstub::target::TargetDescriptionXml::Disabled
//! [assumptions]: gdbstub::target::TargetDescriptionXml#leaving-out-registers
//! [`X86_64::BASE`]: x86::X86_64::BASE
//! [`Armv4tFpa`]: arm::Armv4tFpa
//! [`Armv4t`]: arm::Armv4t

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod aarch64;
pub mod arm;
pub mod mips;
pub mod msp430;
pub mod ppc;
pub mod riscv;
pub mod wasm;
pub mod x86;

pub use gdbstub::arch::typed::Include;
pub use gdbstub::arch::typed::MaybeOnDemand;

// used as part of intra-doc link
#[allow(unused_imports)]
use gdbstub::arch::*;

#[cfg(test)]
mod tests {
    use crate::Include;
    use crate::aarch64::*;
    use crate::arm::*;
    use crate::mips::*;
    use crate::msp430::*;
    use crate::ppc::*;
    use crate::riscv::*;
    use crate::wasm::*;
    use crate::x86::*;
    use gdbstub::arch::Arch;
    use gdbstub::arch::validate;
    use std::fmt::Debug;

    #[track_caller]
    #[allow(clippy::panic)]
    fn check(arch: impl Arch + Debug) {
        if let Err(e) = validate(&arch) {
            panic!("{arch:?}: {e}");
        }
    }

    #[test]
    fn descriptions_are_valid() {
        check(Armv4t);
        check(Armv4tFpa);
        check(Msp430);
        check(Msp430X);
        check(Wasm);
        for simd in [Simd::X87, Simd::Sse, Simd::Avx, Simd::Avx512] {
            for flags in 0..8 {
                let avx_on_demand = flags & 4 != 0;
                check(X86 {
                    simd,
                    avx_on_demand,
                });
                check(X86_64 {
                    simd,
                    avx_on_demand,
                    segment_bases: flags & 1 != 0,
                    orig_rax: flags & 2 != 0,
                });
            }
        }
        for on in [false, true] {
            check(Mips32 {
                dsp: on,
                ..Mips32::BASE
            });
            check(Mips64 {
                dsp: on,
                ..Mips64::BASE
            });
            for include in [Include::No, Include::OnDemand, Include::Yes] {
                check(PowerPc32 { altivec: include });
                check(AArch64 {
                    fpu: include,
                    system_registers: match on {
                        true => &[(SystemReg(0xc080), "a"), (SystemReg(0x8000), "b")],
                        false => &[],
                    },
                });
            }
        }
        for flen in [Flen::None, Flen::F, Flen::D] {
            for (csrs, privilege) in [
                (&[][..], false),
                (&[], true),
                (&[(Csr(0xfff), "last"), (Csr(4), "first")], true),
            ] {
                check(Riscv32 {
                    flen,
                    csrs,
                    privilege,
                    ..Riscv32::BASE
                });
                check(Riscv64 {
                    flen,
                    csrs,
                    privilege,
                    ..Riscv64::BASE
                });
            }
        }
    }
}
