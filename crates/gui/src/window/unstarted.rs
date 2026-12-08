//! The Empty Session View: opening one, what the window does with what the person types and
//! chooses in it until it gets a Session, and drawing it.
//!
//! An Empty Session View gets its Session in one of two ways, and then is an ordinary Session
//! View in the same Panel:
//!
//! ```text
//!                     first prompt: starts a Session
//!   Empty Session View ------------------------------> Session View
//!                     a Session chosen from its list
//!                     that has no Session View yet
//! ```
//!
//! The view's prompt, plain or typing into nvim, carries on as the prompt of the Session it
//! gets, unless that Session already had its agent and a prompt of its own.
//!
//! Choosing a Session is the window's one rule for wherever the choice is made, in
//! [`Window::put_on_screen`].

use std::mem;
use std::sync::Arc;

use iced::widget::{Column, column, opaque, space, stack, text, text_editor};
use iced::{Element, Fill, Task};
use sstack::commands::{self, Command, Suggestion, parse_command};
use sstack::open_session::{Place, Refusal, Start, skill_prompt};
use sstack::vim::VimEvent;

use super::content::{Content, Part, Unstarted};
use super::input::{Input, lost_words};
use super::menu::{self, Menu};
use super::session::TrackedSession;
use super::{Message, PromptRow, SPACING, Window, click_outside, refusal_text, sessions_list};
use crate::layout::PanelId;

/// What an Empty Session View says above the Sessions it offers.
const CHOOSE: &str = "Choose a Session to show here, or send a first prompt to start one.";

impl Window {
    /// Returns the Session View that had focus last, if it is an Empty Session View.
    pub(super) fn recent_unstarted(&self) -> Option<PanelId> {
        let panel = self.layout.recent(Content::is_view)?;
        self.layout.content(panel)?.is_unstarted().then_some(panel)
    }

    /// Returns what the Empty Session View `panel` keeps, to change it, or nothing if `panel` is
    /// no Empty Session View.
    fn unstarted_mut(&mut self, panel: PanelId) -> Option<&mut Unstarted> {
        self.layout.content_mut(panel)?.unstarted_mut()
    }

    /// Opens an Empty Session View whose first prompt starts a Session working in `place`, as
    /// the next sibling of the Session View that had focus last, or with no Session View left,
    /// beside the focused Panel. It starts no Session, and returns the task that gives its
    /// prompt the keyboard. Its prompt types into a real nvim if the person wants that.
    pub(super) fn open_unstarted(&mut self, place: Place) -> Task<Message> {
        let unstarted = self.unstarted_content(place);
        let beside = self.layout.recent(Content::is_view);
        self.layout.open(unstarted, beside);
        self.keyboard_to_focused()
    }

    /// Returns a new Empty Session View whose first prompt starts a Session working in `place`,
    /// on the Connection [`Self::carried_connection`] gives. Its prompt types into a real nvim
    /// if the person wants that.
    pub(super) fn unstarted_content(&self, place: Place) -> Content {
        let mut prompt = Input::new(self.sessions.wants_vim());
        prompt.offer(self.runnable());
        Content::empty_view(place, self.carried_connection(), prompt)
    }

    /// Returns everything the person could run by name in a new Session, which an Empty Session
    /// View's nvim offers while they type a name after `/`. A Session started from it offers the
    /// same once it has its own.
    pub(super) fn runnable(&self) -> Arc<[Suggestion]> {
        commands::runnable(&self.sessions.skills()).into()
    }

    /// Returns the name of the Connection a new Empty Session View starts its Session on: that
    /// of the Session in the Session View with a Session that had focus last, or with none, the
    /// default.
    fn carried_connection(&self) -> String {
        let panel = self.layout.recent(|content| content.viewing().is_some());
        let viewing = panel.and_then(|panel| self.layout.content(panel)?.viewing());
        let index = viewing.and_then(|viewing| self.position(&viewing.session));
        let connections = index.and_then(|index| self.views[index].connections());
        let current = connections.map(|connections| connections.current().to_owned());
        current.unwrap_or_else(|| self.sessions.connections().default)
    }

    /// Makes the Content Panel `panel` the Session View of the Session with id `id`, in place of
    /// whatever it showed, and gives it focus.
    pub(super) fn attach_view(&mut self, panel: PanelId, id: String) {
        if let Some(content) = self.layout.content_mut(panel) {
            *content = Content::view_of(id);
        }
        self.layout.focus(panel);
    }

