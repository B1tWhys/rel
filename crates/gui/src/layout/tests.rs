//! Tests of the Layout's operations, each written as the tree before and the tree after.
//!
//! A tree is written on one line. A letter is a Content Panel showing that letter. `h[...]` and
//! `v[...]` are horizontal and vertical Split Panels and `t[...]` is a Tab Panel, around their
//! children. `*` follows the focused Panel and `?` follows a Tab Panel waiting for a second
//! child. An empty Layout is `empty`.

use std::iter::Peekable;
use std::str::Chars;

use super::Direction::{Down, Left, Right, Up};
use super::*;

/// Creates the Layout that `tree` describes. Without a `*`, the first Content Panel has focus.
fn layout(tree: &str) -> Layout<char> {
    let mut layout = Layout::new();
    let root = parse(&mut layout, &mut tree.chars().peekable());
    layout.recency = root.leaves();
    layout.root = Some(root);
    if let Some(focused) = layout.focused {
        layout.focus(focused);
    }
    layout.tidy();
    layout
}

/// Reads one Panel from the front of `tree`, with the Panels inside it, noting in `layout`
/// whether it is the focused one.
fn parse(layout: &mut Layout<char>, tree: &mut Peekable<Chars<'_>>) -> Panel<char> {
    let id = layout.fresh_id();
    let letter = tree.find(|letter| *letter != ' ').unwrap();
    let node = if tree.next_if_eq(&'[').is_some() {
        let mut children = Vec::new();
        while tree.next_if_eq(&']').is_none() {
            children.push(parse(layout, tree));
        }
        Node::Children {
            kind: kind(letter),
            children,
        }
    } else {
        Node::Content(letter)
    };
    if tree.next_if_eq(&'*').is_some() {
        layout.focused = Some(id);
    }
    Panel {
        id,
        share: 1.0,
        node,
    }
}

/// Returns the kind of Panel that `letter` stands for before a `[`.
fn kind(letter: char) -> Kind {
    match letter {
        'h' => Kind::Split(Axis::Horizontal),
        'v' => Kind::Split(Axis::Vertical),
        _ => Kind::Tabs,
    }
}

/// Describes `layout` as a tree on one line.
fn tree(layout: &Layout<char>) -> String {
    let root = layout.root().map(|root| describe(layout, root));
    root.unwrap_or_else(|| "empty".to_owned())
}

/// Describes `panel` and the Panels inside it, with the marks `layout` puts on them.
fn describe(layout: &Layout<char>, panel: &Panel<char>) -> String {
    let mut text = match panel.node() {
        Node::Content(letter) => letter.to_string(),
        Node::Children { kind, children } => {
            let inside: Vec<String> = children
                .iter()
                .map(|child| describe(layout, child))
                .collect();
            let letter = match kind {
                Kind::Split(Axis::Horizontal) => 'h',
                Kind::Split(Axis::Vertical) => 'v',
                Kind::Tabs => 't',
            };
            format!("{letter}[{}]", inside.join(" "))
        }
    };
    if layout.focused() == Some(panel.id()) {
        text.push('*');
    }
    if layout.waiting == Some(panel.id()) {
        text.push('?');
    }
    text
}

/// Returns the Content Panel of `layout` that shows `letter`.
fn showing(layout: &Layout<char>, letter: char) -> PanelId {
    layout.recent(|shown| *shown == letter).unwrap()
}

/// Returns the size preference of `letter` in the tests of reflowing a Split Panel: `l` prefers
/// a width, `m` prefers a height, and every other letter has no preference.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "it is the preference callback the Layout methods take"
)]
fn preferred(letter: &char) -> SizePreference {
    match letter {
        'l' => SizePreference {
            width: Some(260.0),
            height: None,
        },
        'm' => SizePreference {
            width: None,
            height: Some(30.0),
        },
        _ => SizePreference::NONE,
    }
}

/// Returns the tree that `before` becomes once `change` is made to it.
fn after(before: &str, change: impl FnOnce(&mut Layout<char>)) -> String {
    let mut layout = layout(before);
    change(&mut layout);
    tree(&layout)
}

/// A Panel no Layout in these tests has.
const NOWHERE: PanelId = PanelId(u64::MAX);

#[test]
fn a_tree_reads_back_as_it_was_written() {
    assert_eq!(after("h[a v[b t[c d*]]]", |_| ()), "h[a v[b t[c d*]]]");
    assert_eq!(after("h[a b]", |_| ()), "h[a* b]");
    assert_eq!(after("h[a v[b c]*]", |_| ()), "h[a v[b c]*]");
    assert_eq!(tree(&Layout::default()), "empty");
}

#[test]
fn the_first_panel_fills_an_empty_layout() {
    let mut layout = Layout::new();
    let id = layout.open('a', None);
    assert_eq!(tree(&layout), "a*");
    assert_eq!(layout.content(id), Some(&'a'));
}

#[test]
fn a_panel_opens_after_the_focused_one_in_the_panel_around_it() {
    assert_eq!(
        after("h[a* b]", |layout| {
            layout.open('c', None);
        }),
        "h[a c* b]"
    );
    assert_eq!(
        after("t[a b*]", |layout| {
            layout.open('c', None);
        }),
        "t[a b c*]"
    );
    assert_eq!(
        after("h[a v[b c]*]", |layout| {
            layout.open('d', None);
        }),
        "h[a v[b c] d*]"
    );
}

#[test]
fn a_panel_opens_beside_the_panel_it_is_told_to() {
    let mut layout = layout("h[a v[b c] d*]");
    let beside = showing(&layout, 'b');
    layout.open('e', Some(beside));
    assert_eq!(tree(&layout), "h[a v[b e* c] d]");
}

#[test]
fn a_panel_told_to_open_beside_a_closed_one_opens_beside_the_focused_one() {
    assert_eq!(
        after("h[a b*]", |layout| {
            layout.open('c', Some(NOWHERE));
        }),
        "h[a b c*]"
    );
}

#[test]
fn a_second_panel_puts_a_horizontal_split_around_the_first() {
    assert_eq!(
        after("a", |layout| {
            layout.open('b', None);
        }),
        "h[a b*]"
    );
}

