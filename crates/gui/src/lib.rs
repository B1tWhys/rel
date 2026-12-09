//! The windowed front end of sstack, which opens the Sessions of one project in one window.
//!
//! Sessions, Providers, tools and the agent loop are in [`sstack`]. The window turns what the
//! person does into calls on core and draws what core reports about the Session.

mod asked;
mod hint;
mod inbox;
mod layout;
mod reports;
mod suggestions;
#[cfg(test)]
mod test_support;
mod theme;
mod transcript;
mod vim_prompt;
mod window;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, anyhow, bail};
use clap::Parser;
use iced::futures::future::{BoxFuture, FutureExt};
use iced::{Application, Program, Task};
use reports::Reports;
use sstack::commands::Skill;
use sstack::open_session::{
    AskedConnection, LATEST, Start, installed_skills, listed_sessions, load_settings,
    main_checkout, prepare, resuming, session_store, starting_scratch_session,
};
use sstack::open_session::{ReportingApprover, ReportingAsker};
use sstack::running_harness::{self, Binary};
use sstack::session::SessionStore;
use sstack::tools::Asker;
use sstack::workspace::{Checkout, Containers};
use sstack::{session, workspace};
use sstack_tools::Standard;
use window::{LayoutFile, Message, Opened, Ready, Sessions, StartingConnections, Window};

// The flags match the TUI's, except `--prompt`, but are defined apart from the CLI's, because
// the GUI is free to change them, for instance once it can choose a project or a Session itself.

/// A coding agent that improves itself, worked with in a window.
#[derive(Debug, Parser)]
#[command(name = "sstack-gui")]
struct Args {
    /// Connection to run on, instead of the one the resumed Session last ran on or the default
    /// in settings. Sessions started in this run from a new Empty Session View use it too, and
    /// each keeps it, unless the person picks another for one. An Empty Session View of the
    /// saved Layout keeps the Connection it was saved with while settings still have it.
    #[arg(long)]
    connection: Option<String>,
    /// Model to use, instead of the one the Connection names in settings.
    #[arg(long)]
    model: Option<String>,
    /// Resume a Session by id, or the newest one if no id is given, giving focus to its Session
    /// View in the saved Layout, which opens one for it if it has none.
    #[arg(long, num_args = 0..=1, default_missing_value = LATEST)]
    resume: Option<String>,
    /// Rebuild the Harness Source from its main checkout and relaunch this interface, without
    /// opening a window first.
    #[arg(long)]
    rebuild: bool,
}

impl Args {
    /// Returns the arguments that bring a rebuilt `sstack-gui` back to the Session stored at
    /// `session`, with the same model as this run. Each Session keeps its own Connection, so the
    /// Connection this run was asked for is not passed on.
    ///
    /// The CLI's `Args::relaunch` does the same for its flags. The two are kept apart for the
    /// reason the flags are.
    fn relaunch(&self, session: &Path) -> Vec<String> {
        let mut relaunch = vec!["--resume".to_owned(), session::session_id(session)];
        if let Some(model) = &self.model {
            relaunch.extend(["--model".to_owned(), model.clone()]);
        }
        relaunch
    }
}

/// The binary a Rebuild builds and relaunches into, which is this one.
const HARNESS: Binary = Binary {
    package: env!("CARGO_PKG_NAME"),
    name: "sstack-gui",
};

/// Runs the GUI with the process's arguments until its window closes, and reports how it went.
pub fn run_from_command_line() -> ExitCode {
    report(run(&Args::parse()))
}

/// Opens a window on the project of the current directory, in the Layout saved there, showing
/// the Session the arguments ask for, which stays open until the person closes it, quits or
/// rebuilds. After a Rebuild, the process becomes the new `sstack-gui` on the Session that was
/// on screen and the Layout the window saved as it closed, once iced has torn down the window.
///
/// A first Session that cannot be opened fails here, before any window appears, so the person
/// reads why in the terminal they started from. So does a relaunch that fails, since the window
/// is gone by then.
/// What a command-line Rebuild does, so tests can put a fake in its place.
type RebuildAction = fn() -> Result<()>;

