//! The Human Commands and Skills offered above the prompt while the person types a name after `/`.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use sstack::commands::{Suggestion, matching};
use unicode_width::UnicodeWidthStr;

use super::wrap::{BORDER, to_u16};
use crate::tui::theme;

/// The most entries shown at once. The list scrolls to keep the selected one in view.
const MOST_SHOWN: usize = 8;

/// The columns between the longest name shown and the descriptions, which line up after it.
const NAME_GAP: usize = 2;

/// What a key does while the list is offered.
#[derive(Debug, Clone, Copy)]
enum ListKey {
    /// Selects the entry above, or the last from the first.
    Previous,
    /// Selects the entry below, or the first from the last.
    Next,
    /// Hides the list until the person types again.
    Dismiss,
    /// Writes out the selected entry's name in place of what is typed, or runs it if it is
    /// written out already.
    Accept,
}

/// The keys the list takes while it is offered, each with exactly these modifiers. Every other key
/// edits the prompt as usual. Terminals differ on whether Shift-Tab reports Shift, so both are
/// bound.
const LIST_KEYS: [(KeyModifiers, KeyCode, ListKey); 9] = [
    (KeyModifiers::SHIFT, KeyCode::BackTab, ListKey::Previous),
    (KeyModifiers::NONE, KeyCode::BackTab, ListKey::Previous),
    (KeyModifiers::NONE, KeyCode::Up, ListKey::Previous),
    (KeyModifiers::CONTROL, KeyCode::Char('p'), ListKey::Previous),
    (KeyModifiers::NONE, KeyCode::Tab, ListKey::Next),
    (KeyModifiers::NONE, KeyCode::Down, ListKey::Next),
    (KeyModifiers::CONTROL, KeyCode::Char('n'), ListKey::Next),
    (KeyModifiers::NONE, KeyCode::Esc, ListKey::Dismiss),
    (KeyModifiers::NONE, KeyCode::Enter, ListKey::Accept),
];

/// Returns what `key` does to the list, if the list takes it.
fn list_key(key: KeyEvent) -> Option<ListKey> {
    LIST_KEYS
        .into_iter()
        .find(|(modifiers, code, _)| *modifiers == key.modifiers && *code == key.code)
        .map(|(_, _, action)| action)
}

/// What the person did with the list through a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    /// Moved the selection or hid the list, which changes nothing typed.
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
///
/// It does not see the prompt, so the prompt tells it what is typed through
/// [`SuggestionList::retype`] after every change.
#[derive(Debug, Default)]
pub struct SuggestionList {
    /// Everything the person can run by name in the Session, in the order ties are shown.
    runnable: Arc<[Suggestion]>,
    /// What the prompt held when last told.
    typed: String,
    /// The entries that fit what is typed, best first. Empty while the person has hidden the
    /// list.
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
    /// with the best selected, even if the person had hidden the list.
    pub fn retype(&mut self, typed: &str) {
        if typed == self.typed {
            return;
        }
        typed.clone_into(&mut self.typed);
        let found = matching(&self.runnable, typed);
        self.offered = found.into_iter().cloned().collect();
        self.selected = 0;
    }

    /// Offers a key press. Returns `None` if nothing is offered or the list has no use for the
    /// key, which then edits the prompt as usual.
    pub fn key(&mut self, key: KeyEvent) -> Option<Choice> {
        let list_key = list_key(key)?;
        let line = self.offered.get(self.selected)?.line();
        let count = self.offered.len();
        Some(match list_key {
            ListKey::Previous => self.select((self.selected + count - 1) % count),
            ListKey::Next => self.select((self.selected + 1) % count),
            ListKey::Dismiss => {
                self.offered.clear();
                Choice::Handled
            }
            ListKey::Accept if line == self.typed => Choice::Run(line),
            ListKey::Accept => Choice::Complete(line),
        })
    }

    /// Selects the entry at `index` among those offered.
    fn select(&mut self, index: usize) -> Choice {
        self.selected = index;
        Choice::Handled
    }

    /// Draws the entries offered at the bottom of `above`, over whatever is there, so that the
    /// list sits right on top of the prompt. Shows fewer entries if `above` is short, and nothing
    /// if nothing is offered.
    pub fn render(&self, frame: &mut Frame, above: Rect) {
        let room = usize::from(above.height.saturating_sub(BORDER));
        let rows = self.offered.len().min(MOST_SHOWN).min(room);
        if rows == 0 {
            return;
        }
        let height = to_u16(rows).saturating_add(BORDER);
        let area = Rect {
            y: above.bottom().saturating_sub(height),
            height,
            ..above
        };
        let top = self.selected.saturating_sub(rows - 1);
        let shown = self.offered.iter().enumerate().skip(top).take(rows);
        let name_width = shown.clone().map(|(_, entry)| entry.line().width());
        let column = name_width.max().unwrap_or_default() + NAME_GAP;
        let line = |(index, entry)| entry_line(entry, column, index == self.selected);
        let lines: Vec<Line> = shown.map(line).collect();
        let block = Block::bordered().border_style(theme::BORDER);
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }
}