#[test]
fn closing_a_panel_gives_focus_to_the_sibling_that_had_it_last() {
    let mut layout = layout("h[a b c v[d e]]");
    for letter in ['d', 'a', 'c'] {
        let id = showing(&layout, letter);
        layout.focus(id);
    }
    let closed = layout.close(showing(&layout, 'c'));
    assert_eq!(closed, ['c']);
    assert_eq!(tree(&layout), "h[a* b v[d e]]");
}

#[test]
fn closing_the_only_other_child_leaves_the_split_with_what_is_left() {
    assert_eq!(
        after("h[a v[b c*]]", |layout| {
            layout.close(showing(layout, 'c'));
        }),
        "h[a v[b*]]"
    );
    assert_eq!(
        after("h[a* b]", |layout| {
            layout.close(showing(layout, 'a'));
        }),
        "h[b*]"
    );
}

#[test]
fn closing_a_panel_without_focus_leaves_focus_where_it_was() {
    assert_eq!(
        after("h[a b* c]", |layout| {
            layout.close(showing(layout, 'a'));
        }),
        "h[b* c]"
    );
}

#[test]
fn closing_a_panel_closes_everything_inside_it() {
    let mut layout = layout("h[a v[b t[c d]]*]");
    let focused = layout.focused().unwrap();
    assert_eq!(layout.close(focused), ['b', 'c', 'd']);
    assert_eq!(tree(&layout), "h[a*]");
}

#[test]
fn closing_the_last_panel_leaves_an_empty_layout() {
    let mut layout = layout("a");
    assert_eq!(layout.close(showing(&layout, 'a')), ['a']);
    assert_eq!(tree(&layout), "empty");
    assert_eq!(layout.focused(), None);
    assert_eq!(layout.root(), None);
}

#[test]
fn closing_a_panel_that_is_not_there_changes_nothing() {
    let mut layout = layout("h[a b*]");
    assert_eq!(layout.close(NOWHERE), Vec::<char>::new());
    assert_eq!(tree(&layout), "h[a b*]");
}

#[test]
fn focus_stays_on_a_split_left_with_one_child() {
    assert_eq!(
        after("h[a v[b c]*]", |layout| {
            layout.close(showing(layout, 'c'));
        }),
        "h[a v[b]*]"
    );
}

#[test]
fn a_split_goes_around_the_focused_panel_for_the_next_one() {
    let mut layout = layout("h[a b*]");
    layout.split(Axis::Vertical);
    assert_eq!(tree(&layout), "h[a v[b*]]");
    layout.open('c', None);
    assert_eq!(tree(&layout), "h[a v[b c*]]");
}

#[test]
fn a_split_stays_when_focus_leaves_it() {
    let mut layout = layout("h[a b*]");
    layout.split(Axis::Vertical);
    layout.focus_toward(Left);
    assert_eq!(tree(&layout), "h[a* v[b]]");
}

#[test]
fn a_split_can_take_focus_with_one_child() {
    let mut layout = layout("h[a b*]");
    layout.split(Axis::Vertical);
    layout.focus_parent();
    assert_eq!(tree(&layout), "h[a v[b]*]");
}

#[test]
fn splitting_again_changes_the_split_instead_of_adding_another() {
    let mut layout = layout("h[a b*]");
    layout.split(Axis::Vertical);
    layout.split(Axis::Horizontal);
    assert_eq!(tree(&layout), "h[a h[b*]]");
}

#[test]
fn the_only_panel_can_be_split() {
    let mut layout = layout("a");
    layout.split(Axis::Vertical);
    assert_eq!(tree(&layout), "v[a*]");
    layout.open('b', None);
    assert_eq!(tree(&layout), "v[a b*]");
}

#[test]
fn arranging_changes_the_kind_of_the_panel_around_the_focused_one() {
    assert_eq!(
        after("h[a b*]", |layout| layout.arrange(Kind::Tabs)),
        "t[a b*]"
    );
    assert_eq!(
        after("t[a v[b c*]]", |layout| layout
            .arrange(Kind::Split(Axis::Horizontal))),
        "t[a h[b c*]]"
    );
}

#[test]
fn arranging_the_only_panel_makes_a_panel_that_waits_for_a_second_child() {
    let mut layout = layout("a");
    layout.arrange(Kind::Tabs);
    assert_eq!(tree(&layout), "t[a*]?");
    layout.open('b', None);
    assert_eq!(tree(&layout), "t[a b*]");
}

#[test]
fn toggling_the_split_turns_it_and_makes_tabs_a_horizontal_split() {
    let mut layout = layout("t[a b*]");
    layout.toggle_split();
    assert_eq!(tree(&layout), "h[a b*]");
    layout.toggle_split();
    assert_eq!(tree(&layout), "v[a b*]");
    layout.toggle_split();
    assert_eq!(tree(&layout), "h[a b*]");
}

#[test]
fn nothing_can_be_split_or_arranged_or_moved_in_an_empty_layout() {
    let mut layout = Layout::<char>::new();
    layout.split(Axis::Vertical);
    layout.arrange(Kind::Tabs);
    layout.toggle_split();
    layout.move_toward(Left);
    layout.focus_toward(Left);
    layout.focus_parent();
    assert_eq!(tree(&layout), "empty");
}

#[test]
fn focus_moves_to_the_neighbor_along_the_split() {
    assert_eq!(
        after("h[a b* c]", |layout| layout.focus_toward(Left)),
        "h[a* b c]"
    );
    assert_eq!(
        after("h[a b* c]", |layout| layout.focus_toward(Right)),
        "h[a b c*]"
    );
    assert_eq!(
        after("v[a b* c]", |layout| layout.focus_toward(Up)),
        "v[a* b c]"
    );
    assert_eq!(
        after("v[a b* c]", |layout| layout.focus_toward(Down)),
        "v[a b c*]"
    );
}

#[test]
fn focus_steps_through_tabs_sideways() {
    assert_eq!(
        after("t[a b* c]", |layout| layout.focus_toward(Left)),
        "t[a* b c]"
    );
    assert_eq!(
        after("t[a b* c]", |layout| layout.focus_toward(Right)),
        "t[a b c*]"
    );
    assert_eq!(
        after("t[a b* c]", |layout| layout.focus_toward(Up)),
        "t[a b* c]"
    );
}

