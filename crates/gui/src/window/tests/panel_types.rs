//! Tests of the bar every Content Panel has and the dropdown at its left end: changing a Content
//! Panel to another Panel Type in place, what the change keeps and what it lets go of, and that
//! opening the dropdown and changing a Panel Type leave every other Content Panel as it was.

use super::empty::launched;
use super::layout_keys::shape;
use super::*;

/// Returns the first Content Panel of `window`, which is its Sessions List in these tests.
fn list(window: &Window) -> PanelId {
    window.layout.contents()[0].0
}

/// Has `window` act on `message` as if it came from the Content Panel `panel`.
fn from(window: &mut Window, panel: PanelId, message: Message) -> Task<Message> {
    window.update(Message::In(panel, Box::new(message)))
}

/// Has `window` act on the person choosing `panel_type` from the dropdown of `panel`.
fn change(window: &mut Window, panel: PanelId, panel_type: PanelType) {
    let _ = from(window, panel, Message::ChangePanelType(panel_type));
}

/// Returns which part of the menu is open in the Content Panel `panel` of `window`.
fn menu_of(window: &Window, panel: PanelId) -> Menu {
    let content = window.layout.content(panel).expect("a Content Panel");
    content.menu().clone()
}

/// Returns the room the Layout of `window` gives the Content Panel `panel` in a window of a
/// fixed size, which shows the Panel's place and share.
fn rect_of(window: &Window, panel: PanelId) -> Rect {
    let area = euclid::rect(0.0, 0.0, 1000.0, 700.0);
    let placed = window.layout.place(room(area));
    let found = placed.into_iter().find(|placed| placed.id == panel);
    found.expect("the Content Panel should be placed").rect
}

#[tokio::test]
async fn every_content_panel_has_a_bar_whose_dropdown_names_its_panel_type() {
    let (_dir, window, _) = launched(|_, _, _| {});

    let mut ui = simulator(window.view());

    for shown in ["Sessions List", "New", "Session View", "Session"] {
        assert!(ui.find(shown).is_ok(), "{shown} should be in a bar");
    }
    assert!(ui.find("Sessions").is_err(), "the old heading is gone");
}

#[tokio::test]
async fn the_dropdown_opens_from_the_bar_and_a_click_outside_closes_it() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);

    interact(&mut window, |ui| {
        let _ = ui.click("Sessions List").unwrap();
    });
    assert_eq!(menu_of(&window, list), Menu::PanelTypes);
    assert_eq!(window.layout.focused(), Some(list));
    assert!(simulator(window.view()).find("Session View").is_ok());

    interact(&mut window, |ui| {
        ui.point_at(iced::Point::new(100.0, 600.0));
        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert_eq!(menu_of(&window, list), Menu::Closed);
}

#[tokio::test]
async fn the_session_menu_and_the_dropdown_take_turns_in_a_session_views_bar() {
    let (_dir, mut window) = window(vec![]);
    let view = window.panel_of("1").unwrap();

    let _ = from(&mut window, view, Message::Menu(MenuEvent::Toggle));
    assert_eq!(menu_of(&window, view), Menu::Session);
    let _ = from(&mut window, view, Message::Menu(MenuEvent::PanelTypes));
    assert_eq!(menu_of(&window, view), Menu::PanelTypes);
    let _ = from(&mut window, view, Message::Menu(MenuEvent::Toggle));
    assert_eq!(menu_of(&window, view), Menu::Session);
}

#[tokio::test]
async fn a_sessions_list_never_opens_the_session_menu() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);

    for event in [MenuEvent::Toggle, MenuEvent::Connections, MenuEvent::Rename] {
        let _ = from(&mut window, list, Message::Menu(event));
        assert_eq!(menu_of(&window, list), Menu::Closed);
    }
    let _ = send(&mut window, "/connection");
    assert_eq!(menu_of(&window, list), Menu::Closed);
}

