use std::io;
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::process::Command;

use super::parse_input;
use super::project::Project;
use sstack::connection::ToolSpec;
use sstack::tools::{Tool, ToolError};
use sstack::workspace::{REPOSITORY_ENV, is_protected};

/// How long a command may run before it is stopped.
const TIMEOUT: Duration = Duration::from_mins(10);
/// The most output to return to the model from one command.
const MAX_OUTPUT_CHARS: usize = 30_000;

/// The git subcommands the tool runs without asking.
const ALLOWED: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "branch",
    "rev-parse",
    "ls-files",
    "add",
    "commit",
];

/// The names that a pathspec must never include, so a git command cannot reach what the file
/// tools hide from the model.
const EXCLUDED_NAMES: &[&str] = &[".git", ".sstack", ".env", ".env.*"];

/// The global git options that could point a command at another repository or run a configured
/// program, which the tool refuses even on an allowed subcommand.
const DANGEROUS_LONG_OPTIONS: &[&str] = &[
    "--config-env",
    "--git-common-dir",
    "--git-dir",
    "--namespace",
    "--paginate",
    "--work-tree",
];

/// The tool for running safe git commands on the host without asking, so the agent can see and
/// record its work while the person approves only the commands that can reach outside the
/// Workspace or destroy work.
pub(super) struct Git {
    /// The project commands run in.
    project: Arc<Project>,
    /// Environment variables withheld from commands run on the host.
    secret_env: Vec<String>,
}

impl Git {
    /// Creates the tool for `project`.
    pub(super) fn new(project: Arc<Project>, secret_env: Vec<String>) -> Self {
        Self {
            project,
            secret_env,
        }
    }

    /// Runs `args`, which [`plan`] has already found safe, and returns what git printed.
    async fn run_git(&self, args: &[String]) -> Result<String, ToolError> {
        let output = self.finish(self.command(args).output()).await?;
        render(&output)
    }

    /// Builds a git process on the host, without starting it.
    fn command(&self, args: &[String]) -> Command {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(self.project.root())
            .stdin(Stdio::null())
            .kill_on_drop(true);
        for name in REPOSITORY_ENV {
            command.env_remove(name);
        }
        for name in &self.secret_env {
            command.env_remove(name);
        }
        command
    }

