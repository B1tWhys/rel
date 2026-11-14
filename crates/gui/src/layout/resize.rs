//! Finding the border between two neighbouring children of a Split Panel, and moving it, which
//! the person does by dragging it to give one of the two Panels room from the other.
//!
//! The geometry belongs here, and turning the mouse into these calls belongs in `window`. Only
//! the shares of the two Panels change, so a Layout keeps no other record of a drag.

use euclid::default::{Point2D, Vector2D};

use super::place::Span;
use super::{Axis, Kind, Layout, Panel, Placed, Rect, Room};

/// A point of the window, in logical pixels from the top left corner of the room the Layout
/// fills.
pub type Point = Point2D<f32>;

/// How short a drag can make a Panel along the axis of the drag, in logical pixels. That leaves
/// room for one line of text with the space around it, so the person can still see what the
/// Panel is and drag its border back.
pub const MIN_LENGTH: f32 = 48.0;

/// The border between two neighbouring children of a Split Panel, as the person grabbed it to
/// drag it. It stays valid for one drag, while the Layout fills the same room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    /// The axis the Split Panel places its children along, which the border moves along.
    axis: Axis,
    /// The child before the border, left of it or above it, where it was when grabbed.
    pub(super) before: Placed,
    /// The child after the border, right of it or below it, where it was when grabbed.
    pub(super) after: Placed,
    /// Where the pointer grabbed the border.
    pub(super) grabbed: Point,
}

impl Border {
    /// Returns the axis the border moves along: horizontal for a border between Panels side by
    /// side, vertical for one between Panels one above another.
    #[must_use]
    pub fn axis(self) -> Axis {
        self.axis
    }
}

/// The empty room between two neighbouring children of a Split Panel, where the person can grab
/// the border between them.
struct Gap {
    /// Where the room is.
    rect: Rect,
    /// The border it belongs to, grabbed nowhere yet.
    border: Border,
}

/// Returns how far `moved` goes along `axis`.
fn along(moved: Vector2D<f32>, axis: Axis) -> f32 {
    match axis {
        Axis::Horizontal => moved.x,
        Axis::Vertical => moved.y,
    }
}

impl<C> Layout<C> {
    /// Returns the border under `point` when the Layout fills `room`, grabbed there, or nothing
    /// if `point` is over a Panel or outside the Layout. A border inside a tab that is not on
    /// show is not drawn, so it is never under the point.
    ///
    /// Where the borders of a Split Panel and of a Split Panel inside it meet, the inner one is
    /// under the point. It is the shorter target of the two, and the outer one can still be
    /// grabbed along the rest of its length.
    #[must_use]
    pub fn border_at(&self, room: Room, point: Point) -> Option<Border> {
        let placed = self.placer(room).placed;
        let gaps = placed
            .iter()
            .flat_map(|split| self.gaps_in(*split, &placed));
        let innermost = gaps.filter(|gap| gap.rect.contains(point)).last()?;
        Some(Border {
            grabbed: point,
            ..innermost.border
        })
    }

    /// Returns the gaps between the children of `split`, if it is a Split Panel, where `placed`
    /// puts them. A Split Panel comes before the Panels inside it in `placed`, so the gaps of an
    /// outer Split Panel come before those of the ones inside it.
    fn gaps_in(&self, split: Placed, placed: &[Placed]) -> Vec<Gap> {
        let panel = self.panel(split.id);
        let Some(Kind::Split(axis)) = panel.and_then(Panel::kind) else {
            return Vec::new();
        };
        let children = panel.map_or_default(Panel::children).iter();
        let rooms: Vec<Placed> = children
            .filter_map(|child| placed.iter().find(|placed| placed.id == child.id()))
            .copied()
            .collect();
        let pairs = rooms.iter().zip(rooms.iter().skip(1));
        let gap = |(before, after): (&Placed, &Placed)| {
            let start = Span::of(before.rect, axis).end();
            let length = Span::of(after.rect, axis).start - start;
            Gap {
                rect: Span { start, length }.across(split.rect, axis),
                border: Border {
                    axis,
                    before: *before,
                    after: *after,
                    grabbed: Point::zero(),
                },
            }
        };
        pairs.map(gap).collect()
    }

    /// Moves `border` as far as the pointer, now at `to`, has moved from where it grabbed the
    /// border, giving one of the two Panels beside it the room the other gives up. Every other
    /// sibling keeps its room. Neither Panel gets shorter than [`MIN_LENGTH`] along the axis,
    /// or than it was when grabbed if it was shorter already, so the border stops there.
    ///
    /// Does nothing if the two Panels are no longer siblings.
    pub fn drag(&mut self, border: Border, to: Point) {
        let before = Span::of(border.before.rect, border.axis).length;
        let after = Span::of(border.after.rect, border.axis).length;
        let total = before + after;
        let Some(shares) = self.shares_beside(border).filter(|_| total > 0.0) else {
            return;
        };
        let moved = along(to - border.grabbed, border.axis);
        let least = MIN_LENGTH.min(before);
        let most = total - MIN_LENGTH.min(after);
        let length = (before + moved).clamp(least, most);
        let share = shares * length / total;
        self.set_share(border.before.id, share);
        self.set_share(border.after.id, shares - share);
    }

    /// Returns the sum of the shares of the two Panels beside `border`, or nothing if they are
    /// no longer siblings.
    fn shares_beside(&self, border: Border) -> Option<f32> {
        let parent = |id| self.parent(id).map(Panel::id);
        let around = parent(border.before.id);
        let siblings = around.is_some() && around == parent(border.after.id);
        let share = |id| self.panel(id).map_or(0.0, Panel::share);
        siblings.then(|| share(border.before.id) + share(border.after.id))
    }
}
