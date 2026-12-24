use crate::Xtask;
use crate::XtaskCtx;
use crate::util::e2e::Paths;
use anyhow::Context;
use clap::Parser;
use regex::Regex;
use std::path::Path;
use xshell::Shell;
use xshell::cmd;

const LIMITATION: &str = r#"
note: rustc leaves out generic code that never gets instantiated, so lines
missing from the report aren't covered either, and the real coverage is lower
than shown.
"#;

/// Report how much of `gdbstub` the tests exercise (requires a prior `e2e
/// prep`)
#[derive(Parser)]
pub struct Coverage {
    /// Also generate an HTML report with line-by-line coverage.
    #[clap(long)]
    html: bool,
}

impl Xtask for Coverage {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        let paths = Paths::new(&ctx);
        paths.check_prep()?;

        // where the active toolchain keeps its LLVM tools
        let llvm_tools = {
            let sysroot = cmd!(sh, "rustc --print sysroot").quiet().read()?;
            let version = cmd!(sh, "rustc -vV").quiet().read()?;
            let host = version
                .lines()
                .find_map(|line| line.strip_prefix("host: "))
                .context("`rustc -vV` didn't print the host")?;

            let dir = Path::new(&sysroot).join(format!("lib/rustlib/{host}/bin"));
            for name in ["llvm-profdata", "llvm-cov"] {
                if !dir.join(name).exists() {
                    anyhow::bail!("missing {name}. Run `rustup component add llvm-tools`");
                }
            }
            dir
        };
        let [profdata, cov] = ["llvm-profdata", "llvm-cov"].map(|name| llvm_tools.join(name));

        let dir = paths.out.join("coverage");
        // building also writes profiles (from build scripts and proc macros),
        // which don't belong in the results
        let build_profiles = dir.join("profiles-build");
        let test_profiles = dir.join("profiles");
        let html = dir.join("html");
        for stale in [&build_profiles, &test_profiles, &html] {
            if stale.exists() {
                fs_err::remove_dir_all(stale)?;
            }
        }
        fs_err::create_dir_all(&dir)?;

        let examples = format!("EXAMPLES={}", dir.join("debug/examples").display());
        let env = fs_err::read_to_string(&paths.env)?
            .lines()
            .map(|line| match line.starts_with("EXAMPLES=") {
                true => format!("{examples}\n"),
                false => format!("{line}\n"),
            })
            .collect::<String>();
        let env_path = dir.join("env");
        fs_err::write(&env_path, env)?;

        sh.set_var("CARGO_TARGET_DIR", &dir);
        // counter relocation is what makes `%c` work, which keeps profiles up
        // to date as a process runs. The examples get killed, so they never get
        // a chance to write one on exit.
        sh.set_var(
            "RUSTFLAGS",
            "-C instrument-coverage -C llvm-args=-runtime-counter-relocation",
        );
        sh.set_var("LLVM_PROFILE_FILE", build_profiles.join("%p-%m.profraw"));

        let executable = Regex::new(r#""executable":"([^"]*)""#)?;
        let mut binaries = vec![];
        for args in [
            &["build", "--examples", "--features=std"][..],
            &["test", "-p", "gdbstub_e2e", "--test=e2e", "--no-run"],
        ] {
            let messages = cmd!(sh, "cargo {args...}")
                .arg("--message-format=json-render-diagnostics")
                .read()?;
            // not worth a JSON parser: paths with characters that would get
            // escaped aren't something we care about
            binaries.extend(
                executable
                    .captures_iter(&messages)
                    .map(|captures| captures.extract())
                    .map(|(_, [path])| path.to_owned()),
            );
        }

        sh.set_var("LLVM_PROFILE_FILE", test_profiles.join("%p-%m%c.profraw"));
        // report on whatever did run, even if some tests failed
        let tests = cmd!(sh, "cargo test -p gdbstub_e2e --test=e2e")
            .env("GDBSTUB_E2E_ENV", &env_path)
            .run();

        let profiles = fs_err::read_dir(&test_profiles)?
            .map(|entry| Ok(entry?.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        let merged = dir.join("merged.profdata");
        cmd!(sh, "{profdata} merge -sparse {profiles...} -o {merged}")
            .quiet()
            .run()?;

        let (first, rest) = binaries.split_first().context("cargo built no binaries")?;
        let mut args = vec![
            format!("-instr-profile={}", merged.display()),
            first.clone(),
        ];
        args.extend(rest.iter().map(|binary| format!("-object={binary}")));
        let args = &args;
        let src = ctx.root.join("src");

        // `llvm-cov` lists files in whatever order it's given them, which for a
        // directory is the order that the filesystem returns them in
        let lcov = cmd!(sh, "{cov} export --format=lcov {args...} {src}")
            .quiet()
            .read()?;
        let mut files: Vec<&str> = lcov
            .lines()
            .filter_map(|line| line.strip_prefix("SF:"))
            .collect();
        files.sort_unstable();
        let files = &files;

        cmd!(
            sh,
            "{cov} report -show-region-summary=false -show-branch-summary=false {args...} {files...}"
        )
        .run()?;
        if self.html {
            cmd!(
                sh,
                "{cov} show --format=html --output-dir={html} {args...} {files...}"
            )
            .quiet()
            .run()?;
        }

        // source files that define functions, yet aren't in the report
        let missing = {
            // a `fn` that gets to a `{` before any `;`. `[...]` is skipped, as
            // `;` also shows up in array types, e.g: `[u8; 4]`
            let has_function_body = Regex::new(r"\bfn (?:\[[^\]]*\]|[^;{\[])*\{")?;
            let mut missing = vec![];
            let mut dirs = vec![src.clone()];
            while let Some(dir) = dirs.pop() {
                for entry in fs_err::read_dir(dir)? {
                    let path = entry?.path();
                    if path.is_dir() {
                        dirs.push(path);
                    } else if path.extension().is_some_and(|ext| ext == "rs")
                        && !files.iter().any(|file| Path::new(file) == path)
                    {
                        // trait methods without a default implementation don't
                        // count, as there's no code to cover
                        let source = fs_err::read_to_string(&path)?;
                        let code: Vec<&str> = source
                            .lines()
                            .filter(|line| !line.trim_start().starts_with("//"))
                            .collect();
                        if has_function_body.is_match(&code.join("\n")) {
                            missing.push(path);
                        }
                    }
                }
            }
            missing.sort();
            missing
        };
        if !missing.is_empty() {
            println!("\nFiles with functions that are missing from the report altogether:");
            for file in missing {
                println!("  {}", file.strip_prefix(&ctx.root)?.display());
            }
        }

        println!("\n{}", LIMITATION.trim());
        if self.html {
            println!("HTML report: {}", html.join("index.html").display());
        }

        tests.context("tests failed (see above)")
    }
}
