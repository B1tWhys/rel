//! The setup of an agent and its Session, shared by every interface.
//!
//! An interface says which Session to start or resume, which Connection and model to use if not
//! the defaults in settings, and the directory the person started in. Everything else, from the
//! user's settings to the Workspace and the Sandbox, is found from those.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bon::builder;

use super::hosts::{ApprovedHosts, approved_hosts_path};
use crate::agent::{Agent, AgentConfig};
use crate::commands::{self, Skill};
use crate::connection::{
    self, Config, ConfigError, Connection, ConnectionError, Connections, MissingSecret, Provider,
    ProviderError, SystemKeyring, resolve_secret, resolve_secret_without_dotenv,
};
use crate::protocol::ReportSender;
use crate::session::{
    self, Entry, Naming, SessionError, SessionLog, SessionMetadata, SessionStore, SessionSummary,
    SkillListing,
};
use crate::tools::{
    Approver, Asker, DenyAll, HostApprover, Secrets, SessionInfo, ToolBox, ToolContext,
    ToolFactory, Workspace,
};
use crate::workspace::{self, Containers, Sandbox};

/// The Session id that asks to resume the newest Session, archived or not.
pub const LATEST: &str = "latest";

/// The name of the directory that keeps the harness's files apart from others in the user's
/// shared directories.
const DIRECTORY_NAME: &str = "sstack";

/// A reason a Session could not be readied.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// The operating system gives no place for the user's data or settings, so the harness has
    /// nowhere to keep its files.
    #[error("cannot find the user data directory")]
    NoUserDirectory,
    /// [`LATEST`] was asked for, but the project has no Session yet.
    #[error("no session to resume")]
    NothingToResume,
    /// The project, its Sessions or its Workspace could not be read.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The user's settings are unreadable or name a Connection they do not define.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The Session's log could not be opened or repaired, as when it is open elsewhere.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// The Connection's secret is in none of the places it is looked for.
    #[error(transparent)]
    MissingSecret(#[from] MissingSecret),
    /// The Connection's Provider could not be set up with its secret.
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

impl From<ConnectionError> for SetupError {
    fn from(error: ConnectionError) -> Self {
        match error {
            ConnectionError::Io(error) => Self::Io(error),
            ConnectionError::Config(error) => Self::Config(error),
            ConnectionError::MissingSecret(error) => Self::MissingSecret(error),
            ConnectionError::Provider(error) => Self::Provider(error),
        }
    }
}

/// Returns where the harness keeps its files within `base`, failing if `base` is unknown.
fn app_dir(base: Option<PathBuf>) -> Result<PathBuf, SetupError> {
    let base = base.ok_or(SetupError::NoUserDirectory)?;
    Ok(base.join(DIRECTORY_NAME))
}

/// Where a new Session works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In a worktree of its own, away from other Sessions.
    Worktree,
    /// In the main checkout, shared with anything else working there.
    MainCheckout,
}

