use crate::Xtask;
use crate::XtaskCtx;
use crate::util::e2e::Paths;
use clap::Parser;
use regex::Regex;
use std::path::Path;
use std::path::PathBuf;
use xshell::Shell;
use xshell::cmd;

/// The debugger versions the tests are written against.
///
/// NOTE: these match packages available out of the box on Ubuntu 24.04, to
/// streamline CI setup.
const GDB_VERSION: &str = "15.1";
const LLDB_VERSION: &str = "18";

/// A tool that has to be installed on the host.
struct Tool {
    name: &'static str,
    /// Environment variable that overrides the search.
    var: &'static str,
    candidates: Vec<PathBuf>,
    /// Pinned version. Matches `15.1` and `15.1.x`, but not `15.10`.
    pin: Option<&'static str>,
    /// Arguments that make the tool print `probe_ok` if it's usable.
    probe: &'static [&'static str],
    probe_ok: &'static str,
    /// The packages that provide it on Ubuntu 24.04.
    apt: Vec<String>,
    /// How else to install it.
    help: String,
}

/// Check for the pinned debuggers, and build the guest program
#[derive(Parser)]
pub struct Prep {
    /// First install the debuggers and the compiler using `apt` (needs `sudo`,
    /// Ubuntu 24.04 only).
    #[clap(long)]
    install: bool,

    /// Accept any version of GDB and LLDB, as opposed to just the pinned ones.
    ///
    /// Tests may fail, since debuggers change what they print and which packets
    /// they send all the time.
    #[clap(long)]
    any_version: bool,
}

impl Xtask for Prep {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        let paths = Paths::new(&ctx);

        let mut gdb_candidates = vec!["gdb-multiarch".into(), "gdb".into()];
        if let Some(home) = std::env::var_os("HOME") {
            let local = format!(".local/opt/gdb-{GDB_VERSION}/bin/gdb");
            gdb_candidates.insert(0, Path::new(&home).join(local));
        }
        let tools = [
            Tool {
                name: "gdb",
                var: "E2E_GDB",
                candidates: gdb_candidates,
                pin: Some(GDB_VERSION),
                probe: &[
                    "-nx",
                    "-batch",
                    "-ex",
                    // GDB carries on after a failed command, so this can't be
                    // two of them
                    "python gdb.execute('set architecture armv4t'); print('probe' + '-ok')",
                ],
                probe_ok: "probe-ok",
                apt: vec!["gdb-multiarch".into()],
                help: format!(
                    "
  - from source:   https://ftp.gnu.org/gnu/gdb/gdb-{GDB_VERSION}.tar.xz
                   ./configure --prefix=$HOME/.local/opt/gdb-{GDB_VERSION} \\
                     --enable-targets=all --with-expat --with-python=/usr/bin/python3
  - elsewhere:     set E2E_GDB=/path/to/gdb"
                ),
            },
            Tool {
                name: "lldb",
                var: "E2E_LLDB",
                candidates: vec![format!("lldb-{LLDB_VERSION}").into(), "lldb".into()],
                pin: Some(LLDB_VERSION),
                probe: &[
                    "--no-lldbinit",
                    "--batch",
                    "-o",
                    "script print('probe' + '-ok')",
                ],
                probe_ok: "probe-ok",
                apt: vec![
                    format!("lldb-{LLDB_VERSION}"),
                    format!("python3-lldb-{LLDB_VERSION}"),
                ],
                help: "
  - elsewhere:     set E2E_LLDB=/path/to/lldb"
                    .into(),
            },
            Tool {
                name: "cc",
                var: "E2E_ARM_CC",
                candidates: vec!["arm-none-eabi-gcc".into()],
                pin: None,
                probe: &["-march=armv4t", "-print-multi-directory"],
                probe_ok: "",
                apt: vec!["gcc-arm-none-eabi".into()],
                help: "
  - elsewhere:     set E2E_ARM_CC=/path/to/arm-none-eabi-gcc"
                    .into(),
            },
        ];

        if self.install {
            let release = fs_err::read_to_string("/etc/os-release").unwrap_or_default();
            let has = |field| release.lines().any(|line| line == field);
            if !(has("ID=ubuntu") && has("VERSION_ID=\"24.04\"")) {
                anyhow::bail!(
                    "`--install` is only supported on Ubuntu 24.04. Running `prep` without it \
                     prints how to install things by hand."
                );
            }

            let packages = tools.iter().flat_map(|tool| &tool.apt);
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

                if let Some(pin) = tool.pin {
                    let pinned = Regex::new(&format!(r"\b{}\b", regex::escape(pin)))?;
                    if !self.any_version && !pinned.is_match(&version) {
                        rejected += &format!(
                            "\n  {}: need version {pin}, but this is {version:?}",
                            path.display()
                        );
                        continue;
                    }
                }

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

            let pin = tool.pin.map(|v| format!(" {v}")).unwrap_or_default();
            log::error!(
                "no usable {}{pin}{rejected}\n\nto install it:\n  - Ubuntu 24.04:  apt install {}{}\n",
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
