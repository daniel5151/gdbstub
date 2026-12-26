use crate::Xtask;
use crate::XtaskCtx;
use clap::Parser;

mod check_dead_code;
mod check_panics;
mod check_size;
mod check_vtables;
mod dead_code_elim;
mod dump_asm;

/// Check what `gdbstub` gets compiled down to
#[derive(Parser)]
#[clap(disable_help_subcommand = true)]
pub struct Codegen {
    #[clap(subcommand)]
    command: Subcommand,
}

#[derive(clap::Subcommand)]
enum Subcommand {
    CheckSize(check_size::CheckSize),
    CheckPanics(check_panics::CheckPanics),
    CheckDeadCode(check_dead_code::CheckDeadCode),
    CheckVtables(check_vtables::CheckVtables),
    DeadCodeElim(dead_code_elim::DeadCodeElim),
    DumpAsm(dump_asm::DumpAsm),
}

impl Xtask for Codegen {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        match self.command {
            Subcommand::CheckSize(task) => task.run(ctx),
            Subcommand::CheckPanics(task) => task.run(ctx),
            Subcommand::CheckDeadCode(task) => task.run(ctx),
            Subcommand::CheckVtables(task) => task.run(ctx),
            Subcommand::DeadCodeElim(task) => task.run(ctx),
            Subcommand::DumpAsm(task) => task.run(ctx),
        }
    }
}
