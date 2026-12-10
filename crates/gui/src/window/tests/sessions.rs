//! Tests of the window with several Sessions: switching between them, the Sessions List, and the
//! Human Commands that open, archive and rename them.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use iced::keyboard::Modifiers;
use rel::session::SessionSummary;

use super::*;
use crate::test_support::{Done, TestSessions, path_of, store, worktree_of};

/// Opens a window like [`window`], whose later Sessions come from `sessions` once `configure`
/// has set them up, returning what those Sessions did.
fn window_with(
    script: Vec<Scripted>,
    configure: impl FnOnce(&Path, &mut TestSessions),
) -> (TempDir, Window, Rc<RefCell<Done>>) {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), script, &[]);
    let mut sessions = TestSessions::new(dir.path());
    configure(dir.path(), &mut sessions);
    let done = Rc::clone(&sessions.done);
    ready.sessions = Box::new(sessions);
    (dir, Window::open(ready), done)
}

/// Returns the ids of the window's Sessions in the order the Sessions List lists them.
fn listed(window: &Window) -> Vec<String> {
    let queue = window.queue();
    queue
        .iter()
        .map(|index| window.views[*index].id().to_owned())
        .collect()
}

/// Returns how the Sessions List shows the Session with id `id`.
fn row_of(window: &Window, id: &str) -> sessions_list::Row {
    let index = window
        .position(id)
        .expect("the window should have the Session");
    window.views[index].row(SystemTime::now())
}

/// Takes the reports of the Session with id `id`, which only the first call gets.
fn reports_of(window: &Window, id: &str) -> impl Stream<Item = SessionReport> + Unpin + use<> {
    let index = window
        .position(id)
        .expect("the window should have the Session");
    window.views[index]
        .reports()
        .expect("the Session should be open")
        .stream()
}

/// Passes `reports` of the Session with id `id` to `window` until a Turn ends there.
async fn until_turn_ends_in(
    window: &mut Window,
    id: &str,
    reports: &mut (impl Stream<Item = SessionReport> + Unpin),
) {
    loop {
        let report = reports.next().await.expect("the Turn should end");
        let ended = matches!(report, SessionReport::TurnEnded(_));
        let _ = window.update(Message::Report(id.to_owned(), report));
        if ended {
            return;
        }
    }
}

/// Describes the Session with id `id` stored in `dir`, which the person started by saying
/// "session" and its id, last changed `age` seconds before now. It is stored, blank, unless the
/// test already has.
pub(super) fn summary(dir: &Path, id: &str, age: u64) -> SessionSummary {
    if !path_of(dir, id).exists() {
        store(dir, id, &[]);
    }
    SessionSummary {
        path: path_of(dir, id),
        first_prompt: Some(format!("session {id}")),
        name: None,
        modified: SystemTime::now() - Duration::from_secs(age),
        parked: false,
        scratch: false,
    }
}

/// Opens a window on Session 1 with Sessions 2, 3 and 4 stored, which have waited 30, 20 and 10
/// seconds.
fn with_stored() -> (TempDir, Window) {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    ready.stored = vec![
        summary(dir.path(), "3", 20),
        summary(dir.path(), "2", 30),
        summary(dir.path(), "4", 10),
    ];
    (dir, Window::open(ready))
}

#[tokio::test]
async fn the_new_command_opens_an_empty_session_view_beside_the_others_and_starts_nothing() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});

    let _ = send(&mut window, "/new");

    assert_eq!(super::layout_keys::shape(&window), "h[list 1 new*]");
    assert_eq!(window.views.len(), 1);
    assert!(window.on_screen().is_none());
    assert_eq!(done.borrow().started, []);
}

#[tokio::test]
async fn the_new_button_and_its_shortcut_open_empty_session_views() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});

    interact(&mut window, |ui| {
        let _ = ui.click("New").unwrap();
    });
    let _ = window.update(Message::NewSession);

    assert_eq!(super::layout_keys::shape(&window), "h[list 1 new new*]");
    assert_eq!(done.borrow().started, []);
}

