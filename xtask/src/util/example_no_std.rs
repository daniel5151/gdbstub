//! Building `example_no_std`, and inspecting what comes out of it.

use crate::XtaskCtx;
use anyhow::Context;
use object::ObjectSection;
use std::path::Path;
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

/// Check that the required bare-metal targets are installed before building.
/// Without this, `cargo` emits a flood of `can't find crate for core` errors
/// across every dependency.
pub fn check_targets(sh: &Shell, targets: &[&str]) -> anyhow::Result<()> {
    let mut missing = vec![];
    for target in targets {
        // printed regardless of whether it exists
        let libdir = cmd!(sh, "rustc --print target-libdir --target {target}")
            .quiet()
            .read()?;
        if !Path::new(&libdir).exists() {
            missing.push(*target);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }

    // set by rustup - may differ from the default toolchain (e.g: `cargo
    // +nightly xtask`)
    let toolchain = match std::env::var("RUSTUP_TOOLCHAIN") {
        Ok(toolchain) => format!(" --toolchain {toolchain}"),
        Err(_) => String::new(),
    };
    anyhow::bail!(
        "the current toolchain is missing: {}. Install with `rustup target add{toolchain} {}`",
        missing.join(", "),
        missing.join(" "),
    );
}

/// A release build of `example_no_std` for a bare-metal target.
pub struct Build {
    /// Where `example_no_std` is.
    pub dir: PathBuf,
    pub target_dir: PathBuf,
    pub target: String,
    /// Overrides the one that `example_no_std` sets.
    pub opt_level: Option<String>,
    pub features: Option<String>,
    /// Extra arguments for the `rustc` invocation that builds the binary.
    pub rustc_args: Vec<String>,
}

impl Build {
    pub fn new(ctx: &XtaskCtx, target: &str) -> Build {
        let dir = dir(ctx);
        Build {
            target_dir: dir.join("target"),
            dir,
            target: target.to_owned(),
            opt_level: None,
            features: None,
            rustc_args: vec![],
        }
    }

    /// Returns the path to the ELF.
    pub fn run(&self, sh: &Shell) -> anyhow::Result<PathBuf> {
        let Self {
            dir,
            target_dir,
            target,
            opt_level,
            features,
            rustc_args,
        } = self;
        match opt_level {
            Some(opt_level) => log::info!("building for {target} at opt-level {opt_level}..."),
            None => log::info!("building for {target}..."),
        }

        // the paths of source files end up in the binary, if it can panic.
        // Without this, its size would depend on where the repo is checked out.
        let repo = dir.parent().context("`example_no_std` without a parent")?;
        let rustflags = format!("--remap-path-prefix={}={REPO}", repo.display());

        // `example_no_std` is its own workspace
        let _dir = sh.push_dir(dir);
        let features = features
            .iter()
            .flat_map(|features| ["--features", features]);
        // static, as some targets default to position independent executables,
        // whose pointers only get filled in once they're loaded
        let mut cmd = cmd!(
            sh,
            "cargo rustc --quiet --release --target {target} {features...}
                -- -C relocation-model=static"
        )
        .args(rustc_args)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags);
        if let Some(opt_level) = opt_level {
            cmd = cmd.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", opt_level);
        }
        cmd.quiet().run()?;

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
