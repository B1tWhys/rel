//! Tests of the window as a Layout of Content Panels: where Session Views open, which one has
//! focus, and what each keeps as the Panels around it change.

use super::*;
use crate::layout::{Axis, Kind};

/// Returns the ids of the Sessions that have a Session View, in the order the Layout draws them.
fn on_screen(window: &Window) -> Vec<&str> {
    let contents = window.layout.contents().into_iter();
    let viewed = contents.filter_map(|(_, content)| Some(content.viewing()?.session.as_str()));
    viewed.collect()
}

/// Opens a window with Sessions 1 and 2 on screen, the second with focus, where the transcript
/// of the first says `SAID`.
fn two_sessions() -> (TempDir, Window) {
    let (dir, mut window) = window(vec![]);
    window.view_mut().notice(SAID.into());
    start_new(&mut window);
    (dir, window)
}

/// What the first Session of [`two_sessions`] is told in its transcript.
const SAID: &str = "said in the first";

/// How the transcript draws [`SAID`].
const DRAWN: &str = "Note: said in the first";

#[tokio::test]
async fn a_new_session_opens_beside_the_one_on_screen_and_both_are_drawn() {
    let (_dir, window) = two_sessions();

    assert_eq!(on_screen(&window), ["1", "2"]);
    assert_eq!(window.view_ref().id(), "2");
    let second = window.panel_of("2").unwrap();
    let mut ui = simulator(window.view());
    assert!(ui.find(DRAWN).is_ok());
    assert!(ui.find(Part::Prompt.id(second)).is_ok());
}

#[tokio::test]
async fn showing_a_session_already_on_screen_gives_it_focus_without_opening_it_again() {
    let (_dir, mut window) = two_sessions();

    let _ = window.update(Message::Show("1".into()));

    assert_eq!(on_screen(&window), ["1", "2"]);
    assert_eq!(window.view_ref().id(), "1");
}

#[tokio::test]
async fn what_the_person_does_in_a_session_view_gives_it_focus() {
    let (_dir, mut window) = two_sessions();
    let first = window.panel_of("1").unwrap();

    interact(&mut window, |ui| {
        let _ = ui.click(Part::Prompt.id(first)).unwrap();
        let _ = ui.typewrite("hi");
    });

    assert_eq!(window.view_ref().id(), "1");
    assert_eq!(window.view_ref().prompt.draft().text, "hi");
}

#[tokio::test]
async fn a_click_on_a_content_panel_gives_it_focus() {
    let (_dir, mut window) = two_sessions();
    let first = window.panel_of("1").unwrap();

    let mut ui = simulator(window.view());
    let _ = ui.click(DRAWN).unwrap();
    let clicked: Vec<_> = ui.into_messages().collect();
    assert!(
        matches!(clicked[..], [Message::FocusClose(panel)] if panel == first),
        "{clicked:?}"
    );
    for message in clicked {
        let _ = window.update(message);
    }

    assert_eq!(window.view_ref().id(), "1");
}

#[tokio::test]
async fn a_session_view_scrolled_or_laid_out_without_the_person_leaves_focus_where_it_is() {
    let (_dir, mut window) = two_sessions();
    let first = window.panel_of("1").unwrap();

    let scrolled = Message::Scrolled { at_end: false };
    let _ = window.update(Message::In(first, Box::new(scrolled)));
    let resized = Message::PromptResized(Size::new(300.0, 20.0));
    let _ = window.update(Message::In(first, Box::new(resized)));

    assert_eq!(window.view_ref().id(), "2");
    assert!(!window.views[0].following());
    assert!(window.view_ref().following());
}

#[tokio::test]
async fn a_session_view_keeps_its_scroll_when_the_panels_around_it_change() {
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

    let _ = send(&mut window, "/new");
    let (_, beside) = frames.draw(&window, &[]);
    assert_eq!(beside, scrolled, "after a Session View opened after it");

    let (list, _) = window.layout.contents()[0];
    window.layout.close(list);
    let (_, first) = frames.draw(&window, &[]);
    assert_eq!(first, scrolled, "after the Sessions List before it closed");
}

