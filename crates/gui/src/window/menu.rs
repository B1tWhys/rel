//! The bar across the top of every Content Panel and the menus that hang from it (ADR-0014).
//!
//! Every bar starts with the dropdown that changes the Content Panel to another Panel Type in
//! place. A Session View's bar goes on with the Session menu, which holds what the person can do
//! to the Session on screen besides talking to it: start another, rename it, copy the path to
//! its worktree, and archive it. Next come the Interrupt button and the two Rebuild buttons, one
//! for the Session's worktree and one for the main checkout, and then, at the
//! right end, a Connection dropdown with a `Connection:` label that moves the Session to another
//! Connection. A Sessions List's bar goes on with a button that opens an Empty Session View. One
//! menu is open at a time.

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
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

/// Half of [`SPACING`], the gap between bar controls and the bars' padding from their edges.
const HALF_SPACING: f32 = SPACING / 2.0;

/// Which menu of a Content Panel is open. A Sessions List opens only the list of Panel Types.
///
/// ```text
///               PanelTypes                Toggle
///   PanelTypes <----------> Closed <------------> Session
///                           ^  ^                     |
///              Connections  |  |                     | Rename
///  Connections <------------+  |                     v
///                              +----- Toggle ---- Renaming <--+
///                                                     |       | RenameEdited
///                                                     +-------+
///
///  An event whose menu is open closes it, and sent while another menu is open it switches
///  straight there. Rename opens Renaming from anywhere, Close goes back to Closed from
///  anywhere, and RenameEdited outside Renaming changes nothing.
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
    /// The list of Connections is open, to change the one the Session runs on.
    Connections,
    /// The Session menu is open, with a field in place of Rename holding the name typed so far.
    Renaming(String),
}

/// Something the person did to a menu itself, rather than through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEvent {
    /// Opens the Session menu, or closes it if it is open.
    Toggle,
    /// Opens the list of Panel Types, or closes it if it is open.
    PanelTypes,
    /// Opens the list of Connections, or closes it if it is open.
    Connections,
    /// Closes the menu, as a click outside it does.
    Close,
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
            (MenuEvent::Toggle, Self::Closed | Self::PanelTypes | Self::Connections) => {
                Self::Session
            }
            (MenuEvent::Toggle | MenuEvent::Close, _)
            | (MenuEvent::PanelTypes, Self::PanelTypes)
            | (MenuEvent::Connections, Self::Connections) => Self::Closed,
            (MenuEvent::PanelTypes, _) => Self::PanelTypes,
            (MenuEvent::Connections, _) => Self::Connections,
            (MenuEvent::Rename, _) => Self::Renaming(name()),
            (MenuEvent::RenameEdited(edited), Self::Renaming(_)) => Self::Renaming(edited),
            (MenuEvent::RenameEdited(_), unchanged) => unchanged,
        }
    }

    /// Returns whether a part of the Session menu is open.
    pub fn session_open(&self) -> bool {
        matches!(self, Self::Session | Self::Renaming(_))
    }

    /// Returns whether this menu can only open in a Session View, which a Sessions List is not.
    pub fn needs_view(&self) -> bool {
        matches!(self, Self::Session | Self::Connections | Self::Renaming(_))
    }
}

/// What the menus offer for the Session on screen, or for an Empty Session View, which has no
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
    /// The absolute path to the Session's worktree, if it has one.
    pub worktree: Option<String>,
    /// The id to give the field the person renames the Session in, by which the window focuses
    /// it.
    pub rename: Id,
}

/// Which of the two Rebuild buttons can act now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebuildButtons {
    /// Neither button acts.
    None,
    /// Only the button that rebuilds the main checkout acts.
    Main,
    /// Both the button that rebuilds the main checkout and the one that rebuilds the Session's
    /// worktree act.
    Both,
}

impl RebuildButtons {
    /// Returns whether the button that rebuilds the main checkout acts.
    #[must_use]
    pub fn main(self) -> bool {
        matches!(self, Self::Main | Self::Both)
    }

    /// Returns whether the button that rebuilds the Session's worktree acts.
    #[must_use]
    pub fn worktree(self) -> bool {
        matches!(self, Self::Both)
    }
}