/// The action a command-line Rebuild takes. The real one builds the main checkout and relaunches
/// into the result.
static REBUILD: Mutex<Option<RebuildAction>> = Mutex::new(None);

/// Opens a window on the project of the current directory, in the Layout saved there, showing
/// the Session the arguments ask for, which stays open until the person closes it, quits or
/// rebuilds. After a Rebuild, the process becomes the new `sstack-gui` on the Session that was
/// on screen and the Layout the window saved as it closed, once iced has torn down the window.
///
/// A first Session that cannot be opened fails here, before any window appears, so the person
/// reads why in the terminal they started from. So does a relaunch that fails, since the window
/// is gone by then.
fn run(args: &Args) -> Result<()> {
    if args.rebuild {
        let rebuild = *REBUILD
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(|| {
                || {
                    rebuild_with(
                        RebuildPlan {
                            source: running_harness::main_source_to_build(),
                            relaunch_args: args_without(std::env::args().skip(1), "--rebuild"),
                        },
                        build_now,
                        running_harness::relaunch_into,
                    )
                }
            });
        return rebuild();
    }
    let ready = ready(args)?;
    let rebuilt = Arc::clone(&ready.relaunch);
    application(ready).run()?;
    rebuilt.get().map_or(Ok(()), |rebuilt| {
        Err(relaunch(&rebuilt.binary, &args.relaunch(&rebuilt.session)))
    })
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
fn rebuild_with(
    plan: RebuildPlan,
    build: fn(PathBuf) -> Result<PathBuf, String>,
    relaunch: fn(&Path, &[String]) -> std::io::Error,
) -> Result<()> {
    let binary = build(plan.source).map_err(anyhow::Error::msg)?;
    let failure = relaunch(&binary, &plan.relaunch_args);
    Err(anyhow!(
        "could not relaunch into {}: {failure}",
        binary.display()
    ))
}

/// Runs the asynchronous build to its end on a temporary runtime, because `--rebuild` acts before
/// iced starts its own.
fn build_now(source: PathBuf) -> Result<PathBuf, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(running_harness::build_harness(HARNESS, source))
}

/// Returns the arguments in `args` without any equal to `flag`.
fn args_without(args: impl Iterator<Item = String>, flag: &str) -> Vec<String> {
    args.filter(|argument| argument != flag).collect()
}

/// Replaces this process with `binary`, started with `args`, returning why it could not.
fn relaunch(binary: &Path, args: &[String]) -> anyhow::Error {
    let failure = running_harness::relaunch_into(binary, args);
    anyhow!("could not relaunch into {}: {failure}", binary.display())
}

/// Returns the GUI as iced runs it, with one window on the readied Sessions. Closing the window
/// quits as `/quit` does, rather than ending a running Turn wherever it is.
fn application(ready: Ready) -> Application<impl Program<State = Window, Message = Message>> {
    let unopened = Cell::new(Some(ready));
    iced::application(move || open(&unopened), Window::update, Window::view)
        .title(Window::title)
        .theme(theme::theme())
        .subscription(Window::subscription)
        .font(lucide_icons::LUCIDE_FONT_BYTES)
        .exit_on_close_request(false)
}

/// Readies the window on the project of the current directory, with the project's stored
/// Sessions to list, its saved Layout, and the Session `--resume` asks for to show first.
/// Without `--resume` there is no first Session, so launching starts no new Session and makes
/// no worktree, though the saved Layout's Session Views open the Sessions they show.
///
/// `--connection` moves only the resumed Session, as the first one opened, onto it. New
/// Sessions start on the Connection their Empty Session View carries, which is `--connection`
/// unless the view took another from a Session.
fn ready(args: &Args) -> Result<Ready> {
    let started_in = std::env::current_dir()?;
    let main = main_checkout(&started_in)?;
    let settings = load_settings()?;
    let resumed = args.connection.clone().filter(|_| args.resume.is_some());
    let mut sessions = LiveSessions {
        connection: AskedConnection::new(resumed),
        starting: StartingConnections {
            names: settings.connections.keys().cloned().collect(),
            default: (args.connection.clone()).unwrap_or(settings.default_connection),
        },
        model: args.model.clone(),
        vim: settings.vim,
        store: session_store(&started_in)?,
        main,
        started_in,
        containers: Arc::new(Containers::detect()),
        archive_lock: Arc::new(Mutex::new(())),
    };
    let mut stored = listed_sessions(&sessions.main, &sessions.store)?;
    stored.extend(sessions.store.list_scratch()?);
    let resume = args.resume.as_deref().map(|id| resuming(id, &stored));
    let first = resume.map(|start| sessions.open(start, None)).transpose()?;
    let layout_file = LayoutFile::in_directory(&workspace::data_directory(&sessions.main));
    Ok(Ready {
        first,
        stored,
        sessions: Box::new(sessions),
        build: build_harness,
        relaunch: Arc::default(),
        layout_file,
    })
}

