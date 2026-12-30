use crate::Xtask;
use crate::XtaskCtx;
use crate::util::example_no_std;
use crate::util::example_no_std::Build;
use crate::util::example_no_std::check_targets;
use anyhow::Context;
use clap::Parser;
use regex::Regex;
use std::collections::BTreeSet;
use xshell::Shell;

/// An arbitrary pick: code gets eliminated before the target comes into play.
/// In practice, all of the `TARGETS` end up with the exact same markers, at
/// every one of the opt-levels that `check-panics` uses.
const TARGET: &str = "thumbv7m-none-eabi";

/// Extensions (as in `commands!`) that `example_no_std` ends up with, despite
/// not having a `support_XXX` method for them.
const IMPLICIT: [&str; 2] = ["base", "target_xml"];

/// Check that protocol extensions which `example_no_std` doesn't implement get
/// dead-code-eliminated from it
#[derive(Parser)]
pub struct CheckDeadCode {}

impl Xtask for CheckDeadCode {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        check_targets(&sh, &[TARGET])?;

        let dir = example_no_std::dir(&ctx);

        // extensions that `example_no_std` implements
        let target = fs_err::read_to_string(dir.join("src/gdb.rs"))?;
        let support = Regex::new(r"(?m)^\s*fn support_(\w+)")?;
        let extensions: BTreeSet<&str> = support
            .captures_iter(&target)
            .map(|captures| captures.extract())
            .map(|(_, [extension])| extension)
            .chain(IMPLICIT)
            .collect();

        // the packets that belong to them, according to `commands!`
        let commands = fs_err::read_to_string(ctx.root.join("src/protocol/commands.rs"))?;
        let packets = {
            let (_, commands) = commands
                .split_once("\ncommands! {\n")
                .context("couldn't find the list of packets")?;
            // `extension use 'a { "packet" => ..., }`
            let block = Regex::new(r"(?m)^ +(\w+)[^{\n]*\{([^}]*)\}")?;
            let packet = Regex::new(r#""([^"]+)" => "#)?;
            block
                .captures_iter(commands)
                .map(|captures| captures.extract())
                .filter(|(_, [extension, _])| extensions.contains(extension))
                .flat_map(|(_, [_, body])| packet.captures_iter(body))
                .map(|captures| captures.extract())
                .map(|(_, [packet])| packet)
                .collect::<BTreeSet<_>>()
        };

        let elf = Build {
            features: Some("__dead_code_marker".into()),
            ..Build::new(&ctx, TARGET)
        }
        .run(&sh)?;
        // all `__dead_code_marker!` strings, e.g: `<qRcmd,,from_packet>`
        // (packet names may include a trailing delimiter like `,` or `;`)
        let marker = regex::bytes::Regex::new(r"<[A-Za-z0-9_:;,?!.\-]+,[a-z_]+>")?;
        let mut markers: BTreeSet<String> = marker
            .find_iter(&fs_err::read(elf)?)
            .map(|marker| String::from_utf8_lossy(marker.as_bytes()).into_owned())
            .collect();

        // or else not finding any of the others wouldn't mean much
        for packet in &packets {
            if !markers.contains(&format!("<{packet},prefix_match>")) {
                anyhow::bail!("`{packet}` is implemented, but its marker isn't in the binary");
            }
        }

        markers.retain(|marker| {
            // either a packet, or an extension
            let name = marker.trim_start_matches('<').rsplit_once(',');
            !name.is_some_and(|(name, _)| packets.contains(name) || extensions.contains(name))
        });
        if !markers.is_empty() {
            let markers = Vec::from_iter(markers).join("\n    ");
            anyhow::bail!(
                "`example_no_std` doesn't implement these, yet they didn't get eliminated:\n    \
                 {markers}"
            );
        }

        log::info!("only what `example_no_std` implements ended up in the binary");
        Ok(())
    }
}
