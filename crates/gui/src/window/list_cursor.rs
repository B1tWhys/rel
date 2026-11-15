//! The cursor of a focused Sessions List: where it rests as the list changes, the keys that move
//! it and choose a Session, and scrolling the list to keep it in view.
//!
//! The cursor is presentation, kept by the Sessions List it belongs to, like how far the list is
//! scrolled. It rests on a Session rather than on a row, so it stays on that Session as the list
//! reorders. Only a Sessions List with focus has one, and each time one gains focus it starts on
//! the highlighted Session:
//!
//! ```text
//!               gains focus: on the highlighted
//!               Session, or the first row
//!   no cursor ------------------------------> on a Session --.  J, K or an arrow: a row
//!       ^                                      |    ^         |  up or down
//!       |            loses focus               |    `---------'  its Session goes: the
//!       `--------------------------------------'                 nearest row
//! ```
//!
//! The list an Empty Session View shows has no cursor, since keys there go to its prompt.

use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::{Id, Operation};
use iced::widget::operation::AbsoluteOffset;
use iced::{Rectangle, Task, Vector};

use super::content::{Listed, Part};
use super::keys::ListKey;
use super::sessions_list::{Listing, ROW_GAP};
use super::{Message, Window};
use crate::layout::PanelId;

/// Where the cursor of a focused Sessions List rests: on one Session, wherever the list puts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    /// The id of the Session the cursor is on.
    session: String,
    /// The row that Session was on when the cursor last looked, counting from 0, for finding the
    /// nearest row if the Session goes.
    row: usize,
}

impl Cursor {
    /// Returns the cursor on row `row` of `listing`, or on its last row if it has fewer. Returns
    /// nothing if `listing` has no rows.
    fn at(listing: &Listing, row: usize) -> Option<Self> {
        let row = row.min(listing.rows.len().checked_sub(1)?);
        let session = listing.rows[row].id.clone();
        Some(Self { session, row })
    }

    /// Returns where the cursor `cursor` of a focused Sessions List rests once it lists
    /// `listing`: on the Session it was on, wherever that is now, or on the nearest row if that
    /// Session is gone. With no `cursor`, as when the list has just gained focus, it starts on
    /// the highlighted Session, or with none highlighted, on the first row. Returns nothing if
    /// `listing` has no rows.
    pub fn settle(cursor: Option<&Self>, listing: &Listing) -> Option<Self> {
        let Some(cursor) = cursor else {
            return Self::at(listing, listing.on_screen.unwrap_or(0));
        };
        let found = listing.rows.iter().position(|row| row.id == cursor.session);
        found.map_or_else(
            || Self::at(listing, cursor.row),
            |row| Self::at(listing, row),
        )
    }

    /// Returns the cursor one row up in `listing`, where it is already, or where it stays if it
    /// is on the first row.
    fn up(&self, listing: &Listing) -> Option<Self> {
        Self::at(listing, self.row.saturating_sub(1))
    }

    /// Returns the cursor one row down in `listing`, where it is already, or where it stays if it
    /// is on the last row.
    fn down(&self, listing: &Listing) -> Option<Self> {
        Self::at(listing, self.row + 1)
    }

    /// Returns the id of the Session the cursor is on.
    pub fn session(&self) -> &str {
        &self.session
    }
}

impl Window {
    /// Returns the focused Panel, if it is a Sessions List.
    pub(super) fn focused_list(&self) -> Option<PanelId> {
        let focused = self.focused_content()?;
        self.layout.content(focused)?.listed().map(|_| focused)
    }

    /// Returns what the Sessions List `panel` keeps, to change it, or nothing if `panel` is no
    /// Sessions List.
    fn listed_mut(&mut self, panel: PanelId) -> Option<&mut Listed> {
        self.layout.content_mut(panel)?.listed_mut()
    }