/// Real Sessions of one project, opened, archived and renamed on behalf of the window.
struct LiveSessions {
    /// The Connection this run was asked to move the resumed Session onto, if it was.
    connection: AskedConnection,
    /// The Connections a new Session can start on, as settings were when the run began.
    starting: StartingConnections,
    /// The model every Session uses, instead of the one its Connection names in settings.
    model: Option<String>,
    /// Whether the person wants to type into a real nvim, as settings were when the run began.
    vim: bool,
    /// The main checkout of the project.
    main: PathBuf,
    /// The directory the person started `sstack-gui` in, inside the project.
    started_in: PathBuf,
    /// Where the run's Sessions are stored, which routes each id to the directory that holds it.
    store: SessionStore,
    /// The container runtime shared by every Session's Sandbox, so that the runtime is chosen and
    /// the image built once.
    containers: Arc<Containers>,
    /// Serializes archives, so git never deletes branches while another archive changes them.
    archive_lock: Arc<Mutex<()>>,
}

impl Sessions for LiveSessions {
    /// Readies the Session `start` asks for. Shell commands that the Sandbox cannot run are asked
    /// about in the window, and the model's Questions are put to the person there.
    fn open(&mut self, start: Start<'_>, connection: Option<&str>) -> Result<Opened> {
        let (reports, sender) = Reports::new();
        let approver = Arc::new(ReportingApprover::new(sender.clone()));
        let asker: Arc<dyn Asker> = Arc::new(ReportingAsker::new(sender.clone()));
        let resumed_on = self.connection.for_opening(start);
        let run = prepare()
            .start(start)
            .directory(&self.started_in)
            .maybe_connection(connection.or(resumed_on))
            .maybe_model(self.model.as_deref())
            .approver(|_| approver)
            .asker(|_| Some(asker))
            .reports(|_| sender.clone())
            .containers(Arc::clone(&self.containers))
            .tools(&Standard)
            .call()?;
        Ok(Opened {
            run,
            reports,
            sender,
        })
    }

    fn connections(&self) -> StartingConnections {
        self.starting.clone()
    }

    fn skills(&self) -> Vec<Skill> {
        installed_skills(&self.main, &self.started_in)
    }

    fn wants_vim(&self) -> bool {
        self.vim
    }

    fn open_scratch(&mut self) -> Result<Opened> {
        let stored = self.store.list_scratch()?;
        self.open(starting_scratch_session(None, &stored), None)
    }

    fn check_archive(&self, id: &str) -> Result<()> {
        if self.store.is_scratch(id) {
            return Ok(());
        }
        match workspace::unfinished_work(&self.main, id)? {
            Some(reason) => bail!("{reason}: land it, or use /archive --force"),
            None => Ok(()),
        }
    }

    fn archive_in_background(&mut self, id: String) -> Task<Message> {
        let main = self.main.clone();
        let store = self.store.clone();
        let lock = Arc::clone(&self.archive_lock);
        let reported_id = id.clone();
        let task = async move {
            let joined = tokio::task::spawn_blocking(move || {
                let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
                put_away(&main, &store, &id).map_err(|error| error.to_string())
            })
            .await;
            match joined {
                Ok(outcome) => outcome,
                Err(error) => Err(error.to_string()),
            }
        };
        Task::perform(task, move |outcome| Message::Archived(reported_id, outcome))
    }

