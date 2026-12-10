//! Tests of the Layout keys as the window acts on them: what each does to the Layout, that they
//! work wherever focus is, and that closing a Panel leaves its Sessions alone. Which key presses
//! are Layout keys is tested in `keys`.

use iced::keyboard::Modifiers;

use super::vim::press;
use super::*;
use crate::layout::{Axis, Direction, Kind, Node, Panel};

/// Describes the Layout of `window` as a tree on one line, as the tests of the Layout do. A
/// Sessions List is `list`, a Session View is the id of its Session, an Empty Session View
/// is `new`, or `new-main` if its Session will work in the main checkout, and a `CodingDemo` is
/// `demo`. `h[...]` and `v[...]` are Split Panels, `t[...]` is a Tab Panel, and `*` follows the
/// focused Panel. An empty Layout is `empty`.
pub(super) fn shape(window: &Window) -> String {
    let root = window.layout.root().map(|root| describe(window, root));
    root.unwrap_or_else(|| "empty".to_owned())
}

/// Describes `panel` of `window` and the Panels inside it.
fn describe(window: &Window, panel: &Panel<Content>) -> String {
    let mut text = match panel.node() {
        Node::Content(Content::SessionsList(_)) => "list".to_owned(),
        Node::Content(Content::SessionView(viewing)) => viewing.session.clone(),
        Node::Content(Content::EmptySessionView(unstarted)) => match unstarted.place {
            Place::Worktree => "new".to_owned(),
            Place::MainCheckout => "new-main".to_owned(),
        },
        Node::Content(Content::CodingDemo(_)) => "demo".to_owned(),
        Node::Content(Content::BuildInfo(_)) => "build-info".to_owned(),
        Node::Content(Content::MenuBar(_)) => "menu-bar".to_owned(),
        Node::Children { kind, children } => {
            let inside: Vec<String> = children
                .iter()
                .map(|child| describe(window, child))
                .collect();
            let letter = match kind {
                Kind::Split(Axis::Horizontal) => 'h',
                Kind::Split(Axis::Vertical) => 'v',
                Kind::Tabs => 't',
            };
            format!("{letter}[{}]", inside.join(" "))
        }
    };
    if window.layout.focused() == Some(panel.id()) {
        text.push('*');
    }
    text
}

/// Opens a window with Sessions 1 and 2 on screen beside the Sessions List, the second with
/// focus.
fn two_sessions() -> (TempDir, Window) {
    let (dir, mut window) = window(vec![]);
    start_new(&mut window);
    (dir, window)
}

/// Has `window` act on each of `keys` in turn, as if the person pressed those Layout keys.
pub(super) fn pressed(window: &mut Window, keys: impl IntoIterator<Item = LayoutKey>) {
    for key in keys {
        let _ = window.update(Message::Layout(key));
    }
}

#[tokio::test]
async fn layout_keys_move_focus_and_panels() {
    let (_dir, mut window) = two_sessions();
    assert_eq!(shape(&window), "h[list 1 2*]");

    pressed(&mut window, [LayoutKey::Focus(Direction::Left)]);
    assert_eq!(shape(&window), "h[list 1* 2]");
    assert_eq!(window.view_ref().id(), "1");
    pressed(&mut window, [LayoutKey::Move(Direction::Right)]);
    assert_eq!(shape(&window), "h[list 2 1*]");
    pressed(&mut window, [LayoutKey::Move(Direction::Down)]);
    assert_eq!(shape(&window), "v[h[list 2] 1*]");
    pressed(&mut window, [LayoutKey::Focus(Direction::Up)]);
    assert_eq!(shape(&window), "v[h[list 2*] 1]");
    pressed(&mut window, [LayoutKey::FocusParent]);
    assert_eq!(shape(&window), "v[h[list 2]* 1]");
    pressed(&mut window, [LayoutKey::Focus(Direction::Down)]);
    assert_eq!(shape(&window), "v[h[list 2] 1*]");
}

#[tokio::test]
async fn layout_keys_split_and_arrange_the_panel_around_the_focused_one() {
    let (_dir, mut window) = two_sessions();

    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    assert_eq!(shape(&window), "t[list 1 2*]");
    pressed(&mut window, [LayoutKey::ToggleSplit]);
    assert_eq!(shape(&window), "h[list 1 2*]");
    pressed(&mut window, [LayoutKey::ToggleSplit]);
    assert_eq!(shape(&window), "v[list 1 2*]");

    pressed(&mut window, [LayoutKey::Split(Axis::Horizontal)]);
    let _ = window.update(Message::NewSession);
    assert_eq!(shape(&window), "v[list 1 h[2 new*]]");
    pressed(&mut window, [LayoutKey::Split(Axis::Vertical)]);
    let _ = window.update(Message::NewMainSession);
    assert_eq!(shape(&window), "v[list 1 h[2 v[new new-main*]]]");
}