#[test]
fn focus_stays_where_no_panel_is_that_way() {
    assert_eq!(
        after("h[a* b]", |layout| layout.focus_toward(Left)),
        "h[a* b]"
    );
    assert_eq!(
        after("h[a b*]", |layout| layout.focus_toward(Right)),
        "h[a b*]"
    );
    assert_eq!(
        after("h[a b*]", |layout| layout.focus_toward(Down)),
        "h[a b*]"
    );
    assert_eq!(after("a", |layout| layout.focus_toward(Down)), "a*");
}

#[test]
fn focus_leaves_a_panel_whose_children_run_the_other_way() {
    assert_eq!(
        after("h[a v[b c*] d]", |layout| layout.focus_toward(Left)),
        "h[a* v[b c] d]"
    );
    assert_eq!(
        after("h[a t[b v[c d*]]]", |layout| layout.focus_toward(Left)),
        "h[a t[b* v[c d]]]"
    );
}

#[test]
fn focus_enters_a_panel_at_the_content_panel_that_had_it_last() {
    let mut layout = layout("h[a v[b c d]]");
    let c = showing(&layout, 'c');
    layout.focus(c);
    layout.focus_toward(Left);
    assert_eq!(tree(&layout), "h[a* v[b c d]]");
    layout.focus_toward(Right);
    assert_eq!(tree(&layout), "h[a v[b c* d]]");
}

#[test]
fn focus_leaves_a_focused_split_as_one() {
    assert_eq!(
        after("h[a v[b c]* d]", |layout| layout.focus_toward(Right)),
        "h[a v[b c] d*]"
    );
}

#[test]
fn focus_goes_to_the_panel_around_but_not_the_outermost() {
    let mut layout = layout("h[a v[b c*]]");
    layout.focus_parent();
    assert_eq!(tree(&layout), "h[a v[b c]*]");
    layout.focus_parent();
    assert_eq!(
        tree(&layout),
        "h[a v[b c]*]",
        "the outermost Panel never takes focus"
    );
    layout.focus_parent();
    assert_eq!(tree(&layout), "h[a v[b c]*]");
}

#[test]
fn focusing_a_panel_that_is_not_there_changes_nothing() {
    assert_eq!(after("h[a b*]", |layout| layout.focus(NOWHERE)), "h[a b*]");
}

#[test]
fn focus_never_rests_on_the_outermost_panel_with_panels_inside_it() {
    let mut layout = layout("h[a b*]");
    let root = layout.root().unwrap().id();
    layout.focus(root);
    assert_eq!(tree(&layout), "h[a b*]");
}

#[test]
fn a_tab_panel_shows_the_child_that_had_focus_last() {
    let mut layout = layout("h[a t[b v[c d] e]]");
    let tabs = layout.parent(showing(&layout, 'b')).unwrap().id();
    assert_eq!(layout.shown_child(tabs), Some(0));
    let d = showing(&layout, 'd');
    layout.focus(d);
    assert_eq!(layout.shown_child(tabs), Some(1));
    let a = showing(&layout, 'a');
    layout.focus(a);
    assert_eq!(layout.shown_child(tabs), Some(1));
    assert_eq!(layout.shown_child(a), None);
    assert_eq!(layout.shown_child(NOWHERE), None);
}

#[test]
fn the_most_recently_focused_panel_of_a_sort_can_be_found() {
    let mut layout = layout("h[a B c D]");
    for letter in ['D', 'a', 'B', 'c'] {
        let id = showing(&layout, letter);
        layout.focus(id);
    }
    assert_eq!(
        layout.recent(char::is_ascii_uppercase),
        Some(showing(&layout, 'B'))
    );
    assert_eq!(layout.recent(char::is_ascii_digit), None);
}

#[test]
fn what_a_content_panel_shows_can_be_changed_in_place() {
    let mut layout = layout("h[a b*]");
    let b = showing(&layout, 'b');
    *layout.content_mut(b).unwrap() = 'c';
    assert_eq!(tree(&layout), "h[a c*]");
    let split = layout.root().unwrap().id();
    assert_eq!(layout.content(split), None);
    assert_eq!(layout.content_mut(split), None);
    assert_eq!(layout.content_mut(NOWHERE), None);
}

#[test]
fn a_panel_changes_places_with_a_content_panel_beside_it() {
    assert_eq!(
        after("h[a* b c]", |layout| layout.move_toward(Right)),
        "h[b a* c]"
    );
    assert_eq!(
        after("h[a b c*]", |layout| layout.move_toward(Left)),
        "h[a c* b]"
    );
    assert_eq!(
        after("t[a* b]", |layout| layout.move_toward(Right)),
        "t[b a*]"
    );
    assert_eq!(
        after("h[a v[b c]* d]", |layout| layout.move_toward(Right)),
        "h[a d v[b c]*]"
    );
}

#[test]
fn swapping_siblings_leaves_each_panel_its_share() {
    let mut layout = layout("h[a b]");
    let a = showing(&layout, 'a');
    layout.set_share(a, 3.0);
    layout.focus(a);
    layout.move_toward(Right);
    let widths: Vec<f32> = placed(&layout, 410.0)
        .iter()
        .map(|(_, rect)| rect[2])
        .collect();
    assert_eq!(widths, [100.0, 300.0]);
}

#[test]
fn a_panel_moves_into_a_split_or_tab_panel_beside_it() {
    assert_eq!(
        after("h[a* h[b c] d]", |layout| layout.move_toward(Right)),
        "h[h[a* b c] d]"
    );
    assert_eq!(
        after("h[a h[b c] d*]", |layout| layout.move_toward(Left)),
        "h[a h[b c d*]]"
    );
    assert_eq!(
        after("h[a* v[b c] d]", |layout| layout.move_toward(Right)),
        "h[v[b c a*] d]"
    );
    assert_eq!(
        after("h[a* t[b c] d]", |layout| layout.move_toward(Right)),
        "h[t[a* b c] d]"
    );
}

#[test]
fn a_panel_leaves_the_panel_around_it_to_land_beside_it() {
    assert_eq!(
        after("h[a v[b* c d] e]", |layout| layout.move_toward(Left)),
        "h[a b* v[c d] e]"
    );
    assert_eq!(
        after("h[a v[b* c d] e]", |layout| layout.move_toward(Right)),
        "h[a v[c d] b* e]"
    );
    assert_eq!(
        after("h[a v[b* c]]", |layout| layout.move_toward(Left)),
        "h[a b* v[c]]"
    );
}

