//! Tests of the Empty Session View: how one opens, what it carries, what its prompt and menu do
//! before it has a Session, and how it gets one, by a first prompt or by the rule for choosing a
//! Session from a Sessions List or from its own list.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use sstack::commands::{Scope, Skill};
use sstack::session::SessionSummary;

use super::layout_keys::shape;
use super::*;
use crate::layout::Direction;
use crate::test_support::{Done, Started, TestSessions, store, unstarted};

/// Opens a window as a launch without `--resume` does, whose Sessions come from `sessions` once
/// `configure` has set them up, returning what those Sessions did.
pub(super) fn launched(
    configure: impl FnOnce(&Path, &mut Ready, &mut TestSessions),
) -> (TempDir, Window, Rc<RefCell<Done>>) {
    let dir = TempDir::new().unwrap();
    let mut ready = unstarted(dir.path());
    let mut sessions = TestSessions::new(dir.path());
    configure(dir.path(), &mut ready, &mut sessions);
    let done = Rc::clone(&sessions.done);
    ready.sessions = Box::new(sessions);
    (dir, Window::open(ready), done)
}

/// Opens a window as [`launched`] does, with nothing set up.
fn plain_launch() -> (TempDir, Window, Rc<RefCell<Done>>) {
    launched(|_, _, _| {})
}

/// Describes the blank Session with id `id`, stored in `dir`, which the person started by
/// saying "session" and its id, as the Sessions List lists it.
pub(super) fn summary(dir: &Path, id: &str) -> SessionSummary {
    store(dir, id, &[]);
    SessionSummary {
        path: path_of(dir, id),
        first_prompt: Some(format!("session {id}")),
        name: None,
        modified: SystemTime::now() - Duration::from_secs(30),
        parked: false,
    }
}

/// Opens a window on Session 1, with Session 2 stored.
fn with_second_stored() -> (TempDir, Window) {
    let dir = TempDir::new().unwrap();
    let mut ready = readied(dir.path(), vec![], &[]);
    ready.stored = vec![summary(dir.path(), "2")];
    (dir, Window::open(ready))
}

/// Returns the first Content Panel of `window`, which is its Sessions List in these tests.
fn list(window: &Window) -> PanelId {
    window.layout.contents()[0].0
}

/// Has `window` act on `message` as if it came from the Content Panel `panel`.
fn from(window: &mut Window, panel: PanelId, message: Message) -> Task<Message> {
    window.update(Message::In(panel, Box::new(message)))
}

/// Has `window` act on the person choosing the Session with id `id` in its Sessions List.
pub(super) fn chosen_in_list(window: &mut Window, id: &str) {
    let list = list(window);
    let _ = from(window, list, Message::Show(id.into()));
}

/// Returns what the person was told in the Empty Session View that had focus last.
pub(super) fn told(window: &Window) -> Vec<String> {
    unstarted_ref(window).notices.clone()
}

#[tokio::test]
async fn launching_without_resume_shows_an_empty_session_view_and_starts_no_session() {
    let (_dir, window, done) = plain_launch();

    assert_eq!(shape(&window), "h[list new*]");
    assert!(window.views.is_empty());
    assert_eq!(done.borrow().started, []);
    assert_eq!(window.title(), "sstack");
    let mut ui = simulator(window.view());
    let says = "A first prompt starts a Session in a worktree of its own.";
    assert!(ui.find(says).is_ok());
    assert!(ui.find("Connection: anthropic").is_ok());
}

#[tokio::test]
async fn launching_with_resume_shows_that_session() {
    let (_dir, window) = window(vec![]);

    assert_eq!(shape(&window), "h[list 1*]");
}

#[tokio::test]
async fn a_first_prompt_starts_a_session_where_and_on_what_the_view_carries() {
    let (_dir, mut window, done) = launched(|_, _, sessions| {
        sessions.scripts.push_back(vec![Ok(reply("hi"))]);
    });
    let _ = window.update(Message::NewMainSession);
    assert_eq!(shape(&window), "h[list new new-main*]");

    let _ = send(&mut window, "hello");

    let started = Started {
        place: Place::MainCheckout,
        connection: Some("anthropic".into()),
    };
    assert_eq!(done.borrow().started, [started]);
    assert_eq!(shape(&window), "h[list new 2*]");
    assert_eq!(blocks(&window), [Block::Prompt("hello".into())]);
    assert!(window.view_ref().state().in_turn());
    assert_eq!(window.view_ref().prompt.draft().text, "");
}

