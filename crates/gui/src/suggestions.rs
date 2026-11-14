//! The Human Commands and Skills offered above the prompt while the person types a name after `/`.

use std::sync::Arc;

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Fill, Font};
use sstack::commands::{Suggestion, matching};

use crate::theme;
use crate::window::Message;

/// The most entries shown at once. The list scrolls to keep the selected one in view.
const MOST_SHOWN: usize = 8;

/// How opaque the background of the selected entry is, so that the text under it stays readable.
const SELECTED_ALPHA: f32 = 0.25;

/// What a key does while the list is offered.
#[derive(Debug, Clone, Copy)]
enum ListKey {
    /// Selects the entry above, or the last from the first.
    Previous,
    /// Selects the entry below, or the first from the last.
    Next,
    /// Writes out the selected entry's name in place of what is typed, or runs it if it is
    /// written out already.
    Accept,
}

/// What the person did with the list through a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    /// Moved the selection, which changes nothing typed.
    Handled,
    /// Asked for this text in place of what is typed.
    Complete(String),
    /// Asked to run this line now.
    Run(String),
}

/// The Human Commands and Skills that fit the name being typed, offered best first with one
/// selected, which the person can write out without typing it all and then run.
///
/// Tab and Shift-Tab move the selection, as in Xcode, and Enter writes out the selected name. A
/// second Enter runs it, because the list still offers the name once it is written out in full.
#[derive(Debug, Default)]
pub struct SuggestionList {
    /// Everything the person can run by name in the Session, in the order ties are shown.
    runnable: Arc<[Suggestion]>,
    /// What the prompt held when last told.
    typed: String,
    /// The entries that fit what is typed, best first. Empty while nothing fits.
    offered: Vec<Suggestion>,
    /// Which entry in `offered` is selected.
    selected: usize,
}

impl SuggestionList {
    /// Creates a list that offers entries from `runnable`, with nothing typed yet.
    pub fn new(runnable: Arc<[Suggestion]>) -> Self {
        Self {
            runnable,
            ..Self::default()
        }
    }

    /// Notes that the prompt now holds `typed`. If that changed, the list offers what fits it,
    /// with the best selected.
    pub fn retype(&mut self, typed: &str) {
        if typed == self.typed {
            return;
        }
        typed.clone_into(&mut self.typed);
        let found = matching(&self.runnable, typed);
        self.offered = found.into_iter().cloned().collect();
        self.selected = 0;
    }

    /// Offers a key press. Returns `None` if nothing is offered or the key has no use for the
    /// list, which then goes on to nvim as usual.
    pub fn key(&mut self, event: &keyboard::Event) -> Option<Choice> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return None;
        };
        let action = match key.as_ref() {
            Key::Named(Named::Tab) if modifiers.shift() => ListKey::Previous,
            Key::Named(Named::Tab) => ListKey::Next,
            Key::Named(Named::Enter) => ListKey::Accept,
            _ => return None,
        };
        let count = self.offered.len();
        let line = self.offered.get(self.selected)?.line();
        Some(match action {
            ListKey::Previous => {
                self.selected = (self.selected + count - 1) % count;
                Choice::Handled
            }
            ListKey::Next => {
                self.selected = (self.selected + 1) % count;
                Choice::Handled
            }
            ListKey::Accept if line == self.typed => Choice::Run(line),
            ListKey::Accept => Choice::Complete(line),
        })
    }

    /// Draws the entries offered, or nothing if nothing is offered. The window places this just
    /// above the prompt.
    pub fn view(&self) -> Option<Element<'_, Message>> {
        if self.offered.is_empty() {
            return None;
        }
        let rows = self.offered.len().min(MOST_SHOWN);
        let top = self.selected.saturating_sub(rows - 1);
        let shown = self.offered.iter().enumerate().skip(top).take(rows);
        let entries: Vec<Element<Message>> = shown
            .map(|(index, entry)| self.entry(index, entry))
            .collect();
        Some(
            container(column(entries).spacing(2))
                .width(Fill)
                .padding(6)
                .style(theme::panel)
                .into(),
        )
    }

    /// Returns one entry, with its description after its name, picked out if it is selected.
    fn entry(&self, index: usize, entry: &Suggestion) -> Element<'_, Message> {
        let name = text(entry.line()).font(Font::MONOSPACE);
        let description = text(
            entry
                .description
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned(),
        )
        .style(theme::muted);
        let selected = index == self.selected;
        container(
            row![name, description]
                .spacing(12)
                .align_y(Alignment::Center),
        )
        .width(Fill)
        .padding(2)
        .style(move |_: &iced::Theme| selected_style(selected))
        .into()
    }
}

/// Returns the style of one offered entry, with a translucent highlight when it is selected.
fn selected_style(selected: bool) -> container::Style {
    container::Style::default().background(theme::HIGHLIGHT.scale_alpha(if selected {
        SELECTED_ALPHA
    } else {
        0.0
    }))
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Event, Key, Modifiers, key::Named};

    use super::*;

    /// Returns a list offering `names`, each described by its name in capitals.
    fn list(names: &[&str], typed: &str) -> SuggestionList {
        let runnable = names.iter().map(|name| Suggestion {
            name: (*name).to_owned(),
            description: name.to_uppercase(),
        });
        let mut list = SuggestionList::new(runnable.collect());
        list.retype(typed);
        list
    }

    /// Returns a press of `key` with `modifiers` held.
    fn press(key: Key, modifiers: Modifiers) -> Event {
        use iced::keyboard::{
            Location,
            key::{NativeCode, Physical},
        };
        let modified_key = key.clone();
        Event::KeyPressed {
            key,
            modified_key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn enter_writes_out_the_selected_name_and_then_runs_it() {
        let mut list = list(&["new", "new-main"], "/ne");
        assert_eq!(
            list.key(&press(Key::Named(Named::Tab), Modifiers::empty())),
            Some(Choice::Handled)
        );
        assert_eq!(
            list.key(&press(Key::Named(Named::Enter), Modifiers::empty())),
            Some(Choice::Complete("/new-main".into()))
        );
        list.retype("/new-main");
        assert_eq!(
            list.key(&press(Key::Named(Named::Enter), Modifiers::empty())),
            Some(Choice::Run("/new-main".into()))
        );
    }

    #[test]
    fn shift_tab_selects_the_previous_entry() {
        let mut list = list(&["one", "two", "three"], "/");
        assert_eq!(
            list.key(&press(Key::Named(Named::Tab), Modifiers::SHIFT)),
            Some(Choice::Handled)
        );
        assert_eq!(
            list.key(&press(Key::Named(Named::Enter), Modifiers::empty())),
            Some(Choice::Complete("/three".into()))
        );
    }

    #[test]
    fn other_keys_pass_through() {
        let mut list = list(&["new"], "/");
        assert_eq!(
            list.key(&press(Key::Character("x".into()), Modifiers::empty())),
            None
        );
    }
}
