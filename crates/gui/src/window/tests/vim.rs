//! Tests of typing into a real nvim in the window: switching to it and back, entering what it
//! submits, losing it, and the keys that still reach the window.

use iced::Size;
use iced::keyboard::Modifiers;
use sstack::vim::{Draft, VimFailure, VimMode, VimState};

use super::empty::{chosen_in_list, launched, summary, told};
use super::*;

/// Opens a window like [`window`], in which the person types into a real nvim.
pub(super) fn vim_window(script: Vec<Scripted>) -> (TempDir, Window) {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), script, &[]);
    first_run(&mut ready).vim = true;
    (dir, Window::open(ready))
}

/// A key no prompt's nvim has, for a report from an nvim that is gone.
const GONE: u64 = u64::MAX;

/// Passes on to `window` what the nvim of the prompt of the Session View that had focus last
/// reports, as the window's subscription would. With the plain prompt there, the report comes
/// from an nvim that is gone.
fn vim_reports(window: &mut Window, event: VimEvent) -> Task<Message> {
    let key = window.recent_prompt().and_then(Input::vim_key);
    window.update(Message::Vim(key.unwrap_or(GONE), event))
}

/// Returns a press of `key` with `modifiers` held.
pub(super) fn press(key: Key, modifiers: Modifiers) -> keyboard::Event {
    keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }
}

#[tokio::test]
async fn a_session_starts_in_vim_if_the_person_wants_it() {
    let (_dir, window) = vim_window(vec![]);
    assert!(matches!(window.view_ref().prompt, Input::Vim(_)));
    let (_dir, window) = super::window(vec![]);
    assert!(matches!(window.view_ref().prompt, Input::Plain(_)));
}

#[tokio::test]
async fn the_vim_command_switches_how_the_person_types_and_back() {
    let (_dir, mut window) = window(vec![]);

    let _ = send(&mut window, "/vim");
    assert!(matches!(window.view_ref().prompt, Input::Vim(_)));
    let _ = vim_reports(&mut window, VimEvent::Submitted("/vim".into()));

    assert!(matches!(window.view_ref().prompt, Input::Plain(_)));
    assert_eq!(blocks(&window), []);
}

#[tokio::test]
async fn a_line_submitted_through_nvim_starts_a_turn() {
    let (_dir, mut window) = vim_window(vec![Ok(reply("hi there"))]);

    let _ = vim_reports(&mut window, VimEvent::Submitted(" hello\n".into()));

    assert_eq!(blocks(&window), [Block::Prompt("hello".into())]);
}

#[tokio::test]
async fn a_line_submitted_through_nvim_during_a_turn_is_queued() {
    let (_dir, mut window) = vim_window(vec![Ok(reply("one"))]);
    let _ = vim_reports(&mut window, VimEvent::Submitted("first".into()));

    let _ = vim_reports(&mut window, VimEvent::Submitted("second".into()));

    assert_eq!(blocks(&window).last(), Some(&notice(QUEUED)));
}

#[tokio::test]
async fn sending_from_nvim_waits_for_nvim_to_hand_over_its_text() {
    let (_dir, mut window) = vim_window(vec![]);

    let _ = window.update(Message::Submit);

    assert_eq!(blocks(&window), []);
}

#[tokio::test]
async fn losing_nvim_falls_back_to_the_plain_prompt_with_the_text_so_far() {
    let (_dir, mut window) = vim_window(vec![]);
    let draft = Draft {
        text: "one\ntwo".into(),
        cursor: 5,
    };

    let failure = VimFailure::TimedOut;
    let _ = vim_reports(&mut window, VimEvent::Lost { draft, failure });

    assert!(matches!(window.view_ref().prompt, Input::Plain(_)));
    assert_eq!(window.view_ref().prompt.draft().text, "one\ntwo");
    let lost =
        notice("typing into the plain prompt: nvim took too long to start. /vim tries again");
    assert_eq!(blocks(&window), [lost]);
}

#[tokio::test]
async fn a_report_from_an_nvim_already_left_behind_changes_nothing() {
    let (_dir, mut window) = window(vec![]);

    let failure = VimFailure::TimedOut;
    let draft = Draft::default();
    let _ = vim_reports(&mut window, VimEvent::Lost { draft, failure });
    let _ = vim_reports(&mut window, VimEvent::Submitted("hello".into()));
    let _ = window.update(Message::Vim(GONE, VimEvent::Submitted("hi".into())));

    assert_eq!(blocks(&window), []);
}

