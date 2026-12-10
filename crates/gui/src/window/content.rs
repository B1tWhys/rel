//! What the Content Panels of the window's Layout show, and what each keeps for itself, apart
//! from the Session it shows. What belongs to a Session whether or not a Panel shows it is in
//! `session`.

use std::fmt;

use iced::widget::Id;
use rel::open_session::Place;
use rel::protocol::CodeLine;

use super::input::Input;
use super::list_cursor::Cursor;
use super::menu::Menu;
use crate::layout::{PanelId, SizePreference};

/// How wide a Sessions List prefers to be when it is added to a horizontal Split Panel, in
/// logical pixels. It matches the width the default Layout gives the list today, so the look of
/// the first window does not change.
const SESSIONS_LIST_WIDTH: f32 = 260.0;

/// How wide a Build Info panel prefers to be when it is added to a horizontal Split Panel, in
/// logical pixels. It is enough for the build's version and path to read on one line.
const BUILD_INFO_WIDTH: f32 = 420.0;

/// How tall a Menu Bar prefers to be when it is added to a vertical Split Panel, in logical
/// pixels. It is the bar's padding and the height of its pick lists, with a little room to
/// spare.
const MENU_BAR_HEIGHT: f32 = 44.0;

/// What one Content Panel shows, by its Panel Type. A Session View is either one with a Session
/// or an Empty Session View, which becomes one with a Session in the same Panel.
#[derive(Debug)]
pub enum Content {
    /// A Sessions List.
    SessionsList(Listed),
    /// A Session View with a Session.
    SessionView(Viewing),
    /// An Empty Session View, boxed because its prompt makes it much larger than the others.
    EmptySessionView(Box<Unstarted>),
    /// A `CodingDemo`.
    CodingDemo(Demo),
    /// A Build Info panel.
    BuildInfo(BuildInfoPanel),
    /// A Menu Bar, which holds the top-level menus the window would otherwise put in the OS
    /// menu bar.
    MenuBar(MenuBarPanel),
}

/// A Panel Type, as the dropdown at the left end of every Content Panel's bar offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelType {
    /// The Sessions List.
    SessionsList,
    /// The Session View, which an Empty Session View also is.
    SessionView,
    /// The `CodingDemo`, a throwaway testbed for the code display (ADR-0022): a path box over
    /// the lines of one file of the Workspace of the Session on screen. It goes away once a
    /// real panel shows code.
    CodingDemo,
    /// The Build Info panel, which shows the build of rel that is running.
    BuildInfo,
    /// The Menu Bar, which holds the top-level menus the window would otherwise put in the OS
    /// menu bar.
    MenuBar,
}

impl fmt::Display for PanelType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl PanelType {
    /// Every Panel Type, in the order the dropdown lists them.
    pub const ALL: [Self; 5] = [
        Self::SessionsList,
        Self::SessionView,
        Self::CodingDemo,
        Self::BuildInfo,
        Self::MenuBar,
    ];

    /// Returns the name of this Panel Type, as the dropdown and its button show it.
    pub fn name(self) -> &'static str {
        match self {
            Self::SessionsList => "Sessions List",
            Self::SessionView => "Session View",
            Self::CodingDemo => "Coding Demo",
            Self::BuildInfo => "Build Info",
            Self::MenuBar => "Menu Bar",
        }
    }

    /// Returns how large this Panel Type would like to be along each axis, in logical pixels,
    /// when it is added to a Split Panel. A Session View and a `CodingDemo` have no preference,
    /// so they take the usual share of the room.
    #[must_use]
    pub fn size_preference(self) -> SizePreference {
        match self {
            Self::SessionsList => SizePreference {
                width: Some(SESSIONS_LIST_WIDTH),
                height: None,
            },
            Self::SessionView | Self::CodingDemo => SizePreference::NONE,
            Self::BuildInfo => SizePreference {
                width: Some(BUILD_INFO_WIDTH),
                height: None,
            },
            Self::MenuBar => SizePreference {
                width: None,
                height: Some(MENU_BAR_HEIGHT),
            },
        }
    }
}

/// What a Sessions List keeps for itself. It is all presentation, so two Sessions Lists keep
/// their own, and none of it belongs to a Session.
#[derive(Debug, Default)]
pub struct Listed {
    /// Which part of the menu in its bar is open. Only the list of Panel Types opens in a
    /// Sessions List.
    pub menu: Menu,
    /// Where its cursor rests while it has focus, which J, K and the arrow keys move. Missing
    /// while it lacks focus, and when it lists no Sessions.
    pub cursor: Option<Cursor>,
}

/// What a Session View with a Session keeps for itself.
#[derive(Debug)]
pub struct Viewing {
    /// The id of the Session it shows.
    pub session: String,
    /// Which part of the menu in its bar is open.
    pub menu: Menu,
}

