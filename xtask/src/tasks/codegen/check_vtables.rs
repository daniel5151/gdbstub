//! Checks that the vtables of protocol extensions don't end up in the examples.
//!
//! # Why?
//!
//! Extensions are `dyn` traits, which `gdbstub` gets a hold of by calling the
//! `support_XXX` methods of the target. Despite the `dyn`, there shouldn't be
//! any vtables for them in the binary. As long as LLVM gets to see both the
//! call to `support_XXX` and the code that uses its result, it knows which type
//! is behind the `dyn`, and calls the methods of that type directly.
//!
//! That stops working if the result gets passed to something that doesn't get
//! inlined, e.g: a closure that captures it. Now there has to be an actual
//! vtable, and a single one of them is enough to drag in all of the others:
//!
//! - `Target` is a supertrait of every extension, so the vtable of any one
//!   extension includes all of the `support_XXX` methods.
//! - Each of those returns some other extension, and needs the vtable of that
//!   one, along with every method that's in it.
//!
//! Next to none of it ever runs, but it can't be optimized out either. The only
//! symptom is a larger binary, which is easy to miss. When this happened to the
//! handler of the `QTDP` packet, it took up an extra 11 KB on `thumbv7m`.
//!
//! # How?
//!
//! The symbols of a vtable, if it has any, don't say what it's for. What's in
//! it is easier to recognize: `support_XXX` methods are `#[inline(always)]`, so
//! the only reason for a standalone copy of one to be in the binary is that
//! something needs its address. That something is a vtable.
//!
//! This checks the `armv4t` examples, as opposed to `example_no_std`, since the
//! code that uses an extension only exists if the target implements it, and
//! `armv4t` implements nearly all of them. The examples get built for the host,
//! and `object` is set up to only support ELF, so this doesn't work on macOS or
//! Windows.

use crate::Xtask;
use crate::XtaskCtx;
use clap::Parser;
use object::Object;
use object::ObjectSymbol;
use std::collections::BTreeSet;
use xshell::Shell;
use xshell::cmd;

/// A single-threaded target, and a multi-threaded one. `gdbstub` has separate
/// code (and extensions) for each of those.
const EXAMPLES: [&str; 2] = ["armv4t", "armv4t_multicore"];

/// What to build them with, as `(name, env vars)`.
///
/// Whether there's a vtable comes down to what gets inlined, which depends on
/// how much LLVM cares about size, and on how much of the code it gets to see
/// at once.
const PROFILES: [(&str, &[(&str, &str)]); 2] = [
    ("release", &[]),
    (
        "opt-level s + fat LTO",
        &[
            ("CARGO_PROFILE_RELEASE_OPT_LEVEL", "s"),
            ("CARGO_PROFILE_RELEASE_LTO", "fat"),
            ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1"),
        ],
    ),
];

/// Check that no extension vtables end up in the examples
#[derive(Parser)]
pub struct CheckVtables {}

impl Xtask for CheckVtables {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;

        // report every failing build in one go
        let mut found = false;
        for example in EXAMPLES {
            for (profile, envs) in PROFILES {
                log::info!("building `{example}` ({profile})...");
                cmd!(
                    sh,
                    "cargo build --release --example {example} --features std"
                )
                .envs(envs.iter().copied())
                .run()?;

                let exe = ctx
                    .target_dir()
                    .join("release/examples")
                    .join(format!("{example}{}", std::env::consts::EXE_SUFFIX));
                let exe = fs_err::read(exe)?;
                let exe = object::File::parse(&*exe)?;
                let symbols: Vec<_> = exe
                    .symbols()
                    .filter_map(|sym| sym.name().ok())
                    // `#` leaves out the hashes
                    .map(|name| format!("{:#}", rustc_demangle::demangle(name)))
                    .collect();

                // or else not finding any `support_XXX` methods wouldn't mean
                // much, e.g: if the binary is stripped
                if !symbols.contains(&format!("{example}::main")) {
                    anyhow::bail!("no symbols in the `{example}` ({profile}) build");
                }

                // any of these means that there's a vtable that points at it
                // (see the docs at the top)
                let methods: BTreeSet<&str> = symbols
                    .iter()
                    .filter_map(|symbol| symbol.rsplit("::").next())
                    .filter(|method| method.starts_with("support_"))
                    .collect();
                if methods.is_empty() {
                    continue;
                }

                found = true;
                let mut msg = format!(
                    "`{example}` ({profile}) has {} standalone `support_XXX` methods:",
                    methods.len()
                );
                for method in methods {
                    msg += &format!("\n    {method}");
                }
                log::error!("{msg}");
            }
        }
        if found {
            anyhow::bail!(
                "found extension vtables. The usual cause is an `ops` object that's captured by a \
                 closure, or passed to a function that doesn't get inlined. Pass `target` instead, \
                 and call `support_XXX` again on the other side. See the docs in \
                 xtask/src/tasks/codegen/check_vtables.rs"
            );
        }

        log::info!("no extension vtables in the examples");
        Ok(())
    }
}