    /// Takes what the person typed in the Empty Session View `panel` and acts on it, as
    /// [`Self::enter_unstarted`] does. Nvim hands its text back as [`Message::Vim`] instead.
    pub(super) fn submit_unstarted(&mut self, panel: PanelId) -> Task<Message> {
        let typed = self
            .unstarted_mut(panel)
            .and_then(|view| view.prompt.take());
        typed.map_or_else(Task::none, |typed| self.enter_unstarted(panel, typed))
    }

    /// Acts on what nvim reported in the prompt of the Empty Session View `panel`. A line it
    /// submitted is entered there, and that view takes focus to take it, as the person may have
    /// moved focus while nvim answered. Losing nvim falls back to the plain prompt and says so.
    pub(super) fn unstarted_vim(&mut self, panel: PanelId, event: VimEvent) -> Task<Message> {
        if let Some(unstarted) = self.unstarted_mut(panel) {
            unstarted.prompt.vim_reported(&event);
        }
        match event {
            VimEvent::Submitted(line) => {
                self.layout.focus(panel);
                self.enter_unstarted(panel, text_editor::Content::with_text(&line))
            }
            VimEvent::Lost { failure, .. } => self.tell(panel, lost_words(&failure)),
            VimEvent::State(_) => Task::none(),
        }
    }

    /// Acts on `typed`, which the prompt of the Empty Session View `panel` has already given up.
    /// A first prompt, or a Skill to run, starts its Session. A Human Command that needs a
    /// Session is refused and goes back in the prompt, and so does a line that names neither a
    /// Human Command nor a Skill the Session could run, which starts nothing.
    fn enter_unstarted(&mut self, panel: PanelId, typed: text_editor::Content) -> Task<Message> {
        let line = typed.text();
        let command = parse_command(&line);
        if let Some(refusal) = self.skill_refusal(&command) {
            self.restore_draft(panel, typed);
            return self.tell(panel, refusal_text(&refusal));
        }
        if matches!(command, Command::Prompt(_) | Command::Unknown(_)) {
            return self.start_session(panel, typed);
        }
        if needs_session(&command) {
            self.restore_draft(panel, typed);
        }
        self.unstarted_command(panel, line.trim())
    }

    /// Returns why the Running Harness would refuse `command` as a Skill to run, if it is a
    /// slash-prefixed line that is no Human Command, judged by the Skills a new Session would
    /// have. Anything else is no Skill to check, so it has no refusal here.
    fn skill_refusal(&self, command: &Command<'_>) -> Option<Refusal> {
        let Command::Unknown(line) = command else {
            return None;
        };
        skill_prompt(&self.sessions.skills(), line).err()
    }

    /// Gives the Human Command `line` in the Empty Session View `panel`. `/connection` changes
    /// the Connection its Session will start on, `/vim` switches how the person types into its
    /// prompt, and the Human Commands about the whole window work as anywhere. Any other needs
    /// a Session, so it is refused with a notice.
    pub(super) fn unstarted_command(&mut self, panel: PanelId, line: &str) -> Task<Message> {
        let command = parse_command(line);
        if needs_session(&command) {
            let words = format!("{line} needs a Session, so send a first prompt to start one");
            return self.tell(panel, words);
        }
        match command {
            Command::Connection(name) => self.carry_connection(panel, name),
            Command::Vim => self.toggle_unstarted_vim(panel),
            Command::Empty => Task::none(),
            _ => self.general_command(line),
        }
    }

    /// Switches the prompt of the Empty Session View `panel` between typing into a real nvim and
    /// the plain prompt, keeping what is typed, as `/vim` does. A new nvim offers what the
    /// person could run, as the first one did.
    fn toggle_unstarted_vim(&mut self, panel: PanelId) -> Task<Message> {
        let runnable = self.runnable();
        if let Some(unstarted) = self.unstarted_mut(panel) {
            unstarted.prompt.toggle();
            unstarted.prompt.offer(runnable);
        }
        Task::none()
    }

    /// Makes the Connection called `name` the one the Empty Session View `panel` starts its
    /// Session on, or with no `name`, offers the Connections in its menu. A name settings do
    /// not define changes nothing, and the person is told.
    fn carry_connection(&mut self, panel: PanelId, name: Option<&str>) -> Task<Message> {
        let Some(name) = name else {
            self.set_menu(Menu::Connections);
            return Task::none();
        };
        let known = self.sessions.connections().names;
        if !known.iter().any(|known| known == name) {
            return self.tell(panel, format!("not switched: no connection named {name}"));
        }
        if let Some(unstarted) = self.unstarted_mut(panel) {
            name.clone_into(&mut unstarted.connection);
        }
        Task::none()
    }

