//! Tests of the cursor of a focused Sessions List: where it starts, how keys move it and choose a
//! Session, how it follows the list as the list changes, and that the keys meant for it reach it
//! and no prompt or nvim.

use iced::keyboard::Modifiers;
use iced::widget::text_editor::{Action, Edit};

use super::empty::launched;
use super::layout_keys::{performed, shape};
use super::sessions::summary;
use super::vim::{press, vim_window};
use super::*;
use crate::layout::Direction;
use crate::test_support::TestSessions;

/// Returns the first Content Panel of `window`, which is its Sessions List in these tests.
fn list(window: &Window) -> PanelId {
    window.layout.contents()[0].0
}

/// Returns the id of the Session the cursor of the Sessions List `panel` rests on, or nothing
/// if it has no cursor.
fn cursor_of(window: &Window, panel: PanelId) -> Option<String> {
    let listed = window.layout.content(panel)?.listed()?;
    Some(listed.cursor.as_ref()?.session().to_owned())
}

/// Opens a window on Session 1, with Sessions 2 and 3 stored, which have waited 30 and 20
/// seconds, so that the Sessions List lists 2, 3 and then 1, the one on screen. The Session
/// that a choice of 2 opens has a model that replies "from two".
fn three_listed() -> (TempDir, Window) {
    listed_after(30, 20)
}

/// Opens a window as [`three_listed`] does, with Sessions 2 and 3 waiting `second` and `third`
/// seconds. Sessions that waited the same time are listed in that order too.
fn listed_after(second: u64, third: u64) -> (TempDir, Window) {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    ready.stored = vec![
        summary(dir.path(), "2", second),
        summary(dir.path(), "3", third),
    ];
    let mut sessions = TestSessions::new(dir.path());
    sessions.scripts.push_back(vec![Ok(reply("from two"))]);
    ready.sessions = Box::new(sessions);
    (dir, Window::open(ready))
}

/// Has `window` act on `key`, pressed with no modifier while a Sessions List has focus, as the
/// subscription passes it on, returning what iced should do next.
fn pressed_in_list(window: &mut Window, key: Key) -> Task<Message> {
    let message = in_list(&press(key, Modifiers::empty())).expect("a key the list hears");
    window.update(message)
}

/// Returns the key that types `letter`.
fn letter(letter: &str) -> Key {
    Key::Character(letter.into())
}

#[tokio::test]
async fn a_sessions_list_has_a_cursor_only_while_it_has_focus_starting_on_the_highlighted_one() {
    let (_dir, mut window) = three_listed();
    let list = list(&window);
    assert_eq!(cursor_of(&window, list), None);

    let _ = window.update(Message::FocusClose(list));
    assert_eq!(cursor_of(&window, list).as_deref(), Some("1"));
    let _ = pressed_in_list(&mut window, letter("k"));
    assert_eq!(cursor_of(&window, list).as_deref(), Some("3"));

    let _ = window.update(Message::Layout(LayoutKey::Focus(Direction::Right)));
    assert_eq!(cursor_of(&window, list), None);
    let _ = window.update(Message::Layout(LayoutKey::Focus(Direction::Left)));
    assert_eq!(
        cursor_of(&window, list).as_deref(),
        Some("1"),
        "starts over"
    );
}

#[tokio::test]
async fn with_no_session_highlighted_the_cursor_starts_on_the_first_row() {
    let (_dir, mut window, _) = launched(|dir, ready, _| {
        ready.stored = vec![summary(dir, "3", 20), summary(dir, "2", 30)];
    });
    let list = list(&window);

    let _ = window.update(Message::FocusClose(list));

    assert_eq!(cursor_of(&window, list).as_deref(), Some("2"));
}

#[tokio::test]
async fn j_k_and_the_arrow_keys_move_the_cursor_and_stop_at_the_ends() {
    let (_dir, mut window) = three_listed();
    let list = list(&window);
    let _ = window.update(Message::FocusClose(list));

    let steps = [
        (letter("j"), "1"),
        (letter("k"), "3"),
        (Key::Named(Named::ArrowUp), "2"),
        (letter("k"), "2"),
        (Key::Named(Named::ArrowDown), "3"),
        (letter("j"), "1"),
    ];
    for (key, session) in steps {
        let shown = format!("{key:?}");
        let _ = pressed_in_list(&mut window, key);
        assert_eq!(
            cursor_of(&window, list).as_deref(),
            Some(session),
            "{shown}"
        );
    }
}

