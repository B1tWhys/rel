//! Working out where in the window each Panel goes, in logical pixels, which is all the window
//! needs to draw a Layout: the room of each Content Panel on show, and of the tab bar across the
//! top of each Tab Panel on show.

use euclid::rect;

use super::{Axis, Kind, Layout, Panel, PanelId};

/// How much of the base gap each step apart in the tree adds, as a fraction of it. Two Content
/// Panels with the same parent are two steps apart, and the gap between them is the base gap.
/// Keeping the fraction small means deeper nesting reads without throwing the layout out.
const GAP_PER_STEP: f32 = 0.2;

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
    /// The base room left empty between two neighbouring Panels of a Split Panel, in logical
    /// pixels: the gap between two Content Panels that share the Split Panel as their parent.
    /// Content Panels further apart in the tree get a little more room. The same base gap sits
    /// between a Tab Panel's tab bar and the child on show below it.
    pub gap: f32,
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

/// The work of placing a Layout's Panels, and the Panels placed so far.
pub(super) struct Placer<'a, C> {
    /// The Layout being placed, which knows which tab of a Tab Panel is on show.
    layout: &'a Layout<C>,
    /// The room the Layout fills.
    room: Room,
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

    /// Places the children of the Split Panel `panel` one after another across `area`, each with
    /// its share of the room that the gaps between them leave. A gap grows a little with how deep
    /// the tree runs on either side of it.
    fn share(&mut self, panel: &Panel<C>, area: Rect) {
        let axis = panel.kind().map_or(Axis::Horizontal, Kind::axis);
        let side = Span::of(area, axis);
        let children = panel.children();
        let gaps: Vec<f32> = children
            .windows(2)
            .map(|pair| self.gap_between(&pair[0], &pair[1]))
            .collect();
        let gaps_total: f32 = gaps.iter().sum();
        let shares: f32 = children.iter().map(Panel::share).sum();
        let mut start = side.start;
        for (index, child) in children.iter().enumerate() {
            let length = (side.length - gaps_total).max(0.0) * child.share() / shares;
            self.put(child, Span { start, length }.across(area, axis));
            start += length + gaps.get(index).copied().unwrap_or(0.0);
        }
    }

    /// Returns the gap between `before` and `after`, the two neighbouring children of a Split
    /// Panel, grown by how many steps apart in the tree their Content Panels on show can be. The
    /// base gap is for two Content Panels that share the Split Panel as their parent.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a Layout has far fewer steps than an f32 counts exactly"
    )]
    fn gap_between(&self, before: &Panel<C>, after: &Panel<C>) -> f32 {
        let steps = 2 + self.deepest_content_depth(before) + self.deepest_content_depth(after);
        self.room.gap * (1.0 + steps.saturating_sub(2) as f32 * GAP_PER_STEP)
    }

    /// Returns how many edges lie between `panel` and the Content Panel on show deepest inside
    /// it, which is `panel` itself if it is a Content Panel, so the answer is 0. Only the shown
    /// child of a Tab Panel counts.
    fn deepest_content_depth(&self, panel: &Panel<C>) -> usize {
        let children: &[Panel<C>] = match panel.kind() {
            None => return 0,
            Some(Kind::Split(_)) => panel.children(),
            Some(Kind::Tabs) => {
                let shown = self
                    .layout
                    .shown_child(panel.id())
                    .and_then(|shown| panel.children().get(shown));
                let Some(shown) = shown else { return 0 };
                return 1 + self.deepest_content_depth(shown);
            }
        };
        children
            .iter()
            .map(|child| 1 + self.deepest_content_depth(child))
            .max()
            .unwrap_or(0)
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

    /// Returns whether the Panel `id` is on show: it is in the Layout, and no Tab Panel around
    /// it shows another of its tabs.
    #[must_use]
    pub fn on_show(&self, id: PanelId) -> bool {
        let root = self.root.as_ref();
        let Some((root, path)) = root.and_then(|root| Some((root, root.path_to(id)?))) else {
            return false;
        };
        (0..path.len()).all(|depth| {
            let around = root.at(&path[..depth]);
            around.kind() != Some(Kind::Tabs) || self.shown_child(around.id()) == Some(path[depth])
        })
    }

    /// Returns where every Panel on show, and every tab bar, goes when the Layout fills `room`.
    pub(super) fn placer(&self, room: Room) -> Placer<'_, C> {
        let mut placer = Placer {
            layout: self,
            room,
            placed: Vec::new(),
            bars: Vec::new(),
        };
        if let Some(root) = &self.root {
            placer.put(root, room.area);
        }
        placer
    }
}
