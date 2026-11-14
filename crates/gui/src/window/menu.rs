//! The bar across the top of every Content Panel and the menu that hangs from it (ADR-0014).
//!
//! Every bar starts with the dropdown that changes the Content Panel to another Panel Type in
//! place. A Session View's bar goes on with the Session menu, which holds what the person can do
//! to the Session on screen besides talking to it: start another, rename it, archive it, and
//! move it to another Connection. A Sessions List's bar goes on with a button that opens an Empty
//! Session View. One part of a Content Panel's menu is open at a time.

use iced::alignment::Vertical;
use iced::widget::{
    Column, Id, Row, Text, button, column, container, row, space, text, text_input,
};
use iced::{Element, Fill};
use lucide_icons::Icon;

use super::content::PanelType;
use super::{Message, SPACING};
use crate::theme;

/// How wide each open menu is, in logical pixels.
const WIDTH: f32 = 240.0;

/// How wide the room for a Connection's check mark is, in logical pixels, so that the names line
/// up whether or not they have one.
const MARK_WIDTH: f32 = 18.0;

/// Which part of a Content Panel's menu is open. A Sessions List opens only the list of Panel
/// Types.
///
/// ```text
///              PanelTypes                Toggle
///  PanelTypes <----------> Closed <------------> Session, Connections or Renaming
///     |   ^                                             ^          |
///     |   |                                             |          |
///     `---|------------------ Toggle -------------------'          |
///         `------------------ PanelTypes --------------------------'
///
///  Close goes back to Closed from any part. Connections and Rename move between the parts
///  of the Session menu.
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Menu {
    /// Nothing is open, and only the bar shows.
    #[default]
    Closed,
    /// The list of Panel Types is open, to change the Content Panel to another.
    PanelTypes,
    /// The Session menu is open.
    Session,
    /// The Session menu is open with its list of Connections beside it.
    Connections,
    /// The Session menu is open, with a field in place of Rename holding the name typed so far.
    Renaming(String),
}

/// Something the person did to the menu itself, rather than through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEvent {
    /// Opens the Session menu, or closes it if it is open.
    Toggle,
    /// Opens the list of Panel Types, or closes it if it is open.
    PanelTypes,
    /// Closes the menu, as a click outside it does.
    Close,
    /// Shows the list of Connections beside the Session menu, or hides it.
    Connections,
    /// Turns Rename into a field to type the new name in.
    Rename,
    /// The person changed the name in the field to this.
    RenameEdited(String),
}

impl Menu {
    /// Returns what is open after `event`. Renaming starts from `name`, what the Session is
    /// known by now.
    #[must_use]
    pub fn after(self, event: MenuEvent, name: impl FnOnce() -> String) -> Self {
        match (event, self) {
            (MenuEvent::Toggle, Self::Closed | Self::PanelTypes)
            | (MenuEvent::Connections, Self::Connections) => Self::Session,
            (MenuEvent::Toggle | MenuEvent::Close, _)
            | (MenuEvent::PanelTypes, Self::PanelTypes) => Self::Closed,
            (MenuEvent::PanelTypes, _) => Self::PanelTypes,
            (MenuEvent::Connections, _) => Self::Connections,
            (MenuEvent::Rename, _) => Self::Renaming(name()),
            (MenuEvent::RenameEdited(edited), Self::Renaming(_)) => Self::Renaming(edited),
            (MenuEvent::RenameEdited(_), unchanged) => unchanged,
        }
    }

    /// Returns whether a part of the Session menu is open, which only a Session View has.
    pub fn session_open(&self) -> bool {
        matches!(self, Self::Session | Self::Connections | Self::Renaming(_))
    }
}

/// What the menu offers for the Session on screen, or for an Empty Session View, which has no
/// Session to archive or rename yet.
pub struct Offer<'a> {
    /// Whether the Session can be archived now, which it cannot while a Turn runs.
    pub archivable: bool,
    /// Whether there is a Session to rename.
    pub renamable: bool,
    /// The names of the Connections the Session can switch to. Empty before it is opened.
    pub connections: Vec<String>,
    /// The name of the Connection the Session runs on. Missing before it is opened.
    pub current: Option<&'a str>,
    /// The id to give the field the person renames the Session in, by which the window focuses
    /// it.
    pub rename: Id,
}

/// Draws the bar across the top of a Session View, with `menu` open in it: the Panel Type
/// dropdown, the button that opens the Session menu, drawn as pressed while that menu is open,
/// and `current`, the Connection the Session runs on.
pub fn session_bar<'a>(menu: &Menu, current: Option<&'a str>) -> Element<'a, Message> {
    let toggle = opener(
        "Session",
        menu.session_open(),
        Message::Menu(MenuEvent::Toggle),
    );
    let connection = current.map(|name| text(format!("Connection: {name}")));
    bar(row![
        type_button(PanelType::SessionView, menu),
        toggle,
        space::horizontal(),
        connection
    ])
}

