//! Proc macros for [`gdbstub`](https://docs.rs/gdbstub).
//!
//! Documented and re-exported under
//! [`gdbstub::arch::typed`](https://docs.rs/gdbstub/latest/gdbstub/arch/typed)
//! - there's no need to depend on this crate directly.

#![forbid(unsafe_code)]

// DEVNOTE: to see what a macro expands to, use `cargo expand -p gdbstub_arch`

use proc_macro::TokenStream;

mod block;
mod view;

/// See `gdbstub::arch::typed`.
#[proc_macro_attribute]
pub fn registers(attr: TokenStream, item: TokenStream) -> TokenStream {
    block::expand(attr.into(), item.into())
        .unwrap_or_else(|e| e.into_compile_error())
        .into()
}

/// See `gdbstub::arch::typed`.
#[proc_macro_derive(RegisterView, attributes(view))]
pub fn register_view(item: TokenStream) -> TokenStream {
    view::expand(item.into())
        .unwrap_or_else(|e| e.into_compile_error())
        .into()
}
