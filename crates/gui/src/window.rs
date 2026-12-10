//! The window: the Sessions of one project, and a Layout of Panels that list them and show them,
//! each Session View with what was said in its Session and a prompt to say more.
//!
//! Most of what the person does acts on the Session on screen: the Session of the Session View
//! that had focus last. If that is an Empty Session View, no Session is on screen, and what the
//! person types and chooses goes to the Empty Session View instead.

mod build_info;
mod coding_demo;
mod content;
mod input;
mod keys;
mod list_cursor;
mod menu;
mod menu_bar;
mod saved_layout;
mod session;
mod sessions_list;
mod tab_bar;
mod tiles;
mod unstarted;

use std::cell::Cell;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use anyhow::Result;
use content::{Content, Demo, PanelType, Part, Shown, Viewing};
use iced::futures::future::{self, BoxFuture, FutureExt};
use iced::widget::scrollable::Viewport;
use iced::widget::{
    button, column, container, mouse_area, opaque, operation, responsive, row, scrollable, space,
    stack, text, text_editor,
};
use iced::{
    Element, Fill, Padding, Shrink, Size, Subscription, Task, Theme, clipboard, keyboard, task,
    time, window,
};
use input::Input;
use keys::{LayoutKey, ListKey, in_list, kept_from_nvim, pressed, shortcut};
use menu::{Menu, MenuEvent};
use rel::commands::{Command, Skill, parse_command};
use rel::connection::Connections;
use rel::open_session::{
    Exit, OpenSessions, Outcome, Place, Refusal, Run, SessionController, SessionState, Start,
};
use rel::protocol::{ReportSender, SessionReport};
use rel::running_harness::{InSession, Phase, RunningHarness};
use rel::session::{SessionSummary, window_title};
use rel::vim::VimEvent;
use rel::workspace::Checkout;
pub use saved_layout::LayoutFile;
use saved_layout::{SavedContent, StillThere};
use session::TrackedSession;
use tiles::{OUTLINE_WIDTH, Tiles};

use crate::asked::Controls;
use crate::layout::{
    Border, Layout, LayoutReport, PanelId, Placed, Point, Rect, Reflow, Room, Saved,
};
use crate::reports::Reports;
use crate::transcript::{ApprovalAnswer, Handlers};
use crate::vim_prompt::KeyOutcome;

/// How far from the newest output, in logical pixels, the transcript can sit and still follow
/// it, so that rounding in the layout does not stop it following.
const FOLLOW_SLACK: f32 = 1.0;

/// Space between the parts of the window, and around them, in logical pixels.
const SPACING: f32 = 10.0;

/// The room between a Content Panel's edge and what it shows, in logical pixels. It keeps the
/// content clear of the panel's rounded corners.
const PANEL_PADDING: f32 = SPACING;

/// How far the children of a nested Split Panel sit inside its bounds, in logical pixels. Half
/// the gap keeps the hierarchy readable without pushing the Panels far out of place.
const SPLIT_INSET: f32 = SPACING / 2.0;

/// How far outside the focused Panel the outer edge of its outline is, in logical pixels. It
/// matches [`OUTLINE_WIDTH`], so the outline's inner edge sits on the Panel's edge.
const OUTSET: f32 = OUTLINE_WIDTH;

/// The narrowest the prompt may be beside its buttons, in logical pixels. It fits about 25
/// characters, few enough that a Session View a third of a laptop screen wide keeps one row,
/// and enough that a line of the prompt holds a few words and nvim has room to move in.
/// Narrower than that, the buttons go under the prompt.
const MIN_PROMPT_WIDTH: f32 = 240.0;

/// What the button that sends the prompt says.
const SEND: &str = "Send";

/// What the button that sends the last prompt again says.
const RETRY: &str = "Retry";

/// The size of the buttons' words, in logical pixels, which is iced's default text size.
const BUTTON_TEXT: f32 = 16.0;

/// What the pill says that floats over the transcript while a question waits out of view.
const WAITING: &str = "Waiting for your answer";

/// The size of the pill's words, in logical pixels, a little smaller than the rest of the window.
const PILL_TEXT: f32 = 14.0;

/// How round the pill's corners are, in logical pixels: enough to round its ends fully.
const PILL_RADIUS: f32 = 999.0;

/// What the person is told when what they sent waits for the running Turn.
const QUEUED: &str =
    "queued: the agent reads it after its current Step, and Interrupt gives it back";

/// What the person is told when Queued Prompts come back to the prompt unsent.
const WITHDRAWN: &str = "not sent: what you queued is back in the prompt";

/// What a window with no Panel left says, since nothing else is there to start a Session from.
#[cfg(target_os = "macos")]
const EMPTY: &str = "No Panels are open. Press Option-Return to open a Session View.";

/// What a window with no Panel left says, since nothing else is there to start a Session from.
#[cfg(not(target_os = "macos"))]
const EMPTY: &str = "No Panels are open. Press Alt-Enter to open a Session View.";

/// What the tab of an Empty Session View says.
const NEW_SESSION_TAB: &str = "New Session";

/// What the tab of a Sessions List says.
const SESSIONS_TAB: &str = "Sessions";

/// What the tab of a `CodingDemo` says.
const DEMO_TAB: &str = "Coding Demo";

/// What the tab of a Build Info panel says.
const BUILD_INFO_TAB: &str = "Build Info";

/// What the tab of a Menu Bar says.
const MENU_BAR_TAB: &str = "Menu Bar";

/// How often the Sessions List redraws how long each Session has waited.
const TICK: Duration = Duration::from_secs(1);

/// Builds the checkout of the Harness Source in the given directory for a Rebuild, ending in the
/// new binary or in why the build failed.
///
/// The window starts one when a Rebuild asks for it, and drops it to stop the build. Tests give
/// the window one that never runs cargo.
pub type Build = fn(PathBuf) -> BoxFuture<'static, Result<PathBuf, String>>;

/// A Session readied for the window, with the reports it will send the window.
pub struct Opened {
    /// The Session as setup readied it.
    pub run: Run,
    /// Where the window reads the Session's reports.
    pub reports: Reports,
    /// Where the Session's reports go, which the window hands the Turns it runs. The Session's
    /// Approver and Asker must ask through the same reports, or the window never sees their
    /// questions.
    pub sender: ReportSender,
}

/// The Connections a new Session can start on, which the window offers in an Empty Session View
/// before any Session is open to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartingConnections {
    /// The name of every Connection in settings, in order.
    pub names: Vec<String>,
    /// The name of the Connection a new Session starts on when no Session View with a Session
    /// has had focus to take one from.
    pub default: String,
}

/// Everything the window needs done to Sessions beyond itself.
pub trait Sessions {
    /// Readies the Session `start` asks for, on the Connection called `connection`, which the
    /// Session then keeps. With no `connection`, the Session runs on the one it would anyway.
    ///
    /// # Errors
    /// Fails if the Session cannot be readied, as when settings name no such Connection.
    fn open(&mut self, start: Start<'_>, connection: Option<&str>) -> Result<Opened>;

    /// Returns the Connections a new Session can start on.
    fn connections(&self) -> StartingConnections;

    /// Returns the Skills a new Session could run, which an Empty Session View checks a line
    /// against before it starts a Session for it. They are found in the main checkout, so a
    /// Skill that the new Session's worktree would lack still passes, and the Session refuses
    /// it once started.
    fn skills(&self) -> Vec<Skill>;

    /// Returns whether the person wants to type into a real nvim, which an Empty Session View's
    /// prompt does from the start if so.
    fn wants_vim(&self) -> bool;

    /// Readies a Scratch Session, reusing the newest blank one if there is one.
    ///
    /// # Errors
    /// Fails if the Session cannot be readied.
    fn open_scratch(&mut self) -> Result<Opened>;

    /// Refuses, saying why, if archiving the Session with id `id` would lose work.
    ///
    /// # Errors
    /// Fails if there is work to lose, or if that cannot be told.
    fn check_archive(&self, id: &str) -> Result<()>;

    /// Starts putting the Session with id `id` away in the background, returning the task that
    /// reports the outcome. The window calls this once [`Sessions::check_archive`] has passed,
    /// and takes the Session off the window at once, so the slow deletion of its worktree never
    /// holds up the screen.
    fn archive_in_background(&mut self, id: String) -> Task<Message>;

    /// Stores `name` as the Session Name of the Session with id `id`, so that it lasts beyond this
    /// run. With `None`, the Session is known by its first prompt again.
    ///
    /// # Errors
    /// Fails if the name could not be stored.
    fn rename(&mut self, id: &str, name: Option<&str>) -> Result<()>;

    /// Returns the directory that a Rebuild of `checkout`, asked for from the Session with id
    /// `id`, builds.
    ///
    /// # Errors
    /// Fails, saying why for the person to read, if there is no such checkout to build, such as
    /// the worktree of a Session that works in the main checkout.
    fn harness_source(&self, checkout: Checkout, id: &str) -> Result<PathBuf, String>;

    /// Returns the absolute path to the worktree of the Session with id `id`, if it has one.
    fn worktree_path(&self, id: &str) -> Option<PathBuf>;

    /// Returns the absolute path to the Workspace of the Session with id `id`: its worktree if
    /// it has one, or else the main checkout. A Scratch Session belongs to no project, so it
    /// gives nothing.
    fn workspace_path(&self, id: &str) -> Option<PathBuf>;
}

/// What the process does once the window has closed for a Rebuild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relaunch {
    /// The `rel-gui` the Rebuild built, to relaunch into.
    pub binary: PathBuf,
    /// Where the Session that was on screen is stored, which the new binary opens.
    pub session: PathBuf,
}

/// What the window opens with.
pub struct Ready {
    /// The Session to show first, which may also be one of `stored`. With none, the window
    /// opens on the saved Layout as it was, or with no Layout saved, on an Empty Session View,
    /// so that launching starts no Session.
    pub first: Option<Opened>,
    /// The stored Sessions to list, which get an agent only once shown.
    pub stored: Vec<SessionSummary>,
    /// Where the window opens, archives and renames Sessions as the person asks.
    pub sessions: Box<dyn Sessions>,
    /// How the window builds `rel-gui` when the person asks for a Rebuild.
    pub build: Build,
    /// Where the window leaves what to relaunch into as it closes for a Rebuild, for the process
    /// to carry out once iced has torn the window down. Empty if the window closed for any other
    /// reason.
    pub relaunch: Arc<OnceLock<Relaunch>>,
    /// Where the project's Layout is saved, which the window opens on and keeps up to date.
    pub layout_file: LayoutFile,
}

