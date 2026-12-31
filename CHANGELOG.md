All notable changes to this project will be documented in this file.

This project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

# 0.8.0-dev

`gdbstub` 0.8 is _finally_ here, and boy - is it a doozy!

This massive release renovates some of the oldest APIs in `gdbstub`, giving them the overhaul they've needed for _years_. Some highlights include:

- A ground-up rework of the `Arch` API
  - Over the years, everything `gdbstub` needed to know about a target's registers ended up scattered across a whole bunch of incrementally added APIs: `Registers`, `RegId`, `target_description_xml`, `lldb_register_info`, `TargetDescriptionXmlOverride`, `LldbRegisterInfoOverride`, etc...
  - In `0.8`, these have all been replaced by a single, unified design: list an architecture's registers _once_, and `gdbstub` takes care of the rest!
  - Picking which architecture extensions to support is now as easy as setting a field, e.g: `X86_64 { simd: Simd::Avx, ..X86_64::BASE }`
  - Thanks to a new family of proc-macros, implementing a custom `Arch` is now as easy as writing a struct that lists its registers. No more hand-written (de)serialization code, register ID mappings, or target description XML!
- A new type-safe API for reporting stop reasons, with _far_ fewer footguns!
  - Reporting a breakpoint, watchpoint, or syscall that your target never claimed to support is now a compile-time error, instead of a fatal error in the middle of a debugging session.
- `gdbstub` is now **100% free of `unsafe` code**!
- `gdbstub` is now _even smaller_ on embedded targets. Compared to `0.7.10`, the in-tree `example_no_std` has shrunk by ~38% without compromising _any_ functionality!
- _Much_ better support for LLDB, including complete register lists for every architecture in `gdbstub_arch`
- A brand new end-to-end test suite, which puts `gdbstub` through its paces using real versions of GDB and LLDB
  - This has already turned up quite a few long-standing bugs. Check out the Bugfixes section below for details!
- Plenty of other quality-of-life improvements, including but not limited to:
  - Sending text to the GDB client's console while the target is running
  - Generating memory maps and library lists without having to write any XML
  - ...and many more!

See below for a comprehensive rundown of everything that's changed.

> _Note:_ While this release does come with quite a few breaking changes, the core IDET-based `Target` API has remained much the same, which should make porting code over from `0.7.x` to `0.8` pretty mechanical. That being said, there are a couple of behavioral changes that the Rust compiler _can't_ catch, so please don't skip the transition guide! See the [`transition_guide.md`](./docs/transition_guide.md) for guidance on upgrading from `0.7.x` to `0.8`.

And as always, a huge shoutout to the folks who contributed PRs, Issues, and ideas to `gdbstub` - this release wouldn't have been possible without you! Special shoutouts to [jonathanzetier](https://github.com/jonathanzetier) for reworking scheduler locking and helping lay the groundwork for multi-process support, [cfallin](https://github.com/cfallin) for the work on expedited registers that helped shape the new stop reason API, and [dblnz](https://github.com/dblnz) and [xobs](https://github.com/xobs) for their protocol improvements and fixes.

Cheers!

#### New Features

