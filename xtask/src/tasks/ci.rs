use crate::Xtask;
use crate::XtaskCtx;
use crate::util::example_no_std::TARGETS;
use clap::Parser;
use clap::ValueEnum;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use xshell::Shell;
use xshell::cmd;

/// The toolchains that CI uses. Pinned, as new releases come with new lints and
/// formatting changes.
const STABLE: &str = "1.101.0";
const NIGHTLY: &str = "nightly-2026-12-24";
/// `rust-version` from `Cargo.toml`, which doesn't include the patch version.
const MSRV: &str = concat!(env!("CARGO_PKG_RUST_VERSION"), ".0");

/// Run the same checks as CI
#[derive(Parser)]
pub struct Ci {
    /// Install whatever the jobs need first: toolchains using `rustup`, and
    /// debuggers using `apt` (Ubuntu 24.04 only).
    #[clap(long)]
    install: bool,

    /// Which jobs to run. Runs all of them if none are given.
    jobs: Vec<Job>,
}

/// In the order that they're run in.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
enum Job {
    Rustfmt,
    Msrv,
    Test,
    E2e,
}

impl Xtask for Ci {
    fn run(self, _ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;

        let mut jobs: BTreeSet<Job> = self.jobs.into_iter().collect();
        if jobs.is_empty() {
            jobs.extend(Job::value_variants());
        }

        let in_ci = std::env::var_os("GITHUB_ACTIONS").is_some();
        if in_ci {
            sh.set_var("CARGO_TERM_COLOR", "always");
            // CI starts from scratch every time, so it'd only be overhead
            sh.set_var("CARGO_INCREMENTAL", "0");
        }

        // what each toolchain has to come with, as `(components, targets)`
        let mut toolchains = BTreeMap::<&str, (BTreeSet<&str>, BTreeSet<&str>)>::new();
        for job in &jobs {
            let (version, components, targets): (_, &[&str], &[&str]) = match job {
                Job::Rustfmt => (NIGHTLY, &["rustfmt"], &[]),
                Job::Msrv => (MSRV, &[], &[]),
                Job::Test => (STABLE, &["clippy"], &TARGETS),
                Job::E2e => (STABLE, &[], &[]),
            };
            let toolchain = toolchains.entry(version).or_default();
            toolchain.0.extend(components);
            toolchain.1.extend(targets);
        }

        // find out about missing toolchains now, rather than halfway through
        let mut missing = false;
        for (version, (components, targets)) in toolchains {
            let components_args = components.iter().flat_map(|&name| ["--component", name]);
            let targets_args = targets.iter().flat_map(|&name| ["--target", name]);
            let install = cmd!(
                sh,
                "rustup toolchain install {version} --profile minimal --no-self-update"
            )
            .args(components_args)
            .args(targets_args);
            if self.install {
                install.run()?;
                continue;
            }

            // lists both components (e.g: `clippy-x86_64-...`) and targets
            // (e.g: `rust-std-thumbv7m-none-eabi`), and fails without the
            // toolchain
            let installed = cmd!(
                sh,
                "rustup component list --installed --toolchain {version}"
            )
            // or else rustup may go ahead and download it
            .env("RUSTUP_AUTO_INSTALL", "0")
            .quiet()
            .ignore_stderr()
            .read();
            let lacking = match installed {
                Ok(installed) => {
                    let mut lacking = vec![];
                    for component in components {
                        let prefix = format!("{component}-");
                        if !installed.lines().any(|line| line.starts_with(&prefix)) {
                            lacking.push(component.to_owned());
                        }
                    }
                    for target in targets {
                        let name = format!("rust-std-{target}");
                        if !installed.lines().any(|line| line == name) {
                            lacking.push(target.to_owned());
                        }
                    }
                    lacking
                }
                Err(_) => vec!["all of it".to_owned()],
            };
            if !lacking.is_empty() {
                log::error!(
                    "toolchain {version} is missing: {}. Install it with `{install}`",
                    lacking.join(", ")
                );
                missing = true;
            }
        }
        if missing {
            anyhow::bail!("missing dependencies");
        }

        let install = self.install.then_some("--install");
        for job in jobs {
            #[rustfmt::skip]
            let steps = match job {
                Job::Rustfmt => vec![
                    cmd!(sh, "cargo +{NIGHTLY} fmt --all -- --check"),
                    cmd!(sh, "cargo +{NIGHTLY} fmt --manifest-path example_no_std/Cargo.toml -- --check"),
                ],
                Job::Msrv => vec![
                    // msrv checks only apply to `gdbstub` and `gdbstub_arch`
                    // (repo tooling can do whatever)
                    cmd!(sh, "cargo +{MSRV} check -p gdbstub --no-default-features"),
                    cmd!(sh, "cargo +{MSRV} check -p gdbstub -p gdbstub_arch"),
                    cmd!(sh, "cargo +{MSRV} check -p gdbstub --features=core_error,paranoid_unsafe"),
                ],
                Job::Test => vec![
                    cmd!(sh, "cargo +{STABLE} clippy --workspace --tests --examples --features=std -- -D warnings"),
                    cmd!(sh, "cargo +{STABLE} clippy --manifest-path example_no_std/Cargo.toml"),
                    // (make sure the baremetal example_no_std target builds)
                    cmd!(sh, "cargo +{STABLE} clippy --manifest-path example_no_std/Cargo.toml --target thumbv7m-none-eabi"),
                    // NOTE: e2e tests have external deps, and are run separately
                    cmd!(sh, "cargo +{STABLE} test --workspace --exclude gdbstub_e2e --features=std"),
                    cmd!(sh, "cargo +{STABLE} xtask codegen check-panics"),
                    cmd!(sh, "cargo +{STABLE} xtask codegen check-dead-code"),
                    cmd!(sh, "cargo +{STABLE} xtask codegen check-vtables"),
                    cmd!(sh, "cargo +{STABLE} doc --workspace --features=std")
                        .env("RUSTDOCFLAGS", "-Dwarnings"),
                ],
                Job::E2e => vec![
                    cmd!(sh, "cargo +{STABLE} xtask e2e prep {install...}"),
                    cmd!(sh, "cargo +{STABLE} xtask e2e run"),
                ],
            };
            for cmd in steps {
                // group everything the step prints. GitHub doesn't support
                // nesting these.
                //
                // oh, and use stderr, so things stay in order relative to the
                // logger, cargo
                match in_ci {
                    true => eprintln!("::group::{cmd}"),
                    false => eprintln!("\n\x1b[0;32m=== {cmd} ===\x1b[0m"),
                }
                let res = cmd.quiet().run();
                if in_ci {
                    eprintln!("::endgroup::");
                }
                res?;
            }
        }

        log::info!("\nAll checks passed!");
        Ok(())
    }
}