#[tokio::test]
async fn the_new_main_command_opens_an_empty_session_view_set_to_the_main_checkout() {
    let (_dir, mut window, done) = plain_launch();

    let _ = send(&mut window, "/new-main");

    assert_eq!(shape(&window), "h[list new new-main*]");
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "");
    let says = "A first prompt starts a Session in the main checkout.";
    assert!(simulator(window.view()).find(says).is_ok());
    assert_eq!(done.borrow().started, []);
}

#[tokio::test]
async fn an_empty_session_view_opens_beside_the_session_view_that_had_focus_last() {
    let (_dir, mut window) = window(vec![]);
    start_new(&mut window);
    let first = window.panel_of("1").unwrap();
    let _ = window.update(Message::FocusClose(first));
    let _ = window.update(Message::FocusClose(list(&window)));

    let _ = window.update(Message::NewSession);

    assert_eq!(shape(&window), "h[list 1 new* 2]");
}

#[tokio::test]
async fn with_no_session_view_an_empty_session_view_opens_beside_the_focused_panel() {
    let (_dir, mut window) = window(vec![]);
    close_view(&mut window, "1");

    let _ = window.update(Message::NewSession);

    assert_eq!(shape(&window), "h[list new*]");
}

#[tokio::test]
async fn an_empty_session_view_takes_the_connection_of_the_session_that_had_focus_last() {
    let (_dir, mut window) = window(vec![]);
    let _ = window.update(Message::SwitchConnection("openai".into()));
    let _ = window.update(Message::FocusClose(list(&window)));

    let _ = window.update(Message::NewSession);
    assert_eq!(unstarted_ref(&window).connection, "openai");
    assert!(simulator(window.view()).find("Connection: openai").is_ok());

    let _ = window.update(Message::NewSession);
    assert_eq!(
        unstarted_ref(&window).connection,
        "openai",
        "not from the empty one"
    );
}

#[tokio::test]
async fn the_connection_chosen_from_the_menu_is_the_one_the_session_starts_on() {
    let (_dir, mut window, done) = plain_launch();

    for label in ["Session", "Connection >", "openai"] {
        interact(&mut window, |ui| {
            let _ = ui.click(label).unwrap();
        });
    }
    assert!(simulator(window.view()).find("Connection: openai").is_ok());
    assert_eq!(*window.open_menu(), Menu::Closed);
    let _ = send(&mut window, "hello");

    let started = Started {
        place: Place::Worktree,
        connection: Some("openai".into()),
    };
    assert_eq!(done.borrow().started, [started]);
    assert!(simulator(window.view()).find("Connection: openai").is_ok());
}

#[tokio::test]
async fn the_connection_command_changes_the_connection_or_offers_them() {
    let (_dir, mut window, _) = plain_launch();

    let _ = send(&mut window, "/connection nope");
    assert_eq!(told(&window), ["not switched: no connection named nope"]);
    assert_eq!(unstarted_ref(&window).connection, "anthropic");

    let _ = send(&mut window, "/connection deepseek");
    assert_eq!(unstarted_ref(&window).connection, "deepseek");

    let _ = send(&mut window, "/connection");
    assert_eq!(*window.open_menu(), Menu::Connections);
}

#[tokio::test]
async fn rename_archive_and_rebuild_do_nothing_in_an_empty_session_view() {
    let (_dir, mut window, _) = plain_launch();
    let _ = window.update(Message::Menu(MenuEvent::Toggle));

    for label in ["Rename", "Archive", "Rebuild"] {
        let mut ui = simulator(window.view());
        let _ = ui.click(label).unwrap();
        assert_eq!(said(ui.into_messages()).len(), 0, "{label}");
    }
    let _ = window.update(Message::Menu(MenuEvent::Rename));
    assert_eq!(*window.open_menu(), Menu::Session);
}