#[test]
fn a_panel_leaves_a_nested_parent_one_level_at_a_time() {
    assert_eq!(
        after("h[a h[h[b* c] d] e]", |layout| layout.move_toward(Left)),
        "h[a h[b* h[c] d] e]"
    );
    assert_eq!(
        after("h[a h[h[b c*] d] e]", |layout| layout.move_toward(Right)),
        "h[a h[h[b] c* d] e]"
    );
    assert_eq!(
        after("v[a v[v[b* c] d] e]", |layout| layout.move_toward(Up)),
        "v[a v[b* v[c] d] e]"
    );
    assert_eq!(
        after("v[a v[v[b c*] d] e]", |layout| layout.move_toward(Down)),
        "v[a v[v[b] c* d] e]"
    );
}

#[test]
fn a_panel_with_nothing_that_way_takes_the_edge_of_the_window() {
    assert_eq!(
        after("h[a v[b* c d]]", |layout| layout.move_toward(Right)),
        "h[a v[c d] b*]"
    );
    assert_eq!(
        after("h[a* b c]", |layout| layout.move_toward(Up)),
        "v[a* h[b c]]"
    );
    assert_eq!(
        after("h[a* b c]", |layout| layout.move_toward(Down)),
        "v[h[b c] a*]"
    );
    assert_eq!(
        after("h[a* b]", |layout| layout.move_toward(Down)),
        "v[h[b] a*]"
    );
}

#[test]
fn a_panel_leaves_the_outermost_panel_to_become_its_sibling() {
    assert_eq!(
        after("h[a* b c]", |layout| layout.move_toward(Left)),
        "h[a* h[b c]]"
    );
    assert_eq!(
        after("h[a b c*]", |layout| layout.move_toward(Right)),
        "h[h[a b] c*]"
    );
    assert_eq!(
        after("v[a* b c]", |layout| layout.move_toward(Up)),
        "v[a* v[b c]]"
    );
    assert_eq!(
        after("t[a* b c]", |layout| layout.move_toward(Left)),
        "h[a* t[b c]]"
    );
}

#[test]
fn the_outermost_panel_does_not_move() {
    assert_eq!(after("a", |layout| layout.move_toward(Left)), "a*");
    assert_eq!(after("h[a b]*", |layout| layout.move_toward(Up)), "h[a b]*");
}

#[test]
fn moving_out_of_a_split_empties_it_and_removes_it() {
    let mut layout = layout("h[a b*]");
    layout.split(Axis::Vertical);
    layout.move_toward(Left);
    assert_eq!(tree(&layout), "h[a b*]");
}

/// How tall a tab bar is in these tests, in logical pixels.
const TAB_BAR: f32 = 20.0;

/// Returns the room of a window `width` logical pixels wide and 100 tall, with 10 between
/// Panels, children of a Split Panel inset by 5, and tab bars [`TAB_BAR`] tall.
fn room(width: f32) -> Room {
    Room {
        area: euclid::rect(0.0, 0.0, width, 100.0),
        gap: 10.0,
        inset: 5.0,
        tab_bar: TAB_BAR,
    }
}

/// Returns where the Content Panels of `layout` on show go in the [`room`] of a window `width`
/// logical pixels wide: for each, the letter it shows and its left edge, top edge, width and
/// height.
fn placed(layout: &Layout<char>, width: f32) -> Vec<(char, [f32; 4])> {
    placed_in(layout, room(width))
}

/// Returns where the Content Panels of `layout` on show go in `room`: for each, the letter it
/// shows and its left edge, top edge, width and height.
fn placed_in(layout: &Layout<char>, room: Room) -> Vec<(char, [f32; 4])> {
    let placed = layout.place(room).into_iter();
    placed
        .map(|Placed { id, rect }| (*layout.content(id).unwrap(), edges(rect)))
        .collect()
}

/// Returns the left edge, top edge, width and height of `rect`.
fn edges(rect: Rect) -> [f32; 4] {
    [
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ]
}

/// Returns the room the focused Panel of `layout` fills in the [`room`] of a window 210 logical
/// pixels wide, as [`edges`] gives it.
fn focused_room(layout: &Layout<char>) -> Option<[f32; 4]> {
    layout.focused_rect(room(210.0)).map(edges)
}

#[test]
fn a_focused_content_panel_fills_the_room_it_is_placed_in() {
    let layout = layout("h[a v[b c*]]");
    assert_eq!(focused_room(&layout), Some([115.0, 55.0, 90.0, 40.0]));
    assert_eq!(focused_room(&Layout::new()), None);
}

#[test]
fn a_focused_split_panel_fills_the_room_of_the_panels_inside_it() {
    let mut layout = layout("h[a v[b c*]]");
    layout.focus_parent();
    assert_eq!(focused_room(&layout), Some([110.0, 0.0, 100.0, 100.0]));
    layout.focus_parent();
    assert_eq!(
        focused_room(&layout),
        Some([110.0, 0.0, 100.0, 100.0]),
        "the outermost Panel never takes focus"
    );
}

#[test]
fn a_focused_tab_panel_fills_the_room_of_its_tab_bar_and_the_tab_on_show() {
    let mut layout = layout("h[a t[b c*]]");
    assert_eq!(focused_room(&layout), Some([110.0, 30.0, 100.0, 70.0]));
    layout.focus_parent();
    assert_eq!(tree(&layout), "h[a t[b c]*]");
    assert_eq!(focused_room(&layout), Some([110.0, 0.0, 100.0, 100.0]));
}

#[test]
fn a_panel_in_a_tab_that_is_not_on_show_is_not_on_show() {
    let mut layout = layout("h[a t[v[b c*] d]]");
    let [a, b, d] = ['a', 'b', 'd'].map(|letter| showing(&layout, letter));
    layout.focus_parent();
    let split = layout.focused().unwrap();
    assert!([a, b, split].into_iter().all(|id| layout.on_show(id)));
    assert!(!layout.on_show(d));

    layout.focus(d);
    assert!(layout.on_show(a) && layout.on_show(d));
    assert!(!layout.on_show(b) && !layout.on_show(split));
    assert!(!layout.on_show(NOWHERE));
    assert!(!Layout::<char>::new().on_show(a));
}

