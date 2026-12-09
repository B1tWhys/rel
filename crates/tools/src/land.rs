use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::Mutex;

use super::project::Project;
use sstack::connection::ToolSpec;
use sstack::protocol::{Answer, Choice, Question, ReportSender, Response, SessionReport, Verdict};
use sstack::tools::{Approver, Asker, CommandRequest, Tool, ToolError};
use sstack::workspace::{self, REPOSITORY_ENV};

/// How many times to try before giving up on a main branch that keeps moving.
const ATTEMPTS: usize = 3;
/// How long the checks may run. They can start from a cold build.
const HOOK_TIMEOUT: Duration = Duration::from_mins(30);
/// The most check output to return to the model.
const MAX_OUTPUT_CHARS: usize = 8_000;
/// Serializes landings across every Session in this process, so two cannot rebase and
/// fast-forward over each other, and queues waiting Sessions in order. The flock on [`LOCK_FILE`]
/// extends the same guarantee to Sessions in other Running Harnesses on the project.
static LAND_LOCK: Mutex<()> = Mutex::const_new(());
/// The file under the project's data directory whose flock serializes landings with other
/// Running Harnesses on the project, which [`LAND_LOCK`] cannot reach.
const LOCK_FILE: &str = "land.lock";

/// The tool that moves a worktree Session's commits onto the main branch, once the person
/// approves.
///
/// Rebasing and fast-forwarding fire no git hooks, so the checks run again on the rebased
/// result. Otherwise two changes that each pass could land as one that does not. The landing
/// also runs the pre-merge-commit hooks, which hold the checks too slow for every commit.
///
/// After a successful landing, the tool asks the person whether to archive the Session, and
/// reports a [`SessionReport::ArchiveRequested`] if they say so.
pub struct Land {
    /// The worktree the Session works in.
    pub worktree: Arc<Project>,
    /// The main checkout, which decides what the main branch is.
    pub main: PathBuf,
    /// Who decides whether the landing may happen.
    pub approver: Arc<dyn Approver>,
    /// Who answers the Question about archiving, if anyone is there to.
    pub asker: Option<Arc<dyn Asker>>,
    /// Where the tool reports a request to archive the Session once its Turn ends.
    pub reports: ReportSender,
    /// Environment variables withheld from the checks.
    pub secret_env: Vec<String>,
}

impl Land {
    /// Returns the branch to land on, which is whatever the main checkout has checked out.
    async fn target(&self) -> Result<String, ToolError> {
        let name = git(&self.main, &["symbolic-ref", "--short", "HEAD"]).await?;
        Ok(name.trim().to_owned())
    }

    /// Returns the Session's branch, which its Session Name may have renamed since the tool was
    /// made.
    async fn branch(&self) -> Result<String, ToolError> {
        let name = git(self.worktree.root(), &["branch", "--show-current"]).await?;
        Ok(name.trim().to_owned())
    }

    /// Refuses to go on with uncommitted changes, which a rebase would trip over and landing
    /// would leave behind.
    async fn require_clean(&self) -> Result<(), ToolError> {
        let status = git(self.worktree.root(), &["status", "--porcelain"]).await?;
        if status.trim().is_empty() {
            Ok(())
        } else {
            Err(ToolError::Failed(format!(
                "commit or discard these changes first:\n{status}"
            )))
        }
    }

    /// Returns whether the Session has commits that `target` does not.
    async fn has_commits(&self, target: &str) -> Result<bool, ToolError> {
        let range = format!("{target}..HEAD");
        let count = git(self.worktree.root(), &["rev-list", "--count", &range]).await?;
        Ok(count.trim() != "0")
    }

    /// Replays the Session's commits on top of `target`. A conflict leaves the worktree as it was,
    /// so the model can run the rebase itself and resolve it.
    async fn rebase(&self, target: &str) -> Result<(), ToolError> {
        let root = self.worktree.root();
        if git(root, &["rebase", target]).await.is_ok() {
            return Ok(());
        }
        let conflicts = git(root, &["diff", "--name-only", "--diff-filter=U"]).await?;
        git(root, &["rebase", "--abort"]).await?;
        Err(ToolError::Failed(format!(
            "rebasing onto {target} conflicts in:\n{conflicts}\nrun `git rebase {target}`, \
             resolve the conflicts, then land again"
        )))
    }

    /// Runs the project's checks on the worktree: first the per-commit checks, then the slower
    /// ones that run once per landing rather than on every commit.
    async fn check(&self) -> Result<(), ToolError> {
        self.run_hook("pre-commit").await?;
        self.run_hook("pre-merge-commit").await
    }

