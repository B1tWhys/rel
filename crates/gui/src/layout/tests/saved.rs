//! Tests of saving a Layout and restoring it from what was saved.

use serde_json::json;

use super::*;

/// Returns `layout` as it comes back from being saved and restored.
fn round_trip(layout: &Layout<char>) -> Layout<char> {
    Layout::restored(layout.saved(|letter| *letter), Some)
}

/// Returns `layout` as it comes back from being saved and restored without the Content Panels
/// showing a letter in `gone`.
fn restored_without(layout: &Layout<char>, gone: &str) -> Layout<char> {
    let saved = layout.saved(|letter| *letter);
    Layout::restored(saved, |letter| (!gone.contains(letter)).then_some(letter))
}

/// Returns the share of the room of every Panel of `layout`, each before the Panels inside it.
fn shares(layout: &Layout<char>) -> Vec<f32> {
    /// Adds the shares of `panel` and the Panels inside it to `all`.
    fn collect(panel: &Panel<char>, all: &mut Vec<f32>) {
        all.push(panel.share());
        for child in panel.children() {
            collect(child, all);
        }
    }
    let mut all = Vec::new();
    if let Some(root) = layout.root() {
        collect(root, &mut all);
    }
    all
}

/// Returns the Layout that `saved`, written as JSON, describes, with a letter in each Content
/// Panel.
fn from_json(saved: serde_json::Value) -> Layout<char> {
    let saved: Saved<char> = serde_json::from_value(saved).unwrap();
    Layout::restored(saved, Some)
}

#[test]
fn a_layout_comes_back_as_it_was_saved() {
    let mut layout = layout("h[a v[b t[c d*] e]]");
    let b = showing(&layout, 'b');
    layout.set_share(b, 2.5);
    layout.focus_parent();

    let restored = round_trip(&layout);

    assert_eq!(tree(&restored), "h[a v[b t[c d]* e]]");
    assert_eq!(shares(&restored), shares(&layout));
    assert_eq!(
        restored.saved(|letter| *letter),
        layout.saved(|letter| *letter)
    );
}

#[test]
fn each_tab_panel_shows_the_tab_it_showed_when_saved() {
    let mut layout = layout("h[x t[a b c]]");
    layout.focus(showing(&layout, 'b'));
    layout.focus(showing(&layout, 'x'));
    let tabs = layout.tab_panels()[0];
    assert_eq!(layout.shown_child(tabs), Some(1));

    let restored = round_trip(&layout);

    let tabs = restored.tab_panels()[0];
    assert_eq!(restored.shown_child(tabs), Some(1));
    assert_eq!(tree(&restored), "h[x* t[a b c]]");
}

#[test]
fn an_empty_layout_comes_back_empty() {
    assert_eq!(tree(&round_trip(&Layout::new())), "empty");
}

#[test]
fn focus_on_the_outermost_panel_comes_back_on_a_content_panel_inside_it() {
    let panel = |letter: char, share: f32| json!({ "share": share, "node": { "content": letter } });
    let restored = from_json(json!({
        "root": {
            "share": 1.0,
            "node": { "split": { "axis": "horizontal", "children": [
                panel('a', 1.0),
                panel('b', 1.0),
            ] } },
        },
        "focus": [],
        "recency": [1, 0],
    }));

    assert_eq!(tree(&restored), "h[a b*]");
}

#[test]
fn a_panel_waiting_for_a_second_child_comes_back_as_its_child() {
    let mut layout = layout("h[a* b]");
    layout.split(Axis::Vertical);
    assert_eq!(tree(&layout), "h[v[a*]? b]");

    assert_eq!(tree(&round_trip(&layout)), "h[a* b]");
}

#[test]
fn a_layout_is_saved_in_a_form_a_person_can_read() {
    let mut layout = layout("h[a t[b c*]]");
    layout.set_share(showing(&layout, 'a'), 0.5);

    let saved = serde_json::to_value(layout.saved(|letter| *letter)).unwrap();

    let panel = |letter: char, share: f32| json!({ "share": share, "node": { "content": letter } });
    let expected = json!({
        "root": {
            "share": 1.0,
            "node": { "split": { "axis": "horizontal", "children": [
                panel('a', 0.5),
                { "share": 1.0, "node": { "tabs": [panel('b', 1.0), panel('c', 1.0)] } },
            ] } },
        },
        "focus": [1, 1],
        "recency": [2, 0, 1],
    });
    assert_eq!(saved, expected);
}

#[test]
fn a_content_panel_left_out_is_closed_and_its_parent_tidied() {
    let layout = layout("h[a v[b c] t[d e*]]");

    assert_eq!(tree(&restored_without(&layout, "b")), "h[a c t[d e*]]");
    assert_eq!(tree(&restored_without(&layout, "de")), "h[a* v[b c]]");
    assert_eq!(tree(&restored_without(&layout, "abcde")), "empty");
}

#[test]
fn focus_on_a_content_panel_left_out_goes_to_the_one_that_had_it_before() {
    let mut layout = layout("h[a b c]");
    layout.focus(showing(&layout, 'a'));
    layout.focus(showing(&layout, 'c'));

    let restored = restored_without(&layout, "c");

    assert_eq!(tree(&restored), "h[a* b]");
}

#[test]
fn the_tab_on_show_comes_back_without_the_content_panels_left_out() {
    let mut layout = layout("h[x* t[a b c]]");
    layout.focus(showing(&layout, 'a'));
    layout.focus(showing(&layout, 'c'));
    layout.focus(showing(&layout, 'x'));

    let restored = restored_without(&layout, "c");

    let tabs = restored.tab_panels()[0];
    assert_eq!(restored.shown_child(tabs), Some(0));
}

#[test]
fn a_layout_edited_by_hand_is_put_in_order_when_restored() {
    let panel = |letter: char, share: f32| json!({ "share": share, "node": { "content": letter } });
    let restored = from_json(json!({
        "root": {
            "share": 1.0,
            "node": { "split": { "axis": "vertical", "children": [
                panel('a', 0.0),
                { "share": 1.0, "node": { "tabs": [] } },
                { "share": 1.0, "node": { "tabs": [panel('b', 1.0)] } },
            ] } },
        },
        "focus": [7, 3],
        "recency": [9, 1, 1],
    }));

    assert_eq!(tree(&restored), "v[a b*]");
    assert_eq!(shares(&restored), [1.0, 0.01, 1.0]);
}