/// The window, which takes the person's prompts for the Session on screen, shows the replies,
/// and lets them switch between Sessions while the others carry on.
pub struct Window {
    /// The rules every open Session follows together, such as on the way to a Rebuild.
    harness: RunningHarness,
    /// Every Session the person can switch to, in no meaningful order.
    views: Vec<TrackedSession>,
    /// The Panels the window is made of. The person can close any of them, so it may have no
    /// Session View, or no Panel at all.
    layout: Layout<Content>,
    /// Where Sessions are opened, archived and renamed.
    sessions: Box<dyn Sessions>,
    /// Sessions whose archive is under way, kept until the archive finishes so that a failed one
    /// can be listed again.
    archiving: Vec<TrackedSession>,
    /// How the window builds `rel-gui` for a Rebuild.
    build: Build,
    /// The build a Rebuild started, while it runs. Dropping it stops the build.
    building: Option<task::Handle>,
    /// Where the window leaves what to relaunch into, once a Rebuild is ready.
    relaunch: Arc<OnceLock<Relaunch>>,
    /// The id of the Session the latest Rebuild was asked in, which stands in for the Session on
    /// screen if the person closes every Session View before the Rebuild ends.
    rebuild_asked_in: Option<String>,
    /// Where the Layout is saved each time it changes, so that the next launch opens on it.
    layout_file: LayoutFile,
    /// Whether the person is dragging a border, from the first move of the pointer to the
    /// release. The Layout is not saved meanwhile, whatever else happens, so that a drag is
    /// written once.
    dragging: bool,
    /// The area the Layout last filled when the window drew it, which a copied Layout report
    /// places the Panels in. Missing until the window has drawn once, or first been told its
    /// size.
    last_area: Cell<Option<Rect>>,
    /// Panels opened before the window knew its size, which wait for the first resize to be
    /// reflowed with their Panel Type's preferred size.
    unfitted: Vec<PanelId>,
}

/// Something that happened in the window, for [`Window::update`] to act on.
#[derive(Debug, Clone)]
pub enum Message {
    /// Something happened in this Content Panel. Unless it only reports how the Panel is laid
    /// out or scrolled, or is a Layout key, the Panel takes focus before the window acts on it.
    In(PanelId, Box<Message>),
    /// The person clicked on this Content Panel, which gives it focus and closes any open menu
    /// in it.
    FocusClose(PanelId),
    /// The person clicked a tab, which gives focus to this Content Panel, the one that had
    /// focus last in the child the tab stands for, and so brings that child on show.
    Tab(PanelId),
    /// The person pressed a Layout key, which acts on the focused Panel.
    Layout(LayoutKey),
    /// The person dragged a border between two Panels of a Split Panel, which leaves focus
    /// where it is.
    Resize {
        /// The border, as the person grabbed it.
        border: Border,
        /// Where the pointer is now, from the top left corner of the area the Layout fills.
        to: Point,
    },
    /// The person let go of the border they were dragging. The Layout is saved only now, not
    /// on each move of the pointer before.
    Resized,
    /// The window was resized, or first told its size. Panels opened before this can now be
    /// reflowed with their Panel Type's preferred size.
    WindowResized(Size),
    /// The person changed the plain prompt.
    Edit(text_editor::Action),
    /// The person pressed a key while typing into nvim, which no widget kept for itself.
    Key(keyboard::Event),
    /// The person pressed a key that moves the cursor of the focused Sessions List, or chooses
    /// the Session under it.
    ListKey(ListKey),
    /// The nvim of the prompt with this key reported on what the person is typing. The key
    /// belongs to the prompt, not to a Session, so the reports find the prompt of an Empty
    /// Session View, and that same prompt once it carries on into the view's Session.
    Vim(u64, VimEvent),
    /// The clipboard was read for a paste into nvim, and held this, if it held text.
    Pasted(Option<String>),
    /// The window laid out the prompt that nvim edits at this size, in logical pixels.
    PromptResized(Size),
    /// The person sent the prompt.
    Submit,
    /// The person asked to send the last prompt again, after a Turn ended without doing what
    /// they wanted.
    Retry,
    /// Core reported on the Session with this id.
    Report(String, SessionReport),
    /// The person answered the question about a shell command.
    Answer(ApprovalAnswer),
    /// The person clicked a link in a reply, which leads to this address.
    OpenLink(String),
    /// The person asked to put this text from the transcript on the clipboard.
    Copy(String),
    /// The person clicked a tool call's header in the transcript, to show its whole input or
    /// hide it again. The number is the call's place in the transcript.
    ToggleTool(usize),
    /// The person picked a row of one of the model's open Questions.
    Choose {
        /// The position of the Question in its set.
        question: usize,
        /// The row picked: a choice, or after every choice, the person's own words.
        row: usize,
    },
    /// The person changed their own words for one of the model's open Questions.
    Write {
        /// The position of the Question in its set.
        question: usize,
        /// Everything they have written for it now.
        words: String,
    },
    /// The person sent their answers to the model's open Questions.
    SendAnswers,
    /// The person chose to answer the model's open Questions in the conversation instead.
    Decline,
    /// The person asked to interrupt.
    Interrupt,
    /// The person asked for a Rebuild of the main checkout, as `/rebuild` does.
    RebuildMain,
    /// The person asked for a Rebuild of the Session's worktree, as `/rebuild --worktree` does.
    RebuildWorktree,
    /// The person asked to close the window, which quits as `/quit` does, and quits instead of
    /// relaunching during a Rebuild.
    CloseRequested,
    /// The build a Rebuild started finished, with the new binary or why it failed.
    Built(Result<PathBuf, String>),
    /// The person asked to see the newest output, as the pill over an open question that is
    /// out of view offers.
    JumpToEnd,
    /// The person scrolled the transcript.
    Scrolled {
        /// Whether the newest output is in view.
        at_end: bool,
    },
    /// The person chose the Session with this id in a Sessions List, or in the list an Empty
    /// Session View shows.
    Show(String),
    /// The person asked for an Empty Session View whose Session will work in its own worktree,
    /// as `/new` does.
    NewSession,
    /// The person asked for an Empty Session View whose Session will work in the main checkout,
    /// as `/new-main` does.
    NewMainSession,
    /// The person asked for a Scratch Session, as `/scratch` does.
    NewScratchSession,
    /// The person opened, closed or typed into the menu.
    Menu(MenuEvent),
    /// The person chose this Panel Type from the dropdown in the focused Content Panel's bar,
    /// to change that Content Panel to it in place.
    ChangePanelType(PanelType),
    /// The person changed the path typed in the focused `CodingDemo` to this.
    DemoPath(String),
    /// The person submitted the path typed in the focused `CodingDemo`, to load that file from
    /// the Workspace of the Session on screen.
    DemoOpen,
    /// The person confirmed the name typed into the menu's Rename field, as `/rename` does.
    Renamed,
    /// The person chose the Connection with this name for the Session on screen, as
    /// `/connection` does.
    SwitchConnection(String),
    /// The person asked to put the Session on screen's worktree path on the clipboard.
    CopyWorktreePath(String),
    /// The person asked to put a report of the Layout on the clipboard, to paste into a bug
    /// report.
    CopyLayout,
    /// The person asked to put the Session on screen away, as `/archive` does, which refuses if
    /// that would lose work.
    Archive,
    /// Putting the Session with this id away finished, or failed and it is back in the list.
    Archived(String, Result<(), String>),
    /// The person asked for the Session that has waited longest for them.
    LongestWaiting,
    /// Time passed, so how long each Session has waited needs redrawing.
    Tick,
}

impl Window {
    /// Opens the window on the readied Sessions and the saved Layout, starts an agent for the
    /// Session of every Session View in it, and carries on every Turn an earlier run left
    /// parked. A first Session comes on screen as choosing it would put it there. With no
    /// Layout saved, or one that cannot be read, the window opens on a Sessions List beside a
    /// Session View of the first Session, or beside an Empty Session View if there is no first.
    ///
    /// Opening writes nothing. The file is written once the Layout changes from what the window
    /// opened on, so a file that cannot be read stays as it is until then.
    ///
    /// Must be called inside a Tokio runtime, which runs the Sessions' Turns.
    pub fn open(ready: Ready) -> Self {
        let Ready {
            first,
            stored,
            sessions,
            build,
            relaunch,
            layout_file,
        } = ready;
        let mut window = Self {
            harness: RunningHarness::default(),
            views: stored.into_iter().map(TrackedSession::stored).collect(),
            layout: Layout::new(),
            sessions,
            archiving: Vec::new(),
            build,
            building: None,
            relaunch,
            rebuild_asked_in: None,
            layout_file,
            dragging: false,
            last_area: Cell::new(None),
            unfitted: Vec::new(),
        };
        let first = first.map(|first| window.adopt(first));
        match window.layout_file.read() {
            Some(saved) => window.restore_layout(saved, first),
            None => window.open_default_layout(first),
        }
        window.open_shown_sessions();
        window.continue_parked();
        let opened_on = window.layout.saved(SavedContent::of);
        window.layout_file.settle(opened_on);
        window
    }

    /// Adds `first`, the Session the window opens with, to the Sessions it has, as one of the
    /// stored Sessions if it is among them, and returns its position in `views`.
    fn adopt(&mut self, first: Opened) -> usize {
        let found = (self.views.iter()).position(|view| view.path() == first.run.session);
        if let Some(index) = found {
            self.views[index].attach(first, None);
            index
        } else {
            self.views.push(TrackedSession::opened(first, None));
            self.views.len() - 1
        }
    }

    /// Puts in place the Layout that `saved` describes, as far as the Sessions and Connections
    /// it names are still there, then puts the Session at position `first` in `views` on
    /// screen, if there is one, as choosing it would. A Session View whose Session the window
    /// no longer has, such as one archived since, is left out as if it had been closed.
    fn restore_layout(&mut self, saved: Saved<SavedContent>, first: Option<usize>) {
        let mut still_there = StillThere {
            sessions: self.views.iter().map(|view| view.id().to_owned()).collect(),
            connections: self.sessions.connections(),
            vim: self.sessions.wants_vim(),
            runnable: self.runnable(),
        };
        self.layout = Layout::restored(saved, |content| content.restored(&mut still_there));
        if let Some(first) = first {
            self.put_on_screen(first);
        }
    }

    /// Opens `content` as the next sibling of `beside`, or of the focused Panel if `beside` is
    /// missing or gone, gives it focus, and reflows the Split Panel it lands in with the room it
    /// has. If the window does not know its size yet, it reflows with [`default_area`] and then
    /// again once the first resize tells it the real room.
    fn open_content(&mut self, content: Content, beside: Option<PanelId>) -> PanelId {
        let panel = self.layout.open(content, beside);
        let area = self.last_area.get().unwrap_or_else(default_area);
        self.layout
            .reflow_around(panel, Reflow::new(room(area), &Content::size_preference));
        if self.last_area.get().is_none() {
            self.unfitted.push(panel);
        }
        panel
    }

    /// Notes the size the window's Layout now fills, and reflows every Panel that opened before
    /// the window knew its size, so each takes its Panel Type's preferred size where the room
    /// allows.
    fn window_resized(&mut self, size: Size) {
        let area = euclid::rect(
            0.0,
            0.0,
            (size.width - 2.0 * SPACING).max(0.0),
            (size.height - 2.0 * SPACING).max(0.0),
        );
        self.last_area.set(Some(area));
        for panel in self.unfitted.drain(..) {
            self.layout
                .reflow_around(panel, Reflow::new(room(area), &Content::size_preference));
        }
    }

