use crate::Xtask;
use crate::XtaskCtx;
use clap::Parser;

mod dump_asm;

/// Check the binary size and codegen of `example_no_std`
#[derive(Parser)]
#[clap(disable_help_subcommand = true)]
pub struct NoStd {
    #[clap(subcommand)]
    command: Subcommand,
}

#[derive(clap::Subcommand)]
enum Subcommand {
    DumpAsm(dump_asm::DumpAsm),
}

impl Xtask for NoStd {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        match self.command {
            Subcommand::DumpAsm(task) => task.run(ctx),
        }
    }
}