#[tokio::test]
async fn sessions_run_side_by_side() {
    let (_dir, mut window, _) = window_with(vec![Ok(bash_call("touch ran"))], |_, sessions| {
        sessions.scripts.push_back(vec![Ok(reply("from two"))]);
    });
    let mut first = reports_of(&window, "1");
    let _ = send(&mut window, "go");
    until_asked(&mut window, &mut first).await;
    let _ = send(&mut window, "/new");

    let _ = send(&mut window, "hello");
    let mut second = reports_of(&window, "2");
    until_turn_ends_in(&mut window, "2", &mut second).await;

    assert_eq!(
        blocks(&window).last(),
        Some(&Block::Reply("from two".into()))
    );
    assert_eq!(
        row_of(&window, "1").activity,
        sessions_list::Activity::Blocked
    );
    let _ = window.update(Message::Show("1".into()));
    assert!(simulator(window.view()).find("touch ran").is_ok());
}

#[tokio::test]
async fn a_turn_that_ends_unseen_is_marked_until_its_session_is_shown() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let mut first = reports_of(&window, "1");
    let _ = send(&mut window, "go");
    start_new(&mut window);
    close_view(&mut window, "1");

    until_turn_ends_in(&mut window, "1", &mut first).await;

    assert_eq!(row_of(&window, "1").activity, sessions_list::Activity::Done);
    assert_eq!(blocks(&window), []);
    let _ = window.update(Message::Show("1".into()));
    assert_eq!(row_of(&window, "1").activity, sessions_list::Activity::Idle);
    assert_eq!(blocks(&window).last(), Some(&Block::Reply("done".into())));
}

#[tokio::test]
async fn a_failed_turn_on_another_session_is_marked() {
    let (_dir, mut window) = window(vec![Err("the model is down".into())]);
    let mut first = reports_of(&window, "1");
    let _ = send(&mut window, "go");
    let _ = send(&mut window, "/new");
    close_view(&mut window, "1");

    until_turn_ends_in(&mut window, "1", &mut first).await;

    assert_eq!(
        row_of(&window, "1").activity,
        sessions_list::Activity::Failed
    );
}

#[tokio::test]
async fn what_the_person_typed_stays_with_its_session() {
    let (_dir, mut window) = window(vec![]);
    for message in typed("half done") {
        let _ = window.update(message);
    }

    let _ = window.update(Message::NewSession);
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "");
    let _ = window.update(Message::Show("1".into()));

    assert_eq!(window.view_ref().prompt.draft().text, "half done");
}

#[tokio::test]
async fn a_stored_scratch_session_reopens_as_one() {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    let mut scratch = summary(dir.path(), "5", 20);
    scratch.scratch = true;
    ready.stored = vec![scratch, summary(dir.path(), "6", 10)];
    let sessions = TestSessions::new(dir.path());
    let done = Rc::clone(&sessions.done);
    ready.sessions = Box::new(sessions);
    let mut window = Window::open(ready);

    let _ = window.update(Message::Show("5".into()));
    let _ = window.update(Message::Show("6".into()));

    assert_eq!(done.borrow().opened, ["5", "6"]);
    assert_eq!(done.borrow().scratch_resumed, ["5"]);
}

#[tokio::test]
async fn the_sessions_list_lists_sessions_longest_wait_first() {
    let (_dir, window) = with_stored();

    assert_eq!(listed(&window), ["2", "3", "4", "1"]);
    let mut ui = simulator(window.view());
    for name in ["session 2", "session 3", "session 4", "new session"] {
        assert!(ui.find(name).is_ok(), "{name} should be listed");
    }
}

#[tokio::test]
async fn the_sessions_list_draws_no_activity_words_and_shows_long_names_whole() {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    let mut long = summary(dir.path(), "2", 30);
    long.name = Some("a name far too long to fit in the Sessions List".into());
    ready.stored = vec![long];
    let window = Window::open(ready);

    let mut ui = simulator(window.view());

    assert!(
        ui.find("a name far too long to fit in the Sessions List")
            .is_ok()
    );
    assert!(
        ui.find("idle").is_err(),
        "activity words should not be drawn"
    );
}

#[tokio::test]
async fn a_click_in_the_sessions_list_shows_that_session_and_resumes_it() {
    let (_dir, mut window) = with_stored();
    assert!(!window.views[window.position("3").unwrap()].has_agent());

    interact(&mut window, |ui| {
        let _ = ui.click("session 3").unwrap();
    });

    assert_eq!(window.view_ref().id(), "3");
    assert!(window.view_ref().has_agent());
}

