# Exploring Code Size Optimizations in Packet Parsers

[codegen_size_exploration.md](codegen_size_exploration.md) eliminated most of the monomorphization bloat in `split` and `decode_hex`. This follow-up looks at what remained: the ~80 `ParseCommand::from_packet` implementations, which with all extensions enabled still formed the single largest function in the binary (8.9 KB out of 30 KB on `thumbv7m`).

**TL;DR:** The per-packet parser structure itself is already in good shape; the real wins came from reducing per-parser boilerplate.

- Returning `Option` with `?` is already near-optimal for malformed packets. Deferring error checks (which worked great for `ResponseWriter`) does _not_ carry over here.
- Extracting shared helpers across similar packet families only pays off when there's substantial duplicated logic (or heavy stdlib dependencies like UTF-8 validation).
- Shrinking `Command::from_packet` past LLVM's inlining threshold causes it to inline into `handle_packet` without inlining `handle_command`, regressing full-build size by up to 3.9 KB. The full configuration currently sits right near that edge.

## Context: What Worked

| Change                                                              | Minimal | Full     |
| ------------------------------------------------------------------- | ------- | -------- |
| Starting point                                                      | 6,961 B | 30,339 B |
| Include trailing delimiters in packet prefix matching (`vFile:open:`) | -122 B  | -684 B   |
| Fuse split + hex decode (`next_hex` / `next_hex_buf`)               | -51 B   | -752 B   |
| Shared Wasm parser without `str::parse` UTF-8 validation            | 0 B     | -1,032 B |
| Remove panicking bounds checks in `vFile:readlink` and `qTBuffer`   | 0 B     | -208 B   |
| **Total**                                                           | -2%     | -9%      |

_(Measured on `thumbv7m`; each row is relative to the one above it.)_

The other targets saw similar reductions: `riscv32imc` shrank by 2% / 9%, and `x86_64` by 4% / 9%.

## Methodology