- Added `arch::typed` - a set of macros that derive everything about an architecture from plain structs listing its registers. [\#169](https://github.com/daniel5151/gdbstub/issues/169)
  - _Note:_ This lives behind the new `macros` feature (enabled by default), which pulls in `syn`, `zerocopy`, and the new `gdbstub_macros` crate.
- Added `arch::GenericArch` - a unified "blessed" `Arch` impl for users that handle targets dynamically at the implementation level. [\#53](https://github.com/daniel5151/gdbstub/issues/53)
  - _Several projects (such as [`probe-rs`](https://probe.rs/), [`udbserver`](https://github.com/bet4it/udbserver), and [`icicle-emu`](https://github.com/icicle-emu/icicle-emu)) have had to hand-roll their own version of this, which should no longer be necessary!_
- Added a new type-safe API for reporting stop reasons (`StopReasonReporter`), replacing the old `StopReason` enums. [\#198](https://github.com/daniel5151/gdbstub/pull/198)
  - Reporting `swbreak`, `hwbreak`, `watch`, or `catch_syscall` without implementing the corresponding IDET is now a compile-time error!
  - Expedited registers can now be reported when using `GdbStub::run_blocking`, instead of only when using the `GdbStubStateMachine` API directly.
  - Stop reasons can now specify which CPU core they occurred on (via `add_core`).
- Removed _all_ `unsafe` code from `gdbstub`, which is now unconditionally `#![forbid(unsafe_code)]`
- Target descriptions now list all of the target's registers by default [\#148](https://github.com/daniel5151/gdbstub/issues/148)
  - This should improve LLDB compatibility, as LLDB doesn't find any registers if it's only sent an `<architecture>` declaration (and versions prior to LLDB 19 may even crash)
- Added `console_writer` to `state::Running` and `run_blocking::SimpleStub` - send text to the GDB client's console while the target is running! [\#51](https://github.com/daniel5151/gdbstub/issues/51)
- Added APIs to generate XML documents on-the-fly (even without `alloc`!), without having to format them by hand. [\#143](https://github.com/daniel5151/gdbstub/issues/143)
  - `MemoryMapXml`, `LibrariesXml`, and `LibrariesSvr4Xml` - typed builders for each kind of document.
- `Auxv` - Added `AuxvWriter::entry`, to write auxiliary vector entries without having to encode them by hand.
- Added support for the `x` packet - more efficient bulk-reads from memory (superseding the `m` packet). [\#186](https://github.com/daniel5151/gdbstub/pull/186) ([dblnz](https://github.com/dblnz))
  - _Note:_ This is disabled by default, as it breaks compatibility with older versions of LLDB (see [\#163](https://github.com/daniel5151/gdbstub/issues/163) for details). It can be enabled via `Target::use_x_lowcase_packet`.
- Added the `exec` stop reason - report that the target has executed a new program (i.e: called `execve`). [\#185](https://github.com/daniel5151/gdbstub/issues/185)
- Registers can be marked as "on-demand", excluding them from bulk register reads/writes (i.e: the `g` and `G` packets).
  - _Useful for registers that are large and/or slow to access. The debugger still knows that they exist, but will access them one at a time via `SingleRegisterAccess`._
- Reliability: when using a dynamically allocated packet buffer, `gdbstub` intelligently selects a size based on the size of the target's bulk-access registers.
- Improved various error messages reported by `GdbStubError`. Among other things, they now specify if an error was caused by the client, the target, or the connection.

#### New Protocol Extensions

- `{Single,Multi}ThreadBase > UnavailableRegisters` - Targets can now dynamically report that certain registers are unavailable when responding to bulk register read requests. [\#204](https://github.com/daniel5151/gdbstub/issues/204)
  - Can also be used to support clients that only write a subset of registers as part of a `G` packet.

#### Breaking API Changes

- Removed the `paranoid_unsafe` feature (as there's no longer any `unsafe` code left to opt out of!)
- `gdbstub` now has an official MSRV: Rust 1.88
  - _The MSRV may be raised by a new `0.x` release, but never by a patch release._
- `Arch` API:
  - Entirely reworked how architectures are described. Each `Arch` now has a single list of registers that everything else gets derived from, along with configuration fields for things like architecture extensions. [\#12](https://github.com/daniel5151/gdbstub/issues/12)
    - _Previously, registers could end up being described in up to five different places, without anything checking that they actually agreed with one another!_
  - Removed the `Registers` trait, in favor of typed views over the packet buffer
  - Removed the `RegId` trait, in favor of `Arch::Register`: an enum whose variants carry a typed reference to the register's value [\#29](https://github.com/daniel5151/gdbstub/issues/29)
  - Removed `target_description_xml`, `lldb_register_info`, and the `arch::lldb` module, as `gdbstub` now generates all of this from the list of registers
- `Target` APIs:
  - Removed `TargetDescriptionXmlOverride` and `LldbRegisterInfoOverride`, in favor of returning an `Arch` that was constructed at runtime from `Target::arch` (e.g: `GenericArch`)
  - `MultiThreadResume` [\#197](https://github.com/daniel5151/gdbstub/pull/197) ([jonathanzetier](https://github.com/jonathanzetier))
    - Removed `MultiThreadSchedulerLocking`, in favor of having threads without a resume action remain stopped (instead of being implicitly continued) [\#200](https://github.com/daniel5151/gdbstub/issues/200)
      - _Since `0.7.9`, targets that didn't implement this IDET would run into a fatal error whenever GDB tried to resume just a single thread (while keeping all others stopped)._
    - `set_resume_action_continue` now takes an `Option<Tid>`, where `None` refers to all threads
  - `HostIo`
    - Removed the `count` parameter from `pread`, as `buf` now has the correct length to begin with
    - `readlink` now returns the path via `HostIoOutput`, removing the limit on its length [\#70](https://github.com/daniel5151/gdbstub/issues/70)
  - `SingleThreadBase`/`MultiThreadBase`
    - `{read,write}_registers` now use the typed register views provided by the `Arch`
  - `SingleRegisterAccess`
    - `{read,write}_register` now take an `Arch::Register`, instead of a separate register ID and byte buffer
    - `read_register` now returns an `Availability`, instead of a `usize`
  - `ExtendedMode > ConfigureAslr`
    - (breaking bugfix) The `enabled` parameter of `cfg_aslr` is no longer inverted
  - `MemoryMap`, `Libraries`, `LibrariesSvr4`, `ExecFile`, `Auxv`
    - Methods now take `&mut self`, and return data via a writer, instead of having to copy the requested chunk into a `&mut [u8]` buffer
  - `ThreadExtraInfo`
    - `thread_extra_info` now takes `&mut self`, and returns data via a `ThreadExtraInfoWriter`
  - `use_target_description_xml` now returns a `TargetDescriptionXml` instead of a `bool`
  - Added `fn arch`, which returns the target's `Arch`
  - Added `type Tid`, which should be `()` for single-threaded targets, and `common::Tid` for multi-threaded targets. [\#198](https://github.com/daniel5151/gdbstub/pull/198)
    - Removed the `Tid` type parameter from `SingleRegisterAccess`, `ReverseCont`, and `ReverseStep`, in favor of `Self::Tid`
    - `ThreadExtraInfo` and `Wasm` now use `Self::Tid`, instead of always using `common::Tid`
    - _Aside from cleaning up the API, this also lays the groundwork for multi-process support._
- `GdbStub` APIs:
  - Removed `BaseStopReason`, `SingleThreadStopReason`, `MultiThreadStopReason`, and `IntoStopReason`, in favor of `StopReasonReporter`
    - Instead of constructing an `enum`, stop reasons are now reported by calling the corresponding method (e.g: `SwBreak(tid)` is now `report_stop.swbreak(tid)?.done()`). See [\#195](https://github.com/daniel5151/gdbstub/issues/195) for details and rationale.
  - Removed `report_stop_with_regs`, in favor of `StopReasonReporter::add_reg`
  - `BlockingEventLoop::wait_for_stop_reason` now takes a `SimpleStub` instead of a `&mut Connection`, which is used to access the connection and report events [\#198](https://github.com/daniel5151/gdbstub/pull/198)
    - Removed `type StopReason`, which is no longer necessary
  - Targets can no longer report a stop reason directly from the Ctrl-C interrupt handler. Instead, they should make a note of the interrupt (e.g: by setting a flag), and report a stop reason via the usual `report_stop` API once they've actually stopped. [\#198](https://github.com/daniel5151/gdbstub/pull/198)
    - `BlockingEventLoop::on_interrupt` no longer returns a stop reason, and `state::CtrlCInterrupt::interrupt_handled` no longer accepts one
    - _This avoids situations where the GDB client thinks that the target has stopped, even though it's actually still running._
    - See the [transition guide](./docs/transition_guide.md#ctrl-c-interrupts-no-longer-report-a-stop-reason-directly) for an example
  - `GdbStubStateMachine` is now driven via `&mut self` + a zero-sized `StateToken`, instead of being passed around by value
    - _LLVM did a pretty poor job at optimizing out all those moves, so switching to in-place manipulation has substantially reduced binary sizes!_
    - Removed `GdbStubStateMachineInner`, in favor of using the types in `state` directly (e.g: `state::Running`)
  - The packet buffer must now be large enough to fit all of the target's registers. If it isn't, `gdbstub` will return an error right away.
    - _In exchange, reading/writing registers no longer requires keeping a copy of all the target's registers on the stack!_
    - See the docs for `GdbStubBuilder::packet_buffer_size` for details

#### Bugfixes

- Don't end the session when receiving a nack in no-ack mode. [\#202](https://github.com/daniel5151/gdbstub/pull/202) ([xobs](https://github.com/xobs))
- Fix LLDB failing to resume targets that use a `Connection` with buffered writes ("Resume timed out")
  - _Packet acknowledgements weren't getting flushed until the target stopped again._
- `&mut dyn Target` and `Box<dyn Target>` no longer ignore the target's implementation of `Flash`, `HostInfo`, `ProcessInfo`, `Libraries`, `LibrariesSvr4`, `Wasm`, and `use_{fork,vfork,vforkdone}_stop_reason`
  - _This is now enforced using the `clippy::missing_trait_methods` lint, so it shouldn't happen again!_
- Fix GDB's `kill` command outside of extended mode, by responding to the `vKill` packet
- Fix restarting the target via the `R` packet, which would end the session
  - _As it turns out, GDB doesn't actually follow its own docs when sending this packet lol. The docs say that `R` is followed by two hex digits, but GDB only sends one (i.e: `R0`), which `gdbstub` would reject._
  - `gdbstub` also no longer responds to this packet. GDB doesn't expect a response, and would mistake it for the response to the _next_ packet it sent.
- Fix `reverse-stepi` (among others) acting on the wrong thread after a different thread has stopped
- Fix fatal errors in extended mode, caused by mistaking a packet for a different one that starts with the same prefix
  - `qCRC` (used by GDB's `compare-sections`) was mistaken for `qC`
  - `vAttachName` (used by LLDB) was mistaken for `vAttach`
- `G` packets that leave out certain registers no longer overwrite those registers with zeros [\#204](https://github.com/daniel5151/gdbstub/issues/204)
  - These packets are now rejected with a non-fatal error, unless the target opts-in to supporting them via `UnavailableRegisters`
- Fix panics that weren't getting optimized out at `opt-level=z`, or when using certain protocol extensions (`Tracepoints` and `HostIoReadlink`)
- Implementing `Tracepoints` no longer prevents other, unimplemented protocol extensions from being dead-code-eliminated
  - See [`52a335a5`](https://github.com/daniel5151/gdbstub/commit/52a335a41a7d102dc373a4560f94b3e50a0d51d2) for more details.
- Fix integer overflow when parsing `QTDP` packets that contain bytecode expressions
- Remove stray `;` from the `endian` field of `qHostInfo` and `qProcessInfo` responses

#### Internal Improvements

- _Finally_ added end-to-end tests, which run against real versions of GDB and LLDB!
  - Each test launches an actual debugger, and connects it to a stub running _inside_ the test process. This makes it possible to check both ends of the connection: what the debugger printed, _and_ which methods `gdbstub` called on the target.
  - Tests are written as transcripts of a debugging session, which makes them super easy to read (and write!)
  - Tests aren't allowed to send hand-written packets (i.e: via escape hatches like GDB's `maint packet`). If a test needs to exercise a specific packet, it has to coax the debugger into sending it using regular commands and settings (e.g: `set remote verbose-resume-packet off`).
    - _After all, the whole point is to test what debuggers actually send, and not what we think they send!_
  - Check out the [`gdbstub_e2e` README](./gdbstub_e2e/README.md) for more details, or run them yourself using `cargo xtask e2e`
- Substantially reduced binary size. Compared to `0.7.10`, the in-tree `example_no_std` is ~38% smaller! (e.g: `11069` bytes -> `6810` bytes on `thumbv7m`)
  - _Note:_ `example_no_std` uses `TargetDescriptionXml::ArchOnly`. Using the default of `TargetDescriptionXml::Full` adds another ~2-3 KB.
  - See [`codegen_size_exploration.md`](./docs/codegen_size_exploration.md) for details on what worked (and what didn't)
- Replaced the various CI and binary size shell scripts with `cargo xtask`
  - `cargo xtask ci` runs all CI checks locally
  - `cargo xtask codegen` includes various checks for binary size, panics, and dead-code-elimination
- CI improvements
  - Run no-panic checks on more targets and `opt-level`s
  - Check that unimplemented protocol extensions get dead-code-eliminated
  - Pin the versions of Rust and Ubuntu
- Documentation
  - Added proper module-level docs for the `GdbStubStateMachine` API [\#94](https://github.com/daniel5151/gdbstub/issues/94)
  - Document how to work with big-endian and bi-endian targets [\#26](https://github.com/daniel5151/gdbstub/issues/26)
  - Added several docs that explore the design of various `gdbstub` internals (see `docs/*_exploration.md`)
- Examples
  - Both `armv4t` examples now share an emulator
  - `armv4t` now has working reverse execution, hardware breakpoints, and syscall catching
  - Fix bogus memory map in `armv4t` example
- Skip a redundant roundtrip at the end of every `qXfer` transfer
- Replaced the internal `commands!` macro with plain ol' code
- Switched to the 2024 edition
- Various formatting + clippy lint fixes [\#203](https://github.com/daniel5151/gdbstub/pull/203), [\#205](https://github.com/daniel5151/gdbstub/pull/205) ([xobs](https://github.com/xobs))
- Lots of other misc internal refactoring and cleanup

# 0.7.10

#### New Features

- `GdbStubStateMachineInner::report_stop_with_regs` - new API to pass expedited register values in the stop reply T-packet. [\#189](https://github.com/daniel5151/gdbstub/pull/189) ([cfallin](https://github.com/cfallin))

#### New Protocol Extensions

- `Wasm` - (LLDB extension) Wasm-specific actions (i.e: reading Wasm call stack, and global/local/stack vars). [\#188](https://github.com/daniel5151/gdbstub/pull/188) ([cfallin](https://github.com/cfallin))
- `ProcessInfo` + `HostInfo` - (LLDB extension) Report key/value metadata about the host / process being debugged. [\#190](https://github.com/daniel5151/gdbstub/pull/190) ([cfallin](https://github.com/cfallin))

#### Internal Improvements

- Dependencies: Switch from `paste` to `pastey`. [\#187](https://github.com/daniel5151/gdbstub/pull/187) ([Maiux92](https://github.com/Maiux92))

# 0.7.9

#### New Protocol Extensions

- `MultiThreadSchedulerLocking` - Support running in [Scheduler Locking](https://sourceware.org/gdb/current/onlinedocs/gdb#index-scheduler-locking-mode) mode. [\#179](https://github.com/daniel5151/gdbstub/pull/179) ([Satar07](https://github.com/Satar07))
- `Libraries` - List a target's loaded libraries. [\#183](https://github.com/daniel5151/gdbstub/pull/183) ([mrexodia](https://github.com/mrexodia))
  - _Note:_ This is a platform-agnostic version of the existing System-V/Unix-specific `LibrariesSvr4` feature, which landed in `0.7.1`

#### Bugfixes

- Fixed a bug in the RLE encoding where a `$` would be inserted in the packet when encoding runs of 8 chars (e.g: `00000000`). [\#182](https://github.com/daniel5151/gdbstub/pull/182) ([mrexodia](https://github.com/mrexodia))

# 0.7.8

#### New Features

- `HostIo` - Add HostIoErrno::{EIO,ENOSYS} variants. [\#175](https://github.com/daniel5151/gdbstub/pull/175) ([yodel](https://github.com/yodel))

# 0.7.7

#### Bugfixes

- Add missing `alloc::borrow::ToOwned` import when building `no_std` with `alloc`. [\#174](https://github.com/daniel5151/gdbstub/pull/174) ([AdamKMeller](https://github.com/AdamKMeller))

# 0.7.6

#### New Protocol Extensions

- `Flash` - Support for GDB [flash commands](https://sourceware.org/gdb/current/onlinedocs/gdb.html/Packets.html#Packets) (e.g: `load`). [\#172](https://github.com/daniel5151/gdbstub/pull/172) ([eulerdisk](https://github.com/eulerdisk))

# 0.7.5

#### New Protocol Extensions

- `Tracepoints` - Basic [tracepoint extension](https://sourceware.org/gdb/current/onlinedocs/gdb.html/Tracepoints.html) support. [\#160](https://github.com/daniel5151/gdbstub/pull/160) ([cczetier](https://github.com/cczetier))
  - _Note:_ Most fundamental tracepoint operations are supported, but there quite a few packets / APIs that are not yet implemented. Please see the module documentation for additional details.

#### Bugfixes

- Fixed case-insensitive filename collision issue [\#166](https://github.com/daniel5151/gdbstub/issues/166) introduced in `0.7.4`

# 0.7.4 (Yanked)

_This version was yanked, as it introduced two files - `qTBuffer.rs` and `QTBuffer.rs` - that resulted in filename collisions when cloning `gdbstub` on case-insensitive filesystems._

# 0.7.3

#### New Features

- Add new `core_error` feature, to have `GdbStubError` impl `core::error::Error`. [\#154](https://github.com/daniel5151/gdbstub/pull/154) ([ultimaweapon](https://github.com/ultimaweapon))
  - _Note:_ Out of an abundance of caution, this has been put behind a
    feature-flag, as while `gdbstub` doesn't claim a strict MSRV at this time,
    it seemed unwise to have a PATCH release break folks stuck on a pre-1.81
    Rust toolchain.

# 0.7.2

#### Bugfixes

- Add workaround for vCont packets that specify a '0' (Any) thread-id
  - For more context, see [`e9a5296c`](https://github.com/daniel5151/gdbstub/commit/e9a5296c4d02f4b5b73d5738654a33d01afa8711)

#### Internal Improvements

- Various README tweaks
- Various clippy lint fixes
- Fix incorrect valid-addr check in armv4t example

# 0.7.1

#### New Protocol Extensions

- `LibrariesSvr4` - List an SVR4 (System-V/Unix) target's libraries. [\#142](https://github.com/daniel5151/gdbstub/pull/142) ([alexcrichton](https://github.com/alexcrichton))

# 0.7.0

#### Breaking API Changes

- `stub::GdbStubError` is now an opaque `struct` with a handful of methods to extract user-defined context (as opposed to being an `enum` that directly exposed all error internals to the user).
  - _This change will enable future versions of `gdbstub` to fearlessly improve error messages and infrastructure without making semver breaking changes. See [\#112](https://github.com/daniel5151/gdbstub/pull/132) for more._
- `common::Signal` is not longer an `enum`, and is instead a `struct` with a single `pub u8` field + a collection of associated constants.
  - _As a result, yet another instance of `unsafe` could be removed from the codebase!_
- `Arch` API:
  - Entirely removed `single_step_behavior`. See [\#132](https://github.com/daniel5151/gdbstub/pull/132) for details and rationale
- `Target` APIs:
  - `SingleThreadBase`/`MultiThreadBase`
    - `read_addrs` now returns a `usize` instead of a `()`, allowing implementations to report cases where only a subset of memory could be read. [\#115](https://github.com/daniel5151/gdbstub/pull/115) ([geigerzaehler](https://github.com/geigerzaehler))
  - `HostIo`
    - `bitflags` has been updated from `1.x` to `2.x`, affecting the type of `HostIoOpenFlags` and `HostIoOpenMode` [\#138](https://github.com/daniel5151/gdbstub/pull/138) ([qwandor](https://github.com/qwandor))

#### Internal Improvements

- Reformatted codebase with nightly rustfmt using `imports_granularity = "Item"`

# 0.6.6

#### New Features

- `Target::use_no_ack_mode` - toggle support for for activating "no ack mode" [\#135](https://github.com/daniel5151/gdbstub/pull/135) ([bet4it](https://github.com/bet4it))

# 0.6.5

#### New Protocol Extensions

- `ExtendedMode > CurrentActivePid` - Support reporting a non-default active PID [\#133](https://github.com/daniel5151/gdbstub/pull/129)
  - Required to fix `vAttach` behavior (see Bugfixes section below)

#### Bugfixes

- Fix for targets with no active threads [\#127](https://github.com/daniel5151/gdbstub/pull/127) ([xobs](https://github.com/xobs))
- Fix `vAttach` behavior when switching between multiple processes [\#129](https://github.com/daniel5151/gdbstub/pull/129) ([xobs](https://github.com/xobs)), and [\#133](https://github.com/daniel5151/gdbstub/pull/129)
- Minor doc fixes

# 0.6.4

#### Bugfixes

- Avoid truncating `X` packets that contain `:` and `,` as part of the payload. [\#121](https://github.com/daniel5151/gdbstub/pull/121) ([709924470](https://github.com/709924470))

#### Internal Improvements

- Various README tweaks
- Remove some `unsafe` code
- CI improvements
  - Run no-panic checks on `example_no_std`
  - Run CI on docs

# 0.6.3

#### New Features

- `SingleRegisterAccess`: Support reporting unavailable regs [\#107](https://github.com/daniel5151/gdbstub/pull/107) ([ptosi](https://github.com/ptosi))

# 0.6.2

#### New Protocol Extensions

- `MultiThreadBase > ThreadExtraInfo` - Provide extra information per-thread. [\#106](https://github.com/daniel5151/gdbstub/pull/106) ([thefaxman](https://github.com/thefaxman))
- `LldbRegisterInfo` - (LLDB specific) Report register information in the LLDB format. [\#103](https://github.com/daniel5151/gdbstub/pull/103) ([jawilk](https://github.com/jawilk))
  - This information can be statically included as part of the `Arch` implemention, or dynamically reported via the `LldbRegisterInfoOverride` IDET.

#### Bugfixes

- Report thread ID in response to `?` packet. [\#105](https://github.com/daniel5151/gdbstub/pull/105) ([thefaxman](https://github.com/thefaxman))

#### Internal Improvements

- Tweak enabled clippy lints
- Added a light dusting of `#[inline]` across the packet parsing code, crunching the code down even further
- Expanded on "no-panic guarantee" docs

# 0.6.1

#### New Features

- add LLDB-specific HostIoOpenFlags [\#100](https://github.com/daniel5151/gdbstub/pull/100) ([mrk](https://github.com/mrk-its))

# 0.6.0

After over a half-year of development, `gdbstub` 0.6 has finally been released!

This massive release delivers a slew of new protocol extensions, internal improvements, and key API improvements. Some highlights include:

- A new _non-blocking_ `GdbStubStateMachine` API, enabling `gdbstub` to integrate nicely with async event loops!
  - Moreover, on `no_std` platforms, this new API enables `gdbstub` to be driven directly via breakpoint/serial interrupt handlers!
  - This API is already being used in several Rust kernel projects, such as [`vmware-labs/node-replicated-kernel`](https://github.com/vmware-labs/node-replicated-kernel/tree/4326704/kernel/src/arch/x86_64/gdb) and [`betrusted-io/xous-core`](https://github.com/betrusted-io/xous-core/blob/7d3d710/kernel/src/debug/gdb_server.rs) to enable bare-metal, in-kernel debugging.
- `gdbstub` is now entirely **panic free** in release builds!
  - \* subject to `rustc`'s compiler optimizations
  - This was a pretty painstaking effort, but the end result is a substantial reduction in binary size on `no_std` platforms.
- Tons of new and exciting protocol extensions, including but not limited to:
  - Support for remote file I/O (reading/writing files to the debug target)
  - Fetching remote memory maps
  - Catching + reporting syscall entry/exit conditions
  - ...and many more!
- A new license: `gdbstub` is licensed under MIT OR Apache-2.0

See the [changelog](https://github.com/daniel5151/gdbstub/blob/dev/0.6/CHANGELOG.md) for a comprehensive rundown of all the new features.

While this release does come with quite a few breaking changes, the core IDET-based `Target` API has remained much the same, which should make porting code over from 0.5.x to 0.6 pretty mechanical. See the [`transition_guide.md`](./docs/transition_guide.md) for guidance on upgrading from `0.5.x` to `0.6`.

And as always, a huge shoutout to the folks who contributed PRs, Issues, and ideas to `gdbstub` - this release wouldn't have been possible without you! Special shoutouts to [gz](https://github.com/gz) and [xobs](https://github.com/xobs) for helping me test and iterate on the new bare-metal state machine API, and [bet4it](https://github.com/bet4it) for pointing out and implementing many useful API improvements and internal refactors.

Cheers!

#### New Features

- The new `GdbStubStateMachine` API gives users the power and flexibility to integrate `gdbstub` into their project-specific event loop infrastructure.
  - e.g: A global instance of `GdbStubStateMachine` can be driven directly from bare-metal interrupt handlers in `no_std` environments
  - e.g: A project using `async`/`await` can wrap `GdbStubStateMachine` in a task, yielding execution while waiting for the target to resume / new data to arrive down the `Connection`
- Removed all panicking code from `gdbstub`
  - See the [commit message](https://github.com/daniel5151/gdbstub/commit/ecbbaf72e01293b410ef3bc5970d18aa81e45599) for more details on how this was achieved.
- Introduced strongly-typed enum for protocol defined signal numbers (instead of using bare `u8`s)
- Added basic feature negotiation to support clients that don't support `multiprocess+` extensions.
- Relicensed `gdbstub` under MIT OR Apache-2.0 [\#68](https://github.com/daniel5151/gdbstub/pull/68)
- Added several new "guard rails" to avoid common integration footguns:
  - `Target::guard_rail_implicit_sw_breakpoints` - guards against the GDB client silently overriding target instructions with breakpoints if `SwBreakpoints` hasn't been implemented.
  - `Target::guard_rail_single_step_gdb_behavior` - guards against a GDB client bug where support for single step may be required / ignored on certain platforms (e.g: required on x86, ignored on MIPS)
- Added several new "toggle switches" to enable/disable parts of the protocol (all default to `true`)
  - `Target::use_x_upcase_packet` - toggle support for the more efficient `X` memory write packet
  - `Target::use_resume_stub` - toggle `gdbstub`'s built-in "stub" resume handler that returns `SIGRAP` if a target doesn't implement support for resumption
  - `Target::use_rle` - toggle whether outgoing packets are Run Length Encoded (RLE)

#### New Protocol Extensions

- `MemoryMap` - Get memory map XML file from the target. [\#54](https://github.com/daniel5151/gdbstub/pull/54) ([Tiwalun](https://github.com/Tiwalun))
- `CatchSyscalls` - Enable and disable catching syscalls from the inferior process. [\#57](https://github.com/daniel5151/gdbstub/pull/57) ([mchesser](https://github.com/mchesser))
- `HostIo` - Perform I/O operations on host. [\#66](https://github.com/daniel5151/gdbstub/pull/66) ([bet4it](https://github.com/bet4it))
  - Support for all Host I/O operations: `open`, `close`, `pread`, `pwrite`, `fstat`, `unlink`, `readlink`, `setfs`
- `ExecFile` - Get full absolute path of the file that was executed to create a process running on the remote system. [\#69](https://github.com/daniel5151/gdbstub/pull/69) ([bet4it](https://github.com/bet4it))
- `Auxv` - Access the target’s auxiliary vector. [\#86](https://github.com/daniel5151/gdbstub/pull/86) ([bet4it](https://github.com/bet4it))
- Implement `X` packet - More efficient bulk-write to memory (superceding the `M` packet). [\#82](https://github.com/daniel5151/gdbstub/pull/82) ([gz](https://github.com/gz))

#### Breaking API Changes

- `Connection` API:
  - Removed the `read` and `peek` methods from `Connection`
    - These have been moved to the new `ConnectionExt` trait, which is used in the new `GdbStub::run_blocking` API
- `Arch` API:
  - Dynamic read_register + RegId support. [\#85](https://github.com/daniel5151/gdbstub/pull/85) ([bet4it](https://github.com/bet4it))
- `Target` APIs:
  - prefix all IDET methods with `support_`
    - _makes it far easier to tell at-a-glance whether a method is an IDET, or an actual handler method.
  - Introduce strongly-typed enum for protocol defined signal numbers (instead of using bare `u8`s)
  - `Base` API:
    - Make single-stepping optional [\#92](https://github.com/daniel5151/gdbstub/pull/92)
    - Remove `GdbInterrupt` type (interrupt handling lifted to higher-level APIs)
    - Remove `ResumeAction` type (in favor of separate methods for various resume types)
  - `Breakpoints` API:
    - `HwWatchpoint`: Plumb watchpoint `length` parameter to public API
  - `TargetXml` API:
    - Support for `<xi:include>` in target.xml, which required including the `annex` parameter in the handler method.
    - `annex` is set to `b"target.xml"` on the fist call, though it may be set to other values in subsequent calls if `<xi:include>` is being used.
  - Pass `PacketBuf`-backed `&mut [u8]` as a response buffer to various APIs [\#72](https://github.com/daniel5151/gdbstub/pull/72) ([bet4it](https://github.com/bet4it))
    - Improvement over the callback-based approach.
    - This change is possible thanks to a clause in the GDB spec that specifies that responses will never exceed the size of the `PacketBuf`.
    - Also see [\#70](https://github.com/daniel5151/gdbstub/pull/70), which tracks some other methods that might be refactored to use this approach in the future.

#### Internal Improvements

- Documentation
  - Fix crates.io badges [\#71](https://github.com/daniel5151/gdbstub/pull/71) ([atouchet](https://github.com/atouchet))
  - Add `uhyve` to real-world examples [\#73](https://github.com/daniel5151/gdbstub/pull/73) ([mkroening](https://github.com/mkroening))
- Use stable `clippy` in CI
- Enable logging for responses with only alloc [\#78](https://github.com/daniel5151/gdbstub/pull/78) ([gz](https://github.com/gz))
- Lots of internal refactoring and cleanup

# 0.5.0

While the overall structure of the API has remained the same, `0.5.0` does introduce a few breaking API changes that require some attention. That being said, it should not be a difficult migration, and updating to `0.5.0` from `0.4` shouldn't take more than 10 mins of refactoring.

Check out [`transition_guide.md`](./docs/transition_guide.md) for guidance on upgrading from `0.4.x` to `0.5`.

#### New Features

- Implement Run-Length-Encoding (RLE) on outgoing packets
  - _This significantly cuts down on the data being transferred over the wire when reading from registers/memory_
- Add target-specific `kind: Arch::BreakpointKind` parameters to the Breakpoint API
  - _While emulated systems typically implement breakpoints by pausing execution once the PC hits a certain value, "real" systems typically need to patch the instruction stream with a breakpoint instruction. On systems with variable-sized instructions, this `kind` parameter specifies the size of the instruction that should be injected._
- Implement `ResumeAction::{Step,Continue}WithSignal`
- Added the `Exited(u8)`, `Terminated(u8)`, and `ReplayLog("begin"|"end")` stop reasons.
- Added `DisconnectReason::Exited(u8)` and `DisconnectReason::Terminated(u8)`.
- Reworked the `MultiThreadOps::resume` API to be significantly more ergonomic and efficient
  - See the [transition guide](https://github.com/daniel5151/gdbstub/blob/master/docs/transition_guide.md#new-multithreadopsresume-api) for more details.

#### New Protocol Extensions

- `{Single,Multi}ThreadReverse{Step,Continue}` - Support for reverse-step and reverse-continue. [\#48](https://github.com/daniel5151/gdbstub/pull/48 ) ([DrChat](https://github.com/DrChat))
- `{Single,Multi}ThreadRangeStepping` - Optional optimized [range stepping](https://sourceware.org/gdb/current/onlinedocs/gdb/Continuing-and-Stepping.html#range-stepping) support.

#### Breaking Arch Changes

- **`gdbstub::arch` has been moved into a separate `gdbstub_arch` crate**
  - _See [\#45](https://github.com/daniel5151/gdbstub/issues/45) for details on why this was done._
- (x86) Break GPRs & SRs into individual fields/variants [\#34](https://github.com/daniel5151/gdbstub/issues/34)

#### Breaking API Changes

- Base Protocol Refactors
  - Reworked the `MultiThreadOps::resume` API
  - Added a wrapper around the raw `check_gdb_interrupt` callback, hiding the underlying implementation details
  - Extracted base protocol single-register access methods (`{read,write}_register`) into separate `SingleRegisterAccess` trait
    - _These are optional GDB protocol methods, and as such, should be modeled as IDETs_
- Protocol Extension Refactors
  - Consolidated the `{Hw,Sw}Breakpoints/Watchpoints` IDETs under a single `Breakpoints` IDET + sub-IDETs
  - Added new arch-specific `kind: Arch::BreakpointKind` parameter to `add_{hw,sw}_breakpoint` methods
  - Renamed `target::ext::extended_mod::ConfigureASLR{Ops}` to `ConfigureAslr{Ops}` (clippy::upper_case_acronyms)
- Added `{Step,Continue}WithSignal` variants to `target::ext::base::ResumeAction`
- Trait Changes
  - `arch::Arch`: Added `type BreakpointKind`. Required to support arch-specific breakpoint kinds
  - `arch::Arch`: (very minor) Added [`num_traits::FromPrimitive`](https://docs.rs/num/0.4.0/num/traits/trait.FromPrimitive.html) bound to `Arch::Usize`
  - `arch::Registers`: Added `type ProgramCounter` and associated `fn pc(&self) -> Self::ProgramCounter` method. Added preemptively in anticipation of future GDB Agent support
- Removed the `Halted` stop reason (more accurate to simply return `{Exited|Terminated}(SIGSTOP)` instead).
- Removed the `Halted` disconnect reason (replaced with the `Exited` and `Terminated` stop reasons instead).
- Removed the implicit `ExtendedMode` attached PID tracking when `alloc` was available. See [`23b56038`](https://github.com/daniel5151/gdbstub/commit/23b56038) rationale behind this change.


#### Internal Improvements

- Split monolithic `GdbStubImpl` implementation into separate files (by protocol extension)
- Finally rewrite + optimize `GdbStubImpl::do_vcont`, along with streamlining its interactions with the legacy `s` and `c` packets
- Sprinkle more IDET-based dead code elimination hints (notably wrt. stop reasons)
- Remove the default `self.current_mem_tid` hack, replacing it with a much more elegant solution
- Packet Parser improvements
  - Remove last remaining bit of UTF-8 related code
  - Eliminate as much panicking bounds-checking code as possible
  - support efficient parsing of packets that are parsed differently depending on active protocol extension (namely, the breakpoint packets)
  - (currently unused) Zero-cost support for parsing `Z` and `z` packets with embedded agent bytecode expressions
- Use intra-doc links whenever possible

#### Bugfixes

- Fix `RiscvRegId` for `arch::riscv::Riscv64` [\#46](https://github.com/daniel5151/gdbstub/issues/46) ([fzyz999](https://github.com/fzyz999))

# 0.4.5

#### New Protocol Extensions

- `TargetDescriptionXmlOverride` - Allow targets to override the target description XML file (`target.xml`) specified by `Target::Arch::target_description_xml`. This is useful in cases where a `Target` is expected to be generic over multiple architectures. [\#43](https://github.com/daniel5151/gdbstub/pull/43) (with help from [DrChat](https://github.com/DrChat))

# 0.4.4

#### Bugfixes

- use `write!` instead of `writeln!` in `output!` macro [\#41](https://github.com/daniel5151/gdbstub/issues/41)

# 0.4.3

#### New Arch Implementations

- Implement `RegId` for Mips/Mips64 [\#38](https://github.com/daniel5151/gdbstub/pull/38) ([starfleetcadet75](https://github.com/starfleetcadet75))
- Implement `RegId` for MSP430 [\#38](https://github.com/daniel5151/gdbstub/pull/38) ([starfleetcadet75](https://github.com/starfleetcadet75))

# 0.4.2

#### Packaging

- Exclude test object files from package [\#37](https://github.com/daniel5151/gdbstub/pull/37) ([keiichiw](https://github.com/keiichiw))

# 0.4.1

#### New Arch Implementations

- Implement `RegId` for x86/x86_64 [\#34](https://github.com/daniel5151/gdbstub/pull/34) ([keiichiw](https://github.com/keiichiw))

#### Bugfixes

- Switch fatal error signal from `T06` to `S05`,
- specify cfg-if 0.1.10 or later [\#33](https://github.com/daniel5151/gdbstub/pull/33) ([keiichiw](https://github.com/keiichiw))
  - `cargo build` fails if cfg-if is 0.1.9 or older

#### Internal Improvements

- Don't hard-code u64 when parsing packets (use big-endian byte arrays + late conversion to `Target::Arch::Usize`).

# 0.4.0

This version includes a _major_ API overhaul, alongside a slew of new features and general improvements. While updating to `0.4.0` will require some substantial code modifications, it's well worth the effort, as `0.4.0` is the safest, leanest, and most featureful release of `gdbstub` yet!

Fun fact: Even after adding a _bunch_ of new features and bug-fixes, the in-tree `example_no_std` has remained just as small! The example on the `semver-fix-0.2.2` branch is `20251` bytes, while the example on `0.4.0` is `20246` bytes.

#### Breaking API Changes

- Rewrite the `Target` API in terms of "Inlineable Dyn Extension Traits" (IDETs)
  - _By breaking up `Target` into smaller pieces which can be mixed-and-matched, it not only makes it easier to get up-and-running with `gdbstub`, but it also unlocks a lot of awesome internal optimizations:_
    - Substantially reduces binary-size footprint by guaranteeing dead-code-elimination of parsing/handling unimplemented GDB protocol features.
    - Compile-time enforcement that certain groups of methods are implemented in-tandem (e.g: `add_sw_breakpoint` and `remove_sw_breakpoint`).
- Update the `Target` API with support for non-fatal error handling.
  - _The old approach of only allowing \*fatal\* errors was woefully inadequate when dealing with potentially fallible operations such as reading from unauthorized memory (which GDB likes to do a bunch), or handling non-fatal `std::io::Error` that occur as a result of `ExtendedMode` operations. The new `TargetResult`/`TargetError` result is much more robust, and opens to door to supporting additional error handling extensions (such as LLDB's ASCII Errors)._
- Update the `Connection` trait with new methods (`flush` - required, `write_all`, `on_session_start`)
- Lift `Registers::RegId` to `Arch::RegId`, and introduce new temporary `RegIdImpl` solution for avoiding breaking API changes due to new `RegId` implementations (see [\#29](https://github.com/daniel5151/gdbstub/pull/29))
- Mark various `RegId` enums as `#[non_exhaustive]`, allowing more registers to be added if need be.
- Error types are now marked as `#[non_exhaustive]`.

#### New Protocol Extensions

- `ExtendedMode` - Allow targets to run new processes / attach to existing processes / restart execution.
  - Includes support for `set disable-randomization`, `set environment`, `set startup-with-shell`, and `set cwd` and `cd`.
- `SectionOffsets` - Get section/segment relocation offsets from the target. [\#30](https://github.com/daniel5151/gdbstub/pull/30) ([mchesser](https://github.com/mchesser))
  - Uses the `qOffsets` packet under-the-hood.

#### Bugfixes

- Fix issues related to selecting the incorrect thread after hitting a breakpoint in multi-threaded targets.
- Ensure that `set_nodelay` is set when using a `TcpStream` as a `Connection` (via the new `Connection::on_session_start` API)
  - _This should result in a noticeable performance improvement when debugging over TCP._

#### Internal Improvements

- Removed `btou` dependency.
- Removed all `UTF-8` aware `str` handling code.
  - _GDB uses a pure ASCII protocol, so including code to deal with UTF-8 resulted in unnecessary binary bloat._

# 0.3.0 (formerly 0.2.2)

This version contains a few minor breaking changes from `0.2.1`. These are only surface-level changes, and can be fixed with minimal effort.

Version `0.3.0` is identical to the yanked version `0.2.2`, except that it adheres to `cargo`'s [modified SemVer rule](https://doc.rust-lang.org/cargo/reference/manifest.html#the-version-field) which states that the pre-`0.x.y` breaking changes should still bump the minor version.

Thanks to [h33p](https://github.com/h33p) for reporting this issue ([\#27](https://github.com/daniel5151/gdbstub/issues/27))

#### Breaking API Changes

- Update `Target::resume` API to replace raw `&mut dyn Iterator` with a functionally identical concrete `Actions` iterator.
- Mark the `StopReason` enum as `#[non_exhaustive]`, allowing further types to be added without being considered as an API breaking change.

#### New Protocol Extensions

- Add `Target::read/write_register` support (to support single register accesses) [\#22](https://github.com/daniel5151/gdbstub/pull/22) ([thomashk0](https://github.com/thomashk0))
- Add `StopReason::Signal(u8)` variant, to send arbitrary signal codes [\#19](https://github.com/daniel5151/gdbstub/pull/19) ([mchesser](https://github.com/mchesser))

#### New Arch Implementations

- Add partial RISC-V support (only integer ISA at the moment) [\#21](https://github.com/daniel5151/gdbstub/pull/21) ([thomashk0](https://github.com/thomashk0))
- Add i386 (x86) support [\#23](https://github.com/daniel5151/gdbstub/pull/23) ([jamcleod](https://github.com/jamcleod))
- Add 32-bit PowerPC support [\#25](https://github.com/daniel5151/gdbstub/pull/25) ([jamcleod](https://github.com/jamcleod))

# 0.2.1

#### New Arch Implementations

- Add x86_64 support [\#11](https://github.com/daniel5151/gdbstub/pull/11) ([jamcleod](https://github.com/jamcleod))
- Add Mips and Mips64 support [\#13](https://github.com/daniel5151/gdbstub/pull/13) ([starfleetcadet75](https://github.com/starfleetcadet75))

#### Internal Improvements

- Documentation improvements
  - Document PC adjustment requirements in `Target::resume`
  - Add docs on handling non-fatal invalid memory reads/writes in `Target::read/write_addrs`.

# 0.2.0

_start of changelog_