#[tokio::test]
async fn control_c_interrupts_while_typing_into_nvim_and_escape_does_not() {
    let (_dir, mut window) = vim_window(vec![]);

    // With nothing running, interrupting quits.
    let escape = press(Key::Named(Named::Escape), Modifiers::empty());
    assert_eq!(window.update(Message::Key(escape)).units(), 0);
    let control_c = press(Key::Character("c".into()), Modifiers::CTRL);
    assert_eq!(window.update(Message::Key(control_c)).units(), 1);
}

#[tokio::test]
async fn control_c_cancels_the_turn_running_in_vim_input() {
    let (_dir, mut window) = vim_window(vec![Ok(bash_call("touch ran"))]);
    let mut reports = reports(&window);
    let _ = vim_reports(&mut window, VimEvent::Submitted("go".into()));
    until_asked(&mut window, &mut reports).await;

    let control_c = press(Key::Character("c".into()), Modifiers::CTRL);
    let _ = window.update(Message::Key(control_c));
    let _ = until_turn_ends_on(&mut window, &mut reports).await;

    let cancelled = notice("the Turn was cancelled");
    assert_eq!(blocks(&window).last(), Some(&cancelled));
}

#[tokio::test]
async fn a_layout_key_pressed_in_vim_input_rearranges_the_layout() {
    let (_dir, mut window) = vim_window(vec![]);
    let (list, _) = window.layout.contents()[0];

    let left = press(Key::Character("h".into()), Modifiers::ALT);
    let _ = window.update(Message::Key(left));

    assert_eq!(window.layout.focused(), Some(list));
}

#[cfg(feature = "nvim-tests")]
#[tokio::test]
async fn a_layout_key_and_control_c_never_reach_a_real_nvim() {
    let (_dir, mut window) = vim_window(vec![Ok(bash_call("touch ran"))]);
    let Input::Vim(vim) = &window.view_ref().prompt else {
        panic!("the window should start in vim");
    };
    let mut events = vim.events();
    let _ = send_through_vim(&mut window);

    // Either key would take nvim out of insert mode, where "hi" then types nothing.
    let keys = [
        ("e", Modifiers::ALT),
        ("c", Modifiers::CTRL),
        ("h", Modifiers::empty()),
        ("i", Modifiers::empty()),
    ];
    for (key, modifiers) in keys {
        let pressed = press(Key::Character(key.into()), modifiers);
        let _ = window.update(Message::Key(pressed));
    }

    let typed = |event: &VimEvent| matches!(event, VimEvent::State(state) if state.text == "hi");
    until_vim(&mut window, &mut events, typed).await;
}

/// Starts a Turn in `window` as nvim does when it hands over the line "go", so that Control-C
/// has a Turn to cancel instead of quitting.
#[cfg(feature = "nvim-tests")]
fn send_through_vim(window: &mut Window) -> Task<Message> {
    vim_reports(window, VimEvent::Submitted("go".into()))
}

#[tokio::test]
async fn the_windows_shortcuts_work_while_typing_into_nvim() {
    let (_dir, mut window) = vim_window(vec![]);

    let new = press(Key::Character("n".into()), Modifiers::COMMAND);
    let _ = window.update(Message::Key(new));

    assert!(window.recent_unstarted().is_some());
    assert!(window.on_screen().is_none());
}

#[tokio::test]
async fn command_v_pastes_into_nvim_from_the_clipboard() {
    let (_dir, mut window) = vim_window(vec![]);

    let paste = press(Key::Character("v".into()), Modifiers::LOGO);

    assert_eq!(window.update(Message::Key(paste)).units(), 1);
}

#[tokio::test]
async fn pastes_and_layouts_meant_for_nvim_leave_the_plain_prompt_alone() {
    let (_dir, mut window) = window(vec![]);
    for typed in typed("kept") {
        let _ = window.update(typed);
    }

    let _ = window.update(Message::Pasted(Some("pasted".into())));
    let _ = window.update(Message::PromptResized(Size::new(400.0, 30.0)));

    assert_eq!(window.view_ref().prompt.draft().text, "kept");
}

