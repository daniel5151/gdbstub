# example_no_std

This basic example is used to benchmark how large `gdbstub`'s binary footprint is in `#![no_std]` contexts.

It uses many of the [`min-sized-rust`](https://github.com/johnthagen/min-sized-rust) guidelines to crunch down the binary size. This includes directly linking against `libc` to perform I/O, and avoiding any and all uses of Rust's [heavy formatting machinery](https://jamesmunns.com/blog/fmt-unreasonably-expensive/). While not perfect, this example should give a rough estimate of what a typical embedded system `gdbstub` integration might look like.

On Windows, the example remains `#![no_std]` and uses the Winsock API (via `windows-sys`) instead of `libc` to serve the TCP connection.

When built for a bare-metal target (e.g: `thumbv7m-none-eabi`), it talks to a made up UART instead of using `libc`, which leaves `gdbstub` as pretty much the only thing in the binary. These builds only exist to be measured and inspected by `cargo xtask codegen`, and aren't meant to be run.
