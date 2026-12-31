/// If the block of code which contains this macro doesn't get dead code
/// eliminated, this macro ensures that the resulting binary contains a
/// easy-to-find static string with the format `"<$feature,$ctx>"`.
///
/// In `gdbstub`, this macro makes it easy to see if the Rust compiler was able
/// to dead-code-eliminate the packet parsing / handling code associated with
/// unimplemented protocol extensions.
///
/// e.g: if the target of the `armv4t` example didn't implement the `MonitorCmd`
/// extension, then `cargo xtask codegen dead-code-elim armv4t qRcmd` should
/// pass.
#[doc(hidden)]
#[macro_export]
macro_rules! __dead_code_marker {
    ($feature:literal, $ctx:literal) => {
        #[cfg(feature = "__dead_code_marker")]
        ::core::hint::black_box(concat!("<", $feature, ",", $ctx, ">"));
    };
}