#[tokio::test]
async fn return_gives_focus_to_the_session_view_of_the_session_under_the_cursor() {
    let (_dir, mut window) = three_listed();
    let _ = window.update(Message::FocusClose(list(&window)));

    let _ = pressed_in_list(&mut window, Key::Named(Named::Enter));

    assert_eq!(shape(&window), "h[list 1*]");
}

#[tokio::test]
async fn return_shows_the_session_in_an_empty_session_view_that_had_focus_last() {
    let (_dir, mut window, _) = launched(|dir, ready, _| {
        ready.stored = vec![summary(dir, "2", 30)];
    });
    let _ = window.update(Message::FocusClose(list(&window)));

    let _ = pressed_in_list(&mut window, Key::Named(Named::Enter));

    assert_eq!(shape(&window), "h[list 2*]");
    assert!(window.view_ref().has_agent());
}

#[tokio::test]
async fn return_opens_a_session_view_beside_the_one_that_had_focus_last() {
    let (_dir, mut window) = three_listed();
    let _ = window.update(Message::FocusClose(list(&window)));
    let _ = pressed_in_list(&mut window, letter("k"));

    let _ = pressed_in_list(&mut window, Key::Named(Named::Enter));

    assert_eq!(shape(&window), "h[list 1 3*]");
    assert_eq!(window.view_ref().id(), "3");
}

#[tokio::test]
async fn two_sessions_lists_keep_cursors_of_their_own() {
    let (_dir, mut window) = three_listed();
    let first = list(&window);
    let _ = window.update(Message::NewSession);
    let second = window.recent_unstarted().unwrap();
    let change = Message::ChangePanelType(PanelType::SessionsList);
    let _ = window.update(Message::In(second, Box::new(change)));
    assert_eq!(shape(&window), "h[list 1 list*]");

    let _ = pressed_in_list(&mut window, letter("k"));
    assert_eq!(cursor_of(&window, second).as_deref(), Some("3"));
    let _ = window.update(Message::FocusClose(first));
    let _ = pressed_in_list(&mut window, letter("k"));
    let _ = pressed_in_list(&mut window, letter("k"));

    assert_eq!(cursor_of(&window, first).as_deref(), Some("2"));
    let _ = window.update(Message::FocusClose(second));
    assert_eq!(cursor_of(&window, second).as_deref(), Some("1"));
}

#[tokio::test]
async fn the_cursor_stays_on_its_session_as_the_list_reorders() {
    let (_dir, mut window) = three_listed();
    let _ = window.update(Message::Show("2".into()));
    let list = list(&window);
    let _ = window.update(Message::FocusClose(list));
    assert_eq!(cursor_of(&window, list).as_deref(), Some("2"));
    assert_eq!(window.listing().rows[0].id, "2");

    // A Session at work is listed after every Session that waits for the person.
    let _ = send(&mut window, "go");

    assert_eq!(window.listing().rows[2].id, "2");
    assert_eq!(cursor_of(&window, list).as_deref(), Some("2"));
    let _ = pressed_in_list(&mut window, letter("k"));
    assert_eq!(cursor_of(&window, list).as_deref(), Some("1"));
}

#[tokio::test]
async fn the_cursor_moves_to_the_nearest_row_when_its_session_goes() {
    let (_dir, mut window) = three_listed();
    let list = list(&window);
    let _ = window.update(Message::FocusClose(list));
    let _ = pressed_in_list(&mut window, letter("k"));
    assert_eq!(cursor_of(&window, list).as_deref(), Some("3"));

    // Archiving needs a Session View with focus, so the Session goes as archiving takes it.
    window.views.retain(|view| view.id() != "3");
    let _ = window.update(Message::Tick);

    assert_eq!(cursor_of(&window, list).as_deref(), Some("1"));
}

#[tokio::test]
async fn keys_reach_a_focused_sessions_list_and_never_nvim() {
    let (_dir, mut window) = vim_window(vec![]);
    assert_eq!(window.key_route(), KeyRoute::Nvim);

    let left = press(Key::Character("h".into()), Modifiers::ALT);
    let _ = window.update(Message::Key(left));
    assert_eq!(window.key_route(), KeyRoute::List);
    let list = list(&window);
    let open = Message::Menu(MenuEvent::PanelTypes);
    let _ = window.update(Message::In(list, Box::new(open)));
    assert_eq!(window.key_route(), KeyRoute::Window, "the dropdown is open");
    let _ = window.update(Message::Menu(MenuEvent::Close));
    assert_eq!(window.key_route(), KeyRoute::List);

    let _ = window.update(Message::Layout(LayoutKey::Focus(Direction::Right)));
    assert_eq!(window.key_route(), KeyRoute::Nvim);
}