#[tokio::test]
async fn a_session_view_in_a_tab_that_is_not_on_show_is_not_drawn() {
    let (_dir, mut window) = two_sessions();
    let second = window.panel_of("2").unwrap();

    window.layout.arrange(Kind::Tabs);
    let mut ui = simulator(window.view());
    assert!(ui.find(DRAWN).is_err());
    assert!(ui.find(Part::Prompt.id(second)).is_ok());
    drop(ui);

    let _ = window.update(Message::Show("1".into()));
    let mut ui = simulator(window.view());
    assert!(ui.find(DRAWN).is_ok());
    assert!(ui.find(Part::Prompt.id(second)).is_err());
}

/// Closes every Panel of `window`, leaving its Sessions open.
fn close_every_panel(window: &mut Window) {
    while let Some(panel) = window.layout.focused() {
        window.layout.close(panel);
    }
}

/// Returns everything the person can do that acts on the Session on screen, to check that each
/// does nothing while no Session is on screen.
fn session_actions() -> Vec<Message> {
    let key = keyboard::Event::KeyPressed {
        key: Key::Character("x".into()),
        modified_key: Key::Character("x".into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    };
    let [select, paste] = typed("typed");
    vec![
        select,
        paste,
        Message::Submit,
        Message::Interrupt,
        Message::Archive,
        Message::RebuildMain,
        Message::RebuildWorktree,
        Message::Renamed,
        Message::Menu(MenuEvent::Toggle),
        Message::Menu(MenuEvent::Rename),
        Message::JumpToEnd,
        Message::Key(key),
        Message::Pasted(Some("pasted".into())),
        Message::PromptResized(Size::new(300.0, 20.0)),
        Message::Scrolled { at_end: false },
        Message::Answer(ApprovalAnswer::Allow),
        Message::Choose {
            question: 0,
            row: 0,
        },
        Message::Write {
            question: 0,
            words: "mine".into(),
        },
        Message::SendAnswers,
        Message::Decline,
        Message::OpenLink("src/main.rs".into()),
        Message::SwitchConnection("openai".into()),
        Message::Tick,
    ]
}

#[tokio::test]
async fn closing_a_session_view_leaves_its_session_running_and_listed() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut reports = reports(&window);
    let _ = send(&mut window, "go");

    close_view(&mut window, "1");
    assert!(window.on_screen().is_none());
    assert!(window.views[0].state().in_turn());
    assert_eq!(window.title(), "sstack");
    let _ = until_turn_ends_on(&mut window, &mut reports).await;

    assert_eq!(window.views.len(), 1);
    assert!(simulator(window.view()).find("go").is_ok());
    interact(&mut window, |ui| {
        let _ = ui.click("go").unwrap();
    });
    assert_eq!(on_screen(&window), ["1"]);
    assert_eq!(blocks(&window).last(), Some(&Block::Reply("done".into())));
}

#[tokio::test]
async fn nothing_acts_on_a_session_while_no_session_view_is_left() {
    let (_dir, mut window) = window(vec![]);
    close_view(&mut window, "1");

    for action in session_actions() {
        let shown = format!("{action:?}");
        assert_eq!(window.update(action).units(), 0, "after {shown}");
    }

    assert_eq!(window.views.len(), 1);
    assert_eq!(window.views[0].transcript.blocks(), []);
    assert_eq!(window.views[0].prompt.draft().text, "");
    assert!(!window.harness.phase().is_draining());
    assert!(window.on_screen().is_none());
}

#[tokio::test]
async fn nothing_acts_on_a_session_in_an_empty_layout() {
    let (_dir, mut window) = window(vec![]);
    close_every_panel(&mut window);

    for action in session_actions() {
        let shown = format!("{action:?}");
        assert_eq!(window.update(action).units(), 0, "after {shown}");
    }

    assert_eq!(window.views.len(), 1);
    assert_eq!(window.views[0].prompt.draft().text, "");
    assert!(window.layout.root().is_none());
}

