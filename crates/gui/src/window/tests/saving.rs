//! Tests of saving the window's Layout as it changes and opening on it at the next launch.

use std::cell::RefCell;
use std::rc::Rc;

use super::layout_keys::shape;
use super::sessions::summary;
use super::*;
use crate::layout::{Axis, Direction, Kind};
use crate::test_support::{Done, TestSessions, layout_directory, unstarted};

/// Opens a window on the project in `dir`, with the Sessions of ids `stored` listed there, as
/// a launch does. With `resume`, the Session of that id is opened first and shown, as
/// `--resume` asks, whether or not it is listed. Every Session named is stored if it is not
/// yet. Returns what the window's Sessions did, the opening of `resume` included.
fn launch(dir: &Path, stored: &[&str], resume: Option<&str>) -> (Window, Rc<RefCell<Done>>) {
    let mut ready = unstarted(dir);
    ready.stored = stored.iter().map(|id| summary(dir, id, 10)).collect();
    let mut sessions = TestSessions::new(dir);
    let done = Rc::clone(&sessions.done);
    ready.first = resume.map(|id| {
        let _ = summary(dir, id, 10);
        sessions.open(Start::Resume(id), None).unwrap()
    });
    ready.sessions = Box::new(sessions);
    (Window::open(ready), done)
}

/// Returns a new project directory that holds only the Layout saved in `dir`, for the next
/// launch to open on, since a window keeps its Sessions open until the test ends.
fn carried_over(dir: &Path) -> TempDir {
    let next = TempDir::new().unwrap();
    std::fs::create_dir_all(layout_directory(next.path())).unwrap();
    std::fs::copy(file(dir).path(), file(next.path()).path()).unwrap();
    next
}

/// Returns the file the Layout of the project in `dir` is saved in.
fn file(dir: &Path) -> LayoutFile {
    LayoutFile::in_directory(&layout_directory(dir))
}

/// Saves `layout` as the Layout of the project in `dir`, as an earlier run would have.
fn save(dir: &Path, layout: &Layout<SavedContent>) {
    file(dir).save(layout.saved(Clone::clone)).unwrap();
}

/// Returns the Layout of `window` in the form it is saved in.
fn saved_form(window: &Window) -> Saved<SavedContent> {
    window.layout.saved(SavedContent::of)
}

/// Returns a saved Session View of the Session with id `id`.
fn view(id: &str) -> SavedContent {
    SavedContent::SessionView {
        session: id.to_owned(),
    }
}

/// Returns a saved Empty Session View whose Session will work in the main checkout, on the
/// Connection called `connection`.
fn empty_on(connection: &str) -> SavedContent {
    SavedContent::EmptySessionView {
        place: Place::MainCheckout,
        connection: connection.to_owned(),
    }
}

/// Returns a saved Layout of a Sessions List and then a Content Panel for each of `others`,
/// side by side, with focus on the last.
fn side_by_side(others: impl IntoIterator<Item = SavedContent>) -> Layout<SavedContent> {
    let mut layout = Layout::new();
    layout.open(SavedContent::SessionsList, None);
    for other in others {
        layout.open(other, None);
    }
    layout
}

/// Presses each of `keys` in `window`, in order.
fn press(window: &mut Window, keys: impl IntoIterator<Item = LayoutKey>) {
    for key in keys {
        let _ = window.update(Message::Layout(key));
    }
}

