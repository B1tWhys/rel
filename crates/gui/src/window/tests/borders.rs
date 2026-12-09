//! Tests of dragging the border between two Panels of a Split Panel with the mouse.

use iced::advanced::clipboard::Null;
use iced_test::runtime::user_interface;

use super::*;

/// Returns the room of the window's Content Panels in a window of the size the simulator draws,
/// 1024 by 768 logical pixels, from the top left corner of the area the Layout fills.
fn rooms(window: &Window) -> Vec<Rect> {
    let area = euclid::rect(0.0, 0.0, 1024.0 - 2.0 * SPACING, 768.0 - 2.0 * SPACING);
    let placed = window.layout.place(room(area)).into_iter();
    placed.map(|placed| placed.rect).collect()
}

/// Returns the middle of the border after the first Content Panel of `window`, in the window,
/// at the height or from the left edge `across` it.
pub(super) fn on_border(window: &Window, across: f32) -> iced::Point {
    let [first, second, ..] = rooms(window)[..] else {
        panic!("two Content Panels should be placed");
    };
    let middle = |end: f32| end + SPACING / 2.0 + SPACING;
    if second.origin.x > first.origin.x {
        iced::Point::new(middle(first.max_x()), across)
    } else {
        iced::Point::new(across, middle(first.max_y()))
    }
}

/// Returns the shape the pointer takes at `at` over `window`.
pub(super) fn cursor_at(window: &Window, at: iced::Point) -> mouse::Interaction {
    let mut shape = mouse::Interaction::None;
    let _ = Frames::new(at).frame(window, |ui, renderer, cursor| {
        let cursor = mouse::Cursor::Available(cursor);
        let (state, _) = ui.update(&[], cursor, renderer, &mut Null, &mut Vec::new());
        if let user_interface::State::Updated {
            mouse_interaction, ..
        } = state
        {
            shape = mouse_interaction;
        }
        Vec::new()
    });
    shape
}

/// The mouse event of the pointer moving to `position`.
fn moved(position: iced::Point) -> iced::Event {
    iced::Event::Mouse(mouse::Event::CursorMoved { position })
}

/// The mouse event of the left button going down.
const PRESS: iced::Event = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));

/// The mouse event of the left button coming up.
const RELEASE: iced::Event = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

#[tokio::test]
async fn the_pointer_shows_which_way_a_border_moves() {
    let (_dir, mut window) = window(vec![]);
    let between = on_border(&window, 300.0);
    assert_eq!(
        cursor_at(&window, between),
        mouse::Interaction::ResizingHorizontally
    );
    let over_list = iced::Point::new(between.x - 50.0, 300.0);
    assert_ne!(
        cursor_at(&window, over_list),
        mouse::Interaction::ResizingHorizontally
    );

    window.layout.toggle_split();
    assert_eq!(
        cursor_at(&window, on_border(&window, 300.0)),
        mouse::Interaction::ResizingVertically
    );
}

#[tokio::test]
async fn dragging_a_border_moves_it_with_the_pointer_until_the_release() {
    let (_dir, mut window) = window(vec![]);
    let focused = window.layout.focused();
    let [list, view] = rooms(&window)[..] else {
        panic!("two Content Panels should be placed");
    };
    let start = on_border(&window, 300.0);

    let mut ui = simulator(window.view());
    ui.point_at(start);
    let _ = ui.simulate([PRESS, moved(start + iced::Vector::new(100.0, 40.0))]);
    ui.point_at(iced::Point::new(900.0, 700.0));
    let _ = ui.simulate([RELEASE, moved(iced::Point::new(900.0, 700.0))]);
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(
        matches!(messages[..], [Message::Resize { .. }, Message::Resized]),
        "{messages:?}"
    );
    for message in messages {
        let _ = window.update(message);
    }

    let [dragged_list, dragged_view] = rooms(&window)[..] else {
        panic!("two Content Panels should be placed");
    };
    assert!((dragged_list.size.width - list.size.width - 100.0).abs() < 0.01);
    assert!((dragged_view.size.width - view.size.width + 100.0).abs() < 0.01);
    assert_eq!(window.layout.focused(), focused);
}

#[tokio::test]
async fn a_press_on_a_border_reaches_no_content_panel() {
    let (_dir, window) = window(vec![]);
    let mut ui = simulator(window.view());

    ui.point_at(on_border(&window, 300.0));
    let statuses = ui.simulate([PRESS, RELEASE]);
    assert!(
        statuses
            .iter()
            .all(|status| *status == iced::event::Status::Captured),
        "{statuses:?}"
    );
    ui.point_at(iced::Point::new(SPACING / 2.0, 300.0));
    let outside = ui.simulate([PRESS, RELEASE]);
    assert!(
        outside
            .iter()
            .all(|status| *status == iced::event::Status::Ignored),
        "a press outside the Layout grabs nothing: {outside:?}"
    );
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(
        matches!(messages[..], [Message::Resized]),
        "the press sent {messages:?}"
    );
}