#[tokio::test]
async fn closing_the_focused_panel_closes_everything_inside_it_and_no_session() {
    let (_dir, mut window) = two_sessions();

    pressed(&mut window, [LayoutKey::Close]);
    assert_eq!(shape(&window), "h[list 1*]");
    assert_eq!(window.views.len(), 2);

    pressed(&mut window, [LayoutKey::FocusParent, LayoutKey::Close]);
    assert_eq!(shape(&window), "h[list*]");
    assert_eq!(window.views.len(), 2);
    pressed(&mut window, [LayoutKey::Close, LayoutKey::FocusParent]);
    assert_eq!(shape(&window), "empty");
}

#[tokio::test]
async fn a_session_whose_view_was_closed_keeps_running_and_opens_again_from_the_list() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut reports = reports(&window);
    let _ = send(&mut window, "go");

    pressed(&mut window, [LayoutKey::Close]);
    assert_eq!(shape(&window), "h[list*]");
    assert!(window.views[0].state().in_turn());
    let _ = until_turn_ends_on(&mut window, &mut reports).await;
    let row = window.views[0].row(std::time::SystemTime::now());
    assert_eq!(row.activity, sessions_list::Activity::Done);

    interact(&mut window, |ui| {
        let _ = ui.click("go").unwrap();
    });
    assert_eq!(shape(&window), "h[list 1*]");
    assert_eq!(blocks(&window).last(), Some(&Block::Reply("done".into())));
}

#[tokio::test]
async fn layout_keys_work_with_focus_on_a_sessions_list_or_a_split_panel() {
    let (_dir, mut window) = two_sessions();

    pressed(&mut window, [LayoutKey::Focus(Direction::Left); 2]);
    assert_eq!(shape(&window), "h[list* 1 2]");
    pressed(&mut window, [LayoutKey::Move(Direction::Right)]);
    assert_eq!(shape(&window), "h[1 list* 2]");
    pressed(&mut window, [LayoutKey::FocusParent]);
    assert_eq!(
        shape(&window),
        "h[1 list* 2]",
        "the outermost Panel never takes focus"
    );
    pressed(&mut window, [LayoutKey::Focus(Direction::Right)]);
    assert_eq!(shape(&window), "h[1 list 2*]");
    pressed(&mut window, [LayoutKey::Close]);
    assert_eq!(shape(&window), "h[1 list*]");
}

#[tokio::test]
async fn a_layout_key_from_a_prompt_acts_on_the_focused_panel_not_on_the_prompts() {
    let (_dir, mut window) = two_sessions();
    let second = window.panel_of("2").unwrap();
    pressed(&mut window, [LayoutKey::Focus(Direction::Left); 2]);

    let right = Message::Layout(LayoutKey::Focus(Direction::Right));
    let _ = window.update(Message::In(second, Box::new(right)));

    assert_eq!(shape(&window), "h[list 1* 2]");
}

#[tokio::test]
async fn option_f_fullscreens_the_focused_panel_and_puts_it_back() {
    let (_dir, mut window) = two_sessions();
    let option_f = press(Key::Character("f".into()), Modifiers::ALT);
    let area = euclid::rect(0.0, 0.0, 1000.0, 700.0);
    let before = window.layout.place(room(area));

    heard(&mut window, option_f.clone());

    assert_eq!(shape(&window), "h[list 1 2*]");
    let shown = window.layout.place(room(area));
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].id, window.panel_of("2").unwrap());
    assert_eq!(shown[0].rect, area);
    assert!(window.layout.on_show(window.panel_of("2").unwrap()));
    assert!(!window.layout.on_show(window.panel_of("1").unwrap()));

    heard(&mut window, option_f);

    assert_eq!(window.layout.place(room(area)), before);
}

/// Returns a press of the letter `letter` with `modifiers` held, as iced reports one: with
/// Option held on macOS, the character typed is another.
fn letter(letter: &str, modifiers: Modifiers) -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character(letter.into()),
        modified_key: Key::Character("\u{2d9}".into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: Some("\u{2d9}".into()),
        repeat: false,
    })
}

