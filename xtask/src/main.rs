//! Repo automation, run via `cargo xtask <command>`.
//!
//! Follows the xtask convention, as described at
//! <https://github.com/matklad/cargo-xtask>

use clap::Parser;
use clap::Subcommand;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

mod ci_logger;
mod tasks;

/// Common context passed into every Xtask.
pub struct XtaskCtx {
    /// Project root directory.
    pub root: PathBuf,
}

impl XtaskCtx {
    /// Cargo's target directory.
    pub fn target_dir(&self) -> PathBuf {
        let target = std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
        self.root.join(target)
    }
}

/// Common trait implemented by all Xtask subcommands.
pub trait Xtask: Parser {
    /// Run the Xtask.
    ///
    /// Implementations are allowed to assume that they are being run from the
    /// root of the repo.
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()>;
}

#[derive(Parser)]
#[clap(name = "xtask", about = "gdbstub repo automation")]
struct Cli {
    #[clap(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Ci(tasks::Ci),
    DeadCodeElim(tasks::DeadCodeElim),
    NoStd(tasks::NoStd),
}

fn main() -> ExitCode {
    ci_logger::init("XTASK_LOG");

    match try_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error!("Error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn try_main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    let xtask_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = xtask_dir.parent().unwrap_or(xtask_dir).to_path_buf();

    // for consistency, always run xtasks as though they were run from the root
    std::env::set_current_dir(&root)?;

    let ctx = XtaskCtx { root };

    match cli.command {
        Commands::Ci(task) => task.run(ctx),
        Commands::DeadCodeElim(task) => task.run(ctx),
        Commands::NoStd(task) => task.run(ctx),
    }
}
