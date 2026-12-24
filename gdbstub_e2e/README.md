# gdbstub_e2e

End-to-end tests that drive `gdbstub` using real GDB / LLDB clients.

```bash
cargo xtask e2e prep    # check for the debuggers + build the guest program
cargo xtask e2e run     # run the tests
```

`prep` only has to be run once, and will tell you if anything is missing or out of date. To only run some of the tests, pass (part of) their name. e.g: `cargo xtask e2e run breakpoints::`. Anything after a `--` is forwarded to the test binary.

`cargo xtask e2e coverage` reports how much of `gdbstub` the tests exercise (`--html` for line-by-line results). It needs `rustup component add llvm-tools`. Note that rustc leaves out generic code that never gets instantiated, so lines missing from the report aren't covered either, and the real coverage is lower than shown.

These tests are _not_ part of a plain `cargo test`, as they rely on specific versions of external tools.

## Dependencies

| What | Version | Override |
| ---- | ------- | -------- |
| GDB, with ARM + Python support | 15.1 | `E2E_GDB` |
| LLDB, with Python support | 18 | `E2E_LLDB` |
| `arm-none-eabi-gcc` | any | `E2E_ARM_CC` |

On Ubuntu 24.04, `cargo xtask e2e prep --install` installs all of these using `apt`.

Debuggers change which packets they send (and what they print) all the time, which is why versions are pinned. The pins live in `xtask/src/tasks/e2e/prep.rs`. To try some other version without changing the pin, point the relevant variable at it, and run `cargo xtask e2e prep --any-version`.

## How it works

Each test launches a debugger, and connects it to a stub that runs _inside_ of the test process. This makes it possible to check both ends of the connection: what the debugger printed, and which methods `gdbstub` called on the target.

```rust
#[test]
fn hw_breakpoint() {
    let mut s = Session::gdb(Config {
        guest: true,
        ..Default::default()
    });
    transcript!(
        s,
        "
        > hbreak bump
        > continue
        Breakpoint 1, bump
        @ resume()
        !@ add_sw_breakpoint
        > delete
        > continue
        exited with code 021
        "
    );
}
```

| | |
| --- | --- |
| `> cmd` | run a command that's expected to succeed |
| `!> cmd` | run a command that's expected to fail with the error that follows |
| `@ call(args)` | the target got this call |
| `!@ method` | the target never got this call |
| anything else | the debugger printed this |

See the docs of `transcript!` for the details. There's no syntax for anything beyond that, which is what regular code is for.

A single command with at most one check is written as a `cmd!` instead:

```rust
cmd!(s, "p counter").prints("= 6");
```

Tests can't send raw packets (e.g: using `maint packet`), as that would test what we _think_ debuggers send, rather than what they do send. There's usually a way to get the debugger to send a packet on its own. GDB's `set remote <name>-packet off` is a good place to start, as it makes GDB fall back to older packets.

If a check needs a value that's only known after running the command (e.g: where a breakpoint ended up), run it once, get the value using `s.eval("$pc")`, and check for it the next time around.

## Layout

| | |
| --- | --- |
| `driver/driver.py` | runs inside the debugger, and executes commands sent by the test |
| `guest/` | the program that gets debugged |
| `src/session.rs` | launches the debugger, and runs the stub |
| `src/target/` | a target that supports pretty much everything. `Config` controls what's enabled |
| `../examples/armv4t_machine/` | the ARM machine that the target emulates, shared with the examples |
| `tests/e2e/` | the tests themselves |

## Writing tests

- **Check both ends**. A debugger will often print something reasonable despite `gdbstub` having done the wrong thing, and vice versa.
- **Don't send packets by hand** (i.e: via `maint packet`, or `process plugin packet send`). The point is to test what debuggers _actually_ do. If there's no way to get a debugger to send something, it doesn't belong in here.
- **Don't hardcode guest addresses**, as those depend on the compiler. Look up symbols instead. e.g: `s.eval("&counter")`.
- **Make sure that the test is able to fail**. Break the thing that you're testing, and check that the test notices.

## Debugging tests

When a test fails, it prints a log of the session, which includes the packets sent by the last couple of commands.

To poke around yourself, add a call to `s.interactive_debug()` anywhere in a test, and run just that one test. This opens a debugger prompt right in the middle of it, with everything that the test has done so far still in place. Ctrl-D resumes the test.

It's marked as deprecated, so that CI complains if one gets left behind.