#[tokio::test]
async fn the_layout_comes_back_at_the_next_launch_as_it_was_left() {
    let dir = TempDir::new().unwrap();
    let (mut window, _) = launch(dir.path(), &["1"], Some("1"));
    press(&mut window, [LayoutKey::Split(Axis::Vertical)]);
    let _ = send(&mut window, "/new-main");
    press(&mut window, [LayoutKey::Arrange(Kind::Tabs)]);
    press(&mut window, [LayoutKey::Focus(Direction::Left); 2]);
    assert_eq!(shape(&window), "h[list* t[1 new-main]]");
    let left = saved_form(&window);
    let next = carried_over(dir.path());

    let (window, done) = launch(next.path(), &["1"], None);

    assert_eq!(saved_form(&window), left);
    assert_eq!(shape(&window), "h[list* t[1 new-main]]");
    let tabs = window.layout.tab_panels()[0];
    assert_eq!(window.layout.shown_child(tabs), Some(0));
    assert!(window.views[0].has_agent());
    assert_eq!(done.borrow().opened, ["1"]);
}

#[tokio::test]
async fn resuming_gives_focus_to_the_sessions_view_in_the_saved_layout() {
    let dir = TempDir::new().unwrap();
    let mut saved = side_by_side([view("1"), view("2")]);
    let list = saved.recent(|content| *content == SavedContent::SessionsList);
    saved.focus(list.unwrap());
    save(dir.path(), &saved);

    let (window, _) = launch(dir.path(), &["1", "2"], Some("1"));

    assert_eq!(shape(&window), "h[list 1* 2]");
}

#[tokio::test]
async fn resuming_a_session_with_no_session_view_opens_one_where_choosing_it_would() {
    let dir = TempDir::new().unwrap();
    save(dir.path(), &side_by_side([view("1")]));
    let (beside, _) = launch(dir.path(), &["1", "2"], Some("2"));
    assert_eq!(shape(&beside), "h[list 1 2*]");

    let dir = TempDir::new().unwrap();
    save(dir.path(), &side_by_side([empty_on("work")]));
    let (into_empty, _) = launch(dir.path(), &["2"], Some("2"));
    assert_eq!(shape(&into_empty), "h[list 2*]");
}

#[tokio::test]
async fn without_resume_the_saved_focus_stands() {
    let dir = TempDir::new().unwrap();
    let mut saved = side_by_side([view("1"), view("2")]);
    let first = saved.recent(|content| *content == view("1"));
    saved.focus(first.unwrap());
    save(dir.path(), &saved);

    let (window, _) = launch(dir.path(), &["1", "2"], None);

    assert_eq!(shape(&window), "h[list 1* 2]");
}

#[tokio::test]
async fn a_missing_file_gives_the_layout_a_launch_starts_with_and_is_written_once_it_changes() {
    let dir = TempDir::new().unwrap();

    let (mut window, _) = launch(dir.path(), &[], Some("1"));

    assert_eq!(shape(&window), "h[list 1*]");
    assert!(!file(dir.path()).path().exists());
    let _ = window.update(Message::Tick);
    assert!(!file(dir.path()).path().exists());
    let _ = send(&mut window, "/new");
    assert_eq!(file(dir.path()).read(), Some(saved_form(&window)));
}

#[tokio::test]
async fn a_file_that_cannot_be_read_is_left_alone_until_the_layout_changes() {
    let other_version =
        r#"{ "version": 99, "layout": { "root": null, "focus": [], "recency": [] } }"#;
    for broken in ["{ not json", other_version] {
        let dir = TempDir::new().unwrap();
        let path = file(dir.path()).path();
        std::fs::create_dir_all(layout_directory(dir.path())).unwrap();
        std::fs::write(&path, broken).unwrap();

        let (mut window, _) = launch(dir.path(), &[], None);

        assert_eq!(shape(&window), "h[list new*]");
        let _ = window.update(Message::Tick);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        press(&mut window, [LayoutKey::Focus(Direction::Left)]);
        assert_eq!(file(dir.path()).read(), Some(saved_form(&window)));
    }
}

#[tokio::test]
async fn a_session_view_of_a_session_no_longer_stored_is_left_out_and_its_parent_tidied() {
    let dir = TempDir::new().unwrap();
    let mut saved = side_by_side([view("1")]);
    saved.split(Axis::Vertical);
    saved.open(view("9"), None);
    save(dir.path(), &saved);

    let (window, _) = launch(dir.path(), &["1"], None);

    assert_eq!(shape(&window), "h[list v[1*]]");
}

