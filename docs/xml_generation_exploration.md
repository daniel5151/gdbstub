# Exploring On-the-Fly XML Generation for `qXfer`

Several GDB RSP packets boil down to "serve an XML document": memory maps, both library list formats, and target descriptions. Historically, `gdbstub` pushed all of that onto the target, requiring every implementor to format XML manually and slice out whichever `(offset, length)` chunk GDB requested. [#143](https://github.com/daniel5151/gdbstub/issues/143) tracks improving this ergonomics story, building on earlier ideas from [#54](https://github.com/daniel5151/gdbstub/pull/54#issuecomment-846454503) and [#142](https://github.com/daniel5151/gdbstub/pull/142#discussion_r1428249677).

**TL;DR:** Write the full document on each call into a sliding-window writer that retains only the requested byte range and discards everything else.

- `gdbstub` passes an `XmlRequest`, which hands out an `XmlWriter` backed by a fixed window over the packet buffer, enabling zero-allocation XML generation without making targets juggle byte offsets.
- Format-specific builders (`MemoryMapXml`, `LibrariesXml`, `LibrariesSvr4Xml`) sit cleanly on top of `XmlWriter`, while targets with static XML can bypass them via `XmlRequest::raw_document`.
- Compared to `write!` + the old `(offset, length, buf)` API, this saves 2.3-3.1 KB of binary size.
- Targets serving pre-built static XML pay at most ~100 bytes over the old API, regardless of how many `qXfer` extensions they enable.
- When collecting the underlying data is expensive, `XmlCache` caches the rendered document across chunks and queries.
- Generating target description XML (`target.xml`) programmatically doesn't save any space on its own — a stripped static string is just as small. (It has since become worth it for other reasons. See [register_table_exploration.md](register_table_exploration.md).)

## Context: Why This Seemed Tricky at First

GDB reads XML documents via `qXfer` packets carrying an `offset` and `length`. At first glance that protocol looks tailored to pre-materialized buffers, raising two apparent hurdles for on-the-fly generation: skipping bytes before `offset`, and knowing the total document length before transmitting.

Skipping `offset` bytes turns out to be trivial: maintain a running byte counter and ignore writes until the stream reaches the `[offset..offset + length]` window.

Total length isn't a hurdle at all. The `qXfer` wire format never transmits a total length — replies only prefix the chunk with `m` ("more data follows") or `l` ("last chunk"). Since `gdbstub` buffers each chunk into the unused tail of the packet buffer (just as targets did before) before framing and sending the reply, we naturally know once the target returns whether any bytes extended past the window.

As a bonus, this eliminates a wasted round-trip: `l` is allowed to carry payload data, which `gdbstub` never took advantage of before. Previously, `gdbstub` replied with `m<data>` even for the final chunk, forcing GDB to send a second `qXfer` packet just to receive an empty `l`.

## Methodology

- Same build setup as [codegen_size_exploration.md](codegen_size_exploration.md#methodology): `.text` + `.rodata` at `opt-level = "s"` with rustc 1.101.0. Deltas of a few dozen bytes are within noise.
- Because the full configuration uses opaque stub bodies, it can't measure real XML generation code. We added a third benchmark configuration: `example_no_std` with `MemoryMap` and `LibrariesSvr4` enabled, generating from a table of 4 memory regions and 3 libraries hidden behind an opaque barrier. Reported sizes are the median of 3 builds.
- Every prototype was verified to produce byte-for-byte identical output using a mock client fetching chunks of 1, 7, 64, and 4096 bytes.
- **Every benchmark build includes `memcpy`**, even if the prototype itself doesn't call it (see [Takeaways](#account-for-memcpy-in-size-benchmarks)).

## Results

| Prototype                                                  | `thumbv7m` | `riscv32imc` | `x86_64` |
| ---------------------------------------------------------- | ---------- | ------------ | -------- |
| Baseline: `XmlWriter` + format-specific builders on top    | 10,085     | 11,779       | 11,858   |
| [`write!` with the old API](#using-write)                  | +1,967     | +2,201       | +2,879   |
| [`write!` with `XmlWriter`](#using-write)                  | +1,624     | +1,948       | +2,432   |
| [Same builders with the old API](#keeping-the-old-api)     | +26        | -88          | +296     |
| [Callback API](#callbacks-indices-and-slices)              | +206       | +268         | +160     |
| [Index API](#callbacks-indices-and-slices)                 | +332       | +440         | +272     |
| [Slice API](#callbacks-indices-and-slices)                 | +594       | +538         | +416     |
| [Direct streaming without a buffer](#streaming-without-a-buffer) | +148 | -122         | +264     |
| [Inlined byte-at-a-time window writes](#writing-one-byte-at-a-time) | +908      | +1,026       | +992     |
| Static strings (no generation), old API                    | -1,003     | -1,309       | -1,149   |

_(Sizes/deltas in bytes. Measured against an earlier revision of `XmlWriter`; subsequent refinements reduced the baseline further. Against the final version, `write!` with the old API costs +2,295 / +2,585 / +3,079.)_

### Cost for pre-built static documents

Targets serving static XML shouldn't pay a steep tax for an API designed around dynamic generation. Comparing `xml.raw_document(DOCUMENT)` against the old API paired with a panic-free slice-copy helper:

| Enabled `qXfer` extensions            | `thumbv7m` | `riscv32imc` | `x86_64` |
| ------------------------------------- | ---------- | ------------ | -------- |
| None (`Arch::target_description_xml`) | +12        | +26          | +16      |
| `MemoryMap`                           | +32        | +94          | +48      |
| `MemoryMap` + `LibrariesSvr4`         | +50        | +76          | +96      |
| All six `qXfer` extensions            | +36        | -38          | +80      |
| Full config                           | -58        | +44          | -128     |

_(Delta in bytes vs. the old API. Unlike elsewhere in this doc, the `qXfer` extensions in the full configuration serve static documents instead of having opaque stub bodies.)_

The overhead is small and essentially fixed — each additional extension offsets its share by dropping its own copy/offset boilerplate, while gaining `l`-chunk EOF signaling and eliminating offset bugs. See [Avoiding the static-document overhead](#avoiding-the-static-document-overhead) for attempts at getting rid of the rest.

A few implementation details that affected static-document size:

- **Writing the `m` / `l` marker as a single byte:** `write_str(if more { "m" } else { "l" })` picks between two `&str`s at runtime, so LLVM has to keep `write_str`'s loop around. Writing a `u8` instead saves 28-72 bytes in every configuration, including those without any `qXfer` extensions.
- **Copying [one byte at a time](#writing-one-byte-at-a-time) in `Window::write`:** saves another 36-64 bytes as soon as a single `qXfer` extension is enabled.
- **Bypassing `XmlWriter` for `Arch::target_description_xml`:** slicing directly via `Window::slice` saves 60-112 bytes for the common case where no `qXfer` extensions are implemented, at the cost of up to 64 bytes once one or two of them are.
- **Outlining response framing (`ResponseWriter::write_window`):** `#[inline(never)]` saves up to 220 bytes with two extensions, but costs 110-328 bytes with all six enabled. We kept it to bound the worst case: without it, two static documents cost up to 296 bytes over the old API.
- **Outlining `Window::write`:** costs at most 28 bytes with a single static extension, while saving 80-198 bytes with all six, and preventing major bloat when generating XML dynamically (see [Closing tags](#closing-tags)).
- **`str::trim` on `Arch::target_description_xml`:** despite being Unicode-aware, LLVM constant-folds it completely at compile time.

## Designs Explored

### Using `write!`

The most obvious API is implementing `core::fmt::Write` on `XmlWriter` and letting users format XML with `write!`. Unfortunately, `core::fmt` is notoriously heavy on code size (~650 bytes on `thumbv7m` just from a single `{}` formatting a `&str`), and it provides no XML escaping — so `XmlWriter` intentionally does _not_ implement `fmt::Write`.

### Keeping the old API

Typed XML builders (`MemoryMapXml`, etc...) could have been introduced as standalone helpers used inside the existing `(offset, length, buf)` trait methods. Binary size was roughly neutral, but keeping the old signatures preserves boilerplate and common bugs (even `gdbstub`'s own `armv4t` example had a `copy_range_to_buf` helper that panicked on oversized `length` values) and prevents sending `l` on the final chunk since the stub wouldn't know if trailing bytes existed.

### Callbacks, indices, and slices

Instead of handing targets a writer, `gdbstub` could pull structured data from the target and render XML internally:

```rust
// Callback
fn memory_map(&self, region: &mut dyn FnMut(MemoryRegion)) -> TargetResult<(), Self>;
// Index
fn memory_region(&self, index: usize) -> Option<MemoryRegion>;
// Slice
fn memory_map(&self, regions: &mut dyn FnMut(&[MemoryRegion])) -> TargetResult<(), Self>;
```

While these hide XML completely, all three produced larger binaries than `XmlWriter` (and the slice variant forces the target to materialize a contiguous slice in `gdbstub`'s exact struct layout). More importantly, they box out flexibility:

- Targets with static XML strings or custom/non-standard attributes have no escape hatch.
- Formats with document-level metadata (like SVR4's top-level `main-lm` attribute) need extra trait methods or awkward signatures.

`XmlWriter` keeps all four XML extensions uniform with minimal ceremony (`MemoryMapXml::new(xml.without_cache())`).

### Streaming without a buffer

`XmlWriter` could theoretically stream bytes in the `[offset..offset + length]` window straight to `Connection::write` without using the packet buffer at all. Code size was mixed across architectures, but two protocol constraints rule it out:

1. **Error handling:** if a target fails partway through generating a library list, half the packet is already on the wire — too late to send an `E..` error reply.
2. **Final-chunk signaling:** `m` vs. `l` must be written before the first payload byte, reintroducing the extra trailing `qXfer` round-trip.

### Writing one byte at a time

An early `Window::write` implementation looped byte-by-byte to check window bounds. It was dead simple, but LLVM inlined the loop into many `raw()` call sites, inflating binaries by ~1 KB. At the time, slicing out the overlapping part and copying it in one pass fixed it.

That stopped being necessary once `Window::write` was marked `#[inline(never)]` for [other reasons](#closing-tags). With only a single copy in the binary, a plain loop is _smaller_ than working out which part of the data overlaps the window: it saves 36-64 bytes for static and generated documents alike, and is what we ended up landing.

The tradeoff is speed, as the loop also has to walk over all bytes outside of the window. On a desktop CPU, one pass over a generated 200-region memory map went from 8.5 µs to 9.5 µs, while serving an entire 12 KB static document in three chunks went from ~4 µs to ~17 µs. Either is negligible next to the round-trip that each chunk requires.

### Closing tags

The typed builders (`MemoryMapXml`, `LibrariesXml`, `LibrariesSvr4Xml`) require an explicit `.finish()` call to emit their closing XML tag.

Earlier prototypes emitted the closing tag in `Drop` (a-la `ConsoleOutput`). While convenient, `Drop` delays closing the tag until scope exit — forcing ugly explicit `drop(map)` calls before `CachedXmlWriter::finish()` whenever caching is used.

Making builder methods take `self` by value (matching `StopReasonReporter`) lets us attach `#[must_use]` so dropping an unfinished builder warns at compile time. It won't catch every pattern (e.g: mutating a `let mut` binding in a loop), though forgetting `.finish()` fails loudly at runtime (`no element found` in GDB).

Unexpectedly, dropping `Drop` also shifted LLVM's inlining behavior: without a destructor taking `&mut self`, LLVM no longer kept local `XmlWriter` state in memory and inlined every `Window::write` call inside cached builders, adding 1.5 KB (`thumbv7m`) to 2 KB (`x86_64`). Marking `Window::write` as `#[inline(never)]` eliminated that regression completely.

### Avoiding the static-document overhead

A static document gets copied into the packet buffer by `Window::write`, only to be read back out when sending the reply. Avoiding that detour seems like an obvious way to get rid of the remaining overhead, but none of the prototypes came out ahead across the board:

| Prototype                          | One static document    | Two static documents   | All six static           | Two generated documents |
| ---------------------------------- | ---------------------- | ---------------------- | ------------------------ | ----------------------- |
| Borrow, tracked using an `Option`  | +10 / +168 / +152      | +54 / +42 / +72        | -100 / +74 / +120        | +36 / +62 / +64         |
| Borrow, using a shared reply slot  | -42 / +16 / +72        | +54 / +150 / -8        | -190 / +98 / +120        | +222 / +354 / +208      |
| Same, plus a shared `match` arm    | -42 / +16 / +72        | +6 / -120 / -96        | -4 / +168 / +200         | +184 / +132 / +160      |
| Reply directly from `raw_document` | +42 / -14 / +20        | +190 / +250 / +20      | +20 / +132 / +228        | +196 / +310 / +16       |
| Shared handler function            | +778 / +1,216 / +2,248 | +956 / +2,064 / +2,056 | +1,256 / +2,082 / +2,328 | +956 / +2,068 / +2,056  |
| Shared `match` arm                 | +0 / +0 / +0           | +26 / -108 / +0        | -284 / -26 / -96         | +26 / -108 / +0         |

_(Delta in bytes vs. the final version: `thumbv7m` / `riscv32imc` / `x86_64`. These prototypes were only built to compare sizes, and the two using a reply slot don't support caching.)_

- **Borrowing the document:** `raw_document` can hold on to a `&'a [u8]` instead of copying it. With an `Option`, the code for both kinds of replies (borrowed and buffered) stays in the binary, even if a target only ever uses one of them. Having builders store their finished output in the same slot avoids that branch, but shifts the cost onto targets that generate their documents. It would also need `&'a mut self` in the trait methods to support documents owned by the target.
- **Replying directly from `raw_document`:** if `XmlRequest` holds a `&mut dyn` reference to the `ResponseWriter`, there's nothing left to do once the handler returns. It still ended up larger in nearly every configuration. A target returning an error _after_ having written its document would also end up sending a corrupt reply.
- **Sharing the handler as a function:** all XML handlers do the same thing, so they could share a single function that accepts a function pointer. The shared function itself is tiny (98 bytes on `thumbv7m`), but it returns `Result<HandlerStatus, InternalError>` through memory, which also gets in the way of optimizing the results of all _other_ handlers.
- **Sharing the handler as a `match` arm:** handling all XML commands in one arm of `handle_command` keeps everything inlined. This one is promising, but it's a mixed bag: it saves up to 284 bytes with all six extensions enabled, but costs 204 bytes on `thumbv7m` in the full configuration (-20 on `riscv32imc`, -32 on `x86_64`).

## Caching Documents (`XmlCache`)

Re-rendering an XML document per chunk sounds expensive, though in practice formatting is very fast: rendering a 200-region memory map (~12 KB, 3 packets) takes ~10 µs per packet on a desktop CPU.

The real cost is _collecting_ the underlying data (e.g: walking a guest process's `link_map` chain in memory) and ensuring snapshot consistency across chunks. `XmlCache` addresses both by storing the rendered document in caller-owned storage (`[u8; N]`, `&mut [u8]`, `Vec<u8>`, or custom `XmlStorage`):

```rust
let Some(mut xml) = xml.with_cache(&mut self.libraries_xml)? else {
    return Ok(()); // cache hit
};
LibrariesSvr4Xml::new(&mut xml, None).library(/* ... */).finish();
xml.finish();

// whenever a library is loaded or unloaded
self.libraries_xml.invalidate();
```

Key design choices behind `XmlCache`:

- **Regeneration timing:** `with_cache` only regenerates after invalidation when the debugger requests offset `0` (start of document). Both GDB and LLDB read `qXfer` documents sequentially from offset 0, so mid-transfer invalidation lets the active read finish cleanly from the old snapshot instead of splicing two documents together.
- **Targets without change notifications:** targets that can't track mutations can call `cache.invalidate()` right before `with_cache` (either unconditionally to regenerate once per full debugger query, or gated on a cheap version/generation check). No extra API is needed.
- **Explicit `CachedXmlWriter::finish()`:** if a target fails with `?` partway through collecting data (e.g: reading guest memory), `finish()` is never reached and the partial output is discarded rather than cached.
- **Explicit `without_cache()` vs. `with_cache()`:** forcing the caller to choose on `XmlRequest` makes the tradeoff visible upfront (consistency requirement without a cache vs. memory + invalidation with one), instead of silently defaulting to one.
- **Returning `Option<CachedXmlWriter>`:** returning `None` on cache hit avoids executing data-collection code unless regeneration is actually needed.
- **Surfacing `XmlCacheTooSmall` as an error:** silently falling back to uncached streaming on fixed-buffer overflow would waste RAM on an unused buffer with no diagnostic. Failing fast with the required byte count catches undersized buffers during testing (and growable `Vec<u8>` avoids the issue altogether).
- **Propagating cache errors via `?` on the target side:** handling overflow inside `ResponseWriter` or every `qXfer` handler would penalize targets that don't use caching at all (up to ~290 bytes). Returning `Result<_, S::Error>` keeps zero-overhead for non-caching targets; targets using a fixed-size cache pay ~240 bytes (mostly the error message).
- **Uniform `?` for `Vec<u8>` (`Infallible`):** `Vec<u8>` sets `XmlStorage::Error = Infallible`, which converts into `TargetError` via `?` with no `Target::Error` bound needed. Splitting into separate fallible/infallible methods would bloat the API for very little benefit.
- **Discovering document length for `Vec<u8>`:** `Window` tracks total written bytes even when the initial buffer is too small, so by the second chunk `XmlCache<Vec<u8>>` knows the exact final size to reserve.

In practice, how often caching pays off depends on the extension (tested on GDB 15.1):

- **Libraries (`Libraries` / `LibrariesSvr4`):** re-queried on every `info sharedlibrary` and every `Library` stop event.
- **Memory map (`MemoryMap`):** queried once on connect and never again (`stepi`, `continue`, and `mem auto` do not re-fetch it), so invalidating a cached memory map won't trigger a refresh in GDB.

### Caching API prototypes compared

Measured on `example_no_std` generating both a memory map and a library list:

| Prototype                                           | `thumbv7m`    | `riscv32imc` | `x86_64`      |
| --------------------------------------------------- | ------------- | ------------ | ------------- |
| Closure: `cache.write(xml, \|xml\| ...)`            | +0 / +252     | +0 / +256    | +0 / +272     |
| `with_cache` teeing writes inside `XmlWriter`       | +542 / +1,220 | +612 / +836  | +816 / +1,712 |
| `with_cache` returning dedicated `CachedXmlWriter`  | +0 / +468     | +0 / +444    | +0 / +592     |
| Same, plus `XmlCacheTooSmall` error reporting       | +0 / +709     | +0 / +675    | +0 / +825     |

_(Delta in bytes vs. no caching support: uncached target / cached target. The first two rows predate `invalidate()`, which adds ~50 bytes.)_

The closure API was smallest and avoided a separate `finish()` call (returning `Result` from the closure instead), at the cost of extra nesting. Teeing writes inside `XmlWriter` made `Vec` growth simpler, but forced every write to check whether a cache was active — taxing uncached targets by 540-815 bytes.

Returning a dedicated `CachedXmlWriter` keeps `XmlWriter` completely unaware of caching: it writes directly into the cache buffer and copies the requested slice into the packet window on `finish()`, costing 0 bytes for targets that don't use caching.

## `ExecFile` and `Auxv`

Neither `ExecFile` nor `Auxv` uses XML, but both are `qXfer` packets that shared the old `(offset, length, buf)` API. Factoring the sliding-window logic out into `util::window::Window` lets `ExecFileWriter` and `AuxvWriter` reuse the exact same machinery as thin wrappers.

Note that `AuxvWriter::entry` takes two `[u8; N]` byte arrays rather than `Arch::Usize`, because auxiliary vector entry width depends on the guest ABI (not solely on the CPU architecture).

## Undocumented GDB Quirks Encountered

- **`lmid` is mandatory in practice:** GDB's DTD marks `lmid` as optional on `<library>`, but GDB 15.1 silently rejects the entire SVR4 library list if any entry omits it. `LibrarySvr4::lmid` is therefore a required `u64` rather than `Option<u64>`.
- **Empty `<library>` entries fail:** in the generic `<library-list>` format, a `<library>` with zero `<segment>`/`<section>` children is rejected by GDB. `LibrariesXml` documents this requirement rather than checking at runtime.
- **Memory region `length` must be `u64`:** a single region covering the entire 32-bit address space has length `0x1_0000_0000` (4 GiB), which overflows `u32`.

## Target Description XML (`target.xml`)

> _Update:_ `target.xml` is now generated from the same table that everything else about registers is derived from. See [register_table_exploration.md](register_table_exploration.md). The rest of this section describes how things looked before that.

Because LLDB requires every register to be listed explicitly ([#148](https://github.com/daniel5151/gdbstub/issues/148)), target descriptions can grow fairly large (e.g: `rv32i.xml` is ~2 KB). We tested generating `target.xml` from a register table using a prototype `TargetXml` builder (`feature` + `register` methods):

| Approach                              | `thumbv7m` | `riscv32imc` | `x86_64` |
| ------------------------------------- | ---------- | ------------ | -------- |
| `rv32i.xml` as a formatted string     | 9,810      | 10,756       | 11,190   |
| Same, stripped of comments/whitespace | -591       | -595         | -591     |
| `TargetXml` looping over a table      | -630       | -308         | -287     |
| `TargetXml` with per-register calls   | +104       | +402         | +1,081   |

_(Total/delta in bytes.)_

At best, a builder only ties a minified static string — while falling far short of full `target.xml` expressiveness (custom vector/union/flag types, XInclude, etc...). Targets that genuinely need dynamic target descriptions can build them and pass them via `XmlRequest::raw_document`.

### Uppercase register names in LLDB

LLDB fails to recognize the program counter if a target description names it `PC` instead of `pc` ([#155](https://github.com/daniel5151/gdbstub/issues/155)). Automatically lowercasing names or warning inside `gdbstub` would be wrong, since uppercase register names are valid (e.g: AArch64 system registers). Instead, adding `generic="pc"` (e.g: `<reg name="PC" generic="pc" .../>`) tells LLDB 18 the register's role while GDB ignores the attribute (exposed via `Regs::with_role`).

## Takeaways

#### Account for `memcpy` in size benchmarks

Early on, unbuffered streaming appeared to save >500 bytes on `thumbv7m` — purely because it happened to be the only prototype that didn't pull `memcpy` (694 bytes) into `example_no_std`. Almost every real firmware binary already links `memcpy`, so once we ensured every build linked `memcpy`, that apparent 500-byte win flipped to a 148-byte regression.

#### Rejected ideas are worth revisiting

Writing one byte at a time went from the worst `Window::write` implementation to the best one because of an `#[inline(never)]` that was added for unrelated reasons. A benchmark only says something about the code that surrounded it at the time.

#### Not everything repetitive is worth generating

Memory maps and library lists vary dynamically per target, so typed builders pull real weight. CPU register layouts are static — shipping minified `target.xml` strings is simpler and just as compact.

## Open Questions

- GDB supports an "augmented" form of `qXfer:libraries-svr4:read` that lets the client query slices of large library lists by address. We haven't explored implementing it yet.
