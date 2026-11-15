//! The list of Sessions beside the one on screen, which shows at a glance which ones need the
//! person: how a Sessions List and its rows are drawn. Where its cursor rests and what moves it
//! is in `list_cursor`.

use std::time::Duration;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::text::Wrapping;
use iced::widget::{
    Column, Scrollable, Text, button, column, opaque, row, scrollable, space, stack, text,
};
use iced::{Element, Fill, Theme};
use lucide_icons::Icon;

use super::content::{Listed, Part};
use super::menu::{self, Menu};
use super::{Message, SPACING, click_outside};
use crate::hint::hint;
use crate::layout::PanelId;
use crate::theme;

/// The most characters of a Session Name that the Sessions List shows, after which it is cut short.
const MAX_NAME_CHARS: usize = 28;

/// How wide the room for a row's activity icon is, in logical pixels, which is the same for every
/// icon so that the names line up.
pub const ICON_WIDTH: f32 = 18.0;

/// What a Session is doing, as far as the person needs to know at a glance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// A Turn is running without needing the person.
    Working,
    /// A Turn is waiting for the person to answer about a shell command.
    Blocked,
    /// A Turn stopped with an error the person has not seen yet.
    Failed,
    /// A Turn ended with output the person has not seen yet.
    Done,
    /// A Turn stopped between Steps and will carry on.
    Parked,
    /// Nothing is happening and nothing is new.
    Idle,
}

impl Activity {
    /// Returns the icon drawn before the Session Name for this activity.
    fn icon(self) -> Icon {
        match self {
            Self::Working => Icon::Brain,
            Self::Blocked => Icon::CircleAlert,
            Self::Failed => Icon::CircleX,
            Self::Done => Icon::CircleCheck,
            Self::Parked => Icon::CirclePause,
            Self::Idle => Icon::Circle,
        }
    }

    /// Returns the word that names this activity in the hint on its icon.
    fn label(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::Done => "done",
            Self::Parked => "parked",
            Self::Idle => "idle",
        }
    }
}

/// One Session as the Sessions List shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The Session's id, which a click on the row shows.
    pub id: String,
    /// The Session Name. May be any length, and span lines.
    pub name: String,
    /// What the Session is doing.
    pub activity: Activity,
    /// How long the Session has been waiting for the person, if it is.
    pub waiting: Option<Duration>,
    /// Whether this is a Scratch Session, whose row is drawn on a different background.
    pub scratch: bool,
}

impl Row {
    /// Returns the hint on the row's icon, which says in words what the Session is doing and how
    /// long it has waited.
    pub fn status(&self) -> String {
        match self.waiting {
            Some(waited) => format!("{} {}", self.activity.label(), age(waited)),
            None => self.activity.label().to_owned(),
        }
    }

    /// Draws the row as a button that shows its Session. The Session on screen stands out, and
    /// one that needs the person is drawn as a warning. The row under a focused Sessions List's
    /// `cursor` gets an edge of its own, which shows whether or not it is the Session on screen.
    fn view(self, on_screen: bool, cursor: bool) -> Element<'static, Message> {
        let label = row![
            hint(mark(self.activity), self.status()),
            name(&self.name),
            space::horizontal(),
            self.waiting.map(|waited| text(age(waited))),
        ]
        .spacing(SPACING)
        .align_y(Vertical::Center);
        let drawn = style(on_screen, self.activity, self.scratch);
        let row = button(label).width(Fill).on_press(Message::Show(self.id));
        if cursor {
            row.style(move |theme, status| theme::under_cursor(&drawn(theme, status)))
                .into()
        } else {
            row.style(drawn).into()
        }
    }
}

/// How far apart the rows of a Sessions List are, in logical pixels.
pub const ROW_GAP: f32 = SPACING / 2.0;

/// How a button for one Session is drawn, given its status.
pub type Style = fn(&Theme, button::Status) -> button::Style;

/// Returns how a button for a Session doing `activity` is drawn, as a Sessions List row and a
/// tab are: in the theme's main color if `chosen`, as the Session on screen or the tab on show
/// is, and otherwise as a warning if the Session needs the person, on a different background if
/// it is a Scratch Session, or quietly if not.
pub fn style(chosen: bool, activity: Activity, scratch: bool) -> Style {
    match (chosen, activity) {
        (true, _) => button::primary,
        (false, Activity::Blocked | Activity::Failed) => button::danger,
        (false, _) if scratch => theme::scratch,
        (false, _) => theme::quiet,
    }
}

/// Draws the icon that marks a Session doing `activity`, in room as wide for every icon so that
/// the words after it line up.
pub fn mark(activity: Activity) -> Text<'static> {
    Text::from(activity.icon())
        .width(ICON_WIDTH)
        .align_x(Horizontal::Center)
}