/// Which Session to work on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start<'a> {
    /// The Session with this id, or the newest one for [`LATEST`], archived or not.
    Resume(&'a str),
    /// A new Session in this place.
    New(Place),
    /// A new Scratch Session.
    NewScratch,
    /// The Scratch Session with this id, or the newest one for [`LATEST`], archived or not.
    ResumeScratch(&'a str),
}

impl<'a> Start<'a> {
    /// Returns the [`Start`] that resumes the stored Session with id `id`, which is a Scratch
    /// Session exactly when `scratch` says so, as a [`SessionSummary`]'s flag does. Resuming a
    /// Scratch Session any other way looks for its log where project Sessions are stored, and
    /// fails.
    #[must_use]
    pub fn resume(id: &'a str, scratch: bool) -> Self {
        if scratch {
            Self::ResumeScratch(id)
        } else {
            Self::Resume(id)
        }
    }
}

/// The Connection a run was asked to use, as with `--connection`. It applies to the first
/// Session the run opens and to every Session it starts, which then keep it, but never moves a
/// stored Session opened later off the Connection that Session chose.
#[derive(Debug, Clone, Default)]
pub struct AskedConnection {
    /// The name of the Connection asked for. Missing if the run asked for none.
    name: Option<String>,
    /// Whether the run has opened a Session yet.
    opened: bool,
}

impl AskedConnection {
    /// Remembers that the run asked for the Connection called `name`, if any.
    #[must_use]
    pub fn new(name: Option<String>) -> Self {
        Self {
            name,
            opened: false,
        }
    }

    /// Returns the Connection to open the Session that `start` asks for on, for
    /// [`prepare`]. Missing leaves the Session on the one it chose.
    pub fn for_opening(&mut self, start: Start<'_>) -> Option<&str> {
        let first = !std::mem::replace(&mut self.opened, true);
        let applies = first || matches!(start, Start::New(_) | Start::NewScratch);
        self.name.as_deref().filter(|_| applies)
    }
}

/// A Session log that is open and ready for an agent.
struct OpenedLog {
    /// Where the Session is stored.
    path: PathBuf,
    /// The durable record of the Session.
    log: SessionLog,
    /// The Session so far.
    entries: Vec<Entry>,
    /// Whether the Session should get a worktree if it has none.
    wants_worktree: bool,
}

/// Opens the log of the Session that `start` asks for.
fn open_session(directory: &Path, start: Start<'_>) -> Result<OpenedLog, SetupError> {
    match start {
        Start::New(place) => new_session(directory, place == Place::Worktree),
        Start::NewScratch => new_session(directory, false),
        Start::Resume(wanted) | Start::ResumeScratch(wanted) => resume_session(directory, wanted),
    }
}

/// Creates a new Session in `directory`, which wants a worktree exactly when `wants_worktree`
/// does.
fn new_session(directory: &Path, wants_worktree: bool) -> Result<OpenedLog, SetupError> {
    let path = session::new_session_path(directory);
    let log = SessionLog::create(&path)?;
    Ok(OpenedLog {
        path,
        log,
        entries: Vec::new(),
        wants_worktree,
    })
}

/// Opens the log of an existing Session, bringing it back first if it was archived.
fn resume_session(directory: &Path, wanted: &str) -> Result<OpenedLog, SetupError> {
    let wants_worktree = session::restore_session(directory, wanted)?;
    let path = resume_path(directory, wanted)?;
    let (log, entries) = SessionLog::open(&path)?;
    Ok(OpenedLog {
        path,
        log,
        entries,
        wants_worktree,
    })
}

/// Finds the Session to resume.
fn resume_path(directory: &Path, wanted: &str) -> Result<PathBuf, SetupError> {
    if wanted == LATEST {
        let latest = session::latest_session(directory)?;
        latest.ok_or(SetupError::NothingToResume)
    } else {
        Ok(session::session_path(directory, wanted))
    }
}

/// A harness ready to take input.
pub struct Run {
    /// The agent running the Session.
    pub agent: Agent,
    /// Where the Session is stored, which identifies it across a relaunch.
    pub session: PathBuf,
    /// Things the person should know about how the Session was set up, in the order they
    /// happened.
    pub notices: Vec<String>,
    /// How many Skills the system prompt lists by name alone, because their descriptions did not
    /// fit the listing's share of the context window. The person should hear of it when this is
    /// not zero, after the [`notices`](Self::notices), since the model is then less likely to
    /// load those Skills when they would help.
    pub descriptions_left_out: usize,
    /// Whether the person wants to type into a real nvim.
    pub vim: bool,
    /// Every Skill installed for the Session, which the person can run by name.
    pub skills: Vec<Skill>,
    /// The way to give the Session its Session Name from the first thing the person says in it.
    /// Missing if the Session already has a Session Name or a first prompt to be known by.
    pub naming: Option<Naming>,
    /// The Connections the Session can switch between, with the one it runs on now.
    pub connections: Connections,
    /// Whether this is a Scratch Session, which belongs to no project, so the model can reach
    /// the web but no files or commands.
    pub scratch: bool,
    /// Whether the Session may Rebuild.
    pub rebuildable: bool,
}

/// Where a Session turned out to work.
struct Workplace {
    /// The Session's worktree. Missing for a Session in the main checkout.
    worktree: Option<PathBuf>,
    /// Something the person should know about how that was decided.
    notice: Option<String>,
}

/// Finds or makes the place for the Session with id `id` to work. A project that cannot have
/// worktrees still works, in the main checkout.
fn workplace(main: &Path, id: &str, wants_worktree: bool) -> Workplace {
    let existing = workspace::worktree_path(main, id);
    let (worktree, notice) = if existing.exists() {
        (Some(existing), None)
    } else if !wants_worktree {
        (None, None)
    } else {
        match workspace::create_worktree(main, id) {
            Ok(path) => (Some(path), None),
            Err(error) => (None, Some(format!("working in the main checkout: {error}"))),
        }
    };
    Workplace { worktree, notice }
}

/// Makes the [`HostApprover`] for the Session stored at `log`, in the project whose main
/// checkout is `main`, missing for a Scratch Session. With `reports` it asks the person about
/// each host that is not yet an Approved Host. Without, as when nobody is there to answer, it
/// lets through only the project's Approved Hosts.
///
/// # Errors
/// Fails if the operating system gives no place for the person's data.
fn host_approver(
    log: &Path,
    main: Option<&Path>,
    reports: Option<ReportSender>,
) -> Result<Arc<dyn HostApprover>, SetupError> {
    let data = app_dir(dirs::data_dir())?;
    let project = main.map(|main| approved_hosts_path(&data, main));
    Ok(match (reports, project) {
        (Some(reports), project) => {
            Arc::new(ApprovedHosts::asking(reports, log.to_owned(), project))
        }
        (None, Some(project)) => Arc::new(ApprovedHosts::without_asking(project)),
        (None, None) => Arc::new(DenyAll),
    })
}

/// Readies a harness for the project the person started in, with the [`Connection`] and model
/// they ask for.
///
/// # Errors
/// Fails if `directory` is in no readable project, if the user's settings are unusable, if the
/// Session cannot be found or is open elsewhere, or if the Connection cannot be set up.
#[builder]
pub fn prepare(
    /// Which Session to work on.
    start: Start<'_>,
    /// The directory the person started in, which picks the project and any Skills of a
    /// directory nested inside it.
    directory: &Path,
    /// The name of the Connection to run the Session on from now on, which the Session keeps.
    /// Missing means the one the Session last ran on, or else the default in settings.
    connection: Option<&str>,
    /// The identifier of the model to request. Missing means the Connection's model, or else the
    /// default in settings.
    model: Option<&str>,
    /// Makes, from the Session's id, whoever decides whether each shell command the model asks to
    /// run on the host may run.
    approver: impl FnOnce(&str) -> Arc<dyn Approver>,
    /// Makes, from the Session's id, whoever answers the model's Questions. With none, as when
    /// nobody is there to answer, the model cannot ask any.
    asker: impl FnOnce(&str) -> Option<Arc<dyn Asker>>,
    /// Makes, from the Session's id, where its tools report things for the interface to act on,
    /// such as a request to archive the Session once its Turn ends.
    reports: impl FnOnce(&str) -> ReportSender,
    /// The runtime for the Session's Sandbox, shared with every other Session of the run.
    containers: Arc<Containers>,
    /// Makes the tools the model may use in the Session.
    tools: &dyn ToolFactory,
) -> Result<Run, SetupError> {
    let config = load_settings()?;
    if let Some(asked) = connection {
        config.connection(Some(asked))?;
    }
    let scratch = matches!(start, Start::NewScratch | Start::ResumeScratch(_));
    let main = (!scratch).then(|| main_checkout(directory)).transpose()?;
    let sessions = match &main {
        Some(main) => project_sessions(main)?,
        None => scratch_sessions_directory()?,
    };
    let session = open_session(&sessions, start)?;
    if scratch {
        SessionMetadata::update(&session.path, |metadata| metadata.rebuildable = Some(false))?;
    }
    let chosen = chosen_connection(&config, connection, &session.path)?;
    let connection = config.connection(Some(&chosen.name))?;
    let model = model.unwrap_or_else(|| config.model(connection)).to_owned();
    let name_model = config.name_model(connection).to_owned();
    let id = session::session_id(&session.path);
    let asker = asker(&id);
    let reports = reports(&id);
    let answering = asker.is_some().then(|| reports.clone());
    let host_approver = host_approver(&session.path, main.as_deref(), answering)?;
    let Readied {
        configured,
        installed,
        listing,
        place,
    } = readied(ReadiedInput {
        config: &config,
        connection,
        model: &model,
        id: &id,
        main: main.as_deref(),
        directory,
        wants_worktree: session.wants_worktree,
        approver: approver(&id),
        host_approver,
        asker,
        reports,
        containers,
        tools,
    })?;
    let naming = wants_name(&session).then(|| {
        let naming = Naming::new(configured.namer, name_model, session.path.clone());
        match (&place.worktree, &main) {
            (Some(_), Some(main)) => naming.with_branch(main.clone()),
            _ => naming,
        }
    });
    let rebuildable =
        SessionMetadata::read(&session.path).map_or(true, |metadata| metadata.can_rebuild());
    let connections = Connections::builder()
        .config(config.clone())
        .current(chosen.name)
        .log(session.path.clone())
        .maybe_main(main)
        .keyring(Arc::new(SystemKeyring))
        .build();
    Ok(Run {
        agent: Agent::new(configured.agent, session.log, session.entries)?,
        session: session.path,
        notices: chosen.notice.into_iter().chain(place.notice).collect(),
        descriptions_left_out: listing.without_descriptions,
        vim: config.vim,
        skills: installed,
        naming,
        connections,
        scratch,
        rebuildable,
    })
}

/// The Connection a Session runs on, as it is opened.
struct Chosen {
    /// The name of the Connection.
    name: String,
    /// What the person should know about the choice, when the Session could not have the
    /// Connection it last ran on.
    notice: Option<String>,
}

/// Decides which Connection the Session stored at `log` runs on: the one called `asked`, which
/// the Session keeps from now on, or else the one it last ran on, or else the default.
///
/// # Errors
/// Returns an error if the choice of `asked` cannot be recorded.
fn chosen_connection(
    config: &Config,
    asked: Option<&str>,
    log: &Path,
) -> Result<Chosen, SetupError> {
    if let Some(asked) = asked {
        connection::record_connection(log, asked)?;
        return Ok(Chosen {
            name: asked.to_owned(),
            notice: None,
        });
    }
    let saved = SessionMetadata::read(log)?.connection;
    let default = config.default_connection.clone();
    Ok(match saved {
        Some(saved) if config.connections.contains_key(&saved) => Chosen {
            name: saved,
            notice: None,
        },
        Some(saved) => Chosen {
            notice: Some(format!(
                "this Session ran on the Connection {saved}, which settings no longer define, \
                 so it runs on {default}"
            )),
            name: default,
        },
        None => Chosen {
            name: default,
            notice: None,
        },
    })
}

/// Returns whether the opened Session still needs a Session Name: it has neither one of its own
/// nor a first prompt to be known by.
fn wants_name(session: &OpenedLog) -> bool {
    let spoken = (session.entries.iter()).any(|entry| matches!(entry, Entry::User { .. }));
    !spoken && !session::is_named(&session.path)
}

/// Returns the main checkout of the project that `directory` is in, with symlinks resolved.
///
/// # Errors
/// Fails if `directory` cannot be read.
pub fn main_checkout(directory: &Path) -> Result<PathBuf, SetupError> {
    Ok(directory.canonicalize()?)
}

/// Returns where the Sessions of the project that `directory` is in are stored.
///
/// # Errors
/// Fails if `directory` cannot be read or the user data directory is unknown.
pub fn sessions_directory(directory: &Path) -> Result<PathBuf, SetupError> {
    project_sessions(&main_checkout(directory)?)
}

/// Returns where Scratch Sessions are stored, independent of any project.
///
/// # Errors
/// Fails if the user data directory is unknown.
pub fn scratch_sessions_directory() -> Result<PathBuf, SetupError> {
    Ok(app_dir(dirs::data_dir())?.join("scratch"))
}

/// Returns the store of every Session a run started in `directory` can open: the project's
/// Sessions and the Scratch Sessions.
///
/// # Errors
/// Fails if `directory` cannot be read or the user data directory is unknown.
pub fn session_store(directory: &Path) -> Result<SessionStore, SetupError> {
    Ok(SessionStore::new(
        sessions_directory(directory)?,
        scratch_sessions_directory()?,
    ))
}

/// Describes the stored Sessions of the project whose main checkout is `main` that are worth
/// listing, among those in `store`: those with something in them, those the person named, and
/// blank ones with a worktree, which would otherwise be left behind unnoticed.
///
/// # Errors
/// Fails if the project's Sessions directory exists but cannot be read.
pub fn listed_sessions(main: &Path, store: &SessionStore) -> io::Result<Vec<SessionSummary>> {
    let mut stored = store.list_project()?;
    stored.retain(|summary| {
        let id = session::session_id(&summary.path);
        let named = summary.first_prompt.is_some() || summary.name.is_some();
        named || workspace::worktree_path(main, &id).exists()
    });
    Ok(stored)
}

/// Returns the [`Start`] that resumes the Session with id `wanted` from wherever it is stored:
/// as a Scratch Session when one among `stored` has that id, or else as a project Session. This
/// is how `--resume` finds a Scratch Session without being told it is one.
#[must_use]
pub fn resuming<'a>(wanted: &'a str, stored: &[SessionSummary]) -> Start<'a> {
    let scratch = stored
        .iter()
        .any(|summary| summary.scratch && session::session_id(&summary.path) == wanted);
    Start::resume(wanted, scratch)
}

