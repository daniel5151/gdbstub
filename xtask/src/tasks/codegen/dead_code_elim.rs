use crate::Xtask;
use crate::XtaskCtx;
use anyhow::Context;
use clap::Parser;
use regex::bytes::Regex;
use std::collections::BTreeSet;
use xshell::Shell;
use xshell::cmd;

/// Check that a packet got dead-code-eliminated from an example
#[derive(Parser)]
pub struct DeadCodeElim {
    /// Name of the example to build (e.g: `armv4t`).
    example: String,
    /// Name of the packet (e.g: `qRcmd`).
    packet: String,
}

impl Xtask for DeadCodeElim {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let Self { example, packet } = self;
        let sh = Shell::new()?;

        // make sure the packet being checked is actually in our src/,
        // otherwise, a typo would look like a pass
        let literal = format!("\"{packet}\"");
        cmd!(sh, "git grep -qF -e {literal} -- src")
            .quiet()
            .run()
            .with_context(|| format!("no such packet: {literal} doesn't appear in `src/`"))?;

        cmd!(
            sh,
            "cargo build --release --example {example} --features std,__dead_code_marker"
        )
        .run()?;

        let exe = ctx
            .target_dir()
            .join("release/examples")
            .join(format!("{example}{}", std::env::consts::EXE_SUFFIX));
        // all of the `__dead_code_marker!` strings for `packet` in the binary,
        // e.g: `<qRcmd,from_packet>`
        let marker = Regex::new(&format!("<{},[a-z_]+>", regex::escape(&packet)))?;
        let markers: BTreeSet<_> = marker
            .find_iter(&fs_err::read(exe)?)
            .map(|marker| String::from_utf8_lossy(marker.as_bytes()).into_owned())
            .collect();

        if !markers.is_empty() {
            let markers = Vec::from_iter(markers).join("\n");
            anyhow::bail!("`{packet}` was NOT eliminated from `{example}`:\n{markers}");
        }

        log::info!("`{packet}` was eliminated from `{example}`.");
        Ok(())
    }
}