#[tokio::test]
async fn an_empty_layout_says_how_to_start_a_session_and_an_empty_session_view_fills_it() {
    let (_dir, mut window) = window(vec![]);
    close_every_panel(&mut window);
    assert!(simulator(window.view()).find(EMPTY).is_ok());

    let _ = window.update(Message::NewSession);

    assert_eq!(super::layout_keys::shape(&window), "new*");
    assert_eq!(window.views.len(), 1);
    assert!(simulator(window.view()).find(EMPTY).is_err());
}

#[tokio::test]
async fn with_no_session_view_a_session_opens_beside_the_focused_panel() {
    let (_dir, mut window) = window(vec![]);
    close_view(&mut window, "1");

    let _ = window.update(Message::Show("1".into()));

    let drawn: Vec<bool> = window
        .layout
        .contents()
        .into_iter()
        .map(|(_, content)| content.is_view())
        .collect();
    assert_eq!(drawn, [false, true]);
    assert_eq!(window.view_ref().id(), "1");
}

#[tokio::test]
async fn the_longest_wait_key_shows_a_session_when_none_is_on_screen() {
    let (_dir, mut window) = window(vec![]);
    close_view(&mut window, "1");

    let _ = window.update(Message::LongestWaiting);

    assert_eq!(on_screen(&window), ["1"]);
}

#[tokio::test]
async fn closing_the_window_with_no_session_view_still_waits_for_a_running_turn() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut reports = reports(&window);
    let _ = send(&mut window, "go");
    close_view(&mut window, "1");

    assert_eq!(window.update(Message::CloseRequested).units(), 0);
    assert!(window.harness.phase().is_draining());
    let _ = window.update(Message::Interrupt);
    assert!(
        !window.harness.phase().is_draining(),
        "interrupting backs out"
    );

    assert_eq!(window.update(Message::CloseRequested).units(), 0);
    assert_eq!(
        until_turn_ends_on(&mut window, &mut reports).await.units(),
        1
    );
}

#[tokio::test]
async fn closing_the_window_quits_at_once_with_no_session_view_or_no_session() {
    let (_dir, mut closed) = window(vec![]);
    close_view(&mut closed, "1");
    assert_eq!(closed.update(Message::CloseRequested).units(), 1);

    let (_dir, mut archived) = window(vec![]);
    let _ = send(&mut archived, "/archive");
    assert_eq!(archived.views.len(), 0);
    assert_eq!(archived.update(Message::CloseRequested).units(), 1);
}

#[tokio::test]
async fn a_session_can_be_started_once_every_session_is_archived() {
    let (_dir, mut window) = window(vec![]);
    let _ = send(&mut window, "/archive");

    let _ = window.update(Message::NewSession);
    let _ = send(&mut window, "hello");

    assert_eq!(on_screen(&window), ["2"]);
}

#[tokio::test]
async fn a_rebuild_relaunches_into_the_session_it_was_asked_in_once_its_view_is_closed() {
    let (dir, mut window) = window(vec![]);
    let _ = send(&mut window, "/rebuild");
    close_view(&mut window, "1");

    assert_eq!(
        window.update(Message::Built(Ok(NEW_BINARY.into()))).units(),
        1
    );

    let relaunch = window.relaunch.get().expect("the window should relaunch");
    assert_eq!(relaunch.session, path_of(dir.path(), "1"));
}

#[tokio::test]
async fn a_build_that_fails_with_no_session_view_says_why_where_it_was_asked() {
    let (_dir, mut window) = window(vec![]);
    let _ = send(&mut window, "/rebuild");
    close_view(&mut window, "1");

    let _ = window.update(Message::Built(Err("the build did not succeed".into())));

    assert!(!window.harness.phase().is_draining());
    let failure = notice("the build did not succeed");
    assert_eq!(window.views[0].transcript.blocks(), [failure]);
}

#[tokio::test]
async fn a_turn_that_ends_in_a_tab_that_is_not_on_show_has_not_been_seen() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut first = reports(&window);
    let _ = send(&mut window, "go");
    let _ = send(&mut window, "/new");
    window.layout.arrange(Kind::Tabs);

    let _ = until_turn_ends_on(&mut window, &mut first).await;

    let row = window.views[0].row(std::time::SystemTime::now());
    assert_eq!(row.activity, sessions_list::Activity::Done);
}