    /// Puts the cursor of each Sessions List where it belongs after the window has acted: the
    /// focused one's where [`Cursor::settle`] says, and every other's nowhere, so that it starts
    /// over the next time it gains focus.
    pub(super) fn settle_cursors(&mut self) {
        let focused = self.focused_list();
        let contents = self.layout.contents().into_iter();
        let lists = contents
            .filter(|(panel, content)| content.listed().is_some() && Some(*panel) != focused);
        let unfocused: Vec<PanelId> = lists.map(|(panel, _)| panel).collect();
        for panel in unfocused {
            if let Some(listed) = self.listed_mut(panel) {
                listed.cursor = None;
            }
        }
        if let Some(panel) = focused {
            self.settle_cursor(panel);
        }
    }

    /// Puts the cursor of the focused Sessions List `panel` where [`Cursor::settle`] says.
    fn settle_cursor(&mut self, panel: PanelId) {
        let listing = self.listing();
        if let Some(listed) = self.listed_mut(panel) {
            listed.cursor = Cursor::settle(listed.cursor.as_ref(), &listing);
        }
    }

    /// Acts on `key`, pressed in the focused Sessions List. Up and Down move its cursor a row,
    /// and the returned task scrolls the list to keep the cursor in view. Choose chooses the
    /// Session under the cursor by the rule a click on its row follows. Does nothing if no
    /// Sessions List has focus, or it lists no Sessions.
    pub(super) fn list_key(&mut self, key: ListKey) -> Task<Message> {
        let Some(panel) = self.focused_list() else {
            return Task::none();
        };
        let listing = self.listing();
        let cursor = self
            .listed_mut(panel)
            .and_then(|listed| listed.cursor.clone());
        let Some(cursor) = cursor else {
            return Task::none();
        };
        let moved = match key {
            ListKey::Choose => return self.switch(Message::Show(cursor.session)),
            ListKey::Up => cursor.up(&listing),
            ListKey::Down => cursor.down(&listing),
        };
        let rows = listing.rows.len();
        let task = moved.as_ref().map_or_else(Task::none, |moved| {
            keep_in_view(
                Part::List.id(panel),
                Rows {
                    row: moved.row,
                    rows,
                },
            )
        });
        if let Some(listed) = self.listed_mut(panel) {
            listed.cursor = moved;
        }
        task
    }
}

/// One row of a Sessions List, and how many rows it has.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rows {
    /// The row, counting from 0.
    row: usize,
    /// How many rows the list has, all equally tall.
    rows: usize,
}

/// Returns the task that scrolls the Sessions List whose scrollable has the id `id` just far
/// enough to bring `rows.row` into view, and leaves it alone if that row is in view already.
fn keep_in_view(id: Id, rows: Rows) -> Task<Message> {
    iced::advanced::widget::operate(KeepInView { id, rows })
}

/// The widget operation behind [`keep_in_view`].
struct KeepInView {
    /// The id of the scrollable to scroll.
    id: Id,
    /// The row to bring into view.
    rows: Rows,
}

impl<T> Operation<T> for KeepInView {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id != Some(&self.id) {
            return;
        }
        let span = span(self.rows, content_bounds.height);
        let view = Span {
            top: translation.y,
            bottom: translation.y + bounds.height,
        };
        if let Some(y) = scrolled_to(span, view) {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(y),
            });
        }
    }
}

/// A stretch of a list from top to bottom, in logical pixels from the top of the whole list.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    /// Where the stretch starts.
    top: f32,
    /// Where the stretch ends, below `top`.
    bottom: f32,
}

/// Returns the stretch that `rows.row` takes in a list `height` logical pixels tall, whose
/// equally tall rows stand [`ROW_GAP`] apart.
#[expect(
    clippy::cast_precision_loss,
    reason = "a Sessions List has far fewer rows than an f32 counts exactly"
)]
fn span(rows: Rows, height: f32) -> Span {
    let count = rows.rows.max(1) as f32;
    let tall = (height - ROW_GAP * (count - 1.0)) / count;
    let top = rows.row as f32 * (tall + ROW_GAP);
    Span {
        top,
        bottom: top + tall,
    }
}

