use crate::Xtask;
use crate::XtaskCtx;
use clap::Parser;
use xshell::Shell;
use xshell::cmd;

/// Dump the asm of `example_no_std`, and check that it can't panic
#[derive(Parser)]
pub struct DumpAsm {
    /// Make the output shorter and easier to read, by also removing temporary
    /// labels, source locations, and debug info.
    #[clap(long)]
    extra_trim: bool,
}

impl Xtask for DumpAsm {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;

        // `example_no_std` is its own workspace
        let root = ctx.root.join("example_no_std");
        sh.change_dir(&root);
        let target = root.join("target");
        sh.set_var("CARGO_TARGET_DIR", &target);

        // cargo doesn't know about the asm file, so a build that it considers
        // fresh could leave a stale one behind
        cmd!(sh, "cargo clean --quiet --release -p gdbstub-nostd")
            .quiet()
            .run()?;

        let raw = target.join("gdbstub-nostd.s");
        cmd!(sh, "cargo rustc --release --")
            .args(["--emit", &format!("asm={}", raw.display())])
            .args(["-C", "llvm-args=-x86-asm-syntax=intel"])
            .run()?;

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

        let out = root.join("asm.s");
        fs_err::write(&out, asm.join("\n") + "\n")?;
        log::info!("asm emitted to {}", out.display());

        let panics: Vec<&str> = asm
            .into_iter()
            .filter(|line| line.contains("core::panicking::panic_fmt"))
            .collect();
        if !panics.is_empty() {
            let panics = panics.join("\n");
            anyhow::bail!("found panic in example_no_std!\n{panics}");
        }

        log::info!("no panics in example_no_std");
        Ok(())
    }
}
