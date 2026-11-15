//! The tab bar across the top of each Tab Panel, with one tab for each child, which shows that
//! child when clicked. What a tab says is worked out in the window, which knows what each
//! Content Panel shows. How a tab looks and fits its words into its room belongs here.

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Row, button, responsive, row, text};
use iced::{Element, Fill};

use super::sessions_list::{self, Activity, ICON_WIDTH};
use super::{Message, SPACING, text_width};
use crate::hint::hint;
use crate::layout::PanelId;

/// How tall a tab bar is, in logical pixels: one line of a button's words with the button's
/// own room around them.
pub const HEIGHT: f32 = 32.0;

/// The room between two tabs, in logical pixels.
const TAB_GAP: f32 = SPACING / 2.0;

/// What a tab that has to be cut short ends in, before any count of other Content Panels.
const CUT: &str = "..";

/// One tab as its tab bar draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// The Content Panel a click on the tab gives focus to, which the tab is named after: the
    /// one that had focus last in the child the tab stands for.
    pub recent: PanelId,
    /// What `recent` shows, by name. May be any length, and span lines.
    pub name: String,
    /// How many Content Panels besides `recent` the child holds.
    pub others: usize,
    /// Whether a Session the child shows is waiting for the person to answer.
    pub waiting: bool,
    /// Whether the child is the one the Tab Panel shows.
    pub shown: bool,
}

impl Tab {
    /// Returns what the tab says in full: its name, then how many other Content Panels there
    /// are, as in "fix the parser +2", if there are any.
    pub fn words(&self) -> String {
        format!("{}{}", self.name.trim_end(), count(self.others))
    }

    /// Draws the tab as a button `width` logical pixels wide that shows its child. The tab on
    /// show stands out, and one whose child waits for the person is marked as a Sessions List
    /// row is. Words too long for the tab are cut short, and show in full in a hint.
    fn view(self, width: f32) -> Element<'static, Message> {
        let activity = if self.waiting {
            Activity::Blocked
        } else {
            Activity::Idle
        };
        let marked = self.waiting.then(|| sessions_list::mark(activity));
        let icon_room = if self.waiting {
            ICON_WIDTH + SPACING
        } else {
            0.0
        };
        let room = width - 2.0 * button::DEFAULT_PADDING.x() - icon_room;
        let words = self.words();
        let fitted = fit(&self.name, self.others, room);
        let label = row![marked, text(fitted.clone()).wrapping(Wrapping::None)]
            .spacing(SPACING)
            .align_y(Vertical::Center);
        let tab = button(label)
            .style(sessions_list::style(self.shown, activity, false))
            .width(Fill)
            .on_press(Message::Tab(self.recent));
        if fitted == words {
            tab.into()
        } else {
            hint(tab, words)
        }
    }
}

/// Returns what follows a tab's name to say how many other Content Panels its child holds:
/// nothing if there are none.
fn count(others: usize) -> String {
    if others == 0 {
        String::new()
    } else {
        format!(" +{others}")
    }
}

/// Returns the first line of `name`, then the count of `others`, cut short to fit in `room`
/// logical pixels. Only the name is cut, so the count always shows. A name of several lines is
/// cut after its first even when it fits.
fn fit(name: &str, others: usize, room: f32) -> String {
    let count = count(others);
    let line = name.lines().next().unwrap_or_default().trim_end();
    let whole = format!("{line}{count}");
    let one_line = line.len() == name.trim_end().len();
    if one_line && text_width(&whole) <= room {
        return whole;
    }
    let chars: Vec<char> = line.chars().collect();
    let cut = |kept: usize| {
        let kept: String = chars[..kept].iter().collect();
        format!("{}{CUT}{count}", kept.trim_end())
    };
    let lengths: Vec<usize> = (0..=chars.len()).collect();
    let fitting = lengths.partition_point(|kept| text_width(&cut(*kept)) <= room);
    cut(fitting.saturating_sub(1))
}

/// Draws a tab bar with `tabs`, in order, sharing its width between them.
pub fn view(tabs: Vec<Tab>) -> Element<'static, Message> {
    responsive(move |size| {
        let width = tab_width(size.width, tabs.len());
        let drawn = tabs.iter().cloned().map(|tab| tab.view(width));
        Row::with_children(drawn).spacing(TAB_GAP).into()
    })
    .into()
}

/// Returns how wide each of `tabs` tabs is in a tab bar `width` logical pixels wide, once the
/// gaps between them are taken out.
#[expect(
    clippy::cast_precision_loss,
    reason = "a Tab Panel has far fewer tabs than an f32 counts exactly"
)]
fn tab_width(width: f32, tabs: usize) -> f32 {
    let gaps = TAB_GAP * tabs.saturating_sub(1) as f32;
    (width - gaps) / tabs.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_fits_is_shown_whole_with_its_count() {
        assert_eq!(fit("parser", 0, 500.0), "parser");
        assert_eq!(fit("parser", 2, 500.0), "parser +2");
    }

    #[test]
    fn a_name_that_does_not_fit_is_cut_short_and_keeps_its_count() {
        let name = "fix the parser before the release";
        let room = text_width("fix the pa.. +2");
        let fitted = fit(name, 2, room);
        assert!(fitted.ends_with(".. +2"), "{fitted}");
        assert!(text_width(&fitted) <= room, "{fitted}");
        assert!(fitted.len() > "fix.. +2".len(), "{fitted}");
    }

    #[test]
    fn a_name_of_several_lines_is_cut_after_the_first() {
        assert_eq!(fit("two\nlines", 0, 500.0), "two..");
        assert_eq!(fit("ends in a newline\n", 0, 500.0), "ends in a newline");
    }

    #[test]
    fn a_tab_with_no_room_keeps_only_the_mark_that_it_was_cut() {
        assert_eq!(fit("parser", 1, 0.0), ".. +1");
    }

    #[test]
    fn a_tab_says_how_many_other_content_panels_its_child_holds() {
        let tab = Tab {
            recent: crate::layout::Layout::<()>::new().open((), None),
            name: "fix the parser\n".into(),
            others: 2,
            waiting: false,
            shown: false,
        };
        assert_eq!(tab.words(), "fix the parser +2");
        assert_eq!(count(0), "");
    }
}