/// How big the tests that compare pictures of the window draw it, in logical pixels: small
/// enough to draw quickly, and big enough for each Content Panel of two Session Views beside a
/// Sessions List to show something.
const PICTURED: iced::Size = iced::Size::new(480.0, 320.0);

/// Starts drawing windows at [`PICTURED`] to compare pictures of them.
fn pictures() -> Frames {
    let mut frames = Frames::new(iced::Point::ORIGIN);
    frames.resize(PICTURED);
    frames
}

#[tokio::test]
async fn the_window_draws_only_the_tab_on_show() {
    let (_dir, mut window) = two_sessions();
    window.layout.arrange(Kind::Tabs);
    let mut frames = pictures();

    let second = frames.picture(&window);
    assert!(frames.picture(&window) == second, "drawn the same twice");
    let _ = window.update(Message::Show("1".into()));
    assert!(
        frames.picture(&window) != second,
        "the first tab shows a note"
    );
}

/// The room a Layout fills in the tests of the outline, in logical pixels.
fn area() -> Rect {
    euclid::rect(0.0, 0.0, 1000.0, 700.0)
}

/// Returns whether `actual` and `expected` are the same rectangle to within a hair, which the
/// arithmetic of inflating the union of two Content Panels needs.
fn close_rect(actual: Rect, expected: Rect) -> bool {
    let close = |actual: f32, expected: f32| (actual - expected).abs() < 0.001;
    close(actual.origin.x, expected.origin.x)
        && close(actual.origin.y, expected.origin.y)
        && close(actual.size.width, expected.size.width)
        && close(actual.size.height, expected.size.height)
}

#[tokio::test]
async fn the_outline_goes_around_the_focused_content_panel() {
    let (_dir, mut window) = two_sessions();
    let room = |window: &Window, id: &str| {
        let panel = window.panel_of(id).unwrap();
        let placed = window.layout.place(room(area()));
        placed
            .into_iter()
            .find(|placed| placed.id == panel)
            .unwrap()
            .rect
    };

    let second = room(&window, "2");
    assert_eq!(window.outline(area()), Some(second.inflate(OUTSET, OUTSET)));
    let first = room(&window, "1");
    assert!(
        !second.inflate(OUTSET, OUTSET).intersects(&first),
        "kept to the gap"
    );

    let _ = window.update(Message::Show("1".into()));
    assert_eq!(window.outline(area()), Some(first.inflate(OUTSET, OUTSET)));
}

#[tokio::test]
async fn the_outline_goes_around_a_focused_split_panel_as_a_whole() {
    let (_dir, mut window) = two_sessions();
    window.layout.split(Axis::Vertical);
    let _ = window.update(Message::NewSession);
    let placed = window.layout.place(room(area()));
    let [.., above, below] = placed[..] else {
        panic!("four Content Panels should be placed");
    };

    window.layout.focus_parent();

    let both = above.rect.union(&below.rect);
    let inset = SPACING / 2.0;
    let expected = both.inflate(OUTSET + inset, OUTSET + inset);
    assert!(
        close_rect(window.outline(area()).unwrap(), expected),
        "{:?} should be close to {expected:?}",
        window.outline(area())
    );
    window.layout.focus_parent();
    assert!(
        close_rect(window.outline(area()).unwrap(), expected),
        "the outermost Panel never takes focus"
    );
    close_every_panel(&mut window);
    assert_eq!(window.outline(area()), None);
}

#[tokio::test]
async fn the_window_draws_the_outline_where_focus_is() {
    let (_dir, mut window) = two_sessions();
    window.layout.split(Axis::Vertical);
    let _ = window.update(Message::NewSession);
    let new_panel = window.layout.focused().unwrap();
    let mut frames = pictures();

    let content = frames.picture(&window);
    window.layout.focus_parent();
    assert!(
        frames.picture(&window) != content,
        "the outline is around the split Panel"
    );
    window.layout.focus(new_panel);
    assert!(
        frames.picture(&window) == content,
        "the outline is back around the Content Panel"
    );
}