Same build setup and configurations as [codegen_size_exploration.md](codegen_size_exploration.md#methodology). As before, deltas of a few dozen bytes are within noise, and runtime throughput was not benchmarked.

To verify behavioral equivalence across the parser refactors, we ran ~156,000 packets (valid packets plus randomized mutations) through both the old and new parsers and diffed the results. The only intentional difference is packets missing the trailing delimiter after their name: previously those parsed as malformed (or were accidentally accepted by a few parsers that forgot to check), whereas now they are treated as unknown packets.

## Results

All experiments below were measured on top of the landed changes above.

| Experiment                                                              | `thumbv7m`     | `riscv32imc`   | `x86_64`        |
| ----------------------------------------------------------------------- | -------------- | -------------- | --------------- |
| Baseline                                                                | 6,788 / 27,663 | 8,157 / 32,993 | 8,892 / 38,738  |
| [Deferred error checking](#deferred-error-checking)                     | +76 / +84      | +38 / -126     | +72 / -32       |
| [Shared `qXfer` parser](#shared-qxfer-parser)                           | +207 / +442 †  | +45 / -484     | +120 / +3,792 † |
| [Shared parser for `m` and `x`](#shared-parser-for-m-and-x)             | +31 / +148     | +57 / +62      | +96 / +112      |
| [Exact-match zero-arg packets](#exact-match-zero-arg-packets)           | +125 / +64     | -146 / +180    | -160 / +3,880 † |
| [Remove `DecodeHexError`](#removing-decodehexerror)                     | +43 / +26      | -14 / -46      | +40 / +48       |
| [Error responses for malformed packets](#responding-to-malformed-packets) | +56 / -48      | +156 / -4      | +56 / +80       |

_(Delta in bytes: minimal / full.)_

† [Hit the inlining cliff](#the-inlining-cliff).

## Experiments

### Deferred error checking

Most packet parsers previously used two `?` checks per field: one for missing fields and one for hex decode errors. Given how much code size [deferring errors in `ResponseWriter`](codegen_size_exploration.md#-isnt-free) saved, we tested the same pattern for argument parsing:

```rust
let mut args = Args::new(buf.into_body().splitn_on_mut(3, b','));
let fd = args.next_hex(); // returns 0 on error and sets an internal flag
let offset = args.next_hex_buf(); // returns `&mut []` on error
let data = args.next();
args.done()?; // single error check at the end
```

While this beat the pre-refactor baseline, `next_hex` / `next_hex_buf` returning `Option` beat it by roughly 2x when compared head-to-head.

A few structural differences from `ResponseWriter` explain why:

- `ResponseWriter` had ~300 write calls clustered across large handlers, whereas individual packets typically parse only 2-3 fields.
- `ResponseWriter` errors had to construct and return an `InternalError`; packet parsers just return `None`, so every `?` jumps to a single shared epilogue.
- `Option<&mut [u8]>` uses niche optimization (a register zero-check), whereas a latched error flag lives on the stack.

Deferred parsing is also more error-prone: forgetting `args.done()?` would silently pass zeroed fields (e.g: address `0`) down to the handler.

### Shared `qXfer` parser

All six `qXfer` packets go through `QXferReadBase`, which is generic over the annex type. Outlining everything except annex parsing into a shared non-generic function saved 648-880 bytes in the full configuration over the starting baseline, but ran into two snags:

- The minimal configuration only enables one `qXfer` packet (`target.xml`), so there's nothing to share - yet LLVM refused to inline the outlined helper, and returning a 4-tuple cost more than the outline saved (+207 B on `thumbv7m`).
- Once combined with the other landed changes, shrinking `from_packet` pushed `thumbv7m` and `x86_64` [over the inlining cliff](#the-inlining-cliff).

If you only target RISC-V with most `qXfer` extensions enabled, outlining wins; otherwise it regresses.

### Shared parser for `m` and `x`

`m` and `x` have identical wire arguments and parser implementations. However, there are only two of them, each is already mostly calls to `next_hex`, and `x` is disabled by default (`use_x_lowcase_packet` defaults to `false`). The call overhead outweighed the tiny amount of duplicated code.

### Exact-match zero-arg packets

23 packets take no arguments; today they match by prefix and then verify that the remaining body is empty. Matching exact length upfront would eliminate those trailing emptiness checks - and would naturally prevent `qCRC` from colliding with `qC`, removing the [special case in `_qCRC.rs`](../src/protocol/commands/_qCRC.rs).

In practice, the size results were mixed on minimal builds and flat or worse on full builds, which isn't enough to justify complicating the `commands!` macro with two matching modes.

### Removing `DecodeHexError`

`decode_hex` returns `Result<_, DecodeHexError>`, and every packet parser immediately discards the error with `.ok()`. Switching it to return `Option` directly made no meaningful difference - there's only one copy of `decode_hex_u64`, and callers only branch on the discriminant either way.

### Responding to malformed packets

Today, a malformed packet terminates the debugging session with `PacketParseError`. We also checked responding with an `E..` error code and continuing instead.

This wasn't expected to save size, and indeed it was roughly neutral. Terminating the session remains the right default: if the client sends a malformed packet for a command `gdbstub` implements, either the client or `gdbstub` has a protocol bug that shouldn't be silently papered over.

_(Note: this only applies to recognized packets. Unrecognized/unsupported packets always receive an empty `$#00` response per the GDB RSP spec.)_

## The inlining cliff

Three experiments above regressed full-build binary size by 0.4-3.9 KB, even though the code they changed got smaller.

`Command::from_packet` has a single call site (`GdbStubImpl::handle_packet`). In minimal builds, LLVM inlines both `from_packet` and `handle_command`, which is [what makes the `Command` enum zero-cost](command_dispatch_exploration.md#ack-then-parse). In full builds, both functions are too large to inline, so they stay separate.

Shrink `from_packet` just enough to slip below LLVM's inlining threshold while `handle_command` stays above it, and you get the worst of both worlds: the `Command` enum still has to be materialized on the stack to call `handle_command`, but inlining `from_packet` into `handle_packet` inflates codegen substantially. On `x86_64`:

| Function                      | Baseline  | Shared `qXfer` parser |
| ----------------------------- | --------- | --------------------- |
| `Command::from_packet`        | 9,582 B   | (inlined)             |
| `GdbStubImpl::handle_packet`  | (inlined) | 14,152 B              |
| `GdbStubImpl::handle_command` | 11,625 B  | 11,625 B              |

We hit [this exact same effect](command_dispatch_exploration.md#forcing-llvm-to-inline) earlier when explicitly forcing `from_packet` to inline; here LLVM tripped over it on its own.

Marking `Command::from_packet` as `#[inline(never)]` avoids the cliff - with it, the shared `qXfer` parser saves 428-512 bytes in the full build instead of regressing by up to 3.8 KB. Unfortunately, `#[inline(never)]` hurts minimal builds by 780 B (`thumbv7m`), 637 B (`riscv32imc`), and 1,540 B (`x86_64`) - wiping out more than everything in this doc saves. We kept LLVM's default behavior and left a `DEVNOTE` on `Command::from_packet`.

Right now, the full configuration barely stays on the right side of the cliff; stubs enabling _most_ (but not all) extensions could still land on the wrong side.

_Open question:_ Is there a clean way to get the best of both worlds? LLVM has no attribute for "inline `from_packet` only if `handle_command` will also be inlined."

> _Tip:_ If your stub suddenly grows by several KB after removing an extension or bumping `gdbstub`, check whether `Command::from_packet` got inlined (e.g: `cargo bloat --release --filter gdbstub`).

## Takeaways

#### Optimizations are context-dependent

Both `ResponseWriter` and the packet parsers had `?` after almost every call. In `ResponseWriter`, deferring errors saved 4-10% of the binary; in packet parsers, `Option` + `?` stayed smaller and safer. Call-site density and error representation matter.

#### Shared helpers pay off most when used everywhere

`next_hex` is called across nearly every packet parser and shrank every configuration. Outlining `qXfer` or `m`/`x` only helped a few packets while penalizing minimal stubs. Wasm was the outlier because of what it _stopped_ pulling in (`str::parse` UTF-8 validation), not because three packets shared a helper.

#### Smaller functions don't always yield smaller binaries

When a refactoring that obviously removes code unexpectedly adds ~4 KB, check symbol sizes - an inlining heuristic probably flipped.
