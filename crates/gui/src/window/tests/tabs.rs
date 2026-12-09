//! Tests of the tab bar across the top of each Tab Panel: what its tabs say and mark, what a
//! click on one does, and that drawing tab bars leaves what Content Panels remember alone.

use super::borders::{cursor_at, on_border};
use super::layout_keys::{pressed, shape};
use super::*;
use crate::layout::{Axis, Direction, Kind};

/// The Session Name the tests give the Session a window opens with.
const NAME: &str = "fix the parser";

/// Returns the innermost Tab Panel of `window` that the Content Panel `panel` is inside, which
/// a test that calls this counts on there being.
fn tab_panel_around(window: &Window, panel: PanelId) -> PanelId {
    let mut tab_panels = window.layout.tab_panels().into_iter().rev();
    let around = |tabs: &PanelId| {
        let tabs = window.layout.tabs(*tabs).into_iter();
        tabs.map(|tab| tab.contents)
            .any(|inside| inside.contains(&panel))
    };
    tab_panels.find(around).expect("a Tab Panel around it")
}

/// Returns what each tab of the Tab Panel around the Panel `panel` says in full.
fn words(window: &Window, panel: PanelId) -> Vec<String> {
    let tabs = window.tabs(tab_panel_around(window, panel)).into_iter();
    tabs.map(|tab| tab.words()).collect()
}

/// Returns the Sessions List of `window`, which a test that calls this counts on there being.
fn list(window: &Window) -> PanelId {
    let list = window.layout.recent(|content| !content.is_view());
    list.expect("a Sessions List")
}

/// Opens a window on a Session named [`NAME`] beside the Sessions List, with an Empty Session
/// View after it that has focus, all three in one Tab Panel.
fn three_tabs() -> (TempDir, Window) {
    let (dir, mut window) = window(vec![]);
    window.view_mut().rename(Some(NAME));
    let _ = window.update(Message::NewSession);
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    (dir, window)
}

#[tokio::test]
async fn each_tab_is_named_after_what_its_content_panel_shows() {
    let (_dir, window) = three_tabs();
    assert_eq!(shape(&window), "t[list 1 new*]");

    let list = list(&window);
    assert_eq!(words(&window, list), ["Sessions", NAME, "New Session"]);
    let tabs = window.tabs(tab_panel_around(&window, list));
    let shown: Vec<bool> = tabs.iter().map(|tab| tab.shown).collect();
    assert_eq!(shown, [false, false, true]);
    assert!(tabs.iter().all(|tab| !tab.waiting));
}

#[tokio::test]
async fn a_build_info_tab_is_named_after_the_panel_type() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);
    let _ = window.update(Message::In(
        list,
        Box::new(Message::ChangePanelType(PanelType::BuildInfo)),
    ));
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);

    let untitled = sstack::session::listed_name(None);
    assert_eq!(words(&window, list), ["Build Info", untitled.as_str()]);
}

#[tokio::test]
async fn a_menu_bar_tab_is_named_after_the_panel_type() {
    let (_dir, mut window) = window(vec![]);
    let list = list(&window);
    let _ = window.update(Message::In(
        list,
        Box::new(Message::ChangePanelType(PanelType::MenuBar)),
    ));
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);

    let untitled = sstack::session::listed_name(None);
    assert_eq!(words(&window, list), ["Menu Bar", untitled.as_str()]);
}

#[tokio::test]
async fn a_tab_holding_several_panels_is_named_after_the_one_with_focus_last_and_counts_the_rest() {
    let (_dir, mut window) = three_tabs();
    pressed(&mut window, [LayoutKey::Focus(Direction::Left)]);
    pressed(&mut window, [LayoutKey::Split(Axis::Vertical)]);
    let _ = window.update(Message::NewMainSession);
    let _ = window.update(Message::NewMainSession);
    assert_eq!(shape(&window), "t[list v[1 new-main new-main*] new]");
    let list = list(&window);
    assert_eq!(
        words(&window, list),
        ["Sessions", "New Session +2", "New Session"]
    );

    pressed(&mut window, [LayoutKey::Focus(Direction::Up); 2]);
    assert_eq!(
        words(&window, list),
        ["Sessions", "fix the parser +2", "New Session"]
    );
}

#[tokio::test]
async fn a_session_view_whose_session_has_no_name_yet_is_named_as_the_sessions_list_names_it() {
    let (_dir, mut window) = window(vec![]);
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    let untitled = sstack::session::listed_name(None);
    assert_eq!(
        words(&window, list(&window)),
        ["Sessions", untitled.as_str()]
    );
}

