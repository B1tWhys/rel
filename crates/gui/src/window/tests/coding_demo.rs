//! Tests of the `CodingDemo`: changing a Content Panel to it, typing and submitting a path, and
//! what it shows when the file loads or cannot.

use std::fs;

use sstack::protocol::SpanKind;

use super::empty::launched;
use super::layout_keys::shape;
use super::*;

/// Has `window` act on `message` as if it came from the Content Panel `panel`.
fn from(window: &mut Window, panel: PanelId, message: Message) -> Task<Message> {
    window.update(Message::In(panel, Box::new(message)))
}

/// Changes the first Content Panel of `window`, its Sessions List, into a `CodingDemo` and
/// returns it.
fn demo_panel(window: &mut Window) -> PanelId {
    let panel = window.layout.contents()[0].0;
    let _ = from(
        window,
        panel,
        Message::ChangePanelType(PanelType::CodingDemo),
    );
    panel
}

/// Returns what the `CodingDemo` in the Content Panel `panel` of `window` keeps, which a test
/// that calls this counts on being one.
fn demo_of(window: &Window, panel: PanelId) -> &Demo {
    let content = window.layout.content(panel).expect("a Content Panel");
    content.demo().expect("a CodingDemo")
}

/// Types `path` into the `CodingDemo` in the Content Panel `panel` of `window` and submits it.
fn submit_path(window: &mut Window, panel: PanelId, path: &str) {
    let _ = from(window, panel, Message::DemoPath(path.to_owned()));
    let _ = from(window, panel, Message::DemoOpen);
}

#[tokio::test]
async fn the_demo_loads_a_file_from_the_workspace_of_the_session_on_screen() {
    let (dir, mut window) = window(vec![]);
    fs::write(dir.path().join("demo.rs"), "let n = 1;\n").unwrap();
    let panel = demo_panel(&mut window);
    assert_eq!(shape(&window), "h[demo* 1]");

    submit_path(&mut window, panel, "demo.rs");

    let demo = demo_of(&window, panel);
    assert_eq!(demo.path, "demo.rs");
    let Shown::Lines(lines) = &demo.shown else {
        panic!("the file should have loaded: {:?}", demo.shown);
    };
    let keyword = lines[0].spans.iter().find(|span| span.text == "let");
    assert_eq!(keyword.map(|span| span.kind), Some(SpanKind::Keyword));
    let mut ui = simulator(window.view());
    assert!(
        ui.find("Coding Demo").is_ok(),
        "the bar should name the type"
    );
}

#[tokio::test]
async fn the_demo_reads_from_the_worktree_when_the_session_has_one() {
    let (dir, mut window) = window(vec![]);
    let worktree = worktree_of(dir.path(), "1");
    fs::create_dir_all(&worktree).unwrap();
    fs::write(worktree.join("w.rs"), "let w = 2;\n").unwrap();
    let panel = demo_panel(&mut window);

    submit_path(&mut window, panel, "w.rs");

    let demo = demo_of(&window, panel);
    assert!(
        matches!(&demo.shown, Shown::Lines(_)),
        "the worktree's file should have loaded: {:?}",
        demo.shown
    );
}

#[tokio::test]
async fn the_demo_says_why_a_file_could_not_be_read() {
    let (_dir, mut window) = window(vec![]);
    let panel = demo_panel(&mut window);

    submit_path(&mut window, panel, "gone.rs");

    let Shown::Failed(why) = &demo_of(&window, panel).shown else {
        panic!("the load should have failed");
    };
    assert!(why.contains("could not read gone.rs"), "{why}");
}

#[tokio::test]
async fn the_demo_needs_a_session_on_screen() {
    let (_dir, mut window, _) = launched(|_, _, _| {});
    let panel = demo_panel(&mut window);

    submit_path(&mut window, panel, "x.rs");

    assert_eq!(
        demo_of(&window, panel).shown,
        Shown::Failed("no Session is on screen to take a Workspace from".to_owned())
    );
}

#[tokio::test]
async fn a_scratch_session_offers_no_workspace() {
    let (_dir, mut window) = window(vec![]);
    let _ = window.update(Message::NewScratchSession);
    let panel = demo_panel(&mut window);

    submit_path(&mut window, panel, "x.rs");

    assert_eq!(
        demo_of(&window, panel).shown,
        Shown::Failed("the Session on screen has no Workspace".to_owned())
    );
}

#[tokio::test]
async fn a_coding_demo_tab_is_named_after_the_panel_type() {
    let (_dir, mut window) = window(vec![]);
    let panel = demo_panel(&mut window);

    assert_eq!(window.panel_name(panel), "Coding Demo");
}

#[tokio::test]
async fn submitting_outside_a_coding_demo_changes_nothing() {
    let (_dir, mut window) = window(vec![]);

    let _ = window.update(Message::DemoPath("x.rs".to_owned()));
    let _ = window.update(Message::DemoOpen);

    assert_eq!(shape(&window), "h[list 1*]");
}