    /// Opens the Layout a window starts with when none is saved: a Sessions List beside a
    /// Session View of the Session at position `first` in `views`, or beside an Empty Session
    /// View if there is no first.
    fn open_default_layout(&mut self, first: Option<usize>) {
        let _list = self.open_content(Content::sessions_list(), None);
        match first {
            Some(first) => self.put_on_screen(first),
            None => {
                let _ = self.open_unstarted(Place::Worktree);
            }
        }
    }

    /// Starts an agent for the Session of every Session View, as showing the Session would. A
    /// Session that cannot open keeps its Session View, and the person is told why.
    fn open_shown_sessions(&mut self) {
        let contents = self.layout.contents().into_iter();
        let shown = contents.filter_map(|(_, content)| content.viewing());
        let indexes: Vec<usize> = shown
            .filter_map(|viewing| self.position(&viewing.session))
            .collect();
        for index in indexes {
            if let Err(error) = self.ensure_agent(index, None) {
                let _ = self.notice(format!("could not open the Session: {error}"));
            }
        }
    }

    /// Acts on `message`, returning what iced should do next. Whatever changed, the cursor of
    /// each Sessions List then rests where it belongs, as [`Self::settle_cursors`] says, and the
    /// Layout is saved if it changed, except while the person drags a border.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.act(message);
        self.settle_cursors();
        if !self.dragging {
            self.save_layout();
        }
        task
    }

    /// Writes the Layout to its file if it changed since it was last written, or since the
    /// window opened. If that fails, the person is told why, and the next change tries again.
    fn save_layout(&mut self) {
        let saved = self.layout.saved(SavedContent::of);
        if let Err(error) = self.layout_file.save(saved) {
            let _ = self.notice(format!("could not save the Layout: {error}"));
        }
    }

    /// Returns the Layout in the form a bug report pastes, placed in `area` as the window drew
    /// it, with each Content Panel saved as the window saves it.
    fn layout_report(&self, area: Rect) -> LayoutReport<SavedContent> {
        self.layout.report(room(area), SavedContent::of)
    }

    /// Copies a report of the Layout as the window last drew it to the clipboard, and tells the
    /// person where to paste it. If the report cannot be written as JSON, the person is told why
    /// instead.
    fn copy_layout(&mut self) -> Task<Message> {
        let area = self.last_area.get().unwrap_or_else(Rect::zero);
        let report = self.layout_report(area);
        match serde_json::to_string_pretty(&report) {
            Ok(json) => Task::batch([
                self.notice("Layout copied. Paste it into your bug report.".to_owned()),
                clipboard::write(json),
            ]),
            Err(error) => self.notice(format!("could not copy the Layout: {error}")),
        }
    }

    /// Acts on `message`, returning what iced should do next.
    fn act(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::In(panel, message) => self.within(panel, *message),
            Message::FocusClose(panel) => {
                self.layout.focus(panel);
                self.set_menu(Menu::Closed);
                Task::none()
            }
            Message::Tab(panel) => {
                self.change_layout(|layout| layout.focus(panel));
                self.keyboard_to_focused()
            }
            Message::Layout(key) => self.rearrange(key),
            Message::Resize { border, to } => {
                self.dragging = true;
                self.layout.drag(border, to);
                Task::none()
            }
            Message::Resized => {
                self.dragging = false;
                Task::none()
            }
            Message::WindowResized(size) => {
                self.window_resized(size);
                Task::none()
            }
            Message::Edit(action) => self.recent_prompt_do(|prompt| prompt.perform(action)),
            Message::Key(event) => self.key(&event),
            Message::ListKey(key) => self.list_key(key),
            Message::Vim(key, event) => self.vim(key, event),
            Message::Pasted(pasted) => self.recent_prompt_do(|prompt| prompt.paste(pasted)),
            Message::PromptResized(size) => self.recent_prompt_do(|prompt| prompt.resized(size)),
            Message::Submit => self.submit(),
            Message::Retry => self.retry(),
            Message::Report(id, report) => self.report(&id, &report),
            Message::Scrolled { at_end } => self.on_screen_do(|view| view.scrolled(at_end)),
            Message::Answer(answer) => self.on_screen_do(|view| view.answer(answer)),
            Message::OpenLink(uri) => self.open_link(&uri),
            Message::Copy(words) => clipboard::write(words),
            Message::CopyLayout => {
                self.close_menus();
                self.copy_layout()
            }
            Message::ToggleTool(index) => self.on_screen_do(|view| view.toggle_tool(index)),
            message @ (Message::Choose { .. }
            | Message::Write { .. }
            | Message::SendAnswers
            | Message::Decline) => self.on_screen_do(|view| answer_questions(view, message)),
            Message::JumpToEnd => self.jump_to_end(),
            Message::Interrupt => self.interrupt(),
            Message::Built(built) => self.built(built),
            Message::Archived(id, outcome) => {
                self.archived(&id, outcome);
                Task::none()
            }
            Message::RebuildMain => self.command("/rebuild"),
            Message::RebuildWorktree => self.command("/rebuild --worktree"),
            Message::CloseRequested => {
                self.close_menus();
                self.close()
            }
            Message::Menu(event) => self.menu_event(event),
            Message::ChangePanelType(panel_type) => self.change_panel_type(panel_type),
            Message::DemoPath(path) => self.demo_do(|demo| demo.path = path),
            Message::DemoOpen => self.open_in_demo(),
            Message::Renamed => self.renamed(),
            message => self.switch(message),
        }
    }

    /// Acts on `message`, which came from the Content Panel `panel`. What only reports how a
    /// Session View is scrolled or laid out goes to that Session View wherever focus is, since
    /// it happens without the person, as when a transcript follows its newest output. Anything
    /// else is the person's doing, so `panel` takes focus first. The exception is a Layout key,
    /// which acts on the Panel that already has focus, the one the outline is around, even if
    /// the prompt of another Panel had the keyboard.
    fn within(&mut self, panel: PanelId, message: Message) -> Task<Message> {
        let viewing = self.layout.content(panel).and_then(Content::viewing);
        let session = viewing.and_then(|viewing| self.position(&viewing.session));
        match (message, session) {
            (Message::Scrolled { at_end }, Some(index)) => self.views[index].scrolled(at_end),
            (Message::PromptResized(size), _) => {
                if let Some(prompt) = self.prompt_mut(panel) {
                    prompt.resized(size);
                }
            }
            (Message::Layout(key), _) => return self.rearrange(key),
            (message, _) => {
                self.layout.focus(panel);
                return self.update(message);
            }
        }
        Task::none()
    }

    /// Returns the prompt of the Session View `panel`, which is its Session's prompt, or an
    /// Empty Session View's own. Returns nothing if `panel` is no Session View.
    fn prompt(&self, panel: PanelId) -> Option<&Input> {
        match self.layout.content(panel)? {
            Content::SessionView(viewing) => {
                Some(&self.views[self.position(&viewing.session)?].prompt)
            }
            Content::EmptySessionView(unstarted) => Some(&unstarted.prompt),
            Content::SessionsList(_)
            | Content::CodingDemo(_)
            | Content::BuildInfo(_)
            | Content::MenuBar(_) => None,
        }
    }

    /// Returns the prompt of the Session View `panel`, to change it, as [`Self::prompt`] does.
    fn prompt_mut(&mut self, panel: PanelId) -> Option<&mut Input> {
        let viewing = self.layout.content(panel).and_then(Content::viewing);
        match viewing.and_then(|viewing| self.position(&viewing.session)) {
            Some(index) => Some(&mut self.views[index].prompt),
            None => (self.layout.content_mut(panel))
                .and_then(Content::unstarted_mut)
                .map(|unstarted| &mut unstarted.prompt),
        }
    }

    /// Returns the prompt of the Session View that had focus last, where what the person types
    /// goes, if the Layout has a Session View.
    fn recent_prompt(&self) -> Option<&Input> {
        self.prompt(self.layout.recent(Content::is_view)?)
    }

    /// Does `act` to the prompt of the Session View that had focus last, or nothing if the
    /// Layout has no Session View, returning the task that has nothing more for iced to do.
    fn recent_prompt_do(&mut self, act: impl FnOnce(&mut Input)) -> Task<Message> {
        if let Some(prompt) = self.recent_prompt_mut() {
            act(prompt);
        }
        Task::none()
    }

    /// Returns the prompt of the Session View that had focus last, to change it, as
    /// [`Self::recent_prompt`] does.
    fn recent_prompt_mut(&mut self) -> Option<&mut Input> {
        let panel = self.layout.recent(Content::is_view)?;
        self.prompt_mut(panel)
    }

    /// Does to the Layout what the Layout key `key` asks, then gives the keyboard to the prompt
    /// of the focused Panel, so that what the person types next goes where the outline is.
    fn rearrange(&mut self, key: LayoutKey) -> Task<Message> {
        let room = self.last_area.get().map(room);
        self.change_layout(|layout| match key {
            LayoutKey::Focus(direction) => layout.focus_toward(direction),
            LayoutKey::Move(direction) => {
                if let Some(room) = room {
                    layout.move_toward_in_room(
                        direction,
                        Reflow::new(room, &Content::size_preference),
                    );
                } else {
                    layout.move_toward(direction);
                }
            }
            LayoutKey::Split(axis) => layout.split(axis),
            LayoutKey::Arrange(kind) => layout.arrange(kind),
            LayoutKey::ToggleSplit => layout.toggle_split(),
            LayoutKey::FocusParent => layout.focus_parent(),
            LayoutKey::ToggleFullscreen => layout.toggle_fullscreen(),
            LayoutKey::Close => close_focused(layout, room),
        });
        self.keyboard_to_focused()
    }

    /// Makes `change` to the Layout, then notes that the person has seen every Session whose
    /// Session View came on show by it, as a tab does when the tab beside it closes.
    fn change_layout(&mut self, change: impl FnOnce(&mut Layout<Content>)) {
        let before = self.sessions_on_show();
        change(&mut self.layout);
        let after = self.sessions_on_show();
        for index in after.into_iter().filter(|index| !before.contains(index)) {
            self.views[index].seen();
        }
    }

    /// Returns the position in `views` of each Session whose Session View is on show.
    fn sessions_on_show(&self) -> Vec<usize> {
        let contents = self.layout.contents().into_iter();
        let on_show = contents.filter(|(panel, _)| self.layout.on_show(*panel));
        let sessions = on_show.filter_map(|(_, content)| content.viewing());
        sessions
            .filter_map(|viewing| self.position(&viewing.session))
            .collect()
    }

    /// Returns the task that gives the keyboard to the plain prompt of the focused Panel, if it
    /// is a Session View with one, and takes it from every other widget.
    fn keyboard_to_focused(&self) -> Task<Message> {
        let focused = self.layout.focused();
        focused.map_or_else(Task::none, |panel| operation::focus(Part::Prompt.id(panel)))
    }

    /// Renames the Session on screen to what the person typed into the menu's Rename field, as
    /// `/rename` does, and closes the menu.
    fn renamed(&mut self) -> Task<Message> {
        let Menu::Renaming(name) = self.take_menu() else {
            return Task::none();
        };
        self.command(&format!("/rename {name}"))
    }

    /// Acts on what the person did to the menu itself, in the bar of the Content Panel that
    /// [`Self::menu_panel`] gives, focusing the Rename field once it shows. Does nothing if no
    /// Content Panel is left to have a menu. An Empty Session View has no Session to rename, so
    /// it never shows the Rename field, and a Sessions List never opens the Session menu.
    fn menu_event(&mut self, event: MenuEvent) -> Task<Message> {
        let Some(panel) = self.menu_panel() else {
            return Task::none();
        };
        let renaming = event == MenuEvent::Rename;
        let name = self.on_screen().map(TrackedSession::known_name);
        if renaming && name.is_none() {
            return Task::none();
        }
        let menu = self
            .take_menu()
            .after(event, || name.flatten().unwrap_or_default());
        self.set_menu(menu);
        if renaming {
            operation::focus(Part::Rename.id(panel))
        } else {
            Task::none()
        }
    }

    /// Returns the Session View that had focus last, whose Session is the one on screen.
    /// Returns nothing if that Session View is an Empty Session View.
    fn viewing(&self) -> Option<&Viewing> {
        let panel = self.layout.recent(Content::is_view)?;
        self.layout.content(panel)?.viewing()
    }

    /// Returns the focused Panel, if it is a Content Panel.
    fn focused_content(&self) -> Option<PanelId> {
        let focused = self.layout.focused();
        focused.filter(|panel| self.layout.content(*panel).is_some())
    }

    /// Returns the Content Panel whose menu the person is using: the focused Panel, or with
    /// focus on a Panel with children inside it, the Session View that had focus last. A click
    /// in a Content Panel's bar gives that Panel focus first, so it is the one.
    fn menu_panel(&self) -> Option<PanelId> {
        let recent = || self.layout.recent(Content::is_view);
        self.focused_content().or_else(recent)
    }

    /// Returns which part of the menu is open in the Content Panel that [`Self::menu_panel`]
    /// gives.
    fn open_menu(&self) -> &Menu {
        /// What is open where there is no menu.
        static CLOSED: Menu = Menu::Closed;
        let content = self
            .menu_panel()
            .and_then(|panel| self.layout.content(panel));
        content.map_or(&CLOSED, Content::menu)
    }

    /// Opens `menu` in the Content Panel that [`Self::menu_panel`] gives, in place of what was
    /// open. A Sessions List has no Session menu, so asked to open a part of it, it keeps what
    /// it had.
    fn set_menu(&mut self, menu: Menu) {
        let content = self
            .menu_panel()
            .and_then(|panel| self.layout.content_mut(panel));
        let offered = content.filter(|content| content.is_view() || !menu.needs_view());
        if let Some(content) = offered {
            *content.menu_mut() = menu;
        }
    }

    /// Closes the menu in the Content Panel that [`Self::menu_panel`] gives, returning what was
    /// open.
    fn take_menu(&mut self) -> Menu {
        let open = self.open_menu().clone();
        self.set_menu(Menu::Closed);
        open
    }

    /// Closes the menu of every Content Panel.
    fn close_menus(&mut self) {
        let contents = self.layout.contents().into_iter();
        let panels: Vec<PanelId> = contents.map(|(panel, _)| panel).collect();
        for panel in panels {
            if let Some(content) = self.layout.content_mut(panel) {
                *content.menu_mut() = Menu::Closed;
            }
        }
    }

    /// Changes the focused Content Panel to show `panel_type`, in place, and closes its menu.
    /// The Panel keeps its place in the Layout, its share of the room and focus, and the
    /// returned task gives the keyboard to its prompt if it has one now. Choosing the Panel
    /// Type it has already changes nothing else.
    ///
    /// A Session View that becomes a Sessions List lets go of its Session as closing it would,
    /// and the Session stays open and listed. An Empty Session View loses its Draft. A Sessions
    /// List becomes an Empty Session View like the one `/new` opens.
    fn change_panel_type(&mut self, panel_type: PanelType) -> Task<Message> {
        let Some(panel) = self.focused_content() else {
            return Task::none();
        };
        self.set_menu(Menu::Closed);
        let shown = self.layout.content(panel).map(Content::panel_type);
        if shown == Some(panel_type) {
            return Task::none();
        }
        let content = match panel_type {
            PanelType::SessionsList => Content::sessions_list(),
            PanelType::SessionView => self.unstarted_content(Place::Worktree),
            PanelType::CodingDemo => Content::coding_demo(),
            PanelType::BuildInfo => Content::build_info(),
            PanelType::MenuBar => Content::menu_bar(),
        };
        if let Some(shown) = self.layout.content_mut(panel) {
            *shown = content;
        }
        self.keyboard_to_focused()
    }

    /// Returns what the focused `CodingDemo` keeps, or nothing if the focused Panel is not one.
    fn demo(&self) -> Option<&Demo> {
        let panel = self.focused_content()?;
        self.layout.content(panel)?.demo()
    }

    /// Does `act` to what the focused `CodingDemo` keeps, or nothing if the focused Panel is not
    /// one, returning the task that has nothing more for iced to do.
    fn demo_do(&mut self, act: impl FnOnce(&mut Demo)) -> Task<Message> {
        let demo = (self.focused_content())
            .and_then(|panel| self.layout.content_mut(panel))
            .and_then(Content::demo_mut);
        if let Some(demo) = demo {
            act(demo);
        }
        Task::none()
    }

    /// Loads the file at the path typed in the focused `CodingDemo`, putting its lines, or why
    /// there are none, under the path box.
    fn open_in_demo(&mut self) -> Task<Message> {
        let loaded = self.demo_file();
        self.demo_do(|demo| demo.shown = loaded)
    }

    /// Returns what the focused `CodingDemo` shows after loading the path typed in it: the lines
    /// of that file of the Workspace of the Session on screen, or why there are none to show.
    fn demo_file(&self) -> Shown {
        let Some(demo) = self.demo() else {
            return Shown::Nothing;
        };
        let Some(view) = self.on_screen() else {
            return Shown::Failed("no Session is on screen to take a Workspace from".to_owned());
        };
        match self.sessions.workspace_path(view.id()) {
            Some(workspace) => read_code(&workspace, &demo.path),
            None => Shown::Failed("the Session on screen has no Workspace".to_owned()),
        }
    }

    /// Opens the link at `uri` in the person's browser if it is a web address, telling them in
    /// the transcript if that failed. Any other link, such as a path in the Workspace, does
    /// nothing, since the window has nowhere to show it yet.
    fn open_link(&mut self, uri: &str) -> Task<Message> {
        let failure = open_web_link(uri, |uri: &str| opener::open_browser(uri));
        failure.map_or_else(Task::none, |failure| self.notice(failure))
    }

    /// Acts on a request to show another Session, to start a new one, or to act on the one on
    /// screen from the Session menu. Choosing something from a menu, or another Session from a
    /// Sessions List, closes every menu. Nothing else does, so that passing time and keys
    /// pressed elsewhere leave them open.
    fn switch(&mut self, message: Message) -> Task<Message> {
        let chosen = matches!(
            message,
            Message::Show(_)
                | Message::NewSession
                | Message::NewMainSession
                | Message::NewScratchSession
                | Message::Archive
                | Message::SwitchConnection(_)
                | Message::CopyWorktreePath(_)
        );
        if chosen {
            self.close_menus();
        }
        match message {
            Message::Show(id) => self.show_id(&id),
            Message::NewSession => self.general_command("/new"),
            Message::NewMainSession => self.general_command("/new-main"),
            Message::NewScratchSession => self.general_command("/scratch"),
            Message::Archive => self.command("/archive"),
            Message::SwitchConnection(name) => self.command(&format!("/connection {name}")),
            Message::CopyWorktreePath(path) => clipboard::write(path),
            Message::LongestWaiting => self.show_longest_waiting(),
            _ => Task::none(),
        }
    }

    /// Draws the window: every Content Panel of the Layout, in the room the Layout gives it,
    /// and the tab bar of every Tab Panel across its top.
    ///
    /// iced keeps what each widget remembers, such as how far the transcript is scrolled, by the
    /// widget's place and kind in the tree this returns. A widget that moves, or whose parent
    /// becomes another kind of widget, starts over with nothing remembered. So whatever comes
    /// and goes in a Content Panel takes a place of its own that is always there, empty while it
    /// is not shown, and never wraps or shifts what is around it. The Content Panels themselves
    /// do move, and tab bars come and go with Tab Panels, so [`Tiles`] tells each apart by the
    /// Panel it belongs to instead.
    ///
    /// A Layout with no Panel left draws one line that says how to start a Session.
    pub fn view(&self) -> Element<'_, Message> {
        if self.layout.root().is_none() {
            return container(text(EMPTY)).center(Fill).into();
        }
        let build_session = rel::running_harness::build_info(crate::HARNESS)
            .session_id
            .as_deref()
            .and_then(|id| self.build_info_session_link(id));
        let panels = self.layout.contents().into_iter().map(|(panel, content)| {
            let menu_bar = matches!(&content, Content::MenuBar(_));
            let drawn = match content {
                Content::SessionsList(listed) => sessions_list::view(self.listing(), listed, panel),
                Content::SessionView(viewing) => self.session_view(panel, viewing),
                Content::EmptySessionView(unstarted) => self.empty_session_view(panel, unstarted),
                Content::CodingDemo(demo) => coding_demo::view(demo),
                Content::BuildInfo(panel) => build_info::view(panel, build_session.as_ref()),
                Content::MenuBar(_) => menu_bar::view(),
            };
            let drawn: Element<'_, Message> = if menu_bar {
                drawn
            } else {
                container(drawn)
                    .style(crate::theme::content_panel)
                    .padding(PANEL_PADDING)
                    .width(Fill)
                    .height(Fill)
                    .clip(true)
                    .into()
            };
            let within = drawn.map(move |message| Message::In(panel, Box::new(message)));
            let focusing = mouse_area(within).on_press(Message::FocusClose(panel));
            (panel, focusing.into())
        });
        let bars = self.layout.tab_panels().into_iter();
        let bars = bars.map(|panel| (panel, self.tab_bar(panel)));
        let tiles = Tiles::new(panels.chain(bars), |area| self.placed(area))
            .outlined(|area| self.outline(area))
            .resizable(
                |area, at| self.layout.border_at(room(area), at),
                |border, to| Message::Resize { border, to },
            )
            .on_release(|| Message::Resized);
        container(tiles).padding(SPACING).into()
    }

    /// Returns where each Content Panel on show goes when the Layout fills `area`, and where
    /// the tab bar of each Tab Panel on show goes, told apart by its Tab Panel. The window
    /// remembers `area`, so that a copied Layout report can place the Panels as it drew them.
    fn placed(&self, area: Rect) -> Vec<Placed> {
        self.last_area.set(Some(area));
        let mut placed = self.layout.place(room(area));
        placed.extend(self.layout.tab_bars(room(area)));
        placed
    }

    /// Returns the rectangle the outline of the focused Panel is drawn along when the Layout
    /// fills `area`, whatever the Panel's level in the Layout. It lies outside the Panel, in
    /// the room that separates Panels and surrounds the Layout, so it takes none from a Panel.
    fn outline(&self, area: Rect) -> Option<Rect> {
        let focused = self.layout.focused_rect(room(area))?;
        Some(focused.inflate(OUTSET, OUTSET))
    }

    /// Draws the tab bar of the Tab Panel `panel`, as [`Self::tabs`] describes it.
    fn tab_bar(&self, panel: PanelId) -> Element<'static, Message> {
        tab_bar::view(self.tabs(panel))
    }

    /// Returns the tabs of the Tab Panel `panel`, one for each child, each named after the
    /// Content Panel in the child that had focus last and marked if a Session in the child
    /// waits for an answer.
    fn tabs(&self, panel: PanelId) -> Vec<tab_bar::Tab> {
        let tabs = self.layout.tabs(panel).into_iter().map(|tab| tab_bar::Tab {
            recent: tab.recent,
            name: self.panel_name(tab.recent),
            others: tab.contents.len().saturating_sub(1),
            waiting: tab
                .contents
                .iter()
                .any(|panel| self.waits_for_answer(*panel)),
            shown: tab.shown,
        });
        tabs.collect()
    }

    /// Returns the link a Build Info panel shows for the Session with id `id`, if this window has
    /// it open. The name is the one the Sessions List shows.
    fn build_info_session_link(&self, id: &str) -> Option<build_info::SessionLink> {
        let index = self.position(id)?;
        Some(build_info::SessionLink {
            id: id.to_owned(),
            name: self.views[index].listed_name(),
        })
    }

    /// Returns what the Content Panel `panel` is called on a tab: a Session View's Session
    /// Name as the Sessions List shows it, or the name of its Panel Type for any other.
    fn panel_name(&self, panel: PanelId) -> String {
        match self.layout.content(panel) {
            Some(Content::SessionView(viewing)) => self.position(&viewing.session).map_or_else(
                || rel::session::listed_name(None),
                |index| self.views[index].listed_name(),
            ),
            Some(Content::EmptySessionView(_)) => NEW_SESSION_TAB.to_owned(),
            Some(Content::CodingDemo(_)) => DEMO_TAB.to_owned(),
            Some(Content::BuildInfo(_)) => BUILD_INFO_TAB.to_owned(),
            Some(Content::MenuBar(_)) => MENU_BAR_TAB.to_owned(),
            _ => SESSIONS_TAB.to_owned(),
        }
    }

    /// Returns whether the Content Panel `panel` is a Session View whose Session waits for the
    /// person to answer a question.
    fn waits_for_answer(&self, panel: PanelId) -> bool {
        let viewing = self.layout.content(panel).and_then(Content::viewing);
        let index = viewing.and_then(|viewing| self.position(&viewing.session));
        index.is_some_and(|index| self.views[index].activity() == sessions_list::Activity::Blocked)
    }

    /// Returns what every Sessions List shows: every Session in queue order, with the one on
    /// screen marked, if there is one. With an Empty Session View the Session View that had
    /// focus last, no Session is marked.
    fn listing(&self) -> sessions_list::Listing {
        let now = SystemTime::now();
        let queue = self.queue();
        let rows: Vec<_> = queue
            .iter()
            .map(|index| self.views[*index].row(now))
            .collect();
        let shown = self.shown();
        let on_screen = queue.iter().position(|index| Some(*index) == shown);
        sessions_list::Listing { rows, on_screen }
    }

    /// Draws the Session View `viewing`, which is the Content Panel `panel`: its bar with the
    /// Panel Type dropdown, the Session menu, the Interrupt and Rebuild buttons, and a labeled
    /// Connection dropdown at the right; its transcript with any questions for the person; what
    /// the Running Harness is doing on its way out; and the prompt with its Send button. A pill
    /// floats over the bottom of the transcript while a question waits out of view. An open menu
    /// hangs from the bar over the transcript, and a click on the transcript outside it closes
    /// it.
    fn session_view<'a>(&'a self, panel: PanelId, viewing: &'a Viewing) -> Element<'a, Message> {
        let Some(view) = self.views.iter().find(|view| view.id() == viewing.session) else {
            return space().into();
        };
        let handlers = Handlers {
            answer: Message::Answer,
            try_it: || Message::RebuildWorktree,
            open: Message::OpenLink,
            copy: Message::Copy,
            toggle_tool: Message::ToggleTool,
            questions: Controls {
                choose: |question, row| Message::Choose { question, row },
                write: |question, words| Message::Write { question, words },
                send: Message::SendAnswers,
                decline: Message::Decline,
            },
        };
        let transcript = scrollable(view.transcript.view(&handlers))
            .style(crate::theme::scrollbar)
            .spacing(SPACING)
            .id(Part::Transcript.id(panel))
            .on_scroll(|viewport| Message::Scrolled {
                at_end: at_end(&viewport),
            })
            .height(Fill)
            .width(Fill);
        let open = viewing.menu != Menu::Closed;
        let connections = view.connections();
        let current = connections.map(Connections::current);
        let worktree = self
            .sessions
            .worktree_path(&viewing.session)
            .map(|path| path.to_string_lossy().into_owned());
        let has_worktree = worktree.is_some();
        let offer = menu::Offer {
            archivable: !view.state().in_turn(),
            renamable: true,
            connections: connections.map_or_default(Connections::names),
            current,
            worktree,
            rename: Part::Rename.id(panel),
        };
        let transcript = stack![
            transcript,
            waiting_pill(view).unwrap_or_else(|| space().into()),
            click_outside(open),
            opaque(menu::dropdown(&viewing.menu, &offer)),
        ];
        let prompt = PromptRow {
            prompt: &view.prompt,
            panel,
            placeholder: "Say something, or type a / command",
            retry: Some(!view.state().in_turn() && view.last_prompt().is_some()),
        };
        let actions = self.bar_actions(Some(view), has_worktree);
        column![
            menu::session_bar(&viewing.menu, current, &actions),
            transcript,
            self.prompt_row(prompt)
        ]
        .spacing(SPACING)
        .width(Fill)
        .into()
    }

    /// Draws what goes under the transcript of a Session View: what the Running Harness is doing
    /// on its way out, the Human Commands and Skills that fit a name typed after `/` in nvim,
    /// and the prompt with its Send button, arranged by the width the Session View has, as
    /// [`Self::arranged`] says.
    ///
    /// Every Session View draws this in the same place, so that an Empty Session View's prompt
    /// keeps the keyboard as it gets its Session. The suggestions keep a slot of their own that
    /// is empty while none fit, so that the prompt stays in the same place in the tree as they
    /// come and go, and keeps its keyboard and nvim's measured width (ADR-0014).
    fn prompt_row<'a>(&'a self, prompt: PromptRow<'a>) -> Element<'a, Message> {
        let progress: Element<'_, Message> = progress(self.harness.phase())
            .map_or_else(|| space().into(), |words| text(words).into());
        let suggestions: Element<'_, Message> = prompt.prompt.suggestions_view().map_or_else(
            || space().into(),
            |list| {
                container(list)
                    .padding(Padding::ZERO.bottom(SPACING))
                    .into()
            },
        );
        let arranged = responsive(move |size| Self::arranged(&prompt, size.width)).height(Shrink);
        column![progress, column![suggestions, arranged]]
            .spacing(SPACING)
            .into()
    }

    /// Draws `prompt` with its Send and Retry buttons in `width` logical pixels: the buttons
    /// beside the prompt if that leaves the prompt [`MIN_PROMPT_WIDTH`], and otherwise on a row
    /// of their own under it, with the prompt as wide as the Session View.
    ///
    /// Both arrangements put the prompt in the same place in the tree, the first child of a row
    /// that is the first child of a column, with the buttons or an empty space around it. So the
    /// prompt keeps its keyboard, its cursor and nvim's measured width as a Session View grows
    /// and shrinks across the line (ADR-0014).
    fn arranged<'a>(prompt: &PromptRow<'a>, width: f32) -> Element<'a, Message> {
        let field = prompt
            .prompt
            .view(Part::Prompt.id(prompt.panel), prompt.placeholder);
        let send = button(SEND).on_press(Message::Submit);
        let buttons: Element<'_, Message> = match prompt.retry {
            Some(available) => row![
                send,
                button(RETRY).on_press_maybe(available.then_some(Message::Retry))
            ]
            .spacing(SPACING)
            .into(),
            None => send.into(),
        };
        let (beside, below, gaps) = if buttons_fit(width, prompt.retry) {
            (buttons, space().into(), (SPACING, 0.0))
        } else {
            (space().into(), buttons, (0.0, SPACING))
        };
        column![row![field, beside].spacing(gaps.0), below]
            .spacing(gaps.1)
            .into()
    }

    /// Returns whether the Interrupt and Rebuild buttons in a Session View's bar act. Interrupt
    /// and Rebuild act on `session`, the Session the Session View shows, which an Empty Session
    /// View has none of yet, so it cannot be rebuilt and has only a drain to interrupt. The
    /// worktree Rebuild also needs the Session to have a worktree, which `has_worktree` says.
    fn bar_actions(&self, session: Option<&TrackedSession>, has_worktree: bool) -> menu::Actions {
        let draining = self.harness.phase().is_draining();
        let rebuildable = session.is_some_and(TrackedSession::rebuildable) && !draining;
        let rebuild = match (rebuildable, has_worktree) {
            (true, true) => menu::RebuildButtons::Both,
            (true, false) => menu::RebuildButtons::Main,
            (false, _) => menu::RebuildButtons::None,
        };
        menu::Actions {
            interruptible: session.is_some_and(|view| view.state().in_turn()) || draining,
            rebuild,
            scratch: session.is_some_and(TrackedSession::scratch),
        }
    }

    /// Returns the window's title, which gives the Session Name of the Session on screen, or
    /// names no Session if none is on screen.
    pub fn title(&self) -> String {
        let name = self.on_screen().and_then(TrackedSession::known_name);
        window_title(name.as_deref())
    }

    /// Returns where every open Session's reports come from, and those of every nvim the person
    /// types into, with the keys, requests to close and passing time that the window acts on.
    /// The keys no widget kept go where [`Self::key_route`] says.
    ///
    /// The window hears a request to close only if iced is told not to exit on one itself.
    pub fn subscription(&self) -> Subscription<Message> {
        let reports = self.views.iter().map(TrackedSession::subscription);
        let unstarted = self.layout.contents().into_iter();
        let unstarted = unstarted.filter_map(|(_, content)| content.unstarted());
        let unstarted = unstarted.map(|unstarted| unstarted.prompt.subscription());
        let keys = match self.key_route() {
            KeyRoute::List => keyboard::listen().filter_map(|event| in_list(&event)),
            KeyRoute::Nvim => keyboard::listen().filter_map(pressed),
            KeyRoute::Window => keyboard::listen().filter_map(|event| shortcut(&event)),
        };
        let window = [
            keys,
            window::close_requests().map(|_| Message::CloseRequested),
            window::resize_events().map(|(_, size)| Message::WindowResized(size)),
            time::every(TICK).map(|_| Message::Tick),
        ];
        Subscription::batch(reports.chain(unstarted).chain(window))
    }

    /// Returns where the keys that no widget kept go, which the focused Panel decides. A focused
    /// Sessions List takes the keys that move its cursor. Otherwise, while the person types into
    /// nvim in the Session View that had focus last, every key goes to nvim. Either way, while
    /// the focused Content Panel's menu is open only the window's own keys reach the window, so
    /// that the Rename field takes the rest. No key meant for a focused Sessions List reaches
    /// nvim, whatever the Session on screen types into.
    fn key_route(&self) -> KeyRoute {
        let menu_open = *self.open_menu() != Menu::Closed;
        let prompt = self.recent_prompt();
        let typing_into_nvim = prompt.is_some_and(|prompt| prompt.vim_key().is_some());
        match (menu_open, self.focused_list().is_some(), typing_into_nvim) {
            (true, _, _) | (false, false, false) => KeyRoute::Window,
            (false, true, _) => KeyRoute::List,
            (false, false, true) => KeyRoute::Nvim,
        }
    }

    /// Returns the position in `views` of the Session on screen: the one in the Session View
    /// that had focus last. Returns nothing if the Layout has no Session View.
    fn shown(&self) -> Option<usize> {
        self.position(&self.viewing()?.session)
    }

    /// Returns the Session on screen, if the Layout has a Session View.
    fn on_screen(&self) -> Option<&TrackedSession> {
        self.shown().map(|shown| &self.views[shown])
    }

    /// Does `act` to the Session on screen, or nothing if the Layout has no Session View,
    /// returning the task that has nothing more for iced to do.
    fn on_screen_do(&mut self, act: impl FnOnce(&mut TrackedSession)) -> Task<Message> {
        if let Some(shown) = self.shown() {
            act(&mut self.views[shown]);
        }
        Task::none()
    }

    /// Returns the position in `views` of the Session that stands for the whole window when
    /// what the person asked is not about one Session, such as to quit: the Session on screen,
    /// or with none on screen, any Open Session. Returns nothing if no Session is open.
    fn acting(&self) -> Option<usize> {
        let open = || self.views.iter().position(TrackedSession::has_agent);
        self.shown().or_else(open)
    }

    /// Returns the position in `views` of the Session a Rebuild under way belongs to: the
    /// Session on screen, or with none on screen, the Session the Rebuild was asked in.
    fn rebuilding(&self) -> Option<usize> {
        let asked_in = || self.position(self.rebuild_asked_in.as_deref()?);
        self.shown().or_else(asked_in)
    }

    /// Returns the Session View of the Session with id `id`, if the Layout has one.
    fn panel_of(&self, id: &str) -> Option<PanelId> {
        self.layout.recent(|content| content.shows(id))
    }

    /// Gives focus to the Session View of the Session at position `index`, as choosing a Session
    /// does wherever the person chooses it. If the Session has no Session View, the Session View
    /// that had focus last shows it if that is an Empty Session View. Otherwise a Session View
    /// of it opens beside that one, or with no Session View left, beside the focused Panel.
    ///
    /// Choosing a Session from the list in an Empty Session View gives that view focus first,
    /// so the view it was chosen in is the one that shows it.
    fn put_on_screen(&mut self, index: usize) {
        let id = self.views[index].id().to_owned();
        if let Some(panel) = self.panel_of(&id) {
            self.layout.focus(panel);
        } else if let Some(panel) = self.recent_unstarted() {
            self.attach_view(panel, id);
        } else {
            let beside = self.layout.recent(Content::is_view);
            self.open_content(Content::view_of(id), beside);
        }
    }

    /// Quits as `/quit` does: at once if no Turn is running, or once every running Turn reaches
    /// the end of its Step. Asking again while waiting quits at once.
    ///
    /// During a Rebuild, a close backs out of the Rebuild, which stops the build, and then quits
    /// as above, so closing twice quits at once. That choice is made here alone, so a close can
    /// be made to mean something else during a Rebuild by changing only this.
    fn close(&mut self) -> Task<Message> {
        let backed_out = if self.harness.phase().is_rebuilding() {
            self.interrupt()
        } else {
            Task::none()
        };
        Task::batch([backed_out, self.general_command("/quit")])
    }

    /// Gives the Human Command `line`, which is about one Session, as if the person had typed
    /// it into the Session View that had focus last, without touching what they have typed.
    /// Does nothing if the Layout has no Session View.
    fn command(&mut self, line: &str) -> Task<Message> {
        if let Some(panel) = self.recent_unstarted() {
            return self.unstarted_command(panel, line);
        }
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let outcome = self.drive(shown, Happened::Entered(line));
        self.carry_out(shown, outcome)
    }

    /// Gives the Human Command `line`, which is about the window as a whole: to quit, or to
    /// start a Session. The Running Harness acts on it in the Session that [`Self::acting`]
    /// gives, so it still waits for running Turns with no Session View left. With no Session
    /// open, nothing is running that the Running Harness would wait for, and the window
    /// carries the command out itself.
    fn general_command(&mut self, line: &str) -> Task<Message> {
        let Some(acting) = self.acting() else {
            return match parse_command(line) {
                Command::Quit => self.close_now(),
                command => self.human_command(&command),
            };
        };
        let outcome = self.drive(acting, Happened::Entered(line));
        self.carry_out(acting, outcome)
    }

    /// Acts on the person's request to interrupt. It cancels the Turn running in the Session on
    /// screen, backs out of a quit or Rebuild that is waiting, and otherwise quits, unless other
    /// Sessions are working. With no Session View left, it only backs out of a quit or Rebuild.
    fn interrupt(&mut self) -> Task<Message> {
        let session = if self.harness.phase().is_draining() {
            self.acting()
        } else {
            self.shown()
        };
        let Some(session) = session else {
            return Task::none();
        };
        let outcome = self.drive(session, Happened::Interrupted);
        self.carry_out(session, outcome)
    }

    /// Acts on what the person typed in the Session View that had focus last, which stays in the
    /// prompt only if it was refused. Nvim hands its text back as [`Message::Vim`] instead, once
    /// every key typed before has taken effect. Does nothing if the Layout has no Session View.
    fn submit(&mut self) -> Task<Message> {
        if let Some(panel) = self.recent_unstarted() {
            return self.submit_unstarted(panel);
        }
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        match self.views[shown].take_prompt() {
            Some(typed) => self.enter(shown, typed),
            None => Task::none(),
        }
    }

    /// Sends the last prompt of the Session on screen again, for a Turn that ended without doing
    /// what the person wanted. Unlike [`Self::enter`], a refusal leaves the prompt alone, because
    /// the text is already in the transcript.
    fn retry(&mut self) -> Task<Message> {
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let Some(last) = self.views[shown].last_prompt().map(str::to_owned) else {
            return Task::none();
        };
        let outcome = self.drive(shown, Happened::Entered(last.trim()));
        self.carry_out(shown, outcome)
    }

    /// Acts on `typed`, which the prompt of the Session at position `index` has already given up,
    /// putting it back if it was refused.
    fn enter(&mut self, index: usize, typed: text_editor::Content) -> Task<Message> {
        let line = typed.text();
        let outcome = self.drive(index, Happened::Entered(line.trim()));
        if matches!(outcome, Some(Outcome::Refused(_))) {
            self.views[index].restore_prompt(typed);
        }
        self.carry_out(index, outcome)
    }

    /// Acts on a key pressed while the person types into nvim. The window's shortcuts and the
    /// Layout keys still work, and Control-C interrupts, because Escape belongs to nvim. None of
    /// those keys goes on to nvim.
    fn key(&mut self, event: &keyboard::Event) -> Task<Message> {
        if let Some(message) = kept_from_nvim(event) {
            return self.update(message);
        }
        let typing = self.recent_prompt_mut().map(|prompt| prompt.key(event));
        match typing {
            Some(KeyOutcome::Paste) => clipboard::read().map(Message::Pasted),
            _ => Task::none(),
        }
    }

    /// Acts on what the nvim of the prompt with key `key` reported, in the Session or the Empty
    /// Session View the prompt belongs to. A report from an nvim no prompt has any more is
    /// ignored.
    fn vim(&mut self, key: u64, event: VimEvent) -> Task<Message> {
        let ours = |prompt: &Input| prompt.vim_key() == Some(key);
        if let Some(index) = self.views.iter().position(|view| ours(&view.prompt)) {
            return self.session_vim(index, event);
        }
        let unstarted = self
            .layout
            .recent(|content| content.unstarted().is_some_and(|view| ours(&view.prompt)));
        unstarted.map_or_else(Task::none, |panel| self.unstarted_vim(panel, event))
    }

    /// Acts on what the nvim of the Session at position `index` reported. A line it submitted
    /// is entered like one sent from the plain prompt, and the person may have switched away
    /// while nvim answered, so that Session comes back on screen to take it.
    fn session_vim(&mut self, index: usize, event: VimEvent) -> Task<Message> {
        if !self.views[index].vim_reported(&event) {
            return Task::none();
        }
        let VimEvent::Submitted(line) = event else {
            return Task::none();
        };
        let shown = self.show(index);
        let entered = self.enter(index, text_editor::Content::with_text(&line));
        Task::batch([shown, entered])
    }

    /// Shows what core reported about the Session with id `id`, and acts on it. Reports from a
    /// Session the window no longer has are ignored.
    fn report(&mut self, id: &str, report: &SessionReport) -> Task<Message> {
        let Some(index) = self.position(id) else {
            return Task::none();
        };
        let showing = self.showing(id);
        let changed = self.views[index].observe(report, showing);
        let follow = if changed {
            self.follow(index)
        } else {
            Task::none()
        };
        let outcome = self.drive(index, Happened::Reported(report));
        Task::batch([follow, self.carry_out(index, outcome)])
    }

    /// Returns whether the Session with id `id` is on screen.
    fn showing(&self, id: &str) -> bool {
        self.panel_of(id)
            .is_some_and(|panel| self.layout.on_show(panel))
    }

    /// Has the Running Harness act on what `happened` in the Session at position `index`, with
    /// every other Session open beside it. Does nothing to a Session with no agent yet.
    fn drive<'a>(&mut self, index: usize, happened: Happened<'a>) -> Option<Outcome<'a>> {
        let (before, rest) = self.views.split_at_mut(index);
        let (view, after) = rest.split_first_mut()?;
        let harness = &mut self.harness;
        let mut others = Views(before, after);
        let outcome = view.control(|focus| happened.act(harness.in_session(focus, &mut others)));
        outcome.flatten()
    }

    /// Does what the Running Harness asked of the window after acting on the Session at position
    /// `index`.
    fn carry_out(&mut self, index: usize, outcome: Option<Outcome<'_>>) -> Task<Message> {
        match outcome {
            Some(Outcome::TurnStarted(text)) => {
                self.views[index].turn_started(&text);
                self.follow(index)
            }
            Some(Outcome::Queued) => {
                self.views[index].notice(QUEUED.to_owned());
                self.follow(index)
            }
            Some(Outcome::Withdrawn(text)) => {
                self.views[index].give_back(&text);
                self.views[index].notice(WITHDRAWN.to_owned());
                self.follow(index)
            }
            Some(Outcome::Refused(refusal)) => self.notice(refusal_text(&refusal)),
            Some(Outcome::Command(command)) => self.human_command(&command),
            Some(Outcome::Archive) => {
                let id = self.views[index].id().to_owned();
                self.archive_by_id(&id)
            }
            Some(Outcome::StartBuild(checkout)) => self.start_build(checkout, index),
            outcome => self.wind_down(outcome),
        }
    }

    /// Does what the Running Harness asked of the window that is about no one Session: to stop
    /// the build of a Rebuild, or to close.
    fn wind_down(&mut self, outcome: Option<Outcome<'_>>) -> Task<Message> {
        match outcome {
            Some(Outcome::CancelBuild) => {
                self.cancel_build();
                Task::none()
            }
            Some(Outcome::Exit(exit)) => self.exit(&exit),
            _ => Task::none(),
        }
    }

    /// Carries out a Human Command that is about how the window keeps its Sessions.
    fn human_command(&mut self, command: &Command<'_>) -> Task<Message> {
        match *command {
            Command::New => self.open_unstarted(Place::Worktree),
            Command::NewMain => self.open_unstarted(Place::MainCheckout),
            Command::Scratch => self.open_scratch(),
            Command::Archive { force } => self.archive(force),
            Command::Rename(name) => {
                self.rename(name);
                Task::none()
            }
            Command::Connection(Some(name)) => {
                self.on_screen_do(|view| view.switch_connection(name))
            }
            Command::Connection(None) => {
                self.set_menu(Menu::Connections);
                Task::none()
            }
            // Only /vim is left.
            _ => self.on_screen_do(TrackedSession::toggle_vim),
        }
    }

    /// Carries on every Turn an earlier run left parked. A Session that cannot open stays parked
    /// and says so.
    fn continue_parked(&mut self) {
        for index in 0..self.views.len() {
            if self.views[index].state() != SessionState::Parked {
                continue;
            }
            match self.ensure_agent(index, None) {
                Ok(()) => self.views[index].continue_parked(),
                Err(error) => {
                    let _ = self.notice(format!("could not carry on a Session: {error}"));
                }
            }
        }
    }

    /// Returns the position in `views` of the Session with id `id`.
    fn position(&self, id: &str) -> Option<usize> {
        self.views.iter().position(|view| view.id() == id)
    }

    /// Returns the position in `views` of each Session, in the order the Sessions List lists them.
    fn queue(&self) -> Vec<usize> {
        let mut queue: Vec<usize> = (0..self.views.len()).collect();
        queue.sort_by_key(|index| self.views[*index].queue_position());
        queue
    }

    /// Shows the Session that has waited longest for the person, besides the one on screen,
    /// which they have already got to.
    fn show_longest_waiting(&mut self) -> Task<Message> {
        let shown = self.shown();
        let next = self
            .queue()
            .into_iter()
            .find(|index| Some(*index) != shown && self.views[*index].state().is_waiting());
        next.map_or_else(Task::none, |index| self.show(index))
    }

    /// Shows the Session with id `id`, if the window has it.
    fn show_id(&mut self, id: &str) -> Task<Message> {
        self.position(id)
            .map_or_else(Task::none, |index| self.show(index))
    }

    /// Puts the Session at position `index` on screen, starting its agent if it has none yet,
    /// with its newest output in view. If that fails, the Layout stays as it is and the person
    /// is told why.
    ///
    /// A Session shown in the Empty Session View that had focus last takes that view's prompt
    /// if it gets its agent now, since it has no prompt of its own yet. A Session that already
    /// has one keeps it, and the view's prompt is dropped, nvim and all.
    fn show(&mut self, index: usize) -> Task<Message> {
        let id = self.views[index].id();
        let into = self
            .panel_of(id)
            .is_none()
            .then(|| self.recent_unstarted())
            .flatten();
        match self.ensure_agent(index, into) {
            Ok(()) => {
                self.put_on_screen(index);
                self.views[index].viewed();
                self.follow(index)
            }
            Err(error) => self.notice(format!("could not open the Session: {error}")),
        }
    }

    /// Starts an agent for the Session at position `index`, unless it already has one. A
    /// Scratch Session resumes as one, so that its log is found where Scratch Sessions are
    /// stored. A Session that gets its agent now types into the prompt of the Empty Session
    /// View `from`, if given, which then has none.
    fn ensure_agent(&mut self, index: usize, from: Option<PanelId>) -> Result<()> {
        if !self.views[index].has_agent() {
            let start = Start::resume(self.views[index].id(), self.views[index].scratch());
            let opened = self.sessions.open(start, None)?;
            let prompt = from.and_then(|panel| self.take_unstarted_prompt(panel));
            self.views[index].attach(opened, prompt);
        }
        Ok(())
    }

    /// Starts a Scratch Session and puts it on screen, leaving the others running.
    fn open_scratch(&mut self) -> Task<Message> {
        match self.sessions.open_scratch() {
            Ok(opened) => {
                let session = TrackedSession::opened(opened, None);
                let index = self.views.len();
                self.views.push(session);
                self.put_on_screen(index);
                Task::none()
            }
            Err(error) => self.notice(format!("could not start a Scratch Session: {error}")),
        }
    }

    /// Makes `name` the Session Name of the Session on screen, or with `None` goes back to its
    /// first prompt. If the name cannot be stored, nothing changes and the person is told why.
    fn rename(&mut self, name: Option<&str>) {
        let Some(shown) = self.shown() else {
            return;
        };
        let view = &mut self.views[shown];
        match self.sessions.rename(view.id(), name) {
            Ok(()) => view.rename(name),
            Err(error) => view.notice(format!("not renamed: {error}")),
        }
    }

    /// Puts the Session on screen away and closes its Session View, unless `force` is false and
    /// that would lose work. Nothing takes the place of the Session View, even if it was the
    /// last. A Session with a Turn running is never put away. Does nothing unless the Session
    /// View has focus, so that a stray key cannot put away a Session the person is not working
    /// in.
    fn archive(&mut self, force: bool) -> Task<Message> {
        let Some(view) = self.on_screen().filter(|_| self.view_has_focus()) else {
            return Task::none();
        };
        if view.state().in_turn() {
            return self.notice(refusal_text(&Refusal::Busy));
        }
        let id = view.id().to_owned();
        let allowed = if force {
            Ok(())
        } else {
            self.sessions.check_archive(&id)
        };
        if let Err(error) = allowed {
            return self.notice(format!("not archived: {error}"));
        }
        self.put_away(&id)
    }

    /// Puts the Session with id `id` away, wherever it is shown, unless that would lose work. The
    /// Session View showing it, if any, closes.
    fn archive_by_id(&mut self, id: &str) -> Task<Message> {
        if self.position(id).is_none() {
            return Task::none();
        }
        if let Err(error) = self.sessions.check_archive(id) {
            return self.notice(format!("not archived: {error}"));
        }
        self.put_away(id)
    }

    /// Starts putting the Session with id `id` away and takes it off the window at once, so that
    /// the slow part, deleting its worktree, runs without holding up the screen. Returns the task
    /// that reports the outcome, which puts the Session back if it failed.
    fn put_away(&mut self, id: &str) -> Task<Message> {
        let id = id.to_owned();
        let task = self.sessions.archive_in_background(id.clone());
        if let Some(panel) = self.panel_of(&id) {
            let room = self.last_area.get().map(room);
            self.change_layout(|layout| close_panel_in(layout, panel, room));
        }
        if let Some(index) = self.position(&id) {
            self.archiving.push(self.views.remove(index));
        }
        Task::batch([self.keyboard_to_focused(), task])
    }

    /// Acts on the end of putting the Session with id `id` away: forgets it, or if that failed,
    /// lists it again and says why.
    fn archived(&mut self, id: &str, outcome: Result<(), String>) {
        let Some(index) = self.archiving.iter().position(|view| view.id() == id) else {
            return;
        };
        let view = self.archiving.remove(index);
        if let Err(error) = outcome {
            self.views.push(view);
            if self.shown().is_none() && self.recent_unstarted().is_none() {
                self.put_on_screen(self.views.len() - 1);
            }
            let _ = self.notice(format!("not archived: {error}"));
        }
    }

    /// Returns whether the focused Panel is a Session View.
    fn view_has_focus(&self) -> bool {
        let focused = self.layout.focused();
        let content = focused.and_then(|panel| self.layout.content(panel));
        content.is_some_and(Content::is_view)
    }

    /// Brings the newest output of the Session on screen into view and follows it again,
    /// returning the task that scrolls there.
    fn jump_to_end(&mut self) -> Task<Message> {
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        self.views[shown].scrolled(true);
        self.follow(shown)
    }

    /// Returns the task that brings the newest output of the Session at position `index` into
    /// view, if a Session View shows it and follows its newest output.
    fn follow(&self, index: usize) -> Task<Message> {
        let view = &self.views[index];
        match self.panel_of(view.id()) {
            Some(panel) if view.following() => operation::snap_to_end(Part::Transcript.id(panel)),
            _ => Task::none(),
        }
    }

    /// Closes the window, leaving what to relaunch into if the Running Harness stopped for a
    /// Rebuild: the Session on screen, or with no Session View left, the Session the Rebuild
    /// was asked in. The Layout is saved first, so the relaunch opens on it.
    fn exit(&mut self, exit: &Exit) -> Task<Message> {
        if let (Exit::Rebuild(binary), Some(session)) = (exit, self.rebuilding()) {
            let _ = self.relaunch.set(Relaunch {
                binary: binary.clone(),
                session: self.views[session].path().to_owned(),
            });
        }
        self.close_now()
    }

    /// Saves the Layout and returns the task that closes the window, even with a border half
    /// dragged.
    fn close_now(&mut self) -> Task<Message> {
        self.save_layout();
        iced::exit()
    }

    /// Starts building `rel-gui` from `checkout` for a Rebuild asked for in the Session at
    /// position `index`, returning the task that runs the build and reports its end as
    /// [`Message::Built`]. A checkout that cannot be built ends that way too, at once.
    fn start_build(&mut self, checkout: Checkout, index: usize) -> Task<Message> {
        let id = self.views[index].id().to_owned();
        let source = self.sessions.harness_source(checkout, &id);
        self.rebuild_asked_in = Some(id);
        let building = match source {
            Ok(source) => (self.build)(source),
            Err(failure) => future::ready(Err(failure)).boxed(),
        };
        let (build, handle) = Task::future(building).map(Message::Built).abortable();
        self.building = Some(handle.abort_on_drop());
        build
    }

    /// Stops the build that a Rebuild started, if it is still running.
    fn cancel_build(&mut self) {
        if let Some(building) = self.building.take() {
            building.abort();
        }
    }

    /// Acts on the end of the build that a Rebuild started, telling the person why it failed if
    /// it did, in the Session that [`Self::rebuilding`] gives. A build that was stopped before
    /// its end was reported is ignored.
    fn built(&mut self, built: Result<PathBuf, String>) -> Task<Message> {
        if self.building.take().is_none() {
            return Task::none();
        }
        let binary = match (built, self.rebuilding()) {
            (Ok(binary), _) => Some(binary),
            (Err(failure), Some(session)) => {
                self.views[session].notice(failure);
                None
            }
            (Err(_), None) => None,
        };
        let all = &mut Views(&mut self.views, &mut []);
        let outcome = self.harness.build_finished(binary, all);
        self.wind_down(outcome)
    }

    /// Tells the person `words` in the Session View that had focus last, returning the task that
    /// has nothing more for iced to do, for the callers that end with a notice. With no Session
    /// View left there is nowhere to say it, and the words are dropped.
    fn notice(&mut self, words: String) -> Task<Message> {
        if let Some(panel) = self.recent_unstarted() {
            return self.tell(panel, words);
        }
        self.on_screen_do(|view| view.notice(words))
    }
}