#[tokio::test]
async fn an_archived_session_is_gone_from_the_layout_the_next_launch_opens_on() {
    let dir = TempDir::new().unwrap();
    let (mut window, _) = launch(dir.path(), &["1", "2"], Some("1"));
    let _ = window.update(Message::Show("2".into()));
    assert_eq!(shape(&window), "h[list 1 2*]");
    let _ = send(&mut window, "/archive");
    let next = carried_over(dir.path());

    let (window, _) = launch(next.path(), &["1"], None);

    assert_eq!(shape(&window), "h[list 1*]");
}

#[tokio::test]
async fn an_empty_session_view_comes_back_on_its_connection_or_the_default_once_it_is_gone() {
    let dir = TempDir::new().unwrap();
    let names = TestSessions::new(dir.path()).connections();
    let kept = names
        .names
        .iter()
        .find(|name| **name != names.default)
        .unwrap();
    save(
        dir.path(),
        &side_by_side([empty_on(kept), empty_on("gone")]),
    );

    let (window, _) = launch(dir.path(), &[], None);

    let connections: Vec<_> = (window.layout.contents().into_iter())
        .filter_map(|(_, content)| content.unstarted())
        .map(|unstarted| (unstarted.place, unstarted.connection.clone()))
        .collect();
    let on = |name: &str| (Place::MainCheckout, name.to_owned());
    assert_eq!(connections, [on(kept), on(&names.default)]);
}

#[tokio::test]
async fn a_layout_left_empty_comes_back_empty() {
    let dir = TempDir::new().unwrap();
    let mut saved = Layout::new();
    saved.open(view("9"), None);
    save(dir.path(), &saved);

    let (window, _) = launch(dir.path(), &[], None);

    assert_eq!(shape(&window), "empty");
}

#[tokio::test]
async fn each_change_to_the_layout_is_written_as_it_happens() {
    let dir = TempDir::new().unwrap();
    let (mut window, _) = launch(dir.path(), &["1", "5"], Some("1"));
    let changes = [
        Message::NewSession,
        Message::Layout(LayoutKey::Move(Direction::Left)),
        Message::Layout(LayoutKey::Split(Axis::Vertical)),
        Message::Show("5".into()),
        Message::Layout(LayoutKey::Arrange(Kind::Tabs)),
        Message::Layout(LayoutKey::Focus(Direction::Left)),
        Message::ChangePanelType(PanelType::SessionView),
        Message::Layout(LayoutKey::Close),
    ];

    for change in changes {
        let before = file(dir.path()).read();
        let _ = window.update(change.clone());
        let after = file(dir.path()).read();
        assert_ne!(after, before, "{change:?} wrote nothing");
        assert_eq!(after, Some(saved_form(&window)), "after {change:?}");
    }
}

#[tokio::test]
async fn a_border_drag_is_written_once_the_border_is_let_go() {
    let dir = TempDir::new().unwrap();
    let (mut window, _) = launch(dir.path(), &[], Some("1"));
    let mut ui = simulator(window.view());
    let start = super::borders::on_border(&window, 300.0);
    ui.point_at(start);
    let pointer = |to: iced::Point| iced::Event::Mouse(mouse::Event::CursorMoved { position: to });
    let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let moves = [40.0, 80.0].map(|by| pointer(start + iced::Vector::new(by, 0.0)));
    let _ = ui.simulate([press, moves[0].clone(), moves[1].clone(), release]);
    let messages: Vec<_> = ui.into_messages().collect();
    let (drag, [Message::Resized]) = messages.split_at(messages.len() - 1) else {
        panic!("letting go should end the drag: {messages:?}");
    };

    for message in drag {
        let _ = window.update(message.clone());
        let _ = window.update(Message::Tick);
        assert!(!file(dir.path()).path().exists(), "written during the drag");
    }
    let _ = window.update(Message::Resized);

    assert_eq!(file(dir.path()).read(), Some(saved_form(&window)));
}