/// Picks the Session to show first: the one `resume` names, from wherever it is stored, or else
/// a blank Session. One that an earlier run left unused and unnamed among `stored` is reused, so
/// that merely launching does not pile up worktrees. `scratch` describes the stored Scratch
/// Sessions, so that `resume` finds one of them too.
#[must_use]
pub fn starting_session<'a>(
    resume: Option<&'a str>,
    stored: &'a [SessionSummary],
    scratch: &[SessionSummary],
) -> Start<'a> {
    let unused = stored
        .iter()
        .find(|summary| summary.first_prompt.is_none() && summary.name.is_none())
        .and_then(|summary| summary.path.file_stem()?.to_str());
    match resume {
        Some(wanted) => resuming(wanted, scratch),
        None => unused.map_or(Start::New(Place::Worktree), Start::Resume),
    }
}

/// Picks the Scratch Session to show first: the one `resume` names, or else the newest blank
/// Scratch Session, or else a new one. Reusing a blank one stops `/scratch` from piling up
/// Scratch Sessions.
#[must_use]
pub fn starting_scratch_session<'a>(
    resume: Option<&'a str>,
    stored: &'a [SessionSummary],
) -> Start<'a> {
    // Session ids sort by age, so among paths in one directory the greatest is the newest.
    let unused = stored
        .iter()
        .filter(|summary| summary.first_prompt.is_none() && summary.name.is_none())
        .max_by(|a, b| a.path.cmp(&b.path))
        .and_then(|summary| summary.path.file_stem()?.to_str());
    resume
        .or(unused)
        .map_or(Start::NewScratch, Start::ResumeScratch)
}