/// Opens a window whose Session asks about a shell command, with a second Session focused
/// beside it, returning the window's reports for the rest of the Turn.
async fn asking_beside_another() -> (
    TempDir,
    Window,
    impl Stream<Item = SessionReport> + Unpin + use<>,
) {
    let (dir, mut window) = window(vec![Ok(bash_call("touch ran"))]);
    let mut reports = reports(&window);
    let _ = send(&mut window, "go");
    until_asked(&mut window, &mut reports).await;
    start_new(&mut window);
    (dir, window, reports)
}

/// The icon a Sessions List row draws for a Session that waits for an answer.
fn alert() -> String {
    char::from(lucide_icons::Icon::CircleAlert).to_string()
}

#[tokio::test]
async fn a_tab_whose_session_waits_for_an_answer_is_marked_as_its_row_is() {
    let (_dir, mut window, _reports) = asking_beside_another().await;
    window.layout.close(list(&window));
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    assert_eq!(shape(&window), "t[1 2*]");

    let second = window.panel_of("2").unwrap();
    let waiting: Vec<bool> = window
        .tabs(tab_panel_around(&window, second))
        .iter()
        .map(|tab| tab.waiting)
        .collect();
    assert_eq!(waiting, [true, false]);
    let mut ui = simulator(window.view());
    assert!(ui.find(alert().as_str()).is_ok(), "the mark is drawn");
    assert!(
        ui.find("go").is_ok(),
        "the tab is named after the first prompt"
    );
}

#[tokio::test]
async fn a_tab_whose_child_holds_a_waiting_session_is_marked() {
    let (_dir, mut window, _reports) = asking_beside_another().await;
    assert_eq!(shape(&window), "h[list 1 2*]");
    pressed(
        &mut window,
        [
            LayoutKey::Focus(Direction::Left),
            LayoutKey::Split(Axis::Vertical),
        ],
    );
    let _ = window.update(Message::NewSession);
    pressed(
        &mut window,
        [
            LayoutKey::FocusParent,
            LayoutKey::Arrange(Kind::Tabs),
            LayoutKey::Focus(Direction::Right),
        ],
    );
    assert_eq!(shape(&window), "t[list v[1 new] 2*]");

    let second = window.panel_of("2").unwrap();
    let tabs = window.tabs(tab_panel_around(&window, second));
    assert_eq!(tabs[1].words(), "New Session +1");
    let waiting: Vec<bool> = tabs.iter().map(|tab| tab.waiting).collect();
    assert_eq!(waiting, [false, true, false]);
    assert!(simulator(window.view()).find(alert().as_str()).is_ok());
}

#[tokio::test]
async fn clicking_a_tab_shows_it_gives_focus_into_it_and_counts_its_session_as_seen() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut first = reports(&window);
    let _ = send(&mut window, "go");
    start_new(&mut window);
    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    let _ = until_turn_ends_on(&mut window, &mut first).await;
    let activity = |window: &Window| window.views[0].activity();
    assert_eq!(activity(&window), sessions_list::Activity::Done);

    let mut ui = simulator(window.view());
    let _ = ui.click("go").unwrap();
    let clicked: Vec<_> = ui.into_messages().collect();
    let first_view = window.panel_of("1").unwrap();
    assert!(
        matches!(clicked[..], [Message::Tab(panel)] if panel == first_view),
        "{clicked:?}"
    );
    let task = window.update(Message::Tab(first_view));

    assert_eq!(task.units(), 1, "the keyboard goes to the tab's prompt");
    assert_eq!(shape(&window), "t[list 1* 2]");
    assert_eq!(activity(&window), sessions_list::Activity::Idle);
    assert!(
        simulator(window.view())
            .find(Part::Prompt.id(first_view))
            .is_ok()
    );
}

#[tokio::test]
async fn clicking_the_tab_of_a_split_panel_gives_focus_to_the_panel_in_it_that_had_it_last() {
    let (_dir, mut window) = three_tabs();
    pressed(&mut window, [LayoutKey::Focus(Direction::Left)]);
    pressed(&mut window, [LayoutKey::Split(Axis::Vertical)]);
    let _ = window.update(Message::NewMainSession);
    pressed(&mut window, [LayoutKey::Focus(Direction::Up)]);
    let named = window.panel_of("1").unwrap();
    pressed(&mut window, [LayoutKey::Focus(Direction::Right)]);
    assert_eq!(shape(&window), "t[list v[1 new-main] new*]");

    interact(&mut window, |ui| {
        let _ = ui.click(format!("{NAME} +1").as_str()).unwrap();
    });

    assert_eq!(shape(&window), "t[list v[1* new-main] new]");
    assert!(window.layout.on_show(named));
}