/// What an Empty Session View keeps for itself until it gets a Session. All of it is lost if the
/// Panel closes first, and none of it is stored.
#[derive(Debug)]
pub struct Unstarted {
    /// Where the Session that a first prompt starts works.
    pub place: Place,
    /// The name of the Connection that a first prompt starts the Session on.
    pub connection: String,
    /// Where the person types the first prompt, which carries on into the Session the view
    /// gets, with its Draft and however the person types, unless that Session already has a
    /// prompt of its own.
    pub prompt: Input,
    /// What the person has been told here, oldest first, such as why a Session could not start.
    pub notices: Vec<String>,
    /// Which part of the menu in its bar is open.
    pub menu: Menu,
}

/// What a `CodingDemo` keeps for itself. It is all presentation, so none of it belongs to a
/// Session, and closing the Panel loses it.
#[derive(Debug, Default)]
pub struct Demo {
    /// The path the person typed, taken relative to the Workspace of the Session on screen when
    /// they submit it.
    pub path: String,
    /// What sits under the path box.
    pub shown: Shown,
    /// Which part of the menu in its bar is open. Only the list of Panel Types opens in a
    /// `CodingDemo`.
    pub menu: Menu,
}

/// What a Build Info panel keeps for itself. The facts it shows come from core's build
/// information, so all it keeps is its menu, and closing the Panel loses it.
#[derive(Debug, Default)]
pub struct BuildInfoPanel {
    /// Which part of the menu in its bar is open. Only the list of Panel Types opens in a
    /// Build Info panel.
    pub menu: Menu,
}

/// What a Menu Bar keeps for itself. It has no body, only the bar of top-level menus, so all it
/// keeps is which of those menus is open, and closing the Panel loses it.
#[derive(Debug, Default)]
pub struct MenuBarPanel {
    /// Which part of the menu is open: the list of Panel Types, or the File menu.
    pub menu: Menu,
}

/// What a `CodingDemo` shows under its path box.
#[derive(Debug, Default, PartialEq)]
pub enum Shown {
    /// Nothing has been loaded yet.
    #[default]
    Nothing,
    /// The lines of the file loaded last.
    Lines(Vec<CodeLine>),
    /// Why the last load showed nothing, for the person to read.
    Failed(String),
}

impl Content {
    /// Creates a Sessions List with its menu closed.
    pub fn sessions_list() -> Self {
        Self::SessionsList(Listed::default())
    }

    /// Creates a `CodingDemo` with nothing typed or loaded and its menu closed.
    pub fn coding_demo() -> Self {
        Self::CodingDemo(Demo::default())
    }

    /// Creates a Build Info panel with its menu closed.
    pub fn build_info() -> Self {
        Self::BuildInfo(BuildInfoPanel::default())
    }

    /// Creates a Menu Bar with its menus closed.
    pub fn menu_bar() -> Self {
        Self::MenuBar(MenuBarPanel::default())
    }

    /// Creates a Session View of the Session with id `session`, with its menu closed.
    pub fn view_of(session: String) -> Self {
        Self::SessionView(Viewing {
            session,
            menu: Menu::Closed,
        })
    }

    /// Creates an Empty Session View whose first prompt, typed into `prompt`, starts a Session
    /// working in `place` on the Connection called `connection`.
    pub fn empty_view(place: Place, connection: String, prompt: Input) -> Self {
        Self::EmptySessionView(Box::new(Unstarted {
            place,
            connection,
            prompt,
            notices: Vec::new(),
            menu: Menu::Closed,
        }))
    }

