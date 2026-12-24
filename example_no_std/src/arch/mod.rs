//! Everything that depends on what the example is running on.

#[cfg(target_os = "none")]
mod bare_metal;
#[cfg(target_os = "none")]
pub use bare_metal::*;

#[cfg(not(target_os = "none"))]
mod hosted;
#[cfg(not(target_os = "none"))]
pub use hosted::*;
