//! Logger that shows errors and warnings as annotations when running as part of
//! a GitHub Actions workflow, and in color everywhere else.

use log::Level;
use std::io::Write;

/// Initialize the logger. Shows `info` and up, unless `env_var` says otherwise.
pub fn init(env_var: &str) {
    let in_ci = std::env::var_os("GITHUB_ACTIONS").is_some();

    env_logger::Builder::new()
        .filter_level(log::LevelFilter::Info)
        .parse_env(env_var)
        .format(move |f, record| {
            let msg = record.args().to_string();
            let msg = if in_ci {
                // See <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands>
                let command = match record.level() {
                    Level::Error => Some("error"),
                    Level::Warn => Some("warning"),
                    Level::Info => None,
                    Level::Debug | Level::Trace => Some("debug"),
                };
                match command {
                    Some(command) => {
                        // see <https://github.com/orgs/community/discussions/26288#discussioncomment-3251220>
                        let msg = msg
                            .replace('%', "%25")
                            .replace('\r', "%0D")
                            .replace('\n', "%0A");
                        format!("::{command}::{msg}")
                    }
                    None => msg,
                }
            } else {
                let color = match record.level() {
                    Level::Error => Some("\x1b[0;31m"), // red
                    Level::Warn => Some("\x1b[0;33m"),  // yellow
                    Level::Info => None,
                    Level::Debug => Some("\x1b[0;36m"), // cyan
                    Level::Trace => Some("\x1b[0;35m"), // purple
                };
                match color {
                    Some(color) => format!("{color}{msg}\x1b[0m"),
                    None => msg,
                }
            };
            writeln!(f, "{msg}")
        })
        .init()
}