/// What a Session View's bar shows besides its menus, which the window decides from the
/// Session's state and the Running Harness.
pub struct Actions {
    /// Whether Interrupt can do anything now.
    pub interruptible: bool,
    /// Which of the two Rebuild buttons can do anything now. The worktree button is off for a
    /// Session that works in the main checkout, which has no worktree.
    pub rebuild: RebuildButtons,
    /// Whether the Session is a Scratch Session, which the bar says beside its Connection.
    pub scratch: bool,
}

/// Draws the bar across the top of a Session View, with `menu` open in it. The first row has
/// the Panel Type dropdown, the button that opens the Session menu, drawn as pressed while that
/// menu is open, the Interrupt button, and at the right end a Connection dropdown named after
/// `current` behind a `Connection:` label, with the word `scratch` beside it for a Scratch
/// Session. The second row has the buttons that rebuild the Session's worktree or the main
/// checkout, so that the wider Connection dropdown still has room.
pub fn session_bar<'a>(
    menu: &Menu,
    current: Option<&'a str>,
    actions: &Actions,
) -> Element<'a, Message> {
    let toggle = opener(
        "Session",
        menu.session_open(),
        Message::Menu(MenuEvent::Toggle),
    );
    let connection = opener(
        current.unwrap_or("..."),
        *menu == Menu::Connections,
        Message::Menu(MenuEvent::Connections),
    );
    let connection = row![text("Connection:"), connection]
        .spacing(HALF_SPACING)
        .align_y(Vertical::Center);
    let interrupt =
        button("Interrupt").on_press_maybe(actions.interruptible.then_some(Message::Interrupt));
    let scratch = actions.scratch.then(|| text("scratch"));
    let top = row![
        type_button(PanelType::SessionView, menu),
        toggle,
        interrupt,
        space::horizontal(),
        connection,
        scratch,
        copy_layout_button(),
    ]
    .spacing(HALF_SPACING)
    .align_y(Vertical::Center);
    let rebuild_worktree = button("Rebuild worktree").on_press_maybe(
        actions
            .rebuild
            .worktree()
            .then_some(Message::RebuildWorktree),
    );
    let rebuild_main = button("Rebuild main")
        .on_press_maybe(actions.rebuild.main().then_some(Message::RebuildMain));
    let rebuilds = row![rebuild_worktree, rebuild_main]
        .spacing(HALF_SPACING)
        .align_y(Vertical::Center);
    bar_column(column![top, rebuilds].spacing(HALF_SPACING))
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
        space::horizontal(),
        copy_layout_button(),
    ])
}

/// Draws the bar across the top of a `CodingDemo`, with `menu` open in it: only the Panel Type
/// dropdown, since the panel is a testbed with nothing else to offer.
pub fn demo_bar(menu: &Menu) -> Element<'static, Message> {
    bar(row![
        type_button(PanelType::CodingDemo, menu),
        space::horizontal(),
        copy_layout_button(),
    ])
}

/// Draws the bar across the top of a Build Info panel, with `menu` open in it: only the Panel
/// Type dropdown, since the panel has nothing else to offer.
pub fn build_info_bar(menu: &Menu) -> Element<'static, Message> {
    bar(row![
        type_button(PanelType::BuildInfo, menu),
        space::horizontal()
    ])
}

/// Draws `items` as a bar across the top of a Content Panel.
fn bar(items: Row<'_, Message>) -> Element<'_, Message> {
    let items = items.spacing(HALF_SPACING).align_y(Vertical::Center);
    container(items)
        .style(theme::panel)
        .width(Fill)
        .padding([HALF_SPACING, SPACING])
        .clip(true)
        .into()
}

/// Draws `items` as a taller bar across the top of a Content Panel, for a bar with two rows.
fn bar_column(items: Column<'_, Message>) -> Element<'_, Message> {
    container(items)
        .style(theme::panel)
        .width(Fill)
        .padding([HALF_SPACING, SPACING])
        .clip(true)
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

/// Draws the button that copies a report of the Layout to the clipboard, which every Content
/// Panel's bar shows at its right end.
fn copy_layout_button() -> Element<'static, Message> {
    button("Copy layout")
        .style(theme::quiet)
        .on_press(Message::CopyLayout)
        .into()
}

/// Draws a button in a bar that opens a part of the menu by sending `message`, drawn as pressed
/// while that part is `open`.
fn opener(label: &str, open: bool, message: Message) -> Element<'_, Message> {
    let label = row![
        text(label).wrapping(Wrapping::None),
        Text::from(Icon::ChevronDown)
    ]
    .spacing(HALF_SPACING)
    .align_y(Vertical::Center);
    let style = if open { button::primary } else { theme::quiet };
    button(label).style(style).on_press(message).into()
}

/// Draws whatever menu of a Session View is open, to hang from the bar over the transcript.
/// While no menu is open, it is empty space, which keeps its place in the window.
pub fn dropdown<'a>(menu: &'a Menu, offer: &Offer<'_>) -> Element<'a, Message> {
    match menu {
        Menu::Closed => space().into(),
        Menu::PanelTypes => panel_types(PanelType::SessionView),
        Menu::Session => session_menu(offer, None),
        Menu::Connections => connections(offer),
        Menu::Renaming(name) => session_menu(offer, Some(name)),
    }
}

/// Draws whatever part of a Sessions List's menu is open, to hang from the bar over the list:
/// the list of Panel Types, or empty space that keeps its place in the window.
pub fn list_dropdown(menu: &Menu) -> Element<'static, Message> {
    types_or_space(menu, PanelType::SessionsList)
}