#[tokio::test]
async fn a_layout_key_pressed_in_the_plain_prompt_rearranges_and_types_nothing() {
    let (_dir, mut window) = window(vec![]);

    let mut ui = simulator(window.view());
    let _ = ui.click(iced::widget::Id::new(PROMPT)).unwrap();
    let _ = ui.simulate([letter("h", Modifiers::ALT)]);
    let messages = said(ui.into_messages());
    assert!(
        matches!(
            messages[..],
            [
                Message::Edit(text_editor::Action::Click(_)),
                Message::Layout(LayoutKey::Focus(Direction::Left))
            ]
        ),
        "{messages:?}"
    );
    for message in messages {
        let _ = window.update(message);
    }

    assert_eq!(shape(&window), "h[list* 1]");
    assert_eq!(window.view_ref().prompt.draft().text, "");
}

#[tokio::test]
async fn a_key_the_window_keeps_is_sent_once_however_many_prompts_are_drawn() {
    let (_dir, window) = two_sessions();
    let second = window.panel_of("2").unwrap();

    let mut ui = simulator(window.view());
    let _ = ui.simulate([letter("n", Modifiers::COMMAND)]);
    assert_eq!(said(ui.into_messages()).len(), 0, "left to the window");

    let mut ui = simulator(window.view());
    let _ = ui.click(Part::Prompt.id(second)).unwrap();
    let _ = ui.simulate([letter("n", Modifiers::COMMAND)]);
    let messages = said(ui.into_messages());
    assert!(
        matches!(messages[..], [Message::Edit(_), Message::NewSession]),
        "{messages:?} should be the click and one new Session"
    );
}

/// Has `window` act on the key press `event` as its subscription does with a key no widget
/// kept, by the route the focused Panel decides.
pub(super) fn heard(window: &mut Window, event: keyboard::Event) {
    let message = match window.key_route() {
        KeyRoute::List => in_list(&event),
        KeyRoute::Nvim => Some(Message::Key(event)),
        KeyRoute::Window => shortcut(&event),
    };
    if let Some(message) = message {
        let _ = window.update(message);
    }
}

/// Returns a press of Command-W, which closes the focused Panel.
pub(super) fn command_w() -> keyboard::Event {
    press(Key::Character("w".into()), Modifiers::COMMAND)
}

/// Returns a press of Option-Return, which opens an Empty Session View.
fn option_return() -> keyboard::Event {
    press(Key::Named(Named::Enter), Modifiers::ALT)
}

#[tokio::test]
async fn command_w_closes_the_focused_session_view_or_sessions_list_and_no_session() {
    let (_dir, mut window) = two_sessions();

    heard(&mut window, command_w());
    assert_eq!(shape(&window), "h[list 1*]");
    pressed(&mut window, [LayoutKey::Focus(Direction::Left)]);
    assert_eq!(window.key_route(), KeyRoute::List);
    heard(&mut window, command_w());

    assert_eq!(shape(&window), "h[1*]");
    assert_eq!(window.views.len(), 2);
}

#[tokio::test]
async fn command_w_closes_a_focused_split_panel_with_everything_inside_it() {
    let (_dir, mut window) = two_sessions();
    pressed(&mut window, [LayoutKey::Split(Axis::Vertical)]);
    let _ = window.update(Message::NewSession);
    pressed(&mut window, [LayoutKey::FocusParent]);
    assert_eq!(shape(&window), "h[list 1 v[2 new]*]");

    heard(&mut window, command_w());

    assert_eq!(shape(&window), "h[list 1*]");
    assert_eq!(window.views.len(), 2);
}

#[tokio::test]
async fn command_w_pressed_in_vim_input_closes_the_panel() {
    let (_dir, mut window) = window(vec![]);
    let _ = send(&mut window, "/vim");
    assert_eq!(window.key_route(), KeyRoute::Nvim);

    heard(&mut window, command_w());

    assert_eq!(shape(&window), "h[list*]");
    assert_eq!(window.views.len(), 1);
}

#[tokio::test]
async fn option_shift_q_closes_the_focused_panel_wherever_it_is_pressed() {
    let (_dir, mut window) = two_sessions();
    let option_shift_q = press(
        Key::Character("q".into()),
        Modifiers::ALT | Modifiers::SHIFT,
    );

    heard(&mut window, option_shift_q.clone());
    assert_eq!(shape(&window), "h[list 1*]");

    let _ = send(&mut window, "/vim");
    heard(&mut window, option_shift_q.clone());
    assert_eq!(shape(&window), "h[list*]");

    heard(&mut window, option_shift_q);
    assert_eq!(shape(&window), "empty");
    assert_eq!(window.views.len(), 2);
}