#[tokio::test]
async fn the_layout_is_saved_as_the_window_closes_for_a_rebuild_or_a_quit() {
    for exit in [Exit::Rebuild(NEW_BINARY.into()), Exit::Quit] {
        let dir = TempDir::new().unwrap();
        let (mut window, _) = launch(dir.path(), &[], Some("1"));
        let list = window.layout.recent(|content| content.listed().is_some());
        window.layout.set_share(list.unwrap(), 0.8);

        let _ = window.exit(&exit);

        assert_eq!(file(dir.path()).read(), Some(saved_form(&window)));
    }
}

#[tokio::test]
async fn a_rebuild_relaunches_into_the_layout_the_window_left() {
    let (dir, mut window) = building_with(built_at_once, vec![]);
    let _ = send(&mut window, "/new");
    press(&mut window, [LayoutKey::Focus(Direction::Left)]);
    assert_eq!(shape(&window), "h[list 1* new]");
    let built = produced(send(&mut window, "/rebuild")).await;
    for message in built {
        let _ = window.update(message);
    }
    assert!(relaunched(&window).is_some());
    let left = saved_form(&window);
    let next = carried_over(dir.path());

    let (window, _) = launch(next.path(), &["1"], Some("1"));

    assert_eq!(saved_form(&window), left);
}

#[tokio::test]
async fn a_layout_that_cannot_be_written_says_why() {
    let dir = TempDir::new().unwrap();
    std::fs::write(layout_directory(dir.path()), "not a directory").unwrap();
    let (mut window, _) = launch(dir.path(), &[], Some("1"));

    press(&mut window, [LayoutKey::Focus(Direction::Left)]);

    let [Block::Notice(notice)] = blocks(&window) else {
        panic!("one notice: {:?}", blocks(&window));
    };
    assert!(
        notice.starts_with("could not save the Layout: "),
        "{notice}"
    );
}

#[tokio::test]
async fn sessions_of_restored_session_views_are_opened_once_and_parked_turns_carry_on() {
    let dir = TempDir::new().unwrap();
    let go = Entry::User { text: "go".into() };
    crate::test_support::store(dir.path(), "3", &[go, Entry::TurnParked]);
    save(dir.path(), &side_by_side([view("1"), view("3")]));
    let mut ready = unstarted(dir.path());
    let mut parked = summary(dir.path(), "3", 10);
    parked.parked = true;
    ready.stored = vec![summary(dir.path(), "1", 10), parked];
    let mut sessions = TestSessions::new(dir.path());
    sessions.scripts.push_back(vec![]);
    sessions.scripts.push_back(vec![Ok(reply("carried on"))]);
    let done = Rc::clone(&sessions.done);
    ready.first = Some(sessions.open(Start::Resume("1"), None).unwrap());
    ready.sessions = Box::new(sessions);

    let window = Window::open(ready);

    assert_eq!(done.borrow().opened, ["1", "3"]);
    let carried = &window.views[window.position("3").unwrap()];
    assert!(carried.state().in_turn());
}

#[tokio::test]
async fn a_restored_session_that_cannot_open_keeps_its_session_view_and_says_why() {
    let dir = TempDir::new().unwrap();
    save(dir.path(), &side_by_side([view("2")]));
    let mut ready = unstarted(dir.path());
    let mut sessions = TestSessions::new(dir.path());
    sessions.broken = true;
    ready.stored = vec![summary(dir.path(), "2", 10)];
    ready.sessions = Box::new(sessions);

    let window = Window::open(ready);

    assert_eq!(shape(&window), "h[list 2*]");
    let failed = notice("could not open the Session: the Session is open elsewhere");
    assert_eq!(blocks(&window), [failed]);
}