#[tokio::test]
async fn the_longest_wait_is_a_key_away_and_skips_the_session_on_screen() {
    let (_dir, mut window) = with_stored();

    let _ = window.update(Message::LongestWaiting);
    assert_eq!(window.view_ref().id(), "2");
    let _ = window.update(Message::LongestWaiting);
    assert_eq!(window.view_ref().id(), "3");
}

#[tokio::test]
async fn with_nothing_else_waiting_the_longest_wait_key_stays_put() {
    let (_dir, mut window) = window(vec![]);

    let _ = window.update(Message::LongestWaiting);

    assert_eq!(window.view_ref().id(), "1");
}

#[tokio::test]
async fn a_session_that_cannot_open_leaves_the_person_where_they_were() {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    ready.stored = vec![summary(dir.path(), "2", 30)];
    let mut sessions = TestSessions::new(dir.path());
    sessions.broken = true;
    ready.sessions = Box::new(sessions);
    let mut window = Window::open(ready);

    let _ = window.update(Message::Show("2".into()));
    assert_eq!(window.view_ref().id(), "1");
    let failed = notice("could not open the Session: the Session is open elsewhere");
    assert_eq!(blocks(&window), [failed]);

    let _ = send(&mut window, "/new");
    let _ = send(&mut window, "hello");
    let _ = window.update(Message::Show("2".into()));

    let unstarted = unstarted_ref(&window);
    assert_eq!(unstarted.prompt.draft().text, "hello");
    let told = [
        "could not start a new Session: the Session is open elsewhere",
        "could not open the Session: the Session is open elsewhere",
    ];
    assert_eq!(unstarted.notices, told);
    assert_eq!(super::layout_keys::shape(&window), "h[list 1 new*]");
}

#[tokio::test]
async fn interrupting_refuses_to_quit_over_work_in_another_session() {
    let (_dir, mut window) = window(vec![Ok(bash_call("touch ran"))]);
    let mut first = reports_of(&window, "1");
    let _ = send(&mut window, "go");
    until_asked(&mut window, &mut first).await;
    start_new(&mut window);

    assert_eq!(window.update(Message::Interrupt).units(), 0);

    let refused = notice("other Sessions are still working, so use /quit to stop them too");
    assert_eq!(blocks(&window), [refused]);
}

#[tokio::test]
async fn reports_from_a_session_the_window_does_not_have_are_ignored() {
    let (_dir, mut window) = window(vec![]);

    let report = SessionReport::Notice("hi".into());
    let _ = window.update(Message::Report("9".into(), report));

    assert_eq!(blocks(&window), []);
}

#[tokio::test]
async fn opening_carries_on_parked_turns_in_stored_sessions() {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    let go = Entry::User { text: "go".into() };
    store(dir.path(), "2", &[go, Entry::TurnParked]);
    let mut parked = summary(dir.path(), "2", 30);
    parked.parked = true;
    ready.stored = vec![parked];
    let mut sessions = TestSessions::new(dir.path());
    sessions.scripts.push_back(vec![Ok(reply("carried on"))]);
    ready.sessions = Box::new(sessions);

    let window = Window::open(ready);

    let carried = &window.views[window.position("2").unwrap()];
    assert!(carried.state().in_turn());
    assert_eq!(window.view_ref().id(), "1");
}

#[tokio::test]
async fn a_parked_session_that_cannot_open_stays_parked_and_says_so() {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    let mut parked = summary(dir.path(), "2", 30);
    parked.parked = true;
    ready.stored = vec![parked];
    let mut sessions = TestSessions::new(dir.path());
    sessions.broken = true;
    ready.sessions = Box::new(sessions);

    let window = Window::open(ready);

    assert_eq!(
        row_of(&window, "2").activity,
        sessions_list::Activity::Parked
    );
    let failed = notice("could not carry on a Session: the Session is open elsewhere");
    assert_eq!(blocks(&window), [failed]);
}