    fn rename(&mut self, id: &str, name: Option<&str>) -> Result<()> {
        Ok(self.store.rename(id, name)?)
    }

    fn harness_source(&self, checkout: Checkout, id: &str) -> Result<PathBuf, String> {
        running_harness::source_to_build(checkout, &workspace::worktree_path(&self.main, id))
    }

    fn worktree_path(&self, id: &str) -> Option<PathBuf> {
        let worktree = workspace::worktree_path(&self.main, id);
        worktree.is_dir().then_some(worktree)
    }

    fn workspace_path(&self, id: &str) -> Option<PathBuf> {
        if self.store.is_scratch(id) {
            return None;
        }
        Some(self.worktree_path(id).unwrap_or_else(|| self.main.clone()))
    }
}

/// Puts the Session with id `id` away: a project Session's worktree is deleted from the project
/// checked out at `main`, along with any work there, and either kind's log moves into the
/// archive of the directory that holds it. Blocks until done, which can take seconds.
///
/// # Errors
/// Returns an error if git refuses to delete the worktree, or the log cannot be moved. If the
/// worktree survives, the log stays where it was.
fn put_away(main: &Path, store: &SessionStore, id: &str) -> Result<()> {
    if !store.is_scratch(id) {
        workspace::remove_worktree(main, id)?;
    }
    store.archive(id)?;
    Ok(())
}

/// Builds `sstack-gui` from the checkout of the Harness Source at `source` for a Rebuild, ending
/// in where the new binary is or in why the build failed.
fn build_harness(source: PathBuf) -> BoxFuture<'static, Result<PathBuf, String>> {
    running_harness::build_harness(HARNESS, source).boxed()
}

/// Opens the window on the readied Sessions, which iced asks for once as it starts, along with
/// the task that maximizes the window.
///
/// # Panics
///
/// Panics if asked a second time, since the Sessions can be opened only once.
fn open(unopened: &Cell<Option<Ready>>) -> (Window, Task<Message>) {
    let window = Window::open(unopened.take().expect("iced opens the window once"));
    (window, maximize())
}

/// Returns the task that maximizes the newest window, so that it fills the screen but stays an
/// ordinary window rather than taking a full-screen space of its own.
///
/// It must run once the window is showing. macOS ignores a request to maximize a hidden window,
/// and iced creates its window hidden, so `maximized` in the window's settings has no effect
/// there. iced runs the task its startup returns only once the window is showing.
fn maximize() -> Task<Message> {
    iced::window::latest().and_then(|id| iced::window::maximize(id, true))
}