/// Returns how `entry` is shown, with its description starting `column` columns in and picked
/// out if it is `selected`. Only the first line of the description is shown.
fn entry_line(entry: &Suggestion, column: usize, selected: bool) -> Line<'static> {
    let name = format!("{:column$}", entry.line());
    let description = entry.description.lines().next().unwrap_or_default();
    let line = Line::from(vec![
        Span::styled(name, theme::INPUT),
        Span::styled(description.to_owned(), theme::NOTE),
    ]);
    if selected {
        line.style(theme::SELECTION)
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use insta::assert_snapshot;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::test_support::{ctrl, drawn, key, screen};

    /// Returns a list offering `names`, each described by its name in capitals, with `typed` in
    /// the prompt.
    fn list(names: &[&str], typed: &str) -> SuggestionList {
        let runnable = names.iter().map(|name| Suggestion {
            name: (*name).to_owned(),
            description: name.to_uppercase(),
        });
        let mut list = SuggestionList::new(runnable.collect());
        list.retype(typed);
        list
    }

    /// Draws `list` at the bottom of a screen `height` rows tall.
    fn draw(list: &SuggestionList, height: u16) -> TestBackend {
        let terminal = drawn(30, height, |frame| list.render(frame, frame.area()));
        terminal.backend().clone()
    }

    /// Returns a press of Shift-Tab, as a terminal that reports Shift sends it.
    fn shift_tab() -> KeyEvent {
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)
    }

    #[test]
    fn enter_writes_out_the_selected_name_and_then_runs_it() {
        let mut list = list(&["new", "new-main", "vim"], "/ne");
        assert_eq!(list.key(key(KeyCode::Tab)), Some(Choice::Handled));
        assert_eq!(
            list.key(key(KeyCode::Enter)),
            Some(Choice::Complete("/new-main".into()))
        );
        list.retype("/new-main");
        assert_eq!(
            list.key(key(KeyCode::Enter)),
            Some(Choice::Run("/new-main".into()))
        );
    }

    #[test]
    fn the_selection_wraps_around_both_ends() {
        let mut list = list(&["one", "two", "three"], "/");
        assert_eq!(list.key(shift_tab()), Some(Choice::Handled));
        assert_eq!(
            list.key(key(KeyCode::Enter)),
            Some(Choice::Complete("/three".into()))
        );
        list.key(key(KeyCode::Tab));
        list.key(key(KeyCode::BackTab));
        list.key(key(KeyCode::Tab));
        assert_eq!(
            list.key(key(KeyCode::Enter)),
            Some(Choice::Complete("/one".into()))
        );
    }

    #[test]
    fn arrows_and_control_keys_move_the_selection_too() {
        let mut list = list(&["one", "two", "three"], "/");
        for pressed in [key(KeyCode::Down), ctrl('n'), key(KeyCode::Up)] {
            assert_eq!(list.key(pressed), Some(Choice::Handled));
        }
        assert_eq!(list.key(ctrl('p')), Some(Choice::Handled));
        assert_eq!(
            list.key(key(KeyCode::Enter)),
            Some(Choice::Complete("/one".into()))
        );
    }

    #[test]
    fn keys_pass_through_while_nothing_is_offered() {
        let mut list = list(&["new"], "hello");
        assert_eq!(list.key(key(KeyCode::Enter)), None);
        list.retype("/zzz");
        assert_eq!(list.key(key(KeyCode::Enter)), None);
        list.retype("/");
        assert_eq!(list.key(key(KeyCode::Char('x'))), None);
    }

    #[test]
    fn escape_hides_the_list_until_what_is_typed_changes() {
        let mut list = list(&["one", "two"], "/");
        list.key(key(KeyCode::Down));
        assert_eq!(list.key(key(KeyCode::Esc)), Some(Choice::Handled));
        assert_eq!(list.key(key(KeyCode::Enter)), None);
        let shown = screen(30, 4, |frame| list.render(frame, frame.area()));
        assert!(shown.iter().all(String::is_empty), "{shown:?}");
        list.retype("/");
        assert_eq!(list.key(key(KeyCode::Enter)), None);

        list.retype("/o");

        assert_eq!(
            list.key(key(KeyCode::Enter)),
            Some(Choice::Complete("/one".into()))
        );
    }

    #[test]
    fn the_list_sits_at_the_bottom_with_descriptions_lined_up() {
        let list = list(&["vim", "rebuild"], "/");
        assert_snapshot!(draw(&list, 6));
    }

    #[test]
    fn the_selected_entry_is_picked_out() {
        let mut list = list(&["one", "two"], "/");
        list.key(key(KeyCode::Down));
        let shown = draw(&list, 4);
        let row_style = |y| shown.buffer()[(1, y)].bg;
        assert_eq!(row_style(2), theme::SELECTION.bg.unwrap());
        assert_ne!(row_style(1), theme::SELECTION.bg.unwrap());
    }

    #[test]
    fn a_long_list_scrolls_to_keep_the_selection_in_view() {
        let names: Vec<String> = (0..12).map(|number| format!("s{number:02}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut list = list(&names, "/");
        for _ in 0..9 {
            list.key(key(KeyCode::Down));
        }
        assert_snapshot!(draw(&list, 12));
    }

    #[test]
    fn a_short_space_shows_fewer_entries_and_still_the_selection() {
        let mut list = list(&["one", "two", "three"], "/");
        list.key(key(KeyCode::Down));
        assert_snapshot!(draw(&list, 3));
        let shown = screen(30, 2, |frame| list.render(frame, frame.area()));
        assert!(shown.iter().all(String::is_empty), "{shown:?}");
    }
}
