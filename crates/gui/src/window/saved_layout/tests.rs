//! Tests of the file a Layout is saved in and of what each Content Panel keeps there.

use std::os::unix::fs::PermissionsExt as _;

use tempfile::TempDir;

use super::*;
use crate::layout::Layout;

/// Returns the saved form of a Layout of a Sessions List beside a Session View of the Session
/// with id `session`.
fn saved(session: &str) -> Saved<SavedContent> {
    let mut layout = Layout::new();
    layout.open(SavedContent::SessionsList, None);
    let view = SavedContent::SessionView {
        session: session.to_owned(),
    };
    layout.open(view, None);
    layout.saved(Clone::clone)
}

/// Returns a file for a Layout in a new data directory inside `dir`, which does not exist yet.
fn file_in(dir: &TempDir) -> LayoutFile {
    LayoutFile::in_directory(&dir.path().join("data"))
}

/// Returns what `content` comes back as with what is `still_there`, in its saved form again, or
/// nothing if it is left out.
fn restored(content: SavedContent, still_there: &mut StillThere) -> Option<SavedContent> {
    content.restored(still_there).as_ref().map(SavedContent::of)
}

/// Returns what lets Session Views of the Sessions with ids `sessions` come back, and Empty
/// Session Views on the Connections `work` and `home`, with `home` the default.
fn restoring(sessions: &[&str]) -> StillThere {
    StillThere {
        sessions: sessions.iter().map(|id| (*id).to_owned()).collect(),
        connections: StartingConnections {
            names: vec!["work".to_owned(), "home".to_owned()],
            default: "home".to_owned(),
        },
        vim: false,
        runnable: Arc::from([]),
    }
}

#[test]
fn a_coding_demo_comes_back_with_its_path() {
    let saved = SavedContent::CodingDemo {
        path: "src/lib.rs".to_owned(),
    };

    let content = saved.clone().restored(&mut restoring(&[]));

    let demo = content.as_ref().and_then(Content::demo);
    assert_eq!(demo.map(|demo| demo.path.as_str()), Some("src/lib.rs"));
    assert_eq!(content.as_ref().map(SavedContent::of), Some(saved));
}

#[test]
fn a_saved_layout_reads_back_as_it_was_written() {
    let dir = TempDir::new().unwrap();
    let mut file = file_in(&dir);

    file.save(saved("7")).unwrap();

    assert_eq!(file.read(), Some(saved("7")));
}

#[test]
fn the_file_is_json_a_person_can_read_with_its_version() {
    let dir = TempDir::new().unwrap();
    let mut file = file_in(&dir);
    file.save(saved("7")).unwrap();

    let text = fs::read_to_string(file.path()).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();

    assert_eq!(json["version"], 3);
    let view = &json["layout"]["root"]["node"]["split"]["children"][1]["node"]["content"];
    assert_eq!(
        *view,
        serde_json::json!({ "panel_type": "session_view", "session": "7" })
    );
    assert!(text.ends_with("}\n"), "{text}");
}

#[test]
fn a_missing_file_reads_as_no_layout() {
    let dir = TempDir::new().unwrap();
    assert_eq!(file_in(&dir).read(), None);
}

#[test]
fn a_file_that_is_no_saved_layout_reads_as_no_layout() {
    let dir = TempDir::new().unwrap();
    let file = file_in(&dir);
    fs::create_dir_all(dir.path().join("data")).unwrap();

    fs::write(file.path(), "{ not json").unwrap();
    assert_eq!(file.read(), None);
    fs::write(file.path(), r#"{ "version": 1, "layout": 3 }"#).unwrap();
    assert_eq!(file.read(), None);
}

#[test]
fn a_file_of_another_version_reads_as_no_layout() {
    let dir = TempDir::new().unwrap();
    let mut file = file_in(&dir);
    file.save(saved("7")).unwrap();
    let text = fs::read_to_string(file.path()).unwrap();

    fs::write(
        file.path(),
        text.replace("\"version\": 3", "\"version\": 4"),
    )
    .unwrap();

    assert_eq!(file.read(), None);
}

#[test]
fn a_layout_the_file_is_known_to_hold_is_not_written_again() {
    let dir = TempDir::new().unwrap();
    let mut file = file_in(&dir);
    file.settle(saved("7"));

    file.save(saved("7")).unwrap();
    assert!(!file.path().exists());

    file.save(saved("8")).unwrap();
    assert_eq!(file.read(), Some(saved("8")));
}

#[test]
fn writing_leaves_only_the_whole_file_behind() {
    let dir = TempDir::new().unwrap();
    let mut file = file_in(&dir);

    file.save(saved("7")).unwrap();
    file.save(saved("8")).unwrap();

    let names: Vec<_> = fs::read_dir(dir.path().join("data"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [FILE_NAME]);
}

#[test]
fn a_write_that_fails_leaves_the_file_as_it_was_and_is_tried_again() {
    let dir = TempDir::new().unwrap();
    let mut file = file_in(&dir);
    file.save(saved("7")).unwrap();
    let data = dir.path().join("data");
    let writable = fs::metadata(&data).unwrap().permissions();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o500)).unwrap();

    let failed = file.save(saved("8"));
    fs::set_permissions(&data, writable).unwrap();

    assert!(failed.is_err());
    assert_eq!(file.read(), Some(saved("7")));
    file.save(saved("8")).unwrap();
    assert_eq!(file.read(), Some(saved("8")));
}

#[test]
fn every_panel_type_comes_back_as_it_was_saved() {
    let mut restoring = restoring(&["7"]);
    let all = [
        SavedContent::SessionsList,
        SavedContent::SessionView {
            session: "7".to_owned(),
        },
        SavedContent::EmptySessionView {
            place: Place::MainCheckout,
            connection: "work".to_owned(),
        },
        SavedContent::EmptySessionView {
            place: Place::Worktree,
            connection: "home".to_owned(),
        },
        SavedContent::BuildInfo,
        SavedContent::MenuBar,
    ];

    for content in all {
        let json = serde_json::to_string(&content).unwrap();
        let read: SavedContent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored(read, &mut restoring), Some(content));
    }
}

#[test]
fn a_session_view_of_a_session_the_window_lacks_is_left_out() {
    let mut restoring = restoring(&["7"]);
    let view = |session: &str| SavedContent::SessionView {
        session: session.to_owned(),
    };

    assert_eq!(restored(view("9"), &mut restoring), None);
    assert_eq!(restored(view("7"), &mut restoring), Some(view("7")));
    assert_eq!(
        restored(view("7"), &mut restoring),
        None,
        "a second Session View"
    );
}

#[test]
fn an_empty_session_view_on_a_connection_settings_lack_takes_the_default() {
    let mut restoring = restoring(&[]);
    let empty = |connection: &str| SavedContent::EmptySessionView {
        place: Place::Worktree,
        connection: connection.to_owned(),
    };

    assert_eq!(restored(empty("gone"), &mut restoring), Some(empty("home")));
}
