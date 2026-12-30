use crate::Xtask;
use crate::XtaskCtx;
use crate::util::example_no_std;
use crate::util::example_no_std::Build;
use crate::util::example_no_std::TARGETS;
use crate::util::example_no_std::check_targets;
use crate::util::example_no_std::is_alloc;
use clap::Parser;
use object::Object;
use object::ObjectSection;
use std::path::Path;
use xshell::Shell;
use xshell::cmd;

/// The sections that make up the size of the build.
const SECTIONS: [&str; 2] = [".text", ".rodata"];

/// Check the size of `example_no_std` on a few bare-metal targets
#[derive(Parser)]
pub struct CheckSize {
    /// Also show how the sizes differ from those at the merge base of HEAD and
    /// REV.
    #[clap(long, value_name = "REV")]
    compare: Option<String>,
}

impl Xtask for CheckSize {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        check_targets(&sh, &TARGETS)?;

        let dir = example_no_std::dir(&ctx);

        // sizes vary between compiler versions
        let mut header = cmd!(sh, "rustc --version").quiet().read()?;

        let base_sizes = match &self.compare {
            Some(rev) => {
                let sha = cmd!(sh, "git merge-base HEAD {rev}").quiet().read()?;
                let sha = cmd!(sh, "git rev-parse --short {sha}").quiet().read()?;
                header += &format!("\ncompared to the merge base with `{rev}` ({sha})");

                let compare = dir.join("target/compare");
                let src = compare.join("src");
                if src.exists() {
                    fs_err::remove_dir_all(&src)?;
                }
                fs_err::create_dir_all(&src)?;

                let tar = compare.join("src.tar");
                cmd!(sh, "git archive --output {tar} {sha}").quiet().run()?;
                // `-m`, as cargo goes by mtimes, and `git archive` sets them to
                // the time of the commit. It'd take an older revision for
                // already built.
                cmd!(sh, "tar -xmf {tar} -C {src}").quiet().run()?;

                let base_ctx = XtaskCtx { root: src };
                let base_dir = example_no_std::dir(&base_ctx);
                if !base_dir.join("src/arch/bare_metal.rs").exists() {
                    anyhow::bail!(
                        "the merge base with `{rev}` ({sha}) predates bare-metal support in \
                         `example_no_std`"
                    );
                }
                // the lockfile isn't checked in. Without it, the two builds
                // could end up with different versions of their dependencies.
                let lock = dir.join("Cargo.lock");
                if lock.exists() {
                    fs_err::copy(lock, base_dir.join("Cargo.lock"))?;
                }

                // next to the sources, so that dependencies don't get rebuilt
                // each time
                Some(sizes(&sh, &base_ctx, &compare.join("target"))?)
            }
            None => None,
        };
        let sizes = sizes(&sh, &ctx, &dir.join("target"))?;

        println!("{header}\n");

        let [text, rodata] = SECTIONS;
        println!("{:<28}{text:>16}{rodata:>16}{:>16}", "target", "total");
        for (i, target) in TARGETS.iter().enumerate() {
            print!("{target:<28}");
            for (column, size) in sizes[i].into_iter().enumerate() {
                let cell = match &base_sizes {
                    Some(base) => {
                        let diff = i64::try_from(size)? - i64::try_from(base[i][column])?;
                        format!("{size} ({diff:+})")
                    }
                    None => size.to_string(),
                };
                print!("{cell:>16}");
            }
            println!();
        }

        Ok(())
    }
}

/// The size of each of `SECTIONS`, followed by their total, for each of
/// `TARGETS`.
fn sizes(sh: &Shell, ctx: &XtaskCtx, target_dir: &Path) -> anyhow::Result<Vec<[u64; 3]>> {
    TARGETS
        .iter()
        .map(|&target| {
            let elf = Build {
                target_dir: target_dir.to_owned(),
                ..Build::new(ctx, target)
            }
            .run(sh)?;
            let elf = fs_err::read(elf)?;
            let elf = object::File::parse(&*elf)?;

            let mut sizes = [0; 3];
            for section in elf.sections().filter(is_alloc) {
                let name = section.name()?;
                for (size, prefix) in sizes.iter_mut().zip(SECTIONS) {
                    if name.starts_with(prefix) {
                        *size += section.size();
                    }
                }
            }
            sizes[2] = sizes[0] + sizes[1];
            Ok(sizes)
        })
        .collect()
}