/// Returns where the Sessions of the project at `root` are stored.
fn project_sessions(root: &Path) -> Result<PathBuf, SetupError> {
    Ok(session::sessions_dir(&app_dir(dirs::data_dir())?, root))
}

/// Returns the user's settings, which every Session readied from now on runs by. An interface
/// reads them itself for what it must know before any Session is open, such as the Connections a
/// new Session can start on.
///
/// # Errors
/// Fails if the operating system gives no place for settings, or the settings are unreadable.
pub fn load_settings() -> Result<Config, SetupError> {
    let path = app_dir(dirs::config_dir())?.join("config.toml");
    Ok(Config::load(&path)?)
}

/// The model a run has chosen, and how to reach it.
struct Backend<'a> {
    /// How to reach the model's Provider.
    connection: &'a Connection,
    /// The identifier of the model to request.
    model: String,
    /// The main checkout, where a `.env` file would be, since git leaves it out of worktrees.
    main: &'a Path,
    /// The names of the secrets of every Connection in settings, which are kept from commands
    /// on the host, since the Session can switch to any of them.
    secrets: Vec<String>,
}

/// Finds the [`Skill`]s for a Session working in the project at `root`: the project's own,
/// including those of `directory`, where the person started, if it lies inside `root`, and the
/// person's.
#[must_use]
pub fn installed_skills(root: &Path, directory: &Path) -> Vec<Skill> {
    let home = dirs::home_dir();
    commands::discover_skills(&commands::skill_locations(root, directory, home.as_deref()))
}

