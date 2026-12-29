# Exploring a Single Source of Truth for Registers

An architecture's registers used to be described in up to five places: `Registers::gdb_serialize` / `gdb_deserialize`, `RegId::from_raw_id`, `RegId::to_raw_id`, `target_description_xml`, and `lldb_register_info`. Nothing checked that they agreed with each other, and quite a few didn't ([#12](https://github.com/daniel5151/gdbstub/issues/12), [#53](https://github.com/daniel5151/gdbstub/issues/53), [#99](https://github.com/daniel5151/gdbstub/issues/99), [#148](https://github.com/daniel5151/gdbstub/issues/148)).

**TL;DR:** `Arch` is now a _value_ that lists its registers. Everything `gdbstub` tells a debugger is derived from that single list.

- Architecture families are plain structs (e.g: `X86_64 { simd: Simd::Avx, ..X86_64::BASE }`). If the config is a constant, any unused extensions get optimized out.
- Targets that only know their registers at runtime use the same trait via `GenericArch`.
- `Arch::Registers` is a typed view of the packet buffer, eliminating manual (de)serialization code.
- `Arch::Register` pairs a single register with a mutable reference to its value, replacing `RegId`.
- Reporting unavailable registers ([#204](https://github.com/daniel5151/gdbstub/issues/204)) is opt-in and free for targets that don't need it.
- Targets that opt out of sending register descriptions don't pay for any of this.

This doc covers how things work under the hood and the rationale behind the design. For how to _use_ the API, start with the `gdbstub::arch` module docs.

## Accessing Registers

There are two kinds of registers:

- **Regular registers** are fetched by debuggers whenever the target stops (via `g` / `G` packets). `read_registers` and `write_registers` handle all of them at once.
- **On-demand registers** are left out of `g` / `G`, and are accessed one at a time via `p` / `P` instead. `SingleRegisterAccess` handles those (and can also access regular registers).

Targets choose which registers are on-demand ([#109](https://github.com/daniel5151/gdbstub/pull/109)) - for example, `AArch64::fpu` can be `Include::Yes` or `Include::OnDemand`.

An earlier prototype had a `RegisterAccess` enum that let targets provide _only_ single-register access and had `gdbstub` build `g` / `G` packets out of individual register calls. We removed it because nothing needed it anymore: `UnavailableRegisters` covers #204, `Arch::Registers` can just be `&mut [u8]` when registers are only known at runtime, and registers that don't fit in the packet buffer can be marked on-demand. It also had a subtle pitfall: a `G` packet failing halfway through would leave some registers already written. If a concrete use case turns up later, we can always add it as another optional extension.

## A Single Register

`SingleRegisterAccess` and `add_reg` used to identify registers with a `RegId` and pass the value separately as a `&[u8]`. That left every target to convert bytes to an integer of the right width and endianness, and nothing stopped `add_reg` from reporting a 4-byte `rip`. `Arch::Register` combines both:

```rust
match reg {
    ArmRegister::R(i, val) => val.set(self.r[usize::from(i)]),
    ArmRegister::Pc(val) => val.set(self.pc),
    // ...
}
```

`gdbstub` itself only needs the register number and the value's bytes, which is all the `Register` trait exposes. A few less obvious details:

- **The value is always a `&mut`**, even for reads. Having separate read/write enums would prevent targets from sharing a single `match` between `read_register` and `write_register` (see `cpu_reg` in the `armv4t` example).
- **Arrays use `RegIndex<N>`** instead of a plain integer. Its value is always less than `N`, and converting it to `usize` makes that range visible to the optimizer so indexing into an `[T; N]` array emits no bounds-check panics.
- **There is no value-less ID type.** `UnavailableRegisters` was the last feature that would have needed one, and it works [without it](#unavailable-registers).

Converting a raw register number into one of these enums requires a size check plus an extra `match` on top of the target's own `match`. Most of that optimizes away, with a bit of help:

- The macros check the buffer size once per run of consecutive same-typed registers, rather than once per register.
- `p` and `P` share a single non-inlined helper that just calls into the target, letting LLVM merge the two `match`es.

[Overall](#using-a-register-enum), this is smaller than `RegId` on every tested architecture except ARM.

## Unavailable Registers

`UnavailableRegisters` is separate from `read_registers` because most targets don't need it, and shouldn't pay for it: if `support_unavailable_registers` returns `None`, the entire extension is dead-code-eliminated.

`read_some_registers` is called in place of `read_registers` and takes an extra `RegisterSet` parameter to mark unavailable registers. Rather than using register IDs, it takes references directly into `regs` (e.g: `unavailable.insert(&regs.core.pc)`). Because `regs` is a view over the packet buffer, pointer addresses alone identify which bytes belong to which register. Compared to using a separate ID type:

- There's no extra type to keep in sync with `Arch::Registers`.
- It works for ranges and whole groups (e.g: `&regs.core.r[8..]` or `regs.core`), as well as runtime-defined architectures (`&regs[4..8]`).
- Serializing the response is just a linear pass over the bytes, with no register lookup needed.

The downside is that a caller can accidentally pass a reference that doesn't point into `regs`. The most likely mistake is `&regs.core` (a reference to a reference). Register types have 1-byte alignment whereas references don't, which turns that mistake into a compile-time error. Passing a local copy of a register is caught as a fatal error at runtime.

Internally, `RegisterSet` is a 1-bit-per-byte bitmap stored in the unused tail of the packet buffer right after the register values, so it requires no extra allocation.

`G` packets are trickier. Clients can omit registers by sending `xx` in place of hex digits, but the incoming packet may fill the entire buffer, leaving no room to record omitted bytes until decoding finishes. Decoding overwrites the first half of the packet, where those `xx` bytes might live. Fortunately, ASCII hex digits only use 7 bits, so we repurpose the high bit of the k-th byte in the second half to mark whether the k-th decoded byte was omitted. Once decoding finishes, those marks are compacted into a `RegisterSet` in place:

```text
before:   |            hex digits             |
decoded:  |     values      |      marks      |
finally:  |     values      | set |           |
```

Such packets invoke `write_some_registers`, which rejects them by default unless the target overrides it. Silently writing zero (the old behavior) would corrupt those registers.

We also ruled out two alternatives:

- **Pre-fill omitted registers with their current values.** Requires reading all registers first, which needs buffer space for a second copy of the register file.
- **Hand out a view with optional fields** (e.g: `Option<u32_le>`). Forces every target to handle missing values even if it never has any.

## Packet Buffer

Because `Arch::Registers` is a view over the packet buffer instead of a struct on the stack, the buffer must be large enough to hold all bulk registers. Total RAM usage stays roughly the same.

The exact minimum size is documented on `GdbStubBuilder::packet_buffer_size`. Because an undersized buffer would otherwise only surface after a debugger connects (or even later, on the first register write), `run_state_machine` checks it up front.

`packet_buffer_size` acts as a hard cap for heap-allocated buffers too. When it isn't set, `gdbstub` defers allocation until the target is known and sizes the buffer to fit `G`. When both the buffer size and the register file size are compile-time constants, the check folds away completely.

Note that the check doesn't account for LLDB sending `G` even when `P` is supported - requiring the larger size for every target would break ones that work fine with GDB.

## What's Derived From Where

`Arch::describe_registers` populates a `RegisterTable` with `Feature`s made up of `Regs` entries - groups of registers that differ only in name and number, such as `Regs::new(0, "r0 r1 r2", 32)`. Both target description XML and LLDB's `qRegisterInfo` are generated from this table.

Register types are values too. A custom type is emitted only when a register references it, so there's no separate type list to maintain, and the XML writer for each type kind is only linked if a register actually uses it.

The table isn't necessarily used during register _access_, because referencing `describe_registers` would pull all register name strings into the binary even on targets that disable descriptions. Instead, `Arch::view_size` and `Arch::register_size` answer the only two queries access code needs. Their default implementations walk the table, while `gdbstub::arch::typed` overrides both using the sizes of the generated structs.

### Leaving out registers

The descriptions for `Armv4t`, `X86_64_SSE`, and a few other architectures used to send only `<architecture>`. That's enough for GDB (which falls back to built-in register layouts), but leaves LLDB with no registers ([#148](https://github.com/daniel5151/gdbstub/issues/148)). Target descriptions now include all registers by default.

Space-constrained targets can restore the old behavior by returning `TargetDescriptionXml::ArchOnly` from `use_target_description_xml`. This also disables `qRegisterInfo`. Keeping `qRegisterInfo` enabled alongside `ArchOnly` sounds appealing for LLDB compatibility, but:

- It saves no code size: `qRegisterInfo` alone adds ~1.4 KB to `Armv4t`, compared to ~1.3 KB for listing all registers in the XML.
- LLDB 18 crashes on it. It finalizes its register list after reading the XML even when the XML defines no registers, and adding registers afterward trips an assertion. (Fixed in LLDB 19.)

## Macros

`gdbstub::arch::typed` provides proc macros for defining registers via structs of `zerocopy` endian-explicit integers ([#169](https://github.com/daniel5151/gdbstub/issues/169)). For concrete examples, see:

- [`msp430.rs`](../gdbstub_arch/src/msp430.rs) - minimal single-struct architecture.
- [`riscv.rs`](../gdbstub_arch/src/riscv.rs) - multiple register blocks combined with `RegisterView`.

The `Arch::Register` enums are generated automatically. Their names aren't configurable and always derive from the struct name: `RiscvCore` produces `RiscvCoreRegister`, and `RiscvRegisters` produces `RiscvRegister` (with one variant per field).

### `TypedArch`

`Arch` has five register-related methods that all follow mechanically from `Arch::Registers`. An earlier version used a `register_methods!()` macro inside every `impl Arch` to forward those methods, which turned out to be better expressed as a trait: `TypedArch` is just `Arch` minus those five methods, paired with a blanket `impl<A: TypedArch> Arch for A`.

Alternatives considered:

- **An attribute macro on `impl Arch`.** Makes the `impl` block compile only because of hidden injected items.
- **Moving those methods from `Arch` to `Arch::Registers`.** Avoids a second trait, but makes hand-written `Arch` impls harder since you could no longer use a plain `&mut [u8]` without implementing another trait.

The main downside is that both traits define `architecture`, so calling it is ambiguous if both traits are imported in the same scope.

### On-demand registers

`OnDemandBlock` and `OnDemandById` fields are zero-sized placeholders since on-demand registers aren't part of the packet buffer. Keeping them as struct fields keeps the entire architecture in one place and lets each field's name and doc comment carry over to the generated enum variant. An earlier design used a separate `#[on_demand(...)]` attribute, which meant conditionally on-demand registers had to be listed twice with inverted conditions. If the two drifted out of sync, registers silently disappeared.

Register groups that are only on-demand for some targets (e.g: the FPU on AArch64) are `MaybeOnDemand` fields. They used to be plain `Option`s, which made it easy to mistake an on-demand extension for a disabled one. An enum with separate variants for the two was even more explicit, but `read_registers` and `write_registers` have nothing to do in either case, and the third variant no longer fit into the niche of `&mut T`. That cost up to 326 bytes (on `riscv32imc`) in targets that access those registers, even when the config is a compile-time constant. In the end, `MaybeOnDemand` is just a wrapper around `Option`, which costs nothing.

`OnDemandBlock` and `OnDemandById` fields never hold anything, so `gdbstub_arch` keeps them private. That way, they don't clutter up the struct that `read_registers` gets.

### Target-selected registers

AArch64 system registers and RISC-V CSRs share the same problem: there are hundreds of them, most CPUs only implement a subset, and vendors add custom ones. `gdbstub_arch` used to ship a table of 800+ AArch64 system registers. It was never going to be complete, and even targets that didn't use it could pay [an extra 12 KB](#with-all-registers) whenever the compiler couldn't prove it unused.

Now the target lists the registers it cares about alongside their names, via an `OnDemandById` field. `gdbstub_arch` only needs to know how to map each ID to a GDB register number, via the `RegisterId` trait. The slice must be `'static` so `AArch64` doesn't need a lifetime parameter (targets that only discover their registers at runtime can use `Vec::leak` once at startup).

### Why proc macros

The initial prototype used `macro_rules!`. It worked, but took ~300 lines of mutually recursive macros, invented its own DSL syntax, and produced rough error messages. Switching to proc macros also let us:

- Default register names and numbers directly from struct fields.
- Merge adjacent fields that differ only in name into a single `Regs` entry, saving ~1 KB on x86-64.
- Validate numbering and names at compile time with targeted spans.

The cost is extra dependencies: `zerocopy` and `zerocopy-derive`, plus `syn`, `quote`, `proc-macro2`, and `unicode-ident`. Since `zerocopy-derive` already pulls in those last four, writing our own proc macros added no extra crates beyond `zerocopy`.

### Why they live in `gdbstub`

The macros originally lived in `gdbstub_arch`, which forced targets with custom architectures to depend on a crate full of unrelated architectures and kept `gdbstub`'s own docs from recommending them (the best we could do was document hand-rolled `Arch` impls and point to another crate for the ergonomic path).

The rest of `gdbstub` remains completely unaware of them: the macros expand to a plain `Arch` implementation and add zero code size unless used. The trade-offs are:

- `gdbstub` itself now carries the dependencies above, raising a clean build from ~1s to ~3s. Targets using `gdbstub_arch` already paid this cost, and targets that don't use either can disable the `macros` feature.
- `zerocopy` becomes part of `gdbstub`'s public API (`u32_le` is a type alias for `zerocopy::U32<LE>`), so a major `zerocopy` bump is a breaking change.

The architecture definitions themselves stay in `gdbstub_arch` for the original reason ([#45](https://github.com/daniel5151/gdbstub/issues/45)): breaking changes to one architecture shouldn't force a breaking release of `gdbstub`.

## Validation

`gdbstub::arch::validate` catches mistakes that can't be prevented by construction, and is run in `gdbstub_arch`'s test suite. Several of its checks came from real debugger bugs:

- **Duplicate register numbers.** Crashes LLDB 18. The old AArch64 system register list had 24 collisions (e.g: `ICC_PMR_EL1` / `ICV_PMR_EL1`).
- **Untyped registers with non-standard sizes.** GDB 15.1 prints a warning, assumes `long` width, and crashes later.
- **On-demand registers numbered below regular registers.** Debuggers infer which registers were omitted from `g` based on packet length. This is also why RISC-V's `priv` is always on-demand: its register number sits after all CSRs.

Declaring on-demand registers without implementing `SingleRegisterAccess` fails with a fatal error as soon as the debugger requests the target description (otherwise LLDB would send oversized `G` packets).

## Code Size

Same setup as [codegen_size_exploration.md](codegen_size_exploration.md#methodology), targeting `thumbv7m`.

### Architecture name only

The closest apples-to-apples comparison: the old descriptions for these architectures omitted register lists, matching [`TargetDescriptionXml::ArchOnly`](#leaving-out-registers).

| Architecture                   | Before | After |        |
| ------------------------------ | ------ | ----- | ------ |
| `Armv4tFpa`                    | 6,878  | 6,962 | +84    |
| `Armv4tFpa`, with `p` / `P`    | 7,373  | 7,711 | +338   |
| `X86_64` (SSE)                 | 8,892  | 7,043 | -1,849 |
| `X86_64` (SSE), with `p` / `P` | 9,449  | 7,710 | -1,739 |

The first row is `example_no_std`. On `riscv32imc` the delta is -418 bytes, and on `x86_64` it's -160 bytes.

The `p` / `P` rows here use a stub that ignores which register was requested - see [below](#using-a-register-enum) for targets that actually dispatch on every register.

### No descriptions at all

Both `use_target_description_xml` and `use_lldb_register_info` disabled:

| Architecture                   | Before | After |        |
| ------------------------------ | ------ | ----- | ------ |
| `Armv4t` / `Armv4tFpa`         | 6,393  | 6,451 | +58    |
| `Armv4t`, with `p` / `P`       | 6,908  | 7,046 | +138   |
| `Riscv32`                      | 6,209  | 6,435 | +226   |
| `X86_64` (SSE)                 | 8,135  | 6,493 | -1,642 |
| `X86_64` (SSE), with `p` / `P` | 8,862  | 7,202 | -1,660 |

`UnavailableRegisters` adds ~900 bytes to `Armv4t` when used.

208 bytes of the `Riscv32` increase come from pulling in another `memclr` variant from the Rust toolchain, which larger binaries likely link anyway.

### With all registers

The default (`TargetDescriptionXml::Full`), with `use_lldb_register_info` still disabled:

| Architecture             | Before | After  |         |
| ------------------------ | ------ | ------ | ------- |
| `Armv4t`                 | 6,878  | 8,257  | +1,379  |
| `Armv4t`, with `p` / `P` | 7,373  | 8,954  | +1,581  |
| `Riscv32`                | 9,096  | 8,117  | -979    |
| `X86_64` (SSE)           | 8,892  | 10,988 | +2,096  |
| `X86_64` (AVX-512)       |        | 11,864 |         |
| `AArch64` (core only)    | 80,139 | 8,930  | -71,209 |
| `AArch64` (core + FPU)   |        | 11,648 |         |

- The old `Armv4t` and `X86_64_SSE` descriptions didn't list registers, so the increase is the cost of including them. See [the first table](#architecture-name-only) for a comparison without register lists.
- The old `AArch64` always included both the FPU and all 800+ system registers.

When the config isn't a compile-time constant, all selectable extensions must remain in the binary:

| Architecture    | Constant | Runtime |
| --------------- | -------- | ------- |
| `Riscv32::BASE` | 8,117    | 9,619   |
| `X86_64::BASE`  | 10,988   | 12,636  |
| `AArch64::BASE` | 8,930    | 12,028  |

Enabling `qRegisterInfo` (the default) adds ~900 bytes to `Armv4t`.

### Using a `Register` enum

Compared against an earlier prototype of the new `Arch` that still used `RegId`. These targets implement `SingleRegisterAccess` across every register, with descriptions disabled:

| Architecture   | `RegId` | `Register` |      |
| -------------- | ------- | ---------- | ---- |
| `Armv4t`       | 6,750   | 6,876      | +126 |
| `Riscv32`      | 6,961   | 6,750      | -211 |
| `X86_64` (SSE) | 9,363   | 8,466      | -897 |

## Debugger Behavior

Verified against GDB 15.1 and LLDB 18, and covered by `gdbstub_e2e/tests/e2e/{arches,registers}.rs`:

- **Unavailable registers:** GDB displays `<unavailable>`, while LLDB has no equivalent concept. See the `UnavailableRegisters` docs for what LLDB displays instead and what both debuggers write back.
- **Bulk register writes:** GDB never sends `G` when `P` is supported, not even when restoring registers after an inferior function call. LLDB uses `P` for individual writes, but falls back to `G` when restoring registers after a function call (unless `QSaveRegisterState` is supported, which `gdbstub` doesn't implement). Verified manually (not covered by an e2e test).
- **Refusing a register write** must return an error rather than an empty reply - an empty reply makes debuggers assume `P` is unsupported and stop using it.
- **Empty `g` replies** leave GDB waiting for another response, so an architecture must have at least one regular register.
- **`qRegisterInfo` cannot have gaps:** LLDB queries register 0, 1, 2, ... until it gets an error. Because ARM jumps from 15 to 25 (`cpsr`), gaps are filled with zero-footprint placeholder entries. Gap filling stops at the last bulk register, so on-demand registers may be omitted on LLDB builds without XML support.
- **LLDB recognizes vectors only by type name** and cannot handle integers wider than 64 bits. `gdbstub` sets `encoding` and `format` explicitly on wide registers (GDB ignores these attributes).
- **LLDB 18 doesn't recognize** `riscv:rv32`, `riscv:rv64`, `mips:isa64`, or `powerpc:common`. The architecture must come from the executable, `HostInfo`, or `target.default-arch`.
- **Target descriptions don't encode endianness.** Debuggers normally get it from the executable.
- **GDB's `info registers` includes on-demand registers**, fetching them one by one regardless of register group. RISC-V is the exception: GDB omits CSRs and `priv` from `info registers` and shows them under `info registers system`.
- **Inferior function calls access on-demand registers too.** Before evaluating something like `print foo()`, GDB saves all registers and restores them afterward. With the old AArch64 table, that meant 872 reads and 872 writes, including MMU control registers. Target-selected registers therefore set `save-restore="no"` (see `Regs::with_save_restore`), which tells GDB to skip them (GDB already does this for RISC-V CSRs). We can't make this the default for all on-demand registers, since AVX registers must still be saved if the called function uses them. (Function calls were verified manually on GDB 17.1, and the e2e tests check GDB's register save/restore groups.)
- **Nonexistent registers:** Without a target description, GDB may query registers it assumes exist (e.g: `fs_base` on x86-64). `gdbstub` replies with `xx` (`<unavailable>`), because returning an error stops `info registers` from printing the remaining registers.
- **Missing or `ArchOnly` target descriptions:** GDB falls back to built-in assumptions (inspectable via `maint print remote-registers` after connecting):
    - Without an executable, GDB's assumptions match the `BASE` preset of most `gdbstub_arch` architectures. GDB also notices when on-demand registers are absent from `g` and fetches them with `p`.
    - 32-bit ARM is the odd one out: GDB expects FPA coprocessor registers in `g` for both `armv4t` and `armv7e-m`, which is why `Armv4tFpa` exists. The one exception is debugging an M-profile binary with _no_ target description at all, where GDB checks the length of `g` and accepts it without FPA registers. (Verified manually on GDB 17.1.)
    - On RISC-V, the executable's floating-point ABI determines whether GDB expects an FPU (per GDB's source).

## Trade-offs

- The packet buffer must fit all non-on-demand registers (see [Packet Buffer](#packet-buffer)).
- `write_registers` can't tell debugger placeholder values apart from real writes, so the target must know which registers are currently unavailable.
- Even minimal targets now have to implement one more method (`Target::arch`).

## Open Questions

- `Target::arch` cannot change mid-session. Targets that switch modes (e.g: AArch32 / AArch64) have to declare the union of both register sets and report inactive registers as unavailable.
- PowerPC, MIPS, and MSP430 have been tested against GDB/LLDB, but not on real hardware. Wasm has only been run through `validate`.