    /// Waits for a command's output for up to [`TIMEOUT`].
    async fn finish(
        &self,
        output: impl Future<Output = io::Result<Output>>,
    ) -> Result<Output, ToolError> {
        match tokio::time::timeout(TIMEOUT, output).await {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(error)) => Err(ToolError::Failed(format!("failed to start git: {error}"))),
            Err(_) => Err(ToolError::Failed(format!("timed out after {TIMEOUT:?}"))),
        }
    }

    /// Refuses to commit while the index holds a Protected Path, which the model could not have
    /// staged through its own tools but may have inherited in the Workspace.
    async fn ensure_no_protected_staged(&self) -> Result<(), ToolError> {
        let args = ["diff", "--cached", "--name-only", "-z"].map(str::to_owned);
        let output = self.finish(self.command(&args).output()).await?;
        if !output.status.success() {
            return Err(ToolError::Failed(combined(&output).trim().to_owned()));
        }
        let names = String::from_utf8_lossy(&output.stdout);
        if names.split('\0').any(|name| is_protected(Path::new(name))) {
            return Err(ToolError::Failed(
                "refusing to commit a Protected Path; unstage it first".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Decides whether `args` may run without asking, returning the command to run with the paths the
/// file tools hide excluded from every path it could touch.
fn plan(args: &[String]) -> Result<Vec<String>, ToolError> {
    let subcommand = args.first().filter(|sub| !sub.is_empty()).ok_or_else(|| {
        ToolError::Failed("give the git subcommand as the first argument".to_owned())
    })?;
    if !ALLOWED.contains(&subcommand.as_str()) {
        return Err(needs_approval(subcommand, ""));
    }
    reject_dangerous_globals(args)?;
    match subcommand.as_str() {
        "branch" => check_branch(args)?,
        "commit" => check_commit(args)?,
        "rev-parse" => reject_protected_pathspecs(args)?,
        "status" | "diff" | "log" | "show" | "ls-files" | "add" => {
            reject_options(subcommand, args)?;
            reject_protected_pathspecs(args)?;
            if matches!(subcommand.as_str(), "diff" | "show") {
                reject_object_specs(args)?;
            }
            let protect_content = matches!(subcommand.as_str(), "diff" | "log" | "show");
            return Ok(expanded(args, protect_content));
        }
        _ => unreachable!("ALLOWED names every subcommand this arm reaches"),
    }
    Ok(args.to_vec())
}

/// Returns the command with git's content-converting and paging options turned off and the
/// Protected Path names excluded, for a subcommand that takes pathspecs.
fn expanded(args: &[String], protect_content: bool) -> Vec<String> {
    let mut expanded = args.to_vec();
    if protect_content {
        let separator = expanded
            .iter()
            .position(|arg| arg == "--")
            .unwrap_or(expanded.len());
        expanded.insert(separator, "--no-textconv".to_owned());
        expanded.insert(separator, "--no-ext-diff".to_owned());
    }
    if !expanded.iter().any(|arg| arg == "--") {
        expanded.push("--".to_owned());
    }
    expanded.extend(
        EXCLUDED_NAMES
            .iter()
            .map(|name| format!(":(exclude){name}")),
    );
    expanded
}

/// Refuses the global options that could take a git command somewhere else or make it run a
/// configured program.
fn reject_dangerous_globals(args: &[String]) -> Result<(), ToolError> {
    for arg in args.iter().skip(1) {
        if is_dangerous_global(arg) {
            return Err(needs_approval(&args[0], arg));
        }
    }
    Ok(())
}

/// Returns whether `arg` is one of the global options that could point git somewhere else or make
/// it run a configured program.
fn is_dangerous_global(arg: &str) -> bool {
    let long = DANGEROUS_LONG_OPTIONS
        .iter()
        .any(|option| arg == *option || arg.starts_with(&format!("{option}=")));
    let short = (arg.starts_with("-c") || arg.starts_with("-C")) && !arg.starts_with("--");
    long || short
}

/// Refuses a command that names a Protected Path as a pathspec, which the appended excludes
/// would hide but would still be a surprising way to ask for what the model may not touch.
fn reject_protected_pathspecs(args: &[String]) -> Result<(), ToolError> {
    if let Some(arg) = non_option_args(args).find(|arg| protected_pathspec(arg)) {
        return Err(needs_approval(&args[0], arg));
    }
    Ok(())
}

/// Refuses a `rev:path` argument, which would read one file straight out of git's objects and
/// bypass both the Workspace and the pathspec excludes.
fn reject_object_specs(args: &[String]) -> Result<(), ToolError> {
    if let Some(arg) = non_option_args(args).find(|arg| arg.contains(':')) {
        return Err(needs_approval(&args[0], arg));
    }
    Ok(())
}

/// Returns the non-option arguments, where git puts revisions and pathspecs. A `--` separator is
/// kept, because pathspecs after it still matter.
fn non_option_args(args: &[String]) -> impl Iterator<Item = &str> {
    args.iter()
        .skip(1)
        .filter(|arg| !is_option(arg))
        .map(String::as_str)
}

/// Returns whether `arg` is a command-line option, as opposed to a revision, path or `--`.
fn is_option(arg: &str) -> bool {
    arg.starts_with('-') && arg != "-" && arg != "--"
}

/// Returns whether `arg`, which is not an option, names a Protected Path after any pathspec magic
/// or `rev:path` prefix is removed.
fn protected_pathspec(arg: &str) -> bool {
    is_protected(Path::new(path_part(arg)))
}

/// Returns the path part of `arg`: after pathspec magic, or after the colon in a `rev:path`.
fn path_part(arg: &str) -> &str {
    if let Some(rest) = arg.strip_prefix(":(") {
        rest.split_once(')').map_or(rest, |(_, path)| path)
    } else if let Some(path) = arg.strip_prefix(":/") {
        path
    } else {
        arg.rsplit_once(':').map_or(arg, |(_, path)| path)
    }
}

/// Refuses the options that would make an allowed subcommand read outside the Workspace, run a
/// configured program, open an editor, or destroy work.
fn reject_options(subcommand: &str, args: &[String]) -> Result<(), ToolError> {
    let denied: &[&str] = match subcommand {
        "status" | "ls-files" => &["--ignored"],
        "diff" => &["--ext-diff", "--no-index", "--output", "--textconv", "-o"],
        "log" => &["--ext-diff", "--line-range", "--textconv", "-L"],
        "show" => &["--ext-diff", "--textconv"],
        "add" => &[
            "--edit",
            "--force",
            "--interactive",
            "--patch",
            "--renormalize",
            "-e",
            "-f",
            "-i",
            "-p",
        ],
        _ => &[],
    };
    for arg in args.iter().skip(1) {
        if denied.iter().any(|option| matches_option(arg, option)) {
            return Err(needs_approval(subcommand, arg));
        }
    }
    Ok(())
}

/// Returns whether `arg` is the option `option`, or that option with its value attached.
fn matches_option(arg: &str, option: &str) -> bool {
    if let Some(long) = option.strip_prefix("--") {
        arg == option || arg.starts_with(&format!("--{long}="))
    } else {
        arg == option || (arg.starts_with(option) && !arg.starts_with("--"))
    }
}

/// Allows only the forms of `git branch` that list branches or name the current one, none of
/// which can change a branch.
fn check_branch(args: &[String]) -> Result<(), ToolError> {
    const FORMS: &[&[&str]] = &[
        &[],
        &["--all"],
        &["--list"],
        &["--remotes"],
        &["--show-current"],
        &["--verbose"],
        &["-a"],
        &["-r"],
        &["-v"],
        &["-vv"],
    ];
    let tail = &args[1..];
    let listing = FORMS
        .iter()
        .any(|form| tail.iter().map(String::as_str).eq(form.iter().copied()));
    if listing {
        Ok(())
    } else {
        Err(needs_approval("branch", &tail.join(" ")))
    }
}

/// How far a commit's message has been given.
#[derive(Debug, Default, PartialEq, Eq)]
enum Message {
    /// No message option has been seen.
    #[default]
    Missing,
    /// A `-m` or `--message` was seen, and the next argument is the message.
    Expected,
    /// The command carries a message of its own.
    Given,
}

/// The parts of a `git commit` call the tool needs to judge before running it.
#[derive(Default)]
struct CommitPlan {
    /// How far the commit's message has been given.
    message: Message,
    /// Whether the command amends the previous commit.
    amend: bool,
    /// Whether the command keeps the previous message when amending.
    no_edit: bool,
}

impl CommitPlan {
    /// Records one argument, or refuses it as something the git tool does not allow.
    fn take(&mut self, arg: &str) -> Result<(), ToolError> {
        if self.message == Message::Expected {
            self.message = Message::Given;
            return Ok(());
        }
        if takes_message_value(arg) {
            self.message = Message::Expected;
            return Ok(());
        }
        if carries_message(arg) {
            self.message = Message::Given;
            return Ok(());
        }
        if is_commit_flag(arg) {
            self.amend |= arg == "--amend";
            self.no_edit |= arg == "--no-edit";
            return Ok(());
        }
        Err(needs_approval("commit", arg))
    }

    /// Returns whether the command has enough to commit without opening an editor.
    fn has_message(&self) -> bool {
        self.message == Message::Given || (self.amend && self.no_edit)
    }

    /// Checks that the command is complete enough to run.
    fn finish(&self) -> Result<(), ToolError> {
        if self.message == Message::Expected {
            return Err(ToolError::Failed(
                "`git commit -m` needs the message after it".to_owned(),
            ));
        }
        if !self.has_message() {
            return Err(ToolError::Failed(
                "give `git commit` a message with -m, or use --amend --no-edit".to_owned(),
            ));
        }
        Ok(())
    }
}

/// The commit flags the tool allows, none of which read a file, bypass hooks, or open an editor.
const COMMIT_FLAGS: &[&str] = &[
    "--allow-empty",
    "--amend",
    "--dry-run",
    "--no-edit",
    "--no-signoff",
    "--quiet",
    "--reset-author",
    "--signoff",
    "-q",
    "-s",
];

/// Returns whether `arg` is a message option whose message is the next argument.
fn takes_message_value(arg: &str) -> bool {
    arg == "--message" || arg == "-m"
}

/// Returns whether `arg` is a message option with the message attached.
fn carries_message(arg: &str) -> bool {
    arg.starts_with("--message=") || (arg.starts_with("-m") && !arg.starts_with("--"))
}

/// Returns whether `arg` is one of the commit flags the tool allows.
fn is_commit_flag(arg: &str) -> bool {
    COMMIT_FLAGS.contains(&arg)
}

/// Allows commits with a message, or an amend that keeps the message, and refuses the commit
/// forms that read a message from a file, bypass hooks, take pathspecs, or open an editor.
fn check_commit(args: &[String]) -> Result<(), ToolError> {
    let mut plan = CommitPlan::default();
    for arg in args.iter().skip(1) {
        plan.take(arg)?;
    }
    plan.finish()
}

/// Returns the error that tells the model to ask for approval through the `bash` tool.
fn needs_approval(subcommand: &str, shown: &str) -> ToolError {
    let command = if shown.is_empty() {
        format!("git {subcommand}")
    } else {
        format!("git {subcommand} {shown}")
    };
    ToolError::Failed(format!(
        "`{command}` needs approval; run it with the bash tool and set unsandboxed to true"
    ))
}

/// Returns everything a finished command printed.
fn combined(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!("{stdout}{stderr}")
}

/// Turns a finished command into model-facing output, or an error if it failed.
fn render(output: &Output) -> Result<String, ToolError> {
    let text = truncate(&combined(output));
    if output.status.success() {
        Ok(text)
    } else {
        Err(ToolError::Failed(format!("{}\n{text}", output.status)))
    }
}

/// Keeps the end of long output, where errors and summaries usually are.
fn truncate(text: &str) -> String {
    let total = text.chars().count();
    if total <= MAX_OUTPUT_CHARS {
        return text.to_owned();
    }
    let tail: String = text.chars().skip(total - MAX_OUTPUT_CHARS).collect();
    format!(
        "... {} characters omitted\n{tail}",
        total - MAX_OUTPUT_CHARS
    )
}

/// The input to the `git` tool.
#[derive(Deserialize)]
struct GitInput {
    /// The git subcommand and its arguments, without the leading `git`.
    args: Vec<String>,
}

#[async_trait]
impl Tool for Git {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "git".into(),
            description: "Run a safe git command in the project without asking. Use it for \
                status, diff, log, show, branch, rev-parse, ls-files, add and commit. Commands \
                that can reach outside the project or destroy work, such as push, fetch, reset \
                and clean, are refused; run those with the bash tool and unsandboxed true."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "args": {
                        "type": "array",
                        "items": {"type": "string"},
                        "description": "Git subcommand and arguments, without the leading git"
                    }
                },
                "required": ["args"]
            }),
        }
    }

    async fn run(&self, input: Value) -> Result<String, ToolError> {
        let input: GitInput = parse_input(input)?;
        let args = plan(&input.args)?;
        if input.args.first().is_some_and(|sub| sub == "commit") {
            self.ensure_no_protected_staged().await?;
        }
        self.run_git(&args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use sstack::workspace::test_support::repository;
    use std::fs;
    use std::process::Command as StdCommand;

    /// A repository with one commit and the tool running in it.
    fn repo() -> (tempfile::TempDir, Git) {
        let dir = tempfile::tempdir().unwrap();
        repository(dir.path());
        let project = Arc::new(Project::new(dir.path()).unwrap());
        (dir, Git::new(project, vec![]))
    }

    /// Runs git directly in `root`, returning what it printed, for checking what the tool did.
    fn git_output(root: &Path, args: &[&str]) -> String {
        let output = host_git(root).args(args).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Returns a git process in `root`, unaffected by any hook sstack runs under.
    fn host_git(root: &Path) -> StdCommand {
        let mut command = StdCommand::new("git");
        command.arg("-C").arg(root);
        for name in REPOSITORY_ENV {
            command.env_remove(name);
        }
        command
    }

    /// Commits a file named `name` holding `content`, using git directly.
    fn commit(root: &Path, name: &str, content: &str) {
        fs::write(root.join(name), content).unwrap();
        assert!(
            host_git(root)
                .args(["add", name])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            host_git(root)
                .args(["commit", "-q", "-m", name])
                .status()
                .unwrap()
                .success()
        );
    }

    #[tokio::test]
    async fn safe_commands_run_without_an_approver() {
        let (dir, tool) = repo();
        commit(dir.path(), "a.txt", "one");

        let branch = tool
            .run(json!({"args": ["rev-parse", "--abbrev-ref", "HEAD"]}))
            .await
            .unwrap();
        let log = tool
            .run(json!({"args": ["log", "--oneline"]}))
            .await
            .unwrap();

        assert_eq!(branch, "main\n");
        assert!(log.contains("a.txt"), "{log}");
    }

    #[tokio::test]
    async fn commands_that_can_reach_outside_or_destroy_work_are_refused() {
        let (_dir, tool) = repo();
        for args in [
            vec!["push"],
            vec!["fetch"],
            vec!["clean", "-fd"],
            vec!["reset", "--hard", "HEAD"],
        ] {
            let error = tool
                .run(json!({"args": args}))
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("needs approval"), "{error}");
            assert!(error.contains("unsandboxed to true"), "{error}");
        }
    }

    #[tokio::test]
    async fn protected_paths_stay_out_of_read_only_output() {
        let (dir, tool) = repo();
        commit(dir.path(), ".env", "SECRET");
        commit(dir.path(), "a.txt", "one");
        fs::create_dir(dir.path().join(".sstack")).unwrap();
        commit(dir.path(), ".sstack/notes", "hidden");
        fs::write(dir.path().join(".env"), "SECRET\nchanged").unwrap();
        fs::write(dir.path().join(".sstack/notes"), "hidden\nchanged").unwrap();
        fs::write(dir.path().join("a.txt"), "one\nchanged").unwrap();
        fs::write(dir.path().join(".env.local"), "also secret").unwrap();

        let outputs = [
            tool.run(json!({"args": ["status", "--porcelain"]}))
                .await
                .unwrap(),
            tool.run(json!({"args": ["diff"]})).await.unwrap(),
            tool.run(json!({"args": ["log", "-p"]})).await.unwrap(),
            tool.run(json!({"args": ["ls-files"]})).await.unwrap(),
            tool.run(json!({"args": ["show", "HEAD"]})).await.unwrap(),
        ];

        for output in &outputs {
            assert!(!output.contains(".env"), "{output}");
            assert!(!output.contains("SECRET"), "{output}");
            assert!(!output.contains(".sstack"), "{output}");
            assert!(!output.contains("hidden"), "{output}");
        }
        let status = &outputs[0];
        assert!(status.contains("a.txt"), "{status}");
    }

    #[tokio::test]
    async fn add_never_stages_protected_paths() {
        let (dir, tool) = repo();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        fs::write(dir.path().join(".env"), "SECRET").unwrap();

        tool.run(json!({"args": ["add", "."]})).await.unwrap();

        let staged = git_output(dir.path(), &["diff", "--cached", "--name-only"]);
        assert!(staged.contains("a.txt"), "{staged}");
        assert!(!staged.contains(".env"), "{staged}");
    }

    #[tokio::test]
    async fn commit_refuses_a_staged_protected_path() {
        let (dir, tool) = repo();
        fs::write(dir.path().join(".env"), "SECRET").unwrap();
        assert!(
            host_git(dir.path())
                .args(["add", ".env"])
                .status()
                .unwrap()
                .success()
        );

        let error = tool
            .run(json!({"args": ["commit", "-m", "bad"]}))
            .await
            .unwrap_err()
            .to_string();

        assert!(error.contains("Protected Path"), "{error}");
        let log = git_output(dir.path(), &["log", "--format=%s"]);
        assert!(!log.contains("bad"), "{log}");
    }

    #[tokio::test]
    async fn commit_accepts_a_message_and_amends_keep_the_message() {
        let (dir, tool) = repo();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        tool.run(json!({"args": ["add", "a.txt"]})).await.unwrap();
        tool.run(json!({"args": ["commit", "-m", "work"]}))
            .await
            .unwrap();

        let log = git_output(dir.path(), &["log", "--format=%s"]);
        assert!(log.contains("work"), "{log}");

        fs::write(dir.path().join("a.txt"), "two").unwrap();
        tool.run(json!({"args": ["add", "a.txt"]})).await.unwrap();
        tool.run(json!({"args": ["commit", "--amend", "--no-edit"]}))
            .await
            .unwrap();
        let log = git_output(dir.path(), &["log", "--format=%s"]);
        assert_eq!(log.lines().filter(|line| line.contains("work")).count(), 1);
    }

    #[tokio::test]
    async fn commit_refuses_message_files_and_hook_bypasses() {
        let (_dir, tool) = repo();
        for args in [
            vec!["commit", "-F", "message.txt"],
            vec!["commit", "--no-verify", "-m", "x"],
            vec!["commit", "--file=message.txt"],
        ] {
            let error = tool
                .run(json!({"args": args}))
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("needs approval"), "{error}");
        }

        let missing = tool
            .run(json!({"args": ["commit", "-m"]}))
            .await
            .unwrap_err()
            .to_string();
        assert!(missing.contains("needs the message"), "{missing}");
    }

    #[tokio::test]
    async fn branch_only_lists_and_names_the_current_branch() {
        let (_dir, tool) = repo();
        assert_eq!(
            tool.run(json!({"args": ["branch", "--show-current"]}))
                .await
                .unwrap(),
            "main\n"
        );
        let listing = tool.run(json!({"args": ["branch"]})).await.unwrap();
        assert!(listing.contains("main"), "{listing}");

        for args in [vec!["branch", "new"], vec!["branch", "-d", "main"]] {
            let error = tool
                .run(json!({"args": args}))
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("needs approval"), "{error}");
        }
    }

    #[tokio::test]
    async fn object_specs_and_outside_diffs_are_refused() {
        let (dir, tool) = repo();
        commit(dir.path(), "a.txt", "one");

        for args in [
            vec!["show", "HEAD:a.txt"],
            vec!["show", "HEAD:.env"],
            vec!["diff", "--no-index", "a.txt", "b.txt"],
        ] {
            let error = tool
                .run(json!({"args": args}))
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("needs approval"), "{error}");
        }
    }

    #[tokio::test]
    async fn a_failing_command_is_an_error_that_keeps_its_output() {
        let (_dir, tool) = repo();
        let error = tool
            .run(json!({"args": ["log", "--definitely-not-an-option"]}))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("definitely-not-an-option"));
    }

    #[test]
    fn long_output_keeps_its_tail() {
        let long = format!("{}end", "x".repeat(MAX_OUTPUT_CHARS));
        let short = truncate(&long);
        assert!(short.starts_with("... 3 characters omitted\n"));
        assert!(short.ends_with("end"));
        assert_eq!(
            short.chars().count(),
            "... 3 characters omitted\n".chars().count() + MAX_OUTPUT_CHARS
        );
        assert_eq!(truncate("short"), "short");
    }

    #[test]
    fn validation_functions_reject_dangerous_options_and_paths() {
        for arg in [
            "-c",
            "-C",
            "--git-dir",
            "--git-dir=/x",
            "--config-env=x=y",
            "--paginate",
        ] {
            assert!(is_dangerous_global(arg), "{arg}");
        }
        for arg in ["--no-pager", "--color", "HEAD", "-m"] {
            assert!(!is_dangerous_global(arg), "{arg}");
        }

        for arg in ["--porcelain", "-m"] {
            assert!(is_option(arg), "{arg}");
        }
        for arg in ["HEAD", "-", "--", ""] {
            assert!(!is_option(arg), "{arg}");
        }

        assert!(matches_option("--output", "--output"));
        assert!(matches_option("--output=x", "--output"));
        assert!(matches_option("-ofile", "-o"));
        assert!(!matches_option("--output-indicator", "--output"));

        assert!(carries_message("--message=work"));
        assert!(carries_message("-mwork"));
        assert!(carries_message("-m"));
        assert!(!carries_message("--message"));

        for (subcommand, arg) in [
            ("status", "--ignored"),
            ("ls-files", "--ignored"),
            ("log", "-L"),
            ("show", "--ext-diff"),
            ("add", "--force"),
        ] {
            let args = [subcommand.to_owned(), arg.to_owned()];
            assert!(
                reject_options(subcommand, &args).is_err(),
                "{subcommand} {arg}"
            );
        }

        assert!(reject_dangerous_globals(&["log".to_owned(), "--git-dir".to_owned()]).is_err());
        assert!(reject_protected_pathspecs(&["add".to_owned(), ".env".to_owned()]).is_err());
    }

    #[test]
    fn expanded_adds_exclusions_and_one_separator() {
        let with_separator = expanded(
            &["status".to_owned(), "--".to_owned(), "a.txt".to_owned()],
            false,
        );
        assert_eq!(
            with_separator
                .iter()
                .filter(|arg| arg.as_str() == "--")
                .count(),
            1
        );
        assert!(with_separator.iter().any(|arg| arg == ":(exclude).env"));

        let without_separator = expanded(&["status".to_owned()], false);
        assert!(without_separator.iter().any(|arg| arg == "--"));
        assert!(
            without_separator
                .iter()
                .any(|arg| arg == ":(exclude).sstack")
        );
    }

    #[test]
    fn commit_plan_tracks_messages_and_flags_separately() {
        let mut plan = CommitPlan::default();
        assert!(!plan.has_message());
        assert!(plan.finish().is_err());

        plan.take("-m").unwrap();
        assert_eq!(plan.message, Message::Expected);
        assert!(plan.finish().is_err());

        plan.take("work").unwrap();
        assert_eq!(plan.message, Message::Given);
        assert!(plan.take("a.txt").is_err());

        let mut amend = CommitPlan::default();
        amend.take("--amend").unwrap();
        assert!(amend.amend);
        assert!(!amend.no_edit);

        let mut no_edit = CommitPlan::default();
        no_edit.take("--no-edit").unwrap();
        assert!(!no_edit.amend);
        assert!(no_edit.no_edit);
        assert!(!no_edit.has_message());

        let mut amending = CommitPlan::default();
        amending.take("--amend").unwrap();
        amending.take("--no-edit").unwrap();
        assert!(amending.has_message());
        assert!(amending.finish().is_ok());
    }

    #[test]
    fn protected_pathspecs_are_recognized_through_magic_and_rev_path() {
        for path in [
            ".env",
            "sub/.env.local",
            "HEAD:.env",
            ":(top).env",
            ":(glob)**/.env",
        ] {
            assert!(protected_pathspec(path), "{path}");
        }
        for path in [
            "a.txt",
            "HEAD:src/main.rs",
            ":(top)src/main.rs",
            "main..HEAD",
        ] {
            assert!(!protected_pathspec(path), "{path}");
        }
    }
}
