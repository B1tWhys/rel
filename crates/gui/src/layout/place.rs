//! Working out where in the window each Panel goes, in logical pixels, which is all the window
//! needs to draw a Layout: the room of each Content Panel on show, and of the tab bar across the
//! top of each Tab Panel on show.

use euclid::rect;

use super::{Axis, Kind, Layout, Panel, PanelId};

/// A rectangle of the window, in logical pixels from its top left corner.
pub type Rect = euclid::default::Rect<f32>;

/// Where a Panel that is on show goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The Panel.
    pub id: PanelId,
    /// The room it fills.
    pub rect: Rect,
}

/// The room a Layout fills, and the room it leaves around and between its Panels, as
/// [`Layout::place`] and the functions beside it take it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    /// The area the Layout fills.
    pub area: Rect,
    /// The room left empty between two neighbouring Panels of a Split Panel, and between a Tab
    /// Panel's tab bar and the child on show below it, in logical pixels.
    pub gap: f32,
    /// How far the children of a Split Panel other than the outermost one sit inside its bounds
    /// on every edge, in logical pixels. It separates the children of a nested Split Panel from
    /// the Panels around it.
    pub inset: f32,
    /// How tall the tab bar across the top of a Tab Panel is, in logical pixels.
    pub tab_bar: f32,
}

/// One side of a rectangle: where it starts along an axis, and how long it is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Span {
    /// How far the side starts from the top or the left of the window.
    pub(super) start: f32,
    /// How long the side is.
    pub(super) length: f32,
}

impl Span {
    /// Returns the side of `area` that runs along `axis`.
    pub(super) fn of(area: Rect, axis: Axis) -> Self {
        let (start, length) = match axis {
            Axis::Horizontal => (area.origin.x, area.size.width),
            Axis::Vertical => (area.origin.y, area.size.height),
        };
        Self { start, length }
    }

    /// Returns how far the side ends from the top or the left of the window.
    pub(super) fn end(self) -> f32 {
        self.start + self.length
    }

    /// Returns `area` with this as its side along `axis`, and its other side as it was.
    pub(super) fn across(self, area: Rect, axis: Axis) -> Rect {
        let Self { start, length } = self;
        match axis {
            Axis::Horizontal => rect(start, area.origin.y, length, area.size.height),
            Axis::Vertical => rect(area.origin.x, start, area.size.width, length),
        }
    }
}

/// Returns the room inside `area` where the children of a Split Panel go, inset from every edge
/// by `inset`.
fn inside(area: Rect, inset: f32) -> Rect {
    rect(
        area.origin.x + inset,
        area.origin.y + inset,
        (area.size.width - 2.0 * inset).max(0.0),
        (area.size.height - 2.0 * inset).max(0.0),
    )
}

/// The work of placing a Layout's Panels, and the Panels placed so far.
pub(super) struct Placer<'a, C> {
    /// The Layout being placed, which knows which tab of a Tab Panel is on show.
    layout: &'a Layout<C>,
    /// The room the Layout fills.
    room: Room,
    /// The Panel placement starts from: the outermost Panel, or the full-screen one. Missing
    /// only while the Layout is empty, when there is nothing to place.
    outermost: Option<PanelId>,
    /// Where the Panels placed so far go, each Split Panel and Tab Panel before the Panels
    /// inside it. A Tab Panel fills the room of its tab bar and of the child on show.
    pub(super) placed: Vec<Placed>,
    /// Where the tab bars of the Tab Panels placed so far go, each told apart by its Tab Panel.
    bars: Vec<Placed>,
}

