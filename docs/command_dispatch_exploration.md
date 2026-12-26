# Exploring Command Dispatch Without a `Command` Enum

Every packet that `gdbstub` receives gets matched on twice: once by `Command::from_packet` (in [`src/protocol/commands.rs`](../src/protocol/commands.rs)), which turns it into a `Command`, and then again by `GdbStubImpl::handle_command` (in [`src/stub/core_impl.rs`](../src/stub/core_impl.rs)), which turns that `Command` into a call to a handler.

That seems wasteful. If we already know that we're looking at a `g` packet, why not call the code that handles `g` right then and there?

TL;DR: getting rid of the second match is a great idea. Getting rid of the enum is not.

- LLVM is perfectly capable of optimizing out `Command` by itself, as long as there's nothing in between parsing a packet and handling it. There used to be: sending the `+`. Acknowledging packets _before_ parsing them makes small stubs 7-9% smaller.
- Removing `Command` by hand never came close to that on small stubs, and usually made them larger than they were to begin with.
- While looking into this, we came across a single closure that was wasting 11 KB on targets that support tracepoints.

The rest of the doc is a snapshot of the various approaches we played around with, with some notes about what worked, what didn't work, etc...

_Note:_ this is all about what happens _after_ a packet's name has been matched. See [trie_exploration.md](trie_exploration.md) for the matching itself.

## Context: How the code used to work

Leaving out error handling, receiving a packet looked ~roughly like this:

```rust
// in `Packet::from_buf`
let command = Command::from_packet(target, PacketBuf::new(buf)?)?;

// in `GdbStubImpl::handle_packet`
conn.write(b'+')?;
conn.flush()?;
let mut res = ResponseWriter::new(conn, target.use_rle());
match command {
    Command::Base(cmd) => self.handle_base(&mut res, target, cmd),
    Command::Resume(cmd) => self.handle_stop_resume(&mut res, target, cmd),
    // ...
}

// in `GdbStubImpl::handle_base`
match cmd {
    Base::g(_) => { /* ... */ }
    Base::m(cmd) => { /* ... */ }
    // ...
}
```

All of the code that parses packets had to end up at the `conn.write(b'+')`, so it had to leave behind a note about which packet it was. On `thumbv7m`, reading that note took not just one, but two jump tables:

```asm
tbh   [pc, r3, lsl #1]    ; which group is it? (28 entries)
; ...
tbh   [pc, r5, lsl #1]    ; which packet of `base` is it? (14 entries)
```

## Methodology

- Size is `.text` + `.rodata` for `example_no_std` at `opt-level = "s"` with rustc 1.101.0, in three configurations:
    - Minimal: `example_no_std` unmodified.
    - Two callers: the same, but it also passes incoming data to the stub while the target is running. `example_no_std` only does so while the target is stopped, unlike any real stub. This matters, as LLVM treats functions with a single caller differently.
    - Full: the same as "two callers", with every packet group enabled except `x_lowcase_packet`. The extra methods use opaque stub bodies.