#[tokio::test]
async fn choosing_a_session_closes_every_open_menu() {
    let (_dir, mut window) = window(vec![]);
    let (list, view) = (list(&window), window.panel_of("1").unwrap());
    let _ = from(&mut window, view, Message::Menu(MenuEvent::Toggle));
    let _ = from(&mut window, list, Message::Menu(MenuEvent::PanelTypes));

    let _ = from(&mut window, list, Message::Show("1".into()));

    assert_eq!(menu_of(&window, list), Menu::Closed);
    assert_eq!(menu_of(&window, view), Menu::Closed);
}

#[tokio::test]
async fn a_sessions_list_takes_its_preferred_width_once_the_window_is_sized() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);

    let _ = window.update(Message::WindowResized(iced::Size::new(1000.0, 700.0)));

    let area = window.last_area.get().unwrap();
    assert_eq!(area, euclid::rect(0.0, 0.0, 980.0, 680.0));
    let placed = window.layout.place(room(area));
    let rect = placed
        .into_iter()
        .find(|placed| placed.id == list)
        .unwrap()
        .rect;
    assert_eq!(rect.size.width, 260.0);
}

#[tokio::test]
async fn a_sessions_list_takes_its_preferred_width_before_the_window_is_sized() {
    let (_dir, window) = window(vec![]);
    let list = list(&window);

    let area = euclid::rect(0.0, 0.0, 1000.0, 700.0);
    let placed = window.layout.place(room(area));
    let rect = placed
        .into_iter()
        .find(|placed| placed.id == list)
        .unwrap()
        .rect;
    assert_eq!(rect.size.width, 260.0);
}

#[tokio::test]
async fn a_sessions_list_keeps_its_preferred_width_when_a_sibling_closes() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);
    let _ = window.update(Message::WindowResized(iced::Size::new(1000.0, 700.0)));

    let _ = window.update(Message::NewSession);
    let closed = window.layout.focused().unwrap();
    let _ = window.update(Message::Layout(LayoutKey::Close));

    let area = window.last_area.get().unwrap();
    let placed = window.layout.place(room(area));
    let rect = placed
        .into_iter()
        .find(|placed| placed.id == list)
        .unwrap()
        .rect;
    assert_eq!(rect.size.width, 260.0);
    assert!(window.layout.content(closed).is_none());
}

#[tokio::test]
async fn choosing_the_panel_type_a_content_panel_has_changes_nothing_but_closes_the_dropdown() {
    let (_dir, mut window, _) = launched(|_, _, _| {});
    for message in typed("kept") {
        let _ = window.update(message);
    }
    let (list, empty) = (list(&window), window.recent_unstarted().unwrap());

    for (panel, panel_type) in [
        (list, PanelType::SessionsList),
        (empty, PanelType::SessionView),
    ] {
        let _ = from(&mut window, panel, Message::Menu(MenuEvent::PanelTypes));
        change(&mut window, panel, panel_type);
        assert_eq!(menu_of(&window, panel), Menu::Closed, "{panel_type:?}");
    }

    assert_eq!(shape(&window), "h[list new*]");
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "kept");
}

#[tokio::test]
async fn a_session_view_changed_to_a_sessions_list_lets_its_session_run_on_and_keeps_its_room() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut reports = reports(&window);
    let _ = send(&mut window, "go");
    let view = window.panel_of("1").unwrap();
    let room = rect_of(&window, view);

    change(&mut window, view, PanelType::SessionsList);

    assert_eq!(shape(&window), "h[list list*]");
    assert_eq!(window.layout.focused(), Some(view));
    assert_eq!(window.layout.contents()[1].0, view);
    assert_eq!(rect_of(&window, view), room);
    assert!(window.on_screen().is_none());
    assert!(window.views[0].state().in_turn());
    let _ = until_turn_ends_on(&mut window, &mut reports).await;
    assert_eq!(window.views.len(), 1);

    let _ = from(&mut window, view, Message::Show("1".into()));
    assert_eq!(shape(&window), "h[list list 1*]");
    assert_eq!(blocks(&window).last(), Some(&Block::Reply("done".into())));
}

