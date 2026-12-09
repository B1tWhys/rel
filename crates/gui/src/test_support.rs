//! Helpers for testing the GUI with a scripted model and no real settings, Provider or Sandbox.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use iced::Task;
use iced::futures::future::{self, BoxFuture, FutureExt};
use iced::widget::text_editor::{Action, Edit};
use sstack::agent::{Agent, AgentConfig};
use sstack::commands::Skill;
use sstack::connection::{
    Config, Connections, SecretStore,
    scripted::{Scripted, ScriptedProvider},
};
use sstack::open_session::{Place, ReportingApprover, ReportingAsker, Run, Start};
use sstack::session::{AssistantEntry, Entry, SessionLog, StopReason, ToolCall, Usage};
use sstack::tools::{SessionInfo, ToolBox, ToolContext, ToolFactory, Workspace};
use sstack::workspace::{Checkout, Sandbox};
use sstack_tools::Standard;

use crate::reports::Reports;
use crate::window::{LayoutFile, Message, Opened, Ready, Sessions, StartingConnections};

/// Returns a model response that ends the Turn with `text`.
pub fn reply(text: &str) -> AssistantEntry {
    AssistantEntry {
        text: text.into(),
        tool_calls: vec![],
        stop: StopReason::EndTurn,
        usage: Usage::default(),
        payload: None,
    }
}

/// Returns a model response that asks to run `command` in the shell. The Sandbox is off in
/// tests, so the person is asked whether it may run on the host.
pub fn bash_call(command: &str) -> AssistantEntry {
    AssistantEntry {
        tool_calls: vec![ToolCall {
            id: "1".into(),
            name: "bash".into(),
            input: serde_json::json!({ "command": command }),
        }],
        stop: StopReason::ToolUse,
        ..reply("")
    }
}

/// Returns a model response asking the person `question`, with `choices`, recommending the first.
pub fn ask_call(question: &str, choices: &[&str]) -> AssistantEntry {
    let options: Vec<_> = choices
        .iter()
        .map(|label| serde_json::json!({ "label": label }))
        .collect();
    let input = serde_json::json!({ "questions": [{
        "header": "Pick",
        "question": question,
        "options": options,
        "recommended": 0,
    }]});
    AssistantEntry {
        tool_calls: vec![ToolCall {
            id: "1".into(),
            name: "ask".into(),
            input,
        }],
        stop: StopReason::ToolUse,
        ..reply("")
    }
}

/// Returns where the Session with id `id` is stored in `dir`.
pub fn path_of(dir: &Path, id: &str) -> PathBuf {
    dir.join(id).with_extension("jsonl")
}

/// Stores a Session with id `id` in `dir`, already holding `entries`.
pub fn store(dir: &Path, id: &str, entries: &[Entry]) {
    let mut log = SessionLog::create(&path_of(dir, id)).unwrap();
    for entry in entries {
        log.append(entry).unwrap();
    }
}

/// Opens the Session stored at `path`, working in `dir`, whose model gives the `script`ed
/// responses in order. It runs on the default Connection. Shell commands are asked about, and
/// the model's Questions put, through the Session's reports, as they are outside tests.
fn open_stored(dir: &Path, path: PathBuf, script: Vec<Scripted>) -> Opened {
    let (log, entries) = SessionLog::open(&path).unwrap();
    let (reports, sender) = Reports::new();
    let workspace = Workspace::new(dir.to_owned(), Arc::new(Sandbox::disabled()));
    let context = ToolContext::builder()
        .workspace(workspace)
        .approver(Arc::new(ReportingApprover::new(sender.clone())))
        .asker(Arc::new(ReportingAsker::new(sender.clone())))
        .reports(sender.clone())
        .session_info(Arc::new(Mutex::new(SessionInfo {
            session_id: "1".into(),
            model: "scripted".into(),
            effort: None,
        })))
        .build();
    let config = AgentConfig {
        provider: Arc::new(ScriptedProvider::new(script)),
        model: "scripted".into(),
        system: String::new(),
        tools: ToolBox::new(Standard.tools(&context).unwrap(), context.session_info),
        context_limit: 1000,
    };
    let run = Run {
        agent: Agent::new(config, log, entries).unwrap(),
        connections: connections(&path),
        session: path,
        notices: Vec::new(),
        descriptions_left_out: 0,
        vim: false,
        skills: Vec::new(),
        naming: None,
        scratch: false,
        rebuildable: true,
    };
    Opened {
        run,
        reports,
        sender,
    }
}