- Reported sizes are the median of 6 builds, 5 of which reorder the variants of some unrelated enums. On the baseline code, that alone shifts the minimal `thumbv7m` build by up to 280 bytes. (The enums aren't the same ones as in trie_exploration.md, hence the slightly different baseline.)
- All numbers include the fix for [the closure mentioned above](#bonus-the-11-kb-closure), as it would otherwise drown out everything else in the full configuration.
- Correctness was checked by replaying 3,511 inputs in a few different states of the stub, and comparing what got sent, which methods of the target got called, and how it ended. The three variations of "ack, then parse" were only measured, not replayed.

We didn't measure speed.

## Results

On `thumbv7m`, relative to the status quo:

| Design                                                               | Minimal    | Two callers | Full      |
| -------------------------------------------------------------------- | ---------- | ----------- | --------- |
| Parse, ack, dispatch (the old status quo)                            | 8,431 B    | 9,602 B     | 37,957 B  |
| [Parse in `handle_packet`](#ack-then-parse)                          | -5 B       | -59 B       | -3 B      |
| **[Ack, then parse](#ack-then-parse)** (what we ended up with)       | **-653 B** | **-685 B**  | **+1 B**  |
| [↳ with `ResponseWriter::new` after parsing](#ack-then-parse)        | -438 B     | -481 B      | +1 B      |
| [↳ with a forcibly inlined parser](#forcing-llvm-to-inline)          | +34 B      | -353 B      | +1,706 B  |
| [↳ with forcibly inlined handlers as well](#forcing-llvm-to-inline)  | +3,027 B   | +2,526 B    | +10,843 B |
| [No `Command`, handlers per group](#no-command-handlers-per-group)   | +845 B     | +373 B      | +964 B    |
| [↳ forcibly inlined](#no-command-handlers-per-group)                 | +954 B     | +469 B      | -388 B    |
| [No `Command`, handlers per packet](#no-command-handlers-per-packet) | +854 B     | +349 B      | +2,419 B  |
| [↳ forcibly inlined](#no-command-handlers-per-packet)                | +728 B     | +441 B      | -1,717 B  |

<details>
<summary>Size differences on other architectures</summary>

| Design                                     | `riscv32imc` minimal | `riscv32imc` two callers | `riscv32imc` full | `x86_64` minimal | `x86_64` two callers | `x86_64` full |
| ------------------------------------------ | -------------------- | ------------------------ | ----------------- | ---------------- | -------------------- | ------------- |
| Parse, ack, dispatch                       | 10,094 B             | 11,159 B                 | 43,377 B          | 11,018 B         | 12,594 B             | 50,628 B      |
| Parse in `handle_packet`                   | +22 B                | -373 B                   | -76 B             | -16 B            | -80 B                | -64 B         |
| **Ack, then parse**                        | **-926 B**           | **-1,011 B**             | **-82 B**         | **-992 B**       | **-904 B**           | **-64 B**     |
| ↳ with `ResponseWriter::new` after parsing | -698 B               | -922 B                   | -76 B             | -584 B           | -632 B               | -48 B         |
| ↳ with a forcibly inlined parser           | +249 B               | -192 B                   | +1,674 B          | +1,568 B         | +416 B               | +3,784 B      |
| ↳ with forcibly inlined handlers as well   | +3,072 B             | +2,527 B                 | +11,751 B         | +904 B           | +5,085 B             | +21,238 B     |
| No `Command`, handlers per group           | +270 B               | +28 B                    | +2,020 B          | +504 B           | +120 B               | +2,024 B      |
| ↳ forcibly inlined                         | +757 B               | +770 B                   | +87 B             | +672 B           | +592 B               | -896 B        |
| No `Command`, handlers per packet          | +459 B               | +297 B                   | +5,808 B          | +104 B           | -384 B               | +2,992 B      |
| ↳ forcibly inlined                         | +927 B               | +664 B                   | -1,819 B          | +568 B           | +40 B                | -2,856 B      |

</details>

## The designs

### Ack, then parse

The least exciting one: keep everything as it is, but do it in a different order.

```rust
conn.write(b'+')?;
conn.flush()?;
let mut res = ResponseWriter::new(conn, target.use_rle());
let command = Command::from_packet(target, buf)?;
self.handle_command(&mut res, target, command)
```

Now that `handle_command` comes right after `from_packet`, LLVM notices that whatever constructs a `Command::Base(Base::g(..))` is always going to end up in the same place, and jumps there directly. Neither the enum nor the jump tables make it into the minimal build.

It really does have to be _right_ after. Creating the `ResponseWriter` in between the two already gives up a good chunk of the savings (a third of them, for the minimal `thumbv7m` build). On the other hand, moving the parsing into `handle_packet` without also moving the ack doesn't do much.

There are two downsides:

- A packet with a valid checksum but a malformed body now gets a `+` before the stub bails out with an error. This should be fine: all that a `+` says is that the packet made it across in one piece.
- It doesn't do anything for the full configuration. The parser and `handle_command` are ~9 KB each at that point, and LLVM won't inline either of them, so there has to be an actual `Command` to pass from one to the other. We didn't look into how many extensions it takes to get there.

### Forcing LLVM to inline

If the full configuration doesn't benefit because of a lack of inlining, how about we insist?

```rust
#[inline(always)]
pub fn from_packet(/* ... */) -> Option<Command<'a>> { /* ... */ }

#[inline(always)]
fn handle_command(/* ... */) -> Result<HandlerStatus, /* ... */> { /* ... */ }
```

Both of these only have a single caller, so there shouldn't be any duplicated code. Nevertheless, everything got larger than without the attributes, including the full configuration that this was supposed to help. Doing the same to all of the `handle_<group>` methods made it even worse in most cases.

### No `Command`, handlers per group

The macro that generates `from_packet` can just as well call the handlers by itself:

```rust
if target.support_base().is_some() {
    if buf.strip_prefix(b"g") {
        let cmd = _g::g::from_packet(buf)?;
        return self.handle_base(res, target, ext::Base::g(cmd));
    }
    if buf.strip_prefix(b"m") {
        let cmd = _m::m::from_packet(buf)?;
        return self.handle_base(res, target, ext::Base::m(cmd));
    }
    // ...
}
```

This got rid of `Command`, but not of `ext::Base`. To make matters worse, `handle_base` went from having one caller to having 14 of them, so it no longer got inlined. That means that there has to be an actual `ext::Base` on the stack, which `handle_base` then has to match on. In the minimal build, LLVM even merged all of the calls back into a single one, which is to say: we've reinvented the old status quo, plus a function call.

`#[inline(always)]` does get rid of the second match, and even makes the function that everything gets inlined into a bit smaller than with "ack, then parse". This is more than offset by other things that no longer get inlined, and by a `memcpy` (~700 bytes) that wasn't needed before. It also can't be used on the handler for `c`, `s`, and `vCont`: `do_vcont` ends up as a separate function that takes a `dyn` object, so the `unwrap`s in there don't get optimized out, and `cargo xtask codegen check-panics` fails.

### No `Command`, handlers per packet

What the previous design should've been: no enums whatsoever, and a separate method for each packet.

```rust
if buf.strip_prefix(b"g") {
    let cmd = _g::g::from_packet(buf)?;
    return self.handle_g(res, target, cmd);
}
if buf.strip_prefix(b"m") {
    let cmd = _m::m::from_packet(buf)?;
    return self.handle_m(res, target, cmd);
}
```

Each handler has exactly one caller, so all of them should get inlined, right? Nope. Even in the minimal build, `handle_m`, `handle_M`, `handle_H`, and `handle_qSupported` (among others) remained separate functions, and the `memcpy` is back as well.

With `#[inline(always)]`, this is the best option for the full configuration, saving another 4-6%. The minimal build is a different story: it's 16-20% larger than with "ack, then parse".

It's also by far the most invasive option. Splitting up the handlers touched ~3,600 lines, each handler has to look up its extension by itself, and `protocol` ends up depending on `stub`.

## Bonus: the 11 KB closure

At first, handlers per packet looked like a huge win for the full configuration: -8.4 KB on `thumbv7m`, and -16.4 KB on `x86_64`. Almost all of that was `.rodata`, which is odd for something that's supposed to get rid of code.

As it turns out, it had nothing to do with dispatch. This is (roughly) how the `QTDP` packet used to be handled:

```rust
let ops = target.support_tracepoints()?; // `&mut dyn Tracepoints`
// ...
let more = extend_tracepoint.actions(|action| {
    ops.tracepoint_create_continue(tp, action) // <-- uh oh
});
```

Usually, `ops` being a `dyn` object doesn't matter, as LLVM can tell what it points to, and calls the method directly. That stops working once `ops` gets passed to something that isn't inlined, like the closure in this case. Now it needs an actual vtable, and that's where things go downhill:

- `Target` is a supertrait of `Tracepoints`, so the vtable includes all of the `support_XXX` methods.
- Each of those returns a `dyn` object for some other extension, and needs the vtable for that one.
- All of _those_ vtables include the methods of `Target` as well.

One closure was all it took to end up with 57 vtables, along with standalone versions of all the `support_XXX` methods. Handlers per packet just so happened to change what gets inlined.

The fix is to not capture `ops`, and to look it up again instead:

```rust
let more = extend_tracepoint.actions(|action| {
    let Some(ops) = target.support_tracepoints() else {
        return;
    };
    ops.tracepoint_create_continue(tp, action)
});
```

|                    | Before   | After    |           |
| ------------------ | -------- | -------- | --------- |
| Full, `thumbv7m`   | 48,809 B | 37,957 B | -10,852 B |
| Full, `riscv32imc` | 54,411 B | 43,377 B | -11,034 B |
| Full, `x86_64`     | 70,082 B | 50,628 B | -19,454 B |

Targets that don't implement tracepoints were never affected.

## Conclusions

#### Fewer enums in the source doesn't mean fewer enums in the binary.

And the other way around. What matters is whether LLVM gets to see both ends at once. `Command` costs nothing if it's constructed right next to where it's matched on, whereas `ext::Base` became more expensive by removing the enum around it.

#### Having a single caller doesn't guarantee that a function gets inlined.

It helps, but it's not something to rely on. Forcing the issue isn't a solution either, as it tends to push something else out of line. Measure it!

#### Never pass `ops` to something that might not get inlined.

This includes capturing it in a closure. Pass `target`, and call `support_XXX` again on the other side: it's free, and keeps the optimizer in the loop. If a build is suspiciously large, vtables in `.rodata` are a good place to start looking. `cargo xtask codegen check-vtables` checks the `armv4t` examples for this, as part of CI.

#### Small stubs and large stubs want different things.

The one design that beat "ack, then parse" on the full configuration is also one of the worse ones for the minimal build. Flash size matters most to the targets that don't enable everything, so those win.

> _Note:_ if the size of full-featured stubs ever becomes a priority, forcibly inlined handlers per packet are the place to pick this back up. It passed `check-panics`, and behaved the same in all of the replayed inputs.
