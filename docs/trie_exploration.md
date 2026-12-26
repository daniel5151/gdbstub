# Exploring Tries for Packet Matching

For many, _many_ years - there was a comment in `Command::from_packet` (in [`src/protocol/commands.rs`](../src/protocol/commands.rs)) that said `// TODO?: use tries for more efficient longest prefix matching`.

On a whim, I decided to burn some Opus 5.6 xhigh tokens and see whether that comment had any ground.

TL;DR: nahh, not really

- Using a Trie (in various flavors) results in faster packet dispatch, but at a const of increased binary size
- Packet dispatch overhead pales in comparison relative to the overhead of actually receiving a packet over the wire / executing a particular packet handler.

The rest of the doc is a snapshot of the various approaches we played around with, with some notes about what worked, what didn't work, etc...

## Context: How the code currently works

After macro expansion, matching looks ~roughly like this:

```rust
if target.support_base().is_some() {
    if buf.strip_prefix(b"?") {
        let cmd = question_mark::QuestionMark::from_packet(buf)?;
        return Some(Command::Base(ext::Base::QuestionMark(cmd)));
    }
    if buf.strip_prefix(b"D") { /* ... */ }
    // ...
}

if target.support_extended_mode().is_some() {
    // ...
    if buf.strip_prefix(b"qCRC") { /* ... */ } // has to come before `qC`!
    if buf.strip_prefix(b"qC") { /* ... */ }
    // ...
}

// ...and so on, until one final fallback:

Some(Command::Unknown(buf.into_body()))
```

There are 78 packet names across 26 groups. 17 are a single character, and the remaining 61 average around 11 bytes.

Two things about the current setup shape every alternative:

1. Because the `support_*` methods are `#[inline(always)]` and usually return a constant `None`, the compiler drops unused groups completely: parsers, handlers, and the name strings themselves.
2. Each check is already pretty small. Single-letter names compile to a load, a compare, and a branch. On `thumbv7m`, a longer name compiles to 22 bytes of code plus the string bytes:

    ```asm
    movw  r0, #249        ; address of "qsThreadInfo"
    mov   r1, r4          ; packet body
    movt  r0, #1
    movs  r2, #12         ; length
    bl    memcmp
    cmp   r0, #0
    beq.w <parse qsThreadInfo>
    ```

    So a replacement only wins if it beats 22 bytes per name, and it can only earn that back on packets the target actually enables.

## Methodology

- Size is `.text` + `.rodata` for `example_no_std`, compiled for `thumbv7m-none-eabi` at `opt-level = "s"` with rustc 1.101.0, in two configurations:
    - Minimal: `example_no_std` unmodified.
    - Full: the same target with every packet group enabled except `x_lowcase_packet` (off by default), giving 77 of the 78 names. The extra methods use opaque stub bodies.
- Because almost everything gets inlined into one function, unrelated layout changes shift code size a bit. Reported sizes are the median of 6 builds, 5 of which reorder some enum variants. On the baseline code, that alone shifts the minimal build by up to 62 bytes and the full build by up to 8 bytes.
- Timing was measured on the full configuration at `opt-level = "s"` on a desktop CPU (Ryzen 5 5600X). It includes copying the packet into a buffer, matching, and parsing arguments, but not executing the handler. "Slowest" is the worst of 9 sample packets (not necessarily the same packet across designs).
- Correctness was checked against 2,137 inputs: every prefix of every packet name, names with various suffixes appended, and a list of other packets sent by GDB and LLDB. Every design matched the linear scan's output.

## Results