    /// Starts a Session from the Empty Session View `panel`, in the place and on the Connection
    /// it carries, and enters `typed`, its first prompt, there. The view shows that Session from
    /// now on, and its prompt carries on as the Session's. If the Session cannot start, `typed`
    /// goes back in the prompt and the person is told why.
    fn start_session(&mut self, panel: PanelId, typed: text_editor::Content) -> Task<Message> {
        let Some(unstarted) = self.layout.content(panel).and_then(Content::unstarted) else {
            return Task::none();
        };
        let start = Start::New(unstarted.place);
        let connection = unstarted.connection.clone();
        if self.harness.phase().is_draining() {
            self.restore_draft(panel, typed);
            return self.tell(panel, refusal_text(&Refusal::Draining));
        }
        match self.sessions.open(start, Some(&connection)) {
            Ok(opened) => {
                let session = TrackedSession::opened(opened, self.take_unstarted_prompt(panel));
                self.attach_view(panel, session.id().to_owned());
                self.views.push(session);
                self.enter(self.views.len() - 1, typed)
            }
            Err(error) => {
                self.restore_draft(panel, typed);
                self.tell(panel, format!("could not start a new Session: {error}"))
            }
        }
    }

    /// Puts `typed` back in the prompt of the Empty Session View `panel`, after what it held was
    /// refused.
    fn restore_draft(&mut self, panel: PanelId, typed: text_editor::Content) {
        if let Some(unstarted) = self.unstarted_mut(panel) {
            unstarted.prompt.restore(typed);
        }
    }

    /// Takes the prompt out of the Empty Session View `panel`, for the Session the view is
    /// about to show, or nothing if `panel` is no Empty Session View.
    pub(super) fn take_unstarted_prompt(&mut self, panel: PanelId) -> Option<Input> {
        Some(mem::take(&mut self.unstarted_mut(panel)?.prompt))
    }

    /// Tells the person `words` in the Empty Session View `panel`, returning the task that has
    /// nothing more for iced to do.
    pub(super) fn tell(&mut self, panel: PanelId, words: String) -> Task<Message> {
        if let Some(unstarted) = self.unstarted_mut(panel) {
            unstarted.notices.push(words);
        }
        Task::none()
    }

    /// Draws the Empty Session View `unstarted`, which is the Content Panel `panel`: its bar
    /// with the Panel Type dropdown, the Session menu, the Interrupt button and the two Rebuild
    /// buttons, and a labeled Connection dropdown at the right; the Sessions to choose from by mouse; where its
    /// Session will work; what it has told the person; and the prompt. It is laid out as a
    /// Session View is, so that its prompt keeps the keyboard once it gets its Session.
    pub(super) fn empty_session_view<'a>(
        &'a self,
        panel: PanelId,
        unstarted: &'a Unstarted,
    ) -> Element<'a, Message> {
        let open = unstarted.menu != Menu::Closed;
        let offer = menu::Offer {
            archivable: false,
            renamable: false,
            connections: self.sessions.connections().names,
            current: Some(&unstarted.connection),
            worktree: None,
            rename: Part::Rename.id(panel),
        };
        let notices = (unstarted.notices.iter()).map(|words| text(format!("Note: {words}")).into());
        let body = column![
            text(CHOOSE),
            text(place_words(unstarted.place)),
            Column::with_children(notices),
            // Keys here go to the prompt, so this list has no cursor and is chosen from by mouse.
            sessions_list::rows(self.listing(), None),
        ]
        .spacing(SPACING)
        .width(Fill)
        .height(Fill);
        let body = stack![
            body,
            space(),
            click_outside(open),
            opaque(menu::dropdown(&unstarted.menu, &offer)),
        ];
        let prompt = PromptRow {
            prompt: &unstarted.prompt,
            panel,
            placeholder: "Say something to start a Session, or type a / command",
            retry: None,
        };
        let actions = self.bar_actions(None, false);
        column![
            menu::session_bar(&unstarted.menu, Some(&unstarted.connection), &actions),
            body,
            self.prompt_row(prompt)
        ]
        .spacing(SPACING)
        .width(Fill)
        .into()
    }
}

/// Returns whether `command`, typed in an Empty Session View, needs a Session to act on, which
/// the view has none of yet.
fn needs_session(command: &Command<'_>) -> bool {
    !matches!(
        command,
        Command::Connection(_)
            | Command::Vim
            | Command::New
            | Command::NewMain
            | Command::Quit
            | Command::Empty
    )
}

/// Returns what an Empty Session View says about where the Session its first prompt starts
/// will work.
fn place_words(place: Place) -> &'static str {
    match place {
        Place::Worktree => "A first prompt starts a Session in a worktree of its own.",
        Place::MainCheckout => "A first prompt starts a Session in the main checkout.",
    }
}
