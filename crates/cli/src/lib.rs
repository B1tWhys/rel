//! The terminal front end of sstack, run interactively or for a single prompt.
//!
//! Sessions, Providers, tools and the agent loop are in [`sstack`].

mod describe;
mod headless;
mod tui;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use sstack::open_session::LATEST;
use sstack::running_harness::{self, Binary};
use sstack::session;

/// A coding agent that improves itself.
#[derive(Debug, Parser)]
#[command(name = "sstack")]
struct Args {
    /// Run one prompt without interaction. Shell commands are denied.
    #[arg(short, long)]
    prompt: Option<String>,
    /// Connection to run on, instead of the one the Session last ran on or the default in
    /// settings. Sessions started in this run use it too, and each keeps it.
    #[arg(long)]
    connection: Option<String>,
    /// Model to use, instead of the one the Connection names in settings.
    #[arg(long)]
    model: Option<String>,
    /// Resume a Session by id, or the newest one if no id is given.
    #[arg(long, num_args = 0..=1, default_missing_value = LATEST)]
    resume: Option<String>,
    /// Run in a Scratch Session, which has no project and only web tools. With `--resume`, resumes
    /// that Scratch Session by id; without, reuses the newest blank one or starts a new one.
    #[arg(long)]
    scratch: bool,
    /// Rebuild the Harness Source from its main checkout and relaunch this interface, without
    /// opening a Session first.
    #[arg(long)]
    rebuild: bool,
}

/// The binary a Rebuild builds and relaunches into, which is this one.
const HARNESS: Binary = Binary {
    package: env!("CARGO_PKG_NAME"),
    name: "sstack",
};

impl Args {
    /// Returns the arguments that bring a rebuilt harness back to the Session stored at
    /// `session`, with the same model as this run. Each Session keeps its own Connection, so the
    /// Connection this run was asked for is not passed on.
    fn relaunch(&self, session: &Path) -> Vec<String> {
        let mut relaunch = vec!["--resume".to_owned(), session::session_id(session)];
        if let Some(model) = &self.model {
            relaunch.extend(["--model".to_owned(), model.clone()]);
        }
        relaunch
    }
}

/// Runs the mode the arguments ask for.
async fn run(args: Args) -> Result<ExitCode> {
    if args.rebuild {
        let plan = RebuildPlan {
            source: running_harness::main_source_to_build(),
            relaunch_args: args_without(std::env::args().skip(1), "--rebuild"),
        };
        return rebuild_with(
            plan,
            |source| running_harness::build_harness(HARNESS, source),
            running_harness::relaunch_into,
        )
        .await;
    }
    match args.prompt.as_deref() {
        Some(prompt) => headless::run(&args, prompt).await,
        None => tui::run(&args).await,
    }
}

/// What a Rebuild from the command line builds and how it relaunches.
struct RebuildPlan {
    /// The main checkout to build.
    source: PathBuf,
    /// The arguments for the relaunched binary, without the `--rebuild` that asked for it.
    relaunch_args: Vec<String>,
}

/// Builds `plan.source` with `build`, then replaces this process with the built binary, started
/// with `plan.relaunch_args`, as `relaunch` does. Returns why the relaunch could not happen,
/// which is the only way this returns.
async fn rebuild_with<F, Fut>(
    plan: RebuildPlan,
    build: F,
    relaunch: impl FnOnce(&Path, &[String]) -> std::io::Error,
) -> Result<ExitCode>
where
    F: FnOnce(PathBuf) -> Fut,
    Fut: Future<Output = Result<PathBuf, String>>,
{
    let binary = build(plan.source).await.map_err(anyhow::Error::msg)?;
    let failure = relaunch(&binary, &plan.relaunch_args);
    Err(anyhow::Error::msg(format!(
        "could not relaunch into {}: {failure}",
        binary.display()
    )))
}

/// Returns the arguments in `args` without any equal to `flag`.
fn args_without(args: impl Iterator<Item = String>, flag: &str) -> Vec<String> {
    args.filter(|argument| argument != flag).collect()
}

/// Runs sstack with the process's arguments and reports how it went.
///
/// # Panics
///
/// Panics if the async runtime cannot start.
#[tokio::main]
pub async fn run_from_command_line() -> ExitCode {
    report(run(Args::parse()).await)
}

/// Prints a failure and returns the matching exit code.
fn report(result: Result<ExitCode>) -> ExitCode {
    result.unwrap_or_else(|error| {
        eprintln!("error: {error}");
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    /// Parses `cli` as if it followed the program name on the command line.
    pub fn args(cli: &[&str]) -> Args {
        Args::parse_from(std::iter::once("sstack").chain(cli.iter().copied()))
    }

    #[test]
    fn resume_accepts_an_id_or_means_the_newest() {
        assert_eq!(args(&["--resume"]).resume.as_deref(), Some(LATEST));
        assert_eq!(args(&["--resume", "12"]).resume.as_deref(), Some("12"));
        assert_eq!(args(&[]).resume, None);
    }

    #[test]
    fn scratch_can_be_asked_for() {
        assert!(!args(&[]).scratch);
        assert!(args(&["--scratch"]).scratch);
    }

    #[test]
    fn rebuild_can_be_asked_for() {
        assert!(!args(&[]).rebuild);
        assert!(args(&["--rebuild"]).rebuild);
    }

    #[test]
    fn relaunch_arguments_drop_the_rebuild_flag() {
        let args = args_without(
            [
                "--resume".to_owned(),
                "5".to_owned(),
                "--rebuild".to_owned(),
            ]
            .into_iter(),
            "--rebuild",
        );
        assert_eq!(args, ["--resume", "5"]);
    }

    #[tokio::test]
    async fn rebuilding_relaunches_into_the_built_binary() {
        let plan = RebuildPlan {
            source: PathBuf::from("/src"),
            relaunch_args: vec!["--resume".to_owned()],
        };
        let outcome = rebuild_with(
            plan,
            |_source| async { Ok(PathBuf::from("/built/sstack")) },
            |binary, relaunch| {
                assert_eq!(binary, Path::new("/built/sstack"));
                assert_eq!(relaunch, ["--resume"]);
                std::io::Error::new(std::io::ErrorKind::NotFound, "exec failed")
            },
        )
        .await;

        let failure = outcome.unwrap_err().to_string();
        assert!(
            failure.contains("could not relaunch into /built/sstack"),
            "{failure}"
        );
        assert!(failure.contains("exec failed"), "{failure}");
    }

    #[tokio::test]
    async fn rebuilding_stops_if_the_build_fails() {
        let plan = RebuildPlan {
            source: PathBuf::from("/src"),
            relaunch_args: Vec::new(),
        };
        let outcome = rebuild_with(
            plan,
            |_source| async { Err("build broke".to_owned()) },
            |_, _| panic!("relaunch should not run"),
        )
        .await;

        assert_eq!(outcome.unwrap_err().to_string(), "build broke");
    }

    #[test]
    fn relaunching_keeps_the_session_and_model_but_not_the_connection() {
        let plain = args(&[]).relaunch(Path::new("/s/123.jsonl"));
        assert_eq!(plain, ["--resume", "123"]);
        let chosen = args(&["--connection", "work", "--model", "m"]);
        assert_eq!(
            chosen.relaunch(Path::new("/s/123.jsonl")),
            ["--resume", "123", "--model", "m"]
        );
    }

    #[test]
    fn failures_exit_unsuccessfully() {
        let failure = format!("{:?}", ExitCode::FAILURE);
        assert_eq!(format!("{:?}", report(Err(anyhow!("boom")))), failure);
    }
}