| Design                                               | Minimal | Full     | `g`   | Unknown packet | Slowest |
| ---------------------------------------------------- | ------- | -------- | ----- | -------------- | ------- |
| **Linear scan (status quo)**                         | 8,486 B | 39,739 B | 17 ns | 292 ns         | 316 ns  |
| [Trie as code](#trie-as-code)                        | +75 B   | +654 B   | 7 ns  | 7 ns           | 23 ns   |
| [Trie as data](#trie-as-data)                        | +790 B  | -752 B   | 16 ns | 53 ns          | 127 ns  |
| [Flat table](#flat-table)                            | +801 B  | -740 B   | 15 ns | 198 ns         | 225 ns  |
| [Flat table per group](#flat-table-per-group)        | +255 B  | -86 B    | 14 ns | 241 ns         | 269 ns  |
| [First-byte check](#tweaks-to-the-linear-scan)       | +12 B   | +1,316 B | 11 ns | 83 ns          | 140 ns  |
| [Out-of-line comparison](#tweaks-to-the-linear-scan) | +118 B  | +12 B    | 16 ns | 290 ns         | 314 ns  |

<details>
<summary>Size differences on other architectures</summary>

Single build per entry, so small deltas are likely within noise.

| Design                 | `riscv32imc` minimal | `riscv32imc` full | `x86_64` minimal | `x86_64` full |
| ---------------------- | -------------------- | ----------------- | ---------------- | ------------- |
| **Linear scan**        | 10,094 B             | 44,833 B          | 11,018 B         | 57,580 B      |
| Trie as code           | +401 B               | +1,354 B          | -349 B           | +1,184 B      |
| Trie as data           | +914 B               | -836 B            | +901 B           | -624 B        |
| Flat table             | +903 B               | -846 B            | +900 B           | -640 B        |
| Flat table per group   | +303 B               | -70 B             | +434 B           | +248 B        |
| First-byte check       | +176 B               | +1,976 B          | +144 B           | +2,048 B      |
| Out-of-line comparison | +408 B               | +8 B              | +277 B           | +0 B          |

</details>

## The designs

### Trie as code

Each trie node becomes a `match` on the next byte, comparing unbranched byte runs in a single step. Matching produces a numeric ID, and a second `match` dispatches to the parser.

```rust
let s_extended_mode = target.support_extended_mode().is_some();
let s_tracepoints = target.support_tracepoints().is_some();
// ...

let id: u8 = 'm: {
    let r = buf.body();
    match r.split_first() {
        Some((b'q', r)) => match r.split_first() {
            Some((b'C', r)) => {
                if r.starts_with(b"RC") {
                    if s_extended_mode { break 'm 24; } // qCRC
                }
                if s_extended_mode { break 'm 25; } // qC
            }
            // ...
        },
        // ...
    }
    255
};

match id {
    // ...
    25 if s_extended_mode => {
        buf.advance("qC".len());
        let cmd = _qC::qC::from_packet(buf)?;
        return Some(Command::ExtendedMode(ext::ExtendedMode::qC(cmd)));
    }
    // ...
}
```

This is by far the fastest option, table ordering no longer matters, and unused packets still get optimized away since the `support_*` checks remain ordinary control flow.

The downside is code size: with everything enabled, all those small `match` branches take up more space than the `memcmp` calls they replace. The only case where it shrank was the minimal `x86_64` build. It also can't be generated by the existing `commands!` macro, because `macro_rules!` can't split string literals; doing this for real would require a proc macro or checked-in generated code.

### Trie as data

Here the trie is packed into a flat byte slice in `.rodata` with a small walker function (no pointers or allocations, and 2 bytes of overhead per edge):

```text
edge := len  label[len]  id           # (leaf, if the top bit of `len` is set)
      | len  label[len]  skip  node   # (otherwise. `skip` is the size of `node`)
node := edge* 0x00                    # (nothing else matches)
      | edge* 0x80 id                 # (a name ends here: an empty label always matches)

# with an extra bit of hard-coded data to handle ambiguous prefixes
{ qC, qCRC, QTDP, QTDPsrc } =>
    02 "qC" 06
        82 "RC" <qCRC>
        80 <qC>
    04 "QTDP" 07
        83 "src" <QTDPsrc>
        80 <QTDP>
    00
```

```rust
#[inline(never)]
fn walk(&self, t: &[u8]) -> u8 {
    let (mut b, mut i) = (self.body(), 0);
    while let Some(&h) = t.get(i) {
        let n = (h & 0x7f) as usize;
        let (Some(label), Some(&v)) = (t.get(i + 1..i + 1 + n), t.get(i + 1 + n)) else { break };
        if h == 0 { break }
        i += n + 2;
        if let Some(rest) = b.strip_prefix(label) {
            if h & 0x80 != 0 { return v } // leaf: `v` is an ID
            b = rest;                     // descend: the child node comes next
        } else if h & 0x80 == 0 {
            i += v as usize;              // skip over the child node
        }
    }
    255
}
```

The returned ID feeds into the same `match id { ... }` as above.

On a full-featured target this gives the smallest binary, though it still includes every packet name in `.rodata` regardless of what the target supports (see [Why tries don't pay off here](#why-tries-dont-pay-off-here)). The encoding also gets awkward in practice: everything under `q` totals 313 bytes, which overflows a 1-byte `skip` offset, so the prototype had to hoist `qC`, `qT`, `qX`, and friends up as separate root edges.

### Flat table

Same idea as above, minus the trie. Names are stored back to back with a length prefix, and a loop scans through them linearly:

```rust
#[inline(never)]
fn scan(&self, mut t: &[u8]) -> u8 {
    let mut id = 0;
    while let Some((&n, rest)) = t.split_first() {
        let Some((name, rest)) = rest.split_at_checked(n as usize) else { break };
        if self.body().starts_with(name) { return id }
        t = rest;
        id += 1;
    }
    255
}

match buf.scan(b"\x01?\x01D\x01g\x01G" /* ... */) { /* ... */ }
```

This is still a linear scan, just data-driven instead of unrolled into code. It was mainly included to check how much of the trie's size reduction actually came from sharing prefixes. On the full `thumbv7m` build, the difference is 12 bytes.

### Flat table per group

To let unused groups drop out again, each group can hold its own tiny table that's only referenced inside the `support_*` branch:

```rust
if target.support_resume().is_some() {
    match buf.scan(b"\x01c\x01s\x05vCont") {
        0 => { /* c */ }
        1 => { /* s */ }
        2 => { /* vCont */ }
        _ => {}
    }
}
```

Unused names disappear as expected, but most groups only contain one or two packets. Once you pay for a call and a `match` per group, almost all of the savings are gone, and minimal targets still come out bigger than the baseline.

### Tweaks to the linear scan

Two smaller changes that don't introduce a table:

```rust
// First-byte check: hoping the optimizer merges the repeated checks into a switch.
if buf.body().first() == Some(&const { $name.as_bytes()[0] })
    && buf.strip_prefix($name.as_bytes())
{ /* ... */ }

// Out-of-line comparison: share the code that compares longer names
#[inline(always)]
fn strip_name(&mut self, name: &'static [u8]) -> bool {
    if name.len() == 1 { self.strip_prefix(name) } else { self.strip_name_slow(name) }
}
#[inline(never)]
fn strip_name_slow(&mut self, name: &[u8]) -> bool { self.strip_prefix(name) }
```

Checking the first byte first speeds matching up by ~1.5-5x depending on the packet, at a cost of 1.3 KB on the full build. Outlining the comparison doesn't improve anything meaningful.

## Conclusions

#### Prefix sharing barely saves anything.

Concatenating all the names takes 665 bytes. Merging common prefixes brings the raw text down to 466 bytes, but adding the trie structure pushes the blob back up to 695 bytes, versus 744 bytes for the flat table. On full targets, both table designs save space by getting rid of the 22 bytes of `memcmp` setup per name, not because of the trie.

#### A shared table also can't filter out unsupported packets.

Doing that would mean building the table at compile time based on the target's enabled extensions, but the `support_*` methods take `&mut self` and aren't callable in a `const` context. Changing that would require reworking how `Target` declares extensions. Until then, minimal targets (usually the ones where flash size actually matters) end up paying for all 78 names.

#### Matching isn't close to a bottleneck.

On a desktop CPU, the slowest packet took ~0.3 µs. We didn't measure this on a microcontroller, where it will be much slower, but serial links are much slower too: at 115,200 baud, a UART takes ~87 µs per byte, and packets are sent one at a time with the client waiting for a reply to each.

> _Note:_ if matching time ever does matter, checking `z` and `Z` before the table is the easiest place to look. GDB sends them frequently, and right now they're checked last, which is why `Z0` takes 243 ns while `g` takes 17 ns.