/// A keyring that has a secret for every name, so that a test can switch to any Connection.
struct AnyKey;

impl SecretStore for AnyKey {
    fn get(&self, _name: &str) -> Option<String> {
        Some("test-key".into())
    }
}

/// Returns the built-in Connections for the Session stored at `path`, running on the default
/// one, with a secret for each.
pub fn connections(path: &Path) -> Connections {
    connections_on(path, &Config::default().default_connection)
}

/// Returns the built-in Connections for the Session stored at `path`, running on the one called
/// `current`, with a secret for each.
fn connections_on(path: &Path, current: &str) -> Connections {
    Connections::builder()
        .current(current.to_owned())
        .config(Config::default())
        .log(path.to_owned())
        .main(path.parent().unwrap().to_owned())
        .keyring(Arc::new(AnyKey))
        .build()
}

/// Returns a window readied in `dir` on one Session, with id 1, whose model gives the
/// `script`ed responses in order. `entries` are already in the Session's log. Sessions the
/// window opens later come from a [`TestSessions`] and have no script.
pub fn readied(dir: &Path, script: Vec<Scripted>, entries: &[Entry]) -> Ready {
    store(dir, "1", entries);
    Ready {
        first: Some(open_stored(dir, path_of(dir, "1"), script)),
        ..unstarted(dir)
    }
}

/// Returns a window readied in `dir` with no Session to show first, as a launch without
/// `--resume` is. The first Session it starts gets id 2.
pub fn unstarted(dir: &Path) -> Ready {
    Ready {
        first: None,
        stored: Vec::new(),
        sessions: Box::new(TestSessions::new(dir)),
        build: never_built,
        relaunch: Arc::default(),
        layout_file: LayoutFile::in_directory(&layout_directory(dir)),
    }
}

/// Returns the data directory that a window readied in `dir` saves its Layout in.
pub fn layout_directory(dir: &Path) -> PathBuf {
    dir.join("data")
}

/// A new Session that a test's [`TestSessions`] started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// Where the Session works.
    pub place: Place,
    /// The name of the Connection it was asked to start on, if any.
    pub connection: Option<String>,
}

/// What a test's [`TestSessions`] did, which the test keeps a handle on after the window takes
/// them.
#[derive(Debug, Default)]
pub struct Done {
    /// The ids of the Sessions put away, in order.
    pub archived: Vec<String>,
    /// The new Sessions started, in order.
    pub started: Vec<Started>,
    /// The ids of the Sessions opened, new or stored, in order, which names a Session twice
    /// if it was opened twice.
    pub opened: Vec<String>,
    /// The ids of the stored Sessions resumed as Scratch Sessions, in order, besides their
    /// place in [`opened`](Self::opened).
    pub scratch_resumed: Vec<String>,
}

/// Sessions stored in a test's directory, opened with scripted models.
pub struct TestSessions {
    /// Where the Sessions are stored, and where they work.
    dir: PathBuf,
    /// The scripts of the Sessions opened from now on, in order. Sessions opened once these run
    /// out get an empty script.
    pub scripts: VecDeque<Vec<Scripted>>,
    /// The id the next new Session gets.
    next: u32,
    /// Why archiving would lose work, if it would.
    pub unfinished: Option<String>,
    /// Why putting a Session away fails after the check has passed, if it does.
    pub archive_error: Option<String>,
    /// Whether opening any Session fails.
    pub broken: bool,
    /// The Skills a new Session could run, which none can until a test adds some.
    pub skills: Vec<Skill>,
    /// Whether the person wants to type into a real nvim. Sessions opened here never start in
    /// nvim themselves, but an Empty Session View does when this is set.
    pub vim: bool,
    /// What these Sessions did, shared with the test.
    pub done: Rc<RefCell<Done>>,
}

impl TestSessions {
    /// Creates the Sessions stored in `dir`, where the first new one gets id 2.
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            scripts: VecDeque::new(),
            next: 2,
            unfinished: None,
            archive_error: None,
            broken: false,
            skills: Vec::new(),
            vim: false,
            done: Rc::default(),
        }
    }

    /// Stores a new, blank Session working in `place`, noting that it was asked to start on the
    /// Connection called `connection`, and returns its id.
    fn start(&mut self, place: Place, connection: Option<&str>) -> String {
        let id = self.next.to_string();
        self.next += 1;
        store(&self.dir, &id, &[]);
        let connection = connection.map(str::to_owned);
        let started = Started { place, connection };
        self.done.borrow_mut().started.push(started);
        id
    }
}