    /// Returns what this keeps as a Session View with a Session, or nothing if it is an Empty
    /// Session View or another Panel Type.
    pub fn viewing(&self) -> Option<&Viewing> {
        match self {
            Self::SessionView(viewing) => Some(viewing),
            Self::SessionsList(_)
            | Self::EmptySessionView(_)
            | Self::CodingDemo(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns what this keeps as a Sessions List, or nothing if it is anything else.
    pub fn listed(&self) -> Option<&Listed> {
        match self {
            Self::SessionsList(listed) => Some(listed),
            Self::SessionView(_)
            | Self::EmptySessionView(_)
            | Self::CodingDemo(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns what this keeps as a Sessions List, to change it, or nothing if it is anything
    /// else.
    pub fn listed_mut(&mut self) -> Option<&mut Listed> {
        match self {
            Self::SessionsList(listed) => Some(listed),
            Self::SessionView(_)
            | Self::EmptySessionView(_)
            | Self::CodingDemo(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns what this keeps as an Empty Session View, or nothing if it is anything else.
    pub fn unstarted(&self) -> Option<&Unstarted> {
        match self {
            Self::EmptySessionView(unstarted) => Some(unstarted.as_ref()),
            Self::SessionsList(_)
            | Self::SessionView(_)
            | Self::CodingDemo(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns what this keeps as an Empty Session View, to change it, or nothing if it is
    /// anything else.
    pub fn unstarted_mut(&mut self) -> Option<&mut Unstarted> {
        match self {
            Self::EmptySessionView(unstarted) => Some(unstarted.as_mut()),
            Self::SessionsList(_)
            | Self::SessionView(_)
            | Self::CodingDemo(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns what this keeps as a `CodingDemo`, or nothing if it is anything else.
    pub fn demo(&self) -> Option<&Demo> {
        match self {
            Self::CodingDemo(demo) => Some(demo),
            Self::SessionsList(_)
            | Self::SessionView(_)
            | Self::EmptySessionView(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns what this keeps as a `CodingDemo`, to change it, or nothing if it is anything
    /// else.
    pub fn demo_mut(&mut self) -> Option<&mut Demo> {
        match self {
            Self::CodingDemo(demo) => Some(demo),
            Self::SessionsList(_)
            | Self::SessionView(_)
            | Self::EmptySessionView(_)
            | Self::BuildInfo(_)
            | Self::MenuBar(_) => None,
        }
    }

    /// Returns the menu in the bar of this Content Panel, to change it.
    pub fn menu_mut(&mut self) -> &mut Menu {
        match self {
            Self::SessionsList(listed) => &mut listed.menu,
            Self::SessionView(viewing) => &mut viewing.menu,
            Self::EmptySessionView(unstarted) => &mut unstarted.menu,
            Self::CodingDemo(demo) => &mut demo.menu,
            Self::BuildInfo(panel) => &mut panel.menu,
            Self::MenuBar(panel) => &mut panel.menu,
        }
    }

    /// Returns which part of the menu in the bar of this Content Panel is open.
    pub fn menu(&self) -> &Menu {
        match self {
            Self::SessionsList(listed) => &listed.menu,
            Self::SessionView(viewing) => &viewing.menu,
            Self::EmptySessionView(unstarted) => &unstarted.menu,
            Self::CodingDemo(demo) => &demo.menu,
            Self::BuildInfo(panel) => &panel.menu,
            Self::MenuBar(panel) => &panel.menu,
        }
    }

    /// Returns this Content Panel's Panel Type.
    pub fn panel_type(&self) -> PanelType {
        match self {
            Self::SessionsList(_) => PanelType::SessionsList,
            Self::SessionView(_) | Self::EmptySessionView(_) => PanelType::SessionView,
            Self::CodingDemo(_) => PanelType::CodingDemo,
            Self::BuildInfo(_) => PanelType::BuildInfo,
            Self::MenuBar(_) => PanelType::MenuBar,
        }
    }

    /// Returns how large this Content Panel's Panel Type would like to be along each axis, in
    /// logical pixels, when the Panel is added to a Split Panel.
    #[must_use]
    pub fn size_preference(&self) -> SizePreference {
        self.panel_type().size_preference()
    }

    /// Returns whether this is a Session View, an Empty Session View included.
    pub fn is_view(&self) -> bool {
        self.panel_type() == PanelType::SessionView
    }

    /// Returns whether this is an Empty Session View.
    pub fn is_unstarted(&self) -> bool {
        matches!(self, Self::EmptySessionView(_))
    }

    /// Returns whether this is the Session View of the Session with id `session`.
    pub fn shows(&self, session: &str) -> bool {
        self.viewing()
            .is_some_and(|viewing| viewing.session == session)
    }
}

/// A widget of a Content Panel that the window finds by its id.
#[derive(Debug, Clone, Copy)]
pub enum Part {
    /// The prompt.
    Prompt,
    /// The transcript's scrollable, which the window keeps at the newest output.
    Transcript,
    /// The field in the menu that the person renames the Session in, which the window focuses.
    Rename,
    /// The scrollable of a Sessions List, which the window scrolls to keep its cursor in view.
    List,
}

impl Part {
    /// Returns the id of this widget in the Content Panel `panel`, which no widget of another
    /// Content Panel has. An Empty Session View's prompt keeps its id once the view gets its
    /// Session, so the prompt keeps the keyboard.
    pub fn id(self, panel: PanelId) -> Id {
        let part = match self {
            Self::Prompt => "prompt",
            Self::Transcript => "transcript",
            Self::Rename => "rename",
            Self::List => "list",
        };
        format!("{part}-{panel}").into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_panel_type_has_its_size_preference() {
        assert_eq!(
            PanelType::SessionsList.size_preference(),
            SizePreference {
                width: Some(SESSIONS_LIST_WIDTH),
                height: None,
            }
        );
        assert_eq!(
            PanelType::SessionView.size_preference(),
            SizePreference::NONE
        );
        assert_eq!(
            PanelType::CodingDemo.size_preference(),
            SizePreference::NONE
        );
        assert_eq!(
            PanelType::BuildInfo.size_preference(),
            SizePreference {
                width: Some(BUILD_INFO_WIDTH),
                height: None,
            }
        );
        assert_eq!(
            PanelType::MenuBar.size_preference(),
            SizePreference {
                width: None,
                height: Some(MENU_BAR_HEIGHT),
            }
        );
    }
}