/// Finds the person's own Skills, for a Session with no project.
#[must_use]
pub fn personal_skills() -> Vec<Skill> {
    let home = dirs::home_dir();
    commands::discover_skills(&commands::personal_skill_locations(home.as_deref()))
}

/// Returns the ones among `installed` that the model may load on its own.
fn offered_skills(installed: &[Skill]) -> Vec<Skill> {
    installed
        .iter()
        .filter(|skill| skill.model_invocable)
        .cloned()
        .collect()
}

/// Returns the secrets the tools of a Session in the project at `main` may use, found where a
/// Connection's secret would be: the system keyring, the environment, or the `.env` file in
/// `main`.
fn project_secrets(main: &Path) -> Secrets {
    let main = main.to_owned();
    Secrets::new(move |name| resolve_secret(name, &SystemKeyring, &main).ok())
}

/// What a Session's models run on.
struct Configured {
    /// What the agent runs on.
    agent: AgentConfig,
    /// The service that runs the model that names the Session, on the same Connection as the
    /// agent's but asking for little effort.
    namer: Arc<dyn Provider>,
}

/// Decides what the agent for a Session, and the model that names it, run on.
#[builder]
fn agent_config(
    /// The model the run has chosen.
    backend: &Backend<'_>,
    /// The id of the Session.
    id: &str,
    /// Where the Session works.
    place: &Workplace,
    /// Who decides on the Session's shell commands that would run on the host.
    approver: Arc<dyn Approver>,
    /// Who decides which web hosts the model may fetch pages from in the Session.
    host_approver: Arc<dyn HostApprover>,
    /// Who answers the model's Questions in the Session, if anyone does.
    asker: Option<Arc<dyn Asker>>,
    /// Where the Session's tools report things for the interface to act on.
    reports: ReportSender,
    /// The runtime for the Session's Sandbox.
    containers: Arc<Containers>,
    /// Makes the tools the model may use in the Session.
    tools: &dyn ToolFactory,
    /// Every Skill installed for the Session. The model may read the files of all of them, since
    /// a person may run any of them, but is offered only those it may load on its own.
    skills: &[Skill],
    /// How the system prompt lists those Skills.
    listing: &SkillListing,
) -> Result<Configured, SetupError> {
    let connection = backend.connection;
    SystemKeyring::connect();
    let secret = resolve_secret(&connection.secret, &SystemKeyring, backend.main)?;
    let root = place.worktree.as_deref().unwrap_or(backend.main);
    let workspace = root.canonicalize()?;
    let workspace = Workspace {
        readable: (skills.iter())
            .filter_map(|s| s.path.parent().map(Path::to_owned))
            .collect(),
        sandbox: Arc::new(Sandbox::new(containers, id, &workspace)),
        root: workspace,
        main_checkout: place.worktree.as_ref().map(|_| backend.main.to_owned()),
    };
    let context = ToolContext {
        workspace: Some(workspace),
        approver,
        host_approver,
        asker,
        reports,
        skills: offered_skills(skills),
        secret_env: backend.secrets.clone(),
        secrets: project_secrets(backend.main),
        session_info: Arc::new(Mutex::new(SessionInfo {
            session_id: id.to_owned(),
            model: backend.model.clone(),
            effort: Some(connection.effort),
        })),
    };
    let tools = ToolBox::new(tools.tools(&context)?, context.session_info);
    let home = dirs::home_dir();
    let claude = commands::claude_directory(home.as_deref(), |name| std::env::var_os(name));
    let system = session::system_prompt(root, claude.as_deref());
    let system = session::skills_prompt(&system, listing);
    let system = match place.worktree {
        Some(_) => session::worktree_prompt(&system),
        None => system,
    };
    let opened = connection::open_connection(connection, secret)?;
    Ok(Configured {
        namer: opened.namer,
        agent: AgentConfig {
            provider: opened.provider,
            model: backend.model.clone(),
            system,
            tools,
            context_limit: connection.context_limit,
        },
    })
}

