All notable changes to this project will be documented in this file.

This project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

# 0.4.0-dev

**Bumps required `gdbstub` version to 0.8.0**.

See the [transition guide](../docs/transition_guide.md#changes-to-gdbstub_arch) for guidance on upgrading from `0.3.x` to `0.4`.

Every architecture has been rewritten on top of `gdbstub`'s new `arch::typed` macros [\#169](https://github.com/daniel5151/gdbstub/issues/169). As part of this:

- Extensions are now selected using fields, instead of having a separate type for each combination (e.g: `X86_64_SSE` is now `X86_64::BASE`) [\#12](https://github.com/daniel5151/gdbstub/issues/12)
- All registers are now listed in the target description (for LLDB compatibility) [\#148](https://github.com/daniel5151/gdbstub/issues/148)
- Large SIMD registers can be marked as "on-demand", which reduces the required packet buffer size
- Removed the `reg` modules, in favor of having register types live alongside their architecture (e.g: `arm::reg::ArmCoreRegs` is now `arm::ArmRegisters`)
- Removed the various `RegId` types, in favor of enums that also carry the register's value (e.g: `arm::reg::id::ArmCoreRegId` is now `arm::ArmRegister`)
- Register values are now accessed via `get` and `set`

#### Per-Arch Changes

- AArch64: (breaking) Removed the built-in list of system registers, in favor of having targets list the ones they support (via `system_registers`)
  - _GDB would read and write back all 800+ of them whenever calling a function from the debugger!_
- AArch64: (breaking) Floating point + SIMD registers are now opt-in (via `fpu`)
- AArch64: Fix `fpsr` and `fpcr` being swapped when reading/writing all registers at once
- ARM: (breaking) Removed the (long obsolete) FPA registers from `Armv4t`, in favor of a separate `Armv4tFpa`
  - _Note:_ Targets that don't use `TargetDescriptionXml::Full` should use `Armv4tFpa`, as GDB will assume that these registers are present
- MIPS: (breaking) Removed the (Linux-specific) `restart` register
- MIPS: (breaking bugfix) `Mips32` and `Mips64` now send registers as big-endian, instead of always using little-endian
  - Little-endian targets should use `Mips<u32_le>` and `Mips<u64_le>` instead
- MSP430: (breaking bugfix) `Msp430` registers are now 32 bits wide, as expected by GDB
- MSP430: Fix capitalization of the `msp430X` architecture name
- PowerPC: Add support for `SingleRegisterAccess` [\#29](https://github.com/daniel5151/gdbstub/issues/29)
- PowerPC: (breaking) AltiVec registers are now opt-in (via `altivec`)
- RISC-V: Add support for floating point registers when reading/writing all registers at once
- RISC-V: (breaking) Floating point registers, CSRs, and the `priv` register are now opt-in (via `flen`, `csrs`, and `privilege`)
- x86/x64: Add support for AVX
- x64: Add support for AVX-512, `fs_base` + `gs_base`, and Linux's `orig_rax` [\#52](https://github.com/daniel5151/gdbstub/issues/52)
- x86: (breaking) SSE registers are now opt-in (via `simd`)

# 0.3.3

- Add support for Wasm [\#192](https://github.com/daniel5151/gdbstub/pull/192) ([cfallin](https://github.com/cfallin))

# 0.3.2

- x86: Remove "padding" bytes from x86 register packet [\#171](https://github.com/daniel5151/gdbstub/pull/171) ([cadmic](https://github.com/cadmic))

# 0.3.1

- RISC-V: List all integer registers (for lldb compatibility) [\#149](https://github.com/daniel5151/gdbstub/pull/149) ([danlehmann](https://github.com/danlehmann))

# 0.3.0

#### Breaking Arch Changes

- Entirely removed `SingleStepGdbBehavior` APIs

# 0.2.4

- Add support for AArch64 [\#109](https://github.com/daniel5151/gdbstub/pull/109) ([ptosi](https://github.com/ptosi))

# 0.2.3

- Fix missing reg_id mapping in `Armv4t` (24 => Fps)

# 0.2.2

- Remove faulty target.xml from mips64 arch

# 0.2.1

- Removed all remaining instances of `SingleStepGdbBehavior::Unknown` [\#95](https://github.com/daniel5151/gdbstub/pull/95) ([bet4it](https://github.com/bet4it))

# 0.2.0

**Bumps required `gdbstub` version to 0.6.0**.

#### Breaking Arch Changes

- Improved support + fixes for `Msp430` [\#62](https://github.com/daniel5151/gdbstub/pull/62) ([mchesser](https://github.com/mchesser))
- `X86_64CoreRegId`: Change rip size to 8 [\#87](https://github.com/daniel5151/gdbstub/pull/87) ([gz](https://github.com/gz))
- Removed `RegId` template parameters from the following `Arch` implementations:
  - x86/x64
  - MIPS
  - MSP-430

# 0.1.0

**Bumps required `gdbstub` version to 0.5.0**.

- **`gdbstub::arch` has been moved into a separate `gdbstub_arch` crate**
  - _See [\#45](https://github.com/daniel5151/gdbstub/issues/45) for details on why this was done._
- (x86) Break GPRs & SRs into individual fields/variants [\#34](https://github.com/daniel5151/gdbstub/issues/34)
