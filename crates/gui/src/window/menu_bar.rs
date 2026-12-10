//! The Menu Bar Panel Type: a fixed-height bar of top-level menus, whose open menu hangs below
//! the bar as an overlay so that it spills out of the Panel's own box and over the Panels below.
//!
//! The bar has no body. Its height is whatever its two pick lists and the bar's padding make it,
//! and a Layout that gives the Panel more room leaves the rest empty. The Panel Type pick list
//! changes the Panel to another Panel Type, as the dropdown in every Content Panel's bar does.
//! The File menu pick list holds the window's top-level actions. Both open as iced overlays and
//! close when an item is chosen or the person clicks outside them. Each pick list tells the
//! window when it opens and closes, so the window's menu state stays in step.

use iced::widget::{container, pick_list, row, space};
use iced::{Element, Fill, Padding};

use super::content::PanelType;
use super::menu::MenuEvent;
use super::{Message, SPACING};
use crate::theme;

/// The choices the File menu offers, in the order they are listed.
const FILE_ITEMS: [&str; 2] = ["Copy layout", "Quit"];

/// Returns the message that choosing `item` from the File menu sends.
fn file_action(item: &str) -> Message {
    match item {
        "Copy layout" => Message::CopyLayout,
        "Quit" => Message::CloseRequested,
        _ => unreachable!("the File menu has no other items"),
    }
}

/// Returns the top and bottom padding of a Menu Bar's bar, in logical pixels.
fn bar_padding() -> [f32; 2] {
    [SPACING / 2.0, SPACING]
}

/// Returns the padding of each pick list in a Menu Bar's bar, in logical pixels. It is half of
/// [`SPACING`] on every side, so that the pick list's handle sits as close to its label as the
/// chevron of a bar's other buttons.
fn pick_list_padding() -> Padding {
    Padding::new(SPACING / 2.0)
}

/// Returns the room between a Menu Bar's pick lists, in logical pixels.
fn pick_list_spacing() -> f32 {
    SPACING / 2.0
}

/// Draws a Menu Bar: a bar with the Panel Type pick list and the File menu pick list.
pub fn view() -> Element<'static, Message> {
    let panel_types = pick_list(
        PanelType::ALL.as_slice(),
        Some(PanelType::MenuBar),
        Message::ChangePanelType,
    )
    .style(theme::menu_bar_pick_list)
    .menu_style(theme::menu_overlay)
    .padding(pick_list_padding())
    .on_open(Message::Menu(MenuEvent::PanelTypes))
    .on_close(Message::Menu(MenuEvent::Close));
    let file = pick_list(FILE_ITEMS.as_slice(), None::<&str>, file_action)
        .placeholder("File")
        .style(theme::menu_bar_pick_list)
        .menu_style(theme::menu_overlay)
        .padding(pick_list_padding())
        .on_open(Message::Menu(MenuEvent::File))
        .on_close(Message::Menu(MenuEvent::Close));
    container(row![panel_types, file, space::horizontal()].spacing(pick_list_spacing()))
        .style(theme::panel)
        .width(Fill)
        .padding(bar_padding())
        .into()
}

#[cfg(test)]
mod tests {
    use iced::mouse;
    use iced_test::simulator;

    use super::*;

    /// Has `ui` click at `point`, as the person would with the mouse.
    fn click(ui: &mut iced_test::Simulator<'_, Message>, point: iced::Point) {
        ui.point_at(point);
        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    }

    #[test]
    fn clicking_the_panel_type_pick_list_opens_the_panel_types() {
        let mut ui = simulator(view());
        click(&mut ui, iced::Point::new(20.0, 12.0));

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::Menu(MenuEvent::PanelTypes))),
            "{messages:?}"
        );
    }

    #[test]
    fn clicking_the_file_pick_list_opens_the_file_menu() {
        let mut ui = simulator(view());
        click(&mut ui, iced::Point::new(200.0, 12.0));

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::Menu(MenuEvent::File))),
            "{messages:?}"
        );
    }

    #[test]
    fn each_file_item_sends_its_action() {
        assert!(matches!(file_action("Copy layout"), Message::CopyLayout));
        assert!(matches!(file_action("Quit"), Message::CloseRequested));
    }

    #[test]
    fn the_bar_has_the_spacing_around_it() {
        assert_eq!(bar_padding(), [SPACING / 2.0, SPACING]);
    }

    #[test]
    fn the_pick_lists_have_half_spacing_padding() {
        assert_eq!(pick_list_padding(), Padding::new(SPACING / 2.0));
    }

    #[test]
    fn the_pick_lists_have_half_spacing_between_them() {
        assert_eq!(pick_list_spacing(), SPACING / 2.0);
    }
}