/// Where the keys that no widget kept go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyRoute {
    /// To the window, which keeps only its own keys, as [`shortcut`] says.
    Window,
    /// To nvim, past the window's own keys, as [`Window::key`] says.
    Nvim,
    /// To the focused Sessions List, past the window's own keys, as [`in_list`] says.
    List,
}

/// Something that happened in one Session, which the Running Harness acts on.
enum Happened<'a> {
    /// The person entered this line.
    Entered(&'a str),
    /// Core reported this about the Session.
    Reported(&'a SessionReport),
    /// The person asked to interrupt while looking at the Session.
    Interrupted,
}

impl<'a> Happened<'a> {
    /// Has `harness` act on what happened, returning what the window has to do about it.
    fn act(self, harness: InSession<'_>) -> Option<Outcome<'a>> {
        match self {
            Self::Entered(line) => harness.submit(line),
            Self::Reported(report) => harness.report(report),
            Self::Interrupted => harness.interrupt(),
        }
    }
}

/// The prompt that a Session View draws under its transcript, with its Send and Retry buttons.
struct PromptRow<'a> {
    /// Where the person types.
    prompt: &'a Input,
    /// The Content Panel the prompt is drawn in, which gives the plain prompt its id.
    panel: PanelId,
    /// What the plain prompt shows while it is empty.
    placeholder: &'static str,
    /// Whether a Retry button is drawn, and whether it acts. It is absent from an Empty Session
    /// View, which has no last prompt to send again, and drawn but disabled while a Session has
    /// none of its own or a Turn is running.
    retry: Option<bool>,
}

/// Returns whether `width` leaves [`MIN_PROMPT_WIDTH`] for the prompt beside the buttons that
/// `retry` says are drawn.
fn buttons_fit(width: f32, retry: Option<bool>) -> bool {
    width >= MIN_PROMPT_WIDTH + buttons_width(retry)
}

/// Returns how much room the buttons beside the prompt take, in logical pixels, with the gap
/// before them. It is measured from the words once for each set of buttons, the first time it is
/// asked for.
fn buttons_width(retry: Option<bool>) -> f32 {
    static WITH_RETRY: OnceLock<f32> = OnceLock::new();
    static SEND_ONLY: OnceLock<f32> = OnceLock::new();
    let width = match retry {
        Some(_) => {
            WITH_RETRY.get_or_init(|| button_width(SEND) + SPACING + button_width(RETRY) + SPACING)
        }
        None => SEND_ONLY.get_or_init(|| button_width(SEND) + SPACING),
    };
    *width
}

/// Returns how wide the button that says `words` is, in logical pixels.
fn button_width(words: &str) -> f32 {
    let padding = button::DEFAULT_PADDING.x();
    text_width(words) + padding
}

/// Returns how wide `words` are on one line in iced's default font at [`BUTTON_TEXT`], in
/// logical pixels.
fn text_width(words: &str) -> f32 {
    use iced::advanced::text::{Paragraph as _, Text};
    use iced::widget::text::{Alignment, LineHeight, Shaping, Wrapping};
    let measured = <iced::Renderer as iced::advanced::text::Renderer>::Paragraph::with_text(Text {
        content: words,
        bounds: Size::INFINITE,
        size: iced::Pixels(BUTTON_TEXT),
        line_height: LineHeight::default(),
        font: iced::Font::DEFAULT,
        align_x: Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::default(),
        wrapping: Wrapping::None,
    });
    measured.min_bounds().width
}

/// Acts on what the person did to the model's open Questions in `view`, as `message` says.
fn answer_questions(view: &mut TrackedSession, message: Message) {
    match message {
        Message::Choose { question, row } => view.choose(question, row),
        Message::Write { question, words } => view.write(question, words),
        Message::SendAnswers => view.send_answers(),
        Message::Decline => view.decline(),
        _ => {}
    }
}

/// The open Sessions among two runs of views, which the Running Harness reaches through
/// [`OpenSessions`].
struct Views<'v>(&'v mut [TrackedSession], &'v mut [TrackedSession]);

impl OpenSessions for Views<'_> {
    fn visit(&mut self, visit: &mut dyn FnMut(&mut SessionController)) {
        for view in self.0.iter_mut().chain(self.1.iter_mut()) {
            view.control(&mut *visit);
        }
    }
}

