# Exploring Error Messages

GDB and LLDB both support attaching a human-readable message to an error, as opposed to just an error code. [#162](https://github.com/daniel5151/gdbstub/issues/162) tracks adding support for this to `gdbstub`.

> **Status:** Works, but parked on the `feature-draft/lldb-error-strings-v2` branch as of December 2026. See [Picking This Back Up](#picking-this-back-up).

**TL;DR:** Tie messages to the `alloc` feature, and targets that can't allocate don't pay a single byte for them.

- `TargetError::errno_with_msg(14, "the MMU is disabled")` takes a `Cow<'static, str>`, and `TargetError::Io` includes the text of the error for free.
- A `&'static str` variant that doesn't require `alloc` costs 120-512 bytes, _even if the target turns off messages altogether_.
- Targets without `alloc` can use the `ErrorMessages` extension instead. It costs nothing if unused, and supports dynamic messages. Whether it's worth having is an open question.
- Clients ignore the message more often than not. Most notably, GDB never prints it for failed memory accesses.
- Neither approach is a breaking change, so there's no need to hold up a release for this.

## The Protocol

|                  | GDB                                    | LLDB                           |
| ---------------- | -------------------------------------- | ------------------------------ |
| Enabled by       | `error-message+` in `qSupported`       | `QEnableErrorStrings` packet   |
| Format           | `E.message`                            | `EXX;message`                  |
| Encoding         | as-is                                  | hex                            |
| Error code       | not included                           | included                       |
| Can't be encoded | `#`, `$`, `*`                          | -                              |
| Parsed by        | `packet_check_result` (`gdb/remote.c`) | `StringExtractorGDBRemote.cpp` |

**It's `E.message`, with a period.** #162 and the original `feature-draft/lldb-error-strings` branch both use a comma. This isn't a cosmetic issue: GDB doesn't recognize `E,message` as an error, and treats it as a success instead. With a comma, GDB 17.1 carried on as if a failed `hbreak`, `starti`, or register write had worked.

**`*` is off limits as well.** GDB doesn't unescape anything in here, so `#` and `$` break the framing, and `*` is taken for run-length encoding (whether or not the stub uses it). They're replaced with a `?`. Newlines, `}`, and UTF-8 all make it through unharmed, and so does a message that `gdbstub` itself applies RLE to.

**No client asks for both formats.** #162 raises the question of which one to pick if that happens. GDB never sends `QEnableErrorStrings`, and LLDB never sends `error-message+`, so there's no need for a policy. The code goes with GDB's.

**Always wait for `error-message+`.** GDB has accepted `E.message` in response to _most_ packets for a lot longer than that, but `m` and `qRcmd` are exceptions. Only sending messages if GDB asks for them is a lot simpler than keeping track of which packets are fine.

There's no need to include `error-message+` in the response to `qSupported`. According to GDB's docs, it's "not usually necessary".

## What Clients Do With It

Tested with GDB 17.1 and LLDB 18.1.8:

| Operation           | GDB 17.1 | LLDB 18.1.8         |
| ------------------- | -------- | ------------------- |
| Memory access       | ignored  | ignored             |
| Software breakpoint | ignored  | ignored (code only) |
| Hardware breakpoint | printed  | ignored (code only) |
| Watchpoint          | ignored  | not tested          |
| Register write      | printed  | ignored             |
| `vRun`, `vAttach`   | printed  | not tested          |
| `QSetWorkingDir`    | printed  | not tested          |

"Ignored" means that the client prints some generic message instead (e.g: "Cannot access memory at address 0x200000").

From reading the source, without having tested any of it:

- GDB also prints the message for `p`, `g`, `G`, `qRcmd`, `qTStatus`, and `QTBuffer:size`. It ignores it for the flash packets.
- LLDB's `main` branch prints the message for memory accesses (see `MemoryAccessError` in `ProcessGDBRemote.cpp`), as well as for `vRun` and `vAttach`. It's unclear which release was the first to do so for memory accesses, other than that LLDB 18 doesn't. Breakpoints still only print the code.

This is why `errno_with_msg` insists on an error code.

> **Careful** when trying out launching or attaching in LLDB: with a plain `gdb-remote` connection, `process launch` and `process attach --pid N` don't necessarily go to the stub. In our case, they went to the _host_.

## API Design

### `alloc`-only `Cow`

This is what #162 suggests as a v1, and what's implemented:

```rust
#[cfg(feature = "alloc")]
ErrnoWithMsg(u8, Cow<'static, str>),
```

Without `alloc`, the variant doesn't exist, which means that `TargetError` doesn't get any larger, and there's nothing to opt out of.

### `&'static str` without `alloc`

The original branch had an additional `NonFatalMsg(u8, &'static str)` variant that didn't require `alloc`. Ported to 0.8, it's the _only_ reason why targets that don't care about messages end up paying for them.

The size of `TargetError<E>` is part of the problem: every fallible method returns one. `example_no_std` hides some of the cost, as it uses `&'static str` for `Target::Error`, which means that `TargetError` is large to begin with. With `()`, the overhead at least doubles.

### The `ErrorMessages` extension

#162 has two ideas for dynamic messages without `alloc`: passing an `&mut ErrorStringOutput` to every single method, or a `NonFatalDeferred` error along with a new state machine API to send the message later on.

`ErrorMessages` is a simpler take on the second one. All non-fatal errors go through a single place (`GdbStubImpl::handle_packet`), so `gdbstub` can turn around and ask the target to describe the error right then and there:

```rust
fn error_message(&mut self, code: u8, msg: &mut ErrorMessageWriter<'_>) {
    if let Some(Unmapped { addr }) = self.last_error.take() {
        let _ = write!(msg, "{addr:#x} is not mapped");
    }
}
```

There's no need for new states, new error variants, or changes to existing methods. The downsides:

- Targets have to store whatever they need to describe the error.
- `gdbstub` also comes up with some errors by itself (search for `NonFatalError(`), and those end up in here as well. A target that forgets to `take()` the error is going to attach stale messages to them.

## Code Size

`.text` + `.rodata` of `example_no_std`, using rustc 1.101.0. As opposed to the other docs in here, these are from a single build each, so don't read too much into differences of a few dozen bytes. The zeros are exact.

| Approach                                    | `thumbv7m` | `riscv32imc` | `x86_64` |
| ------------------------------------------- | ---------- | ------------ | -------- |
| Baseline                                    | 6,810      | 7,670        | 8,748    |
| `alloc`-only `Cow`                          | +0         | +0           | +0       |
| `ErrorMessages`, unused                     | +0         | +0           | +0       |
| `ErrorMessages`, used for a static string   | +675       | +737         | +857     |
| `&'static str` variant, messages turned off | +120       | +122         | +256     |
| `&'static str` variant, used                | +683       | +713         | +873     |

And with `type Error = ()`:

| Approach                                    | `thumbv7m` | `riscv32imc` | `x86_64` |
| ------------------------------------------- | ---------- | ------------ | -------- |
| Baseline                                    | 6,656      | 7,442        | 8,492    |
| `alloc`-only `Cow`                          | +0         | +0           | +0       |
| `ErrorMessages`, unused                     | +0         | +0           | +0       |
| `ErrorMessages`, used for a static string   | +617       | +745         | +777     |
| `&'static str` variant, messages turned off | +262       | +352         | +512     |
| `&'static str` variant, used                | +871       | +1,001       | +1,209   |

The `&'static str` rows are from a throwaway prototype on top of `df8ccb2`, which isn't part of the branch.

#### Conditions captured by a closure don't get optimized out

At first, turning off messages still cost 136-216 bytes, regardless of the approach. The culprit was `qSupported`: whether to look for `error-message+` was passed into `Features::into_iter`, and ended up as a variable captured by the closure in there. LLVM doesn't see through that, even if the value is known at compile time.

Hence `Features::contains`, which can be put behind a plain old `if`. Keep this in mind when adding support for other features.

## Picking This Back Up

The branch is based on `392c0bc` (`dev/0.8`), and passes everything that CI checks. There are two commits aside from this doc:

1. `feat: support sending error messages to GDB and LLDB`: the `alloc`-only version. Good to go as far as functionality is concerned.
2. ``feat: add `ErrorMessages` extension for targets without `alloc` ``: independent of the first one, in that dropping it doesn't affect anything else.

`gdbstub_e2e/tests/e2e/error_messages.rs` covers both of them, and is the quickest way to see what a different version of GDB or LLDB does.

**To be decided:**

- Is `ErrorMessages` worth it? It can be added at any point, so it might make sense to wait until somebody asks.
- Is `use_error_messages` worth it? Without it, there would be no way to turn off messages with `alloc` enabled, other than not returning any.
- Naming. `ErrnoWithMsg` comes straight from #162. Everything else is made up.
- Is `?` a good replacement for reserved characters? `$pc` turning into `?pc` isn't great. The original branch used `(reserved char $)`, which is a mouthful.

**Left to do:**

- Fix the comma in the title and description of #162.
- Have the examples return some messages, and mention the feature in the changelog.
- Test launching and attaching with LLDB.
- Test a client that predates error messages. So far, this is only simulated, using `set remote error-message-packet off`.

**Possible follow-ups:**

- `gdbstub` could attach messages to its own errors (e.g: "unsupported breakpoint kind", in place of a mysterious `E16`).
- `MonitorCmd::handle_monitor_cmd` can only return fatal errors. GDB does print messages in response to `qRcmd`.

### Errors after a partial response

#162 wonders whether errors can end up in the middle of a response that a callback already started writing. They can, and it has nothing to do with messages: a plain `EXX` runs into the same issue. This is from reading the code, and hasn't been reproduced:

- `qTStatus` writes the status, and only then calls `trace_experiment_info`, which can fail.
- `QTFrame`, `qTfP`, and `qTsP` have the target report results using a callback. Nothing stops it from returning an error afterwards.
- `m` and `x` write one chunk at a time, and a later one can fail. In practice, neither GDB nor LLDB asks for more than what fits into a single chunk.

Handlers that go through a `Window` (i.e: all of the `qXfer` ones) aren't affected, as they don't write anything until the target is done.