#[test]
fn the_panel_that_takes_focus_when_another_closes_comes_on_show() {
    let mut layout = layout("t[v[a b] c]");
    for letter in ['a', 'c', 'b'] {
        layout.focus(showing(&layout, letter));
    }
    layout.close(showing(&layout, 'b'));
    assert_eq!(tree(&layout), "t[v[a*] c]");
    assert!(layout.on_show(showing(&layout, 'a')));
    assert!(!layout.on_show(showing(&layout, 'c')));
}

#[test]
fn panels_of_a_split_share_its_room_with_gaps_between() {
    assert_eq!(
        placed(&layout("h[a b]"), 310.0),
        [
            ('a', [0.0, 0.0, 150.0, 100.0]),
            ('b', [160.0, 0.0, 150.0, 100.0]),
        ]
    );
    assert_eq!(
        placed(&layout("a"), 210.0),
        [('a', [0.0, 0.0, 210.0, 100.0])]
    );
    assert_eq!(placed(&Layout::new(), 210.0), []);
}

#[test]
fn a_split_panel_insets_its_children_from_its_bounds() {
    assert_eq!(
        placed(&layout("h[a v[b c]]"), 210.0),
        [
            ('a', [0.0, 0.0, 100.0, 100.0]),
            ('b', [115.0, 5.0, 90.0, 40.0]),
            ('c', [115.0, 55.0, 90.0, 40.0]),
        ]
    );
}

#[test]
fn only_the_tab_on_show_is_placed() {
    let mut layout = layout("h[a t[b c]]");
    let c = showing(&layout, 'c');
    layout.focus(c);
    assert_eq!(
        placed(&layout, 210.0),
        [
            ('a', [0.0, 0.0, 100.0, 100.0]),
            ('c', [110.0, 30.0, 100.0, 70.0]),
        ]
    );
    let letters: Vec<char> = layout
        .contents()
        .into_iter()
        .map(|(_, letter)| *letter)
        .collect();
    assert_eq!(letters, ['a', 'b', 'c']);
}

#[test]
fn fullscreen_expands_the_focused_panel_and_keeps_it_in_the_tree() {
    let mut layout = layout("h[a v[b c*]]");
    layout.toggle_fullscreen();
    assert_eq!(layout.fullscreen, Some(showing(&layout, 'c')));
    assert_eq!(tree(&layout), "h[a v[b c*]]");
    assert_eq!(placed(&layout, 210.0), [('c', [0.0, 0.0, 210.0, 100.0])]);
    assert_eq!(bars(&layout, 210.0), []);

    layout.toggle_fullscreen();
    assert_eq!(layout.fullscreen, None);
    assert_eq!(
        placed(&layout, 210.0),
        [
            ('a', [0.0, 0.0, 100.0, 100.0]),
            ('b', [115.0, 5.0, 90.0, 40.0]),
            ('c', [115.0, 55.0, 90.0, 40.0]),
        ]
    );
}

#[test]
fn fullscreen_on_a_split_panel_shows_its_children_across_the_window() {
    let mut layout = layout("h[a v[b c*]]");
    let split = layout.parent(showing(&layout, 'b')).unwrap().id();
    layout.focus_parent();
    layout.toggle_fullscreen();
    assert_eq!(layout.fullscreen, Some(split));
    assert_eq!(tree(&layout), "h[a v[b c]*]");
    assert_eq!(
        placed(&layout, 210.0),
        [
            ('b', [0.0, 0.0, 210.0, 45.0]),
            ('c', [0.0, 55.0, 210.0, 45.0]),
        ]
    );
    assert!(!layout.on_show(showing(&layout, 'a')));
    assert!(layout.on_show(showing(&layout, 'b')));
    assert!(layout.on_show(showing(&layout, 'c')));
}

#[test]
fn fullscreen_on_a_tab_panel_keeps_its_tab_bar() {
    let mut layout = layout("h[a t[b c*]]");
    layout.focus_parent();
    layout.toggle_fullscreen();
    assert_eq!(placed(&layout, 210.0), [('c', [0.0, 30.0, 210.0, 70.0])]);
    assert_eq!(
        bars(&layout, 210.0),
        [("bc".into(), [0.0, 0.0, 210.0, 20.0])]
    );
}

#[test]
fn focus_leaving_a_fullscreen_panel_puts_it_back() {
    let mut layout = layout("h[a v[b c*]]");
    layout.toggle_fullscreen();

    layout.focus_toward(Left);

    assert_eq!(layout.fullscreen, None);
    assert_eq!(tree(&layout), "h[a* v[b c]]");
}

#[test]
fn closing_a_fullscreen_panel_puts_the_layout_back() {
    let mut layout = layout("h[a v[b c*]]");
    layout.toggle_fullscreen();

    layout.close(showing(&layout, 'c'));

    assert_eq!(layout.fullscreen, None);
    assert_eq!(tree(&layout), "h[a v[b*]]");
}

#[test]
fn nothing_can_be_fullscreen_in_an_empty_layout() {
    let mut layout = Layout::<char>::new();
    layout.toggle_fullscreen();
    assert_eq!(layout.fullscreen, None);
    assert_eq!(tree(&layout), "empty");
}

/// Returns where the tab bars of `layout` on show go in the [`room`] of a window `width` logical
/// pixels wide, as [`edges`] gives them, each with the letters of its tabs.
fn bars(layout: &Layout<char>, width: f32) -> Vec<(String, [f32; 4])> {
    let bars = layout.tab_bars(room(width)).into_iter();
    let letters = |id: PanelId| -> String {
        let tabs = layout.tabs(id).into_iter();
        tabs.map(|tab| *layout.content(tab.recent).unwrap())
            .collect()
    };
    bars.map(|Placed { id, rect }| (letters(id), edges(rect)))
        .collect()
}

#[test]
fn the_tab_on_show_sits_below_the_tab_bar_after_a_gap() {
    let tabs = layout("t[a b]");
    assert_eq!(placed(&tabs, 100.0), [('a', [0.0, 30.0, 100.0, 70.0])]);
    assert_eq!(bars(&tabs, 100.0), [("ab".into(), [0.0, 0.0, 100.0, 20.0])]);
    assert_eq!(bars(&layout("h[a b]"), 100.0), []);
    assert_eq!(bars(&Layout::new(), 100.0), []);
}

