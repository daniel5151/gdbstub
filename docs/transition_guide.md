# Transition Guide

This document provides a brief overview of breaking changes between major `gdbstub` releases, along with tips/tricks/suggestions on how to migrate between `gdbstub` releases.

This document does _not_ discuss any new features that might have been added between releases. For a comprehensive overview of what's been _added_ to `gdbstub` (as opposed to what's _changed_), check out the [`CHANGELOG.md`](../CHANGELOG.md).

> _Note:_ after reading through this doc, you may also find it helpful to refer to the in-tree `armv4t` and `armv4t_multicore` examples when transitioning between versions.

## `0.7` -> `0.8`

`0.8` is a _hefty_ release, and touches just about every part of the API. That said, the overall structure of a `gdbstub` integration hasn't changed *that* much (i.e: you're still implementing the `Target` trait, using IDETs for each protocol extension you support, etc...), so as a result - most of the changes below _should_ be fairly mechanical.

The Rust compiler will point out the vast majority of things you need to fix, but there are a few behavioral changes that the compiler _can't_ catch. Make sure to double check these **even if your code compiles**:

- MIPS targets: `Mips32` and `Mips64` [are now big-endian](#changes-to-gdbstub_arch)
- Target descriptions: all registers [are now included by default](#changes-to-the-target-description-xml), which increases binary size
- Custom packet buffers: the buffer [must now fit all of the target's registers](#packet-buffer-size)
- Multi-threaded targets: threads without a resume action [must now remain stopped](#changes-to-multi-threaded-resume-behavior), instead of being implicitly continued
- `ConfigureAslr::cfg_aslr`: the `enabled` parameter [is no longer inverted](#configureaslrcfg_aslr-is-no-longer-inverted)

#### MSRV (Rust 1.88)

`gdbstub` has adopted an MSRV of Rust 1.88, released in June of 2025.

#### Reworked `Arch` and register access

> _Note:_ This affects _every_ target, as well as custom `Arch` implementations!

In `0.7`, the `Arch` API was really starting to show its age:

- An architecture's registers had to be described in up to *five* different places (across `Registers`, `RegId`, `target_description_xml`, and `lldb_register_info`), without anything checking that they actually agreed with one another.
- There was no way to configure an `Arch`, so every combination of extensions needed a type of its own (e.g: `Mips` and `MipsWithDsp`). If you didn't know your target's registers until runtime, you had to resort to workarounds like `TargetDescriptionXmlOverride`.
- `SingleRegisterAccess` passed around raw bytes, leaving it up to each target to convert them to/from the correct width and endianness.

In `0.8`, `Arch` has been reworked from the ground up to unify this hodge-podge of incrementally added APIs under one roof:

- An architecture's registers are listed _once_, and `gdbstub` takes care of the rest.
- An `Arch` can now have configuration fields, so picking extensions is as easy as setting one (e.g: `X86_64 { simd: Simd::Avx, ..X86_64::BASE }`).
- Registers are accessed via typed references, which handle width and endianness for you.
- If you don't know your target's registers until runtime, there's now a blessed `GenericArch` built into `gdbstub`.

The Rust compiler will flag most of what needs updating, but **be sure to read the sections on [packet buffers](#packet-buffer-size) and [target descriptions](#changes-to-the-target-description-xml)**, since the compiler can't catch those!

##### Accessing registers

Every target needs two updates:

- Implement `Target::arch`, which tells `gdbstub` how your target's `Arch` is configured (i.e: which extensions are enabled).
- Update the signatures of `read_registers` and `write_registers`. Register fields are now read/written via `get` and `set`.

If your target implements `SingleRegisterAccess`, there are two more changes:

- Update the signatures of `read_register` and `write_register`. Instead of a separate register ID and byte slice, they now take a single enum whose variants carry a typed mutable reference to the register's value (also accessed via `get` and `set`).
- Return an `Availability` from `read_register` instead of a byte count. The replacement for `Ok(0)` is `Ok(Availability::Unavailable)`.

In `gdbstub_arch`, these enums mirror the structure of `Arch::Registers` (e.g: `regs.core.rip` corresponds to `X86_64Register::Core(X86_64CoreRegister::Rip(val))`). Architectures with only a single register group skip the outer nesting (see `ArmRegister` below).

> _Note:_ If you mark an optional register group as on-demand (e.g: `AArch64 { fpu: Include::OnDemand, .. }` or `X86_64 { avx_on_demand: true, .. }`), calling `bulk` on its field will return `None` in `read_registers` and `write_registers` even though the extension is enabled - those registers are accessed exclusively via `SingleRegisterAccess`.

```rust
// ==== 0.7.x ==== //

impl SingleThreadBase for Emu {
    fn read_registers(&mut self, regs: &mut ArmCoreRegs) -> TargetResult<(), Self> {
        regs.pc = self.pc;
        ...
    }

    fn write_registers(&mut self, regs: &ArmCoreRegs) -> TargetResult<(), Self> {
        self.pc = regs.pc;
        ...
    }
}

impl SingleRegisterAccess for Emu {
    fn read_register(&mut self, _tid: (), reg_id: ArmCoreRegId, buf: &mut [u8]) -> TargetResult<usize, Self> {
        let val = match reg_id {
            ArmCoreRegId::Gpr(i) => self.r[i as usize],
            ArmCoreRegId::Pc => self.pc,
            ...
        };
        buf.copy_from_slice(&val.to_le_bytes());
        Ok(buf.len())
    }

    fn write_register(&mut self, _tid: (), reg_id: ArmCoreRegId, val: &[u8]) -> TargetResult<(), Self> {
        let val = u32::from_le_bytes(val.try_into().map_err(|_| TargetError::NonFatal)?);
        match reg_id {
            ArmCoreRegId::Gpr(i) => self.r[i as usize] = val,
            ArmCoreRegId::Pc => self.pc = val,
            ...
        }
        Ok(())
    }
}

// ==== 0.8.0 ==== //

impl Target for Emu {
    fn arch(&self) -> &Armv4t {
        &Armv4t
    }
    ...
}

impl SingleThreadBase for Emu {
    fn read_registers(&mut self, regs: ArmRegisters<'_>) -> TargetResult<(), Self> {
        regs.core.pc.set(self.pc);
        ...
    }

    fn write_registers(&mut self, regs: ArmRegisters<'_>) -> TargetResult<(), Self> {
        self.pc = regs.core.pc.get();
        ...
    }
}

impl SingleRegisterAccess for Emu {
    fn read_register(&mut self, _tid: (), reg: ArmRegister<'_>) -> TargetResult<Availability, Self> {
        match reg {
            ArmRegister::R(i, val) => val.set(self.r[usize::from(i)]),
            ArmRegister::Pc(val) => val.set(self.pc),
            ...
        }
        Ok(Availability::Available)
    }

    fn write_register(&mut self, _tid: (), reg: ArmRegister<'_>) -> TargetResult<(), Self> {
        match reg {
            ArmRegister::R(i, val) => self.r[usize::from(i)] = val.get(),
            ArmRegister::Pc(val) => self.pc = val.get(),
            ...
        }
        Ok(())
    }
}
```

##### Changes to `gdbstub_arch`

Architectures now have fields that select extensions, which replaces having a separate type for each combination:

| 0.7.x                                 | 0.8.0                                                                          |
| ------------------------------------- | ------------------------------------------------------------------------------ |
| `Armv4t`, `Msp430`, `Msp430X`, `Wasm` | unchanged                                                                      |
| `X86_64_SSE`                          | `X86_64::BASE`                                                                 |
| `X86_SSE`                             | `X86 { simd: Simd::Sse, ..X86::BASE }`                                         |
| `AArch64`                             | `AArch64 { fpu: Include::Yes, ..AArch64::BASE }`                               |
| `Riscv32`, `Riscv64`                  | `Riscv32::BASE`, `Riscv64::BASE`                                               |
| `Mips`, `Mips64`                      | `Mips32::BASE`, `Mips64::BASE`                                                 |
| `MipsWithDsp`, `Mips64WithDsp`        | `Mips32 { dsp: true, ..Mips32::BASE }`, `Mips64 { dsp: true, ..Mips64::BASE }` |
| `PowerPcAltivec32`                    | `PowerPc32 { altivec: Include::Yes }`                                          |

**If your target exposes AArch64 system registers, you now need to list the ones you want.** `gdbstub_arch` used to bundle 800+ of them regardless of which ones the CPU actually implemented. Without an explicit list, debuggers won't know about any system registers:

```rust
const SCTLR_EL1: SystemReg = SystemReg::new(3, 0, 1, 0, 0);

const ARCH: AArch64 = AArch64 {
    fpu: Include::Yes,
    system_registers: &[(SCTLR_EL1, "SCTLR_EL1")],
};
```

System registers require `SingleRegisterAccess`, where they appear as `AArch64Register::System(SCTLR_EL1, val)`. See the `SystemReg` docs for where to find register definitions. If you want to start from the old list, this prints it in the new format:

```sh
curl -s https://raw.githubusercontent.com/daniel5151/gdbstub/0.7.10/gdbstub_arch/src/aarch64/reg/id.rs |
    sed -nE 's/.*const ([A-Z0-9_]+): Self = Self::System\(([01b_]+)\);/(SystemReg(\2), "\1"),/p' |
    awk '!seen[$1]++' # some of them were in there twice
```

RISC-V CSRs work the same way (e.g: `csrs: &[(Csr(0x300), "mstatus")]`). If your target supported `RiscvRegId::Priv`, set `privilege: true`. If it supported `RiscvRegId::Fpr`, set `flen` to `Flen::F` or `Flen::D`.

**If you're working with a MIPS target, make sure to pick the correct endianness.** `gdbstub_arch` used to send registers as little-endian, even on big-endian targets. `Mips32` and `Mips64` are now big-endian, so:

- Little-endian targets (e.g: `mipsel`) need to use `Mips<u32_le>` or `Mips<u64_le>` instead (e.g: `Mips::<u32_le>::BASE`).
- If your big-endian target worked around this by swapping the bytes of each register, that workaround needs to be removed.

On the `Msp430`, registers are now 32 bits wide, as that's what GDB expects (even though the actual registers are only 16 bits wide).

> _Tip:_ If you want ad-hoc access to a huge number of system registers or CSRs without bloating your register list (or slowing down `info registers` on AArch64), consider exposing them through a custom `MonitorCmd` instead!

##### Changes to the target description XML

`use_target_description_xml` now returns an enum instead of a `bool`: `true` maps to `TargetDescriptionXml::Full`, and `false` maps to `TargetDescriptionXml::Disabled`.

Most architectures used to report only their architecture name. That works in GDB, but leaves LLDB with no registers. By default, target descriptions now list all registers, adding ~1-2 KB to binary size. If you can't afford that and don't need LLDB support, `TargetDescriptionXml::ArchOnly` restores the old behavior.

With anything other than `Full`, `Target::arch` must match what GDB assumes about the target's registers (see the `TargetDescriptionXml` docs). If you used `Armv4t` from `gdbstub_arch`, switch to `Armv4tFpa`: GDB expects FPA registers in `g`, which `Armv4t` no longer includes.

`TargetDescriptionXmlOverride` and `LldbRegisterInfoOverride` have been removed. These are redundant, now that an `Arch` can be configured at runtime. If you don't know your target's registers ahead of time, use `gdbstub::arch::GenericArch`.

##### Packet buffer size

> _Note:_ This only affects you if you use `with_packet_buffer` or `packet_buffer_size`. If you don't, `gdbstub` allocates a buffer that's large enough for your target.

The packet buffer now has to be large enough to hold all of the target's registers (in exchange, there's no longer a copy of them on the stack). If it's too small, `run_blocking` / `run_state_machine` will return an error stating the minimum required size.

See the `GdbStubBuilder::packet_buffer_size` docs for how to pick an appropriate size and what to do if you're tight on memory.

##### Removal of `report_stop_with_regs`

Call `add_reg` for each register instead (see [below](#stop-reasons-are-now-reported-using-methods) for how stop reasons are reported in `0.8`). It takes the same register enum as `SingleRegisterAccess`, so you no longer need to manually encode values into bytes:

```rust
// ==== 0.7.x ==== //

let regs = [(ArmCoreRegId::Pc, &pc.to_le_bytes()[..])];
gdb.report_stop_with_regs(&mut target, SingleThreadStopReason::SwBreak(()), &mut regs.into_iter())?

// ==== 0.8.0 ==== //

gdb.report_stop(&mut target)
    .swbreak(())?
    .add_reg(ArmRegister::Pc(&mut pc.into()))?
    .done()?
```

##### Custom `Arch` implementations

> _Note:_ If you only use architectures from `gdbstub_arch`, you can skip this section.

Rather than porting your old implementation directly, it's a _lot_ easier to switch to the new macros in `gdbstub::arch::typed`! They replace `target_description_xml`, `lldb_register_info`, `Registers`, and `RegId` with plain structs listing the registers. If you use `default-features = false`, make sure to enable the `macros` feature.

If the macros don't fit your use case, the `gdbstub::arch` module docs cover the alternatives.

If your old `gdb_serialize` impl passed `None` to report unavailable registers, that's now handled at the target level via the new `UnavailableRegisters` extension.

Whichever approach you pick, make sure to call `gdbstub::arch::validate` in a test!

#### New `Target::Tid` associated type

Targets now specify what kind of thread ID they use as part of the `Target` trait. This should be `()` for single-threaded targets, and `gdbstub::common::Tid` for multi-threaded targets:

```rust
// ==== 0.7.x ==== //

impl Target for Emu {
    type Arch = Armv4t;
    type Error = &'static str;

    fn base_ops(&mut self) -> BaseOps<'_, Self::Arch, Self::Error> {
        BaseOps::SingleThread(self)
    }
}

// ==== 0.8.0 ==== //

impl Target for Emu {
    type Arch = Armv4t;
    type Error = &'static str;
    type Tid = (); // or `gdbstub::common::Tid`, if using `BaseOps::MultiThread`

    fn arch(&self) -> &Armv4t { // see "Reworked `Arch` and register access" above
        &Armv4t
    }

    fn base_ops(&mut self) -> BaseOps<'_, Self::Arch, Self::Error, Self::Tid> {
        BaseOps::SingleThread(self)
    }
}
```

As a result, several extensions no longer need a `Tid` type parameter of their own:

| 0.7.x                                | 0.8.0                           |
| ------------------------------------ | ------------------------------- |
| `SingleRegisterAccess<Tid>`          | `SingleRegisterAccess`          |
| `SingleRegisterAccessOps<Tid, Self>` | `SingleRegisterAccessOps<Self>` |
| `ReverseCont<Tid>`                   | `ReverseCont`                   |
| `ReverseContOps<Tid, Self>`          | `ReverseContOps<Self>`          |
| `ReverseStep<Tid>`                   | `ReverseStep`                   |
| `ReverseStepOps<Tid, Self>`          | `ReverseStepOps<Self>`          |

In addition, `ThreadExtraInfo` and `Wasm` now use `Self::Tid`, instead of always using `gdbstub::common::Tid`. If you implement either of these on a single-threaded target, the thread ID will now be `()`.

#### Stop reasons are now reported using methods

`BaseStopReason`, along with its `SingleThreadStopReason` and `MultiThreadStopReason` aliases, has been removed. Instead of constructing an `enum`, call the corresponding method on `StopReasonReporter`:

| 0.7.x                                    | 0.8.0                                           |
| ---------------------------------------- | ----------------------------------------------- |
| `DoneStep`                               | `.done_step()`                                  |
| `Exited(code)`                           | `.exited(code)`                                 |
| `Terminated(signal)`                     | `.terminated(signal)`                           |
| `Signal(signal)`                         | `.signal(signal)`                               |
| `SignalWithThread { tid, signal }`       | `.signal_with_thread(signal, tid)?.done()`      |
| `SwBreak(tid)`                           | `.swbreak(tid)?.done()`                         |
| `HwBreak(tid)`                           | `.hwbreak(tid)?.done()`                         |
| `Watch { tid, kind, addr }`              | `.watch(tid, kind, addr)?.done()`               |
| `ReplayLog { tid, pos }`                 | `.replay_log(tid, pos)?.done()`                 |
| `CatchSyscall { tid, number, position }` | `.catch_syscall(tid, number, position)?.done()` |
| `Library(tid)`                           | `.library(tid)?.done()`                         |
| `Fork { cur_tid, new_tid }`              | `.fork(cur_tid, new_tid)?.done()`               |
| `VFork { cur_tid, new_tid }`             | `.vfork(cur_tid, new_tid)?.done()`              |
| `VForkDone(tid)`                         | `.vfork_done(tid)?.done()`                      |

The `new_tid` of `fork` and `vfork` is now a `Target::Tid`, instead of a `NonZeroUsize`.

If a stop reason ends in `.done()`, you can use `add_reg` and `add_core` to include some additional metadata before calling it.

> _Note:_ `swbreak`, `hwbreak`, `watch`, and `catch_syscall` can only be called if your target implements the corresponding extension. If you're running into an error along the lines of "the trait bound `Emu: HwBreakpoint` is not satisfied", your target was reporting a stop reason that it never claimed to support!

If you use the `GdbStubStateMachine` API, call these methods on the return value of `report_stop`:

```rust
// ==== 0.7.x ==== //

gdb.report_stop(&mut target, SingleThreadStopReason::SwBreak(()))?

// ==== 0.8.0 ==== //

gdb.report_stop(&mut target).swbreak(())?.done()?
```

If you use `GdbStub::run_blocking`, read on!

#### Changes to `BlockingEventLoop`

> _Note:_ This only affects code using `GdbStub::run_blocking`.

`BlockingEventLoop` no longer has a `StopReason` associated type, and `wait_for_stop_reason` now takes a `SimpleStub` instead of the `Connection`. Use it to access the connection (via `borrow_conn`), and to construct the returned `Event`:

```rust
// ==== 0.7.x ==== //

impl run_blocking::BlockingEventLoop for EmuGdbEventLoop {
    type Target = Emu;
    type Connection = TcpStream;
    type StopReason = SingleThreadStopReason<u32>;

    fn wait_for_stop_reason(
        target: &mut Emu,
        conn: &mut TcpStream,
    ) -> Result<
        run_blocking::Event<SingleThreadStopReason<u32>>,
        run_blocking::WaitForStopReasonError<&'static str, std::io::Error>,
    > {
        match target.run(|| conn.peek().map(|b| b.is_some()).unwrap_or(true)) {
            RunEvent::IncomingData => {
                let byte = conn
                    .read()
                    .map_err(run_blocking::WaitForStopReasonError::Connection)?;
                Ok(run_blocking::Event::IncomingData(byte))
            }
            RunEvent::Event(event) => {
                let stop_reason = match event {
                    Event::DoneStep => SingleThreadStopReason::DoneStep,
                    Event::Halted => SingleThreadStopReason::Terminated(Signal::SIGSTOP),
                    Event::Break => SingleThreadStopReason::SwBreak(()),
                };
                Ok(run_blocking::Event::TargetStopped(stop_reason))
            }
        }
    }

    ...
}

// ==== 0.8.0 ==== //

impl run_blocking::BlockingEventLoop for EmuGdbEventLoop {
    type Target = Emu;
    type Connection = TcpStream;

    fn wait_for_stop_reason(
        target: &mut Emu,
        mut simple_stub: run_blocking::SimpleStub<'_, '_, Emu, TcpStream>,
    ) -> Result<
        run_blocking::Event<Emu, TcpStream>,
        run_blocking::WaitForStopReasonError<&'static str, std::io::Error>,
    > {
        let conn = simple_stub.borrow_conn();
        match target.run(|| conn.peek().map(|b| b.is_some()).unwrap_or(true)) {
            RunEvent::IncomingData => {
                let byte = conn
                    .read()
                    .map_err(run_blocking::WaitForStopReasonError::Connection)?;
                Ok(simple_stub.incoming_data(target, byte))
            }
            RunEvent::Event(event) => {
                Ok(simple_stub.report_stop(target, |report_stop| match event {
                    Event::DoneStep => report_stop.done_step(),
                    Event::Halted => report_stop.terminated(Signal::SIGSTOP),
                    Event::Break => report_stop.swbreak(())?.done(),
                    Event::Interrupted => report_stop.signal(Signal::SIGINT), // see below
                }))
            }
        }
    }

    ...
}
```

#### Ctrl-C interrupts no longer report a stop reason directly

Previously, targets could respond to a Ctrl-C interrupt by immediately returning a stop reason (typically `Signal::SIGINT`). Now, targets are only _notified_ of the interrupt, and are expected to report a stop reason the same way as for any other event: by calling `report_stop` once the target has actually stopped.

There are two reasons behind this change:

- [Stop reasons are no longer an `enum`](#stop-reasons-are-now-reported-using-methods). Previously, if an interrupt arrived while the target was already stopped, `gdbstub` would hold on to the stop reason, and report it as soon as the GDB client resumed the target. Now, there's no longer a value to hold on to.
- It was easy to end up in a situation where the GDB client thinks that the target has stopped, even though it's actually still running. By having the same code that runs the target also report when it stops, the two are a lot less likely to get out of sync.

If your target runs on the same thread as `gdbstub`, all you need is a flag that gets checked before resuming the target:

```rust
// ==== 0.7.x ==== //

fn on_interrupt(_target: &mut Emu) -> Result<Option<SingleThreadStopReason<u32>>, &'static str> {
    Ok(Some(SingleThreadStopReason::Signal(Signal::SIGINT)))
}

// ==== 0.8.0 ==== //

fn on_interrupt(target: &mut Emu) -> Result<(), &'static str> {
    target.ctrl_c_interrupt = true;
    Ok(())
}

impl Emu {
    // called from `wait_for_stop_reason`
    fn run(&mut self, mut poll_incoming_data: impl FnMut() -> bool) -> RunEvent {
        if core::mem::take(&mut self.ctrl_c_interrupt) {
            return RunEvent::Event(Event::Interrupted);
        }
        ...
    }
}
```

If your target runs on a different thread, `on_interrupt` should ask it to stop (e.g: via a channel, or a shared atomic), with `wait_for_stop_reason` reporting the resulting stop event.

The same applies when using the `GdbStubStateMachine` API: `interrupt_handled` no longer accepts a stop reason, so report it once you're back in the `Running` state.

#### `GdbStubStateMachine` is now driven via `&mut` + `StateToken`

> _Note:_ This only affects code using the low-level `GdbStubStateMachine` API directly. If you use `GdbStub::run_blocking`, you can skip this section.

Previously, every method on `GdbStubStateMachine` consumed `self` by value and returned a new `GdbStubStateMachine`. While this enforced valid state transitions at compile time, LLVM couldn't eliminate the resulting struct moves, causing noticeable binary-size and stack-usage overhead as the state machine was copied around on every incoming byte.

In `0.8`, `GdbStubStateMachine` is a plain struct driven in-place via `&mut self`. Calling `gdb.state(token)` consumes a zero-sized `StateToken` and returns a `GdbStubState` enum with the same variants `GdbStubStateMachine` used to have. Each variant still only exposes the methods valid in that state, mutates the state machine in-place, and hands back the `StateToken` once the transition completes:

```rust
// ==== 0.7.x ==== //

let mut gdb = gdb.run_state_machine(&mut target)?;
loop {
    gdb = match gdb {
        GdbStubStateMachine::Idle(mut gdb) => {
            let byte = gdb.borrow_conn().read()?;
            gdb.incoming_data(&mut target, byte)?
        }
        GdbStubStateMachine::CtrlCInterrupt(gdb) => {
            let stop_reason = SingleThreadStopReason::Signal(Signal::SIGINT);
            gdb.interrupt_handled(&mut target, Some(stop_reason))?
        }
        // ...
    }
}

// ==== 0.8.0 ==== //

let (mut gdb, mut token) = gdb.run_state_machine(&mut target)?;
loop {
    token = match gdb.state(token) {
        GdbStubState::Idle(mut gdb) => {
            let byte = gdb.borrow_conn().read()?;
            gdb.incoming_data(&mut target, byte)?
        }
        GdbStubState::CtrlCInterrupt(gdb) => {
            // reported as a stop reason once we're back in the `Running` state
            target.ctrl_c_interrupt = true;
            gdb.interrupt_handled()
        }
        // ...
    }
}
```

If you were previously storing `Option<GdbStubStateMachine>` so you could `.take()` it from an interrupt handler (or anywhere else with only `&mut` access), store `Option<StateToken>` instead. The `GdbStubStateMachine` itself can now stay put.

A few smaller things to note when migrating:

- `GdbStubStateMachineInner` has been removed. The variants of `GdbStubState` now wrap the per-state borrowed handles directly (e.g: `state::Running<'_, 'a, T, C>` instead of `GdbStubStateMachineInner<'a, state::Running, T, C>`).
- To reclaim the `StateToken` without performing a transition (where you previously called `.into()` to turn `GdbStubStateMachineInner` back into `GdbStubStateMachine`), call `.no_transition()` (or `.into()`) on the state handle or on `GdbStubState`.

#### Changes to multi-threaded resume behavior

Previously, if a thread had no `set_resume_action_XXX` methods called on it, the default was to assume `set_resume_action_continue` was called on it.  Now, if a thread has no `set_resume_action_XXX` methods called on it, it should remain stopped.

To make up for this, `set_resume_action_continue` now takes an `Option<Tid>`, where `None` refers to _all_ threads:

```rust
// ==== 0.7.x ==== //

fn set_resume_action_continue(&mut self, tid: Tid, signal: Option<Signal>) -> Result<(), Self::Error> {
    self.exec_mode.insert(tid, ExecMode::Continue);
    Ok(())
}

// ==== 0.8.0 ==== //

fn set_resume_action_continue(&mut self, tid: Option<Tid>, signal: Option<Signal>) -> Result<(), Self::Error> {
    match tid {
        Some(tid) => {
            self.exec_mode.insert(tid, ExecMode::Continue);
        }
        None => {
            for &tid in &self.threads {
                self.exec_mode.insert(tid, ExecMode::Continue);
            }
        }
    }
    Ok(())
}
```

If several `set_resume_action_XXX` methods apply to the same thread, the last call takes precedence (e.g: when stepping a single thread while continuing all others).

This new behavior obsoletes the `MultiThreadSchedulerLocking` trait, which has been removed.  If a stub is unable to handle executing a single thread and keeping all others locked, it should return an error in the `resume` method.

#### `qXfer` extensions now use writer APIs instead of `(offset, length, buf)`

> _Note:_ This affects `MemoryMap`, `Libraries`, `LibrariesSvr4`, `ExecFile`, and `Auxv`.

Previously, these extension methods accepted `(offset, length, buf)` and left every target to implement its own offset-slicing boilerplate (a-la `copy_range_to_buf`), as well as hand-formatting XML strings.

In `0.8`, these methods take `&mut self` and a writer handle (`XmlRequest`, `ExecFileWriter`, or `AuxvWriter`). Simply write the entire document/payload each time, and `gdbstub` will automatically slice out the requested chunk behind the scenes.

If you already have static or pre-built data, pass it directly via `XmlRequest::raw_document`, `ExecFileWriter::write`, or `AuxvWriter::raw`:

```rust
// ==== 0.7.x ==== //

fn memory_map_xml(&self, offset: u64, length: usize, buf: &mut [u8]) -> TargetResult<usize, Self> {
    Ok(copy_range_to_buf(MEMORY_MAP.as_bytes(), offset, length, buf))
}

// ==== 0.8.0 ==== //

fn memory_map_xml(&mut self, xml: &mut XmlRequest<'_>) -> TargetResult<(), Self> {
    xml.raw_document(MEMORY_MAP);
    Ok(())
}
```

If you were previously generating XML or auxiliary vectors manually, `gdbstub` now provides zero-allocation typed builders: `MemoryMapXml`, `LibrariesXml`, `LibrariesSvr4Xml`, and `AuxvWriter::entry`.

When using an XML builder, choose between `XmlRequest::without_cache` (zero extra RAM and closest to the old behavior, ideal when source data is cheap to iterate) and `XmlRequest::with_cache` (generates once into an `XmlCache` until you call `invalidate()`, ideal when collecting data from the target is expensive).

#### Simplified `HostIoPread`, `HostIoReadlink`, and `ThreadExtraInfo` APIs

`HostIoPread::pread` no longer takes a separate `count` parameter, matching `pwrite`. Previously `buf` exposed the entire packet buffer and implementors had to clamp to `count.min(buf.len())` manually. Now, `gdbstub` slices `buf` down to `count` before calling `pread`:

```rust
// ==== 0.7.x ==== //

fn pread(&mut self, fd: u32, count: usize, offset: u64, buf: &mut [u8]) -> HostIoResult<usize, Self> {
    let file = self.file(fd)?;
    file.seek(SeekFrom::Start(offset))?;
    let len = count.min(buf.len());
    Ok(file.read(&mut buf[..len])?)
}

// ==== 0.8.0 ==== //

fn pread(&mut self, fd: u32, offset: u64, buf: &mut [u8]) -> HostIoResult<usize, Self> {
    let file = self.file(fd)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(file.read(buf)?)
}
```

`HostIoReadlink` and `ThreadExtraInfo` drop their `&mut [u8]` output buffers altogether (eliminating `copy_to_buf` boilerplate).

`HostIoReadlink::readlink` now takes a `HostIoOutput` handle and streams paths of arbitrary length directly to the connection, so there's no longer any need to check buffer capacity or return `ENAMETOOLONG`:

```rust
// ==== 0.7.x ==== //

fn readlink(&mut self, filename: &[u8], buf: &mut [u8]) -> HostIoResult<usize, Self> {
    let path = self.resolve(filename)?;
    if path.len() > buf.len() {
        return Err(HostIoError::Errno(HostIoErrno::ENAMETOOLONG));
    }
    Ok(copy_to_buf(path, buf))
}

// ==== 0.8.0 ==== //

fn readlink<'a>(&mut self, filename: &[u8], output: HostIoOutput<'a>) -> HostIoResult<HostIoToken<'a>, Self> {
    let path = self.resolve(filename)?;
    Ok(output.write(path))
}
```

`ThreadExtraInfo::thread_extra_info` now takes `&mut self` and a `ThreadExtraInfoWriter` (which implements `core::fmt::Write` so you can use `write!` directly, or `.write(&[u8])` to avoid `core::fmt` overhead):

```rust
// ==== 0.7.x ==== //

fn thread_extra_info(&self, tid: Tid, buf: &mut [u8]) -> Result<usize, Self::Error> {
    let info = format!("CPU {}", tid);
    Ok(copy_to_buf(info.as_bytes(), buf))
}

// ==== 0.8.0 ==== //

fn thread_extra_info(&mut self, tid: Tid, info: &mut ThreadExtraInfoWriter<'_>) -> Result<(), Self::Error> {
    let _ = write!(info, "CPU {}", tid);
    Ok(())
}
```

#### `ConfigureAslr::cfg_aslr` is no longer inverted

Previously, `enabled` was `true` when the client asked for ASLR to be _disabled_, and vice versa. It now matches the documentation. If your implementation of `cfg_aslr` worked around this by inverting `enabled`, that workaround needs to be removed.

#### The `paranoid_unsafe` feature has been removed

`gdbstub` no longer contains any `unsafe` code and is now unconditionally `#![forbid(unsafe_code)]`. If you had `paranoid_unsafe` enabled, simply remove it from your `Cargo.toml`.

## `0.6` -> `0.7`

`0.7` is a fairly minimal "cleanup" release, landing a collection of small breaking changes that collectively improve various ergonomic issues in `gdbstub`'s API.

The breaking changes introduced in `0.7` are generally trivial to fix, and porting from `0.6` to `0.7` shouldn't take more than ~10 minutes, at most.

##### `stub::GdbStubError` Changes

`stub::GdbStubError` is now an opaque `struct` with a handful of methods to extract user-defined context.

**Please file an issue if your code required matching on concrete error variants aside from `TargetError` and `ConnectionError`!**.

In contrast with the old version - which was an `enum` that directly exposed all error internals to the user - this new type will enable future versions of `gdbstub` to fearlessly improve error infrastructure without requiring semver breaking changes. See [\#112](https://github.com/daniel5151/gdbstub/pull/132) for more.

Assuming you stuck to the example error handling described in the `gdbstub` getting started guide, adapting to the new type should be quite straightforward.


```rust
// ==== 0.6.x ==== //

match gdb.run_blocking::<EmuGdbEventLoop>(&mut emu) {
    Ok(disconnect_reason) => { ... },
    Err(GdbStubError::TargetError(e)) => {
        println!("target encountered a fatal error: {}", e)
    }
    Err(e) => {
        println!("gdbstub encountered a fatal error: {}", e)
    }
}

// ==== 0.7.0 ==== //

match gdb.run_blocking::<EmuGdbEventLoop>(&mut emu) {
    Ok(disconnect_reason) => { ... },
    Err(e) => {
        if e.is_target_error() {
            println!(
                "target encountered a fatal error: {}",
                e.into_target_error().unwrap()
            )
        } else if e.is_connection_error() {
            let (e, kind) = e.into_connection_error().unwrap();
            println!("connection error: {:?} - {}", kind, e,)
        } else {
            println!("gdbstub encountered a fatal error: {}", e)
        }
    }
}
```


##### `{Single, Multi}ThreadBase::read_addrs` return value

`read_addrs` now returns a `usize` instead of a `()`, allowing implementations to report cases where only a subset of memory could be read.

In the past, the only way to handle these cases was by returning a `TargetError`. This provides an alternative mechanism, which may or may not be more appropriate for your particular use-case.

When upgrading, the Rust compiler will emit a clear error message pointing out the updated function signature. The fix should be trivial.

##### Removal of `Arch::single_step_behavior`

See [\#132](https://github.com/daniel5151/gdbstub/pull/132) for more discussion on why this API was removed.

This change only affects you if you're maintaining a custom `Arch` implementation (vs. using a community-maintained one via `gdbstub_arch`).

The fix here is to simply remove the `Arch::single_step_behavior` impl.

That's it! It's that easy.


## `0.5` -> `0.6`

`0.6` introduces a large number of breaking changes to the public APIs, and will require quite a bit more more "hands on" porting than previous `gdbstub` upgrades.

The following guide is a **best-effort** attempt to document all the changes, but there are some parts that may be missing / incomplete.

##### General API change - _lots_ of renaming + exported type reorganization

Many types have been renamed, and many import paths have changed in `0.6`.

Exhaustively listing them would be nearly impossible, but suffice it to say, you will need to tweak your imports.

##### `Connection` API changes

> _Note:_ If you haven't implemented `Connection` yourself (i.e: you are using one of the built-in `Connection` impls on `TcpStream`/`UnixStream`), you can skip this section.

The blocking `read` method and non-blocking `peek` methods have been removed from the base `Connection` API, and have been moved to a new `ConnectionExt` type.

For more context around this change, please refer to [Moving from `GdbStub::run` to `GdbStub::run_blocking`](#moving-from-gdbstubrun-to-gdbstubrun_blocking).

Porting a `0.5` `Connection` to `0.6` is incredibly straightforward - you simply split your existing implementation in two:

```rust
// ==== 0.5.x ==== //

impl Connection for MyConnection {
    type Error = MyError;

    fn write(&mut self, byte: u8) -> Result<(), Self::Error> { .. }
    fn write_all(&mut self, buf: &[u8]) -> Result<(), Self::Error> { .. }
    fn read(&mut self) -> Result<u8, Self::Error> { .. }
    fn peek(&mut self) -> Result<Option<u8>, Self::Error> { .. }
    fn flush(&mut self) -> Result<(), Self::Error> { .. }
    fn on_session_start(&mut self) -> Result<(), Self::Error> { .. }
}

// ==== 0.6.0 ==== //

impl Connection for MyConnection {
    type Error = MyError;

    fn write(&mut self, byte: u8) -> Result<(), Self::Error> { .. }
    fn write_all(&mut self, buf: &[u8]) -> Result<(), Self::Error> { .. }
    fn flush(&mut self) -> Result<(), Self::Error> { .. }
    fn on_session_start(&mut self) -> Result<(), Self::Error> { .. }
}

impl ConnectionExt for MyConnection {
    type Error = MyError;

    fn read(&mut self) -> Result<u8, Self::Error> { .. }
    fn peek(&mut self) -> Result<Option<u8>, Self::Error> { .. }
}

```

##### `Arch` API - `RegId::from_raw_id`

> _Note:_ If you haven't implemented `Arch` yourself (i.e: you are any of the `Arch` impls from `gdbstub_arch`), you can skip this section.

The `Arch` API has had one breaking changes: The `RegId::from_raw_id` method's "register size" return value has been changed from `usize` to `Option<NonZeroUsize>`.

If the register size is `Some`, `gdbstub` will include a runtime check to ensures that the target implementation does not send back more bytes than the register allows when responding to single-register read requests.

If the register size is `None`, `gdbstub` will _omit_ this runtime check, and trust that the target's implementation of `read_register` is correct.

_Porting advice:_ If your `Arch` implementation targets a specific architecture, it is _highly recommended_ that you simply wrap your existing size value with `Some`. This API change was made to support dynamic `Arch` implementations, whereby the behavior of the `Arch` varies on the runtime state of the program (e.g: in multi-system emulators), and there is not "fixed" register size per id.

##### `Target` API - IDET methods are now prefixed with `supports_`

All IDET methods have been prefixed with `supports_`, to make it easier to tell at-a-glance which methods are actual handler methods, and which are simply IDET plumbing.

As such, when porting target code from `0.5` to `0.6`, before you dive into any functional changes, you should take a moment to find and rename any methods that have had their name changed.

##### `Target` API - Introducing `enum Signal`

In prior versions of `gdbstub`, signals were encoded as raw `u8` values. This wasn't very user-friendly, as it meant users had to manually locate the signal-to-integer mapping table themselves when working with signals in code.

`0.6` introduces a new `enum Signal` which encodes this information within `gdbstub` itself.

This new `Signal` type has replaced `u8` in any places that a `u8` was used to represent a signal, such as in `StopReason::Signal`, or as part of the various `resume` APIs.

_Porting advice:_ The Rust compiler should catch any type errors due to this change, making it easy to swap out any instances of `u8` with the new `Signal` type.

##### `HwWatchpoint` API - Plumb watchpoint `length` parameter to public API

The watchpoint API has been updated to include a new `length` parameter, specifying what range of memory addresses the watchpoint should encompass.

##### `TargetXmlOverride` API - Return data via `&mut [u8]` buffer

In an effort to unify the implementations of various new `qXfer`-backed protocol extensions, the existing `TargetXmlOverride` has been changed from returning a `&str` value to using a `std::io::Read`-style "write the data into a `&mut [u8]` buffer" API.

Porting a `0.5` `TargetDescriptionXmlOverride` to `0.6` is straightforward, though a bit boilerplate-y.

```rust
// ==== 0.5.x ==== //

impl target::ext::target_description_xml_override::TargetDescriptionXmlOverride for Emu {
    fn target_description_xml(&self) -> &str {
        r#"<target version="1.0"><!-- custom override string --><architecture>armv4t</architecture></target>"#
    }
}

// ==== 0.6.0 ==== //

pub fn copy_to_buf(data: &[u8], buf: &mut [u8]) -> usize {
    let len = data.len();
    let buf = &mut buf[..len];
    buf.copy_from_slice(data);
    len
}

pub fn copy_range_to_buf(data: &[u8], offset: u64, length: usize, buf: &mut [u8]) -> usize {
    let offset = match usize::try_from(offset) {
        Ok(v) => v,
        Err(_) => return 0,
    };
    let len = data.len();
    let data = &data[len.min(offset)..len.min(offset + length)];
    copy_to_buf(data, buf)
}

impl target::ext::target_description_xml_override::TargetDescriptionXmlOverride for Emu {
    fn target_description_xml(
        &self,
        offset: u64,
        length: usize,
        buf: &mut [u8],
    ) -> TargetResult<usize, Self> {
        let xml = r#"<target version="1.0"><!-- custom override string --><architecture>armv4t</architecture></target>"#
            .trim()
            .as_bytes();
        Ok(copy_range_to_buf(xml, offset, length, buf))
    }
}
```

##### Updates to `{Single,Multi}ThreadOps::resume` API

`0.6` includes three fairly major behavioral changes to the `resume` method:

###### Support for `resume` is now entirely optional

There are quite a few use cases where it might make sense to debug a target that does _not_ support resumption, e.g: a post-mortem debugging session, or when debugging crash dumps. In these cases, past version of `gdbstub` would force the user to nonetheless implement "stub" methods for resuming these targets, along with forcing users to pay the "cost" of including all the handler code related to resumption (of which there is quite a bit.)

In `0.6`, all resume-related functionality has been extracted out of `{Single,Multi}ThreadBase`, and split into new `{Singe,Multi}ThreadResume` IDETs.

###### Removing `ResumeAction`, and making single-step support optional

The GDB protocol only requires that targets implement support for _continuing_ execution - support for instruction-level single-step execution is totally optional.

> Note: this isn't actually true in practice, thanks to a bug in the mainline GDB client... See the docs for `Target::use_optional_single_step` for details...

To model this behavior, `0.6` has split single-step support into its own IDET, in a manner similar to how optimized range step support was handled in `0.5`.

In doing so, the `enum ResumeAction` type could be removed entirely, as single-step resume was to be handled in its own method.

###### Removing `gdb_interrupt: GdbInterrupt`, and making `resume` non-blocking

In past versions of `gdbstub`, the `resume` API would _block_ the thread waiting for the target to hit some kind of stop condition. In this model, checking for pending GDB interrupts was quite unergonomic, requiring that the thread periodically wake up and check whether an interrupt has arrived via the `GdbInterrupt` type.

`gdbstub` `0.6` introduces a new paradigm of driving target execution, predicated on the idea that the target's `resume` method _does not block_, instead yielding execution immediately, and deferring the responsibility of "selecting" between incoming stop events and GDB interrupts to higher levels of the `gdbstub` "stack".

In practice, this means that much of the logic that used to live in the `resume` implementation will now move into upper-levels of the `gdbstub` API, with the `resume` API serving more of a "bookkeeping" purpose, recording what kind of resumption mode the GDB client has requested from the target, while not actually resuming the target itself.

For more context around this change, please refer to [Moving from `GdbStub::run` to `GdbStub::run_blocking`](#moving-from-gdbstubrun-to-gdbstubrun_blocking).

###### Example: migrating `resume` from `0.5` to `0.6`

Much of the code contained within methods such as `block_until_stop_reason_or_interrupt` will be lifted into upper layers of the `gdbstub` API, leaving behind just a small bit of code in the target's `resume` method to perform "bookkeeping" regarding how the GDB client requested the target to be resumed.

```rust
// ==== 0.5.x ==== //

impl SingleThreadOps for Emu {
    fn resume(
        &mut self,
        action: ResumeAction,
        gdb_interrupt: GdbInterrupt<'_>,
    ) -> Result<StopReason<u32>, Self::Error> {
        match action {
            ResumeAction::Step => self.do_single_step(),
            ResumeAction::Continue => self.block_until_stop_reason_or_interrupt(action, || gdb_interrupt.pending()),
            _ => self.handle_resume_with_signal(action),
        }
    }
}

// ==== 0.6.0 ==== //

impl SingleThreadBase for Emu {
    // resume has been split into a separate IDET
    #[inline(always)]
    fn support_resume(
        &mut self
    ) -> Option<SingleThreadResumeOps<Self>> {
        Some(self)
    }
}


impl SingleThreadResume for Emu {
    fn resume(
        &mut self,
        signal: Option<Signal>,
    ) -> Result<(), Self::Error> { // <-- no longer returns a stop reason!
        if let Some(signal) = signal {
            self.handle_signal(signal)?;
        }

        // upper layers of the `gdbstub` API will be responsible for "driving"
        // target execution - `resume` simply performs book keeping on _how_ the
        // target should be resumed.
        self.set_execution_mode(ExecMode::Continue)?;

        Ok(())
    }

    // single-step support has been split into a separate IDET
    #[inline(always)]
    fn support_single_step(
        &mut self
    ) -> Option<SingleThreadSingleStepOps<'_, Self>> {
        Some(self)
    }
}

impl SingleThreadSingleStep for Emu {
    fn step(&mut self, signal: Option<Signal>) -> Result<(), Self::Error> {
        if let Some(signal) = signal {
            self.handle_signal(signal)?;
        }

        self.set_execution_mode(ExecMode::Step)?;
        Ok(())
    }
}
```

##### Moving from `GdbStub::run` to `GdbStub::run_blocking`

With the introduction of the new state-machine API, the responsibility of reading incoming has been lifted out of `gdbstub` itself, and is now something implementations are responsible for . The alternative approach would've been to have `Connection` include multiple different `read`-like methods for various kinds of paradigms - such as `async`/`await`, `epoll`, etc...

> TODO. In the meantime, I would suggest looking at rustdoc for details on how to use `GdbStub::run_blocking`...

## `0.4` -> `0.5`

While the overall structure of the API has remained the same, `0.5.0` does introduce a few breaking API changes that require some attention. That being said, it should not be a difficult migration, and updating to `0.5.0` from `0.4` shouldn't take more than 10 mins of refactoring.

##### Consolidating the `{Hw,Sw}Breakpoint/Watchpoint` IDETs under the newly added `Breakpoints` IDETs.

The various breakpoint IDETs that were previously directly implemented on the top-level `Target` trait have now been consolidated under a single `Breakpoints` IDET. This is purely an organizational change, and will not require rewriting any existing `{add, remove}_{sw_break,hw_break,watch}point` implementations.

Porting from `0.4` to `0.5` should be as simple as:

```rust
// ==== 0.4.x ==== //

impl Target for Emu {
    fn sw_breakpoint(&mut self) -> Option<target::ext::breakpoints::SwBreakpointOps<Self>> {
        Some(self)
    }

    fn hw_watchpoint(&mut self) -> Option<target::ext::breakpoints::HwWatchpointOps<Self>> {
        Some(self)
    }
}

impl target::ext::breakpoints::SwBreakpoint for Emu {
    fn add_sw_breakpoint(&mut self, addr: u32) -> TargetResult<bool, Self> { ... }
    fn remove_sw_breakpoint(&mut self, addr: u32) -> TargetResult<bool, Self> { ... }
}

impl target::ext::breakpoints::HwWatchpoint for Emu {
    fn add_hw_watchpoint(&mut self, addr: u32, kind: WatchKind) -> TargetResult<bool, Self> { ... }
    fn remove_hw_watchpoint(&mut self, addr: u32, kind: WatchKind) -> TargetResult<bool, Self> { ... }
}

// ==== 0.5.0 ==== //

impl Target for Emu {
    // (New Method) //
    fn breakpoints(&mut self) -> Option<target::ext::breakpoints::BreakpointsOps<Self>> {
        Some(self)
    }
}

impl target::ext::breakpoints::Breakpoints for Emu {
    fn sw_breakpoint(&mut self) -> Option<target::ext::breakpoints::SwBreakpointOps<Self>> {
        Some(self)
    }

    fn hw_watchpoint(&mut self) -> Option<target::ext::breakpoints::HwWatchpointOps<Self>> {
        Some(self)
    }
}

// (Almost Unchanged) //
impl target::ext::breakpoints::SwBreakpoint for Emu {
    //                                            /-- New `kind` parameter
    //                                           \/
    fn add_sw_breakpoint(&mut self, addr: u32, _kind: arch::arm::ArmBreakpointKind) -> TargetResult<bool, Self> { ... }
    fn remove_sw_breakpoint(&mut self, addr: u32, _kind: arch::arm::ArmBreakpointKind) -> TargetResult<bool, Self> { ... }
}

// (Unchanged) //
impl target::ext::breakpoints::HwWatchpoint for Emu {
    fn add_hw_watchpoint(&mut self, addr: u32, kind: WatchKind) -> TargetResult<bool, Self> { ... }
    fn remove_hw_watchpoint(&mut self, addr: u32, kind: WatchKind) -> TargetResult<bool, Self> { ... }
}

```

##### Single-register access methods (`{read,write}_register`) are now a separate `SingleRegisterAccess` trait

Single register access is not a required part of the GDB protocol, and as such, has been moved out into its own IDET. This is a purely organizational change, and will not require rewriting any existing `{read,write}_register` implementations.

Porting from `0.4` to `0.5` should be as simple as:

```rust
// ==== 0.4.x ==== //

impl SingleThreadOps for Emu {
    fn read_register(&mut self, reg_id: arch::arm::reg::id::ArmCoreRegId, dst: &mut [u8]) -> TargetResult<(), Self> { ... }
    fn write_register(&mut self, reg_id: arch::arm::reg::id::ArmCoreRegId, val: &[u8]) -> TargetResult<(), Self> { ... }
}

// ==== 0.5.0 ==== //

impl SingleThreadOps for Emu {
    // (New Method) //
    fn single_register_access(&mut self) -> Option<target::ext::base::SingleRegisterAccessOps<(), Self>> {
        Some(self)
    }
}

impl target::ext::base::SingleRegisterAccess<()> for Emu {
    //                           /-- New `tid` parameter (ignored on single-threaded systems)
    //                          \/
    fn read_register(&mut self, _tid: (), reg_id: arch::arm::reg::id::ArmCoreRegId, dst: &mut [u8]) -> TargetResult<(), Self> { ... }
    fn write_register(&mut self, _tid: (), reg_id: arch::arm::reg::id::ArmCoreRegId, val: &[u8]) -> TargetResult<(), Self> { ... }
}
```

##### New `MultiThreadOps::resume` API

In `0.4`, resuming a multithreaded target was done using an `Actions` iterator passed to a single `resume` method. In hindsight, this approach had a couple issues:

- It was impossible to statically enforce the property that the `Actions` iterator was guaranteed to return at least one element, often forcing users to manually `unwrap`
- The iterator machinery was quite heavy, and did not optimize very effectively
- Handling malformed packets encountered during iteration was tricky, as the user-facing API exposed an infallible iterator, thereby complicating the internal error handling
- Adding new kinds of `ResumeAction` (e.g: range stepping) required a breaking change, and forced users to change their `resume` method implementation regardless whether or not their target ended up using said action.

In `0.5`, the API has been refactored to address some of these issues, and the single `resume` method has now been split into multiple "lifecycle" methods:

1. `resume`
    - As before, when `resume` is called the target should resume execution.
    - But how does the target know how each thread should be resumed? That's where the next method comes in...
1. `set_resume_action`
    - This method is called prior to `resume`, and notifies the target how a particular `Tid` should be resumed.
1. (optionally) `set_resume_action_range_step`
    - If the target supports optimized range-stepping, it can opt to implement the newly added `MultiThreadRangeStepping` IDET which includes this method.
    - Targets that aren't interested in optimized range-stepping can skip this method!
1. `clear_resume_actions`
    - After the target returns a `ThreadStopReason` from `resume`, this method will be called to reset the previously set per-`tid` resume actions.

NOTE: This change does mean that targets are now responsible for maintaining some internal state that maps `Tid`s to `ResumeAction`s. Thankfully, this isn't difficult at all, and can as simple as maintaining a `HashMap<Tid, ResumeAction>`.

Please refer to the in-tree `armv4t_multicore` example for an example of how this new `resume` flow works.