    /// Runs one of the project's git hooks on the worktree. A missing hook passes, so a checkout
    /// without the hooks installed can still land.
    async fn run_hook(&self, hook: &str) -> Result<(), ToolError> {
        let mut command = git_command(self.worktree.root());
        command.args(["hook", "run", "--ignore-missing", hook]);
        for name in &self.secret_env {
            command.env_remove(name);
        }
        let output = tokio::time::timeout(HOOK_TIMEOUT, command.output())
            .await
            .map_err(|_| ToolError::Failed(format!("the checks timed out after {HOOK_TIMEOUT:?}")))?
            .map_err(|error| ToolError::Failed(format!("failed to start git: {error}")))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(ToolError::Failed(format!(
                "the checks failed, so nothing landed:\n{}",
                tail(&combined(&output))
            )))
        }
    }

    /// Moves `target` up to the Session's commits on `branch`, returning false if it moved on
    /// while the checks ran, in which case it is left alone.
    async fn fast_forward(&self, target: &str, branch: &str) -> Result<bool, ToolError> {
        let ancestor = ["merge-base", "--is-ancestor", target, "HEAD"];
        if git(self.worktree.root(), &ancestor).await.is_err() {
            return Ok(false);
        }
        git(&self.main, &["merge", "-q", "--ff-only", branch]).await?;
        Ok(true)
    }

    /// Lands the Session's commits on `branch` onto `target`, starting again if it moves in the
    /// meantime.
    async fn land_on(&self, target: &str, branch: &str) -> Result<String, ToolError> {
        for _ in 0..ATTEMPTS {
            self.rebase(target).await?;
            self.check().await?;
            if self.fast_forward(target, branch).await? {
                return Ok(format!("landed {branch} on {target}"));
            }
        }
        Err(ToolError::Failed(format!(
            "{target} kept moving: try again in a moment"
        )))
    }

    /// Takes the project-wide landing lock, which reaches Sessions in other Running Harnesses on
    /// the project, and returns a guard whose drop releases it. The caller holds [`LAND_LOCK`]
    /// first, so Sessions in this process wait on the mutex in order rather than racing for the
    /// file. The operating system releases a dead process's flock, so a killed Harness cannot
    /// wedge landings.
    ///
    /// # Errors
    /// Fails when the lock file cannot be created or locked.
    async fn lock_project(&self) -> Result<File, ToolError> {
        let path = workspace::data_directory(&self.main).join(LOCK_FILE);
        tokio::task::spawn_blocking(move || {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let file = File::create(&path)?;
            file.lock()?;
            Ok::<File, std::io::Error>(file)
        })
        .await
        .map_err(|error| ToolError::Failed(format!("the landing lock was abandoned: {error}")))?
        .map_err(|error| ToolError::Failed(format!("failed to take the landing lock: {error}")))
    }

    /// Asks the person whether to archive the Session, if there is anyone to ask, and reports a
    /// [`SessionReport::ArchiveRequested`] when they pick the first choice.
    async fn offer_archive(&self, landed: String) -> String {
        let Some(asker) = &self.asker else {
            return landed;
        };
        let question = archive_question();
        let Response::Answered(answers) = asker.ask(vec![question]).await else {
            return landed;
        };
        if answers.first() == Some(&Answer::Choice(0)) {
            self.reports.send(SessionReport::ArchiveRequested);
            format!("{landed} (the Session will be archived when this Turn ends)")
        } else {
            landed
        }
    }
}

/// The Question the tool asks once a landing has succeeded, whose first choice asks the interface
/// to archive the Session once the Turn ends.
fn archive_question() -> Question {
    Question {
        header: "Archive".into(),
        text: "This Session's work is landed. Archive the Session once this Turn ends?".into(),
        choices: vec![
            Choice {
                label: "Archive now".into(),
                description: "Put this Session away when the Turn ends".into(),
            },
            Choice {
                label: "Keep working".into(),
                description: "Leave this Session open".into(),
            },
        ],
        recommended: Some(0),
    }
}

/// Returns everything a finished command printed.
fn combined(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!("{stdout}{stderr}")
}

/// Keeps the end of long output, where failures usually are.
fn tail(text: &str) -> String {
    let total = text.chars().count();
    text.chars()
        .skip(total.saturating_sub(MAX_OUTPUT_CHARS))
        .collect()
}

/// Returns a git process ready to run in `directory`, unaffected by any hook sstack runs under.
fn git_command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    command
}

