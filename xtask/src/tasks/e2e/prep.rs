use crate::Xtask;
use crate::XtaskCtx;
use crate::util::e2e::Paths;
use clap::Parser;
use std::path::PathBuf;
use xshell::Shell;
use xshell::cmd;

/// A tool that has to be installed on the host.
struct Tool {
    name: &'static str,
    /// Environment variable that overrides the search.
    var: &'static str,
    candidates: Vec<PathBuf>,
    /// Arguments that make the tool print `probe_ok` if it's usable.
    probe: &'static [&'static str],
    probe_ok: &'static str,
    /// The packages that provide it on Debian / Ubuntu.
    apt: &'static [&'static str],
    /// How else to install it.
    help: &'static str,
}

/// Check for the debuggers, and build the guest program
#[derive(Parser)]
pub struct Prep {
    /// First install the debuggers and the compiler using `apt` (needs `sudo`).
    #[clap(long)]
    install: bool,
}

impl Xtask for Prep {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        let paths = Paths::new(&ctx);

        let tools = [
            Tool {
                name: "gdb",
                var: "E2E_GDB",
                candidates: vec!["gdb-multiarch".into(), "gdb".into()],
                probe: &[
                    "-nx",
                    "-batch",
                    "-ex",
                    // GDB carries on after a failed command, so this can't be
                    // two of them
                    "python gdb.execute('set architecture armv4t'); print('probe' + '-ok')",
                ],
                probe_ok: "probe-ok",
                apt: &["gdb-multiarch"],
                help: "
  - from source:     https://ftp.gnu.org/gnu/gdb/
                     ./configure --enable-targets=all --with-expat --with-python=/usr/bin/python3
  - elsewhere:       set E2E_GDB=/path/to/gdb",
            },
            Tool {
                name: "lldb",
                var: "E2E_LLDB",
                // versioned packages don't always install an unversioned `lldb`
                // symlink
                candidates: vec!["lldb".into(), "lldb-21".into(), "lldb-18".into()],
                probe: &[
                    "--no-lldbinit",
                    "--batch",
                    "-o",
                    "script print('probe' + '-ok')",
                ],
                probe_ok: "probe-ok",
                apt: &["lldb", "python3-lldb"],
                help: "
  - elsewhere:       set E2E_LLDB=/path/to/lldb",
            },
            Tool {
                name: "cc",
                var: "E2E_ARM_CC",
                candidates: vec!["arm-none-eabi-gcc".into()],
                probe: &["-march=armv4t", "-print-multi-directory"],
                probe_ok: "",
                apt: &["gcc-arm-none-eabi"],
                help: "
  - elsewhere:       set E2E_ARM_CC=/path/to/arm-none-eabi-gcc",
            },
        ];

        if self.install {
            if which::which("apt-get").is_err() {
                anyhow::bail!(
                    "`--install` needs `apt`. Running `prep` without it prints how to install \
                     things by hand."
                );
            }

            let packages = tools.iter().flat_map(|tool| tool.apt);
            cmd!(sh, "sudo apt-get update").run()?;
            // the recommended ones add another 500 MB, mostly for libraries
            // that the guest program doesn't use
            cmd!(
                sh,
                "sudo apt-get install -y --no-install-recommends {packages...}"
            )
            .run()?;
        }

        // report everything that's missing in one go
        let [gdb, lldb, cc] = tools.map(|tool| -> anyhow::Result<Option<PathBuf>> {
            let candidates = match std::env::var_os(tool.var) {
                Some(path) => vec![path.into()],
                None => tool.candidates,
            };

            let mut rejected = String::new();
            for candidate in candidates {
                let Ok(path) = which::which(&candidate) else {
                    rejected += &format!("\n  {}: not found", candidate.display());
                    continue;
                };

                let version = sh.cmd(&path).arg("--version").quiet().ignore_stderr();
                let version = match version.read() {
                    Ok(out) => out.lines().next().unwrap_or("").trim().to_owned(),
                    Err(e) => {
                        rejected += &format!("\n  {}: {e}", path.display());
                        continue;
                    }
                };

                let probe = sh.cmd(&path).args(tool.probe).quiet().ignore_stderr();
                if !probe.read().is_ok_and(|out| out.contains(tool.probe_ok)) {
                    rejected += &format!(
                        "\n  {}: missing required features (Python and/or ARM support)",
                        path.display()
                    );
                    continue;
                }

                log::info!("{:<5} {} ({version})", tool.name, path.display());
                return Ok(Some(path));
            }

            log::error!(
                "no usable {}{rejected}\n\nto install it:\n  - Debian / Ubuntu: apt install {}{}\n",
                tool.name,
                tool.apt.join(" "),
                tool.help
            );
            Ok(None)
        });
        let (Some(gdb), Some(lldb), Some(cc)) = (gdb?, lldb?, cc?) else {
            anyhow::bail!("missing dependencies");
        };

        fs_err::create_dir_all(&paths.out)?;

        let (ld, src, elf) = (&paths.linker_script, &paths.guest_src, &paths.guest_elf);
        cmd!(sh, "{cc} -march=armv4t -marm -O0 -g -std=c11 -Wall")
            .args(["-ffreestanding", "-nostdlib", "-static", "-T"])
            .args([ld, src])
            .arg("-o")
            .arg(elf)
            .quiet()
            .run()?;
        log::info!("guest {}", elf.display());

        let env = [
            ("GDB", gdb),
            ("LLDB", lldb),
            ("GUEST", paths.guest_elf),
            ("EXAMPLES", paths.target.join("debug/examples")),
        ];
        let env = env.map(|(key, path)| format!("{key}={}\n", path.display()));
        fs_err::write(paths.env, env.concat())?;

        log::info!("\nReady. Run the tests with `cargo xtask e2e run`.");
        Ok(())
    }
}
