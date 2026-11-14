//! The one place on screen where the person types, however they have chosen to.

use std::sync::Arc;

use crossterm::cursor::SetCursorStyle;
use crossterm::event::KeyEvent;
use ratatui::Frame;
use ratatui::layout::Rect;
use sstack::commands::Suggestion;
use sstack::vim::{Draft, VimEvent};

use super::prompt::Prompt;
use super::vim_prompt::VimPrompt;
use crate::tui::component::{Component, KeyOutcome};
use crate::tui::event::{Event, SessionSender};

/// Where the person types in a Session, in the way they have chosen, which can switch without the
/// rest of the screen noticing and falls back to the plain prompt by itself if nvim is lost.
#[derive(Debug, Default)]
pub struct Input {
    /// The way of typing in use.
    way: Way,
    /// Everything the person can run by name in the Session, which the plain prompt offers as
    /// they type a name after `/`. Kept here so that switching ways does not lose it.
    runnable: Arc<[Suggestion]>,
}

/// A way the person can type.
#[derive(Debug)]
enum Way {
    /// The plain prompt, with shell-style editing keys.
    Plain(Prompt),
    /// A real nvim.
    Vim(VimPrompt),
}

impl Default for Way {
    fn default() -> Self {
        Self::Plain(Prompt::default())
    }
}

impl Input {
    /// Has the way of typing in use offer `runnable` while the person types a name after `/`, and
    /// keeps it for whichever way comes next.
    pub fn offer(&mut self, runnable: Vec<Suggestion>) {
        self.runnable = runnable.into();
        match &mut self.way {
            Way::Plain(prompt) => prompt.offer(self.runnable.clone()),
            Way::Vim(vim) => vim.offer(self.runnable.clone()),
        }
    }

    /// Starts typing into a real nvim for the Session reporting to `events`, keeping what is typed.
    pub fn start_vim(&mut self, events: &SessionSender) {
        if let Way::Plain(prompt) = &mut self.way {
            let mut vim = VimPrompt::start(prompt.take_draft(), events.clone());
            vim.offer(self.runnable.clone());
            self.way = Way::Vim(vim);
        }
    }

    /// Switches between the two ways of typing, keeping what is typed.
    pub fn toggle(&mut self, events: &SessionSender) {
        match &self.way {
            Way::Plain(_) => self.start_vim(events),
            Way::Vim(vim) => self.plain(&vim.draft()),
        }
    }

    /// Switches to the plain prompt, starting from `draft`.
    fn plain(&mut self, draft: &Draft) {
        let mut prompt = Prompt::with_draft(draft);
        prompt.offer(self.runnable.clone());
        self.way = Way::Plain(prompt);
    }

    /// Returns how many rows the input needs, border included, when it is `width` columns wide.
    pub fn height(&self, width: u16) -> u16 {
        match &self.way {
            Way::Plain(prompt) => prompt.height(width),
            Way::Vim(vim) => vim.height(width),
        }
    }

    /// Returns the cursor shape the input calls for.
    pub fn cursor_style(&self) -> SetCursorStyle {
        match &self.way {
            Way::Plain(_) => SetCursorStyle::DefaultUserShape,
            Way::Vim(vim) => vim.cursor_style(),
        }
    }

    /// Draws what fits the name being typed after `/` at the bottom of `above`, the space right
    /// over the input, if anything does.
    pub fn render_suggestions(&self, frame: &mut Frame, above: Rect) {
        match &self.way {
            Way::Plain(prompt) => prompt.render_suggestions(frame, above),
            Way::Vim(vim) => vim.render_suggestions(frame, above),
        }
    }

    /// Returns the way of typing in use, as a component.
    fn current(&self) -> &dyn Component {
        match &self.way {
            Way::Plain(prompt) => prompt,
            Way::Vim(vim) => vim,
        }
    }

    /// Returns the way of typing in use, as a component that can change.
    fn current_mut(&mut self) -> &mut dyn Component {
        match &mut self.way {
            Way::Plain(prompt) => prompt,
            Way::Vim(vim) => vim,
        }
    }

    /// Falls back to the plain prompt starting from `draft`. A plain prompt stays as it is,
    /// because that report comes from an nvim the person already switched away from.
    fn fall_back(&mut self, draft: &Draft) {
        if matches!(self.way, Way::Vim(_)) {
            self.plain(draft);
        }
    }
}

impl Component for Input {
    fn update(&mut self, event: &Event) {
        if let Event::Vim(VimEvent::Lost { draft, .. }) = event {
            self.fall_back(draft);
        }
        self.current_mut().update(event);
    }

    fn key(&mut self, key: KeyEvent) -> KeyOutcome {
        self.current_mut().key(key)
    }

    fn render(&self, frame: &mut Frame, area: Rect) {
        self.current().render(frame, area);
    }
}
