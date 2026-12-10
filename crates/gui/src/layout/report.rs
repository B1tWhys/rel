//! The form a Layout takes for a bug report about the tree algorithm, and building it.
//!
//! A report holds what a reader needs to see the tree and to reproduce where each Panel went: the
//! saved form of the tree, the room it was placed in, and the rectangles that placing it
//! produced. The saved form drops a Tab Panel that waits for a second child, so the report keeps
//! that Panel's place as a path through the tree. A report is made to be pasted into a bug report,
//! not to restore a Layout.

use serde::{Deserialize, Serialize};

use super::{Layout, Placed, Rect, Room, Saved};

/// The shape of a report, which changes when a report's fields change. A reader treats a report
/// of any other version as unreadable.
const VERSION: u32 = 3;

/// A rectangle as a report keeps it, since [`Rect`] has no saved form of its own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct ReportRect {
    /// How far the left edge is from the left edge of the Layout's area, in logical pixels.
    x: f32,
    /// How far the top edge is from the top edge of the Layout's area, in logical pixels.
    y: f32,
    /// How wide the rectangle is, in logical pixels.
    width: f32,
    /// How tall the rectangle is, in logical pixels.
    height: f32,
}

impl ReportRect {
    /// Turns `rect` into the rectangle a report keeps.
    fn of(rect: Rect) -> Self {
        Self {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        }
    }
}

/// The room a report's Layout was placed in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct ReportRoom {
    /// The area the Layout filled, in logical pixels.
    area: ReportRect,
    /// The room left empty between two neighbouring Panels of a Split Panel, and between a Tab
    /// Panel's tab bar and the child on show below it, in logical pixels.
    gap: f32,
    /// How far the children of a Split Panel other than the outermost one sit inside its bounds
    /// on every edge, in logical pixels.
    inset: f32,
    /// How tall the tab bar across the top of a Tab Panel is, in logical pixels.
    tab_bar: f32,
}

impl ReportRoom {
    /// Turns `room` into the room a report keeps.
    fn of(room: Room) -> Self {
        Self {
            area: ReportRect::of(room.area),
            gap: room.gap,
            inset: room.inset,
            tab_bar: room.tab_bar,
        }
    }
}

/// Where one Panel went when a Layout was placed, as a report keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct ReportPlaced {
    /// The Panel, by the number that tells it apart in its Layout.
    panel: u64,
    /// The room the Panel filled.
    rect: ReportRect,
}

impl ReportPlaced {
    /// Turns `placed` into the Panel and rectangle a report keeps.
    fn of(placed: Placed) -> Self {
        Self {
            panel: placed.id.0,
            rect: ReportRect::of(placed.rect),
        }
    }
}

/// A snapshot of a Layout for pasting into a bug report, with the room each Panel filled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutReport<S> {
    /// The shape of the report, as [`VERSION`] says.
    version: u32,
    /// The Layout as it is saved between runs, with what each Content Panel shows as `S`.
    layout: Saved<S>,
    /// The way from the outermost Panel down to the Tab Panel that waits for a second child, or
    /// nothing if no Tab Panel waits. The saved form drops a waiting Tab Panel, so the report
    /// keeps its place here.
    waiting: Option<Vec<usize>>,
    /// The way from the outermost Panel down to the full-screen Panel, or nothing if no Panel is
    /// full-screen. The saved form drops full-screen, so the report keeps its place here.
    fullscreen: Option<Vec<usize>>,
    /// The room the Layout was placed in.
    room: ReportRoom,
    /// Where each Content Panel on show went.
    placed: Vec<ReportPlaced>,
    /// Where the tab bar of each Tab Panel on show went.
    tab_bars: Vec<ReportPlaced>,
    /// The room the focused Panel filled, or nothing while the Layout is empty.
    focused: Option<ReportRect>,
}

impl<C> Layout<C> {
    /// Returns this Layout in the form a bug report pastes, placed in `room`, with `save` giving
    /// what each Content Panel shows. The report holds the saved tree, the Tab Panel that waits
    /// for a second child if there is one, and the rectangles that placing the Layout produced.
    #[must_use]
    pub fn report<S>(&self, room: Room, save: impl Fn(&C) -> S) -> LayoutReport<S> {
        let waiting = self
            .waiting
            .and_then(|id| self.root.as_ref().and_then(|root| root.path_to(id)));
        let fullscreen = self
            .fullscreen
            .and_then(|id| self.root.as_ref().and_then(|root| root.path_to(id)));
        let placed = self.place(room).into_iter().map(ReportPlaced::of).collect();
        let tab_bars = self
            .tab_bars(room)
            .into_iter()
            .map(ReportPlaced::of)
            .collect();
        let focused = self.focused_rect(room).map(ReportRect::of);
        LayoutReport {
            version: VERSION,
            layout: self.saved(save),
            waiting,
            fullscreen,
            room: ReportRoom::of(room),
            placed,
            tab_bars,
            focused,
        }
    }
}
