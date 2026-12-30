use crate::Xtask;
use crate::XtaskCtx;
use crate::util::example_no_std::Build;
use crate::util::example_no_std::check_targets;
use clap::Parser;
use std::path::PathBuf;
use xshell::Shell;
use xshell::cmd;

/// Dump the asm of `example_no_std`, to take a look at it
#[derive(Parser)]
pub struct DumpAsm {
    /// Target to build for.
    #[clap(long, default_value = "x86_64-unknown-none")]
    target: String,

    /// Overrides the opt-level that `example_no_std` sets.
    #[clap(long)]
    opt_level: Option<String>,

    /// Where to write the asm to. Relative paths are relative to the root of
    /// the repo.
    #[clap(long, value_name = "PATH", default_value = "example_no_std/asm.s")]
    out: PathBuf,

    /// Make the output shorter and easier to read, by also removing temporary
    /// labels, source locations, and debug info.
    #[clap(long)]
    extra_trim: bool,
}

impl Xtask for DumpAsm {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        let target = self.target.as_str();
        check_targets(&sh, &[target])?;
        let mut build = Build {
            opt_level: self.opt_level,
            ..Build::new(&ctx, target)
        };

        // cargo doesn't know about the asm file, so a build that it considers
        // fresh could leave a stale one behind
        {
            let _dir = sh.push_dir(&build.dir);
            cmd!(
                sh,
                "cargo clean --quiet --release --target {target} -p gdbstub-nostd"
            )
            .env("CARGO_TARGET_DIR", &build.target_dir)
            .quiet()
            .run()?;
        }

        let raw = build.target_dir.join("gdbstub-nostd.s");
        let emit = format!("asm={}", raw.display());
        build.rustc_args = vec!["--emit".into(), emit];
        if target.starts_with("x86") || target.starts_with("i686") {
            let syntax = ["-C", "llvm-args=-x86-asm-syntax=intel"];
            build.rustc_args.extend(syntax.map(String::from));
        }
        build.run(&sh)?;

        let mut demangled = vec![];
        let include_hash = false;
        rustc_demangle::demangle_stream(
            &mut fs_err::read(raw)?.as_slice(),
            &mut demangled,
            include_hash,
        )?;
        let demangled = String::from_utf8(demangled)?;

        let mut noise = vec![
            ".cfi_def_cfa_offset",
            ".cfi_offset",
            ".cfi_startproc",
            ".cfi_endproc",
            ".size",
        ];
        if self.extra_trim {
            noise.extend([".Ltmp", ".file", ".loc"]);
        }
        let asm: Vec<&str> = demangled
            .lines()
            .take_while(|line| !(self.extra_trim && line.contains("section\t.debug_loc")))
            .filter(|line| !noise.iter().any(|pat| line.contains(pat)))
            .collect();

        let out = ctx.root.join(self.out);
        fs_err::write(&out, asm.join("\n") + "\n")?;
        log::info!("asm emitted to {}", out.display());

        Ok(())
    }
}