#[tokio::test]
async fn option_return_opens_an_empty_session_view_wherever_focus_is() {
    let (_dir, mut window) = window(vec![]);

    heard(&mut window, option_return());
    assert_eq!(shape(&window), "h[list 1 new*]");
    pressed(&mut window, [LayoutKey::Focus(Direction::Left); 2]);
    heard(&mut window, option_return());
    assert_eq!(shape(&window), "h[list 1 new* new]");
    pressed(&mut window, [LayoutKey::FocusParent]);
    heard(&mut window, option_return());

    assert_eq!(shape(&window), "h[list 1 new new* new]");
    assert_eq!(window.views.len(), 1);
    assert_eq!(window.views[0].prompt.draft().text, "");
}

#[tokio::test]
async fn option_return_opens_an_empty_session_view_in_an_empty_layout() {
    let (_dir, mut window) = window(vec![]);
    pressed(&mut window, [LayoutKey::Close, LayoutKey::Close]);
    assert_eq!(shape(&window), "empty");

    heard(&mut window, option_return());

    assert_eq!(shape(&window), "new*");
}

#[tokio::test]
async fn option_return_pressed_in_vim_input_opens_an_empty_session_view() {
    let (_dir, mut window) = window(vec![]);
    let _ = send(&mut window, "/vim");
    assert_eq!(window.key_route(), KeyRoute::Nvim);

    heard(&mut window, option_return());

    assert_eq!(shape(&window), "h[list 1 new*]");
    assert!(window.on_screen().is_none());
}

#[tokio::test]
async fn command_w_and_option_return_in_the_plain_prompt_act_and_type_nothing() {
    let (_dir, mut window) = window(vec![]);
    let enter = iced::Event::Keyboard(option_return());
    let close = iced::Event::Keyboard(command_w());

    let mut ui = simulator(window.view());
    let _ = ui.click(iced::widget::Id::new(PROMPT)).unwrap();
    let _ = ui.simulate([close, enter]);
    let messages = said(ui.into_messages());
    assert!(
        matches!(
            messages[..],
            [
                Message::Edit(text_editor::Action::Click(_)),
                Message::Layout(LayoutKey::Close),
                Message::NewSession,
            ]
        ),
        "{messages:?}"
    );
    for message in messages {
        let _ = window.update(message);
    }

    assert_eq!(shape(&window), "h[list new*]");
    assert_eq!(window.views.len(), 1);
    assert_eq!(window.views[0].prompt.draft().text, "");
}

#[tokio::test]
async fn a_tab_that_comes_on_show_has_been_seen() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut first = reports(&window);
    let _ = send(&mut window, "go");
    let _ = send(&mut window, "/new");
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    let _ = until_turn_ends_on(&mut window, &mut first).await;
    let activity = |window: &Window| window.views[0].row(std::time::SystemTime::now()).activity;
    assert_eq!(activity(&window), sessions_list::Activity::Done);

    pressed(&mut window, [LayoutKey::Close]);

    assert_eq!(shape(&window), "t[list 1*]");
    assert_eq!(activity(&window), sessions_list::Activity::Idle);
}

/// Runs what `task` asks of iced on the widgets `frames` draws for `window`, as the runtime
/// does with a task that changes which widget has the keyboard.
pub(super) async fn performed(frames: &mut Frames, window: &Window, task: Task<Message>) {
    let Some(mut actions) = runtime::task::into_stream(task) else {
        return;
    };
    while let Some(action) = actions.next().await {
        if let runtime::Action::Widget(mut operation) = action {
            let _ = frames.frame(window, |ui, renderer, _| {
                ui.operate(renderer, operation.as_mut());
                Vec::new()
            });
        }
    }
}

#[tokio::test]
async fn the_keyboard_goes_where_a_layout_key_moves_focus() {
    let (_dir, mut window) = window(vec![]);
    let mut frames = Frames::new(iced::Point::ORIGIN);
    frames.focus_prompt(&window);
    assert!(frames.prompt_focused(&window));

    let left = window.update(Message::Layout(LayoutKey::Focus(Direction::Left)));
    performed(&mut frames, &window, left).await;
    assert!(
        !frames.prompt_focused(&window),
        "focus is on the Sessions List"
    );

    let right = window.update(Message::Layout(LayoutKey::Focus(Direction::Right)));
    performed(&mut frames, &window, right).await;
    assert!(
        frames.prompt_focused(&window),
        "focus is back on the Session"
    );
}