impl<C> Placer<'_, C> {
    /// Places `panel` and the Panels inside it in `area`.
    fn put(&mut self, panel: &Panel<C>, area: Rect) {
        self.placed.push(Placed {
            id: panel.id(),
            rect: area,
        });
        match panel.kind() {
            None => {}
            Some(Kind::Split(_)) => self.share(panel, area),
            Some(Kind::Tabs) => self.show(panel, area),
        }
    }

    /// Places the children of the Split Panel `panel` one after another across the room inside its
    /// bounds, each with its share of what the gaps between them leave. The Panel that placement
    /// starts from is not inset, so its children reach the edges the window already pads.
    fn share(&mut self, panel: &Panel<C>, area: Rect) {
        let inside = if self.outermost == Some(panel.id()) {
            area
        } else {
            self.inside(area)
        };
        let axis = panel.kind().map_or(Axis::Horizontal, Kind::axis);
        let side = Span::of(inside, axis);
        let children = panel.children();
        let gaps: f32 = children.iter().skip(1).map(|_| self.room.gap).sum();
        let shares: f32 = children.iter().map(Panel::share).sum();
        let mut start = side.start;
        for child in children {
            let length = (side.length - gaps).max(0.0) * child.share() / shares;
            self.put(child, Span { start, length }.across(inside, axis));
            start += length + self.room.gap;
        }
    }

    /// Returns the room inside the Split Panel's `area` bounds where its children go, inset from
    /// every edge by [`Room::inset`].
    fn inside(&self, area: Rect) -> Rect {
        inside(area, self.room.inset)
    }

    /// Places the tab bar of the Tab Panel `panel` across the top of `area`, and the child on
    /// show in what is left below it after a gap. The other children are placed nowhere. In an
    /// area too short for both, the tab bar takes what there is.
    fn show(&mut self, panel: &Panel<C>, area: Rect) {
        let side = Span::of(area, Axis::Vertical);
        let bar = Span {
            start: side.start,
            length: side.length.min(self.room.tab_bar),
        };
        let below = (side.length - self.room.tab_bar - self.room.gap).max(0.0);
        let child_side = Span {
            start: side.end() - below,
            length: below,
        };
        self.bars.push(Placed {
            id: panel.id(),
            rect: bar.across(area, Axis::Vertical),
        });
        let shown = self.layout.shown_child(panel.id());
        if let Some(child) = shown.and_then(|shown| panel.children().get(shown)) {
            self.put(child, child_side.across(area, Axis::Vertical));
        }
    }
}

impl<C> Layout<C> {
    /// Returns where each Content Panel on show goes when the Layout fills `room`. A Content
    /// Panel in a tab that is not on show is left out.
    #[must_use]
    pub fn place(&self, room: Room) -> Vec<Placed> {
        let mut placed = self.placer(room).placed;
        placed.retain(|placed| self.content(placed.id).is_some());
        placed
    }

    /// Returns where the tab bar of each Tab Panel on show goes when the Layout fills `room`,
    /// each told apart by the [`PanelId`] of its Tab Panel. A Tab Panel in a tab that is not on
    /// show is left out.
    #[must_use]
    pub fn tab_bars(&self, room: Room) -> Vec<Placed> {
        self.placer(room).bars
    }

    /// Returns the room the focused Panel fills when the Layout fills `room`. A Split Panel
    /// fills the room of the Panels inside it with the gaps between them, and a Tab Panel the
    /// room of its tab bar and of the child on show. Returns nothing while the Layout is empty.
    #[must_use]
    pub fn focused_rect(&self, room: Room) -> Option<Rect> {
        let placed = self.placer(room).placed;
        let focused = placed.iter().find(|placed| Some(placed.id) == self.focused);
        focused.map(|placed| placed.rect)
    }

    /// Returns whether the Panel `id` is on show: it is inside the Panel placement starts from,
    /// and no Tab Panel around it there shows another of its tabs.
    #[must_use]
    pub fn on_show(&self, id: PanelId) -> bool {
        let Some(root) = self.shown_root() else {
            return false;
        };
        let Some(path) = root.path_to(id) else {
            return false;
        };
        (0..path.len()).all(|depth| {
            let around = root.at(&path[..depth]);
            around.kind() != Some(Kind::Tabs) || self.shown_child(around.id()) == Some(path[depth])
        })
    }

    /// Returns the Panel placement starts from: the full-screen Panel, or the outermost one.
    fn shown_root(&self) -> Option<&Panel<C>> {
        let id = self
            .fullscreen
            .or_else(|| self.root.as_ref().map(Panel::id))?;
        self.panel(id)
    }

    /// Returns the axis of the Split Panel `id`, and the length its children share along that
    /// axis when the Layout fills `room`, in logical pixels. Returns nothing if `id` is no Split
    /// Panel, or is not on show.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a Split Panel has far fewer children than an f32 counts exactly"
    )]
    pub(super) fn split_room(&self, id: PanelId, room: Room) -> Option<(Axis, f32)> {
        let panel = self.panel(id)?;
        let Kind::Split(axis) = panel.kind()? else {
            return None;
        };
        let placed = self
            .placer(room)
            .placed
            .iter()
            .find(|placed| placed.id == id)?
            .rect;
        let area = if self.shown_root().map(Panel::id) == Some(id) {
            placed
        } else {
            inside(placed, room.inset)
        };
        let side = Span::of(area, axis);
        let gaps = room.gap * panel.children().len().saturating_sub(1) as f32;
        Some((axis, (side.length - gaps).max(0.0)))
    }

    /// Returns where every Panel on show, and every tab bar, goes when the Layout fills `room`.
    pub(super) fn placer(&self, room: Room) -> Placer<'_, C> {
        let mut placer = Placer {
            layout: self,
            room,
            outermost: self.shown_root().map(Panel::id),
            placed: Vec::new(),
            bars: Vec::new(),
        };
        if let Some(root) = self.shown_root() {
            placer.put(root, room.area);
        }
        placer
    }
}
