//! Implementations of the various Xtasks.

mod ci;
mod dead_code_elim;
mod no_std;

pub use self::ci::Ci;
pub use self::dead_code_elim::DeadCodeElim;
pub use self::no_std::NoStd;
