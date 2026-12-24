//! Paths to everything `cargo xtask e2e prep` found and built.

use std::path::Path;
use std::path::PathBuf;

fn lookup(key: &str) -> PathBuf {
    let path = std::env::var_os("GDBSTUB_E2E_ENV")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/e2e/env"));
    let env = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}\n\nrun `cargo xtask e2e prep`, and then `cargo xtask e2e run`",
            path.display()
        )
    });
    env.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("{}: missing {key}", path.display()))
        .into()
}

/// Path to GDB.
pub fn gdb() -> PathBuf {
    lookup("GDB")
}

pub(crate) fn lldb() -> PathBuf {
    lookup("LLDB")
}

/// Path to the ELF built from `guest/demo.c`.
pub fn guest() -> PathBuf {
    lookup("GUEST")
}

/// Path to one of the binaries in the repo's `examples` directory.
pub fn example(name: &str) -> PathBuf {
    lookup("EXAMPLES").join(name)
}