/// Draws the pill that floats at the bottom of `view`'s transcript while a question waits for
/// the person out of view, if one does. Pressing it jumps to the newest output, where the
/// question is.
fn waiting_pill(view: &TrackedSession) -> Option<Element<'_, Message>> {
    (view.asking() && !view.following()).then(|| {
        let pill = button(text(WAITING).size(PILL_TEXT))
            .on_press(Message::JumpToEnd)
            .padding([4, 12])
            .style(pill_style);
        container(pill)
            .center_x(Fill)
            .align_bottom(Fill)
            .padding(SPACING)
            .into()
    })
}

/// Draws what lies under a Session View's menu while it is `open`, where a click closes the
/// menu. While the menu is closed, it is empty space, which keeps its place in the window.
fn click_outside(open: bool) -> Element<'static, Message> {
    if open {
        mouse_area(space().width(Fill).height(Fill))
            .on_press(Message::Menu(MenuEvent::Close))
            .into()
    } else {
        space().into()
    }
}

/// Opens the link at `uri` with `open` if it is a web address, returning what to tell the person
/// if that failed. Any other link is left alone, and needs no telling.
fn open_web_link<E: Display>(
    uri: &str,
    open: impl FnOnce(&str) -> Result<(), E>,
) -> Option<String> {
    let web = uri.starts_with("https://") || uri.starts_with("http://");
    let failed = web.then(|| open(uri).err()).flatten();
    failed.map(|error| format!("could not open {uri}: {error}"))
}