#[tokio::test]
async fn the_window_draws_the_prompt_nvim_edits() {
    let (_dir, window) = vim_window(vec![]);

    let mut ui = simulator(window.view());

    assert!(ui.find("INSERT").is_ok());
}

/// Passes on to `window` what its nvim reports until `wanted` is among it.
#[cfg(feature = "nvim-tests")]
async fn until_vim(
    window: &mut Window,
    events: &mut (impl Stream<Item = VimEvent> + Unpin),
    wanted: impl Fn(&VimEvent) -> bool,
) {
    loop {
        let event = events.next().await.expect("nvim should keep reporting");
        let found = wanted(&event);
        let _ = vim_reports(window, event);
        if found {
            return;
        }
    }
}

#[cfg(feature = "nvim-tests")]
#[tokio::test]
async fn a_prompt_typed_into_a_real_nvim_starts_a_turn() {
    let (_dir, mut window) = vim_window(vec![Ok(reply("hi there"))]);
    let Input::Vim(vim) = &window.view_ref().prompt else {
        panic!("the window should start in vim");
    };
    let mut events = vim.events();
    for key in ["h", "i"] {
        let typed = press(Key::Character(key.into()), Modifiers::empty());
        let _ = window.update(Message::Key(typed));
    }
    let typed = |event: &VimEvent| matches!(event, VimEvent::State(state) if state.text == "hi");
    until_vim(&mut window, &mut events, typed).await;
    let _ = window.update(Message::PromptResized(Size::new(400.0, 30.0)));
    let _ = window.update(Message::Pasted(Some(" there".into())));
    let pasted =
        |event: &VimEvent| matches!(event, VimEvent::State(state) if state.text == "hi there");
    until_vim(&mut window, &mut events, pasted).await;

    let submit = press(Key::Named(Named::Enter), Modifiers::COMMAND);
    let _ = window.update(Message::Key(submit));
    let submitted = |event: &VimEvent| matches!(event, VimEvent::Submitted(_));
    until_vim(&mut window, &mut events, submitted).await;

    assert_eq!(blocks(&window), [Block::Prompt("hi there".into())]);
}

/// Opens a window as a launch without `--resume` does, for a person who types into a real
/// nvim, with Session 5 stored and Session 1 open but without a Session View, beside an Empty
/// Session View. Returns the key of that view's nvim.
fn vim_launch() -> (TempDir, Window, u64) {
    let (dir, mut window, _) = launched(|dir, ready, sessions| {
        sessions.vim = true;
        ready.stored = vec![summary(dir, "1"), summary(dir, "5")];
    });
    chosen_in_list(&mut window, "1");
    close_view(&mut window, "1");
    let _ = window.update(Message::NewSession);
    let key = window.recent_prompt().and_then(Input::vim_key);
    (
        dir,
        window,
        key.expect("the Empty Session View should type into nvim"),
    )
}

#[tokio::test]
async fn an_empty_session_view_types_into_nvim_if_the_person_wants_it() {
    let (_dir, window, _) = vim_launch();
    assert!(window.recent_unstarted().is_some());
    let (_dir, window, _) = launched(|_, _, _| {});
    assert!(matches!(unstarted_ref(&window).prompt, Input::Plain(_)));
}

#[tokio::test]
async fn a_first_prompt_from_nvim_starts_a_session_that_keeps_that_nvim() {
    let (_dir, mut window, key) = vim_launch();

    let _ = window.update(Message::Vim(key, VimEvent::Submitted("hello".into())));

    assert_eq!(blocks(&window), [Block::Prompt("hello".into())]);
    assert_eq!(window.view_ref().prompt.vim_key(), Some(key));
    let lost = VimEvent::Lost {
        draft: Draft::default(),
        failure: VimFailure::TimedOut,
    };
    let _ = window.update(Message::Vim(key, lost));
    assert!(matches!(window.view_ref().prompt, Input::Plain(_)));
}

#[tokio::test]
async fn a_session_shown_in_an_empty_session_view_keeps_its_nvim_if_it_had_no_prompt() {
    let (_dir, mut window, key) = vim_launch();

    chosen_in_list(&mut window, "5");

    assert_eq!(window.view_ref().id(), "5");
    assert_eq!(window.view_ref().prompt.vim_key(), Some(key));
}