#[tokio::test]
async fn archiving_puts_the_session_away_and_leaves_the_others_as_they_were() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});
    start_new(&mut window);

    let _ = send(&mut window, "/archive");

    assert_eq!(done.borrow().archived, ["2"]);
    assert_eq!(listed(&window), ["1"]);
    assert_eq!(window.view_ref().id(), "1");
}

#[tokio::test]
async fn archiving_the_only_session_view_closes_it_and_opens_nothing_in_its_place() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});

    let _ = send(&mut window, "/archive");

    assert_eq!(done.borrow().archived, ["1"]);
    assert_eq!(listed(&window), Vec::<String>::new());
    assert!(window.on_screen().is_none());
    let left: Vec<_> = window.layout.contents().into_iter().collect();
    assert!(
        matches!(left[..], [(_, Content::SessionsList(_))]),
        "only the Sessions List should be left"
    );
}

#[tokio::test]
async fn archiving_does_nothing_unless_a_session_view_has_focus() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});
    let (list, _) = window.layout.contents()[0];

    let _ = window.update(Message::FocusClose(list));
    let _ = window.update(Message::Archive);

    assert_eq!(done.borrow().archived.len(), 0);
    assert_eq!(listed(&window), ["1"]);
}

#[tokio::test]
async fn command_w_closes_the_session_view_and_archives_nothing() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});

    super::layout_keys::heard(&mut window, super::layout_keys::command_w());

    assert_eq!(done.borrow().archived.len(), 0);
    assert_eq!(listed(&window), ["1"]);
    assert_eq!(super::layout_keys::shape(&window), "h[list*]");
}

#[tokio::test]
async fn a_session_with_a_turn_running_cannot_be_archived() {
    let (_dir, mut window, done) = window_with(vec![Ok(reply("busy"))], |_, _| {});
    let _ = send(&mut window, "go");

    let _ = send(&mut window, "/archive --force");

    assert_eq!(done.borrow().archived.len(), 0);
    let refused = notice("a Turn is already running in this Session");
    assert_eq!(blocks(&window).last(), Some(&refused));
}

#[tokio::test]
async fn an_archive_request_puts_the_session_away_once_its_turn_ends() {
    let (_dir, mut window, done) = window_with(vec![Ok(reply("busy"))], |_, _| {});
    let _ = send(&mut window, "go");
    let id = window.view_ref().id().to_owned();

    let _ = window.update(Message::Report(id.clone(), SessionReport::ArchiveRequested));
    let _ = window.update(Message::Report(
        id,
        SessionReport::TurnEnded(Ok(TurnEnd::Finished)),
    ));

    assert_eq!(done.borrow().archived, ["1"]);
}

#[tokio::test]
async fn work_that_would_be_lost_stops_archiving_unless_forced() {
    let (_dir, mut window, done) = window_with(vec![], |_, sessions| {
        sessions.unfinished = Some("the worktree has changes".into());
    });

    let _ = send(&mut window, "/archive");
    assert_eq!(done.borrow().archived.len(), 0);
    let refused = notice("not archived: the worktree has changes");
    assert_eq!(blocks(&window), [refused]);

    let _ = send(&mut window, "/archive --force");
    assert_eq!(done.borrow().archived, ["1"]);
}

#[tokio::test]
async fn archiving_leaves_the_window_at_once_and_reports_when_it_finishes() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});

    let task = send(&mut window, "/archive");

    assert_eq!(done.borrow().archived, ["1"]);
    assert_eq!(listed(&window), Vec::<String>::new());

    let messages = produced(task).await;
    let [Message::Archived(id, Ok(()))] = messages.as_slice() else {
        panic!("the archive should finish: {messages:?}");
    };
    assert_eq!(id, "1");
}

#[tokio::test]
async fn a_failed_archive_lists_the_session_again() {
    let (_dir, mut window, _done) = window_with(vec![], |_, sessions| {
        sessions.archive_error = Some("git said no".into());
    });

    let task = send(&mut window, "/archive");

    assert_eq!(listed(&window), Vec::<String>::new());

    let messages = produced(task).await;
    let [Message::Archived(id, Err(error))] = messages.as_slice() else {
        panic!("the archive should fail: {messages:?}");
    };
    assert_eq!(id, "1");
    assert_eq!(error, "git said no");

    let _ = window.update(Message::Archived(id.clone(), Err(error.clone())));

    assert_eq!(listed(&window), ["1"]);
    let failure = notice("not archived: git said no");
    assert_eq!(blocks(&window), [failure]);
}