#[test]
fn a_tab_panel_inside_another_has_its_bar_below_the_outer_bar() {
    let layout = layout("t[t[a b] c]");
    assert_eq!(placed(&layout, 100.0), [('a', [0.0, 60.0, 100.0, 40.0])]);
    assert_eq!(
        bars(&layout, 100.0),
        [
            ("ac".into(), [0.0, 0.0, 100.0, 20.0]),
            ("ab".into(), [0.0, 30.0, 100.0, 20.0]),
        ]
    );
}

#[test]
fn a_tab_panel_inside_a_split_panel_takes_its_bar_from_its_own_share() {
    let layout = layout("h[a t[b c]]");
    assert_eq!(
        placed(&layout, 210.0),
        [
            ('a', [0.0, 0.0, 100.0, 100.0]),
            ('b', [110.0, 30.0, 100.0, 70.0]),
        ]
    );
    assert_eq!(
        bars(&layout, 210.0),
        [("bc".into(), [110.0, 0.0, 100.0, 20.0])]
    );
}

#[test]
fn a_split_panel_inside_a_tab_panel_shares_the_room_below_the_bar() {
    let layout = layout("t[v[a b] c]");
    assert_eq!(
        placed(&layout, 100.0),
        [
            ('a', [5.0, 35.0, 90.0, 25.0]),
            ('b', [5.0, 70.0, 90.0, 25.0]),
        ]
    );
    assert_eq!(
        bars(&layout, 100.0),
        [("ac".into(), [0.0, 0.0, 100.0, 20.0])]
    );
}

#[test]
fn a_tab_panel_too_short_for_its_bar_gives_the_bar_what_there_is() {
    let layout = layout("t[a b]");
    let short = Room {
        area: euclid::rect(0.0, 0.0, 100.0, 15.0),
        ..room(100.0)
    };
    let bars: Vec<Rect> = layout
        .tab_bars(short)
        .into_iter()
        .map(|bar| bar.rect)
        .collect();
    assert_eq!(bars, [euclid::rect(0.0, 0.0, 100.0, 15.0)]);
    let placed = layout.place(short);
    assert_eq!(placed[0].rect.size.height, 0.0);
}

#[test]
fn the_tab_bar_of_a_tab_panel_in_a_tab_not_on_show_is_not_placed() {
    let mut layout = layout("t[a t[b c]]");
    assert_eq!(bars(&layout, 100.0).len(), 1);
    layout.focus(showing(&layout, 'c'));
    assert_eq!(bars(&layout, 100.0).len(), 2);
    assert_eq!(layout.tab_panels().len(), 2);
}

#[test]
fn each_tab_stands_for_a_child_with_the_content_panel_that_had_focus_last() {
    let mut layout = layout("h[x t[a v[b c d] e]]");
    let [b, c, d] = ['b', 'c', 'd'].map(|letter| showing(&layout, letter));
    layout.focus(c);
    layout.focus(showing(&layout, 'x'));
    let tabs_id = layout.parent(showing(&layout, 'a')).unwrap().id();

    let tabs = layout.tabs(tabs_id);
    let split = layout.parent(b).unwrap().id();
    assert_eq!(tabs.len(), 3);
    assert_eq!(tabs[1].child, split);
    assert_eq!(tabs[1].recent, c);
    assert_eq!(tabs[1].contents, [b, c, d]);
    let shown: Vec<bool> = tabs.iter().map(|tab| tab.shown).collect();
    assert_eq!(shown, [false, true, false]);
    let a = showing(&layout, 'a');
    assert_eq!((tabs[0].child, tabs[0].recent), (a, a));
    assert_eq!(tabs[0].contents, [a]);
}

#[test]
fn a_panel_that_is_no_tab_panel_has_no_tabs() {
    let layout = layout("h[a v[b c]]");
    let split = layout.parent(showing(&layout, 'b')).unwrap().id();
    assert_eq!(layout.tabs(split), []);
    assert_eq!(layout.tabs(showing(&layout, 'a')), []);
    assert_eq!(layout.tabs(NOWHERE), []);
    assert_eq!(layout.tab_panels(), []);
    assert_eq!(Layout::<char>::new().tab_panels(), []);
}

#[test]
fn the_outline_and_the_borders_inside_a_tab_sit_below_its_bar() {
    let mut layout = layout("t[v[a b] c]");
    assert_eq!(focused_room(&layout), Some([5.0, 35.0, 200.0, 25.0]));
    assert_eq!(
        border(&layout, 210.0, [50.0, 65.0]).map(|(_, _, axis)| axis),
        Some(Axis::Vertical)
    );
    assert_eq!(
        border(&layout, 210.0, [50.0, 25.0]),
        None,
        "in the gap under the bar"
    );
    layout.focus_parent();
    assert_eq!(focused_room(&layout), Some([0.0, 30.0, 210.0, 70.0]));
}

#[test]
fn a_panel_takes_its_share_of_a_split() {
    let mut layout = layout("h[a b]");
    layout.set_share(showing(&layout, 'a'), 0.5);
    assert_eq!(
        placed(&layout, 310.0),
        [
            ('a', [0.0, 0.0, 100.0, 100.0]),
            ('b', [110.0, 0.0, 200.0, 100.0]),
        ]
    );
    layout.set_share(showing(&layout, 'a'), -1.0);
    layout.set_share(NOWHERE, 5.0);
    let [(_, a), (_, b)] = placed(&layout, 310.0)[..] else {
        panic!("two Panels should be placed");
    };
    assert!(a[2] > 0.0 && a[2] < 5.0 && b[2] > 295.0);
}

#[test]
fn a_child_takes_the_share_of_the_tab_panel_it_replaces() {
    let mut layout = layout("h[a t[b c] d*]");
    let tabs = layout.parent(showing(&layout, 'b')).unwrap().id();
    layout.set_share(tabs, 3.0);
    layout.close(showing(&layout, 'c'));
    let widths: Vec<f32> = placed(&layout, 410.0)
        .iter()
        .map(|(_, rect)| rect[2])
        .collect();
    assert_eq!(widths, [78.0, 234.0, 78.0]);
}