/// Returns the lines of the file at `path` under `workspace`, or why there are none to show.
fn read_code(workspace: &Path, path: &str) -> Shown {
    match rel::highlight::highlight_file(workspace, Path::new(path)) {
        Ok(lines) => Shown::Lines(lines),
        Err(error) => Shown::Failed(format!("could not read {path}: {error}")),
    }
}

/// Styles the pill over the transcript as a button of the theme's main color with round ends,
/// in its `status`.
fn pill_style(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = button::primary(theme, status);
    style.border.radius = PILL_RADIUS.into();
    style
}

/// Returns what the window says about the Running Harness being on its way out in `phase`, if it
/// is.
fn progress(phase: &Phase) -> Option<&'static str> {
    match phase {
        Phase::DrainingToQuit => Some(
            "Quitting once every running Turn reaches the end of its Step. Quit or close the \
             window again to quit now, or interrupt to carry on.",
        ),
        Phase::DrainingToRebuild { binary: None } => Some(
            "Building rel-gui for a Rebuild, which relaunches into this Session once built \
             and once no Turn is running. Anything waiting for your answer comes back as it was \
             after the relaunch. Interrupt to back out, or close the window to quit instead.",
        ),
        Phase::DrainingToRebuild { binary: Some(_) } => Some(
            "Built. Relaunching once every running Turn reaches the end of its Step. Interrupt \
             to back out, or close the window to quit instead.",
        ),
        Phase::Running => None,
    }
}