/// Draws the bar across the top of a Sessions List, with `menu` open in it: the Panel Type
/// dropdown and a button that opens an Empty Session View, as the Session menu's New does.
pub fn list_bar(menu: &Menu) -> Element<'static, Message> {
    let new = button("New")
        .style(theme::quiet)
        .on_press(Message::NewSession);
    bar(row![
        type_button(PanelType::SessionsList, menu),
        new,
        space::horizontal()
    ])
}

/// Draws `items` as a bar across the top of a Content Panel.
fn bar(items: Row<'_, Message>) -> Element<'_, Message> {
    let items = items.spacing(SPACING / 2.0).align_y(Vertical::Center);
    container(items)
        .style(theme::panel)
        .width(Fill)
        .padding([SPACING / 2.0, SPACING])
        .into()
}

/// Draws the button at the left end of a bar that opens the list of Panel Types, named after
/// `current`, the Content Panel's own, and drawn as pressed while `menu` has the list open.
fn type_button(current: PanelType, menu: &Menu) -> Element<'static, Message> {
    opener(
        current.name(),
        *menu == Menu::PanelTypes,
        Message::Menu(MenuEvent::PanelTypes),
    )
}

/// Draws a button in a bar that opens a part of the menu by sending `message`, drawn as pressed
/// while that part is `open`.
fn opener(label: &str, open: bool, message: Message) -> Element<'_, Message> {
    let label = row![text(label), Text::from(Icon::ChevronDown)]
        .spacing(SPACING / 2.0)
        .align_y(Vertical::Center);
    let style = if open { button::primary } else { theme::quiet };
    button(label).style(style).on_press(message).into()
}

/// Draws whatever part of a Session View's menu is open, to hang from the bar over the
/// transcript. While the menu is closed, it is empty space, which keeps its place in the window.
pub fn dropdown<'a>(menu: &'a Menu, offer: &Offer<'_>) -> Element<'a, Message> {
    let session = match menu {
        Menu::Closed => return space().into(),
        Menu::PanelTypes => return panel_types(PanelType::SessionView),
        Menu::Session | Menu::Connections => session_menu(offer, None),
        Menu::Renaming(name) => session_menu(offer, Some(name)),
    };
    let connections = (*menu == Menu::Connections).then(|| connections(offer));
    row![session, connections].spacing(SPACING).into()
}

/// Draws whatever part of a Sessions List's menu is open, to hang from the bar over the list:
/// the list of Panel Types, or empty space that keeps its place in the window.
pub fn list_dropdown(menu: &Menu) -> Element<'static, Message> {
    if *menu == Menu::PanelTypes {
        panel_types(PanelType::SessionsList)
    } else {
        space().into()
    }
}

/// Draws the list of Panel Types, with a check mark on `current`, the Content Panel's own.
/// Choosing one changes the Content Panel to it.
fn panel_types(current: PanelType) -> Element<'static, Message> {
    let items = PanelType::ALL.into_iter().map(|panel_type| {
        let message = Message::ChangePanelType(panel_type);
        marked(panel_type.name(), panel_type == current, message)
    });
    panel(Column::with_children(items))
}

/// Draws one of a list of choices, `label`, with a check mark if it is the `current` one, which
/// sends `message` when chosen.
fn marked(label: &str, current: bool, message: Message) -> Element<'static, Message> {
    let mark = current.then(|| Text::from(Icon::Check));
    let label = row![container(mark).width(MARK_WIDTH), text(label.to_owned())];
    button(label)
        .style(button::text)
        .width(Fill)
        .on_press(message)
        .into()
}

/// Draws the Session menu. With `renaming`, a field holding that name stands in for Rename.
fn session_menu<'a>(offer: &Offer<'_>, renaming: Option<&'a String>) -> Element<'a, Message> {
    let rename: Element<'a, Message> = match renaming {
        Some(name) => text_input("Session Name, or empty for the first prompt", name)
            .id(offer.rename.clone())
            .on_input(|edited| Message::Menu(MenuEvent::RenameEdited(edited)))
            .on_submit(Message::Renamed)
            .into(),
        None => item(
            "Rename",
            (offer.renamable).then_some(Message::Menu(MenuEvent::Rename)),
        ),
    };
    let archive = offer.archivable.then_some(Message::Archive);
    let items = column![
        item("New", Some(Message::NewSession)),
        item("New in main checkout", Some(Message::NewMainSession)),
        rename,
        item("Archive", archive),
        item("Connection >", Some(Message::Menu(MenuEvent::Connections))),
    ];
    panel(items)
}