/// Decides what a Scratch Session's agent and naming model run on. A Scratch Session has no
/// project, so no secret, its Connection's or a tool's, ever comes from a `.env` file. Its tools
/// get no Workspace and nobody to ask Questions, which leaves them only the web.
#[builder]
fn scratch_configured(
    /// The Connection the Session runs on.
    connection: &Connection,
    /// The identifier of the model to request.
    model: &str,
    /// The id of the Session.
    id: &str,
    /// Who decides which web hosts the model may fetch pages from in the Session.
    host_approver: Arc<dyn HostApprover>,
    /// Where the Session's tools report things for the interface to act on.
    reports: ReportSender,
    /// Makes the tools the model may use in the Session.
    tools: &dyn ToolFactory,
) -> Result<Configured, SetupError> {
    SystemKeyring::connect();
    let secret = resolve_secret_without_dotenv(&connection.secret, &SystemKeyring)?;
    let opened = connection::open_connection(connection, secret)?;
    let home = dirs::home_dir();
    let claude = commands::claude_directory(home.as_deref(), |name| std::env::var_os(name));
    let system = session::scratch_prompt(claude.as_deref());
    let context = ToolContext::builder()
        .approver(Arc::new(DenyAll))
        .host_approver(host_approver)
        .reports(reports)
        .secrets(Secrets::new(|name| {
            resolve_secret_without_dotenv(name, &SystemKeyring).ok()
        }))
        .session_info(Arc::new(Mutex::new(SessionInfo {
            session_id: id.to_owned(),
            model: model.to_owned(),
            effort: Some(connection.effort),
        })))
        .build();
    Ok(Configured {
        namer: opened.namer,
        agent: AgentConfig {
            provider: opened.provider,
            model: model.to_owned(),
            system,
            tools: ToolBox::new(tools.tools(&context)?, context.session_info),
            context_limit: connection.context_limit,
        },
    })
}

/// What [`readied`] settles for a Session, before its naming and Connections are added.
struct Readied {
    /// What the agent and the model that names the Session run on.
    configured: Configured,
    /// Every Skill installed for the Session, which the person can run by name.
    installed: Vec<Skill>,
    /// How the system prompt lists the Skills the model may load on its own.
    listing: SkillListing,
    /// Where the Session works, and what to tell the person about it.
    place: Workplace,
}