/// Returns how far down to scroll a list that shows `view` of itself so that it shows `span`,
/// moving it as little as it can, or nothing if `view` holds `span` already.
fn scrolled_to(span: Span, view: Span) -> Option<f32> {
    if span.top < view.top {
        Some(span.top)
    } else if span.bottom > view.bottom {
        Some(span.bottom - (view.bottom - view.top))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::sessions_list::{Activity, Row};

    /// Returns a listing of Sessions with ids `ids`, in that order, with the one at `on_screen`
    /// highlighted.
    fn listing(ids: &[&str], on_screen: Option<usize>) -> Listing {
        let rows = ids.iter().map(|id| Row {
            id: (*id).to_owned(),
            name: (*id).to_owned(),
            activity: Activity::Idle,
            waiting: None,
            scratch: false,
        });
        Listing {
            rows: rows.collect(),
            on_screen,
        }
    }

    /// Returns where a cursor that starts on `listing` rests, which a test counts on there being.
    fn started(listing: &Listing) -> Cursor {
        Cursor::settle(None, listing).expect("the list should have rows")
    }

    #[test]
    fn a_cursor_starts_on_the_highlighted_session_or_the_first_row() {
        assert_eq!(started(&listing(&["a", "b", "c"], Some(1))).session(), "b");
        assert_eq!(started(&listing(&["a", "b", "c"], None)).session(), "a");
        assert_eq!(Cursor::settle(None, &listing(&[], None)), None);
    }

    #[test]
    fn a_cursor_moves_a_row_at_a_time_and_stops_at_the_ends() {
        let list = listing(&["a", "b", "c"], None);
        let first = started(&list);
        assert_eq!(first.up(&list), Some(first.clone()));
        let second = first.down(&list).unwrap();
        assert_eq!(second.session(), "b");
        let third = second.down(&list).unwrap();
        assert_eq!(third.down(&list), Some(third.clone()));
        assert_eq!(third.up(&list), Some(second));
    }

    #[test]
    fn a_cursor_follows_its_session_and_goes_to_the_nearest_row_once_it_is_gone() {
        let before = listing(&["a", "b", "c"], Some(1));
        let on_b = started(&before);

        let reordered = listing(&["c", "a", "b"], None);
        let followed = Cursor::settle(Some(&on_b), &reordered).unwrap();
        assert_eq!((followed.session(), followed.row), ("b", 2));

        let gone = listing(&["c", "a"], None);
        assert_eq!(
            Cursor::settle(Some(&followed), &gone).unwrap().session(),
            "a"
        );
        let middle = Cursor::settle(Some(&on_b), &listing(&["a", "c"], None));
        assert_eq!(middle.unwrap().session(), "c");
        assert_eq!(Cursor::settle(Some(&on_b), &listing(&[], None)), None);
    }

    #[test]
    fn a_row_out_of_view_is_scrolled_to_as_little_as_will_show_it() {
        let rows = |row| Rows { row, rows: 10 };
        // Ten rows 25 tall, 5 apart, make a list 295 tall.
        assert_eq!(
            span(rows(2), 295.0),
            Span {
                top: 60.0,
                bottom: 85.0
            }
        );
        let view = |top: f32| Span {
            top,
            bottom: top + 100.0,
        };
        assert_eq!(scrolled_to(span(rows(2), 295.0), view(0.0)), None);
        assert_eq!(scrolled_to(span(rows(5), 295.0), view(0.0)), Some(75.0));
        assert_eq!(scrolled_to(span(rows(0), 295.0), view(50.0)), Some(0.0));
        assert_eq!(span(Rows { row: 0, rows: 0 }, 0.0).top, 0.0);
    }
}