#[tokio::test]
async fn a_failed_archive_stays_on_the_session_still_on_screen() {
    let (_dir, mut window, _done) = window_with(vec![], |_, sessions| {
        sessions.archive_error = Some("git said no".into());
    });
    start_new(&mut window);

    let task = send(&mut window, "/archive");

    let messages = produced(task).await;
    let [Message::Archived(id, Err(error))] = messages.as_slice() else {
        panic!("the archive should fail: {messages:?}");
    };
    assert_eq!(id, "2");
    let _ = window.update(Message::Archived(id.clone(), Err(error.clone())));

    assert_eq!(window.view_ref().id(), "1");
    assert!(listed(&window).contains(&"2".to_owned()));
}

#[tokio::test]
async fn archiving_a_session_beside_another_closes_its_session_view_and_opens_none() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});
    start_new(&mut window);

    let _ = send(&mut window, "/archive");

    assert_eq!(done.borrow().archived, ["2"]);
    assert_eq!(listed(&window), ["1"]);
    assert_eq!(window.view_ref().id(), "1");
    assert_eq!(window.layout.contents().len(), 2);
}

#[tokio::test]
async fn archiving_from_the_menu_puts_the_session_away_and_moves_on() {
    let (_dir, mut window, done) = window_with(vec![], |_, _| {});
    start_new(&mut window);
    close_view(&mut window, "1");

    interact(&mut window, |ui| {
        let _ = ui.click("Session").unwrap();
    });
    interact(&mut window, |ui| {
        let _ = ui.click("Archive").unwrap();
    });

    assert_eq!(done.borrow().archived, ["2"]);
    assert_eq!(listed(&window), ["1"]);
}

#[tokio::test]
async fn the_archive_menu_item_does_nothing_while_a_turn_runs() {
    let (_dir, mut window) = window(vec![Ok(reply("busy"))]);
    let _ = send(&mut window, "go");
    let _ = window.update(Message::Menu(MenuEvent::Toggle));

    let mut ui = simulator(window.view());
    let _ = ui.click("Archive").unwrap();

    assert_eq!(said(ui.into_messages()).len(), 0);
}

#[tokio::test]
async fn renaming_lists_the_session_by_its_new_name_until_it_is_taken_away() {
    let (_dir, mut window) = window(vec![Ok(reply("hi"))]);
    let _ = send(&mut window, "hello");
    assert_eq!(row_of(&window, "1").name, "hello");

    let _ = send(&mut window, "/rename the plan");
    assert_eq!(row_of(&window, "1").name, "the plan");
    let _ = send(&mut window, "/rename");
    assert_eq!(row_of(&window, "1").name, "hello");
}

#[tokio::test]
async fn a_name_that_cannot_be_stored_changes_nothing() {
    let (_dir, mut window) = window(vec![]);

    let _ = send(&mut window, "/rename unstorable");

    assert_eq!(row_of(&window, "1").name, "new session");
    let refused = notice("not renamed: the disk is full");
    assert_eq!(blocks(&window), [refused]);
}

#[tokio::test]
async fn a_rebuild_relaunches_into_the_session_on_screen() {
    let (dir, mut window) = building_with(built_at_once, vec![]);
    start_new(&mut window);

    let built = produced(send(&mut window, "/rebuild")).await;
    for message in built {
        let _ = window.update(message);
    }

    let relaunch = window.relaunch.get().expect("the window should relaunch");
    assert_eq!(relaunch.session, path_of(dir.path(), "2"));
}

/// Returns the key `character` as pressed.
fn character(character: &str) -> keyboard::Key {
    Key::Character(character.into())
}

#[tokio::test]
async fn a_shortcut_pressed_in_the_prompt_reaches_the_window() {
    let (_dir, window) = window(vec![]);
    let mut ui = simulator(window.view());
    let _ = ui.click(iced::widget::Id::new(PROMPT)).unwrap();

    let _ = ui.simulate([iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: character("n"),
        modified_key: character("n"),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::COMMAND,
        text: Some("n".into()),
        repeat: false,
    })]);

    let messages = said(ui.into_messages());
    assert!(
        messages.iter().any(|m| matches!(m, Message::NewSession)),
        "{messages:?}"
    );
    assert_eq!(window.view_ref().prompt.draft().text, "");
}