/// Returns the room the Layout assumes before iced first tells the window its size, in logical
/// pixels. It is only a starting point; the first resize reflows the Layout into the real room.
fn default_area() -> Rect {
    euclid::rect(0.0, 0.0, 1000.0, 700.0)
}

/// Returns the room the window's Layout fills when it has `area`, with the gaps, inner Split
/// Panel padding, and tab bars it draws.
fn room(area: Rect) -> Room {
    Room {
        area,
        gap: SPACING,
        inset: SPLIT_INSET,
        tab_bar: tab_bar::HEIGHT,
    }
}

/// Closes the focused Panel of `layout` with everything inside it, reflowing its Split Panel if
/// `room` says how much room it fills.
fn close_focused(layout: &mut Layout<Content>, room: Option<Room>) {
    if let Some(focused) = layout.focused() {
        close_panel_in(layout, focused, room);
    }
}

/// Closes the Panel `panel` of `layout`, reflowing its Split Panel if `room` says how much room
/// it fills.
fn close_panel_in(layout: &mut Layout<Content>, panel: PanelId, room: Option<Room>) {
    if let Some(room) = room {
        layout.close_in_room(panel, Reflow::new(room, &Content::size_preference));
    } else {
        layout.close(panel);
    }
}

/// Returns whether the transcript's `viewport` has its newest output in view.
fn at_end(viewport: &Viewport) -> bool {
    viewport.absolute_offset_reversed().y <= FOLLOW_SLACK
}

/// Returns the words that tell the person why the Running Harness refused what they asked.
fn refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Busy => "a Turn is already running in this Session".to_owned(),
        Refusal::Draining => "rel is quitting, so nothing new can start".to_owned(),
        Refusal::OthersWorking => {
            "other Sessions are still working, so use /quit to stop them too".to_owned()
        }
        Refusal::UnknownCommand(line) => format!("{line} is neither a Human Command nor a Skill"),
        Refusal::AmbiguousSkill { name, names } => {
            let names = names.join(" or ");
            format!("/{name} could mean {names}, so type the full name")
        }
        Refusal::UnreadableSkill { name, error } => {
            format!("could not read the Skill {name}: {error}")
        }
        Refusal::CannotRebuild => "this Session cannot Rebuild".to_owned(),
    }
}

#[cfg(test)]
mod tests;