/// Draws whatever part of a `CodingDemo`'s menu is open, to hang from the bar over the file: the
/// list of Panel Types, or empty space that keeps its place in the window.
pub fn demo_dropdown(menu: &Menu) -> Element<'static, Message> {
    types_or_space(menu, PanelType::CodingDemo)
}

/// Draws whatever part of a Build Info panel's menu is open, to hang from the bar over the
/// facts: the list of Panel Types, or empty space that keeps its place in the window.
pub fn build_info_dropdown(menu: &Menu) -> Element<'static, Message> {
    types_or_space(menu, PanelType::BuildInfo)
}

/// Draws the list of Panel Types if `menu` has it open in the Content Panel whose Panel Type is
/// `current`, or empty space that keeps its place in the window.
fn types_or_space(menu: &Menu, current: PanelType) -> Element<'static, Message> {
    if *menu == Menu::PanelTypes {
        panel_types(current)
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
    let copy_worktree_path = offer
        .worktree
        .as_ref()
        .map(|path| Message::CopyWorktreePath(path.clone()));
    let items = column![
        item("New", Some(Message::NewSession)),
        item("New in main checkout", Some(Message::NewMainSession)),
        item("New scratch", Some(Message::NewScratchSession)),
        rename,
        item("Copy worktree path", copy_worktree_path),
        item("Archive", archive),
    ];
    panel(items)
}

