//! The Layout as a tree and the operations that rearrange it, which follow i3 (ADR-0020).
//!
//! Nothing here draws, and nothing here imports iced, so every rule for splitting, moving and
//! focusing Panels is tested without a window. Code that draws a Layout, or that turns a key or a
//! click into one of these operations, belongs in `window`. What a Content Panel shows is the
//! caller's type `C`, so nothing about Sessions belongs here either. The form a Layout takes to
//! be saved between runs belongs here, and reading and writing the file it is saved in does not.

mod edit;
mod focus;
mod fullscreen;
mod moving;
mod place;
mod reflow;
mod report;
mod resize;
mod saved;
mod tabs;
#[cfg(test)]
mod tests;
mod tidy;
mod tree;

use std::fmt;

pub use place::{Placed, Rect, Room};
pub use report::LayoutReport;
pub use resize::{Border, Point};
pub use saved::Saved;
use serde::{Deserialize, Serialize};

/// The identity of one Panel, which stays the same wherever the Panel moves in its Layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PanelId(u64);

impl fmt::Display for PanelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The line a Panel's children are placed along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Side by side, from left to right.
    Horizontal,
    /// One above another, from top to bottom.
    Vertical,
}

impl Axis {
    /// Returns the axis that crosses this one.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
}

/// How large a Content Panel would like to be, in logical pixels, along each axis. A Panel Type
/// may have a preference for one axis, both, or neither. The preference is an attempt, not a
/// limit: the Layout gives the Panel as much of it as the room and the other Panels allow.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SizePreference {
    /// How wide the Panel would like to be in a horizontal Split Panel, which places its children
    /// side by side. Missing means no preference along the width.
    pub width: Option<f32>,
    /// How tall the Panel would like to be in a vertical Split Panel, which places its children
    /// one above another. Missing means no preference along the height.
    pub height: Option<f32>,
}

impl SizePreference {
    /// No preference along either axis.
    pub const NONE: Self = Self {
        width: None,
        height: None,
    };

    /// Returns how long the Panel would like to be along `axis`, in logical pixels.
    #[must_use]
    pub fn along(self, axis: Axis) -> Option<f32> {
        match axis {
            Axis::Horizontal => self.width,
            Axis::Vertical => self.height,
        }
    }
}

/// The room a Split Panel fills, and how to find what size each Content Panel prefers, for
/// reflowing the Split's children after one is added or removed.
pub struct Reflow<'a, C> {
    /// The room the Layout fills, which turns preferred pixels into shares.
    pub room: Room,
    /// Returns the preferred size of a Content Panel.
    pub preference: &'a dyn Fn(&C) -> SizePreference,
}

impl<C> Copy for Reflow<'_, C> {}

impl<C> Clone for Reflow<'_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, C> Reflow<'a, C> {
    /// Creates the room and preference function for one reflow.
    #[must_use]
    pub fn new(room: Room, preference: &'a dyn Fn(&C) -> SizePreference) -> Self {
        Self { room, preference }
    }
}

/// How a Panel with children shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A Split Panel, which shows every child along this axis.
    Split(Axis),
    /// A Tab Panel, which shows one child at a time.
    Tabs,
}

impl Kind {
    /// Returns the axis that focus and moves travel along to pass from one child to the next.
    /// Tabs sit side by side, so a Tab Panel's is horizontal.
    #[must_use]
    pub fn axis(self) -> Axis {
        match self {
            Self::Split(axis) => axis,
            Self::Tabs => Axis::Horizontal,
        }
    }
}

/// A way to go from the focused Panel, to focus another or to move it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Towards the left edge of the window.
    Left,
    /// Towards the right edge of the window.
    Right,
    /// Towards the top of the window.
    Up,
    /// Towards the bottom of the window.
    Down,
}

impl Direction {
    /// Returns the axis this direction travels along.
    #[must_use]
    pub fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Horizontal,
            Self::Up | Self::Down => Axis::Vertical,
        }
    }

    /// Returns whether this direction leads to later children, those further right or further
    /// down, rather than to earlier ones.
    #[must_use]
    pub fn forward(self) -> bool {
        matches!(self, Self::Right | Self::Down)
    }
}

/// One Panel of a Layout, with every Panel inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel<C> {
    /// What the Panel is told apart by.
    id: PanelId,
    /// How much room the Panel takes in a Split Panel, as a share of the sum over its siblings.
    /// Always above zero.
    share: f32,
    /// What the Panel shows or holds.
    node: Node<C>,
}

/// What a Panel is made of.
#[derive(Debug, Clone, PartialEq)]
pub enum Node<C> {
    /// A Content Panel, showing this.
    Content(C),
    /// A Split Panel or a Tab Panel.
    Children {
        /// Which of the two it is.
        kind: Kind,
        /// The Panels inside it, from left to right or from top to bottom.
        children: Vec<Panel<C>>,
    },
}

