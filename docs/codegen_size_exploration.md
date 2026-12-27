# Exploring Code Size Optimizations Across `gdbstub`

[trie_exploration.md](trie_exploration.md) and [command_dispatch_exploration.md](command_dispatch_exploration.md) cover packet matching and command dispatch. This doc looks at the rest of the crate: receiving packets, parsing packet arguments, writing responses, and driving the state machine.

> _Note:_ Individual packet parsers now have a dedicated follow-up doc in [packet_parsing_exploration.md](packet_parsing_exploration.md).

**TL;DR:** Most of the remaining binary-size overhead came from two sources: generic helpers monomorphized across dozens of call sites, and repeatedly copying the state machine struct by value.

The optimizations that paid off have been landed and documented alongside the code (and in their respective commits). This doc records the benchmarks and the ideas that _didn't_ pan out:

- Buffering outgoing responses inside `gdbstub` would cut down dramatically on `TcpStream` syscalls, but increases binary size across every configuration. Buffering belongs in `Connection` instead.
- Dead-code-eliminating RLE when `use_rle() -> false` only saves ~200 bytes and requires awkward API changes to `Target`.
- Manually outlining shared helper code (`#[inline(never)]`) is hit-or-miss unless it prevents large-scale monomorphization.

## Context: What Worked

| Change                                                     | Minimal | Full     |
| ---------------------------------------------------------- | ------- | -------- |
| Starting point                                             | 8,280 B | 39,283 B |
| Fast-path single-byte values in `ResponseWriter::write_num` | -92 B   | -88 B    |
| Avoid re-scanning for `#` in `PacketBuf::new`              | -112 B  | -84 B    |
| Shared non-generic `SplitExt` splitter                     | -272 B  | -1,736 B |
| Shared non-generic `decode_hex_u64` core                   | -73 B   | +70 B    |
| Defer `ResponseWriter` write errors until `flush`          | -430 B  | -1,612 B |
| Drive `GdbStubStateMachine` via `&mut` + `StateToken`      | -340 B  | -5,390 B |
| **Total**                                                  | -16%    | -23%     |

_(Measured on `thumbv7m`; each row is relative to the one above it.)_

The other targets saw comparable reductions: `riscv32imc` shrank by 15% / 22%, and `x86_64` by 15% / 28%.

## Methodology

- Binary size is `.text` + `.rodata` for `example_no_std` built at `opt-level = "s"` with rustc 1.101.0 in two configurations:
    - **Minimal:** `example_no_std` as-is.
    - **Full:** `example_no_std` with every protocol extension enabled (using opaque stub bodies) and incoming data pumped while in the `Running` state.
- Reported sizes are the median of 6 builds (3 for the full configuration), with unrelated enum variants reordered across runs to control for layout noise. Deltas of a few dozen bytes are within noise.
- **Connection writes must be fallible.** `example_no_std`'s bare-metal `Connection` previously always returned `Ok(())`, allowing LLVM to completely DCE `gdbstub`'s write error handling. No real connection behaves like that. Making `write` check a dummy status register raised the measured baseline by 500-850 bytes, and immediately exposed how much code size write-error propagation was costing.

All experiments below were measured on top of the landed changes above unless noted otherwise. Runtime throughput was not benchmarked.

## Results