/// Draws the list of Connections, with a check mark on the one the Session runs on.
fn connections(offer: &Offer<'_>) -> Element<'static, Message> {
    if offer.connections.is_empty() {
        return panel(column![text("No Connections").style(theme::muted)]);
    }
    let items = offer.connections.iter().map(|name| {
        let current = offer.current == Some(name.as_str());
        marked(name, current, Message::SwitchConnection(name.clone()))
    });
    panel(Column::with_children(items))
}

/// Draws one thing the menu offers, which does nothing without a `message`.
fn item(label: &str, message: Option<Message>) -> Element<'_, Message> {
    button(label)
        .style(button::text)
        .width(Fill)
        .on_press_maybe(message)
        .into()
}

/// Draws `items` as one open menu.
fn panel(items: Column<'_, Message>) -> Element<'_, Message> {
    container(items)
        .style(theme::menu)
        .padding(SPACING / 2.0)
        .width(WIDTH)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns what is open after `events`, from closed, renaming from "named".
    fn after(events: impl IntoIterator<Item = MenuEvent>) -> Menu {
        events.into_iter().fold(Menu::Closed, |menu, event| {
            menu.after(event, || "named".into())
        })
    }

    #[test]
    fn the_menu_opens_and_closes_its_parts() {
        assert_eq!(after([MenuEvent::Toggle]), Menu::Session);
        assert_eq!(after([MenuEvent::Toggle, MenuEvent::Toggle]), Menu::Closed);
        assert_eq!(after([MenuEvent::Toggle, MenuEvent::Close]), Menu::Closed);
        let listed = [MenuEvent::Toggle, MenuEvent::Connections];
        assert_eq!(after(listed.clone()), Menu::Connections);
        let hidden = listed.into_iter().chain([MenuEvent::Connections]);
        assert_eq!(after(hidden), Menu::Session);
    }

    #[test]
    fn the_list_of_panel_types_opens_closes_and_gives_way_to_the_session_menu() {
        assert_eq!(after([MenuEvent::PanelTypes]), Menu::PanelTypes);
        let twice = [MenuEvent::PanelTypes, MenuEvent::PanelTypes];
        assert_eq!(after(twice), Menu::Closed);
        let closed = [MenuEvent::PanelTypes, MenuEvent::Close];
        assert_eq!(after(closed), Menu::Closed);
        let session = [MenuEvent::PanelTypes, MenuEvent::Toggle];
        assert_eq!(after(session), Menu::Session);
        let back = [
            MenuEvent::Toggle,
            MenuEvent::Connections,
            MenuEvent::PanelTypes,
        ];
        assert_eq!(after(back), Menu::PanelTypes);
    }

    /// Returns where `ui` draws the text `words`, which a test that calls this counts on.
    fn drawn(ui: &mut iced_test::Simulator<'_, Message>, words: &str) -> iced::Rectangle {
        ui.find(words).expect("the words should be drawn").bounds()
    }

    #[test]
    fn the_list_of_panel_types_marks_the_one_the_content_panel_has() {
        let check = char::from(Icon::Check).to_string();
        let offer = Offer {
            archivable: false,
            renamable: false,
            connections: Vec::new(),
            current: None,
            rename: Id::new("rename"),
        };
        let lists = [
            (PanelType::SessionsList, list_dropdown(&Menu::PanelTypes)),
            (PanelType::SessionView, dropdown(&Menu::PanelTypes, &offer)),
        ];
        for (current, list) in lists {
            let mut ui = iced_test::simulator(list);
            let mark = drawn(&mut ui, &check);
            for panel_type in PanelType::ALL {
                let item = drawn(&mut ui, panel_type.name());
                let level = item.y < mark.y + mark.height && mark.y < item.y + item.height;
                assert_eq!(
                    level,
                    panel_type == current,
                    "{panel_type:?} in {current:?}"
                );
            }
        }
    }

    #[test]
    fn only_the_session_menu_counts_as_the_session_menu_open() {
        let open = [Menu::Session, Menu::Connections, Menu::Renaming("x".into())];
        assert!(open.iter().all(Menu::session_open));
        assert!(!Menu::Closed.session_open() && !Menu::PanelTypes.session_open());
    }

    #[test]
    fn renaming_starts_from_the_name_and_follows_the_typing() {
        assert_eq!(after([MenuEvent::Rename]), Menu::Renaming("named".into()));
        let typed = [MenuEvent::Rename, MenuEvent::RenameEdited("new".into())];
        assert_eq!(after(typed), Menu::Renaming("new".into()));
        assert_eq!(
            after([MenuEvent::RenameEdited("lost".into())]),
            Menu::Closed
        );
    }
}