impl<C> Panel<C> {
    /// Returns what tells this Panel apart from every other in its Layout.
    #[must_use]
    pub fn id(&self) -> PanelId {
        self.id
    }

    /// Returns what this Panel shows or holds, for drawing it.
    #[must_use]
    pub fn node(&self) -> &Node<C> {
        &self.node
    }
}

/// The tree of Panels that fills a GUI window, with the one Panel that has focus.
///
/// Focus rests on any Panel but the outermost one while it has Panels inside it, not only on a
/// Content Panel, and an operation acts on the focused Panel with everything inside it. A Layout
/// with any Panel in it always has a focused one.
///
/// ```text
/// Split Panel (horizontal)
/// |-- Content Panel
/// `-- Tab Panel
///     |-- Content Panel
///     `-- Split Panel (vertical)      <- focus here covers both Panels below
///         |-- Content Panel
///         `-- Content Panel
/// ```
///
/// A Split Panel or Tab Panel with no children is removed. A Split Panel with a single child
/// stays, until it is empty. A Tab Panel with a single child is replaced by that child, except a
/// Tab Panel that [`Layout::arrange`] has just put around the focused Panel, which waits for a
/// second child until focus leaves it:
///
/// ```text
///              arrange as tabs
///   settled ---------------------> waiting (one child)
///      ^                              |
///      |  a second child opens in it  |
///      |  or focus leaves it          |
///      `------------------------------'
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Layout<C> {
    /// The Panel that holds every other. Missing while the Layout is empty.
    root: Option<Panel<C>>,
    /// The Panel that operations act on. Missing only while the Layout is empty.
    focused: Option<PanelId>,
    /// Every Content Panel, starting with the one that had focus last.
    recency: Vec<PanelId>,
    /// The Tab Panel that is kept although it has a single child, because the person has just
    /// made it and has yet to open a second Panel in it.
    waiting: Option<PanelId>,
    /// The Panel shown full-screen, kept in its place in the tree and only drawn expanded until
    /// full-screen ends.
    fullscreen: Option<PanelId>,
    /// The number the next new Panel is told apart by.
    next_id: u64,
}

impl<C> Default for Layout<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Layout<C> {
    /// Creates a Layout with no Panels.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: None,
            focused: None,
            recency: Vec::new(),
            waiting: None,
            fullscreen: None,
            next_id: 0,
        }
    }

    /// Returns the Panel that holds every other, or nothing while the Layout is empty.
    #[must_use]
    pub fn root(&self) -> Option<&Panel<C>> {
        self.root.as_ref()
    }

    /// Returns the Panel that has focus, or nothing while the Layout is empty.
    #[must_use]
    pub fn focused(&self) -> Option<PanelId> {
        self.focused
    }

    /// Returns what the Content Panel `id` shows, or nothing if `id` is no Content Panel of this
    /// Layout.
    #[must_use]
    pub fn content(&self, id: PanelId) -> Option<&C> {
        match &self.panel(id)?.node {
            Node::Content(content) => Some(content),
            Node::Children { .. } => None,
        }
    }

    /// Returns what the Content Panel `id` shows, to change it in place, or nothing if `id` is no
    /// Content Panel of this Layout.
    pub fn content_mut(&mut self, id: PanelId) -> Option<&mut C> {
        match &mut self.panel_mut(id)?.node {
            Node::Content(content) => Some(content),
            Node::Children { .. } => None,
        }
    }

    /// Returns every Content Panel with what it shows, in the order they are drawn, including
    /// those in tabs that are not on show.
    #[must_use]
    pub fn contents(&self) -> Vec<(PanelId, &C)> {
        let leaves = self.root.as_ref().map_or_default(Panel::leaves);
        let shown = |id: PanelId| Some((id, self.content(id)?));
        leaves.into_iter().filter_map(shown).collect()
    }

    /// Returns the Content Panel that had focus last among those showing something `wanted`
    /// accepts.
    pub fn recent(&self, wanted: impl Fn(&C) -> bool) -> Option<PanelId> {
        let accepted = |id: &PanelId| self.content(*id).is_some_and(&wanted);
        self.recency.iter().copied().find(accepted)
    }

    /// Returns which child of the Tab Panel `id` is the one on show, counting from 0: the child
    /// that had focus last. Returns nothing if `id` has no children.
    #[must_use]
    pub fn shown_child(&self, id: PanelId) -> Option<usize> {
        let shown = self.recent_leaf(id);
        let children = self.panel(id)?.children();
        children.iter().position(|child| child.contains(shown))
    }
}
