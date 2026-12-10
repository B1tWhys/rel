//! Tests of the form a Layout takes for a bug report.

use serde_json::json;

use super::*;

#[test]
fn a_report_holds_the_layout_the_room_and_the_placements() {
    let layout = layout("h[a v[b c*]]");
    let report = layout.report(room(320.0), |letter| *letter);
    let json = serde_json::to_value(report).unwrap();

    assert_eq!(json["version"], json!(3));
    assert_eq!(json["room"]["area"]["width"], json!(320.0));
    assert_eq!(json["room"]["gap"], json!(10.0));
    assert_eq!(json["room"]["inset"], json!(5.0));
    assert_eq!(json["room"]["tab_bar"], json!(TAB_BAR));

    let placed = placed(&layout, 320.0);
    let reported = json["placed"].as_array().unwrap();
    assert_eq!(reported.len(), placed.len());
    for (index, (_, edges)) in placed.iter().enumerate() {
        assert_eq!(reported[index]["rect"]["x"], json!(edges[0]));
        assert_eq!(reported[index]["rect"]["y"], json!(edges[1]));
        assert_eq!(reported[index]["rect"]["width"], json!(edges[2]));
        assert_eq!(reported[index]["rect"]["height"], json!(edges[3]));
    }
}

#[test]
fn a_report_keeps_the_place_of_a_waiting_tab_panel_that_saving_drops() {
    let mut layout = layout("a");
    layout.arrange(Kind::Tabs);
    assert_eq!(tree(&layout), "t[a*]?");

    let report = layout.report(room(320.0), |letter| *letter);
    let json = serde_json::to_value(report).unwrap();

    assert_eq!(json["waiting"], json!([]));
    // The saved tree inside the report has the waiting Tab Panel as an ordinary one, so the
    // tree alone does not keep the one-child exception.
    let saved: Saved<char> = serde_json::from_value(json["layout"].clone()).unwrap();
    assert_eq!(tree(&Layout::restored(saved, Some)), "a*");
}

#[test]
fn a_report_keeps_the_place_of_a_fullscreen_panel_that_saving_drops() {
    let mut layout = layout("h[a v[b c*]]");
    layout.toggle_fullscreen();

    let report = layout.report(room(320.0), |letter| *letter);
    let json = serde_json::to_value(report).unwrap();

    assert_eq!(json["fullscreen"], json!([1, 1]));
    let saved: Saved<char> = serde_json::from_value(json["layout"].clone()).unwrap();
    assert_eq!(tree(&Layout::restored(saved, Some)), "h[a v[b c*]]");
}

#[test]
fn a_report_round_trips_through_json() {
    let layout = layout("t[a v[b c*]]");
    let report = layout.report(room(210.0), |letter| *letter);

    let json = serde_json::to_value(&report).unwrap();
    let back: LayoutReport<char> = serde_json::from_value(json).unwrap();

    assert_eq!(back, report);
}