#[tokio::test]
async fn a_human_command_that_needs_a_session_is_refused_and_stays_in_the_prompt() {
    let (_dir, mut window, done) = plain_launch();

    for line in ["/archive", "/rebuild", "/rename later"] {
        let _ = send(&mut window, line);
        assert_eq!(unstarted_ref(&window).prompt.draft().text, line);
    }
    let _ = window.update(Message::Archive);

    let refused =
        |line: &str| format!("{line} needs a Session, so send a first prompt to start one");
    let expected: Vec<String> = ["/archive", "/rebuild", "/rename later", "/archive"]
        .into_iter()
        .map(refused)
        .collect();
    assert_eq!(told(&window), expected);
    assert_eq!(done.borrow().started, []);
}

/// Returns the Skill called `name`, found in the project, whose `SKILL.md` is `file` in `dir`.
fn skill(dir: &Path, name: &str, file: &str) -> Skill {
    Skill {
        name: name.into(),
        description: String::new(),
        path: dir.join(file),
        scope: Scope::Project,
        model_invocable: true,
    }
}

/// Opens a window as [`launched`] does, whose new Sessions could run a Skill called `review`
/// and two Skills called `docs` of different Scopes, so that `/docs` is ambiguous.
fn with_skills() -> (TempDir, Window, Rc<RefCell<Done>>) {
    launched(|dir, _, sessions| {
        std::fs::write(dir.join("SKILL.md"), "Review the change.").unwrap();
        let mut personal = skill(dir, "personal:docs", "b");
        personal.scope = Scope::Personal;
        sessions.skills = vec![
            skill(dir, "review", "SKILL.md"),
            skill(dir, "project:docs", "a"),
            personal,
        ];
    })
}

#[tokio::test]
async fn a_line_that_names_no_skill_is_refused_and_starts_no_session() {
    let (_dir, mut window, done) = with_skills();

    let _ = send(&mut window, "/nope");
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "/nope");
    let _ = send(&mut window, "/docs");

    assert_eq!(unstarted_ref(&window).prompt.draft().text, "/docs");
    let refused = [
        "/nope is neither a Human Command nor a Skill",
        "/docs could mean project:docs or personal:docs, so type the full name",
    ];
    assert_eq!(told(&window), refused);
    assert_eq!(done.borrow().started, []);
    assert!(window.views.is_empty());
}

#[tokio::test]
async fn a_line_that_names_a_skill_starts_a_session_that_runs_it() {
    let (_dir, mut window, done) = with_skills();

    let _ = send(&mut window, "/review the diff");

    assert_eq!(done.borrow().started.len(), 1);
    assert!(window.view_ref().state().in_turn());
    let [Block::Prompt(prompt)] = blocks(&window) else {
        panic!("the Skill should start a Turn: {:?}", blocks(&window));
    };
    assert!(prompt.contains("Review the change."), "{prompt}");
}

#[tokio::test]
async fn a_blank_line_does_nothing_and_the_window_commands_work_as_anywhere() {
    let (_dir, mut window, _) = plain_launch();

    let _ = send(&mut window, "   ");
    assert_eq!(told(&window), Vec::<String>::new());
    let _ = send(&mut window, "/new");
    assert_eq!(shape(&window), "h[list new new*]");

    assert_eq!(send(&mut window, "/quit").units(), 1);
}

#[tokio::test]
async fn closing_an_empty_session_view_loses_its_draft_and_creates_nothing() {
    let (_dir, mut window, done) = plain_launch();
    for message in typed("half a thought") {
        let _ = window.update(message);
    }

    let _ = window.update(Message::Layout(LayoutKey::Close));
    assert_eq!(shape(&window), "list*");
    let _ = window.update(Message::NewSession);

    assert_eq!(unstarted_ref(&window).prompt.draft().text, "");
    assert!(window.views.is_empty());
    assert_eq!(done.borrow().started, []);
}

