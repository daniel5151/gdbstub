//! Building `example_no_std`, and inspecting what comes out of it.

use crate::XtaskCtx;
use anyhow::Context;
use object::ObjectSection;
use std::path::PathBuf;
use xshell::Shell;
use xshell::cmd;

/// What the path of the repo gets replaced with in binaries.
pub const REPO: &str = "/gdbstub";

/// The bare-metal targets that `example_no_std` gets built for.
pub const TARGETS: [&str; 3] = [
    "thumbv7m-none-eabi",
    "riscv32imc-unknown-none-elf",
    "x86_64-unknown-none",
];

/// Where `example_no_std` lives.
pub fn dir(ctx: &XtaskCtx) -> PathBuf {
    ctx.root.join("example_no_std")
}

/// A release build of `example_no_std` for a bare-metal target.
pub struct Build {
    /// Where `example_no_std` is.
    pub dir: PathBuf,
    pub target_dir: PathBuf,
    pub target: String,
}

impl Build {
    pub fn new(ctx: &XtaskCtx, target: &str) -> Build {
        let dir = dir(ctx);
        Build {
            target_dir: dir.join("target"),
            dir,
            target: target.to_owned(),
        }
    }

    /// Returns the path to the ELF.
    pub fn run(&self, sh: &Shell) -> anyhow::Result<PathBuf> {
        let Self {
            dir,
            target_dir,
            target,
        } = self;
        log::info!("building for {target}...");

        // the paths of source files end up in the binary, if it can panic.
        // Without this, its size would depend on where the repo is checked out.
        let repo = dir.parent().context("`example_no_std` without a parent")?;
        let rustflags = format!("--remap-path-prefix={}={REPO}", repo.display());

        // `example_no_std` is its own workspace
        let _dir = sh.push_dir(dir);
        // static, as some targets default to position independent executables,
        // whose pointers only get filled in once they're loaded
        cmd!(
            sh,
            "cargo rustc --quiet --release --target {target} -- -C relocation-model=static"
        )
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags)
        .quiet()
        .run()?;

        Ok(target_dir.join(target).join("release/gdbstub-nostd"))
    }
}

/// Is `section` part of what ends up on the device?
pub fn is_alloc<'data>(section: &impl ObjectSection<'data>) -> bool {
    matches!(
        section.flags(),
        object::SectionFlags::Elf { sh_flags, .. }
            if sh_flags.contains(object::elf::SHF_ALLOC)
    )
}
