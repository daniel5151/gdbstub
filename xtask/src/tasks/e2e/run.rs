use crate::Xtask;
use crate::XtaskCtx;
use crate::util::e2e::Paths;
use clap::Parser;
use xshell::Shell;
use xshell::cmd;

/// Run the tests (requires a prior `e2e prep`)
#[derive(Parser)]
pub struct Run {
    /// Only run tests with a name that contains this. e.g: `breakpoints::`
    filter: Option<String>,

    /// Extra args to forward to the test binary. e.g: `--nocapture`
    #[clap(raw(true))]
    extra: Vec<String>,
}

impl Xtask for Run {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        let paths = Paths::new(&ctx);

        paths.check_prep()?;

        // the examples get smoke-tested as actual binaries
        cmd!(sh, "cargo build --examples --features=std").run()?;

        let Run { filter, extra } = self;
        let env = &paths.env;
        cmd!(sh, "cargo test -p gdbstub_e2e {filter...} -- {extra...}")
            .env("GDBSTUB_E2E_ENV", env)
            .run()?;

        Ok(())
    }
}