| Experiment                                                             | `thumbv7m`     | `riscv32imc`   | `x86_64`       |
| ---------------------------------------------------------------------- | -------------- | -------------- | -------------- |
| Baseline                                                               | 6,961 / 30,443 | 8,304 / 36,351 | 9,243 / 42,674 |
| [32-byte response buffer](#buffering-responses)                        | +231 / +770    | +731 / +398    | +128 / +208    |
| [64-byte response buffer](#buffering-responses)                        | +1,087 / +798  | +738 / +424    | +128 / +320    |
| [No RLE, upper bound](#optimizing-out-rle) (†)                         | -191 / -186    | -260 / -286    | -208 / -240    |
| [On-the-fly checksum](#calculating-the-checksum-on-the-fly)            | +361 / -18     | +106 / -10     | +16 / +32      |
| [`#[inline(never)]` on `write_str`](#sharing-code-by-hand)             | +70 / -516     | +29 / -1,904   | +163 / -952    |
| [Non-generic inner loop for `write_num`](#sharing-code-by-hand)        | +4 / -48       | +4 / -86       | +16 / -32      |

_(Delta in bytes: minimal / full.)_

† Applies only to targets returning `false` from `use_rle()`, relative to the current baseline for those targets.

## Experiments

### Buffering responses

`ResponseWriter` forwards every byte to `Connection::write` as soon as it's produced. Over a UART that's fine, but over a `TcpStream` every byte becomes its own syscall: in a short GDB session against the `armv4t` example, `strace` recorded 13,042 `sendto` calls, 12,701 of which sent a single byte. With `TCP_NODELAY` enabled, many of those can go out as individual TCP packets.

`Connection` already provides `write_all`, though nothing in `gdbstub` calls it today. Adding a small stack buffer to `ResponseWriter` and flushing via `write_all` simplifies a couple of things — the buffer can be pre-seeded with `$` (eliminating the `STARTED` check), and write errors only need checking on flush.

Unfortunately, the extra buffering logic, buffer zeroing, bounds checks, and `write_all` machinery outweigh those savings across every configuration, while also increasing stack usage.

Bare-metal stubs don't need response buffering anyway, and hosted stubs can implement it cleanly in their `Connection` impl: `Connection::flush` is called exactly once per outgoing packet, so buffering writes in a `Vec` and sending them on `flush` is straightforward (see `Socket` in `gdbstub_e2e`).

_Open question:_ Should `gdbstub` provide a buffered wrapper for `TcpStream`/`UnixStream`? Since `Connection` is implemented directly on the `std` socket types, buffering can't be added without introducing a wrapper type.

### Optimizing out RLE

When a target overrides `Target::use_rle()` to return `false`, you might expect RLE encoding to be dead-code-eliminated like other `Target` knobs. In practice it isn't: `use_rle()` is read when constructing `ResponseWriter` and stored as a bitflag, and by the time `ResponseWriter::write` executes, LLVM can no longer constant-propagate it.

To measure the upper bound, we hard-coded the RLE branch to `false`. Surprisingly, the binary initially got _larger_ by 970-1,864 bytes — without RLE, `ResponseWriter::write` became small enough for LLVM to inline into its callers. Adding `#[inline(never)]` recovered the ~200-byte savings shown in the table.

Achieving that cleanly for users would require one of:

- An associated `const` on `Target`: ruled out, because IDETs require `Target` to remain dyn-compatible.
- `fn use_rle() -> bool where Self: Sized`: breaks existing overrides, disallows runtime selection, and forces `ResponseWriter` to be generic over `T: Target`.
- `ResponseWriter<const RLE: bool>` with a branch at construction time: non-breaking, but duplicates every packet handler for targets that decide at runtime and adds another const generic to `StopReasonReporter`.

Since there's rarely any reason to disable RLE in the first place (as documented on `Target::use_rle`), none of those tradeoffs are worth ~200 bytes.

### Calculating the checksum on the fly

`RecvPacketStateMachine` already inspects every incoming byte, so it could accumulate the checksum incrementally instead of letting `PacketBuf::new` loop over the body a second time.

That removes one loop, but adds another field to load, update, and store on every received byte. On `thumbv7m`, the checksum loop in `PacketBuf::new` compiles down to just 4 instructions — hard to beat. The full configuration broke even, while the minimal configuration grew by up to 361 bytes.

Keeping the packet length so we don't re-scan for `#` turned out to be the part worth keeping.

### Sharing code by hand

We also tested manually outlining a few small helpers that are called from many places or monomorphized across types:

- `write_str` has ~190 call sites and gets inlined into several of them. Marking it `#[inline(never)]` saves up to 1.9 KB in the full configuration, at the cost of up to 163 bytes in the minimal one.
- `write_num` is generic over integer types; outlining its formatting loop into a non-generic helper was effectively a wash.
- `incoming_data` was previously duplicated between `Idle` and `Running`. Before the `&mut` state-machine refactor, factoring out the shared logic grew the minimal build by 107-328 bytes and swung the full build between +229 and -824 bytes.

By contrast, replacing `slice::split` saved 272-408 bytes even in the minimal build, because ~36 distinct closure types prevented LLVM from deduplicating them on its own. For non-closure helpers like `write_num`, LLVM's heuristics already do a reasonable job.

`decode_hex` landed in the middle: initially a wash, but after the other cleanups it saves 73 bytes (`thumbv7m`) and 106 bytes (`riscv32imc`) in the minimal build while staying roughly neutral in the full build.

`#[inline(never)]` on `write_str` is the closest call here — if you're building a stub with most extensions enabled and need to shave off another ~1-2 KB, it's the easiest knob to try first.

### Eliminating struct padding in copies

Before the `&mut` refactor, every method on `GdbStubStateMachine` consumed and returned `self` by value. LLVM frequently lowered those moves into field-by-field loads and stores — including padding bytes (e.g: moving 3 unused bytes after a `u8` via extra loads/stores).

Removing the padding in `GdbStubStateMachine`'s sub-structs yielded surprising gains over the starting baseline (minimal / full):

| Approach                                  | `thumbv7m`    | `riscv32imc`  | `x86_64`      |
| ----------------------------------------- | ------------- | ------------- | ------------- |
| Widen `u8` fields to `usize`              | -144 / -1,836 | -240 / -2,430 | -192 / -2,080 |
| `#[repr(packed)]`                         | -119 / -1,446 | -175 / -1,670 | -296 / -3,056 |
| Explicit `[u8; 3]` padding after `u8` (†) | -70 / -872    | -90 / -1,312  | -168 / -2,016 |

† `[u8; 7]` on 64-bit targets.

`#[repr(packed)]` can't be applied to `GdbStubStateMachine` itself (since `borrow_conn` returns `&mut C`), and packing inner structs forces unaligned accesses to `usize` fields — fine on `x86_64`, but costly on embedded targets.

While saving 1.8+ KB from a two-line field tweak is striking, the real root cause was copying the state machine at all. Once the state machine stopped moving by value, field widths stopped mattering (within ±16 bytes).

### Backing `GdbStubStateMachine` with a caller-owned `&mut` slot

Our first attempt to avoid copying the state machine kept the consuming enum API intact, but stored all state inside a caller-provided "slot" struct borrowed as `&'a mut` by each enum variant.

This achieved similar code-size wins to the final design — saving 4.5 KB (`thumbv7m`) and 11.2 KB (`x86_64`) in the full configuration over the starting baseline — but was awkward ergonomically. Because the slot had to outlive the state machine, they couldn't live together in the same struct, forcing interrupt-driven stubs to juggle two `static`s instead of one. Driving `GdbStubStateMachine` via `&mut` avoids that entirely: the state machine still owns its state, and only the short-lived `GdbStubState` enum borrows it.

### Typestates without a `StateToken`

Our second prototype matched the final `&mut` API, minus `StateToken`: transition methods simply returned `Result<(), _>`. It was the simplest API to call (interrupt handlers wouldn't even need an `Option<StateToken>` to `.take()`), but gave up compile-time enforcement. Nothing stopped a caller from calling `state()` again after an error or forgetting `StopReasonReporter::done()` (beyond a `#[must_use]` warning).

Fortunately, we don't have to make that tradeoff. Typestate enforcement only requires consuming and returning _a_ linear value — it doesn't have to carry the state machine's payload. Because `StateToken` is a ZST, `Result<StateToken, _>` compiles to identical machine code as `Result<(), _>` (byte-for-byte identical on `thumbv7m` and `riscv32imc`).

The one invariant it doesn't enforce is tying a token to a specific state machine instance if a program runs multiple stubs concurrently. Since the current state still lives inside `GdbStubStateMachine`, mixing tokens can't forge an invalid state transition, only resume a stub past an error or incomplete step.

## Takeaways

#### Make sure size benchmarks model real-world fallibility

An infallible `Connection` hid `ResponseWriter`'s single largest code-size cost. If a real stub can't dead-code-eliminate a path, the benchmark target shouldn't be able to either.

#### `?` isn't free

Every `?` emits a check, branch, and error-return path. Across ~300 `write_*` calls, that accounted for 4-10% of the binary. When intermediate failures can't be recovered from anyway, latching the first error and reporting it once at `flush` is a major win.

#### Moves aren't free either

By-value typestate machines are often pitched as zero-cost abstractions. The _state tags_ are zero-cost; moving a large struct around on every transition is not. Borrowing the data while moving a zero-sized token gives you both compile-time safety and zero move overhead.

#### Watch out for closures passed to generic functions

This is the second time closure monomorphization turned out to be a major culprit, right after [the 11 KB closure](command_dispatch_exploration.md#bonus-the-11-kb-closure).
