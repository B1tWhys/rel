//! The Menu Bar Panel Type: a fixed-height bar of top-level menus, whose open menu hangs below
//! the bar as an overlay so that it spills out of the Panel's own box and over the Panels below.
//!
//! The bar has no body. Its height is whatever the File menu's button and the bar's padding make
//! it, and a Layout that gives the Panel more room leaves the rest empty. The File menu is a
//! `pick_list`, which opens as an iced overlay and closes when an item is chosen or the person
//! clicks outside it. The pick list tells the window when it opens and closes, so the window's
//! menu state stays in step.

use iced::widget::{container, pick_list, row, space};
use iced::{Element, Fill};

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

/// Draws a Menu Bar: a bar whose File menu opens as a pick list overlay.
pub fn view() -> Element<'static, Message> {
    let file = pick_list(FILE_ITEMS.as_slice(), None::<&str>, file_action)
        .placeholder("File")
        .style(theme::menu_bar_pick_list)
        .menu_style(theme::menu_overlay)
        .on_open(Message::Menu(MenuEvent::File))
        .on_close(Message::Menu(MenuEvent::Close));
    container(row![file, space::horizontal()])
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

    #[test]
    fn clicking_the_bar_opens_the_file_menu() {
        let mut ui = simulator(view());
        ui.point_at(iced::Point::new(20.0, 12.0));
        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);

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
}