/// Clicks the button labelled `label` in `window`, and acts on what that sends.
fn click(window: &mut Window, label: &str) {
    interact(window, |ui| {
        let _ = ui.click(label).unwrap();
    });
}

#[tokio::test]
async fn the_session_menu_renames_and_starts_sessions_then_closes() {
    let (_dir, mut window) = window(vec![]);

    click(&mut window, "Session");
    click(&mut window, "Rename");
    assert_eq!(*window.open_menu(), Menu::Renaming(String::new()));
    let _ = window.update(Message::Menu(MenuEvent::RenameEdited("planned".into())));
    let _ = window.update(Message::Renamed);
    assert_eq!(row_of(&window, "1").name, "planned");
    assert_eq!(*window.open_menu(), Menu::Closed);

    click(&mut window, "Session");
    click(&mut window, "New in main checkout");
    assert_eq!(super::layout_keys::shape(&window), "h[list 1 new-main*]");
    assert_eq!(*window.open_menu(), Menu::Closed);
    assert_eq!(window.update(Message::Renamed).units(), 0);
}

#[tokio::test]
async fn copying_the_worktree_path_puts_it_on_the_clipboard_and_closes_the_menu() {
    let (dir, mut window) = window(vec![]);
    std::fs::create_dir_all(worktree_of(dir.path(), "1")).unwrap();
    click(&mut window, "Session");

    let mut ui = simulator(window.view());
    let _ = ui.click("Copy worktree path").unwrap();
    let messages: Vec<_> = ui.into_messages().collect();
    let copied: Vec<_> = said(messages.clone())
        .into_iter()
        .filter_map(|message| match message {
            Message::CopyWorktreePath(path) => Some(path),
            _ => None,
        })
        .collect();
    let worktree = worktree_of(dir.path(), "1");
    assert_eq!(copied, [worktree.to_string_lossy().into_owned()]);

    for message in messages {
        let _ = window.update(message);
    }
    assert_eq!(*window.open_menu(), Menu::Closed);
}

#[tokio::test]
async fn copying_the_worktree_path_does_nothing_without_a_worktree() {
    let (_dir, mut window) = window(vec![]);
    click(&mut window, "Session");

    let mut ui = simulator(window.view());
    let _ = ui.click("Copy worktree path").unwrap();
    let messages = said(ui.into_messages());

    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, Message::CopyWorktreePath(_)))
    );
}

#[tokio::test]
async fn a_click_outside_the_open_menu_closes_it() {
    let (_dir, mut window) = window(vec![]);
    let _ = window.update(Message::Menu(MenuEvent::Toggle));

    interact(&mut window, |ui| {
        ui.point_at(iced::Point::new(900.0, 600.0));
        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });

    assert_eq!(*window.open_menu(), Menu::Closed);
}

#[tokio::test]
async fn a_connection_chosen_from_the_menu_shows_in_the_bar_and_says_when_it_applies() {
    let (_dir, mut window) = window(vec![]);
    assert!(simulator(window.view()).find("anthropic").is_ok());

    click(&mut window, "anthropic");
    click(&mut window, "openai");

    let switched = notice("runs on openai from the next Turn");
    assert_eq!(blocks(&window).last(), Some(&switched));
    assert!(simulator(window.view()).find("openai").is_ok());
    assert_eq!(*window.open_menu(), Menu::Closed);
}

#[tokio::test]
async fn the_connection_command_switches_or_opens_the_list() {
    let (_dir, mut window) = window(vec![]);

    let _ = send(&mut window, "/connection nope");
    let refused = notice("not switched: no connection named nope");
    assert_eq!(blocks(&window).last(), Some(&refused));

    let _ = send(&mut window, "/connection");
    assert_eq!(*window.open_menu(), Menu::Connections);
    let mut ui = simulator(window.view());
    assert!(ui.find("openai").is_ok() && ui.find("anthropic").is_ok());
}