/// Every Session as each Sessions List shows them.
pub struct Listing {
    /// The Sessions in queue order.
    pub rows: Vec<Row>,
    /// The position in `rows` of the Session that stands out, if one does.
    pub on_screen: Option<usize>,
}

/// Draws the Sessions List `panel`, which keeps `listed`: the Sessions of `listing` under its
/// bar, with the row under its cursor marked and any open part of its menu hanging from the bar
/// over them. A click on the Sessions outside an open menu closes it.
///
/// What comes and goes keeps a place of its own, as in a Session View (ADR-0014), so opening the
/// menu leaves the list where it was scrolled.
pub fn view(listing: Listing, listed: &Listed, panel: PanelId) -> Element<'static, Message> {
    let open = listed.menu != Menu::Closed;
    let cursor = listed.cursor.as_ref().and_then(|cursor| {
        let mut ids = listing.rows.iter().map(|row| row.id.as_str());
        ids.position(|id| id == cursor.session())
    });
    let body = stack![
        rows(listing, cursor).id(Part::List.id(panel)).height(Fill),
        click_outside(open),
        opaque(menu::list_dropdown(&listed.menu)),
    ]
    .width(Fill)
    .height(Fill);
    column![menu::list_bar(&listed.menu), body]
        .spacing(SPACING)
        .width(Fill)
        .height(Fill)
        .into()
}

/// Draws the Sessions of `listing` alone, as a Sessions List does and as an Empty Session View
/// offers them to choose from, scrolling if they do not fit. The row at `cursor`, counting from
/// 0, is marked as under the cursor.
pub fn rows(listing: Listing, cursor: Option<usize>) -> Scrollable<'static, Message> {
    let Listing { rows, on_screen } = listing;
    let listed = rows.into_iter().enumerate().map(|(index, row)| {
        let at = Some(index);
        row.view(at == on_screen, at == cursor)
    });
    scrollable(Column::with_children(listed).spacing(ROW_GAP))
}

/// Returns `age` in the largest whole unit that suits it.
fn age(age: Duration) -> String {
    let seconds = age.as_secs();
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..172_800 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// Draws the Session Name `name` on one line. A name cut short to fit shows in full in a hint.
fn name(name: &str) -> Element<'static, Message> {
    let whole = name.trim_end();
    match cut_short(name) {
        Some(shown) => hint(text(shown).wrapping(Wrapping::None), whole),
        None => text(whole.to_owned()).wrapping(Wrapping::None).into(),
    }
}

/// Returns the first line of `name`, cut short, if it is too long for the Sessions List or has more
/// lines, and `None` if it fits as it is.
fn cut_short(name: &str) -> Option<String> {
    let line = name.lines().next().unwrap_or_default();
    let fits = line.chars().count() <= MAX_NAME_CHARS && line.len() == name.trim_end().len();
    (!fits).then(|| {
        let kept: String = line.chars().take(MAX_NAME_CHARS).collect();
        format!("{}..", kept.trim_end())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_use_the_largest_whole_unit() {
        let ages = [
            (59, "59s"),
            (60, "1m"),
            (3_599, "59m"),
            (7_200, "2h"),
            (172_800, "2d"),
        ];
        for (seconds, shown) in ages {
            assert_eq!(age(Duration::from_secs(seconds)), shown);
        }
    }

    #[test]
    fn long_or_several_line_names_are_cut_short() {
        assert_eq!(cut_short("short"), None);
        assert_eq!(cut_short("ends in a newline\n"), None);
        assert_eq!(cut_short(&"a".repeat(MAX_NAME_CHARS)), None);
        assert_eq!(cut_short("two\nlines").as_deref(), Some("two.."));
        let long = "a".repeat(40);
        let cut = format!("{}..", "a".repeat(MAX_NAME_CHARS));
        assert_eq!(cut_short(&long), Some(cut));
    }

    #[test]
    fn each_activity_has_its_own_icon() {
        let icons = [
            (Activity::Working, "brain"),
            (Activity::Blocked, "circle-alert"),
            (Activity::Failed, "circle-x"),
            (Activity::Done, "circle-check"),
            (Activity::Parked, "circle-pause"),
            (Activity::Idle, "circle"),
        ];
        for (activity, icon) in icons {
            assert_eq!(activity.icon().to_string(), icon, "{activity:?}");
        }
    }

    #[test]
    fn a_waiting_session_says_for_how_long() {
        let mut row = Row {
            id: "1".into(),
            name: "x".into(),
            activity: Activity::Idle,
            waiting: Some(Duration::from_secs(90)),
            scratch: false,
        };
        assert_eq!(row.status(), "idle 1m");
        row.activity = Activity::Working;
        row.waiting = None;
        assert_eq!(row.status(), "working");
    }
}