#[test]
fn a_new_panel_takes_as_much_room_as_the_panel_it_opens_beside() {
    let mut layout = layout("h[a b]");
    layout.set_share(showing(&layout, 'a'), 0.5);
    layout.set_share(showing(&layout, 'b'), 1.5);
    layout.focus(showing(&layout, 'a'));
    layout.open('c', None);
    let widths: Vec<f32> = placed(&layout, 320.0)
        .iter()
        .map(|(_, rect)| rect[2])
        .collect();
    assert_eq!(widths, [60.0, 60.0, 180.0]);
}

#[test]
fn a_panel_keeps_the_share_of_the_split_around_it_after_its_sibling_closes() {
    let mut layout = layout("h[a b*]");
    layout.set_share(showing(&layout, 'b'), 3.0);
    layout.split(Axis::Vertical);
    let c = layout.open('c', None);
    assert_eq!(placed(&layout, 410.0)[0], ('a', [0.0, 0.0, 100.0, 100.0]));
    layout.close(c);
    assert_eq!(placed(&layout, 410.0)[1], ('b', [115.0, 5.0, 290.0, 90.0]));
}

#[test]
fn a_preferred_panel_opened_into_a_split_takes_its_preferred_length() {
    let mut layout = layout("h[a b]");
    let opened = layout.open('l', Some(showing(&layout, 'a')));
    layout.reflow_around(opened, Reflow::new(room(1010.0), &preferred));
    assert_eq!(
        placed(&layout, 1010.0),
        [
            ('a', [0.0, 0.0, 365.0, 100.0]),
            ('l', [375.0, 0.0, 260.0, 100.0]),
            ('b', [645.0, 0.0, 365.0, 100.0]),
        ]
    );
}

#[test]
fn a_preferred_height_applies_in_a_vertical_split() {
    let mut layout = layout("v[a b]");
    let opened = layout.open('m', Some(showing(&layout, 'a')));
    let tall = Room {
        area: euclid::rect(0.0, 0.0, 100.0, 300.0),
        gap: 10.0,
        inset: 5.0,
        tab_bar: TAB_BAR,
    };
    layout.reflow_around(opened, Reflow::new(tall, &preferred));
    assert_eq!(
        placed_in(&layout, tall),
        [
            ('a', [0.0, 0.0, 100.0, 125.0]),
            ('m', [0.0, 135.0, 100.0, 30.0]),
            ('b', [0.0, 175.0, 100.0, 125.0]),
        ]
    );
}

#[test]
fn a_preferred_panel_does_not_grow_past_its_preference_when_a_sibling_closes() {
    let mut layout = layout("h[a b]");
    let opened = layout.open('l', Some(showing(&layout, 'a')));
    layout.reflow_around(opened, Reflow::new(room(1010.0), &preferred));
    layout.close_in_room(showing(&layout, 'b'), Reflow::new(room(1010.0), &preferred));
    assert_eq!(
        placed(&layout, 1010.0),
        [
            ('a', [0.0, 0.0, 740.0, 100.0]),
            ('l', [750.0, 0.0, 260.0, 100.0]),
        ]
    );
}

#[test]
fn a_preferred_panel_fills_a_split_when_its_last_sibling_closes() {
    let mut layout = layout("h[l b]");
    layout.reflow_around(showing(&layout, 'l'), Reflow::new(room(1010.0), &preferred));
    layout.close_in_room(showing(&layout, 'b'), Reflow::new(room(1010.0), &preferred));
    assert_eq!(placed(&layout, 1010.0), [('l', [0.0, 0.0, 1010.0, 100.0])]);
}

#[test]
fn a_panel_wider_than_its_preference_keeps_its_room_when_a_sibling_closes() {
    let mut layout = layout("h[l a b]");
    layout.set_share(showing(&layout, 'l'), 2.0);
    layout.set_share(showing(&layout, 'a'), 1.0);
    layout.set_share(showing(&layout, 'b'), 1.0);
    layout.close_in_room(showing(&layout, 'b'), Reflow::new(room(1010.0), &preferred));
    assert_eq!(
        placed(&layout, 1010.0),
        [
            ('l', [0.0, 0.0, 495.0, 100.0]),
            ('a', [505.0, 0.0, 505.0, 100.0]),
        ]
    );
}

#[test]
fn a_preferred_panel_in_a_split_of_four_reflows_after_a_close() {
    let mut layout = layout("h[l a b c]");
    layout.close_in_room(showing(&layout, 'c'), Reflow::new(room(1010.0), &preferred));
    assert_eq!(
        placed(&layout, 1010.0),
        [
            ('l', [0.0, 0.0, 260.0, 100.0]),
            ('a', [270.0, 0.0, 365.0, 100.0]),
            ('b', [645.0, 0.0, 365.0, 100.0]),
        ]
    );
}

#[test]
fn a_preferred_panel_in_a_nested_split_takes_its_length_inside_the_inset() {
    let mut layout = layout("h[a v[m c]]");
    layout.reflow_around(showing(&layout, 'm'), Reflow::new(room(200.0), &preferred));
    assert_eq!(
        placed(&layout, 200.0),
        [
            ('a', [0.0, 0.0, 95.0, 100.0]),
            ('m', [110.0, 5.0, 85.0, 30.0]),
            ('c', [110.0, 45.0, 85.0, 50.0]),
        ]
    );
}

#[test]
fn moving_within_a_split_reflows_it_with_the_preferences_intact() {
    let mut layout = layout("h[l a b*]");
    layout.reflow_around(showing(&layout, 'l'), Reflow::new(room(1010.0), &preferred));
    layout.move_toward_in_room(Left, Reflow::new(room(1010.0), &preferred));
    let placed = placed(&layout, 1010.0);
    assert_eq!(placed[0], ('l', [0.0, 0.0, 260.0, 100.0]));
    assert_eq!(placed[1], ('b', [270.0, 0.0, 365.0, 100.0]));
    assert_eq!(placed[2], ('a', [645.0, 0.0, 365.0, 100.0]));
}

/// Returns the letters of the two Panels on either side of the border of `layout` under the
/// point `x`, `y` of a window `width` logical pixels wide, with the axis it moves along. A
/// Split Panel shows as the letter of the first Content Panel inside it.
fn border(layout: &Layout<char>, width: f32, [x, y]: [f32; 2]) -> Option<(char, char, Axis)> {
    let border = layout.border_at(room(width), euclid::point2(x, y))?;
    let letter = |placed: Placed| {
        let first = layout.panel(placed.id).unwrap().leaves()[0];
        *layout.content(first).unwrap()
    };
    Some((letter(border.before), letter(border.after), border.axis()))
}