impl Sessions for TestSessions {
    /// Opens a Session with the next script and [`Self::skills`], on the Connection asked for if
    /// any. Every Session opened is noted in [`Done::opened`], a new one in [`Done::started`]
    /// too, and one resumed as a Scratch Session in [`Done::scratch_resumed`].
    fn open(&mut self, start: Start<'_>, connection: Option<&str>) -> Result<Opened> {
        if self.broken {
            bail!("the Session is open elsewhere");
        }
        let id = match start {
            Start::Resume(id) => id.to_owned(),
            Start::ResumeScratch(id) => {
                self.done.borrow_mut().scratch_resumed.push(id.to_owned());
                id.to_owned()
            }
            Start::New(place) => self.start(place, connection),
            Start::NewScratch => {
                let id = format!("scratch{}", self.next);
                self.next += 1;
                store(&self.dir, &id, &[]);
                id
            }
        };
        self.done.borrow_mut().opened.push(id.clone());
        let script = self.scripts.pop_front().unwrap_or_default();
        let mut opened = open_stored(&self.dir, path_of(&self.dir, &id), script);
        opened.run.skills.clone_from(&self.skills);
        if let Some(connection) = connection {
            opened.run.connections = connections_on(&opened.run.session, connection);
        }
        Ok(opened)
    }

    /// Offers the built-in Connections, starting on the default one in settings.
    fn connections(&self) -> StartingConnections {
        let config = Config::default();
        StartingConnections {
            names: config.connections.keys().cloned().collect(),
            default: config.default_connection,
        }
    }

    fn skills(&self) -> Vec<Skill> {
        self.skills.clone()
    }

    fn wants_vim(&self) -> bool {
        self.vim
    }

    fn open_scratch(&mut self) -> Result<Opened> {
        self.open(Start::NewScratch, None)
    }

    fn check_archive(&self, _id: &str) -> Result<()> {
        match &self.unfinished {
            Some(reason) => bail!("{reason}"),
            None => Ok(()),
        }
    }

    fn archive_in_background(&mut self, id: String) -> Task<Message> {
        let outcome = if let Some(error) = &self.archive_error {
            Err(error.clone())
        } else {
            self.done.borrow_mut().archived.push(id.clone());
            Ok(())
        };
        Task::done(Message::Archived(id, outcome))
    }

    fn rename(&mut self, _id: &str, name: Option<&str>) -> Result<()> {
        if name == Some("unstorable") {
            bail!("the disk is full");
        }
        Ok(())
    }

    /// Builds the test's directory as the main checkout, and the Session's worktree only if a
    /// test made one with [`worktree_of`].
    fn harness_source(&self, checkout: Checkout, id: &str) -> Result<PathBuf, String> {
        let worktree = worktree_of(&self.dir, id);
        match checkout {
            Checkout::Main => Ok(self.dir.clone()),
            Checkout::Worktree if worktree.is_dir() => Ok(worktree),
            Checkout::Worktree => Err("the Session works in the main checkout".to_owned()),
        }
    }

    fn worktree_path(&self, id: &str) -> Option<PathBuf> {
        let worktree = worktree_of(&self.dir, id);
        worktree.is_dir().then_some(worktree)
    }

    /// Builds the test's directory as the main checkout of every Session that has no worktree,
    /// and scratch ids, which start with `scratch`, as Scratch Sessions.
    fn workspace_path(&self, id: &str) -> Option<PathBuf> {
        if id.starts_with("scratch") {
            return None;
        }
        Some(self.worktree_path(id).unwrap_or_else(|| self.dir.clone()))
    }
}

/// Returns where a test keeps the worktree of the Session with id `id` stored in `dir`, which it
/// has only once the test creates the directory.
pub fn worktree_of(dir: &Path, id: &str) -> PathBuf {
    dir.join("worktrees").join(id)
}

/// A build that never ends and never runs cargo, so that a test decides how a Rebuild's build
/// ends by sending [`Message::Built`] itself.
fn never_built(_source: PathBuf) -> BoxFuture<'static, Result<PathBuf, String>> {
    future::pending().boxed()
}

/// Returns the messages that replace whatever is in the prompt with `text`.
pub fn typed(text: &str) -> [Message; 2] {
    let paste = Edit::Paste(Arc::new(text.to_owned()));
    [
        Message::Edit(Action::SelectAll),
        Message::Edit(Action::Edit(paste)),
    ]
}