#[tokio::test]
async fn a_session_shown_in_an_empty_session_view_keeps_a_prompt_it_has() {
    let (_dir, mut window, key) = vim_launch();
    let own = window.views[window.position("1").unwrap()].prompt.vim_key();

    chosen_in_list(&mut window, "1");

    assert_eq!(window.view_ref().id(), "1");
    assert_eq!(window.view_ref().prompt.vim_key(), own);
    assert_ne!(own, Some(key));
}

#[tokio::test]
async fn the_vim_command_switches_an_empty_session_views_prompt_and_back() {
    let (_dir, mut window, _) = launched(|_, _, _| {});

    let _ = send(&mut window, "/vim");
    assert!(matches!(unstarted_ref(&window).prompt, Input::Vim(_)));
    let _ = vim_reports(&mut window, VimEvent::Submitted("/vim".into()));

    assert!(matches!(unstarted_ref(&window).prompt, Input::Plain(_)));
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "");
    assert_eq!(told(&window), Vec::<String>::new());
    assert!(window.views.is_empty());
}

#[tokio::test]
async fn losing_the_nvim_of_an_empty_session_view_falls_back_to_the_plain_prompt() {
    let (_dir, mut window, key) = vim_launch();
    let draft = Draft {
        text: "so far".into(),
        cursor: 2,
    };

    let failure = VimFailure::TimedOut;
    let _ = window.update(Message::Vim(key, VimEvent::Lost { draft, failure }));

    assert_eq!(unstarted_ref(&window).prompt.draft().text, "so far");
    let lost = "typing into the plain prompt: nvim took too long to start. /vim tries again";
    assert_eq!(told(&window), [lost]);
}

#[cfg(feature = "nvim-tests")]
#[tokio::test]
async fn typing_into_an_empty_session_views_nvim_carries_on_in_its_session() {
    let (_dir, mut window, _) = vim_launch();
    let Input::Vim(vim) = &unstarted_ref(&window).prompt else {
        panic!("the Empty Session View should type into nvim");
    };
    let mut events = vim.events();
    type_into_nvim(&mut window, &mut events, "hi").await;

    let submit = press(Key::Named(Named::Enter), Modifiers::COMMAND);
    let _ = window.update(Message::Key(submit));
    let submitted = |event: &VimEvent| matches!(event, VimEvent::Submitted(_));
    until_vim(&mut window, &mut events, submitted).await;
    assert_eq!(blocks(&window), [Block::Prompt("hi".into())]);
    type_into_nvim(&mut window, &mut events, "ok").await;

    assert_eq!(window.view_ref().prompt.draft().text, "ok");
}

/// Types `text` into the nvim of the Session View that had focus last, as the person would,
/// and passes on what that nvim reports, from `events`, until it holds `text`.
#[cfg(feature = "nvim-tests")]
async fn type_into_nvim(
    window: &mut Window,
    events: &mut (impl Stream<Item = VimEvent> + Unpin),
    text: &str,
) {
    for key in text.chars() {
        let typed = press(Key::Character(key.to_string().into()), Modifiers::empty());
        let _ = window.update(Message::Key(typed));
    }
    let typed = |event: &VimEvent| matches!(event, VimEvent::State(state) if state.text == text);
    until_vim(window, events, typed).await;
}

#[cfg(feature = "nvim-tests")]
#[tokio::test]
async fn the_nvim_of_an_empty_session_view_is_shut_down_when_its_session_keeps_its_own() {
    let (_dir, mut window, _) = vim_launch();
    let Input::Vim(vim) = &unstarted_ref(&window).prompt else {
        panic!("the Empty Session View should type into nvim");
    };
    let mut events = vim.events();
    type_into_nvim(&mut window, &mut events, "hi").await;

    chosen_in_list(&mut window, "1");

    // If the dropped nvim were left running, this would never end, and nextest would stop the
    // test.
    while events.next().await.is_some() {}
    assert_eq!(window.view_ref().id(), "1");
}

/// Draws `window` frame after frame as the running window does, keeping what its widgets
/// remember between frames, which a [`Simulator`] forgets.
struct Frames {
    /// What the widgets remember from the last frame.
    cache: runtime::user_interface::Cache,
    /// Draws the frames, off screen.
    renderer: iced_test::renderer::Renderer,
}