/// Prints a failure and returns the matching exit code.
fn report(result: Result<()>) -> ExitCode {
    result.map_or_else(
        |error| {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use iced::Size;
    use iced::futures::StreamExt;
    use iced::futures::channel::mpsc;
    use iced_test::emulator::{Emulator, Event, Mode};
    use iced_test::runtime::{self, window::Action as WindowAction};
    use iced_test::simulator;
    use tempfile::TempDir;

    use crate::test_support::{bash_call, readied, typed};

    /// Returns whether the window that `emulator` runs shows `text`.
    fn shows<P: Program + 'static>(emulator: &Emulator<P>, program: &P, text: &str) -> bool {
        simulator(emulator.view(program)).find(text).is_ok()
    }

    #[test]
    fn reports_reach_the_window_through_its_subscription() {
        let dir = TempDir::new().unwrap();
        // A reply is drawn as Markdown, which tests cannot find, so this waits for the question
        // whether a command may run, which shows the command as plain text.
        let script = vec![Ok(bash_call("touch ran"))];
        let program = application(readied(dir.path(), script, &[]));
        let (sender, mut events) = mpsc::channel(100);
        let size = Size::new(800.0, 600.0);
        let mut emulator = Emulator::new(sender, &program, Mode::Immediate, size);

        for message in typed("hello").into_iter().chain([Message::Submit]) {
            emulator.update(&program, message);
        }

        // Without the question, this never ends, and nextest stops the test.
        loop {
            while let Ok(event) = events.try_recv() {
                if let Event::Action(action) = event {
                    emulator.perform(&program, action);
                }
            }
            if shows(&emulator, &program, "touch ran") {
                break;
            }
        }
    }

    #[tokio::test]
    async fn opening_maximizes_the_newest_window() {
        let mut actions = runtime::task::into_stream(maximize()).unwrap();
        let Some(runtime::Action::Window(WindowAction::GetLatest(latest))) = actions.next().await
        else {
            panic!("the task should ask which window is newest");
        };
        let newest = iced::window::Id::unique();
        latest.send(Some(newest)).unwrap();

        let maximized = actions.next().await;

        assert!(
            matches!(
                maximized,
                Some(runtime::Action::Window(WindowAction::Maximize(id, true))) if id == newest
            ),
            "the task should maximize the newest window"
        );
    }

    /// Parses `cli` as if it followed the program name on the command line.
    fn args(cli: &[&str]) -> Args {
        Args::parse_from(std::iter::once("sstack-gui").chain(cli.iter().copied()))
    }

    /// Returns Sessions of a project whose main checkout is `main`, keeping Scratch Sessions in
    /// `scratch`, with nothing resumed and no container runtime.
    fn live_sessions(main: &Path, scratch: &Path) -> LiveSessions {
        LiveSessions {
            connection: AskedConnection::new(None),
            starting: StartingConnections {
                names: Vec::new(),
                default: String::new(),
            },
            model: None,
            vim: false,
            store: SessionStore::new(main.to_owned(), scratch.to_owned()),
            main: main.to_owned(),
            started_in: main.to_owned(),
            containers: Arc::new(Containers::new(Vec::new())),
            archive_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Runs git in `root` with `args`, which must succeed.
    ///
    /// # Panics
    /// Panics if git cannot run or fails.
    fn git(root: &Path, args: &[&str]) {
        let mut command = std::process::Command::new("git");
        command.arg("-C").arg(root).args(args);
        for name in workspace::REPOSITORY_ENV {
            command.env_remove(name);
        }
        assert!(command.status().unwrap().success());
    }

    /// Runs what `task` asks of iced, returning the messages it sends the window. Never ends if
    /// the task never does.
    async fn produced(task: Task<Message>) -> Vec<Message> {
        let Some(actions) = runtime::task::into_stream(task) else {
            return Vec::new();
        };
        actions
            .filter_map(|action| async move {
                match action {
                    runtime::Action::Output(message) => Some(message),
                    _ => None,
                }
            })
            .collect()
            .await
    }

    #[tokio::test]
    async fn archiving_a_project_session_runs_in_the_background_and_removes_its_worktree() {
        let dir = TempDir::new().unwrap();
        let main = dir.path().join("main");
        let scratch = dir.path().join("scratch");
        std::fs::create_dir_all(&main).unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        git(&main, &["config", "user.email", "test@example.com"]);
        git(&main, &["config", "user.name", "Test"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let worktree = workspace::create_worktree(&main, "1").unwrap();
        std::fs::write(session::session_path(&main, "1"), "").unwrap();
        let mut sessions = live_sessions(&main, &scratch);

        let task = sessions.archive_in_background("1".into());
        let messages = produced(task).await;

        let [Message::Archived(id, Ok(()))] = messages.as_slice() else {
            panic!("the archive should finish: {messages:?}");
        };
        assert_eq!(id, "1");
        assert!(!worktree.exists());
        assert!(!session::session_path(&main, "1").exists());
        assert!(session::restore_session(&main, "1").unwrap());
    }

    #[test]
    fn the_workspace_is_the_worktree_or_the_main_checkout_but_a_scratch_session_has_none() {
        let dir = TempDir::new().unwrap();
        let (main, scratch) = (dir.path().join("main"), dir.path().join("scratch"));
        std::fs::create_dir_all(&main).unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        let sessions = live_sessions(&main, &scratch);

        assert_eq!(sessions.workspace_path("7"), Some(main.clone()));

        let worktree = workspace::worktree_path(&main, "7");
        std::fs::create_dir_all(&worktree).unwrap();
        assert_eq!(sessions.workspace_path("7"), Some(worktree));

        std::fs::write(session::session_path(&scratch, "s1"), "").unwrap();
        assert_eq!(sessions.workspace_path("s1"), None);
    }

    #[test]
    fn the_connection_and_model_can_be_chosen() {
        let chosen = args(&["--connection", "work", "--model", "m"]);
        assert_eq!(chosen.connection.as_deref(), Some("work"));
        assert_eq!(chosen.model.as_deref(), Some("m"));
    }

    #[test]
    fn rebuild_can_be_asked_for() {
        assert!(!args(&[]).rebuild);
        assert!(args(&["--rebuild"]).rebuild);
    }

    #[test]
    fn rebuilding_runs_the_rebuild_action() {
        fn fake_rebuild() -> Result<()> {
            Err(anyhow!("fake rebuild"))
        }
        *REBUILD.lock().unwrap() = Some(fake_rebuild);
        let args = args(&["--rebuild"]);
        let failure = run(&args).unwrap_err().to_string();
        assert!(failure.contains("fake rebuild"), "{failure}");
        *REBUILD.lock().unwrap() = None;
    }

    #[test]
    fn rebuilding_relaunches_into_the_built_binary() {
        let plan = RebuildPlan {
            source: PathBuf::from("/src"),
            relaunch_args: vec!["--resume".to_owned()],
        };
        let outcome = rebuild_with(
            plan,
            |_source| Ok(PathBuf::from("/built/sstack-gui")),
            |binary, relaunch| {
                assert_eq!(binary, Path::new("/built/sstack-gui"));
                assert_eq!(relaunch, ["--resume"]);
                std::io::Error::new(std::io::ErrorKind::NotFound, "exec failed")
            },
        );

        let failure = outcome.unwrap_err().to_string();
        assert!(
            failure.contains("could not relaunch into /built/sstack-gui"),
            "{failure}"
        );
        assert!(failure.contains("exec failed"), "{failure}");
    }

    #[test]
    fn rebuilding_stops_if_the_build_fails() {
        let plan = RebuildPlan {
            source: PathBuf::from("/src"),
            relaunch_args: Vec::new(),
        };
        let outcome = rebuild_with(
            plan,
            |_source| Err("build broke".to_owned()),
            |_, _| panic!("relaunch should not run"),
        );

        assert_eq!(outcome.unwrap_err().to_string(), "build broke");
    }

    #[test]
    fn building_now_reports_failures() {
        let dir = tempfile::tempdir().unwrap();
        let failure = build_now(dir.path().to_owned()).unwrap_err();
        assert_ne!(failure, "");
    }

    #[test]
    fn relaunch_arguments_drop_the_rebuild_flag() {
        let kept = args_without(
            [
                "--resume".to_owned(),
                "5".to_owned(),
                "--rebuild".to_owned(),
            ]
            .into_iter(),
            "--rebuild",
        );
        assert_eq!(kept, ["--resume", "5"]);
    }

    #[test]
    fn relaunching_keeps_the_session_and_model_but_not_the_connection() {
        let plain = args(&[]).relaunch(Path::new("/s/123.jsonl"));
        assert_eq!(plain, ["--resume", "123"]);
        let chosen = args(&["--connection", "work", "--model", "m", "--resume", "9"]);
        assert_eq!(
            chosen.relaunch(Path::new("/s/123.jsonl")),
            ["--resume", "123", "--model", "m"]
        );
    }

    #[test]
    fn a_relaunch_that_fails_says_so() {
        let failure = relaunch(Path::new("/definitely/not/here"), &[]).to_string();
        assert!(
            failure.starts_with("could not relaunch into /definitely/not/here: "),
            "{failure}"
        );
    }

    #[test]
    fn failures_exit_unsuccessfully() {
        let failure = format!("{:?}", ExitCode::FAILURE);
        assert_eq!(format!("{:?}", report(Err(anyhow!("boom")))), failure);
        let success = format!("{:?}", ExitCode::SUCCESS);
        assert_eq!(format!("{:?}", report(Ok(()))), success);
    }
}
