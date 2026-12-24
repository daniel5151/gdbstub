use crate::Xtask;
use crate::XtaskCtx;
use clap::Parser;

mod coverage;
mod prep;
mod run;

/// Set up for, and run, the end-to-end tests in `gdbstub_e2e`.
///
/// `prep` is the only step that looks for debuggers and compilers. It writes
/// what it found to `target/e2e/env`, and everything downstream only reads that
/// file.
#[derive(Parser)]
#[clap(
    about = "Run end-to-end tests using real GDB / LLDB clients",
    long_about = None,
    disable_help_subcommand = true
)]
pub struct E2e {
    #[clap(subcommand)]
    command: Subcommand,
}

#[derive(clap::Subcommand)]
enum Subcommand {
    Prep(prep::Prep),
    Run(run::Run),
    Coverage(coverage::Coverage),
}

impl Xtask for E2e {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        match self.command {
            Subcommand::Prep(task) => task.run(ctx),
            Subcommand::Run(task) => task.run(ctx),
            Subcommand::Coverage(task) => task.run(ctx),
        }
    }
}