/// The facts [`readied`] needs, which have too many pieces to pass one by one.
struct ReadiedInput<'a> {
    /// The user's settings, which name every Connection.
    config: &'a Config,
    /// The Connection the Session runs on.
    connection: &'a Connection,
    /// The identifier of the model to request.
    model: &'a str,
    /// The id of the Session.
    id: &'a str,
    /// The project's main checkout. Missing for a Scratch Session.
    main: Option<&'a Path>,
    /// The directory the person started in, inside the project.
    directory: &'a Path,
    /// Whether the Session should get a worktree if it has none.
    wants_worktree: bool,
    /// Who decides on shell commands that would run on the host.
    approver: Arc<dyn Approver>,
    /// Who decides which web hosts the model may fetch pages from.
    host_approver: Arc<dyn HostApprover>,
    /// Who answers the model's Questions, if anyone does.
    asker: Option<Arc<dyn Asker>>,
    /// Where the Session's tools report things for the interface to act on.
    reports: ReportSender,
    /// The runtime for the Session's Sandbox.
    containers: Arc<Containers>,
    /// Makes the tools the model may use in the Session.
    tools: &'a dyn ToolFactory,
}

/// Readies a Session's agent configuration, Skills, Skill listing and Workplace. A project
/// Session works in its checkout; a Scratch Session has no checkout, so only tools that need none.
fn readied(input: ReadiedInput<'_>) -> Result<Readied, SetupError> {
    let ReadiedInput {
        config,
        connection,
        model,
        id,
        main,
        directory,
        wants_worktree,
        approver,
        host_approver,
        asker,
        reports,
        containers,
        tools,
    } = input;
    let Some(main) = main else {
        return Ok(Readied {
            configured: scratch_configured()
                .connection(connection)
                .model(model)
                .id(id)
                .host_approver(host_approver)
                .reports(reports)
                .tools(tools)
                .call()?,
            installed: personal_skills(),
            listing: SkillListing::new(&[], connection.context_limit),
            place: Workplace {
                worktree: None,
                notice: None,
            },
        });
    };
    let place = workplace(main, id, wants_worktree);
    let installed = installed_skills(place.worktree.as_deref().unwrap_or(main), directory);
    let listing = SkillListing::new(&offered_skills(&installed), connection.context_limit);
    let backend = Backend {
        connection,
        model: model.to_owned(),
        main,
        secrets: config
            .connections
            .values()
            .map(|c| c.secret.clone())
            .collect(),
    };
    let configured = agent_config()
        .backend(&backend)
        .id(id)
        .place(&place)
        .approver(approver)
        .host_approver(host_approver)
        .maybe_asker(asker)
        .reports(reports)
        .containers(containers)
        .tools(tools)
        .skills(&installed)
        .listing(&listing)
        .call()?;
    Ok(Readied {
        configured,
        installed,
        listing,
        place,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_asked_connection_applies_to_the_first_session_and_new_ones() {
        let mut asked = AskedConnection::new(Some("work".into()));
        assert_eq!(asked.for_opening(Start::Resume("1")), Some("work"));
        assert_eq!(asked.for_opening(Start::Resume("2")), None);
        assert_eq!(asked.for_opening(Start::New(Place::Worktree)), Some("work"));
        let mut none = AskedConnection::default();
        assert_eq!(none.for_opening(Start::New(Place::Worktree)), None);
    }

    #[test]
    fn only_a_session_with_nothing_to_be_known_by_wants_a_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut new = open_session(dir.path(), Start::New(Place::MainCheckout)).unwrap();
        assert!(wants_name(&new));
        new.entries.push(Entry::User { text: "hi".into() });
        assert!(!wants_name(&new));
        new.entries.clear();
        let id = session::session_id(&new.path);
        session::name_session(dir.path(), &id, Some("named")).unwrap();
        assert!(!wants_name(&new));
    }

    #[test]
    fn a_new_session_is_created_and_can_be_resumed() {
        let dir = tempfile::tempdir().unwrap();
        let mut new = open_session(dir.path(), Start::New(Place::Worktree)).unwrap();
        assert_eq!(new.entries, Vec::new());
        assert!(new.wants_worktree);
        new.log.append(&Entry::TurnCancelled).unwrap();
        let path = new.path;
        drop(new.log);

        let id = session::session_id(&path);
        let by_id = open_session(dir.path(), Start::Resume(&id)).unwrap();
        assert!(open_session(dir.path(), Start::Resume(LATEST)).is_err());
        drop(by_id.log);
        let newest = open_session(dir.path(), Start::Resume(LATEST)).unwrap();

        assert_eq!(by_id.path, path);
        assert_eq!(newest.path, path);
        assert_eq!(by_id.entries, [Entry::TurnCancelled]);
        assert!(!by_id.wants_worktree);
    }

    #[test]
    fn resuming_with_nothing_to_resume_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(open_session(dir.path(), Start::Resume(LATEST)).is_err());
        assert!(open_session(dir.path(), Start::Resume("missing")).is_err());
    }

    #[test]
    fn a_main_checkout_session_wants_no_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let new = open_session(dir.path(), Start::New(Place::MainCheckout)).unwrap();
        assert!(!new.wants_worktree);
    }

    #[test]
    fn resuming_an_archived_session_restores_it_and_asks_for_a_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let path = session::session_path(dir.path(), "1");
        SessionLog::create(&path).unwrap();
        session::archive_session(dir.path(), "1").unwrap();

        let restored = open_session(dir.path(), Start::Resume("1")).unwrap();

        assert_eq!(restored.path, path);
        assert!(restored.wants_worktree);
    }

    #[test]
    fn sessions_work_where_they_can() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path();

        let plain = workplace(main, "1", false);
        assert_eq!((plain.worktree, plain.notice), (None, None));

        let fallback = workplace(main, "1", true);
        assert_eq!(fallback.worktree, None);
        assert!(fallback.notice.unwrap().contains("main checkout"));

        let existing = workspace::worktree_path(main, "2");
        std::fs::create_dir_all(&existing).unwrap();
        let found = workplace(main, "2", false);
        assert_eq!(found.worktree, Some(existing));
    }

    /// Describes the stored Session with id `id`, which the person started with `first_prompt`.
    fn summary(id: &str, first_prompt: Option<&str>) -> SessionSummary {
        SessionSummary {
            path: PathBuf::from(format!("/s/{id}.jsonl")),
            first_prompt: first_prompt.map(str::to_owned),
            name: None,
            modified: std::time::UNIX_EPOCH,
            parked: false,
            scratch: false,
        }
    }

    #[test]
    fn launching_reuses_an_unused_session_unless_told_otherwise() {
        let stored = [summary("1", Some("hello")), summary("2", None)];
        let spoken = &stored[..1];
        let fresh = Start::New(Place::Worktree);

        assert_eq!(starting_session(None, &stored, &[]), Start::Resume("2"));
        assert_eq!(starting_session(None, spoken, &[]), fresh);
        assert_eq!(
            starting_session(Some("1"), &stored, &[]),
            Start::Resume("1")
        );

        let mut named = summary("3", None);
        named.name = Some("for later".into());
        assert_eq!(starting_session(None, &[named], &[]), fresh);
    }

    #[test]
    fn resuming_finds_a_scratch_session_by_its_id_alone() {
        let mut scratch = summary("7", Some("question"));
        scratch.scratch = true;
        let stored = [summary("1", Some("hello")), scratch];

        assert_eq!(resuming("7", &stored), Start::ResumeScratch("7"));
        assert_eq!(resuming("1", &stored), Start::Resume("1"));
        assert_eq!(resuming("missing", &stored), Start::Resume("missing"));
        assert_eq!(
            starting_session(Some("7"), &stored[..1], &stored[1..]),
            Start::ResumeScratch("7")
        );
    }

    #[test]
    fn scratch_sessions_reuse_the_newest_blank_one_or_start_new() {
        // The blank Sessions are listed out of order, as a directory read may list them.
        let stored = [
            summary("2", None),
            summary("1", Some("hello")),
            summary("3", None),
        ];
        let spoken = &stored[1..2];

        assert_eq!(
            starting_scratch_session(None, &stored),
            Start::ResumeScratch("3")
        );
        assert_eq!(starting_scratch_session(None, spoken), Start::NewScratch);
        assert_eq!(
            starting_scratch_session(Some("1"), &stored),
            Start::ResumeScratch("1")
        );
    }

    #[test]
    fn blank_sessions_are_listed_only_with_a_worktree() {
        let main = tempfile::tempdir().unwrap();
        let sessions = tempfile::tempdir().unwrap();
        for id in ["1", "2", "3"] {
            SessionLog::create(&session::session_path(sessions.path(), id)).unwrap();
        }
        let mut spoken = SessionLog::open(&session::session_path(sessions.path(), "1"))
            .unwrap()
            .0;
        spoken.append(&Entry::User { text: "hi".into() }).unwrap();
        drop(spoken);
        std::fs::create_dir_all(workspace::worktree_path(main.path(), "2")).unwrap();
        let store = SessionStore::new(sessions.path().to_owned(), main.path().join("scratch"));

        let listed = listed_sessions(main.path(), &store).unwrap();

        let mut ids: Vec<_> = listed
            .iter()
            .map(|s| session::session_id(&s.path))
            .collect();
        ids.sort();
        assert_eq!(ids, ["1", "2"]);
    }

    #[test]
    fn the_app_directory_needs_a_base() {
        assert!(app_dir(None).is_err());
        let found = app_dir(Some(PathBuf::from("/base"))).unwrap();
        assert_eq!(found, Path::new("/base/sstack"));
    }
}