#[test]
fn the_gap_between_two_panels_of_a_split_is_a_border() {
    let flat = layout("h[a b c]");
    let horizontal = Some(('a', 'b', Axis::Horizontal));
    assert_eq!(border(&flat, 320.0, [105.0, 50.0]), horizontal);
    assert_eq!(border(&flat, 320.0, [105.0, 0.0]), horizontal);
    assert_eq!(
        border(&flat, 320.0, [213.0, 99.9]),
        Some(('b', 'c', Axis::Horizontal))
    );
    let tall = layout("v[a b]");
    assert_eq!(
        border(&tall, 100.0, [50.0, 50.0]),
        Some(('a', 'b', Axis::Vertical))
    );
}

#[test]
fn nothing_over_a_panel_or_outside_the_layout_is_a_border() {
    let flat = layout("h[a b c]");
    for point in [[50.0, 50.0], [99.9, 50.0], [115.0, 50.0], [400.0, 50.0]] {
        assert_eq!(border(&flat, 320.0, point), None, "at {point:?}");
    }
    assert_eq!(border(&flat, 320.0, [105.0, 100.0]), None);
    assert_eq!(border(&layout("a"), 320.0, [105.0, 50.0]), None);
    assert_eq!(border(&Layout::new(), 320.0, [105.0, 50.0]), None);
}

#[test]
fn a_split_panel_inside_another_has_borders_of_its_own() {
    let nested = layout("h[a v[b c]]");
    assert_eq!(
        border(&nested, 210.0, [105.0, 50.0]),
        Some(('a', 'b', Axis::Horizontal))
    );
    assert_eq!(
        border(&nested, 210.0, [150.0, 50.0]),
        Some(('b', 'c', Axis::Vertical))
    );
    assert_eq!(
        border(&nested, 210.0, [109.9, 50.0]),
        Some(('a', 'b', Axis::Horizontal)),
        "where the two borders meet, the outer one ends"
    );
    assert_eq!(
        border(&nested, 210.0, [110.0, 50.0]),
        Some(('b', 'c', Axis::Vertical)),
        "and the inner one starts"
    );
}

#[test]
fn a_border_in_a_tab_that_is_not_on_show_is_not_there() {
    let mut tabs = layout("h[a t[d v[b c]]]");
    tabs.focus(showing(&tabs, 'd'));
    assert_eq!(border(&tabs, 210.0, [150.0, 65.0]), None);
    tabs.focus(showing(&tabs, 'b'));
    assert_eq!(
        border(&tabs, 210.0, [150.0, 65.0]),
        Some(('b', 'c', Axis::Vertical))
    );
}

/// Returns the widths of the Content Panels of `layout` in a window `width` logical pixels
/// wide, rounded to whole logical pixels, after the border under the point `from` is dragged to
/// the point `to`.
fn dragged(layout: &mut Layout<char>, width: f32, [from, to]: [[f32; 2]; 2]) -> Vec<f32> {
    let point = |[x, y]: [f32; 2]| euclid::point2(x, y);
    let border = layout.border_at(room(width), point(from)).unwrap();
    layout.drag(border, point(to));
    let rooms = placed(layout, width).into_iter();
    rooms.map(|(_, [_, _, width, _])| width.round()).collect()
}

#[test]
fn dragging_a_border_trades_room_between_the_two_panels_beside_it() {
    let mut flat = layout("h[a b c d]");
    assert_eq!(
        dragged(&mut flat, 430.0, [[215.0, 50.0], [235.0, 90.0]]),
        [100.0, 120.0, 80.0, 100.0]
    );
    assert_eq!(
        dragged(&mut flat, 430.0, [[235.0, 50.0], [205.0, 50.0]]),
        [100.0, 90.0, 110.0, 100.0]
    );
}

#[test]
fn the_border_of_a_vertical_split_moves_up_and_down() {
    let mut tall = layout("v[a b]");
    let room = Room {
        area: euclid::rect(0.0, 0.0, 100.0, 310.0),
        ..room(100.0)
    };
    let border = tall.border_at(room, euclid::point2(50.0, 155.0));
    tall.drag(border.unwrap(), euclid::point2(80.0, 175.0));
    let placed = tall.place(room).into_iter();
    let heights: Vec<f32> = placed.map(|placed| placed.rect.size.height).collect();
    assert_eq!(heights, [170.0, 130.0]);
}

#[test]
fn a_drag_stops_where_a_panel_would_get_too_short() {
    let mut flat = layout("h[a b c]");
    assert_eq!(
        dragged(&mut flat, 320.0, [[105.0, 50.0], [300.0, 50.0]]),
        [152.0, 48.0, 100.0]
    );
    let border = 155.0;
    assert_eq!(
        dragged(&mut flat, 320.0, [[border, 50.0], [-50.0, 50.0]]),
        [48.0, 152.0, 100.0]
    );
}

#[test]
fn a_panel_shorter_than_the_least_does_not_get_shorter() {
    let mut narrow = layout("h[a b]");
    assert_eq!(
        dragged(&mut narrow, 70.0, [[32.0, 50.0], [40.0, 50.0]]),
        [30.0, 30.0]
    );
    assert_eq!(
        dragged(&mut narrow, 70.0, [[32.0, 50.0], [0.0, 50.0]]),
        [30.0, 30.0]
    );
}

#[test]
fn a_border_whose_panels_are_no_longer_siblings_does_not_move() {
    let mut nested = layout("h[a b* c]");
    let border = nested.border_at(room(320.0), euclid::point2(105.0, 50.0));
    nested.split(Axis::Vertical);
    nested.open('d', None);
    nested.drag(border.unwrap(), euclid::point2(135.0, 50.0));
    assert_eq!(tree(&nested), "h[a v[b d*] c]");
    let widths: Vec<f32> = placed(&nested, 320.0).iter().map(|(_, r)| r[2]).collect();
    assert_eq!(widths, [100.0, 90.0, 90.0, 100.0]);
}

#[test]
fn a_panel_is_written_as_its_number() {
    assert_eq!(PanelId(7).to_string(), "7");
}

mod report;
mod saved;