#[tokio::test]
async fn layout_keys_step_through_tabs_and_out_to_the_neighbour_with_the_bar_drawn() {
    let (_dir, mut window) = window(vec![]);
    start_new(&mut window);
    pressed(
        &mut window,
        [
            LayoutKey::Arrange(Kind::Tabs),
            LayoutKey::Focus(Direction::Left),
            LayoutKey::Focus(Direction::Left),
            LayoutKey::Move(Direction::Up),
            LayoutKey::ToggleSplit,
        ],
    );
    assert_eq!(shape(&window), "h[list* t[1 2]]");
    let [first, second] = ["1", "2"].map(|id| window.panel_of(id).unwrap());

    let steps = [
        (Direction::Right, "h[list t[1* 2]]"),
        (Direction::Right, "h[list t[1 2*]]"),
        (Direction::Right, "h[list t[1 2*]]"),
        (Direction::Left, "h[list t[1* 2]]"),
        (Direction::Left, "h[list* t[1 2]]"),
    ];
    for (direction, after) in steps {
        pressed(&mut window, [LayoutKey::Focus(direction)]);
        assert_eq!(shape(&window), after, "after {direction:?}");
        let on_second = after.contains("2*");
        let tabs = window.tabs(tab_panel_around(&window, first));
        let shown: Vec<bool> = tabs.iter().map(|tab| tab.shown).collect();
        assert_eq!(shown, [!on_second, on_second], "after {direction:?}");
        let mut ui = simulator(window.view());
        let (drawn, hidden) = if on_second {
            (second, first)
        } else {
            (first, second)
        };
        assert!(
            ui.find(Part::Prompt.id(drawn)).is_ok(),
            "after {direction:?}"
        );
        assert!(
            ui.find(Part::Prompt.id(hidden)).is_err(),
            "after {direction:?}"
        );
    }
}

#[tokio::test]
async fn the_outline_of_a_content_panel_in_a_tab_stays_clear_of_the_tab_bar() {
    let (_dir, window) = three_tabs();
    let area = euclid::rect(0.0, 0.0, 1000.0, 700.0);
    let [bar] = window.layout.tab_bars(room(area))[..] else {
        panic!("one tab bar should be placed");
    };
    let [shown] = window.layout.place(room(area))[..] else {
        panic!("one Content Panel should be placed");
    };

    let outline = window.outline(area).unwrap();
    assert_eq!(outline, shown.rect.inflate(OUTSET, OUTSET));
    assert!(!outline.intersects(&bar.rect), "{outline:?} {bar:?}");
    assert!(bar.rect.max_y() < shown.rect.min_y());
}

#[tokio::test]
async fn a_border_below_a_tab_bar_is_where_the_panels_beside_it_are_placed() {
    let (_dir, mut window) = window(vec![]);
    pressed(&mut window, [LayoutKey::Split(Axis::Horizontal)]);
    let _ = window.update(Message::NewSession);
    pressed(
        &mut window,
        [LayoutKey::FocusParent, LayoutKey::Arrange(Kind::Tabs)],
    );
    assert_eq!(shape(&window), "t[list h[1 new]*]");

    let below_bar = on_border(&window, 300.0);
    assert_eq!(
        cursor_at(&window, below_bar),
        mouse::Interaction::ResizingHorizontally
    );
    let in_bar = iced::Point::new(below_bar.x, SPACING + tab_bar::HEIGHT / 2.0);
    assert_ne!(
        cursor_at(&window, in_bar),
        mouse::Interaction::ResizingHorizontally
    );
}

#[tokio::test]
async fn a_transcript_and_a_prompt_keep_what_they_remember_as_tab_bars_come_and_go() {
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
    let check = |frames: &mut Frames, window: &Window, after: &str| {
        let (_, remembered) = frames.frame(window, |_, _, _| Vec::new());
        assert_eq!(remembered.offset, Some(scrolled), "scroll after {after}");
        assert!(remembered.prompt_focused, "keyboard after {after}");
    };

    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    assert_eq!(shape(&window), "t[list 1*]");
    check(&mut frames, &window, "a Split Panel became a Tab Panel");
    pressed(&mut window, [LayoutKey::ToggleSplit]);
    check(&mut frames, &window, "it became a Split Panel again");

    pressed(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    let first = window.panel_of("1").unwrap();
    let _ = window.update(Message::Tab(list(&window)));
    let (_, hidden) = frames.frame(&window, |_, _, _| Vec::new());
    assert_eq!(hidden.offset, None, "the Session View is not on show");
    let _ = window.update(Message::Tab(first));
    check(&mut frames, &window, "its tab came back on show");
}