impl Frames {
    /// Starts with nothing drawn yet.
    fn new() -> Self {
        use iced::advanced::renderer::Headless;
        let renderer = iced::futures::executor::block_on(iced_test::renderer::Renderer::new(
            iced::Font::with_name("Fira Sans"),
            iced::Pixels(16.0),
            None,
        ))
        .expect("a headless renderer should start");
        Self {
            cache: runtime::user_interface::Cache::default(),
            renderer,
        }
    }

    /// Draws one frame of `window`, returning the messages its widgets produced.
    fn draw(&mut self, window: &Window) -> Vec<Message> {
        let mut ui = runtime::UserInterface::build(
            window.view(),
            Size::new(1024.0, 768.0),
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ));
        let mut messages = Vec::new();
        let _ = ui.update(
            &[redraw],
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        messages
    }
}

#[tokio::test]
async fn the_prompt_of_a_new_session_learns_its_width() {
    let (_dir, mut window) = vim_window(vec![]);
    let mut frames = Frames::new();
    let first = frames.draw(&window);
    assert!(
        matches!(said(first.clone())[..], [Message::PromptResized(_)]),
        "{first:?}"
    );
    for message in first {
        let _ = window.update(message);
    }

    start_new(&mut window);
    // Sessions a test opens never start in nvim, which outside tests they do if the person wants.
    window.view_mut().prompt.start_vim();
    let messages = frames.draw(&window);

    assert!(
        said(messages)
            .iter()
            .any(|message| matches!(message, Message::PromptResized(_))),
        "the new prompt should be told how wide it is"
    );
}

/// Returns what nvim reports when it holds `text` in `mode`, with the cursor at its end.
fn holding(text: &str, mode: VimMode) -> VimEvent {
    VimEvent::State(VimState {
        text: text.into(),
        cursor: text.len(),
        mode,
        selection: Vec::new(),
        line_numbers: Vec::new(),
        cmdline: None,
        message: None,
    })
}

/// Returns whether the prompt of the Session View that had focus last offers suggestions.
fn suggests(window: &Window) -> bool {
    let prompt = window
        .recent_prompt()
        .expect("a Session View should be there");
    prompt.suggestions_view().is_some()
}

#[tokio::test]
async fn the_prompt_keeps_its_place_as_suggestions_appear_and_go() {
    let (_dir, mut window) = vim_window(vec![]);
    let mut frames = Frames::new();
    for message in frames.draw(&window) {
        let _ = window.update(message);
    }

    for (mode, offered) in [(VimMode::Insert, true), (VimMode::Normal, false)] {
        let _ = vim_reports(&mut window, holding("/n", mode));
        assert_eq!(suggests(&window), offered, "in {mode:?}");
        let messages = said(frames.draw(&window));
        // A prompt drawn anew, having lost its place in the tree, is measured again.
        let measured = |message: &Message| matches!(message, Message::PromptResized(_));
        assert!(!messages.iter().any(measured), "in {mode:?}: {messages:?}");
    }
}

#[tokio::test]
async fn an_empty_session_views_nvim_offers_suggestions_and_its_session_goes_on_offering_them() {
    let (_dir, mut window, key) = vim_launch();
    let _ = window.update(Message::Vim(key, holding("/n", VimMode::Insert)));
    assert!(suggests(&window), "before the Session starts");

    let _ = window.update(Message::Vim(key, VimEvent::Submitted("hello".into())));
    let _ = window.update(Message::Vim(key, holding("/n", VimMode::Insert)));

    assert_eq!(window.view_ref().prompt.vim_key(), Some(key));
    assert!(suggests(&window), "once the Session has started");
}

#[tokio::test]
async fn nvim_started_by_the_vim_command_in_an_empty_session_view_offers_suggestions() {
    let (_dir, mut window, _) = launched(|_, _, _| {});

    let _ = send(&mut window, "/vim");
    let _ = vim_reports(&mut window, holding("/n", VimMode::Insert));

    assert!(suggests(&window));
}

#[tokio::test]
async fn nvim_started_by_the_vim_command_in_a_session_offers_suggestions() {
    let (_dir, mut window) = window(vec![]);

    let _ = send(&mut window, "/vim");
    let _ = vim_reports(&mut window, holding("/n", VimMode::Insert));

    assert!(suggests(&window));
}