/// Draws the Connection dropdown's list of Connections, with a check mark on the one the Session
/// runs on.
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
        .padding(HALF_SPACING)
        .width(WIDTH)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_spacing_is_half_of_spacing() {
        assert_eq!(HALF_SPACING, SPACING / 2.0);
    }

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
        assert_eq!(after([MenuEvent::Connections]), Menu::Connections);
        assert_eq!(
            after([MenuEvent::Connections, MenuEvent::Connections]),
            Menu::Closed
        );
    }

    #[test]
    fn the_list_of_panel_types_opens_closes_and_gives_way_to_the_other_menus() {
        assert_eq!(after([MenuEvent::PanelTypes]), Menu::PanelTypes);
        let twice = [MenuEvent::PanelTypes, MenuEvent::PanelTypes];
        assert_eq!(after(twice), Menu::Closed);
        let closed = [MenuEvent::PanelTypes, MenuEvent::Close];
        assert_eq!(after(closed), Menu::Closed);
        let session = [MenuEvent::PanelTypes, MenuEvent::Toggle];
        assert_eq!(after(session), Menu::Session);
        let connections = [MenuEvent::PanelTypes, MenuEvent::Connections];
        assert_eq!(after(connections), Menu::Connections);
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

    /// Asserts that `ui` has sent only the message that copies the Layout, from a bar's Copy
    /// layout button.
    fn copies_layout(ui: iced_test::Simulator<'_, Message>) {
        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            matches!(messages.as_slice(), [Message::CopyLayout]),
            "{messages:?}"
        );
    }

    #[test]
    fn every_bar_copies_the_layout() {
        let actions = Actions {
            interruptible: false,
            rebuild: RebuildButtons::None,
            scratch: false,
        };

        let mut session = iced_test::simulator(session_bar(&Menu::Closed, None, &actions));
        let _ = session.click("Copy layout").unwrap();
        copies_layout(session);

        let mut list = iced_test::simulator(list_bar(&Menu::Closed));
        let _ = list.click("Copy layout").unwrap();
        copies_layout(list);

        let mut demo = iced_test::simulator(demo_bar(&Menu::Closed));
        let _ = demo.click("Copy layout").unwrap();
        copies_layout(demo);
    }

    #[test]
    fn the_opener_keeps_its_chevron_half_a_spacing_from_its_label() {
        let mut ui = iced_test::simulator(opener(
            "Connection",
            false,
            Message::Menu(MenuEvent::Connections),
        ));
        let label = drawn(&mut ui, "Connection");
        let chevron = drawn(&mut ui, &char::from(Icon::ChevronDown).to_string());
        let gap = chevron.x - (label.x + label.width);

        assert!(
            (gap - 5.0).abs() < 1.0,
            "the chevron should sit half a spacing from its label: {label:?} {chevron:?}"
        );
    }

    #[test]
    fn the_session_bar_puts_its_controls_before_a_labeled_connection_dropdown() {
        let actions = Actions {
            interruptible: true,
            rebuild: RebuildButtons::Both,
            scratch: false,
        };
        let mut ui = iced_test::simulator(session_bar(&Menu::Closed, Some("anthropic"), &actions));

        let connection = drawn(&mut ui, "Connection:");
        let name = drawn(&mut ui, "anthropic");
        let interrupt = drawn(&mut ui, "Interrupt");
        let rebuild_worktree = drawn(&mut ui, "Rebuild worktree");
        let rebuild_main = drawn(&mut ui, "Rebuild main");
        assert!(interrupt.y < rebuild_worktree.y);
        assert!(rebuild_worktree.x < rebuild_main.x);
        assert!(connection.x < name.x);
        let gap = name.x - (connection.x + connection.width);
        assert!(gap > SPACING && gap < SPACING * 2.0);
    }

    #[test]
    fn the_list_of_panel_types_marks_the_one_the_content_panel_has() {
        let check = char::from(Icon::Check).to_string();
        let offer = Offer {
            archivable: false,
            renamable: false,
            connections: Vec::new(),
            current: None,
            worktree: None,
            rename: Id::new("rename"),
        };
        let lists = [
            (PanelType::SessionsList, list_dropdown(&Menu::PanelTypes)),
            (PanelType::SessionView, dropdown(&Menu::PanelTypes, &offer)),
            (PanelType::CodingDemo, demo_dropdown(&Menu::PanelTypes)),
            (PanelType::BuildInfo, build_info_dropdown(&Menu::PanelTypes)),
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
        let open = [Menu::Session, Menu::Renaming("x".into())];
        assert!(open.iter().all(Menu::session_open));
        let closed = [Menu::Closed, Menu::PanelTypes, Menu::Connections];
        assert!(closed.iter().all(|menu| !menu.session_open()));
    }

    #[test]
    fn the_session_connection_and_renaming_menus_need_a_session_view() {
        let needed = [Menu::Session, Menu::Connections, Menu::Renaming("x".into())];
        assert!(needed.iter().all(Menu::needs_view));
        let not_needed = [Menu::Closed, Menu::PanelTypes];
        assert!(not_needed.iter().all(|menu| !menu.needs_view()));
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

    #[test]
    fn the_session_menu_copies_the_worktree_path_when_there_is_one() {
        let offer = Offer {
            archivable: false,
            renamable: false,
            connections: Vec::new(),
            current: None,
            worktree: Some("/work/1".into()),
            rename: Id::new("rename"),
        };
        let mut ui = iced_test::simulator(dropdown(&Menu::Session, &offer));

        let _ = ui.click("Copy worktree path").unwrap();

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            matches!(messages.as_slice(), [Message::CopyWorktreePath(path)] if path == "/work/1"),
            "{messages:?}"
        );
    }

    #[test]
    fn the_session_menu_has_no_worktree_path_to_copy_without_a_worktree() {
        let offer = Offer {
            archivable: false,
            renamable: false,
            connections: Vec::new(),
            current: None,
            worktree: None,
            rename: Id::new("rename"),
        };
        let mut ui = iced_test::simulator(dropdown(&Menu::Session, &offer));

        let _ = ui.click("Copy worktree path").unwrap();

        assert!(ui.into_messages().next().is_none());
    }
}