#[tokio::test]
async fn the_list_in_an_empty_session_view_has_no_cursor_and_hears_no_keys() {
    let (_dir, mut window, _) = launched(|dir, ready, _| {
        ready.stored = vec![summary(dir, "2", 30)];
    });

    assert_eq!(window.key_route(), KeyRoute::Window);
    let _ = window.update(Message::ListKey(ListKey::Choose));

    assert_eq!(shape(&window), "h[list new*]");
    assert_eq!(cursor_of(&window, list(&window)), None);
}

#[tokio::test]
async fn a_plain_prompt_never_types_a_key_meant_for_a_focused_sessions_list() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);

    let mut ui = simulator(window.view());
    let _ = ui.click(iced::widget::Id::new(PROMPT)).unwrap();
    ui.point_at(iced::Point::new(100.0, 600.0));
    let _ = ui.simulate([
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    let _ = ui.typewrite("j");
    let messages: Vec<_> = ui.into_messages().collect();

    let typed = |message: &Message| matches!(message, Message::In(_, inner) if matches!(**inner, Message::Edit(Action::Edit(Edit::Insert(_)))));
    assert!(!messages.iter().any(typed), "{messages:?}");
    for message in messages {
        let _ = window.update(message);
    }
    assert_eq!(window.focused_list(), Some(list));
}

#[tokio::test]
async fn layout_keys_and_shortcuts_work_with_a_sessions_list_focused() {
    let (_dir, mut window) = window(vec![]);
    let _ = window.update(Message::FocusClose(list(&window)));

    let new = in_list(&press(Key::Character("n".into()), Modifiers::COMMAND));
    let _ = window.update(new.expect("a shortcut"));
    assert_eq!(shape(&window), "h[list 1 new*]");
    let _ = window.update(Message::FocusClose(list(&window)));
    let right = in_list(&press(Key::Character("l".into()), Modifiers::ALT));
    let _ = window.update(right.expect("a Layout key"));

    assert_eq!(shape(&window), "h[list 1* new]");
}

#[tokio::test]
async fn the_list_scrolls_to_keep_the_cursor_in_view() {
    let (_dir, mut window, _) = launched(|dir, ready, _| {
        let ids = (2..32_u64).map(|id| summary(dir, &id.to_string(), 100 - id));
        ready.stored = ids.collect();
    });
    let mut frames = Frames::new(iced::Point::ORIGIN);
    frames.resize(iced::Size::new(480.0, 320.0));
    let _ = window.update(Message::FocusClose(list(&window)));
    let scrolled = |frames: &mut Frames, window: &Window| {
        let (_, remembered) = frames.frame(window, |_, _, _| Vec::new());
        remembered.list.expect("the Sessions List should be drawn")
    };
    assert_eq!(scrolled(&mut frames, &window), 0.0);

    for _ in 0..20 {
        let task = pressed_in_list(&mut window, letter("j"));
        performed(&mut frames, &window, task).await;
    }
    let down = scrolled(&mut frames, &window);
    assert!(down > 0.0, "the list should scroll down with the cursor");
    let task = pressed_in_list(&mut window, letter("k"));
    performed(&mut frames, &window, task).await;
    assert_eq!(
        scrolled(&mut frames, &window),
        down,
        "row 19 is still in view"
    );

    for _ in 0..19 {
        let task = pressed_in_list(&mut window, letter("k"));
        performed(&mut frames, &window, task).await;
    }
    assert_eq!(scrolled(&mut frames, &window), 0.0);
}

#[tokio::test]
async fn the_row_under_the_cursor_is_drawn_apart_from_the_others() {
    // Every row says how long its Session has waited, so they all start at none, which keeps
    // what the rows say the same from one picture to the next.
    let (_dir, mut window) = listed_after(0, 0);
    let mut frames = Frames::new(iced::Point::ORIGIN);
    frames.resize(iced::Size::new(480.0, 320.0));
    let _ = window.update(Message::FocusClose(list(&window)));

    let on_highlighted = frames.picture(&window);
    let _ = pressed_in_list(&mut window, letter("k"));
    let on_another = frames.picture(&window);
    let _ = pressed_in_list(&mut window, letter("j"));

    assert!(on_another != on_highlighted, "the cursor moved");
    assert!(frames.picture(&window) == on_highlighted, "and came back");
}