#[tokio::test]
async fn a_session_with_a_session_view_is_given_focus_from_a_sessions_list() {
    let (_dir, mut window) = with_second_stored();
    let _ = window.update(Message::NewSession);

    chosen_in_list(&mut window, "1");

    assert_eq!(shape(&window), "h[list 1* new]");
}

#[tokio::test]
async fn a_session_chosen_in_a_sessions_list_goes_to_an_empty_session_view_that_had_focus_last() {
    let (_dir, mut window) = with_second_stored();
    let _ = window.update(Message::NewSession);

    chosen_in_list(&mut window, "2");

    assert_eq!(shape(&window), "h[list 1 2*]");
    assert!(window.view_ref().has_agent());
}

#[tokio::test]
async fn a_session_chosen_in_a_sessions_list_opens_beside_a_session_view_that_had_focus_last() {
    let (_dir, mut window) = with_second_stored();
    let _ = window.update(Message::NewSession);
    let first = window.panel_of("1").unwrap();
    let _ = window.update(Message::FocusClose(first));

    chosen_in_list(&mut window, "2");

    assert_eq!(shape(&window), "h[list 1 2* new]");
}

#[tokio::test]
async fn a_session_with_a_session_view_is_given_focus_from_an_empty_session_view() {
    let (_dir, mut window) = with_second_stored();
    let _ = window.update(Message::NewSession);
    let empty = window.recent_unstarted().unwrap();
    let first = window.panel_of("1").unwrap();
    let _ = window.update(Message::FocusClose(first));

    let _ = from(&mut window, empty, Message::Show("1".into()));

    assert_eq!(shape(&window), "h[list 1* new]");
}

#[tokio::test]
async fn a_session_chosen_in_an_empty_session_view_is_shown_there() {
    let (_dir, mut window) = with_second_stored();
    let _ = window.update(Message::NewSession);
    let empty = window.recent_unstarted().unwrap();
    let first = window.panel_of("1").unwrap();
    let _ = window.update(Message::FocusClose(first));

    let _ = from(&mut window, empty, Message::Show("2".into()));

    assert_eq!(shape(&window), "h[list 1 2*]");
}

#[tokio::test]
async fn a_click_on_a_session_in_an_empty_session_view_shows_it_there() {
    let (_dir, mut window, _) = launched(|dir, ready, _| {
        ready.stored = vec![summary(dir, "2")];
    });
    window.layout.close(list(&window));

    interact(&mut window, |ui| {
        let _ = ui.click("session 2").unwrap();
    });

    assert_eq!(shape(&window), "2*");
}

#[tokio::test]
async fn the_longest_wait_goes_to_an_empty_session_view_that_had_focus_last() {
    let (_dir, mut window) = with_second_stored();
    let _ = window.update(Message::NewSession);

    let _ = window.update(Message::LongestWaiting);

    assert_eq!(shape(&window), "h[list 1 2*]");
}

#[tokio::test]
async fn no_session_is_highlighted_while_an_empty_session_view_had_focus_last() {
    let (_dir, mut window) = window(vec![]);
    assert_eq!(window.listing().on_screen, Some(0));

    let _ = window.update(Message::NewSession);
    assert_eq!(window.listing().on_screen, None);
    assert_eq!(window.title(), "sstack");

    let _ = window.update(Message::Layout(LayoutKey::Focus(Direction::Left)));
    assert_eq!(window.listing().on_screen, Some(0));
}

#[tokio::test]
async fn a_first_prompt_while_quitting_is_refused_in_the_empty_session_view() {
    let (_dir, mut window) = window(vec![Ok(reply("done"))]);
    let _ = window.update(Message::NewSession);
    let empty = window.recent_unstarted().unwrap();
    let first = window.panel_of("1").unwrap();
    let _ = window.update(Message::FocusClose(first));
    let _ = send(&mut window, "go");
    let _ = send(&mut window, "/quit");
    let _ = window.update(Message::FocusClose(empty));

    let _ = send(&mut window, "hello");

    assert_eq!(
        told(&window),
        ["sstack is quitting, so nothing new can start"]
    );
    assert_eq!(unstarted_ref(&window).prompt.draft().text, "hello");
    assert_eq!(window.views.len(), 1);
}
