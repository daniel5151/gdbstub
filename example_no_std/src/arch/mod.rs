//! Everything that depends on what the example is running on.

#[cfg(target_os = "none")]
mod bare_metal;
#[cfg(target_os = "none")]
pub use bare_metal::*;

#[cfg(unix)]
mod hosted;
#[cfg(unix)]
pub use hosted::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(any(target_os = "none", unix, windows)))]
compile_error!("example_no_std only supports bare-metal, Unix-like, and Windows hosts");