/// Runs git in `directory`, returning what it printed.
async fn git(directory: &Path, args: &[&str]) -> Result<String, ToolError> {
    let mut command = git_command(directory);
    let output = command
        .args(args)
        .output()
        .await
        .map_err(|error| ToolError::Failed(format!("failed to start git: {error}")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(ToolError::Failed(combined(&output).trim().to_owned()))
    }
}

#[async_trait]
impl Tool for Land {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "land".into(),
            description: "Move this Session's commits onto the main branch: rebases them, runs \
                          all of the project's checks itself on the rebased result (formatting, \
                          clippy, rustdoc, the test suite, coverage, CRAP scores, and mutation \
                          testing), then fast-forwards. Never pushes. The user approves each \
                          landing. After a successful landing, asks whether to archive the \
                          Session once the Turn ends."
                .into(),
            input_schema: json!({"type": "object", "properties": {}}),
        }
    }

    async fn run(&self, _input: Value) -> Result<String, ToolError> {
        self.require_clean().await?;
        let target = self.target().await?;
        if !self.has_commits(&target).await? {
            return Ok(format!("nothing to land: {target} has everything"));
        }
        let branch = self.branch().await?;
        let request = CommandRequest {
            command: format!("land {branch} onto {target}"),
            note: None,
            can_run_in_sandbox: false,
        };
        match self.approver.approve(&request).await {
            Verdict::Allow => {
                let landed = {
                    let _landing = LAND_LOCK.lock().await;
                    let _project = self.lock_project().await?;
                    self.land_on(&target, &branch).await?
                };
                Ok(self.offer_archive(landed).await)
            }
            Verdict::Deny => Err(ToolError::Failed("the user denied this landing".to_owned())),
            Verdict::RunInSandbox => Err(ToolError::Failed(
                "a landing cannot run in the Sandbox".to_owned(),
            )),
            Verdict::Defer => Err(ToolError::Deferred),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{AllowAll, git as run};
    use sstack::tools::DenyAll;
    use sstack::workspace::{self, test_support::repository};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};
    use tokio::sync::{Notify, oneshot};

    use async_trait::async_trait;

    /// An Asker that answers every Question with `answer`, which the tool reads as the person's
    /// choice about archiving.
    struct ScriptedAsker {
        /// The answer to give.
        answer: Answer,
    }

    #[async_trait]
    impl Asker for ScriptedAsker {
        async fn ask(&self, _questions: Vec<Question>) -> Response {
            Response::Answered(vec![self.answer.clone()])
        }
    }

    /// A repository with one Session worktree, the tool that lands it, and the reports it sends.
    struct Fixture {
        dir: tempfile::TempDir,
        worktree: PathBuf,
        land: Land,
        reports: Arc<Mutex<Vec<SessionReport>>>,
    }

    /// An Approver that reports when it was asked and waits until told to allow.
    struct Gated {
        /// Tells the test that the landing reached the approver.
        entered: tokio::sync::Mutex<Option<oneshot::Sender<()>>>,
        /// Lets the test tell the approver to allow the landing.
        release: Arc<Notify>,
    }

    #[async_trait]
    impl Approver for Gated {
        async fn approve(&self, _request: &CommandRequest) -> Verdict {
            if let Some(entered) = self.entered.lock().await.take() {
                let _ = entered.send(());
            }
            self.release.notified().await;
            Verdict::Allow
        }
    }

    /// An Asker that tells the test its Question was asked, then waits until told to answer.
    struct Gagged {
        /// Tells the test that the archive Question reached the person.
        asked: tokio::sync::Mutex<Option<oneshot::Sender<()>>>,
        /// Lets the test tell the person to answer.
        release: Arc<Notify>,
    }

    #[async_trait]
    impl Asker for Gagged {
        async fn ask(&self, _questions: Vec<Question>) -> Response {
            if let Some(asked) = self.asked.lock().await.take() {
                let _ = asked.send(());
            }
            self.release.notified().await;
            Response::Answered(vec![Answer::Choice(1)])
        }
    }

    /// Makes a [`Fixture`] whose tool has nobody to ask about archiving, so it reports nothing.
    fn fixture(approver: Arc<dyn Approver>) -> Fixture {
        fixture_with(approver, None)
    }

    /// Makes a [`Fixture`] whose tool asks `asker` about archiving, if there is one.
    fn fixture_with(approver: Arc<dyn Approver>, asker: Option<Arc<dyn Asker>>) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        repository(dir.path());
        let worktree = workspace::create_worktree(dir.path(), "1").unwrap();
        let reports = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&reports);
        let land = Land {
            worktree: Arc::new(Project::new(&worktree).unwrap()),
            main: dir.path().to_owned(),
            approver,
            asker,
            reports: ReportSender::new(move |report| captured.lock().unwrap().push(report)),
            secret_env: vec![],
        };
        Fixture {
            dir,
            worktree,
            land,
            reports,
        }
    }

    /// Commits a file called `name` holding `content` in `root`.
    fn commit(root: &Path, name: &str, content: &str) {
        fs::write(root.join(name), content).unwrap();
        run(root, &["add", "."]);
        run(
            root,
            &["-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", name],
        );
    }

    /// Installs a git hook called `name` in `root` that runs `script`, which worktrees of `root`
    /// share.
    fn hook(root: &Path, name: &str, script: &str) {
        let path = root.join(".git/hooks").join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn commits_land_on_the_main_branch() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");

        let landed = f.land.run(json!({})).await.unwrap();

        assert_eq!(landed, "landed session/1 on main");
        assert!(f.dir.path().join("a.txt").exists());
        assert!(f.reports.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn landing_can_ask_to_archive_the_session_once_the_turn_ends() {
        let asker = Arc::new(ScriptedAsker {
            answer: Answer::Choice(0),
        });
        let f = fixture_with(Arc::new(AllowAll), Some(asker));
        commit(&f.worktree, "a.txt", "a");

        let landed = f.land.run(json!({})).await.unwrap();

        assert_eq!(
            landed,
            "landed session/1 on main (the Session will be archived when this Turn ends)"
        );
        assert!(matches!(
            f.reports.lock().unwrap().as_slice(),
            [SessionReport::ArchiveRequested]
        ));
        assert!(f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn landing_with_a_person_who_keeps_working_asks_for_no_archive() {
        let asker = Arc::new(ScriptedAsker {
            answer: Answer::Choice(1),
        });
        let f = fixture_with(Arc::new(AllowAll), Some(asker));
        commit(&f.worktree, "a.txt", "a");

        let landed = f.land.run(json!({})).await.unwrap();

        assert_eq!(landed, "landed session/1 on main");
        assert!(f.reports.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn work_landed_by_another_session_is_rebased_over() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");
        commit(f.dir.path(), "b.txt", "b");

        f.land.run(json!({})).await.unwrap();

        assert!(f.dir.path().join("a.txt").exists());
        assert!(f.dir.path().join("b.txt").exists());
        assert!(f.worktree.join("b.txt").exists());
    }

    #[tokio::test]
    async fn nothing_to_land_is_not_a_failure_and_asks_nothing() {
        let f = fixture(Arc::new(DenyAll));
        let said = f.land.run(json!({})).await.unwrap();
        assert!(said.starts_with("nothing to land"), "{said}");
    }

    #[tokio::test]
    async fn uncommitted_changes_must_be_dealt_with_first() {
        let f = fixture(Arc::new(AllowAll));
        fs::write(f.worktree.join("a.txt"), "a").unwrap();
        let ToolError::Failed(said) = f.land.run(json!({})).await.unwrap_err() else {
            panic!("the landing should fail");
        };
        assert!(said.contains("a.txt"), "{said}");
    }

    #[tokio::test]
    async fn landings_wait_for_the_one_before_them() {
        let (entered, entered_rx) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let f = fixture(Arc::new(Gated {
            entered: tokio::sync::Mutex::new(Some(entered)),
            release: release.clone(),
        }));
        commit(&f.worktree, "a.txt", "a");

        let held = LAND_LOCK.lock().await;
        let run = f.land.run(json!({}));
        tokio::pin!(run);

        tokio::select! {
            _ = &mut run => panic!("the landing finished before the approver was asked"),
            entered = entered_rx => entered.unwrap(),
        }
        release.notify_one();
        assert!(
            tokio::time::timeout(Duration::from_millis(500), &mut run)
                .await
                .is_err()
        );
        drop(held);
        run.await.unwrap();
        assert!(f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn landings_wait_for_one_underway_in_another_harness() {
        let (entered, entered_rx) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let f = fixture(Arc::new(Gated {
            entered: tokio::sync::Mutex::new(Some(entered)),
            release: release.clone(),
        }));
        commit(&f.worktree, "a.txt", "a");

        // A separate open file description contends on flock even within one process, so this
        // handle stands in for another Running Harness mid-landing.
        let path = workspace::data_directory(f.dir.path()).join(LOCK_FILE);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let other_harness = fs::File::create(&path).unwrap();
        other_harness.lock().unwrap();

        let run = f.land.run(json!({}));
        tokio::pin!(run);
        tokio::select! {
            _ = &mut run => panic!("the landing finished before the approver was asked"),
            entered = entered_rx => entered.unwrap(),
        }
        release.notify_one();
        assert!(
            tokio::time::timeout(Duration::from_millis(500), &mut run)
                .await
                .is_err()
        );
        drop(other_harness);
        run.await.unwrap();
        assert!(f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn a_pending_archive_question_holds_up_no_other_landing() {
        let (reached, reached_rx) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let gagged = Arc::new(Gagged {
            asked: tokio::sync::Mutex::new(Some(reached)),
            release: release.clone(),
        });
        let f = fixture_with(Arc::new(AllowAll), Some(gagged));
        commit(&f.worktree, "a.txt", "a");

        let run = f.land.run(json!({}));
        tokio::pin!(run);
        tokio::select! {
            _ = &mut run => panic!("the landing finished before the archive Question was asked"),
            reached = reached_rx => reached.unwrap(),
        }
        let free = LAND_LOCK.try_lock();
        drop(free.expect("a landed Session awaiting its answer holds the lock"));
        release.notify_one();
        run.await.unwrap();
        assert!(f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn the_person_can_deny_a_landing() {
        let f = fixture(Arc::new(DenyAll));
        commit(&f.worktree, "a.txt", "a");
        assert!(f.land.run(json!({})).await.is_err());
        assert!(!f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn failing_checks_stop_the_landing_and_are_reported() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");
        hook(f.dir.path(), "pre-commit", "echo clippy is unhappy\nexit 1");

        let ToolError::Failed(said) = f.land.run(json!({})).await.unwrap_err() else {
            panic!("the landing should fail");
        };

        assert!(said.contains("clippy is unhappy"), "{said}");
        assert!(!f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn checks_see_the_rebased_result_in_the_worktree() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");
        commit(f.dir.path(), "b.txt", "b");
        hook(f.dir.path(), "pre-commit", "test -f a.txt && test -f b.txt");

        f.land.run(json!({})).await.unwrap();

        assert!(f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn failing_land_tier_checks_stop_the_landing_and_are_reported() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");
        hook(f.dir.path(), "pre-commit", "exit 0");
        hook(
            f.dir.path(),
            "pre-merge-commit",
            "echo a mutant survived\nexit 1",
        );

        let ToolError::Failed(said) = f.land.run(json!({})).await.unwrap_err() else {
            panic!("the landing should fail");
        };

        assert!(said.contains("a mutant survived"), "{said}");
        assert!(!f.dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn a_conflict_leaves_the_worktree_ready_for_the_model() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "mine");
        commit(f.dir.path(), "a.txt", "theirs");

        let ToolError::Failed(said) = f.land.run(json!({})).await.unwrap_err() else {
            panic!("the landing should fail");
        };

        assert!(said.contains("a.txt"), "{said}");
        assert!(said.contains("git rebase main"), "{said}");
        let status = git(&f.worktree, &["status", "--porcelain"]).await.unwrap();
        assert_eq!(status, "");
    }

    #[tokio::test]
    async fn a_main_branch_that_moves_during_the_checks_is_rebased_over_again() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");
        let main = f.dir.path().display();
        hook(
            f.dir.path(),
            "pre-commit",
            &format!(
                "if [ ! -f {main}/moved ]; then touch {main}/moved; \
                 unset GIT_DIR GIT_INDEX_FILE; \
                 git -C {main} commit -q --allow-empty --no-verify -m moved; fi"
            ),
        );

        f.land.run(json!({})).await.unwrap();

        assert!(f.dir.path().join("a.txt").exists());
        let log = git(f.dir.path(), &["log", "--format=%s"]).await.unwrap();
        assert_eq!(log, "a.txt\nmoved\nfirst\n");
    }

    #[tokio::test]
    async fn a_main_branch_that_never_settles_is_given_up_on() {
        let f = fixture(Arc::new(AllowAll));
        commit(&f.worktree, "a.txt", "a");
        let main = f.dir.path().display();
        hook(
            f.dir.path(),
            "pre-commit",
            &format!(
                "unset GIT_DIR GIT_INDEX_FILE; \
                 git -C {main} commit -q --allow-empty --no-verify -m moved"
            ),
        );

        let ToolError::Failed(said) = f.land.run(json!({})).await.unwrap_err() else {
            panic!("the landing should fail");
        };

        assert!(said.contains("kept moving"), "{said}");
    }

    #[test]
    fn long_check_output_keeps_its_end() {
        let long = format!("{}end", "x".repeat(MAX_OUTPUT_CHARS));
        let kept = tail(&long);
        assert_eq!(kept.chars().count(), MAX_OUTPUT_CHARS);
        assert!(kept.ends_with("end"));
    }
}