#[tokio::test]
async fn an_empty_session_view_changed_to_a_sessions_list_loses_its_draft_and_creates_nothing() {
    let (_dir, mut window, done) = launched(|_, _, _| {});
    for message in typed("half a thought") {
        let _ = window.update(message);
    }
    let empty = window.recent_unstarted().unwrap();
    let room = rect_of(&window, empty);

    change(&mut window, empty, PanelType::SessionsList);
    assert_eq!(shape(&window), "h[list list*]");
    assert_eq!(rect_of(&window, empty), room);
    change(&mut window, empty, PanelType::SessionView);

    assert_eq!(shape(&window), "h[list new*]");
    assert_eq!(window.layout.focused(), Some(empty));
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "");
    assert!(window.views.is_empty());
    assert_eq!(done.borrow().started, []);
}

#[tokio::test]
async fn a_sessions_list_changed_to_a_session_view_is_an_empty_one_like_new_opens() {
    let (_dir, mut window) = window(vec![]);
    let _ = window.update(Message::SwitchConnection("openai".into()));
    let list = list(&window);
    let room = rect_of(&window, list);

    change(&mut window, list, PanelType::SessionView);

    assert_eq!(shape(&window), "h[new* 1]");
    assert_eq!(window.layout.focused(), Some(list));
    assert_eq!(rect_of(&window, list), room);
    assert_eq!(unstarted_ref(&window).place, Place::Worktree);
    assert_eq!(unstarted_ref(&window).connection, "openai");
    assert_eq!(window.views.len(), 1);
}

#[tokio::test]
async fn a_content_panel_changed_to_build_info_shows_the_build_info_panel() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);

    change(&mut window, list, PanelType::BuildInfo);

    assert_eq!(shape(&window), "h[build-info* 1]");
}

#[tokio::test]
async fn a_content_panel_changed_to_menu_bar_becomes_a_menu_bar() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);

    change(&mut window, list, PanelType::MenuBar);

    assert_eq!(shape(&window), "h[menu-bar* 1]");
}

#[tokio::test]
async fn the_file_menu_opens_and_closes_in_a_menu_bar() {
    let (_dir, mut window) = window(vec![]);
    let menu_bar = list(&window);
    change(&mut window, menu_bar, PanelType::MenuBar);

    let _ = from(&mut window, menu_bar, Message::Menu(MenuEvent::File));
    assert_eq!(menu_of(&window, menu_bar), Menu::File);

    let _ = from(&mut window, menu_bar, Message::Menu(MenuEvent::File));
    assert_eq!(menu_of(&window, menu_bar), Menu::Closed);
}

#[tokio::test]
async fn a_panel_type_chosen_from_the_dropdown_changes_the_content_panel() {
    let (_dir, mut window) = window(vec![]);
    window.layout.close(list(&window));

    interact(&mut window, |ui| {
        let _ = ui.click("Session View").unwrap();
    });
    interact(&mut window, |ui| {
        let _ = ui.click("Sessions List").unwrap();
    });

    assert_eq!(shape(&window), "h[list*]");
}

#[tokio::test]
async fn the_dropdown_and_changing_a_panel_type_leave_another_content_panel_as_it_was() {
    let (_dir, mut window) = window(vec![]);
    let _ = happened(&mut window, [AgentEvent::Text("line\n\n".repeat(200))]);
    let mut frames = Frames::new(iced::Point::new(600.0, 300.0));
    let wheel = iced::Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -20.0 },
    });
    let (messages, scrolled) = frames.draw(&window, &[wheel]);
    for message in messages {
        let _ = window.update(message);
    }
    assert!(scrolled > 0.0, "the wheel should scroll the transcript");
    frames.focus_prompt(&window);
    let list = list(&window);

    let steps = [
        Message::Menu(MenuEvent::PanelTypes),
        Message::Menu(MenuEvent::Close),
        Message::ChangePanelType(PanelType::SessionView),
        Message::Menu(MenuEvent::PanelTypes),
        Message::ChangePanelType(PanelType::SessionsList),
    ];
    for step in steps {
        let shown = format!("{step:?}");
        // The tasks that move the keyboard are left undone, to see that drawing alone keeps it.
        let _ = from(&mut window, list, step);
        let (_, after) = frames.frame(&window, |_, _, _| Vec::new());
        assert_eq!(after.offset, Some(scrolled), "after {shown}");
        assert!(after.prompt_focused, "after {shown}");
    }
}
